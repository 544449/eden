//! The ground-drop trade-protection confirm (`0x457` / `0x458`, buttons
//! "_Yes" `0x19` / "_No" `0x1a`), and the centred modal box and
//! [`DropChoice`] it shares with the item quantity prompt
//! ([`super::item_split`]). The values are `eden_client::item_drop`'s.
//!
//! The confirm is laid out as a message dialog ([`dlg_msg`]): the prompt 10
//! down, "_No" at the bottom-right, "_Yes" left of it, each 120 wide, at least
//! 330 × 130.
//! Eden's divergences, recorded: the box is modal;
//! the confirm is centred (Assumed: its rect is not known); the confirm's
//! `{str1}` (the item's coded name) is set by the host once composed
//! ([`DropConfirm::set_prompt`], `eden_client::inventory::naming`).

use eden_client::item_drop::text;
use eden_client::ui_strings::StringKey;

use super::dlg_msg;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::label::Label;
use super::widgets::window_frame::{self, Window, client_border};
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The confirm's body stand-in width until its string is measured (the box's
/// 330 floor covers it).
const CONFIRM_BODY_W: Unit = 300.0;
/// The confirm's button slots in the message dialog: 6 "_Yes", 4 "_No".
const SLOT_YES: u32 = 6;
const SLOT_NO: u32 = 4;

/// What a notify did to a prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropChoice {
    /// Accepted: drop this many.
    Drop(u16),
    /// Dismissed.
    Cancel,
    /// The prompt's own (an edit, the Max button).
    Consumed,
}

/// Opens a centred modal box whose client is `client` (the dialog skin's
/// border around it).
pub(super) fn open_sized_box(
    tree: &mut Tree,
    name: &'static str,
    client: [Unit; 2],
) -> (FrameId, Rect) {
    let [left, top, right, bottom] = client_border(0);
    let size = [client[0] + left + right, client[1] + top + bottom];
    let screen = tree.rect(tree.root()).unwrap_or_default();
    let rect = Rect::new(
        ((screen.w - size[0]) * 0.5).trunc(),
        ((screen.h - size[1]) * 0.5).trunc(),
        size[0],
        size[1],
    );
    let window = window_frame::add_dialog(
        tree,
        tree.root(),
        rect,
        Box::new(Window::untitled()),
        true,
        (None, Some(name)),
    );
    (window, Rect::new(left, top, client[0], client[1]))
}

pub(super) fn button(
    tree: &mut Tree,
    parent: FrameId,
    key: StringKey,
    id: u32,
    at: Rect,
) -> FrameId {
    tree.add(
        parent,
        FrameSpec::new(
            at,
            Box::new(Button::new(
                LabelText::Client(TextSlot::new(key)),
                TextSource::Authored(id),
                ButtonSkin::Standard,
            )),
        ),
    )
}

/// The trade-protection confirm.
#[derive(Debug)]
pub struct DropConfirm {
    window: FrameId,
    label: FrameId,
    yes: FrameId,
    no: FrameId,
    /// The item.
    pub item: u32,
    /// The prompt's string id (`0x457` or `0x458`).
    pub text: u32,
}

impl DropConfirm {
    /// Opens the confirm with `text` (`0x457` or `0x458`) for `item`; its
    /// `{str1}` is empty until [`Self::set_prompt`].
    pub fn open(tree: &mut Tree, item: u32, prompt: u32) -> Self {
        let scale = *tree.scale();
        let line = super::screens::char_select::text_height(u32::MAX, &scale);
        let button_h = super::widgets::button::native_height(&scale);
        let client = dlg_msg::size([CONFIRM_BODY_W, line], 2, button_h);
        let (window, inner) = open_sized_box(tree, "DropConfirm", client);
        let (body, buttons) = dlg_msg::place(client, &[SLOT_YES, SLOT_NO], button_h);
        let at = |r: Rect| r.translate([inner.x, inner.y]);
        let label = tree.add(
            window,
            FrameSpec::new(
                at(body),
                Box::new(Label::new(
                    LabelText::Client(TextSlot::new(StringKey::Id(prompt))),
                    TextSource::Runtime,
                    u32::MAX,
                    0,
                    LayoutFlags(0),
                )),
            ),
        );
        tree.set_mouse_enabled(label, false);
        let slot = |s: u32| {
            buttons
                .iter()
                .find(|b| b.0 == s)
                .map_or(Rect::default(), |b| at(b.1))
        };
        let yes = button(
            tree,
            window,
            StringKey::Id(text::YES),
            text::YES,
            slot(SLOT_YES),
        );
        let no = button(
            tree,
            window,
            StringKey::Id(text::NO),
            text::NO,
            slot(SLOT_NO),
        );
        Self {
            window,
            label,
            yes,
            no,
            item,
            text: prompt,
        }
    }

    /// The prompt with the item named.
    pub fn set_prompt(&self, tree: &mut Tree, key: StringKey) {
        if let Some(l) = tree.control_mut::<Label>(self.label) {
            l.set_key(key);
        }
    }

    /// A notify: `Drop(1)` on Yes.
    pub fn notify(&self, n: Notify) -> Option<DropChoice> {
        match n {
            Notify::Activated(id) if id == self.yes => Some(DropChoice::Drop(1)),
            Notify::Activated(id) if id == self.no => Some(DropChoice::Cancel),
            _ => None,
        }
    }

    /// Closes the box.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }

    /// The `(Yes, No)` buttons, for a host's test of the answers.
    #[must_use]
    pub const fn buttons(&self) -> (FrameId, FrameId) {
        (self.yes, self.no)
    }
}
