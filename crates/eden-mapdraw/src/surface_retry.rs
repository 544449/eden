//! The window's renderer build tried again after a failure (a surface
//! query the driver refused at startup left the window white for good): a
//! doubling wait from [`FIRST_WAIT`] up to [`LONGEST_WAIT`], tried for as
//! long as the window lives, and the user told once, after
//! [`TELL_AFTER`] failures in a row. Both of the window's hosts keep one:
//! the world (`MapView`) and the screens before it (`crate::ui_demo::UiDemo`).
//!
//! Eden-original.

use std::time::{Duration, Instant};

/// The wait after the first failure.
pub const FIRST_WAIT: Duration = Duration::from_millis(50);
/// The longest wait between tries.
pub const LONGEST_WAIT: Duration = Duration::from_secs(2);
/// The failures in a row after which the user is told (~5 s of tries).
pub const TELL_AFTER: u32 = 8;

/// What a failed build does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryStep {
    /// Tried again this long after the failure.
    pub wait: Duration,
    /// The failure goes to the log (the first of a run, and the told one).
    pub report: bool,
    /// The user is told now (once a run).
    pub tell: bool,
}

/// The renderer build's failures in a row and the next try.
#[derive(Debug, Default)]
pub struct BuildRetry {
    failures: u32,
    due: Option<Instant>,
}

impl BuildRetry {
    /// A build failed at `now`.
    pub fn failed(&mut self, now: Instant) -> RetryStep {
        self.failures = self.failures.saturating_add(1);
        let doublings = self.failures.saturating_sub(1).min(16);
        let wait = FIRST_WAIT
            .saturating_mul(1_u32 << doublings)
            .min(LONGEST_WAIT);
        self.due = now.checked_add(wait);
        RetryStep {
            wait,
            report: self.failures == 1 || self.failures == TELL_AFTER,
            tell: self.failures == TELL_AFTER,
        }
    }

    /// `what` (the renderer's name in the log) would not build on its window:
    /// tried again after a doubling wait, and after a few seconds of failures
    /// the user is told in the OS's message box (a window with no renderer
    /// draws nothing, not even an error).
    pub fn build_failed(&mut self, what: &str, error: &eden_render::RenderError) {
        let step = self.failed(Instant::now());
        if step.report {
            eden_base::report(&format_args!(
                "{what} will not build: {}; trying again",
                crate::map_frame::error_chain(error)
            ));
        }
        if step.tell {
            eden_platform::picker::error_box(
                "Eden cannot draw",
                &format!(
                    "Eden cannot draw to its window: {}.\n\nIt keeps trying every {} s. \
                     Updating the graphics driver or restarting Eden may help.",
                    crate::map_frame::error_chain(error),
                    LONGEST_WAIT.as_secs()
                ),
            );
        }
    }

    /// `what` built: nothing waits, and the log hears of the tries before it.
    pub fn built(&mut self, what: &str) {
        let failures = self.succeeded();
        if failures > 0 {
            eden_base::report(&format_args!("{what} built after {failures} failed tries"));
        }
    }

    /// A build succeeded: the failures before it (0 for none).
    pub fn succeeded(&mut self) -> u32 {
        self.due = None;
        std::mem::take(&mut self.failures)
    }

    /// The window changed size: a waiting build is tried at once (a
    /// minimised window shown again).
    pub fn wake(&mut self, now: Instant) {
        if self.due.is_some() {
            self.due = Some(now);
        }
    }

    /// How long until the next try (zero when it is due), `None` with
    /// none waiting.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        self.due.map(|due| due.saturating_duration_since(now))
    }

    /// Whether a try is due at `now`.
    pub fn due(&self, now: Instant) -> bool {
        self.due.is_some_and(|due| due <= now)
    }
}

#[cfg(test)]
mod tests {
    use super::{BuildRetry, FIRST_WAIT, LONGEST_WAIT, TELL_AFTER};
    use std::time::{Duration, Instant};

    /// A failed build is tried again, the waits doubling to a ceiling, for as
    /// long as it fails; the log hears the first failure and the told one,
    /// the user is told once; a success ends the run.
    #[test]
    fn a_failed_renderer_build_is_tried_again_and_told_once() {
        let mut retry = BuildRetry::default();
        let start = Instant::now();
        assert!(!retry.due(start), "nothing waits before a failure");
        let mut now = start;
        let mut waits = Vec::new();
        let mut told = 0;
        let mut reported = 0;
        for _ in 0..40 {
            let step = retry.failed(now);
            waits.push(step.wait);
            told += u32::from(step.tell);
            reported += u32::from(step.report);
            assert!(!retry.due(now + step.wait.saturating_sub(Duration::from_millis(1))));
            now += step.wait;
            assert!(retry.due(now), "tried again once the wait is over");
        }
        assert_eq!(waits[0], FIRST_WAIT);
        assert_eq!(waits[1], FIRST_WAIT * 2);
        assert_eq!(waits[39], LONGEST_WAIT, "the wait stops growing");
        assert!(waits.iter().all(|&w| w <= LONGEST_WAIT));
        assert_eq!((told, reported), (1, 2));
        let before_tell: Duration = waits.iter().take(TELL_AFTER as usize).sum();
        assert!(before_tell < Duration::from_secs(8), "told within seconds");
        assert_eq!(retry.succeeded(), 40);
        assert_eq!(retry.wait(now), None, "a success leaves nothing waiting");
        let step = retry.failed(now);
        assert!(
            step.report && !step.tell && step.wait == FIRST_WAIT,
            "a new run"
        );
    }

    /// A resize tries a waiting build at once; with none waiting it starts
    /// none.
    #[test]
    fn a_resize_tries_a_waiting_build_at_once() {
        let mut retry = BuildRetry::default();
        let now = Instant::now();
        retry.wake(now);
        assert!(!retry.due(now));
        for _ in 0..10 {
            let _ = retry.failed(now);
        }
        assert!(!retry.due(now));
        retry.wake(now);
        assert!(retry.due(now));
        assert_eq!(retry.wait(now), Some(Duration::ZERO));
    }
}
