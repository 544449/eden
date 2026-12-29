//! Android: the event loop's own stall watchdog. Each callback the loop hands
//! Eden says where it is ([`Inside`], [`step`]) and a thread of its own
//! reports when the loop stops moving: `event loop: not back for N s, in
//! "<callback>" at step "<step>"` once a callback has not returned for
//! [`STALL`], `event loop: no wake for N s past its deadline` once the loop,
//! back in its wait, is [`STALL`] past the wake it asked for; again each time
//! the stall doubles, and `event loop: moving again` when it ends.
//!
//! While the loop is stuck the system's lifecycle calls wait on it and the
//! app stops responding; the frame's watchdog covers frames only, so a hang
//! in a suspend, a resume or an away tick would name nothing.
//!
//! Elsewhere every call does nothing.
//!
//! Eden-original; no reference-project provenance.

#[cfg(any(test, target_os = "android"))]
use std::time::Duration;

/// How long the loop may stand still before it is reported.
#[cfg(any(test, target_os = "android"))]
const STALL: Duration = Duration::from_secs(2);

/// Where the loop was last seen.
#[cfg(any(test, target_os = "android"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Beat {
    /// The callback under way and when it began (milliseconds since the
    /// watch started); `None` back in the loop.
    inside: Option<(u64, &'static str)>,
    /// The last step named ([`step`]; a callback's name at its start).
    step: &'static str,
    /// Back in the loop: the wake it asked for (`None`: it waits for an
    /// event, which is never a stall).
    due_ms: Option<u64>,
}

#[cfg(target_os = "android")]
impl Beat {
    const IDLE: Self = Self {
        inside: None,
        step: "start",
        due_ms: None,
    };
}

/// What the watchdog has said about the stall under way.
#[cfg(any(test, target_os = "android"))]
#[derive(Debug, Default)]
struct Reporter {
    /// The stall's length at its next line; `None` with no stall reported.
    next_ms: Option<u64>,
}

#[cfg(any(test, target_os = "android"))]
impl Reporter {
    /// The line to report for `beat` at `now_ms`, if any: the first past
    /// [`STALL`], one each time the stall doubles, one when it ends.
    fn look(&mut self, beat: Beat, now_ms: u64) -> Option<String> {
        let limit = u64::try_from(STALL.as_millis()).unwrap_or(u64::MAX);
        let stall = match (beat.inside, beat.due_ms) {
            (Some((at, callback)), _) => Some((now_ms.saturating_sub(at), Some(callback))),
            (None, Some(due)) => Some((now_ms.saturating_sub(due), None)),
            (None, None) => None,
        }
        .filter(|(ms, _)| *ms > limit);
        let Some((ms, callback)) = stall else {
            return self
                .next_ms
                .take()
                .map(|_| format!("event loop: moving again (last step \"{}\")", beat.step));
        };
        if self.next_ms.is_some_and(|next| ms < next) {
            return None;
        }
        self.next_ms = Some(ms.saturating_mul(2));
        let secs = Duration::from_millis(ms).as_secs();
        Some(match callback {
            Some(callback) => format!(
                "event loop: not back for {secs} s, in \"{callback}\" at step \"{}\"",
                beat.step
            ),
            None => format!(
                "event loop: no wake for {secs} s past its deadline (last step \"{}\")",
                beat.step
            ),
        })
    }
}

#[cfg(target_os = "android")]
mod watch {
    use std::sync::{Mutex, OnceLock, PoisonError};
    use std::time::{Duration, Instant};

    use super::{Beat, Reporter};

    /// How often the watchdog looks.
    const LOOK: Duration = Duration::from_millis(250);

    pub(super) struct Watch {
        epoch: Instant,
        beat: Mutex<Beat>,
    }

    static WATCH: OnceLock<Watch> = OnceLock::new();

    impl Watch {
        pub(super) fn ms_at(&self, at: Instant) -> u64 {
            u64::try_from(at.saturating_duration_since(self.epoch).as_millis()).unwrap_or(u64::MAX)
        }

        pub(super) fn now_ms(&self) -> u64 {
            self.ms_at(Instant::now())
        }

        pub(super) fn with(&self, f: impl FnOnce(&mut Beat)) {
            f(&mut self.beat.lock().unwrap_or_else(PoisonError::into_inner));
        }
    }

    /// The watch; the first call starts the watchdog.
    pub(super) fn get() -> &'static Watch {
        WATCH.get_or_init(|| {
            let spawned = std::thread::Builder::new()
                .name("loop-watch".to_owned())
                .spawn(|| {
                    let mut reporter = Reporter::default();
                    loop {
                        std::thread::sleep(LOOK);
                        let Some(watch) = WATCH.get() else {
                            continue;
                        };
                        let beat = *watch.beat.lock().unwrap_or_else(PoisonError::into_inner);
                        if let Some(line) = reporter.look(beat, watch.now_ms()) {
                            tracing::warn!("{line}");
                        }
                    }
                });
            if let Err(error) = spawned {
                tracing::warn!(%error, "event loop: the watchdog did not start");
            }
            Watch {
                epoch: Instant::now(),
                beat: Mutex::new(Beat::IDLE),
            }
        })
    }
}

/// One loop callback under way, from [`Inside::enter`] to its drop.
#[must_use = "the callback ends when this drops"]
pub(crate) struct Inside<'a> {
    #[cfg(target_os = "android")]
    event_loop: &'a winit::event_loop::ActiveEventLoop,
    #[cfg(target_os = "android")]
    outer: Option<(u64, &'static str)>,
    #[cfg(not(target_os = "android"))]
    _loop: std::marker::PhantomData<&'a ()>,
}

impl<'a> Inside<'a> {
    /// `callback` starts on the loop's thread.
    pub(crate) fn enter(
        event_loop: &'a winit::event_loop::ActiveEventLoop,
        callback: &'static str,
    ) -> Self {
        #[cfg(target_os = "android")]
        {
            let watch = watch::get();
            let now = watch.now_ms();
            let mut outer = None;
            watch.with(|beat| {
                outer = beat.inside;
                beat.inside = Some((outer.map_or(now, |(at, _)| at), callback));
                beat.step = callback;
            });
            Self { event_loop, outer }
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (event_loop, callback);
            Self {
                _loop: std::marker::PhantomData,
            }
        }
    }
}

#[cfg(target_os = "android")]
impl Drop for Inside<'_> {
    fn drop(&mut self) {
        use winit::event_loop::ControlFlow;
        let watch = watch::get();
        let due = match self.event_loop.control_flow() {
            ControlFlow::Poll => Some(watch.now_ms()),
            ControlFlow::WaitUntil(at) => Some(watch.ms_at(at)),
            ControlFlow::Wait => None,
        };
        let outer = self.outer;
        watch.with(|beat| {
            beat.inside = outer;
            beat.due_ms = due;
        });
    }
}

/// The loop's thread is at `name` (a short, fixed label: never input).
pub fn step(name: &'static str) {
    #[cfg(target_os = "android")]
    watch::get().with(|beat| beat.step = name);
    #[cfg(not(target_os = "android"))]
    let _ = name;
}

#[cfg(test)]
mod tests;
