//! The client's
//! "connecting" box with Cancel, which the login creates as child `0xb` under
//! child `0xc` (sized 500 × 500) of the login screen after disabling the
//! `Login` dialog, before the account login.
//!
//! | Here | Client |
//! |---|---|
//! | [`NetCancelDialog::open`] | the button string `0x18`, the message string `0x156`, a 3.0 s timer |
//! | [`NetCancelDialog::show`] | the timer: shown, with the key focus |
//! | [`SHOW_AFTER`] | the 3.0 s |
//!
//! So the box exists, hidden, from the sign-in on and appears only when the
//! sign-in takes longer than 3 s. Assumed: created hidden. Assumed layout: the message
//! sits over the button as in the message box without its icon (`char_create::name`
//! `msg_box`), centred on the screen. The host frame `0xc` is not built.

use eden_client::ui_strings::StringKey;

use super::super::layout::{FramePosition, frame_flags};
use super::super::measure::{self, Measure};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags, effect};
use super::super::widgets::button::{self, Button, ButtonSkin};
use super::super::widgets::label::Label;
use super::super::widgets::window_frame::{self, Window, client_border};
use super::super::{FrameId, FrameSpec, Notify, Rect, Resources, TextSource, Tree, Unit};
use super::char_select::text_height;

/// The box's code under the screen frame (the login: child `0xb`).
pub const CODE: u32 = 0xb;
/// Its message.
pub const MESSAGE: u32 = 0x156;
/// Its button, "Cancel".
pub const CANCEL: u32 = 0x18;
/// Seconds until the box shows.
pub const SHOW_AFTER: f32 = 3.0;
/// The button's style word. Assumed: a dialog's cancel button
/// (`second_factor::CANCEL_STYLE`).
pub const CANCEL_STYLE: u32 = 0x4_2100;
/// Assumed metrics, the message box's without the icon
/// (`char_create::name::msg_box`): the width it starts from, the trims and the
/// floor.
const BASE_W: Unit = 360.0;
const TOP: Unit = 10.0;
const SIDE: Unit = 10.0;
const BUTTON_GAP: Unit = 14.0;
const BUTTON_MIN_W: Unit = 120.0;
const MIN: [Unit; 2] = [330.0, 80.0];

/// The open box.
#[derive(Debug)]
pub struct NetCancelDialog {
    /// The window.
    pub window: FrameId,
    /// The message.
    message: FrameId,
    /// Cancel.
    pub cancel: FrameId,
}

/// The content size and the message and Cancel rects for a message of
/// `text` (measured wrapped at a width) and Cancel's native size.
fn layout(mut text: impl FnMut(Unit) -> [Unit; 2], cancel: [Unit; 2]) -> ([Unit; 2], [Rect; 2]) {
    let cancel_w = cancel[0].max(BUTTON_MIN_W);
    let [tw, th] = text(BASE_W - 2.0 * SIDE);
    let w = (tw + 2.0 * SIDE).max(cancel_w).max(MIN[0]);
    let h = (th + TOP + BUTTON_GAP + cancel[1]).max(MIN[1]);
    let [pw, ph] = text((w - 2.0 * SIDE).max(1.0));
    (
        [w, h],
        [
            Rect::new(SIDE, TOP, pw, ph),
            Rect::new(w - cancel_w, h - cancel[1], cancel_w, cancel[1]),
        ],
    )
}

impl NetCancelDialog {
    /// The box under `parent`, hidden until [`Self::show`] (the client's
    /// timer), measured with `res`.
    pub fn open(tree: &mut Tree, res: &mut Resources, parent: FrameId) -> Self {
        let window = window_frame::add_dialog(
            tree,
            parent,
            Rect::default(),
            Box::new(Window::untitled()),
            false,
            (Some(CODE), None),
        );
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let message = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(Label::new(
                    LabelText::Client(TextSlot::new(StringKey::Id(MESSAGE))),
                    TextSource::Authored(MESSAGE),
                    u32::MAX,
                    0,
                    LayoutFlags(LayoutFlags::H_CENTRE),
                )),
            ),
            flags,
        );
        tree.set_mouse_enabled(message, false);
        let cancel = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(
                    Button::new(
                        LabelText::client(CANCEL),
                        TextSource::Authored(CANCEL),
                        ButtonSkin::of_style(CANCEL_STYLE),
                    )
                    .with_style(CANCEL_STYLE),
                ),
            ),
            flags,
        );
        tree.set_visible(window, false);
        let dialog = Self {
            window,
            message,
            cancel,
        };
        dialog.relayout(tree, res);
        dialog
    }

    /// The timer: shown with the key focus, measured again (its strings have
    /// landed by now).
    pub fn show(&self, tree: &mut Tree, res: &mut Resources) {
        if tree.visible(self.window) {
            return;
        }
        self.relayout(tree, res);
        tree.set_visible(self.window, true);
        tree.raise_top_level(self.window);
        tree.set_key_focus(Some(self.cancel));
    }

    /// Whether it shows (a probe).
    #[must_use]
    pub fn shown(&self, tree: &Tree) -> bool {
        tree.visible(self.window)
    }

    /// Sizes the box to its strings as measured now and centres it.
    pub fn relayout(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let line = Measure::line(u32::MAX).effects(effect::SOFT_SHADOW | effect::MNEMONIC);
        let label = measure::string_size(res, &scale, CANCEL, line)
            .unwrap_or([0.0, text_height(u32::MAX, &scale)]);
        let cancel = button::native_size(label, CANCEL_STYLE, 0.0);
        let text = LabelText::Client(TextSlot::new(StringKey::Id(MESSAGE)));
        let (size, [message, cancel]) = layout(
            |w| {
                measure::label_size(res, &scale, &text, &[], Measure::wrapped(u32::MAX, w))
                    .unwrap_or([0.0, text_height(u32::MAX, &scale)])
            },
            cancel,
        );
        let [left, top, right, bottom] = client_border(0);
        let [w, h] = [size[0] + left + right, size[1] + top + bottom];
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let rect = Rect::new(
            ((screen.w - w) * 0.5).trunc(),
            ((screen.h - h) * 0.5).trunc(),
            w,
            h,
        );
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let root = tree.content_size(tree.root());
        tree.set_position(self.window, FramePosition::from_rect(rect, root, flags));
        tree.set_position(self.message, FramePosition::from_rect(message, size, flags));
        tree.set_position(self.cancel, FramePosition::from_rect(cancel, size, flags));
    }

    /// Cancel: it disables itself and asks to stop the sign-in. Others pass.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> bool {
        if n == Notify::Activated(self.cancel) && tree.visible(self.window) {
            tree.set_enabled(self.cancel, false);
            return true;
        }
        false
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::layout;

    /// The box grows with its message and keeps Cancel at the bottom right
    /// under it; a short message keeps the floor.
    #[test]
    fn the_box_sizes_to_its_message() {
        let ([w, h], [msg, cancel]) = layout(|_| [100.0, 16.0], [80.0, 32.0]);
        assert_eq!((w, h), (330.0, 80.0));
        assert_eq!((cancel.x, cancel.w), (330.0 - 120.0, 120.0));
        assert!(msg.bottom() + 14.0 <= cancel.y + 1e-3);
        let ([w, _], _) = layout(|_| [400.0, 16.0], [80.0, 32.0]);
        assert!((w - 420.0).abs() < 1e-3);
    }
}
