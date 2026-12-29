//! The launcher's start on the clock: from the press of a mode (or the saved
//! mode's own start) to the game window's first frame, one log line at the
//! end with every step's time, slowest first.
//!
//! The steps all run on the window's thread, so the clock is that thread's.
//! With none running (a start without the launcher, the screens built again
//! after a map) a lap does nothing. Step names only: no path, no account.
//!
//! Eden-original; no reference-project provenance.

use std::cell::RefCell;

use crate::load_clock::LoadClock;

thread_local! {
    static RUNNING: RefCell<Option<(&'static str, LoadClock)>> = const { RefCell::new(None) };
}

/// Starts the clock; one still running from a start that failed is dropped.
pub fn begin(how: &'static str) {
    RUNNING.set(Some((how, LoadClock::start())));
}

/// Charges the time since the last step to `step`.
pub fn lap(step: &'static str) {
    RUNNING.with_borrow_mut(|running| {
        if let Some((_, clock)) = running {
            clock.lap(step);
        }
    });
}

/// The last step ended with the window's first frame: the start's line, once.
pub fn finish(step: &'static str) -> Option<String> {
    lap(step);
    let (how, clock) = RUNNING.take()?;
    Some(clock.line(&format!("start ({how}) to the first frame")))
}

#[cfg(test)]
mod tests {
    /// A start gives one line with its own steps, and none runs after it.
    ///
    /// Fails when `begin` keeps a running clock (the failed start's step is in
    /// the line) or `finish` leaves the clock (a second line).
    #[test]
    fn a_start_gives_one_line_of_its_own_steps() {
        super::lap("before any start");
        assert_eq!(super::finish("first frame"), None);
        super::begin("press");
        super::lap("a failed start's");
        super::begin("saved mode");
        super::lap("sound");
        let line = super::finish("first frame").expect("one line");
        assert!(
            line.starts_with("start (saved mode) to the first frame: "),
            "{line}"
        );
        assert!(line.contains("sound "), "{line}");
        assert!(line.contains("first frame "), "{line}");
        assert!(!line.contains("failed"), "{line}");
        assert_eq!(super::finish("first frame"), None);
    }
}
