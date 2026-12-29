//! The unclaimed items dialog (bag slot
//! [`UNCLAIMED_SLOT`](super::storage::UNCLAIMED_SLOT)) with Accept All, on the
//! desktop interface.
//!
//! | Here | What |
//! |---|---|
//! | [`UnclaimedWindow::open`] | the dialog: a close box, caption and pin, not resizable, title [`TITLE`], `[GmView-Dialog]` `764,150 198×228 rt`; one item slot per slot of the bag, then Accept All ([`ACCEPT_ALL`]) placed by form [`FORM`] |
//! | [`slot_rect`] | rows of [`COLUMNS`] slots 39×48 at x `0, 41, 82, 123`, each row 50 under the last |
//! | [`UnclaimedNotify::AcceptAll`] | Accept All, while an item is left → the move-all order on the unclaimed bag |
//! | [`UnclaimedWindow::update`] | an item leaving the bag empties its slot; the last one leaving closes the dialog (the host closes it) |
//! | the slots | the bag pages' item slots: a drag of the item out (travel² ≥ 9, the drag image, the source light, the accept / refuse cursor), the open hand over an item, the item tip; the slots take no drop |
//! | [`UnclaimedNotify::Drop`] | the item dropped elsewhere: the target's drop (a bag slot moves it there) |
//! | the host (`eden-cli`) | on each map, the dialog shows when the unclaimed bag holds an item |
//!
//! A double click or a right click on a slot does nothing.
//!
//! The mobile interface shows the bag in the inventory's page instead
//! (`storage::StorageWindow::open_in`). The dialog keeps no open state and
//! does not follow item adds: what arrives later shows only after the next map.
//! Assumed: the `[GmView-Dialog]` size is the frame's, the form's design size
//! the client area's (Accept All then stands 2 past its right edge, as the form
//! writes it).

use eden_client::ui_forms::UiForms;

use super::super::forms::plain::PlainForms;
use super::super::forms::{SafeZone, place_form};
use super::super::layout::{DIALOG_DESIGN, WindowKey, dialog_default, frame_flags};
use super::super::text::LabelText;
use super::super::widgets::button::{self, Button, ButtonSkin};
use super::super::widgets::window_frame::{Window, add_window, client_border};
use super::super::window_styles::WindowKind;
use super::super::{FrameId, FrameSpec, Nonclient, Notify, Rect, TextSource, Tree, Unit};
use super::{BagAction, BagFrame, BagView, ROW_PITCH, SLOT_PITCH, SLOT_SIZE, hovered_page_item};

/// The dialog's title ("Unclaimed Items").
pub const TITLE: u32 = 0x322;
/// Accept All's label.
pub const ACCEPT_ALL: u32 = 0x323;
/// The dialog's window code.
pub const CHILD_CODE: u32 = 0x27;
/// The dialog's frame name and `[GmView-Dialog]` key.
pub const FRAME_NAME: &str = "InvAuxiliary";
/// The children's form.
pub const FORM: &str = "Inventory-Aux";
/// The dialog's style bits.
pub const WINDOW_STYLE: u32 = 0x141;
/// The `[GmView-Dialog]` rect at 1024 × 768 (locks `rt`).
pub const DEFAULT_RECT: Rect = Rect::new(764.0, 150.0, 198.0, 228.0);
/// The preference window.
pub const PREF_WINDOW: WindowKey = WindowKey(0x45);
/// Slots in a row.
pub const COLUMNS: usize = 4;
/// Accept All's frame name in [`FORM`].
const ACCEPT_NAME: &str = "AcceptAll";

/// Eden's own layout, for a run without the archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[Inventory-Aux] 190 200
*
30 . AcceptAll~:110",
);

/// Slot `i`'s rect in the client area.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::integer_division,
    reason = "a bag's few slots, in whole rows and columns"
)]
pub fn slot_rect(i: usize) -> Rect {
    let (row, col) = (i / COLUMNS, i % COLUMNS);
    Rect::new(
        col as Unit * SLOT_PITCH,
        row as Unit * ROW_PITCH,
        SLOT_SIZE[0],
        SLOT_SIZE[1],
    )
}

/// What [`UnclaimedWindow::notify`] made of a notify.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UnclaimedNotify {
    /// Not the dialog's.
    Pass(Notify),
    /// Accept All: the move-all order on bag slot
    /// [`UNCLAIMED_SLOT`](super::storage::UNCLAIMED_SLOT).
    AcceptAll,
    /// Slot `slot`'s item dragged out and dropped at `point` (absolute).
    Drop {
        /// The slot.
        slot: usize,
        /// Where.
        point: [Unit; 2],
    },
    /// A slot's notify the dialog does not handle (a click, a double
    /// click, a right click).
    Consumed,
}

/// The open dialog.
#[derive(Debug)]
pub struct UnclaimedWindow {
    /// The dialog.
    pub window: FrameId,
    /// The slots: a bag page without header, a drag source only.
    slots: FrameId,
    /// Accept All.
    accept: FrameId,
}

impl UnclaimedWindow {
    /// Shows the dialog over the unclaimed bag `view`.
    #[must_use]
    pub fn open(tree: &mut Tree, forms_given: Option<&UiForms>, view: &BagView) -> Self {
        let screen = tree.scale().screen;
        let size = [DEFAULT_RECT.w, DEFAULT_RECT.h];
        let flags = frame_flags::RIGHT | frame_flags::TOP;
        let rect = dialog_default(DEFAULT_RECT, flags, DIALOG_DESIGN, screen, size);
        let window = add_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
            Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, client_border(WINDOW_STYLE)[1]),
                WindowKind::Dialog(CHILD_CODE),
                [0.0, 0.0],
            ),
            Some(CHILD_CODE),
            FRAME_NAME,
        );
        tree.anchor_window(window, PREF_WINDOW, flags);
        let mut page = BagFrame::new(false);
        page.cols = u32::try_from(COLUMNS).unwrap_or(u32::MAX);
        page.no_target = true;
        page.inset = 0.0;
        let slots = tree.add(window, FrameSpec::new(Rect::default(), Box::new(page)));
        let h = button::native_height(tree.scale());
        let accept = tree.add(
            window,
            FrameSpec::new(
                Rect::new(0.0, 0.0, 0.0, h),
                Box::new(Button::new(
                    LabelText::client(ACCEPT_ALL),
                    TextSource::Authored(ACCEPT_ALL),
                    ButtonSkin::Standard,
                )),
            ),
        );
        tree.set_identity(accept, Some(0), Some(ACCEPT_NAME));
        tree.raise_top_level(window);
        let mut out = Self {
            window,
            slots,
            accept,
        };
        out.update(tree, view);
        out.layout(tree, forms_given);
        out
    }

    /// The bag's slots now.
    pub fn update(&mut self, tree: &mut Tree, view: &BagView) {
        if let Some(s) = tree.control_mut::<BagFrame>(self.slots) {
            s.bag.clone_from(view);
            // A slot whose item left ends its drag.
            if s.press
                .is_some_and(|(i, ..)| view.slots.get(i).is_none_or(Option::is_none))
            {
                s.press = None;
                s.dragging = false;
            }
        }
    }

    /// The children placed: the slots over the client area (slot 0 at its
    /// origin), Accept All by [`FORM`]. Call again after a scale change.
    pub fn layout(&self, tree: &mut Tree, forms_given: Option<&UiForms>) {
        let [left, top, _, _] = client_border(WINDOW_STYLE);
        let [w, h] = tree.content_size(self.window);
        tree.set_rect(self.slots, Rect::new(left, top, w, h));
        let bh = button::native_height(tree.scale());
        if let Some(r) = tree.rect(self.accept) {
            tree.set_rect(self.accept, Rect::new(r.x, r.y, r.w, bh));
        }
        let forms = PLAIN.or(forms_given, FORM);
        // Every control of the form is a child here: it places.
        let _ = place_form(tree, self.window, forms, FORM, SafeZone::NONE);
    }

    /// Accept All's press, or a slot's.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> UnclaimedNotify {
        match n {
            Notify::Activated(id) if id == self.accept => UnclaimedNotify::AcceptAll,
            Notify::Activated(id) if id == self.slots => {
                let action = tree
                    .control_mut::<BagFrame>(id)
                    .and_then(|f| f.action.take());
                match action {
                    Some(BagAction::Drop(slot, point)) => UnclaimedNotify::Drop { slot, point },
                    _ => UnclaimedNotify::Consumed,
                }
            }
            other => UnclaimedNotify::Pass(other),
        }
    }

    /// The slots' page (a drag source for the bag pages' feedback).
    #[must_use]
    pub const fn page(&self) -> FrameId {
        self.slots
    }

    /// The occupied slot under the pointer and its absolute rect (the item
    /// tip).
    pub fn hovered_slot(&self, tree: &mut Tree) -> Option<(usize, Rect)> {
        hovered_page_item(tree, self.slots)
    }

    /// Accept All (its frame).
    #[must_use]
    pub const fn accept(&self) -> FrameId {
        self.accept
    }

    /// Closes the dialog.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
