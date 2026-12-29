//! The destroy prompt: dropping an item on the trash opens a message box whose
//! text is [`text::PROMPT`] with the item's name as `%str1%`, its buttons
//! [`text::CONFIRM`] and [`text::CANCEL`]; the confirm destroys the item.
//!
//! The box is laid out as the message dialog ([`dlg_msg`]): the prompt 10 down
//! at full width, the cancel at the bottom-right and the confirm left of it,
//! each 120 wide, the box at least 330 × 130.
//!
//! Eden's box hangs off the root, centred and modal
//! (`window_frame::add_prompt`), not off the trash (where the game places it is
//! not known).
//!
//! Eden's divergences: the prompt is sized by a one-line stand-in (the box's
//! floor covers it); `%str1%` (the item's name) is empty until the host
//! composes it ([`DestroyConfirm::set_prompt`],
//! `eden_client::inventory::naming`).

use super::super::dlg_msg;
use super::super::screens::logout::DIALOG_STYLE;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::{Button, ButtonSkin};
use super::super::widgets::label::Label;
use super::super::widgets::window_frame;
use super::super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The prompt's strings.
pub mod text {
    /// The prompt, `%str1%` the item's name.
    pub const PROMPT: u32 = 0x319;
    /// The confirm button.
    pub const CONFIRM: u32 = 0x17;
    /// The cancel button.
    pub const CANCEL: u32 = 0x18;
}

/// The box's frame codes (see the `dlg_msg` module docs): 1 for the body text,
/// each button its slot's.
mod code {
    pub(super) const PROMPT: u32 = 1;
    pub(super) const CONFIRM: u32 = super::SLOT_CONFIRM;
    pub(super) const CANCEL: u32 = super::SLOT_CANCEL;
}

/// The prompt's stand-in width until its string has landed.
const PROMPT_W: Unit = 300.0;

/// The button slots: confirm 5, cancel 2.
const SLOT_CONFIRM: u32 = 5;
const SLOT_CANCEL: u32 = 2;

/// The open prompt, for one item.
#[derive(Debug)]
pub struct DestroyConfirm {
    window: FrameId,
    label: FrameId,
    confirm: FrameId,
    cancel: FrameId,
    /// The item it is about.
    pub item: u32,
}

/// What a notify did to the prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmChoice {
    /// The confirm button: destroy.
    Confirm,
    /// The cancel button.
    Cancel,
}

impl DestroyConfirm {
    /// Opens the prompt for `item`, centred and modal.
    pub fn open(tree: &mut Tree, item: u32) -> Self {
        let scale = *tree.scale();
        let line = super::super::screens::char_select::text_height(u32::MAX, &scale);
        let button_h = super::super::widgets::button::native_height(&scale);
        let [w, h] = dlg_msg::size([PROMPT_W, line], 2, button_h);
        let [left, top, _, _] = window_frame::client_border(0);
        let window = window_frame::add_prompt(tree, [w, h], DIALOG_STYLE, "DestroyConfirm");
        // The box's frame code is 0.
        tree.set_identity(window, Some(0), Some("DestroyConfirm"));
        let child = |tree: &mut Tree, code: u32, control: Box<dyn super::super::Control>| {
            let id = tree.add(window, FrameSpec::new(Rect::default(), control));
            tree.set_identity(id, Some(code), None);
            id
        };
        let label = child(
            tree,
            code::PROMPT,
            Box::new(Label::new(
                LabelText::client(text::PROMPT),
                TextSource::Authored(text::PROMPT),
                u32::MAX,
                0,
                LayoutFlags(0),
            )),
        );
        tree.set_mouse_enabled(label, false);
        // The confirm is styled `0x444300` and the cancel `0x442300`.
        let button = |tree: &mut Tree, code: u32, id: u32, skin: ButtonSkin, style: u32| {
            let b = Button::new(LabelText::client(id), TextSource::Authored(id), skin)
                .with_min_width(dlg_msg::BUTTON_MIN_W)
                .with_style(style);
            child(tree, code, Box::new(b))
        };
        let confirm = button(
            tree,
            code::CONFIRM,
            text::CONFIRM,
            ButtonSkin::Primary,
            dlg_msg::YES_STYLE,
        );
        let cancel = button(
            tree,
            code::CANCEL,
            text::CANCEL,
            ButtonSkin::Standard,
            dlg_msg::NO_STYLE,
        );
        // The message dialog's placement in the client area.
        let inner = [w, h];
        let (body, buttons) = dlg_msg::place(inner, &[SLOT_CONFIRM, SLOT_CANCEL], button_h);
        tree.set_rect(label, body.translate([left, top]));
        for (slot, r) in buttons {
            let id = if slot == SLOT_CONFIRM {
                confirm
            } else {
                cancel
            };
            tree.set_rect(id, r.translate([left, top]));
        }
        tree.raise_top_level(window);
        Self {
            window,
            label,
            confirm,
            cancel,
            item,
        }
    }

    /// The prompt with the item named: [`text::PROMPT`] with the name as
    /// `%str1%`, composed by the host.
    pub fn set_prompt(&self, tree: &mut Tree, key: eden_client::ui_strings::StringKey) {
        if let Some(l) = tree.control_mut::<Label>(self.label) {
            l.set_key(key);
        }
    }

    /// The choice a notify makes, if it is one of the buttons.
    #[must_use]
    pub fn choice(&self, notify: Notify) -> Option<ConfirmChoice> {
        match notify {
            Notify::Activated(f) if f == self.confirm => Some(ConfirmChoice::Confirm),
            Notify::Activated(f) if f == self.cancel => Some(ConfirmChoice::Cancel),
            Notify::EscapeClosed(f) if f == self.window => Some(ConfirmChoice::Cancel),
            _ => None,
        }
    }

    /// Closes the prompt.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::dlg_msg::{BUTTON_MIN_W, MIN_SIZE};
    use super::super::super::test_support;
    use super::{DestroyConfirm, SLOT_CANCEL, SLOT_CONFIRM};

    /// The box's frames are the message dialog's: the body has code 1, the
    /// confirm and cancel their slots' (5 and 2); the cancel sits at the
    /// bottom-right, the confirm left of it on the same row, each at least
    /// [`BUTTON_MIN_W`] wide, the box at least [`MIN_SIZE`]. Fails with the
    /// codes 0 / 1 / 2.
    #[test]
    fn the_destroy_prompt_is_the_clients_message_box() {
        let mut tree = test_support::tree([1280, 800]);
        let prompt = DestroyConfirm::open(&mut tree, 7);
        let window = prompt.window;
        let at = |tree: &super::super::super::Tree, code| {
            let id = tree.child(window, code).expect("the child");
            tree.rect(id).expect("placed")
        };
        assert!(tree.child(window, 1).is_some(), "the body is child 1");
        let (confirm, cancel) = (at(&tree, SLOT_CONFIRM), at(&tree, SLOT_CANCEL));
        let body = at(&tree, 1);
        assert_eq!(confirm.y, cancel.y, "one button row");
        assert!(
            confirm.x + confirm.w <= cancel.x + 0.5,
            "the confirm left of the cancel"
        );
        assert!(confirm.w >= BUTTON_MIN_W && cancel.w >= BUTTON_MIN_W);
        assert!(body.y < cancel.y, "the body above the buttons");
        let frame = tree.rect(window).expect("the box");
        assert!(
            frame.w >= MIN_SIZE[0] && frame.h >= MIN_SIZE[1],
            "{frame:?}"
        );
        assert_eq!(prompt.item, 7);
    }
}
