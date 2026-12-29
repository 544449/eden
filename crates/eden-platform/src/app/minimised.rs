//! What a timer wake does while the window cannot be drawn: the decision,
//! apart from winit, so it is tested on every platform.
//!
//! A minimised window (or, on Android, a suspended app) is sent no redraw, so
//! a frame-driven job would wait for the restore. Instead the loop calls
//! `SurfaceHandler::tick` on its timer, and the handler does its draw-free
//! work (the session's feeds, the notifications) there.
//!
//! Eden-original; no reference-project provenance.

use std::time::{Duration, Instant};
use winit::event_loop::ControlFlow;

/// What a wake of the event loop does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wake {
    /// The frame's own deadline: paint.
    Paint,
    /// The deadline, with nothing to paint on: the handler's tick.
    Tick,
    /// Not a deadline (input, a user event): nothing here.
    Nothing,
}

/// A wake: `deadline` is whether the last frame's or tick's deadline was
/// reached, `hidden` whether the window cannot be drawn now.
pub(crate) const fn on_wake(deadline: bool, hidden: bool) -> Wake {
    match (deadline, hidden) {
        (false, _) => Wake::Nothing,
        (true, false) => Wake::Paint,
        (true, true) => Wake::Tick,
    }
}

/// The loop's wait after a tick that asked for the next one `delay` later:
/// `Wait` (no timer) for `Duration::MAX` or a deadline past what `Instant`
/// holds.
pub(crate) fn after_tick(now: Instant, delay: Duration) -> ControlFlow {
    if delay == Duration::MAX {
        return ControlFlow::Wait;
    }
    now.checked_add(delay)
        .map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
}

#[cfg(test)]
mod tests {
    use super::{Wake, after_tick, on_wake};
    use std::time::{Duration, Instant};
    use winit::event_loop::ControlFlow;

    #[test]
    fn a_deadline_paints_a_shown_window_and_ticks_a_hidden_one() {
        assert_eq!(on_wake(true, false), Wake::Paint);
        assert_eq!(on_wake(true, true), Wake::Tick);
        assert_eq!(on_wake(false, true), Wake::Nothing);
        assert_eq!(on_wake(false, false), Wake::Nothing);
    }

    #[test]
    fn a_tick_rearms_the_timer_unless_it_asks_for_none() {
        let now = Instant::now();
        let quarter = Duration::from_millis(250);
        assert_eq!(
            after_tick(now, quarter),
            ControlFlow::WaitUntil(now + quarter)
        );
        assert_eq!(after_tick(now, Duration::MAX), ControlFlow::Wait);
        assert_eq!(
            after_tick(now, Duration::from_secs(u64::MAX)),
            ControlFlow::Wait
        );
    }
}
