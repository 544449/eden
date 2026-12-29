//! The Options list editor (**OURS**), one control for
//! GWToolbox's list settings (`eden_client::qol::lists`): a header line of
//! the columns, a row of cells per entry and, as each list's `Spec` asks,
//! a row's up / down / delete buttons and the list's "Add", "Sort" and
//! "Reset to defaults" buttons.
//!
//! **The client has no list editor of this kind** (its Options rows are
//! check boxes, drop lists and sliders); the behaviour is GWToolbox's
//! `ImGui` tables (`TravelWindow.cpp` 1102–1153, `HealthWidget.cpp` 140–166,
//! `PconsWindow.cpp` 894–946, …): an edit takes effect as it is typed, a
//! delete or move at once. Built from the client's own controls: the edit
//! box, the drop list, the check box, the standard button, and Eden's
//! colour control.
//!
//! - A cell is edited in place; a number cell keeps what is typed and takes
//!   it once it reads as a number (clamped to its column).
//! - A map cell is its id with the map's name beside it (the host's names,
//!   [`ListContext`]); GWToolbox's travel lists pick from a searchable
//!   combo.
//! - "Reset to defaults" asks for a second press (its label turns to
//!   "Press again to reset"); GWToolbox's `ConfirmButton` opens a Yes / No
//!   popup. Any other press disarms it.
//!
//! Eden-original; the lists' shapes and rules are
//! `eden_client::qol::lists`'.

use eden_client::eden_text::EdenText;
use eden_client::qol::lists::{self, Kind, ListId, Row};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::colour_pick::ColourButton;
use super::widgets::drop_list::{DropList, DropListPopup, route};
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};

/// The header line's height: two lines, as a translated header wraps in a
/// narrow column.
pub const HEADER_H: Unit = 28.0;
/// A row's height: a drop list's (the Options rows' and the Hotkeys
/// window's 30); edits and buttons sit centred in it at their own heights.
pub const ROW_H: Unit = 30.0;
/// Between rows and between cells.
pub const GAP: Unit = 4.0;
/// A row button's width (up, down, delete).
pub const ROW_BUTTON_W: Unit = 64.0;
/// A list button's width (add, sort, reset).
pub const LIST_BUTTON_W: Unit = 160.0;
/// A map cell's id box.
pub const MAP_ID_W: Unit = 56.0;
/// The least a sharing column gets.
pub const MIN_SHARE_W: Unit = 60.0;

/// What the host knows that the lists show: each map's name key by id
/// (`None`: no name).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListContext {
    /// Indexed by map id.
    pub map_names: Vec<Option<StringKey>>,
}

/// What a notify did to the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListEvent {
    /// Not the editor's.
    Pass(Notify),
    /// The editor's, nothing changed.
    Handled,
    /// The rows changed ([`ListEditor::rows`]).
    Changed,
    /// "Add current target" was pressed: the host
    /// adds the row ([`ListEditor::push_row`]).
    AddTarget,
}

/// The editor's frame: draws nothing (its cells do).
#[derive(Debug, Default)]
struct Area;

impl Control for Area {
    fn kind(&self) -> &'static str {
        "list_edit"
    }

    fn draw(&self, _view: &FrameView<'_>, _out: &mut DrawList, _res: &mut Resources) {}
}

/// One cell's frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    /// A text or number edit.
    Edit(FrameId),
    /// A map id edit and its name.
    Map { edit: FrameId, name: FrameId },
    /// A pattern edit and why its row is skipped.
    Pattern { edit: FrameId, note: FrameId },
    /// A drop list.
    Drop(FrameId),
    /// A check box.
    Check(FrameId),
    /// A colour control.
    Colour(FrameId),
    /// A fixed label.
    Fixed(FrameId),
}

/// One row's frames.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RowFrames {
    cells: Vec<Cell>,
    up: Option<FrameId>,
    down: Option<FrameId>,
    delete: Option<FrameId>,
}

/// One list's editor, built into a frame of the host's.
#[derive(Debug)]
pub struct ListEditor {
    id: ListId,
    frame: FrameId,
    rows: Vec<Row>,
    context: ListContext,
    headers: Vec<FrameId>,
    row_frames: Vec<RowFrames>,
    add: Option<FrameId>,
    sort: Option<FrameId>,
    reset: Option<FrameId>,
    reset_armed: bool,
    /// "Add current target" ([`ListId::adds_target`]).
    add_target: Option<FrameId>,
    /// Whether it is enabled (an NPC is targeted, 543–546).
    target_available: bool,
    /// The secret cells' show / hide button (GWToolbox's eye button beside
    /// `InputTextSecret`), for a list with a [`Kind::Secret`] column.
    show_secrets: Option<FrameId>,
    /// The secret cells drawn in clear (`show_passwords`, off).
    secrets_shown: bool,
}

fn eden_key(text: EdenText) -> StringKey {
    StringKey::Eden { text, num: None }
}

/// Every text the editor lays in a header or cell, vertically centred: it
/// stops at its box (clipped, no ellipsis, as `ImGui` clips a table cell), so
/// a long map name never runs into the next column.
fn cell_label(text: LabelText, flags: u32) -> Label {
    Label::new(
        text,
        TextSource::Runtime,
        u32::MAX,
        0,
        LayoutFlags(LayoutFlags::V_CENTRE | flags),
    )
    .clipped()
}

/// A pattern cell's edit takes this share of the column; its
/// note the rest (**OURS**).
const PATTERN_SHARE: Unit = 0.6;

/// A pattern cell's note: why the row is skipped, hidden for a good one.
fn show_pattern_note(tree: &mut Tree, note: FrameId, line: &str) {
    use eden_client::qol::chat_filter::{PatternError, pattern_error};
    let text = pattern_error(line).map(|e| match e {
        PatternError::Invalid => EdenText::ListPatternInvalid,
        PatternError::Syntax(_) => EdenText::ListPatternSyntax,
    });
    tree.set_visible(note, text.is_some());
    if let (Some(text), Some(l)) = (text, tree.control_mut::<Label>(note)) {
        l.set_key(eden_key(text));
    }
}

fn button(tree: &mut Tree, parent: FrameId, text: EdenText) -> FrameId {
    let b = Button::new(
        LabelText::eden(text),
        TextSource::Runtime,
        ButtonSkin::Standard,
    );
    tree.add(parent, FrameSpec::new(Rect::default(), Box::new(b)))
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

impl ListEditor {
    /// The editor of `id` showing `rows` in `frame` (a frame of the
    /// host's, laid by [`Self::layout`]).
    pub fn build(
        tree: &mut Tree,
        frame: FrameId,
        id: ListId,
        rows: &[Row],
        context: ListContext,
    ) -> Self {
        let mut e = Self {
            id,
            frame,
            rows: rows.to_vec(),
            context,
            headers: Vec::new(),
            row_frames: Vec::new(),
            add: None,
            sort: None,
            reset: None,
            reset_armed: false,
            add_target: None,
            target_available: false,
            show_secrets: None,
            secrets_shown: false,
        };
        e.rebuild(tree);
        e
    }

    /// Whether "Add current target" is enabled
    /// (`has_npc_target`, `TransmoModule.cpp` 543–546).
    pub fn set_target_available(&mut self, tree: &mut Tree, available: bool) {
        self.target_available = available;
        if let Some(b) = self.add_target {
            tree.set_enabled(b, !self.id.adds_target() || available);
        }
    }

    /// The host's new row appended (the list's limit
    /// kept), as `npc_transmo_list.push_back`.
    pub fn push_row(&mut self, tree: &mut Tree, row: Row) -> ListEvent {
        if self.rows.len() >= lists::MAX_ROWS {
            return ListEvent::Handled;
        }
        self.rows.push(row);
        self.structure(tree)
    }

    /// The host's rows shown in place of the editor's (the
    /// texture packs after an install).
    pub fn set_rows(&mut self, tree: &mut Tree, rows: Vec<Row>) {
        self.rows = rows;
        self.rebuild(tree);
    }

    /// The "Add current target" button (a probe).
    #[must_use]
    pub fn add_target_button(&self) -> Option<FrameId> {
        self.add_target
    }

    /// A frame the editor builds into: add it where the editor goes.
    pub fn area() -> Box<dyn Control> {
        Box::new(Area)
    }

    /// Which list.
    #[must_use]
    pub fn id(&self) -> ListId {
        self.id
    }

    /// Its frame.
    #[must_use]
    pub fn frame(&self) -> FrameId {
        self.frame
    }

    /// The rows as edited.
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Row `i`'s cell frames' first frame per column (a probe for tests and
    /// shots).
    #[must_use]
    pub fn cell_frame(&self, row: usize, col: usize) -> Option<FrameId> {
        self.row_frames.get(row)?.cells.get(col).map(|&c| match c {
            Cell::Edit(f)
            | Cell::Map { edit: f, .. }
            | Cell::Pattern { edit: f, .. }
            | Cell::Drop(f)
            | Cell::Check(f)
            | Cell::Colour(f)
            | Cell::Fixed(f) => f,
        })
    }

    /// A pattern cell's note (a probe).
    #[must_use]
    pub fn cell_note(&self, row: usize, col: usize) -> Option<FrameId> {
        match self.row_frames.get(row)?.cells.get(col)? {
            Cell::Pattern { note, .. } => Some(*note),
            _ => None,
        }
    }

    /// Row `i`'s up, down and delete buttons (a probe).
    #[must_use]
    pub fn row_buttons(&self, row: usize) -> [Option<FrameId>; 3] {
        self.row_frames
            .get(row)
            .map_or([None; 3], |r| [r.up, r.down, r.delete])
    }

    /// The add, sort and reset buttons (a probe).
    #[must_use]
    pub fn list_buttons(&self) -> [Option<FrameId>; 3] {
        [self.add, self.sort, self.reset]
    }

    /// Every frame made again from the rows.
    fn rebuild(&mut self, tree: &mut Tree) {
        for child in tree.children(self.frame).to_vec() {
            tree.remove(child);
        }
        let spec = self.id.spec();
        self.headers = spec
            .columns
            .iter()
            .map(|c| {
                let l = cell_label(LabelText::eden(c.label), 0);
                let id = tree.add(self.frame, FrameSpec::new(Rect::default(), Box::new(l)));
                tree.set_mouse_enabled(id, false);
                id
            })
            .collect();
        let rows = self.rows.clone();
        self.row_frames = rows
            .iter()
            .enumerate()
            .map(|(i, r)| self.build_row(tree, i, r))
            .collect();
        let frame = self.frame;
        self.add = spec.add.then(|| button(tree, frame, EdenText::ListAdd));
        self.sort = spec.sort.then(|| button(tree, frame, EdenText::ListSort));
        self.reset = spec.reset.then(|| button(tree, frame, EdenText::ListReset));
        self.reset_armed = false;
        // The host's add button: "Add current target" (enabled while an
        // NPC is targeted), or the texture packs' "Add..." (always).
        self.add_target = self.id.host_add().map(|text| button(tree, frame, text));
        if let Some(b) = self.add_target {
            tree.set_enabled(b, !self.id.adds_target() || self.target_available);
        }
        let secret = spec
            .columns
            .iter()
            .any(|c| matches!(c.kind, Kind::Secret { .. }));
        self.show_secrets = secret.then(|| button(tree, frame, self.secrets_label()));
    }

    /// The show / hide button's text.
    const fn secrets_label(&self) -> EdenText {
        if self.secrets_shown {
            EdenText::ListHideSecret
        } else {
            EdenText::ListShowSecret
        }
    }

    /// The show / hide button (a probe).
    #[must_use]
    pub fn show_secrets_button(&self) -> Option<FrameId> {
        self.show_secrets
    }

    /// One row's frames.
    #[allow(clippy::too_many_lines, reason = "one arm per column kind")]
    fn build_row(&self, tree: &mut Tree, i: usize, row: &Row) -> RowFrames {
        let spec = self.id.spec();
        let frame = self.frame;
        let add = |tree: &mut Tree, c: Box<dyn Control>| {
            tree.add(frame, FrameSpec::new(Rect::default(), c))
        };
        let edit = |tree: &mut Tree, text: &str, max: usize| {
            let mut e = EditBox::new();
            e.set_max_char_count(u32::try_from(max.saturating_add(1)).unwrap_or(u32::MAX));
            let _ = e.set_text(&units(text));
            add(tree, Box::new(e))
        };
        let cells = spec
            .columns
            .iter()
            .enumerate()
            .map(|(c, col)| {
                let cell = lists::text_at(row, c);
                match col.kind {
                    Kind::Text { max } => Cell::Edit(edit(tree, cell, max)),
                    // Masked until shown (`InputTextSecret`).
                    Kind::Secret { max } => {
                        let id = edit(tree, cell, max);
                        if let Some(e) = tree.control_mut::<EditBox>(id) {
                            e.set_account_hidden(!self.secrets_shown);
                        }
                        Cell::Edit(id)
                    }
                    Kind::Pattern { max } => {
                        let e = edit(tree, cell, max);
                        let l = cell_label(
                            LabelText::eden(EdenText::ListPatternInvalid),
                            LayoutFlags::NO_WRAP,
                        );
                        let note = add(tree, Box::new(l));
                        tree.set_mouse_enabled(note, false);
                        show_pattern_note(tree, note, cell);
                        Cell::Pattern { edit: e, note }
                    }
                    Kind::Number { .. } => Cell::Edit(edit(tree, cell, NUMBER_CHARS)),
                    Kind::Map { any } => {
                        let e = edit(tree, cell, NUMBER_CHARS);
                        let l =
                            cell_label(LabelText::eden(EdenText::ListMapAny), LayoutFlags::NO_WRAP);
                        let name = add(tree, Box::new(l));
                        tree.set_mouse_enabled(name, false);
                        let cell = Cell::Map { edit: e, name };
                        self.show_map_name(tree, name, lists::number_at(row, c), any);
                        cell
                    }
                    Kind::Choice(choices) => {
                        let items = choice_labels(choices);
                        let at = usize::try_from(lists::number_at(row, c)).unwrap_or(0);
                        Cell::Drop(add(
                            tree,
                            Box::new(DropList::new(items, TextSource::Runtime, at)),
                        ))
                    }
                    // GWToolbox's `MultiSelectCombo`.
                    Kind::Flags(flags) => {
                        let items: Vec<LabelText> =
                            flags.labels().iter().map(|&t| LabelText::eden(t)).collect();
                        let bits = u32::try_from(lists::number_at(row, c)).unwrap_or(0);
                        Cell::Drop(add(
                            tree,
                            Box::new(DropList::flags(
                                items,
                                TextSource::Runtime,
                                bits,
                                LabelText::eden(EdenText::ListFlagsNone),
                            )),
                        ))
                    }
                    Kind::Check => Cell::Check(add(
                        tree,
                        Box::new(CheckBox::new(
                            LabelText::Authored(RichText::from_text("")),
                            TextSource::Runtime,
                            lists::on_at(row, c),
                        )),
                    )),
                    Kind::Colour => Cell::Colour(add(
                        tree,
                        Box::new(ColourButton::new(lists::colour_at(row, c))),
                    )),
                    Kind::Fixed(fixed) => {
                        let text = fixed.label(cell).map_or_else(
                            || LabelText::Authored(RichText::from_text(cell)),
                            LabelText::eden,
                        );
                        // A pack's file name may take the
                        // row's two lines; a label is one.
                        let wrap = if fixed == lists::Fixed::Text {
                            0
                        } else {
                            LayoutFlags::NO_WRAP
                        };
                        let l = cell_label(text, wrap);
                        let id = add(tree, Box::new(l));
                        tree.set_mouse_enabled(id, false);
                        Cell::Fixed(id)
                    }
                }
            })
            .collect();
        let last = self.rows.len().saturating_sub(1);
        RowFrames {
            cells,
            // GWToolbox draws no up arrow on the first row, no down on the
            // last (`PconsWindow.cpp` 931–944).
            up: (spec.reorder && i > 0).then(|| button(tree, frame, EdenText::ListUp)),
            down: (spec.reorder && i < last).then(|| button(tree, frame, EdenText::ListDown)),
            delete: spec
                .remove
                .then(|| button(tree, frame, EdenText::ListDelete)),
        }
    }

    /// A map cell's name label for `map`: the map's name, "Any map" for 0
    /// where 0 is any, else nothing.
    fn show_map_name(&self, tree: &mut Tree, name: FrameId, map: i64, any: bool) {
        let key = if map == 0 {
            any.then(|| eden_key(EdenText::ListMapAny))
        } else {
            usize::try_from(map)
                .ok()
                .and_then(|m| self.context.map_names.get(m).copied().flatten())
        };
        tree.set_visible(name, key.is_some());
        if let (Some(key), Some(l)) = (key, tree.control_mut::<Label>(name)) {
            l.set_key(key);
        }
    }

    /// Lays the editor out `width` wide from its frame's top; returns its
    /// height (the host sizes the frame to it).
    #[allow(
        clippy::too_many_lines,
        reason = "one pass over the window's rects, top to bottom"
    )]
    pub fn layout(&self, tree: &mut Tree, width: Unit) -> Unit {
        let spec = self.id.spec();
        let buttons = [spec.reorder, spec.reorder, spec.remove]
            .iter()
            .filter(|&&b| b)
            .count();
        #[allow(clippy::cast_precision_loss, reason = "a few buttons and columns")]
        let buttons_w = buttons as Unit * (ROW_BUTTON_W + GAP);
        let fixed: Unit = spec.columns.iter().map(|c| c.width).sum();
        let sharing = spec.columns.iter().filter(|c| c.width <= 0.0).count();
        #[allow(clippy::cast_precision_loss, reason = "a few columns")]
        let gaps = spec.columns.len() as Unit * GAP;
        // A row whose cells (each sharing column at its least) and buttons
        // do not fit `width` puts its buttons on a line of their own under
        // its cells, right-aligned, so nothing passes the editor's edge.
        #[allow(clippy::cast_precision_loss, reason = "a few columns")]
        let least = fixed + gaps + sharing as Unit * MIN_SHARE_W;
        let wrap = buttons > 0 && least + buttons_w > width;
        let beside = if wrap { 0.0 } else { buttons_w };
        #[allow(clippy::cast_precision_loss, reason = "a few columns")]
        let share = if sharing == 0 {
            0.0
        } else {
            ((width - fixed - gaps - beside) / sharing as Unit).max(MIN_SHARE_W)
        };
        let widths: Vec<Unit> = spec
            .columns
            .iter()
            .map(|c| if c.width > 0.0 { c.width } else { share })
            .collect();
        let xs: Vec<Unit> = widths
            .iter()
            .scan(0.0, |x, w| {
                let at = *x;
                *x += w + GAP;
                Some(at)
            })
            .collect();
        let cells_end = xs
            .last()
            .zip(widths.last())
            .map_or(0.0, |(x, w)| x + w + GAP);
        let scale = *tree.scale();
        let edit_h = super::widgets::edit_box::native_height(&scale).min(ROW_H);
        let button_h = super::widgets::button::native_height(&scale).min(ROW_H);
        let mut y = 0.0;
        for ((&h, &x), &w) in self.headers.iter().zip(&xs).zip(&widths) {
            set_rect(tree, h, Rect::new(x, y, w, HEADER_H));
        }
        y += HEADER_H + GAP;
        for r in &self.row_frames {
            let edit_y = y + (ROW_H - edit_h) * 0.5;
            for ((&cell, &x), &w) in r.cells.iter().zip(&xs).zip(&widths) {
                match cell {
                    Cell::Pattern { edit, note } => {
                        let edit_w = (w * PATTERN_SHARE).max(0.0);
                        set_rect(tree, edit, Rect::new(x, edit_y, edit_w, edit_h));
                        let note_x = x + edit_w + GAP;
                        set_rect(
                            tree,
                            note,
                            Rect::new(note_x, y, (w - edit_w - GAP).max(0.0), ROW_H),
                        );
                    }
                    Cell::Map { edit, name } => {
                        let id_w = MAP_ID_W.min(w);
                        set_rect(tree, edit, Rect::new(x, edit_y, id_w, edit_h));
                        let name_x = x + id_w + GAP;
                        set_rect(
                            tree,
                            name,
                            Rect::new(name_x, y, (w - id_w - GAP).max(0.0), ROW_H),
                        );
                    }
                    Cell::Check(f) => {
                        let s = super::widgets::check_box::CHECK_SIZE.min(ROW_H);
                        set_rect(tree, f, Rect::new(x, y + (ROW_H - s) * 0.5, w, s));
                    }
                    Cell::Edit(f) => set_rect(tree, f, Rect::new(x, edit_y, w, edit_h)),
                    Cell::Drop(f) | Cell::Colour(f) | Cell::Fixed(f) => {
                        set_rect(tree, f, Rect::new(x, y, w, ROW_H));
                    }
                }
            }
            // Each button keeps its slot when a row lacks it (no up on the
            // first row, no down on the last), so the columns line up.
            let step = ROW_BUTTON_W + GAP;
            let (start, line_y) = if wrap {
                ((width - buttons_w + GAP).max(0.0), y + ROW_H + GAP)
            } else {
                (cells_end, y)
            };
            let delete_x = start + if spec.reorder { 2.0 * step } else { 0.0 };
            for (b, x) in [(r.up, start), (r.down, start + step), (r.delete, delete_x)] {
                if let Some(b) = b {
                    let by = line_y + (ROW_H - button_h) * 0.5;
                    set_rect(tree, b, Rect::new(x, by, ROW_BUTTON_W, button_h));
                }
            }
            y = line_y + ROW_H + GAP;
        }
        let mut bx = 0.0;
        let mut any = false;
        // "Add current target" after "Add Entry" (`TransmoModule.cpp` 541–553).
        for b in [
            self.add,
            self.add_target,
            self.sort,
            self.reset,
            self.show_secrets,
        ]
        .into_iter()
        .flatten()
        {
            set_rect(tree, b, Rect::new(bx, y, LIST_BUTTON_W, button_h));
            bx += LIST_BUTTON_W + GAP;
            any = true;
        }
        if any {
            y += button_h;
        }
        y
    }

    /// A notify from the tree: the editor's cells and buttons edit the rows.
    #[allow(
        clippy::too_many_lines,
        reason = "one dispatch over the window's controls"
    )]
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> ListEvent {
        let spec = self.id.spec();
        // Any other press disarms the reset.
        if self.reset_armed
            && let Notify::Activated(id) | Notify::CheckedOn(id) | Notify::CheckedOff(id) = n
            && Some(id) != self.reset
            && let Some(reset) = self.reset
        {
            self.reset_armed = false;
            if let Some(b) = tree.control_mut::<Button>(reset) {
                b.set_label_key(eden_key(EdenText::ListReset));
            }
        }
        // A drop list's own clicks (open, pick, close).
        if let Notify::Activated(id) | Notify::Selected { id, .. } = n {
            let owner = tree
                .control_mut::<DropListPopup>(id)
                .map_or(id, |p| p.owner());
            if let Some((r, c)) = self.find(owner, |cell| matches!(cell, Cell::Drop(_))) {
                return match route(tree, n) {
                    Some(Notify::Activated(o)) if o == owner => {
                        // A drop list of check boxes: its bits.
                        let at = tree.control_mut::<DropList>(owner).map_or(0, |d| {
                            d.checks()
                                .map_or(d.selected(), |b| usize::try_from(b).unwrap_or(0))
                        });
                        self.set_cell(r, c, &at.to_string())
                    }
                    _ => ListEvent::Handled,
                };
            }
        }
        match n {
            Notify::Activated(id) => {
                if Some(id) == self.add {
                    self.reset_armed = false;
                    let row = lists::new_row(self.id, &self.rows);
                    if self.rows.len() < lists::MAX_ROWS {
                        self.rows.push(row);
                    }
                    return self.structure(tree);
                }
                if Some(id) == self.sort {
                    lists::sort_rows(self.id, &mut self.rows);
                    return self.structure(tree);
                }
                if Some(id) == self.add_target {
                    return ListEvent::AddTarget;
                }
                // The eye button: every secret cell masked or shown.
                if Some(id) == self.show_secrets {
                    self.secrets_shown = !self.secrets_shown;
                    let hidden = !self.secrets_shown;
                    for (c, col) in spec.columns.iter().enumerate() {
                        if !matches!(col.kind, Kind::Secret { .. }) {
                            continue;
                        }
                        for r in &self.row_frames {
                            if let Some(&Cell::Edit(f)) = r.cells.get(c)
                                && let Some(e) = tree.control_mut::<EditBox>(f)
                            {
                                e.set_account_hidden(hidden);
                            }
                        }
                    }
                    if let Some(b) = tree.control_mut::<Button>(id) {
                        b.set_label_key(eden_key(self.secrets_label()));
                    }
                    return ListEvent::Handled;
                }
                if Some(id) == self.reset {
                    let armed = self.reset_armed;
                    self.reset_armed = !armed;
                    if armed {
                        self.rows = lists::defaults(self.id);
                        return self.structure(tree);
                    }
                    if let Some(b) = tree.control_mut::<Button>(id) {
                        b.set_label_key(eden_key(EdenText::ListResetConfirm));
                    }
                    return ListEvent::Handled;
                }
                if let Some(i) = self.row_frames.iter().position(|r| r.delete == Some(id)) {
                    self.rows.remove(i);
                    return self.structure(tree);
                }
                if let Some(i) = self.row_frames.iter().position(|r| r.up == Some(id)) {
                    if let Some(up) = i.checked_sub(1) {
                        self.rows.swap(i, up);
                    }
                    return self.structure(tree);
                }
                if let Some(i) = self.row_frames.iter().position(|r| r.down == Some(id)) {
                    if let Some(down) = i.checked_add(1).filter(|&d| d < self.rows.len()) {
                        self.rows.swap(i, down);
                    }
                    return self.structure(tree);
                }
                // A colour picked (`colour_pick::route` passed it on).
                if let Some((r, c)) = self.find(id, |cell| matches!(cell, Cell::Colour(_))) {
                    let v = tree.control_mut::<ColourButton>(id).map(|b| b.value());
                    return v.map_or(ListEvent::Handled, |v| {
                        self.set_cell(r, c, &eden_client::qol::colour::hex(v))
                    });
                }
                ListEvent::Pass(n)
            }
            Notify::CheckedOn(id) | Notify::CheckedOff(id) => {
                let Some((r, c)) = self.find(id, |cell| matches!(cell, Cell::Check(_))) else {
                    return ListEvent::Pass(n);
                };
                let on = matches!(n, Notify::CheckedOn(_));
                self.set_cell(r, c, if on { "1" } else { "0" })
            }
            Notify::EditChanged(id) => {
                let Some((r, c)) = self.find(id, |cell| {
                    matches!(
                        cell,
                        Cell::Edit(_) | Cell::Map { .. } | Cell::Pattern { .. }
                    )
                }) else {
                    return ListEvent::Pass(n);
                };
                let typed = tree
                    .control_mut::<EditBox>(id)
                    .map_or_default(|e| String::from_utf16_lossy(e.typed_units()));
                let Some(col) = spec.columns.get(c) else {
                    return ListEvent::Handled;
                };
                // A number is taken once it reads (a lone "-" is not yet one).
                if matches!(col.kind, Kind::Number { .. } | Kind::Map { .. })
                    && lists::parse_int(&typed).is_none()
                {
                    return ListEvent::Handled;
                }
                let event = self.set_cell(r, c, &typed);
                if let (Kind::Map { any }, Some(Cell::Map { name, .. })) = (
                    col.kind,
                    self.row_frames.get(r).and_then(|f| f.cells.get(c)).copied(),
                ) {
                    let map = self.rows.get(r).map_or(0, |row| lists::number_at(row, c));
                    self.show_map_name(tree, name, map, any);
                }
                if let Some(Cell::Pattern { note, .. }) =
                    self.row_frames.get(r).and_then(|f| f.cells.get(c)).copied()
                {
                    show_pattern_note(tree, note, &typed);
                }
                event
            }
            _ => ListEvent::Pass(n),
        }
    }

    /// The row and column of the cell whose frame is `id`, of a kind `pick`
    /// accepts.
    fn find(&self, id: FrameId, pick: impl Fn(&Cell) -> bool) -> Option<(usize, usize)> {
        self.row_frames.iter().enumerate().find_map(|(r, frames)| {
            frames.cells.iter().enumerate().find_map(|(c, cell)| {
                let ours = match *cell {
                    Cell::Map { edit, .. } | Cell::Pattern { edit, .. } => edit == id,
                    Cell::Edit(f)
                    | Cell::Drop(f)
                    | Cell::Check(f)
                    | Cell::Colour(f)
                    | Cell::Fixed(f) => f == id,
                };
                (ours && pick(cell)).then_some((r, c))
            })
        })
    }

    /// Cell `(r, c)` set to `text`, cleaned to its column.
    fn set_cell(&mut self, r: usize, c: usize, text: &str) -> ListEvent {
        let spec = self.id.spec();
        let (Some(row), Some(col)) = (self.rows.get_mut(r), spec.columns.get(c)) else {
            return ListEvent::Handled;
        };
        let cleaned = lists::clean(col.kind, text, col.default);
        match row.get_mut(c) {
            Some(cell) if *cell != cleaned => {
                *cell = cleaned;
                ListEvent::Changed
            }
            _ => ListEvent::Handled,
        }
    }

    /// After an add, a delete, a move, a sort or a reset: the rows cleaned
    /// as the list keeps them and every frame made again.
    fn structure(&mut self, tree: &mut Tree) -> ListEvent {
        self.rows = lists::normalise(self.id, std::mem::take(&mut self.rows));
        self.rebuild(tree);
        ListEvent::Changed
    }
}

/// The most characters a number cell holds (`-2147483648`).
const NUMBER_CHARS: usize = 11;

/// A drop list's rows.
fn choice_labels(choices: lists::Choices) -> Vec<LabelText> {
    match choices {
        lists::Choices::Districts => eden_client::qol::travel::ALIAS_DISTRICTS
            .iter()
            .map(|d| {
                let key = d
                    .label()
                    .unwrap_or_else(|| eden_key(EdenText::TravelCurrentDistrict));
                LabelText::Client(TextSlot::new(key))
            })
            .collect(),
        // "Player", "Target".
        lists::Choices::RangeOrigin => [EdenText::ListOriginPlayer, EdenText::ListOriginTarget]
            .map(|t| LabelText::Client(TextSlot::new(eden_key(t))))
            .to_vec(),
        // The client's profession names, Warrior first.
        lists::Choices::Professions => (1..=10)
            .filter_map(eden_client::labels::profession_string_id)
            .map(|id| LabelText::Client(TextSlot::new(StringKey::Id(id))))
            .collect(),
        // A marker's shape.
        lists::Choices::MarkerShape => {
            [EdenText::ListShapeLineCircle, EdenText::ListShapeFullCircle]
                .map(|t| LabelText::Client(TextSlot::new(eden_key(t))))
                .to_vec()
        }
        // A line width's unit (the Options' width rows' words).
        lists::Choices::LineWidthUnit => [EdenText::LineWidthGwinches, EdenText::LineWidthPixels]
            .map(|t| LabelText::Client(TextSlot::new(eden_key(t))))
            .to_vec(),
    }
}

/// Sets `id`'s rect when it changed.
fn set_rect(tree: &mut Tree, id: FrameId, r: Rect) {
    if tree.rect(id) != Some(r) {
        tree.set_rect(id, r);
    }
}

#[cfg(test)]
mod tests;
