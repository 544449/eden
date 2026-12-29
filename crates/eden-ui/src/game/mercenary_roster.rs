//! The mercenary hero registration, opened by `StoC InteractUi` kind 4. The
//! window shows; the host (`eden-cli`'s mercenary roster host) keeps the roster,
//! the picks and the two sends.
//!
//! | Here | What |
//! |---|---|
//! | [`MercenaryRosterWindow::open`] | the parts: remove (`93651`), cancel (`24`, not on the mobile interface), the personality spinner, register (`93650`), the preview, the info text, the personality text, the slot picker; the personality starts at 0, the slot at 0 |
//! | [`MercenaryRosterWindow::layout`] | the parts placed by `[GmView-MercenaryRoster]`, or `[GmView-MercenaryRosterMobile]` on the mobile interface |
//! | [`MercenaryRosterWindow::update`] | the slot's hero registered: the info text its name, the spinner and the cost hidden, register off, remove on; else the player registered in another slot: the info text `93733`, all off; else the info text `93734`, the spinner and the cost shown, register on, remove off |
//! | a slot | a doll on the hair stylist options' background ([`FaceTile`]), the selected one gold and framed |
//! | [`MercenaryRosterWindow::open_delete`] | the remove's delete box: the character delete box with `93646` (`char_delete::open_named`) |
//!
//! Divergences: a registered slot's face is the creation face doll of its appearance word in
//! the mercenary's five armour pieces (the client's option doll; Eden's camera is the creation
//! face's); the mobile column holds two slots a row (OURS); the delete box's prompt is placed
//! at its stand-in size.

use eden_client::CharacterName;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::forms::plain::PlainForms;
use super::guild_window::parts::form_rect;
use super::hair_stylist::{
    FaceTile, PreviewGround, add, button, clip_in, compact, face_scene, label, lift_in, open_dialog,
};
use super::inventory::gold::{SpinArrows, spin};
use super::screens::char_delete::{self, DeleteIds};
use super::screens::char_select::NameGuard;
use super::skills_window::parts::BorderBox;
use super::viewport::ViewportFrame;
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::scroll_bar::BAR_WIDTH;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::client_border;
use super::{FrameId, Notify, Rect, Tree, Unit, ViewportId};

/// The dialog's index.
pub const DIALOG_INDEX: u32 = 24;
/// The dialog's window code.
pub const DIALOG_CODE: u32 = 0x2b;
/// The dialog's style bits.
pub const WINDOW_STYLE: u32 = 0x141;
/// The dialog's title.
pub const TITLE: u32 = 93_655;
/// `[GmView-Dialog] MercenaryRoster = 60,60,500,590,lt,500,590`.
pub const DEFAULT_RECT: Rect = Rect::new(60.0, 60.0, 500.0, 590.0);
/// The same row's `SizeMin`: the least size.
pub const MIN_SIZE: [Unit; 2] = [500.0, 590.0];
/// The preview doll's 3D scene (Eden's number).
pub const MERC_DOLL: ViewportId = ViewportId(0x2600);
/// The most slots: the three slot features' totals, at most 8.
pub const MAX_SLOTS: usize = 8;
/// The personalities the spinner wraps through.
pub const PERSONALITIES: usize = text::PERSONALITY.len();
/// The form, and the form on the mobile interface.
const FORM: &str = "GmView-MercenaryRoster";
const FORM_MOBILE: &str = "GmView-MercenaryRosterMobile";
/// The mobile column's slots a row (OURS).
const MOBILE_COLUMNS: usize = 2;

/// The client's texts.
pub mod text {
    /// The register button.
    pub const REGISTER: u32 = 93_650;
    /// The remove button.
    pub const REMOVE: u32 = 93_651;
    /// The cancel button.
    pub const CANCEL: u32 = 24;
    /// The info text while the player is registered in another slot.
    pub const TAKEN: u32 = 93_733;
    /// The info text on a slot the player may register in.
    pub const OPEN: u32 = 93_734;
    /// The delete box's prompt, the name as `%str1%`.
    pub const DELETE_PROMPT: u32 = 93_646;
    /// The personality text, by the spinner's index.
    pub const PERSONALITY: [u32; 14] = [
        93_735, 93_751, 93_767, 93_783, 93_799, 93_815, 93_831, 93_847, 93_863, 93_879, 93_927,
        93_943, 93_895, 93_911,
    ];
}

/// Slot `slot`'s face scene: the creation scenes past the hair stylist's
/// four strips.
#[must_use]
pub const fn slot_scene(slot: usize) -> usize {
    face_scene(4, slot)
}

/// What the selected slot allows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlotState {
    /// A mercenary is registered there: Remove.
    Registered,
    /// The player is registered in another slot: nothing.
    Taken,
    /// Free, the player not registered: the personality and Register.
    #[default]
    Open,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MercView {
    /// Each slot's registered state (at most [`MAX_SLOTS`]).
    pub slots: Vec<bool>,
    /// The selected slot.
    pub selected: usize,
    /// The selected slot's state.
    pub state: SlotState,
    /// The personality index (`0..PERSONALITIES`).
    pub personality: usize,
}

/// What the window reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MercNotify {
    /// A slot picked.
    Pick(usize),
    /// The spinner: the top arrow (`true`) or the bottom one.
    Personality(bool),
    /// Register.
    Register,
    /// Remove (opens the delete box).
    Remove,
    /// The delete box's edit changed.
    DeleteTyped,
    /// The delete box's Delete.
    DeleteConfirm,
    /// The delete box's Cancel or Escape.
    DeleteCancel,
    /// Cancel or the close box.
    Close,
}

/// The open window.
#[derive(Debug)]
pub struct MercenaryRosterWindow {
    /// The window.
    pub window: FrameId,
    preview_ground: FrameId,
    preview_box: FrameId,
    /// The preview.
    pub preview: FrameId,
    /// The slot picker's view.
    pub picker: FrameId,
    /// Slot `i`'s frame.
    pub tiles: Vec<FrameId>,
    /// The personality spinner.
    pub spinner: FrameId,
    /// The register button.
    pub register: FrameId,
    /// The remove button.
    pub remove: FrameId,
    /// Cancel (hidden on the mobile interface: the mobile form has none).
    pub cancel: FrameId,
    /// The info text.
    pub info: FrameId,
    /// The personality text.
    pub cost: FrameId,
    /// The open delete box.
    pub delete: Option<DeleteIds>,
    view: MercView,
    forms: Option<UiForms>,
}

/// Eden's own layout, for a run without the game's archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[GmView-MercenaryRoster] 480 550
100 RosterPicker
34 Preview:290 InfoText
32 Preview:290 SpinnerChatter:16 CostText
* Preview:290
28 . Random:115 Apply:115 Cancel:115
[GmView-MercenaryRosterMobile] 620 350
34 RosterPicker:200 Preview InfoText:170
32 RosterPicker:200 Preview SpinnerChatter:16 CostText:148
* RosterPicker:200 Preview .:170
28 RosterPicker:200 Preview Random:170
28 RosterPicker:200 Preview Apply:170",
);

/// The window's frame size by `form`: the dialog row's, or the mobile form's
/// plus the border.
fn wanted(forms: &UiForms, form: &'static str) -> [Unit; 2] {
    let [left, top, right, bottom] = client_border(WINDOW_STYLE);
    match forms.form(form).filter(|_| form == FORM_MOBILE) {
        Some(f) => {
            let [w, h] = f.def_size.map(Unit::from);
            [w + left + right, h + top + bottom]
        }
        None => [DEFAULT_RECT.w, DEFAULT_RECT.h],
    }
}

/// The next personality index: the top arrow one up, the bottom one down,
/// wrapping over the table.
#[must_use]
pub const fn next_personality(index: usize, up: bool) -> usize {
    let last = PERSONALITIES - 1;
    if up {
        if index >= last {
            0
        } else {
            index.saturating_add(1)
        }
    } else if index == 0 || index > last {
        last
    } else {
        index.saturating_sub(1)
    }
}

impl MercenaryRosterWindow {
    /// Opens the window at its dialog row's place (on the mobile interface
    /// at the mobile form's size) showing `view`; `name` is the selected
    /// registered slot's name.
    pub fn open(
        tree: &mut Tree,
        forms_given: Option<&UiForms>,
        view: &MercView,
        name: Option<&CharacterName>,
    ) -> Self {
        let mobile = compact(tree, MIN_SIZE);
        let window = open_dialog(
            tree,
            (DEFAULT_RECT, MIN_SIZE),
            PLAIN
                .or(forms_given, FORM)
                .form(FORM_MOBILE)
                .filter(|_| mobile)
                .map(|form| form.def_size.map(Unit::from)),
            (WINDOW_STYLE, TITLE),
            (DIALOG_CODE, "MercenaryRoster"),
        );
        let preview_ground = add(tree, window, Box::new(PreviewGround::new()));
        tree.set_mouse_enabled(preview_ground, false);
        let preview = add(tree, window, Box::new(ViewportFrame::new(MERC_DOLL, true)));
        let preview_box = add(tree, window, Box::new(BorderBox));
        tree.set_mouse_enabled(preview_box, false);
        let picker = if mobile {
            add(tree, window, Box::new(ScrollView::new(0.0)))
        } else {
            add(tree, window, Box::new(ScrollView::horizontal(0.0)))
        };
        let tiles = (0..MAX_SLOTS)
            .map(|i| add(tree, picker, Box::new(FaceTile::new(slot_scene(i)))))
            .collect();
        let spinner = add(tree, window, Box::new(SpinArrows::default()));
        let register = button(tree, window, text::REGISTER);
        let remove = button(tree, window, text::REMOVE);
        let cancel = button(tree, window, text::CANCEL);
        let info = label(tree, window, StringKey::Id(text::OPEN));
        let cost = label(tree, window, StringKey::Id(text::PERSONALITY[0]));
        let mut out = Self {
            window,
            preview_ground,
            preview_box,
            preview,
            picker,
            tiles,
            spinner,
            register,
            remove,
            cancel,
            info,
            cost,
            delete: None,
            view: MercView::default(),
            forms: forms_given.filter(|f| f.form(FORM).is_some()).cloned(),
        };
        out.update(tree, view, name);
        out.layout(tree);
        tree.raise_top_level(window);
        out
    }

    /// Projects `view`; `name` is the selected registered slot's name.
    pub fn update(&mut self, tree: &mut Tree, view: &MercView, name: Option<&CharacterName>) {
        for (i, &id) in self.tiles.iter().enumerate() {
            tree.set_visible(id, i < view.slots.len());
            if let Some(t) = tree.control_mut::<FaceTile>(id) {
                t.set_selected(i == view.selected);
                t.set_face(view.slots.get(i).copied().unwrap_or(false));
            }
        }
        if let Some(l) = tree.control_mut::<Label>(self.info) {
            match (view.state, name) {
                (SlotState::Registered, Some(name)) => l.set_authored(name.as_str_for_glyph()),
                (SlotState::Registered, None) => l.set_authored(""),
                (SlotState::Taken, _) => l.set_key(StringKey::Id(text::TAKEN)),
                (SlotState::Open, _) => l.set_key(StringKey::Id(text::OPEN)),
            }
        }
        let personality = text::PERSONALITY
            .get(view.personality)
            .copied()
            .unwrap_or(text::PERSONALITY[0]);
        if let Some(l) = tree.control_mut::<Label>(self.cost) {
            l.set_key(StringKey::Id(personality));
        }
        let open = view.state == SlotState::Open;
        tree.set_visible(self.spinner, open);
        tree.set_visible(self.cost, open);
        tree.set_enabled(self.register, open);
        tree.set_enabled(self.remove, view.state == SlotState::Registered);
        let relayout = view.slots.len() != self.view.slots.len();
        self.view = view.clone();
        if relayout {
            self.layout(tree);
        }
    }

    /// Places the parts by `[GmView-MercenaryRoster]`
    /// (`[GmView-MercenaryRosterMobile]` on the mobile interface); the slots
    /// side by side, square, as high as the picker less its bar (on the
    /// mobile interface two a row down the column).
    #[allow(clippy::cast_precision_loss, reason = "at most 8 slots")]
    pub fn layout(&self, tree: &mut Tree) {
        let forms = PLAIN.or(self.forms.as_ref(), FORM);
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let mobile = compact(tree, MIN_SIZE);
        let form = if mobile && forms.form(FORM_MOBILE).is_some() {
            FORM_MOBILE
        } else {
            FORM
        };
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let body = Rect::new(
            left,
            top,
            (frame.w - left - right).max(0.0),
            (frame.h - top - bottom).max(0.0),
        );
        let root = tree.scale().screen;
        // OURS: a window the screen held smaller than its form places the
        // form's parts shrunk by the same share (the client's form keeps its
        // size), so none lies past the window.
        let want = wanted(forms, form);
        let k = (frame.w / want[0]).min(frame.h / want[1]).clamp(0.0, 1.0);
        let form_size = [
            (want[0] - left - right).max(0.0),
            (want[1] - top - bottom).max(0.0),
        ];
        let at = |r: Rect| {
            clip_in(
                Rect::new(body.x + r.x * k, body.y + r.y * k, r.w * k, r.h * k),
                body,
            )
        };
        let rect_of =
            |ctl: &'static str| form_rect(forms, form, ctl, form_size, [0.0; 2], root).map(at);
        let button_h = super::widgets::button::native_height(tree.scale());
        for (ctl, id) in [
            ("Preview", self.preview_ground),
            ("Preview", self.preview),
            ("Preview", self.preview_box),
            ("InfoText", self.info),
            ("CostText", self.cost),
            ("SpinnerChatter", self.spinner),
        ] {
            if let Some(r) = rect_of(ctl) {
                tree.set_rect(id, r);
            }
        }
        for (ctl, id) in [
            ("Random", self.register),
            ("Apply", self.remove),
            ("Cancel", self.cancel),
        ] {
            let r = rect_of(ctl);
            tree.set_visible(id, r.is_some());
            if let Some(r) = r {
                tree.set_rect(id, lift_in(Rect::new(r.x, r.y, r.w, button_h), body));
            }
        }
        let Some(r) = rect_of("RosterPicker") else {
            return;
        };
        tree.set_rect(self.picker, r);
        let count = self.view.slots.len();
        if mobile {
            let side = ((r.w - BAR_WIDTH) / MOBILE_COLUMNS as Unit).max(0.0);
            for (i, &id) in self.tiles.iter().enumerate() {
                let (row, col) = (
                    i.checked_div(MOBILE_COLUMNS).unwrap_or(0),
                    i.checked_rem(MOBILE_COLUMNS).unwrap_or(0),
                );
                tree.set_rect(
                    id,
                    Rect::new(col as Unit * side, row as Unit * side, side, side),
                );
            }
            let rows = count.div_ceil(MOBILE_COLUMNS);
            if let Some(v) = tree.control_mut::<ScrollView>(self.picker) {
                v.set_content_height(rows as Unit * side);
                v.fit(Rect::new(0.0, 0.0, r.w, r.h));
            }
        } else {
            let side = (r.h - BAR_WIDTH).max(0.0);
            for (i, &id) in self.tiles.iter().enumerate() {
                tree.set_rect(id, Rect::new(i as Unit * side, 0.0, side, side));
            }
            if let Some(v) = tree.control_mut::<ScrollView>(self.picker) {
                v.set_content_width(count as Unit * side);
                v.fit(Rect::new(0.0, 0.0, r.w, r.h));
            }
        }
    }

    /// Opens the delete box over `name` (the remove's), unless one is open.
    pub fn open_delete(&mut self, tree: &mut Tree, name: CharacterName) {
        if self.delete.is_none() {
            let d = char_delete::open_named(tree, text::DELETE_PROMPT, name, None);
            self.delete = Some(d);
        }
    }

    /// Whether the delete box's typed text passes `guard` against `name`
    /// (`CharacterName::matches_typed`, handed in: it lives in
    /// `eden-client`); `false` without the box. Delete enables by it.
    pub fn delete_passes(&self, tree: &mut Tree, name: &CharacterName, guard: NameGuard) -> bool {
        let Some(d) = self.delete else {
            return false;
        };
        let pass = tree
            .control_mut::<EditBox>(d.edit)
            .is_some_and(|e| guard(name, e.typed_units()));
        tree.set_enabled(d.delete, pass);
        pass
    }

    /// Closes the delete box (its frames and edit buffer drop now).
    pub fn close_delete(&mut self, tree: &mut Tree) {
        if let Some(d) = self.delete.take() {
            tree.remove(d.window);
        }
    }

    /// `n` as the window's or its delete box's; `None` when not theirs.
    pub fn notify(&self, n: Notify) -> Option<MercNotify> {
        if let Some(d) = self.delete {
            match n {
                Notify::EditChanged(id) if id == d.edit => return Some(MercNotify::DeleteTyped),
                Notify::Activated(id) if id == d.delete => {
                    return Some(MercNotify::DeleteConfirm);
                }
                Notify::Activated(id) if id == d.cancel => return Some(MercNotify::DeleteCancel),
                Notify::EscapeClosed(id) if id == d.window => {
                    return Some(MercNotify::DeleteCancel);
                }
                _ => {}
            }
        }
        Some(match n {
            Notify::Activated(id) if id == self.register => MercNotify::Register,
            Notify::Activated(id) if id == self.remove => MercNotify::Remove,
            Notify::Activated(id) if id == self.cancel => MercNotify::Close,
            Notify::CloseClicked(id) if id == self.window => MercNotify::Close,
            Notify::Selected { id, index } if id == self.spinner => {
                MercNotify::Personality(index == spin::UP)
            }
            Notify::Activated(id) => MercNotify::Pick(self.tiles.iter().position(|&t| t == id)?),
            _ => return None,
        })
    }

    /// Closes the window and its delete box.
    pub fn close(mut self, tree: &mut Tree) {
        self.close_delete(tree);
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
