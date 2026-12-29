//! What the phone's Back does in the launcher: one press undoes one thing (a
//! running job or check, else the screen itself), and on a screen with
//! nothing behind it Eden ends, as the window's close button ends it. The PC
//! has no such key; its Escape is not this.
//!
//! Only a control that says so (the window's X, a button named Exit) ends Eden
//! at one press, so here and on the login screen Back ends it at the second
//! press of [`BackTwice`].
//!
//! Eden-original; no reference-project provenance.

use std::time::{Duration, Instant};

use eden_client::eden_text::{EdenText, resolve};
use eden_client::setup::machine::{Button, Fix, Screen, ScreenId};
use eden_client::ui_strings::Language;

/// How long the first Back waits for the second, and its text shows.
pub(crate) const AGAIN_WITHIN: Duration = Duration::from_secs(2);

/// "Press Back again to exit" in `language`.
pub(crate) fn again_text(language: Language) -> String {
    resolve(EdenText::PhoneBackAgain, None, language)
}

/// The two presses of Back that end Eden.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BackTwice {
    /// When the first press came, while it stands.
    first: Option<Instant>,
}

impl BackTwice {
    /// A Back that would end Eden, at `now`: whether it is the second one in
    /// time. Else it is a first one, and its text shows.
    pub(crate) fn press(&mut self, now: Instant) -> bool {
        let second = self
            .first
            .take()
            .is_some_and(|at| now.saturating_duration_since(at) < AGAIN_WITHIN);
        if !second {
            self.first = Some(now);
        }
        second
    }

    /// Any other input takes the first press back: whether there was one,
    /// whose text then goes.
    pub(crate) const fn take_back(&mut self) -> bool {
        self.first.take().is_some()
    }
}

/// Back's effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BackDoes {
    /// This button of the screen is pressed.
    Press(Button),
    /// Eden ends in order, at the second press ([`BackTwice`]).
    Exit,
    /// Nothing: the game window is being made.
    Nothing,
}

/// The buttons Back stands for, the first enabled one wins: a job's Cancel or
/// Pause, the screen's Back, the problem screen's Back.
const BUTTONS: [Button; 3] = [Button::Cancel, Button::Back, Button::Fix(Fix::Retry)];

/// Back on `screen` (`None`: no launcher screen shows).
pub(super) fn back_does(screen: Option<&Screen>) -> BackDoes {
    let Some(screen) = screen.filter(|s| s.id != ScreenId::Starting) else {
        return BackDoes::Nothing;
    };
    BUTTONS
        .into_iter()
        .find(|&button| screen.is_enabled(button))
        .map_or(BackDoes::Exit, BackDoes::Press)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_ends_eden_at_the_second_press_in_time_alone() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut b = BackTwice::default();
        assert!(!b.press(at(0)), "one press stays");
        assert!(b.press(at(1_999)), "the second in time ends");
        assert!(!b.press(at(2_000)), "and is used up");
        assert!(!b.press(at(4_000)), "too late: a first one again");
        assert!(b.press(at(5_000)));

        assert!(!b.press(at(6_000)));
        assert!(b.take_back(), "a tap between");
        assert!(!b.press(at(6_500)), "takes it back");
        assert!(b.take_back());
        assert!(!b.take_back(), "nothing left to take back");
    }

    /// The launcher's strip is as wide as its window.
    #[test]
    fn the_text_fits_the_launcher_in_every_language() {
        let mut painter = eden_ui::canvas::text::TextPainter::new();
        for slot in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 17] {
            let line = again_text(Language(slot));
            let (width, _) = painter.measure(0, &line, None);
            assert!(
                width > 0 && width < eden_ui::canvas::LOGICAL_W,
                "slot {slot}: {width}"
            );
        }
    }
}
