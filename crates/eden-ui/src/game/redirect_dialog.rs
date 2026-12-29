//! The party's defeat dialog (`DlgRedirect`), a window of the game view (the
//! forms file 96337).
//!
//! | here | the client |
//! |---|---|
//! | [`RedirectDialog::open`] | a redirect offer (`472 RedirectOffer`): a new dialog replaces any open one, placed by `[GmView-Popup] DlgRedirect = 384, 384, 256, 0` (no lock: centred, 256 wide) |
//! | the parts | the text (centred both ways, wrapping) over the button (the standard skin, label `0x4ca`), placed by `[PtRedirect]` (`DefSize` 200 × 80: `TxtRedirect = 0, 0, 200, 48, ltrb`, `BtnRedirect = 0, 48, 200, 32, b`) |
//! | [`RedirectDialog::set_leader`] | at open and when the party's leadership changes: the leader's text `0x4c8` and the button shown; anyone else's text `0x4c9` and no button |
//! | [`RedirectDialog::notify`] | the button's click: selects the offer |
//!
//! Assumed:
//! - The frame's height. `[GmView-Popup]` gives 0 ("the frame's own"), so Eden
//!   takes `[PtRedirect]`'s 80-unit content height inside the dialog's border.
//! - The close box removes the dialog and sends nothing.
//! - The dialog lives until the next offer recreates it or the Game view goes
//!   (a map load).

use eden_client::ui_strings::StringKey;

use super::agent_dialogue::{BORDER, DialogueChrome};
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::label::Label;
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The Game view's child code and name.
pub const WINDOW_CODE: u32 = 0x66;
/// See [`WINDOW_CODE`].
pub const WINDOW_NAME: &str = "DlgRedirect";
/// `[GmView-Popup] DlgRedirect`'s width (centred, no lock).
pub const WINDOW_W: Unit = 256.0;
/// `[PtRedirect]`'s `DefSize`.
pub const CONTENT: [Unit; 2] = [200.0, 80.0];
/// `[PtRedirect] TxtRedirect = 0, 0, 200, 48, ltrb`.
pub const TEXT_H: Unit = 48.0;
/// `[PtRedirect] BtnRedirect = 0, 48, 200, 32, b`.
pub const BUTTON: [Unit; 2] = [200.0, 32.0];
/// The button's style word.
pub const BUTTON_STYLE: u32 = 0x44_0000;
/// The button's label.
pub const BUTTON_TEXT: u32 = 0x4ca;
/// The text for the leader.
pub const LEADER_TEXT: u32 = 0x4c8;
/// … and for anyone else.
pub const MEMBER_TEXT: u32 = 0x4c9;
/// The text's flags: centred on both axes, wrapping.
const TEXT_FLAGS: u32 = LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE;

/// What a press in the dialog asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RedirectPress {
    /// The button: selects the offer.
    SelectOffer,
    /// The close box: the dialog goes, nothing is sent (assumed).
    Closed,
}

/// The open dialog.
#[derive(Debug)]
pub struct RedirectDialog {
    /// The dialog frame.
    pub window: FrameId,
    text: FrameId,
    button: FrameId,
}

impl RedirectDialog {
    /// The dialog's rect on a `screen`-sized root: 256 wide, centred both
    /// ways, the content's height inside the dialog's border.
    #[must_use]
    pub fn rect(screen: [Unit; 2]) -> Rect {
        let [_, t, _, b] = BORDER;
        let h = CONTENT[1] + t + b;
        Rect::new(
            ((screen[0] - WINDOW_W) * 0.5).trunc(),
            ((screen[1] - h) * 0.5).trunc(),
            WINDOW_W,
            h,
        )
    }

    /// The children's rects inside a `w × h` dialog (frame-local, y down):
    /// `[PtRedirect]` over the client area. The text keeps `ltrb` (it
    /// stretches by `W − 200`), and the button keeps its 200 × 32 at the
    /// bottom, centred (`b`, x unlocked).
    #[must_use]
    #[allow(clippy::many_single_char_names, reason = "the client's rect terms")]
    pub fn child_rects(w: Unit, h: Unit) -> (Rect, Rect) {
        let [l, t, r, b] = BORDER;
        let cw = (w - l - r).max(0.0);
        let ch = (h - t - b).max(0.0);
        let text = Rect::new(l, t, cw, (TEXT_H + ch - CONTENT[1]).max(0.0));
        let button = Rect::new(
            l + ((cw - BUTTON[0]) * 0.5).trunc(),
            t + ch - BUTTON[1],
            BUTTON[0],
            BUTTON[1],
        );
        (text, button)
    }

    /// Opens the dialog over the root, centred, with the text and the button
    /// for `leader`.
    pub fn open(tree: &mut Tree, leader: bool) -> Self {
        let root = tree.root();
        let rect = Self::rect(tree.scale().screen);
        let window = tree.add(
            root,
            FrameSpec::new(rect, Box::new(DialogueChrome::default())),
        );
        tree.set_identity(window, Some(WINDOW_CODE), Some(WINDOW_NAME));
        let (text_rect, button_rect) = Self::child_rects(rect.w, rect.h);
        let text = tree.add(
            window,
            FrameSpec::new(
                text_rect,
                Box::new(Label::new(
                    LabelText::client(LEADER_TEXT),
                    TextSource::Runtime,
                    u32::MAX,
                    0,
                    LayoutFlags(TEXT_FLAGS),
                )),
            ),
        );
        tree.set_mouse_enabled(text, false);
        let button = tree.add(
            window,
            FrameSpec::new(
                button_rect,
                Box::new(Button::new(
                    LabelText::client(BUTTON_TEXT),
                    TextSource::Runtime,
                    ButtonSkin::of_style(BUTTON_STYLE),
                )),
            ),
        );
        tree.raise_top_level(window);
        let dialog = Self {
            window,
            text,
            button,
        };
        dialog.set_leader(tree, leader);
        dialog
    }

    /// The leader's text and the button, or the member's text alone.
    pub fn set_leader(&self, tree: &mut Tree, leader: bool) {
        let id = if leader { LEADER_TEXT } else { MEMBER_TEXT };
        if let Some(label) = tree.control_mut::<Label>(self.text) {
            label.set_key(StringKey::Id(id));
        }
        tree.set_visible(self.button, leader);
    }

    /// A press in the tree: the button's click or the close box. `None` for
    /// anything else.
    #[must_use]
    pub fn notify(&self, n: Notify) -> Option<RedirectPress> {
        match n {
            Notify::Activated(f) if f == self.button => Some(RedirectPress::SelectOffer),
            Notify::CloseClicked(f) if f == self.window => Some(RedirectPress::Closed),
            _ => None,
        }
    }

    /// The button, for a host's press (and its test).
    #[must_use]
    pub const fn button(&self) -> FrameId {
        self.button
    }

    /// Whether the button shows (the leader's view).
    #[must_use]
    pub fn button_shown(&self, tree: &Tree) -> bool {
        tree.visible(self.button)
    }

    /// The dialog goes (a map load, a new offer, the close box).
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (the forms file 96337, `[GmView-Popup]` / `[PtRedirect]`):
    /// on a 1024 × 768 root the dialog is 256 wide and centred; the text
    /// fills the client area's top 48; the 200 × 32 button sits at its
    /// bottom, centred. Fails when the button is placed at the client left.
    #[test]
    fn the_dialog_follows_its_forms() {
        let r = RedirectDialog::rect([1024.0, 768.0]);
        assert_eq!((r.x, r.w), (384.0, 256.0));
        assert_eq!(r.h, 80.0 + BORDER[1] + BORDER[3]);
        let (text, button) = RedirectDialog::child_rects(r.w, r.h);
        assert_eq!((text.x, text.y, text.w, text.h), (7.0, 20.0, 242.0, 48.0));
        assert_eq!(
            (button.x, button.y, button.w, button.h),
            (28.0, 68.0, 200.0, 32.0)
        );
    }
}
