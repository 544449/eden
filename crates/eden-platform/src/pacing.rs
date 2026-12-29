//! The client's frame limiter: how many frames a second the window paints.
//!
//! The client derives one frame rate from a requested cap and the Options
//! window's "Frame Limiter", and makes it the frame period (`1_000_000 / fps`
//! µs, `0` = unpaced):
//!
//! - the request is `0` (unlimited, read as 400) while the window has the
//!   focus and `60` without it;
//! - limiter `1` caps at 30, `2` at 60, `3` at the monitor's refresh rate
//!   (`60` when the device reports none);
//! - the result is kept to `15..=400` (`0` and anything past 400 are 400);
//! - when it is at or above the refresh rate and "Wait for vertical sync" is
//!   on, it becomes `0`: the vertical sync paces the frames and the timer does
//!   not.
//!
//! It is a live setting, applied at once.
//!
//! The client yields while more than 250 µs of the period is left and spins the
//! rest. Eden does not spin: the event loop waits for the next frame's deadline
//! on a high-resolution timer (winit's `ControlFlow::WaitUntil`), so input
//! keeps arriving while it waits.
//!
//! The monitor's refresh rate is winit's `refresh_rate_millihertz` rounded to
//! whole hertz (D3D9 reports a whole number).
//!
//! Source: GWCA names, as labels only.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// The cap the client applies when nothing lower asks.
const MAX_FPS: u32 = 400;
/// The lowest cap it applies.
const MIN_FPS: u32 = 15;
/// The request while the window is in the background.
const BACKGROUND_FPS: u32 = 60;
/// The refresh rate assumed when the device reports none.
const DEFAULT_REFRESH: u32 = 60;
/// Limiter `1`'s cap ("30").
const LIMIT_30: u32 = 30;
/// Limiter `2`'s cap ("60").
const LIMIT_60: u32 = 60;

/// The Options window's "Frame Limiter".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameLimiter {
    /// `0`: "None".
    None,
    /// `1`: "30".
    Thirty,
    /// `2`: "60".
    Sixty,
    /// `3`: "Monitor Refresh Rate".
    MonitorRefresh,
}

impl FrameLimiter {
    /// The pref's value as the limiter; an unknown value is "None", as the
    /// client reads it.
    #[must_use]
    pub const fn from_pref(value: u32) -> Self {
        match value {
            1 => Self::Thirty,
            2 => Self::Sixty,
            3 => Self::MonitorRefresh,
            _ => Self::None,
        }
    }

    const fn to_pref(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Thirty => 1,
            Self::Sixty => 2,
            Self::MonitorRefresh => 3,
        }
    }
}

/// The limiter in force ([`FrameLimiter::to_pref`]).
static LIMITER: AtomicU32 = AtomicU32::new(0);
/// "Wait for vertical sync" in force (the client's default is on).
static VSYNC: AtomicBool = AtomicBool::new(true);

/// The Options window's frame limiter and vertical sync, for every window
/// from its next frame on.
pub fn set_frame_limiter(limiter: FrameLimiter, vsync: bool) {
    LIMITER.store(limiter.to_pref(), Ordering::Relaxed);
    VSYNC.store(vsync, Ordering::Relaxed);
}

/// The client's frame rate for `request`, `0` for unpaced.
const fn client_cap(request: u32, limiter: FrameLimiter, refresh: Option<u32>, vsync: bool) -> u32 {
    let refresh = match refresh {
        Some(hz) if hz != 0 => hz,
        _ => DEFAULT_REFRESH,
    };
    let mut cap = if request == 0 { MAX_FPS } else { request };
    cap = match limiter {
        FrameLimiter::Thirty if cap > LIMIT_30 => LIMIT_30,
        FrameLimiter::Sixty if cap > LIMIT_60 => LIMIT_60,
        FrameLimiter::MonitorRefresh if cap >= refresh => refresh,
        _ => cap,
    };
    if cap == 0 || cap > MAX_FPS {
        cap = MAX_FPS;
    } else if cap < MIN_FPS {
        cap = MIN_FPS;
    }
    if cap >= refresh && vsync { 0 } else { cap }
}

/// The frame rate now: the focused window's request is unlimited, a
/// background one's 60; the `/fps` cap, when set, replaces it ([`with_param`]).
fn frame_cap(focused: bool, refresh: Option<u32>) -> u32 {
    let request = if focused { 0 } else { BACKGROUND_FPS };
    with_param(
        FRAME_PARAM.load(Ordering::Relaxed),
        client_cap(
            request,
            FrameLimiter::from_pref(LIMITER.load(Ordering::Relaxed)),
            refresh,
            VSYNC.load(Ordering::Relaxed),
        ),
    )
}

/// The `-fps` parameter (param value 0x3d), which GWToolbox's
/// `/fps` writes through GWCA's `UI::SetFrameLimit`
/// (`CommandLineNumber_Buffer[FPS]`). `0` = not set.
static FRAME_PARAM: AtomicU32 = AtomicU32::new(0);

/// Sets the `/fps` frame cap (`0` removes it; Eden's Options `EdenFrameCap`).
/// A value under 15 is 15 and over 400 is 400, as the client's `/fps` clamps it.
pub fn set_frame_cap(fps: u32) {
    let fps = match fps {
        0 => 0,
        n => n.clamp(MIN_FPS, MAX_FPS),
    };
    FRAME_PARAM.store(fps, Ordering::Relaxed);
}

/// A set client parameter `0x3d` replaces the whole computed rate, the limiter
/// and the vertical sync's `0` included.
const fn with_param(param: u32, computed: u32) -> u32 {
    if param == 0 { computed } else { param }
}

/// One window's frame pacing: when its last frame began.
#[derive(Debug, Default)]
pub(crate) struct Pacer {
    last: Option<Instant>,
}

impl Pacer {
    /// A paint asked for at `now`: `None` to paint (the frame begins now),
    /// or the instant the period ends, before which the paint waits.
    pub(crate) fn hold(
        &mut self,
        now: Instant,
        focused: bool,
        refresh: Option<u32>,
    ) -> Option<Instant> {
        let cap = frame_cap(focused, refresh);
        // `None` for cap 0: uncapped.
        if let Some(period) = 1_000_000_u64.checked_div(u64::from(cap))
            && let Some(due) = self
                .last
                .and_then(|last| last.checked_add(Duration::from_micros(period)))
            && now < due
        {
            return Some(due);
        }
        self.last = Some(now);
        None
    }
}

/// A refresh rate in millihertz as whole hertz.
pub(crate) fn refresh_hz(millihertz: u32) -> u32 {
    millihertz.saturating_add(500).div_euclid(1000)
}

#[cfg(test)]
mod tests {
    /// A set `/fps` parameter replaces the computed rate, the
    /// limiter's cap and the vertical sync's `0` (unpaced) alike; `0` keeps
    /// the computed rate. Adversarial: vsync on at a refresh the cap meets.
    #[test]
    fn the_fps_parameter_replaces_the_computed_rate() {
        use super::{FrameLimiter, client_cap, with_param};
        let vsynced = client_cap(0, FrameLimiter::None, Some(60), true);
        assert_eq!(vsynced, 0, "vsync paces");
        assert_eq!(with_param(30, vsynced), 30);
        assert_eq!(with_param(0, vsynced), 0);
        let sixty = client_cap(0, FrameLimiter::Sixty, Some(144), false);
        assert_eq!(with_param(0, sixty), 60);
        assert_eq!(
            with_param(200, sixty),
            200,
            "the parameter wins over the limiter"
        );
    }
}
