//! The forced rename, which character select opens over a card whose error is `0x6b`
//! instead of playing it.
//!
//! - [`RenameDialog::open`]: Cancel (string `0x1bc`), OK (`0x1bd`, the default), the name edit and
//!   the text (string `0x1be`) with the old name
//! - [`RenameDialog::notify`]: Cancel closes; OK sends the edit's text in a rename `(old, new)`
//!   (`CtoA 42`), with a wait box
//!
//! Assumed: OK is enabled while the typed name passes the creation screen's
//! rules; the layout: the message, the edit and the two buttons stacked in a
//! 400-wide box, centred; the wait box is not shown (the answer's `AtoC 3`
//! comes back at once on a live link).

use std::sync::Arc;

use eden_client::pregame::PregameCharacters;

use super::super::layout::{FramePosition, frame_flags};
use super::super::text::{self as game_ui_text, LabelText, LayoutFlags, SlotValue, TextRequest};
use super::super::widgets::button;
use super::super::widgets::edit_box::{EditBox, EditStyle};
use super::super::widgets::window_frame::{self, Window, client_border};
use super::super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};
use super::anchored_button;
use super::char_create::name_rules;
use super::char_select::text_height;

/// The window's code under the screen frame.
pub const CODE: u32 = 0x15;
/// Cancel's label.
pub const CANCEL: u32 = 0x1bc;
/// OK's label (the rename).
pub const OK: u32 = 0x1bd;
/// The message: `%str1%` the old name.
pub const MESSAGE: u32 = 0x1be;
/// The paid rename's text,
/// shown here in the old name's place.
pub const PAID_MESSAGE: u32 = 0x155eb;
/// Cancel's button style.
pub const CANCEL_STYLE: u32 = 0x44_2300;
/// OK's button style.
pub const OK_STYLE: u32 = 0x44_4300;
/// The edit's style (the creation screen's name edit).
const EDIT_STYLE: u32 = super::char_create::name::EDIT_STYLE;
/// Assumed client width.
pub const WIDTH: Unit = 400.0;
/// Assumed trims.
const PAD: Unit = 10.0;
const BUTTON_MIN_W: Unit = 120.0;

/// What a notify did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameEvent {
    /// OK: rename to the typed name ([`RenameDialog::typed_units`]).
    Rename,
    /// Cancel: closed with no rename.
    Cancel,
}

/// The message: `0x1be` with the old name in `%str1%`, read through the card
/// (the glyph read-out at the draw).
#[derive(Debug)]
struct OldNameLine {
    id: u32,
    text: LabelText,
    roster: Arc<PregameCharacters>,
    slot: usize,
}

impl Control for OldNameLine {
    fn kind(&self) -> &'static str {
        "rename_message"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Authored(self.id)
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(card) = self.roster.characters().get(self.slot) else {
            return;
        };
        let Some((now, generation)) = self.text.resolve(res) else {
            return;
        };
        let slots = [SlotValue::Glyphs(card.name.as_str_for_glyph())];
        let req = TextRequest {
            text: now.rich(),
            rect: view.rect,
            style: u32::MAX,
            extra_effects: 0,
            colour: None,
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        game_ui_text::frame_text(out, res, &req, view);
    }
}

/// The open dialog.
#[derive(Debug)]
pub struct RenameDialog {
    /// The window.
    pub window: FrameId,
    message: FrameId,
    /// The name edit.
    pub edit: FrameId,
    /// OK.
    pub ok: FrameId,
    /// Cancel.
    pub cancel: FrameId,
    /// The roster card being renamed.
    slot: usize,
    /// The paid rename (`CtoA 55`) rather than the forced one.
    paid: bool,
}

impl RenameDialog {
    /// The rename frame under `parent` for roster card `slot` of `roster`.
    pub fn open(
        tree: &mut Tree,
        parent: FrameId,
        roster: Arc<PregameCharacters>,
        slot: usize,
    ) -> Self {
        Self::open_as(tree, parent, roster, slot, false)
    }

    /// [`Self::open`], or with `paid` the paid
    /// rename (the same Cancel `0x1bc` / OK `0x1bd` buttons and name edit, its text
    /// `0x155eb`). Not built: its other texts (`0x155ea` with the count, `0x155ec`)
    /// and the Yes/No confirmation (`0x156cb`) before the send.
    pub fn open_as(
        tree: &mut Tree,
        parent: FrameId,
        roster: Arc<PregameCharacters>,
        slot: usize,
        paid: bool,
    ) -> Self {
        let message_id = if paid { PAID_MESSAGE } else { MESSAGE };
        let window = window_frame::add_dialog(
            tree,
            parent,
            Rect::default(),
            Box::new(Window::untitled()),
            true,
            (Some(CODE), None),
        );
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let message = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(OldNameLine {
                    id: message_id,
                    text: LabelText::client(message_id),
                    roster,
                    slot,
                }),
            ),
            flags,
        );
        tree.set_identity(message, Some(5), None);
        tree.set_mouse_enabled(message, false);
        let mut e = EditBox::new();
        e.set_style(EditStyle::from_bits(EDIT_STYLE));
        // No character limit of its own, as the client's name box: the name
        // rules refuse a name that is too long.
        let edit = tree.add_anchored(window, FrameSpec::new(Rect::default(), Box::new(e)), flags);
        tree.set_identity(edit, Some(4), None);
        let cancel = anchored_button(tree, window, CANCEL, CANCEL_STYLE, 0);
        let ok = anchored_button(tree, window, OK, OK_STYLE, 1);
        tree.raise_top_level(window);
        tree.set_key_focus(Some(edit));
        let dialog = Self {
            window,
            message,
            edit,
            ok,
            cancel,
            slot,
            paid,
        };
        dialog.layout(tree);
        dialog.update_buttons(tree);
        dialog
    }

    /// The roster card it renames.
    #[must_use]
    pub const fn slot(&self) -> usize {
        self.slot
    }

    /// Whether it is the paid rename (`CtoA 55`).
    #[must_use]
    pub const fn paid(&self) -> bool {
        self.paid
    }

    /// Centres the box and stacks the message, the edit and the buttons.
    pub fn layout(&self, tree: &mut Tree) {
        let scale = *tree.scale();
        let line = text_height(u32::MAX, &scale);
        let label = [0.0, line];
        let ok = button::native_size(label, OK_STYLE, 0.0);
        let cancel = button::native_size(label, CANCEL_STYLE, 0.0);
        let btn = [ok[0].max(cancel[0]).max(BUTTON_MIN_W), ok[1].max(cancel[1])];
        let message = Rect::new(PAD, PAD, WIDTH - 2.0 * PAD, 3.0 * line);
        let edit = Rect::new(PAD, message.bottom() + PAD, WIDTH - 2.0 * PAD, line + 6.0);
        let h = edit.bottom() + 2.0 * PAD + btn[1];
        let cancel_r = Rect::new(WIDTH - btn[0], h - btn[1], btn[0], btn[1]);
        let ok_r = Rect::new(cancel_r.x - btn[0], h - btn[1], btn[0], btn[1]);
        let size = [WIDTH, h];
        let [left, top, right, bottom] = client_border(0);
        let [w, wh] = [WIDTH + left + right, h + top + bottom];
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let rect = Rect::new(
            ((screen.w - w) * 0.5).trunc(),
            ((screen.h - wh) * 0.5).trunc(),
            w,
            wh,
        );
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let root = tree.content_size(tree.root());
        tree.set_position(self.window, FramePosition::from_rect(rect, root, flags));
        for (id, r) in [
            (self.message, message),
            (self.edit, edit),
            (self.ok, ok_r),
            (self.cancel, cancel_r),
        ] {
            tree.set_position(id, FramePosition::from_rect(r, size, flags));
        }
    }

    /// The typed name's units (content: never logged).
    #[must_use]
    pub fn typed_units(&self, tree: &mut Tree) -> Option<Vec<u16>> {
        let edit = tree.control_mut::<EditBox>(self.edit)?;
        Some(edit.typed_units().to_vec())
    }

    /// OK while the typed name passes the rules.
    pub fn update_buttons(&self, tree: &mut Tree) {
        let valid = tree
            .control_mut::<EditBox>(self.edit)
            .is_some_and(|e| name_rules::validate_character_name(e.typed_units()).valid());
        tree.set_enabled(self.ok, valid);
    }

    /// A notify: OK disables both buttons and asks for the rename; Cancel asks
    /// to close. An edit change updates OK.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> Option<RenameEvent> {
        match n {
            Notify::Activated(id) if id == self.ok => {
                tree.set_enabled(self.ok, false);
                tree.set_enabled(self.cancel, false);
                Some(RenameEvent::Rename)
            }
            Notify::Activated(id) if id == self.cancel => Some(RenameEvent::Cancel),
            _ => {
                // While a rename is waiting on its answer (Cancel disabled by
                // OK), an edit change does not bring OK back for a second one.
                if tree.is_enabled(self.cancel) {
                    self.update_buttons(tree);
                }
                None
            }
        }
    }

    /// A refused rename: the buttons come back (the client shows the error
    /// box and keeps the dialog).
    pub fn refused(&self, tree: &mut Tree) {
        tree.set_enabled(self.cancel, true);
        self.update_buttons(tree);
    }

    /// Whether `n` is the dialog's (its buttons or its edit).
    #[must_use]
    pub fn owns(&self, n: Notify) -> bool {
        matches!(n, Notify::Activated(id) if id == self.ok || id == self.cancel)
            || matches!(n, Notify::EditChanged(id) if id == self.edit)
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::{RenameDialog, RenameEvent};
    use crate::game::{Notify, Tree};
    use std::sync::Arc;

    /// The dialog over an account with no characters.
    fn open() -> (Tree, RenameDialog) {
        let mut t = crate::game::test_support::stepped_tree([1024, 768]);
        let root = t.root();
        let roster = Arc::new(eden_client::pregame::PregameCharacters::from_login(
            2,
            8,
            Vec::new(),
        ));
        let d = RenameDialog::open(&mut t, root, roster, 0);
        (t, d)
    }

    /// OK starts disabled (nothing typed), Cancel asks to close, OK asks for
    /// the rename and disables both; a refusal brings Cancel back.
    #[test]
    fn ok_waits_for_a_valid_name_and_cancel_closes() {
        let (mut t, d) = open();
        assert!(!t.is_enabled(d.ok), "nothing typed");
        assert_eq!(
            d.notify(&mut t, Notify::Activated(d.cancel)),
            Some(RenameEvent::Cancel)
        );
        t.set_enabled(d.ok, true);
        assert_eq!(
            d.notify(&mut t, Notify::Activated(d.ok)),
            Some(RenameEvent::Rename)
        );
        assert!(!t.is_enabled(d.ok) && !t.is_enabled(d.cancel));
        d.refused(&mut t);
        assert!(t.is_enabled(d.cancel));
        assert_eq!(d.typed_units(&mut t), Some(Vec::new()));
    }

    /// A valid name of the longest length the rules allow (19) goes in
    /// whole and OK is enabled. Fails with a 19-count limit on the box: it
    /// holds 18 units.
    #[test]
    fn a_19_character_name_can_be_typed() {
        use crate::game::widgets::edit_box::EditBox;
        let (mut t, d) = open();
        let name: Vec<u16> = "Abcdefghi Jklmnopqr".encode_utf16().collect();
        assert_eq!(name.len(), 19);
        if let Some(e) = t.control_mut::<EditBox>(d.edit) {
            let _ = e.set_text(&name);
        }
        assert_eq!(d.typed_units(&mut t), Some(name));
        d.update_buttons(&mut t);
        assert!(t.is_enabled(d.ok));
    }

    /// While a rename waits on its answer, an edit change leaves OK
    /// disabled. Fails if every edit change updates OK: a valid name brings
    /// it back and a second rename can be sent.
    #[test]
    fn an_edit_change_while_waiting_keeps_ok_disabled() {
        use crate::game::widgets::edit_box::EditBox;
        let (mut t, d) = open();
        let name: Vec<u16> = "Valid Name".encode_utf16().collect();
        if let Some(e) = t.control_mut::<EditBox>(d.edit) {
            let _ = e.set_text(&name);
        }
        d.update_buttons(&mut t);
        assert!(t.is_enabled(d.ok), "a valid name");
        assert_eq!(
            d.notify(&mut t, Notify::Activated(d.ok)),
            Some(RenameEvent::Rename)
        );
        assert_eq!(d.notify(&mut t, Notify::EditChanged(d.edit)), None);
        assert!(!t.is_enabled(d.ok), "still waiting");
        d.refused(&mut t);
        assert!(t.is_enabled(d.ok), "back after the refusal");
    }
}
