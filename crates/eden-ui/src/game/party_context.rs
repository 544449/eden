//! The party's context offer (`PartyContextMenu`), opened by the gamepad's Y.
//!
//! | here | the client |
//! |---|---|
//! | the offer's texts | invite: header `0x136ed` (player name) / `0x136ee` (agent name), accept `0x10bfa`; kick: `0x136ef` / `0x136f0`, accept `0x4b9`; cancel `0x18` |
//! | [`PartyContextDialog::open`] | opened from the party window; forms file 96337 `PartyContextMenu = 512, 384, 0, 0`: centred, no lock, its own size |
//! | the contents | the header (multi-line, colour `0xFFF0F0F0`), `Accept`, `Cancel` |
//! | [`PartyContextDialog::child_rects`] | the header at the top, its native height, the full width; below it one default text line, then the buttons `100.0` wide, centred down: Cancel rightmost, Accept left of it |
//! | [`PartyContextDialog::notify`] | Accept sends the selection to the party window and closes the dialog; Cancel closes it |
//!
//! Assumed: the frame's width ([`WINDOW_W`]), the buttons' height
//! ([`BUTTON_H`]) and the chrome (the floating dialogs' tip border, as
//! `DlgRedirect`'s).

use eden_client::ui_strings::StringKey;

use super::agent_dialogue::{BORDER, DialogueChrome};
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::label::Label;
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The dialog's frame code.
pub const WINDOW_CODE: u32 = 0x2f;
/// The row's name.
pub const WINDOW_NAME: &str = "PartyContextMenu";
/// The frame's width (Assumed).
pub const WINDOW_W: Unit = 300.0;
/// A button's width.
pub const BUTTON_W: Unit = 100.0;
/// The buttons' height (Assumed: a standard text button).
pub const BUTTON_H: Unit = 24.0;
/// One default text line (the frame's default text height; Eden's Normal face).
pub const TEXT_LINE: Unit = 16.0;
/// The header's height (one or two lines of the offer).
pub const HEADER_H: Unit = 32.0;
/// Accept's button style word.
pub const ACCEPT_STYLE: u32 = 0xc4_0000;
/// Cancel's.
pub const CANCEL_STYLE: u32 = 0x44_2000;
/// The cancel label.
pub const CANCEL_TEXT: u32 = 0x18;
/// The invite offer's accept label.
pub const INVITE_ACCEPT: u32 = 0x1_0bfa;
/// The kick offer's.
pub const KICK_ACCEPT: u32 = 0x4b9;
/// The invite header for a player (`%str1%` = the player's name).
pub const INVITE_PLAYER: u32 = 0x1_36ed;
/// … for an agent (a henchman).
pub const INVITE_AGENT: u32 = 0x1_36ee;
/// The kick header for a player.
pub const KICK_PLAYER: u32 = 0x1_36ef;
/// … for an agent (a hero or henchman).
pub const KICK_AGENT: u32 = 0x1_36f0;
/// The header's colour (`0xFFF0F0F0`, ARGB).
pub const HEADER_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The header's text: centred, wrapping.
const HEADER_FLAGS: u32 = LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE;

/// What a press asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartyContextPress {
    /// Accept: the selection goes to the party window, the dialog hides.
    Accept,
    /// Cancel: the dialog closes.
    Cancel,
}

/// The open offer.
#[derive(Debug)]
pub struct PartyContextDialog {
    /// The dialog frame.
    pub window: FrameId,
    header: FrameId,
    accept: FrameId,
    cancel: FrameId,
}

impl PartyContextDialog {
    /// The dialog's rect on a `screen`-sized root: centred both ways
    /// (`512, 384` with no lock on the 1024 × 768 page).
    #[must_use]
    pub fn rect(screen: [Unit; 2]) -> Rect {
        let [_, t, _, b] = BORDER;
        let h = HEADER_H + TEXT_LINE + BUTTON_H + t + b;
        Rect::new(
            ((screen[0] - WINDOW_W) * 0.5).trunc(),
            ((screen[1] - h) * 0.5).trunc(),
            WINDOW_W,
            h,
        )
    }

    /// The header, Accept and Cancel rects in a `w × h` dialog (frame-local,
    /// y down).
    #[must_use]
    #[allow(clippy::many_single_char_names, reason = "the client's rect terms")]
    pub fn child_rects(w: Unit, h: Unit) -> [Rect; 3] {
        let [l, t, r, b] = BORDER;
        let cw = (w - l - r).max(0.0);
        let ch = (h - t - b).max(0.0);
        let header = Rect::new(l, t, cw, HEADER_H);
        let strip_top = t + HEADER_H + TEXT_LINE;
        let strip_h = (ch - HEADER_H - TEXT_LINE).max(0.0);
        let y = strip_top + ((strip_h - BUTTON_H) * 0.5).max(0.0);
        let cancel = Rect::new(l + cw - BUTTON_W, y, BUTTON_W, BUTTON_H);
        let accept = Rect::new(l + cw - 2.0 * BUTTON_W, y, BUTTON_W, BUTTON_H);
        [header, accept, cancel]
    }

    /// Opens the dialog over the root with `header` (the composed offer) and
    /// the `accept` label.
    pub fn open(tree: &mut Tree, header: StringKey, accept: u32) -> Self {
        let root = tree.root();
        let rect = Self::rect(tree.scale().screen);
        let window = tree.add(
            root,
            FrameSpec::new(rect, Box::new(DialogueChrome::default())),
        );
        tree.set_identity(window, Some(WINDOW_CODE), Some(WINDOW_NAME));
        let [header_rect, accept_rect, cancel_rect] = Self::child_rects(rect.w, rect.h);
        let mut label = Label::new(
            LabelText::client(0),
            TextSource::Runtime,
            u32::MAX,
            0,
            LayoutFlags(HEADER_FLAGS),
        )
        .with_colour(HEADER_COLOUR);
        label.set_key(header);
        let header = tree.add(window, FrameSpec::new(header_rect, Box::new(label)));
        tree.set_mouse_enabled(header, false);
        let button = |label: u32, style: u32| {
            Box::new(Button::new(
                LabelText::client(label),
                TextSource::Runtime,
                ButtonSkin::of_style(style),
            ))
        };
        let accept = tree.add(
            window,
            FrameSpec::new(accept_rect, button(accept, ACCEPT_STYLE)),
        );
        let cancel = tree.add(
            window,
            FrameSpec::new(cancel_rect, button(CANCEL_TEXT, CANCEL_STYLE)),
        );
        tree.raise_top_level(window);
        Self {
            window,
            header,
            accept,
            cancel,
        }
    }

    /// A press in the tree: Accept or Cancel; `None` for anything else.
    #[must_use]
    pub fn notify(&self, n: Notify) -> Option<PartyContextPress> {
        match n {
            Notify::Activated(f) if f == self.accept => Some(PartyContextPress::Accept),
            Notify::Activated(f) if f == self.cancel => Some(PartyContextPress::Cancel),
            Notify::CloseClicked(f) if f == self.window => Some(PartyContextPress::Cancel),
            _ => None,
        }
    }

    /// The header frame (tests).
    #[must_use]
    pub const fn header(&self) -> FrameId {
        self.header
    }

    /// Removes the dialog.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::{BUTTON_W, PartyContextDialog};

    /// Cancel at the right edge, Accept left of it, each 100 wide, below the
    /// header. Fails when Accept is placed rightmost.
    #[test]
    fn cancel_sits_right_of_accept() {
        let [header, accept, cancel] = PartyContextDialog::child_rects(300.0, 100.0);
        assert!((cancel.w - BUTTON_W).abs() < 1e-3);
        assert!((accept.x + accept.w - cancel.x).abs() < 1e-3);
        assert!(accept.y >= header.y + header.h);
    }
}
