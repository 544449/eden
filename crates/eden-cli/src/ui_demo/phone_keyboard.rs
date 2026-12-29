//! When the phone's on-screen keyboard shows for the game layer's text boxes:
//! it covers half the screen, so it opens when a box is tapped, and by itself
//! only for an empty box with no dialog before it. The PC never asks this;
//! there a focused box simply has the keyboard.

use eden_ui::game::TextFocus;

/// The keyboard as Eden last wanted it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PhoneKeyboard {
    open: bool,
    /// A dialog stood before the box in the last frame.
    covered: bool,
}

impl PhoneKeyboard {
    /// One frame: `focus` is the text box holding the keyboard focus, if any,
    /// `tapped` whether a tap landed on one since the last frame. Returns
    /// whether the keyboard shows. Once open it stays while a box has the
    /// focus, whatever is typed, until a dialog comes up before that box.
    pub(super) fn frame(&mut self, focus: Option<TextFocus>, tapped: bool) -> bool {
        let Some(TextFocus { empty, covered }) = focus else {
            *self = Self::default();
            return false;
        };
        let came_up = covered && !self.covered;
        self.covered = covered;
        self.open = tapped || (self.open && !came_up) || (empty && !covered);
        self.open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn text(empty: bool, covered: bool) -> TextFocus {
        TextFocus { empty, covered }
    }

    #[test]
    fn the_phone_keyboard_opens_on_a_tap_or_for_an_empty_box_alone() {
        let mut k = PhoneKeyboard::default();
        assert!(!k.frame(None, false), "no box");
        assert!(!k.frame(Some(text(false, false)), false), "a filled box");
        assert!(k.frame(Some(text(false, false)), true), "tapped");
        assert!(k.frame(Some(text(false, false)), false), "it stays");
        assert!(!k.frame(None, false), "the focus left");
        assert!(!k.frame(Some(text(false, false)), false), "still filled");

        assert!(k.frame(Some(text(true, false)), false), "an empty box");
        assert!(k.frame(Some(text(false, false)), false), "typing keeps it");
        assert!(!k.frame(Some(text(false, true)), false), "a dialog");
        assert!(!k.frame(Some(text(true, true)), false), "it stands");
        assert!(k.frame(Some(text(true, true)), true), "a tap wins");
        assert!(k.frame(Some(text(true, true)), false), "and holds");
    }
}
