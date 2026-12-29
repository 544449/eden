//! The battle guide: a floating dialog (`PartyBattle`), shown to a party's leader in a guild hall
//! while the party is registered for a battle. The window shows the rows and reports what was
//! pressed; the host keeps the registration and sends.
//!
//! - [`BattleGuide::open`]: accept, Cancel, Tournament Information, the recipient's edit
//!   ([`NAME_MAX`]) and its label, the list with its box.
//! - [`BattleGuide::layout`]: Cancel, accept, then Tournament Information at the bottom right, each
//!   its label's width and at least [`BUTTON_W`]; [`GAP`] above them the label and the edit, as
//!   high as the higher of the two, [`LABEL_GAP`] between them; [`GAP`] above, the list's box
//!   ([`BorderBox`]) takes the rest, the list inside its border.
//! - A row: half a line of margin, the icon ([`ICON`]) at the left, the title (text style 8) right
//!   of it, the description half a line below; as high as the higher of the icon and the texts and
//!   three margins.
//! - [`accept_state`]: the accept button's text and whether it can be pressed, by the picked row's
//!   kind.
//! - [`BattleGuide::set_rows`]: the rows made again, the picked one kept while it is there.
//! - [`BattleGuide::notify`]: a double click on a row and Enter in the edit press accept; the close
//!   box and Escape are Cancel.
//!
//! Divergences, recorded: in a window too narrow for the three buttons
//! "Tournament Information" has a row of its own above them; the client lets
//! it run out of the window.
//! The hero battle outpost's texts are not here: no map has them any more.

use std::cell::Cell;

use eden_client::party::battle::{
    KIND_AUTOMATIC, KIND_CHALLENGE, KIND_NEW_CHALLENGE, KIND_NEW_SCRIMMAGE, KIND_NO_TOURNAMENT,
    KIND_SCRIMMAGE, KIND_TOURNAMENT, KIND_TOURNAMENT_WITHDRAW,
};
use eden_client::ui_strings::StringKey;

use super::hair_stylist::{add, button};
use super::measure::{Measure, label_size, string_size};
use super::skills_window::parts::{BOX_BORDER, BorderBox};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags, effect};
use super::widgets::button::Button;
use super::widgets::drop_list::SELECTION;
use super::widgets::edit_box::{self, EditBox};
use super::widgets::label::Label;
use super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border};
use super::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, MouseButton,
    Notify, Rect, Resources, TextSource, Tree, Unit, skin,
};

/// The dialog's code.
pub const DIALOG_CODE: u32 = 0x2e;
/// The window's style word.
pub const WINDOW_STYLE: u32 = 0x159;
/// `212,134,600,500`, on the screen's middle.
pub const DEFAULT_RECT: Rect = Rect::new(212.0, 134.0, 600.0, 500.0);
/// The least size.
pub const MIN_SIZE: [Unit; 2] = [350.0, 200.0];
/// The buttons' least width.
pub const BUTTON_W: Unit = 100.0;
/// Between the buttons, the edit and the list.
pub const GAP: Unit = 3.0;
/// Between the edit and its label.
pub const LABEL_GAP: Unit = 5.0;
/// A row's icon.
pub const ICON: Unit = 64.0;
/// The recipient's length, its terminator counted.
pub const NAME_MAX: u32 = 0x20;
/// The icons' sheet: 2 by 2 cells.
const ICON_SHEET: u32 = 283_989;
/// The sheet's size in texels, and a cell's.
const SHEET: [u32; 2] = [128, 128];
const CELL: [u32; 2] = [64, 64];
/// A title's text style.
const TITLE_STYLE: u32 = 8;
/// The selection art grows the row's rect by 2 on each side.
const SELECTION_GROW: Unit = 2.0;

/// The client's texts.
pub mod text {
    /// The title.
    pub const TITLE: u32 = 0xf14a;
    /// Accept with nothing picked.
    pub const ENTER: u32 = 0xe984;
    /// Accept: someone's battle.
    pub const JOIN: u32 = 0xe9df;
    /// Accept: a new battle.
    pub const CREATE: u32 = 0xf6a4;
    /// Accept: a tournament.
    pub const REGISTER: u32 = 0xe987;
    /// Accept: a tournament the party is registered for.
    pub const WITHDRAW: u32 = 0xe988;
    /// Shows the picked tournament.
    pub const INFORMATION: u32 = 0xf6a5;
    /// "Do you want to withdraw your guild from %str1%?"
    pub const ASK_WITHDRAW: u32 = 0xf6a6;
    /// Cancel.
    pub const CANCEL: u32 = 0x18;
    /// The edit's label.
    pub const RECIPIENT: u32 = 0xe9a5;
}

/// The title and description string ids of a row of `kind` in a guild hall;
/// `None` for a kind that is not there. `%str1%` is the other side's name,
/// `%num1%` its party's size. A tournament's `%str1%` is its name in the
/// title, and in the description the ticket's, `%num1%` of which it costs;
/// `%num2%` the qualifier points it needs.
#[must_use]
pub const fn row_texts(kind: u8) -> Option<[u32; 2]> {
    Some(match kind {
        KIND_AUTOMATIC => [0xe989, 0xe98a],
        KIND_CHALLENGE => [0xe99f, 0xe9a0],
        KIND_NEW_CHALLENGE => [0xe99d, 0xe99e],
        KIND_SCRIMMAGE => [0xe98f, 0xe990],
        KIND_NEW_SCRIMMAGE => [0xe98d, 0xe98e],
        KIND_TOURNAMENT => [0xe993, 0xe994],
        KIND_TOURNAMENT_WITHDRAW => [0xe995, 0xe996],
        KIND_NO_TOURNAMENT => [0xf69f, 0xf6a0],
        _ => return None,
    })
}

/// The cell of [`ICON_SHEET`] a row of `kind` shows: a shield, one with
/// arrows, a bracket, the bracket crossed out.
const fn icon_cell(kind: u8) -> u32 {
    match kind {
        KIND_AUTOMATIC => 1,
        KIND_TOURNAMENT | KIND_NO_TOURNAMENT => 2,
        KIND_TOURNAMENT_WITHDRAW => 3,
        _ => 0,
    }
}

/// Whether a row of `kind` is about a tournament, so has its information.
const fn is_tournament(kind: u8) -> bool {
    matches!(
        kind,
        KIND_TOURNAMENT | KIND_TOURNAMENT_WITHDRAW | KIND_NO_TOURNAMENT
    )
}

/// The accept button for the picked row's kind: its text, and whether it can
/// be pressed. A new challenge needs a recipient.
#[must_use]
pub const fn accept_state(kind: Option<u8>, named: bool) -> (u32, bool) {
    match kind {
        None => (text::ENTER, false),
        Some(KIND_NEW_CHALLENGE) => (text::CREATE, named),
        Some(KIND_NEW_SCRIMMAGE) => (text::CREATE, true),
        Some(KIND_TOURNAMENT) => (text::REGISTER, true),
        Some(KIND_NO_TOURNAMENT) => (text::REGISTER, false),
        Some(KIND_TOURNAMENT_WITHDRAW) => (text::WITHDRAW, true),
        Some(_) => (text::JOIN, true),
    }
}

/// One battle of the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuideRow {
    /// The list index the pick sends.
    pub id: u8,
    /// The battle's kind.
    pub kind: u8,
    /// Its title.
    pub title: StringKey,
    /// Its description.
    pub desc: StringKey,
    /// It can't be accepted: a tournament that takes no withdrawal.
    pub locked: bool,
}

/// What the window reported.
#[derive(Clone, PartialEq, Eq)]
pub enum GuideNotify {
    /// Accept: the picked row and the typed recipient (a new challenge's
    /// only, else empty).
    Accept {
        /// The list index.
        id: u8,
        /// The recipient guild's name.
        name: Vec<u16>,
    },
    /// Tournament Information on the picked row.
    Information {
        /// The list index.
        id: u8,
    },
    /// Cancel, the close box or Escape: the party withdraws.
    Cancel,
    /// The window's own; nothing to do.
    Consumed,
}

impl std::fmt::Debug for GuideNotify {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // The name was typed: its length only.
            Self::Accept { id, name } => write!(f, "Accept({id}, {} units)", name.len()),
            Self::Information { id } => write!(f, "Information({id})"),
            Self::Cancel => f.write_str("Cancel"),
            Self::Consumed => f.write_str("Consumed"),
        }
    }
}

/// A row's background: the selection art while the pointer is over it, while
/// it is picked, or both. A press picks it, a double click accepts it.
#[derive(Debug, Default)]
pub struct GuideRowBack {
    picked: bool,
}

impl Control for GuideRowBack {
    fn kind(&self) -> &'static str {
        "battle_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let art = match (view.hovered, self.picked) {
            (false, false) => return,
            (true, false) => SELECTION[0],
            (false, true) => SELECTION[1],
            (true, true) => SELECTION[2],
        };
        let (r, g) = (view.rect, SELECTION_GROW);
        skin::nine_slice(
            out,
            res,
            art,
            Rect::new(r.x - g, r.y - g, r.w + 2.0 * g, r.h + 2.0 * g),
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }

    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        (ev.button == MouseButton::Primary && ev.pressed && ev.double)
            .then_some(Notify::DoubleClicked(view.id))
    }
}

/// A row's icon: one cell of [`ICON_SHEET`].
#[derive(Debug)]
struct GuideIcon {
    cell: u32,
}

impl Control for GuideIcon {
    fn kind(&self) -> &'static str {
        "battle_icon"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let cell = skin::ImageCell {
            index: self.cell,
            cell: CELL,
            sheet: SHEET,
        };
        skin::image(
            out,
            res,
            ICON_SHEET,
            Some(cell),
            view.rect,
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }
}

/// One row's frames.
#[derive(Debug)]
struct Row {
    back: FrameId,
    icon: FrameId,
    title: FrameId,
    desc: FrameId,
}

/// The texts' sizes, once measured.
#[derive(Clone, Debug, PartialEq)]
struct Sizes {
    /// The accept button's, Cancel's, the edit label's and Tournament
    /// Information's width.
    widths: [Unit; 4],
    /// The rows' width, beside the scroll bar when they need one.
    row_w: Unit,
    /// Each row's title and description height.
    rows: Vec<[Unit; 2]>,
}

/// The open window.
#[derive(Debug)]
pub struct BattleGuide {
    /// The window.
    pub window: FrameId,
    /// "Enter Battle", "Join", "Create", "Register" or "Withdraw".
    pub accept: FrameId,
    /// Cancel.
    pub cancel: FrameId,
    /// "Tournament Information", there for a tournament's row.
    pub information: FrameId,
    /// The box around the rows' view.
    list_box: FrameId,
    /// The rows' view.
    pub list: FrameId,
    /// The recipient's edit.
    pub edit: FrameId,
    edit_label: FrameId,
    entries: Vec<GuideRow>,
    rows: Vec<Row>,
    /// The picked row's list index.
    picked: Option<u8>,
    sizes: Option<Sizes>,
    /// The window's size at the last layout.
    laid: Cell<[Unit; 2]>,
}

impl BattleGuide {
    /// Opens the window with `rows`; the first of `kind`, the kind last
    /// picked, is picked, and the edit holds `name`, the name last typed.
    pub fn open(tree: &mut Tree, rows: &[GuideRow], kind: Option<u8>, name: &[u16]) -> Self {
        let screen = tree.scale().screen;
        let [_, top, _, _] = client_border(WINDOW_STYLE);
        let size = [DEFAULT_RECT.w.min(screen[0]), DEFAULT_RECT.h.min(screen[1])];
        let rect = super::layout::dialog_default(
            DEFAULT_RECT,
            0,
            super::layout::DIALOG_DESIGN,
            screen,
            size,
        );
        // OURS: moved in so the window stays on the screen.
        let rect = Rect::new(
            rect.x.min(screen[0] - rect.w).max(0.0),
            rect.y.min(screen[1] - rect.h).max(0.0),
            rect.w,
            rect.h,
        );
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(text::TITLE),
                TextSource::Authored(text::TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient =
            Some(super::window_styles::dialog(DIALOG_CODE).nonclient_min(top, MIN_SIZE));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(DIALOG_CODE), Some("PartyBattle"));
        let accept = button(tree, window, text::ENTER);
        let cancel = button(tree, window, text::CANCEL);
        let information = button(tree, window, text::INFORMATION);
        let list_box = add(tree, window, Box::new(BorderBox));
        tree.set_mouse_enabled(list_box, false);
        let list = add(tree, window, Box::new(ScrollView::new(0.0)));
        let mut e = EditBox::new();
        e.set_max_char_count(NAME_MAX);
        e.set_submit_on_enter(true);
        let _ = e.set_text(name);
        let edit = add(tree, window, Box::new(e));
        let edit_label = label(
            tree,
            window,
            StringKey::Id(text::RECIPIENT),
            u32::MAX,
            LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
        );
        let mut out = Self {
            window,
            accept,
            cancel,
            information,
            list_box,
            list,
            edit,
            edit_label,
            entries: Vec::new(),
            rows: Vec::new(),
            picked: rows.iter().find(|r| Some(r.kind) == kind).map(|r| r.id),
            sizes: None,
            laid: Cell::default(),
        };
        out.set_rows(tree, rows);
        out.refresh(tree);
        out.layout(tree);
        tree.raise_top_level(window);
        out
    }

    /// The list changed: the rows made again. The picked one stays picked
    /// while its index is listed.
    pub fn set_rows(&mut self, tree: &mut Tree, rows: &[GuideRow]) {
        if self.entries == rows {
            return;
        }
        for row in self.rows.drain(..) {
            tree.remove(row.back);
        }
        self.entries = rows.to_vec();
        self.rows = rows
            .iter()
            .map(|r| {
                let back = add(tree, self.list, Box::new(GuideRowBack::default()));
                let cell = icon_cell(r.kind);
                let icon = add(tree, back, Box::new(GuideIcon { cell }));
                tree.set_mouse_enabled(icon, false);
                Row {
                    back,
                    icon,
                    title: label(tree, back, r.title, TITLE_STYLE, 0),
                    desc: label(tree, back, r.desc, u32::MAX, 0),
                }
            })
            .collect();
        self.sizes = None;
        if self.kind().is_none() {
            self.picked = None;
        }
        self.refresh(tree);
        self.layout(tree);
    }

    fn picked_row(&self) -> Option<&GuideRow> {
        self.entries.iter().find(|r| Some(r.id) == self.picked)
    }

    /// The picked row's kind.
    #[must_use]
    pub fn kind(&self) -> Option<u8> {
        self.picked_row().map(|r| r.kind)
    }

    /// The accept button's text, and whether the picked row can be accepted.
    fn accept_state(&self, named: bool) -> (u32, bool) {
        let (text, on) = accept_state(self.kind(), named);
        (text, on && self.picked_row().is_some_and(|r| !r.locked))
    }

    /// The typed recipient, kept for the next opening.
    pub fn name(&self, tree: &mut Tree) -> Vec<u16> {
        tree.control_mut::<EditBox>(self.edit)
            .map_or_default(|e| e.typed_units().to_vec())
    }

    /// Row `i`'s frame, the one a press picks.
    #[must_use]
    pub fn row(&self, i: usize) -> Option<FrameId> {
        self.rows.get(i).map(|r| r.back)
    }

    /// Picks the row of list index `id`.
    pub fn pick(&mut self, tree: &mut Tree, id: u8) {
        if self.entries.iter().any(|r| r.id == id) {
            self.picked = Some(id);
            self.refresh(tree);
            self.layout(tree);
        }
    }

    /// The rows' selection, the accept button and the edit follow the pick
    /// and the typed name.
    fn refresh(&self, tree: &mut Tree) {
        for (entry, row) in self.entries.iter().zip(&self.rows) {
            if let Some(b) = tree.control_mut::<GuideRowBack>(row.back) {
                b.picked = Some(entry.id) == self.picked;
            }
        }
        let kind = self.kind();
        let named = !self.name(tree).is_empty();
        let (text, on) = self.accept_state(named);
        if let Some(b) = tree.control_mut::<Button>(self.accept) {
            b.set_label_id(text);
        }
        tree.set_enabled(self.accept, on);
        tree.set_visible(self.information, kind.is_some_and(is_tournament));
        let target = kind == Some(KIND_NEW_CHALLENGE);
        tree.set_visible(self.edit, target);
        tree.set_visible(self.edit_label, target);
    }

    /// Places the parts.
    pub fn layout(&self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        self.laid.set([frame.w, frame.h]);
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let w = (frame.w - left - right).max(0.0);
        let line = super::party::line_height(tree.scale());
        let button_h = super::widgets::button::native_height(tree.scale());
        let [accept_w, cancel_w, label_w, information_w] = self
            .sizes
            .as_ref()
            .map_or([BUTTON_W, BUTTON_W, w / 3.0, BUTTON_W], |s| s.widths);
        let y = frame.h - bottom - button_h;
        let cancel = Rect::new(left + w - cancel_w, y, cancel_w, button_h);
        tree.set_rect(self.cancel, cancel);
        let accept = Rect::new(cancel.x - accept_w, y, accept_w, button_h);
        tree.set_rect(self.accept, accept);
        let mut end = y - GAP;
        let beside = information_w <= accept.x - left;
        let information = if beside {
            Rect::new(accept.x - information_w, y, information_w, button_h)
        } else {
            let information_w = information_w.min(w);
            let x = left + w - information_w;
            Rect::new(x, end - button_h, information_w, button_h)
        };
        tree.set_rect(self.information, information);
        if !beside && self.kind().is_some_and(is_tournament) {
            end = information.y - GAP;
        }
        if self.kind() == Some(KIND_NEW_CHALLENGE) {
            let h = line.max(edit_box::native_height(tree.scale()));
            let label_w = label_w.min(w / 2.0);
            let y = end - h;
            tree.set_rect(self.edit_label, Rect::new(left, y, label_w, h));
            let x = label_w + LABEL_GAP;
            tree.set_rect(self.edit, Rect::new(left + x, y, (w - x).max(0.0), h));
            end = y - GAP;
        }
        let boxed = Rect::new(left, top, w, (end - top).max(0.0));
        tree.set_rect(self.list_box, boxed);
        let [bl, bt, br, bb] = BOX_BORDER;
        let list = Rect::new(
            boxed.x + bl,
            boxed.y + bt,
            (boxed.w - bl - br).max(0.0),
            (boxed.h - bt - bb).max(0.0),
        );
        tree.set_rect(self.list, list);
        let margin = (line / 2.0).ceil();
        let row_w = self.sizes.as_ref().map_or(list.w, |s| s.row_w);
        let title_h = super::screens::char_select::text_height(TITLE_STYLE, tree.scale());
        let mut y = 0.0;
        for (i, row) in self.rows.iter().enumerate() {
            let [title_h, desc_h] = self
                .sizes
                .as_ref()
                .and_then(|s| s.rows.get(i).copied())
                .unwrap_or([title_h, line]);
            let h = row_height(margin, [title_h, desc_h]);
            tree.set_rect(row.back, Rect::new(0.0, y, row_w, h));
            tree.set_rect(row.icon, Rect::new(margin, margin, ICON, ICON));
            let (x, w) = (text_x(margin), text_w(margin, row_w));
            tree.set_rect(row.title, Rect::new(x, margin, w, title_h));
            let desc_y = 2.0 * margin + title_h;
            tree.set_rect(row.desc, Rect::new(x, desc_y, w, desc_h));
            y += h;
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(y);
            v.fit(Rect::new(0.0, 0.0, list.w, list.h));
        }
    }

    /// Measures the texts, each frame, and lays out again when a size
    /// changed: the buttons and the edit's label to their texts, the rows to
    /// their wrapped ones. A window whose grip is being dragged is laid out
    /// at its new size first.
    #[allow(clippy::float_cmp, reason = "exact change detection of a stored size")]
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        if tree
            .rect(self.window)
            .is_some_and(|r| [r.w, r.h] != self.laid.get())
        {
            self.layout(tree);
        }
        let Some(list) = tree.rect(self.list) else {
            return;
        };
        let named = !self.name(tree).is_empty();
        let mut button = |id| {
            let m = Measure::line(u32::MAX).effects(effect::SOFT_SHADOW);
            string_size(res, &scale, id, m).map(|l| {
                super::widgets::button::native_size(l, 0, 0.0)[0]
                    .max(BUTTON_W)
                    .ceil()
            })
        };
        let accept = button(self.accept_state(named).0);
        let cancel = button(text::CANCEL);
        let information = button(text::INFORMATION);
        let label = string_size(res, &scale, text::RECIPIENT, Measure::line(u32::MAX));
        let (Some(accept), Some(cancel), Some([label, _]), Some(information)) =
            (accept, cancel, label, information)
        else {
            return;
        };
        let m = (super::party::line_height(&scale) / 2.0).ceil();
        let mut heights = |row_w: Unit| -> Option<Vec<[Unit; 2]>> {
            let w = text_w(m, row_w);
            let mut size = |key, style| {
                let label = LabelText::Client(TextSlot::new(key));
                label_size(res, &scale, &label, &[], Measure::wrapped(style, w))
                    .map(|s| s[1].ceil())
            };
            // Every text is asked for before the first pending one ends it: a
            // row out of view does not draw, so nothing else asks for its.
            let all: Vec<_> = self
                .entries
                .iter()
                .map(|r| [size(r.title, TITLE_STYLE), size(r.desc, u32::MAX)])
                .collect();
            all.into_iter().map(|[t, d]| Some([t?, d?])).collect()
        };
        let Some(mut rows) = heights(list.w) else {
            return;
        };
        let mut row_w = list.w;
        if rows.iter().map(|&t| row_height(m, t)).sum::<Unit>() > list.h {
            row_w = (list.w - BAR_WIDTH - CONTENT_GAP).max(0.0);
            let Some(narrow) = heights(row_w) else {
                return;
            };
            rows = narrow;
        }
        let sizes = Some(Sizes {
            widths: [accept, cancel, label.ceil(), information],
            row_w,
            rows,
        });
        if self.sizes != sizes {
            self.sizes = sizes;
            self.layout(tree);
        }
    }

    /// `n` as the window's; `None` when not its.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> Option<GuideNotify> {
        let row_of = |id: FrameId| {
            let at = self.rows.iter().position(|r| r.back == id)?;
            self.entries.get(at).map(|r| r.id)
        };
        match n {
            Notify::Activated(id) if id == self.cancel => Some(GuideNotify::Cancel),
            Notify::Activated(id) if id == self.information => Some(
                self.picked
                    .map_or(GuideNotify::Consumed, |id| GuideNotify::Information { id }),
            ),
            // The tree hides a window on Escape; left so, the party would
            // stay registered with nothing to withdraw by.
            Notify::CloseClicked(id) | Notify::EscapeClosed(id) if id == self.window => {
                Some(GuideNotify::Cancel)
            }
            Notify::Activated(id) if id == self.accept || id == self.edit => Some(self.press(tree)),
            Notify::EditChanged(id) if id == self.edit => {
                self.refresh(tree);
                Some(GuideNotify::Consumed)
            }
            Notify::Resized(id) if id == self.window => {
                self.layout(tree);
                Some(GuideNotify::Consumed)
            }
            Notify::Activated(id) => {
                let row = row_of(id)?;
                self.pick(tree, row);
                Some(GuideNotify::Consumed)
            }
            Notify::DoubleClicked(id) => {
                let row = row_of(id)?;
                self.pick(tree, row);
                Some(self.press(tree))
            }
            _ => None,
        }
    }

    /// Accept pressed, if it can be.
    fn press(&self, tree: &mut Tree) -> GuideNotify {
        let name = self.name(tree);
        let kind = self.kind();
        match self.picked {
            Some(id) if self.accept_state(!name.is_empty()).1 => GuideNotify::Accept {
                id,
                name: if kind == Some(KIND_NEW_CHALLENGE) {
                    name
                } else {
                    Vec::new()
                },
            },
            _ => GuideNotify::Consumed,
        }
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// A row's height at margin `m` with its texts' heights.
fn row_height(m: Unit, [title, desc]: [Unit; 2]) -> Unit {
    3.0 * m + ICON.max(title + desc)
}

/// Where a row's texts start.
fn text_x(m: Unit) -> Unit {
    2.0 * m + ICON
}

/// How wide they are.
fn text_w(m: Unit, row_w: Unit) -> Unit {
    (row_w - text_x(m)).max(0.0)
}

/// A text that takes no pointer, cut at its rect.
fn label(tree: &mut Tree, parent: FrameId, key: StringKey, style: u32, flags: u32) -> FrameId {
    let text = Label::new(
        LabelText::Client(TextSlot::new(key)),
        TextSource::Runtime,
        style,
        0,
        LayoutFlags(flags),
    );
    let frame = add(tree, parent, Box::new(text.clipped()));
    tree.set_mouse_enabled(frame, false);
    frame
}

#[cfg(test)]
mod tests;
