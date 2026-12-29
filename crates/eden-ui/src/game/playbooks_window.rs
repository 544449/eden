//! GWToolbox's Playbooks window (`Windows/PlaybooksWindow.cpp`
//! `DrawPlaybookTable` at `048730134`): one row per playbook file in the
//! library's order: its enabled box, name, map, team size, professions,
//! skills and entry count, the cells that match the character green and the
//! rows that apply now in a paler green; each row moves up or down or is
//! deleted; under the table "New Playbook" (for the current map) and "Open
//! Playbooks Folder".
//!
//! Built from the client's parts: the captioned window, labels, check boxes,
//! standard buttons and the client's view control ([`ScrollView`]) for the
//! rows. A row's cells are client text and the party window's profession
//! icons drawn in one frame (the client has no table); the rows are built
//! again when they change.
//!
//! "Delete" opens GWToolbox's `ConfirmButton` popup, a modal "Delete this
//! playbook?" with OK and Cancel (the client's confirm box).
//!
//! A row's up, down, edit and delete are GWToolbox's icon buttons (arrow
//! up, arrow down, edit, trash: [`GlyphButton`]), each tip naming it.
//!
//! **OURS**: the window's first place; the icon buttons' width; the least
//! width, which holds the footer's two buttons (GWToolbox's window goes on
//! below them).
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

use eden_client::eden_text::EdenText;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::dlg_msg::ConfirmBox;
use super::layout::frame_flags;
use super::main_window::icons::Glyph;
use super::playbook_editor::OK_CANCEL;
use super::strings::StringState;
use super::text::{self, LabelText};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::glyph_button::GlyphButton;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource,
    Tree, Unit,
};

/// The columns after the enabled box: Name, Map, Team, Professions, Skills,
/// Entries (**OURS** widths at the opening size; they stretch with the list
/// as GWToolbox's do, [`PlaybooksWindow::lay`]).
pub const COLUMNS: [Unit; 6] = [150.0, 150.0, 50.0, 100.0, 80.0, 60.0];
/// The enabled box's column.
const BOX_W: Unit = 24.0;
/// A row's icon button's width (up, down, edit, delete; **OURS**:
/// GWToolbox's is its frame height, too narrow for the client's skin).
pub const ICON_W: Unit = 32.0;
/// A footer button's width.
const FOOTER_W: Unit = 190.0;
/// The gap between cells and rows.
const GAP: Unit = 4.0;
/// The rows shown when opened (**OURS**).
const ROWS: u16 = 8;
/// The space under the caption (**OURS**).
const TOP_PAD: Unit = 6.0;
/// The heads' row height.
const HEAD_H: Unit = 20.0;
/// A captioned, closable, resizable window.
pub const WINDOW_STYLE: u32 =
    style::CAPTION | style::BUTTON_AREA | super::window_styles::GWTB.style;
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [260.0, 140.0];
/// The cells' colour (`ImGuiCol_Text`).
const TEXT: [u8; 4] = [0xff; 4];
/// `match_color`, `IM_COL32(40, 160, 70, 120)`.
const MATCH: [u8; 4] = [40, 160, 70, 120];
/// `running_color`, `IM_COL32(40, 160, 70, 70)`.
const RUNNING: [u8; 4] = [40, 160, 70, 70];
/// Anchored at the client area's top, as wide as it.
const TOP_WIDE: u32 = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP;
/// The least factor of the columns ([`COLUMNS`]).
const MIN_FIT: Unit = 0.1;

/// The fixed part of a row: the box, the four buttons and their gaps.
const FIXED_W: Unit = BOX_W + 4.0 * ICON_W + 4.0 * GAP;

/// The cells' whole width at `fit`.
fn cells_w(fit: Unit) -> Unit {
    COLUMNS.iter().sum::<Unit>() * fit
}

/// One playbook's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaybookRow {
    /// Its file name (the library's key).
    pub file: String,
    /// `enabled`.
    pub enabled: bool,
    /// The title, or the file's stem.
    pub name: String,
    /// The map's name; `None`: its id is shown.
    pub map: Option<StringKey>,
    /// `map_id`.
    pub map_id: u32,
    /// `min_team_size`, `max_team_size`.
    pub team: [u32; 2],
    /// Its professions (ids 1-10); none: "Any".
    pub professions: Vec<u8>,
    /// `include_skills.len()`; 0: "Any".
    pub skills: u32,
    /// `cards.len()`.
    pub entries: u32,
    /// Map, team, professions, skills match the character (the green cells).
    pub matches: [bool; 4],
    /// It applies now (the green row).
    pub running: bool,
}

/// What a press in the window asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybooksAction {
    /// A row's enabled box: the file, its new state.
    Enable(String, bool),
    /// Move row `n` one up.
    Up(usize),
    /// Move row `n` one down.
    Down(usize),
    /// Open the file in the editor.
    Edit(String),
    /// Delete the file (its second press).
    Delete(String),
    /// "New Playbook".
    New,
    /// "Open Playbooks Folder".
    OpenFolder,
}

/// `key`'s runs and version, once landed.
fn resolve(res: &mut Resources, key: StringKey) -> Option<(RichText, u32)> {
    let rich = match res.strings().get(key) {
        StringState::Ready(t) => t.rich().clone(),
        StringState::Pending | StringState::Failed(_) => return None,
    };
    Some((rich, res.strings().version(key)))
}

/// An Eden string with `%num1%`, `%num2%`.
fn eden_args(text: EdenText, a: u32, b: u32) -> StringKey {
    StringKey::EdenArgs {
        text,
        nums: [a, b, 0],
        strs: [None; 2],
    }
}

/// The "Any" key.
const ANY: StringKey = StringKey::Eden {
    text: EdenText::PlaybooksAny,
    num: None,
};

/// The columns' widths: [`COLUMNS`] by the factor `fit`.
fn widths_at(fit: Unit) -> [Unit; 6] {
    COLUMNS.map(|w| w * fit)
}

/// Column `i`'s rect in the row `r`.
fn column(r: Rect, i: usize, widths: &[Unit; 6]) -> Rect {
    let x = widths.iter().take(i).sum::<Unit>();
    let w = widths.get(i).map_or(0.0, |w| (w - GAP).max(0.0));
    Rect::new(r.x + x, r.y, w, r.h)
}

/// The heads' texts.
const HEADS: [EdenText; 6] = [
    EdenText::PlaybooksColName,
    EdenText::PlaybooksColMap,
    EdenText::PlaybooksColTeam,
    EdenText::PlaybooksColProfessions,
    EdenText::PlaybooksColSkills,
    EdenText::PlaybooksColEntries,
];

/// The column heads, each clipped to its column (as `ImGui`'s table).
#[derive(Debug)]
struct Heads([Unit; 6]);

impl Control for Heads {
    fn kind(&self) -> &'static str {
        "playbooks_heads"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        for (i, text) in HEADS.into_iter().enumerate() {
            let key = StringKey::Eden { text, num: None };
            Cells::put(out, res, view, column(view.rect, i, &self.0), Ok(key));
        }
    }
}

/// A row's six cells and their backgrounds, at the columns' `widths`.
#[derive(Debug)]
struct Cells {
    row: PlaybookRow,
    widths: [Unit; 6],
}

impl Cells {
    /// Cell `i`'s rect in the row `r`.
    fn cell(&self, r: Rect, i: usize) -> Rect {
        column(r, i, &self.widths)
    }

    /// Text `key` (or `plain`) in `cell`, clipped to it.
    fn put(
        out: &mut DrawList,
        res: &mut Resources,
        view: &FrameView<'_>,
        cell: Rect,
        key: Result<StringKey, &str>,
    ) {
        let (rich, generation) = match key {
            Ok(k) => match resolve(res, k) {
                Some(t) => t,
                None => return,
            },
            Err(s) => (RichText::from_text(s), 0),
        };
        text::cell_text(out, res, view, &rich, &[], cell, TEXT, generation);
    }
}

impl Control for Cells {
    fn kind(&self) -> &'static str {
        "playbooks_cells"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let row = &self.row;
        if row.running {
            super::skin::solid(out, r, view.scale, RUNNING);
        }
        // Map, Team, Professions, Skills: cells 1-4.
        for (i, &m) in (1..).zip(&row.matches) {
            if m {
                super::skin::solid(out, self.cell(r, i), view.scale, MATCH);
            }
        }
        Self::put(out, res, view, self.cell(r, 0), Err(&row.name));
        let map_id = row.map_id.to_string();
        Self::put(
            out,
            res,
            view,
            self.cell(r, 1),
            row.map.ok_or(map_id.as_str()),
        );
        Self::put(
            out,
            res,
            view,
            self.cell(r, 2),
            Ok(eden_args(
                EdenText::PlaybooksTeamRange,
                row.team[0],
                row.team[1],
            )),
        );
        let icons = self.cell(r, 3);
        if row.professions.is_empty() {
            Self::put(out, res, view, icons, Ok(ANY));
        } else {
            let side = icons.h.min(24.0);
            let y = icons.y + (icons.h - side) * 0.5;
            // An icon past the squeezed column is cut there, as a text is.
            let clip = text::client_clip(view).intersect(view.scale.to_device(icons));
            out.with_clip(clip, |out| {
                for (i, &p) in row.professions.iter().enumerate() {
                    let Some(cell) = super::world_map::profession_icon(u32::from(p)) else {
                        continue;
                    };
                    #[allow(clippy::cast_precision_loss, reason = "ten professions")]
                    let at = Rect::new(icons.x + i as Unit * side, y, side, side);
                    if at.x >= icons.right() {
                        break;
                    }
                    super::skin::image(
                        out,
                        res,
                        super::world_map::PROFESSION_ICONS,
                        Some(cell),
                        at,
                        view.scale,
                        [0xff; 4],
                        Blend::Alpha,
                    );
                }
            });
        }
        let skills = if row.skills == 0 {
            ANY
        } else {
            eden_args(EdenText::PlaybooksSkillCount, row.skills, 0)
        };
        Self::put(out, res, view, self.cell(r, 4), Ok(skills));
        let entries = row.entries.to_string();
        Self::put(out, res, view, self.cell(r, 5), Err(&entries));
    }
}

/// One row's frames.
#[derive(Debug)]
struct RowFrames {
    enabled: FrameId,
    cells: FrameId,
    up: FrameId,
    down: FrameId,
    edit: FrameId,
    delete: FrameId,
}

/// Delete's confirm's identity (**OURS**).
const DELETE_CONFIRM_NAME: &str = "PlaybookDeleteConfirm";

/// A standard button with `text`.
fn eden_button(text: EdenText) -> Box<Button> {
    Box::new(Button::new(
        LabelText::eden(text),
        TextSource::Runtime,
        ButtonSkin::Standard,
    ))
}

/// The open window.
#[derive(Debug)]
pub struct PlaybooksWindow {
    /// The window frame.
    pub window: FrameId,
    list: FrameId,
    rows: Vec<RowFrames>,
    shown: Vec<PlaybookRow>,
    new: FrameId,
    folder: FrameId,
    /// Delete's confirm, while open, and the file it would delete.
    confirm: Option<(ConfirmBox, String)>,
    row_h: Unit,
    /// What each head needs ([`Self::measure`]).
    need: [Unit; 6],
    /// The cells' whole width and the heads' needs [`Self::lay`] last laid
    /// the columns for.
    laid: Option<(Unit, [Unit; 6])>,
    /// The heads' frame.
    heads: FrameId,
    /// The columns' widths: [`COLUMNS`] by the list's width, then each wide
    /// enough for its head ([`Self::lay`]).
    widths: [Unit; 6],
}

impl PlaybooksWindow {
    /// Opens it.
    pub fn open(tree: &mut Tree) -> Self {
        let bh = button::native_height(tree.scale());
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
        // On a screen narrower than the window (the larger interface sizes)
        // the columns narrow by one factor (**OURS**: GWToolbox's window is
        // cut), as the Party Search window's.
        // The screen less the safe padding (`toolbox::screen_room`).
        let area = super::toolbox::screen_room(tree.scale());
        let screen = area.right();
        let fit = ((area.w - left - right - FIXED_W) / cells_w(1.0)).clamp(MIN_FIT, 1.0);
        let width = FIXED_W + cells_w(fit);
        let list_top = TOP_PAD + HEAD_H + GAP;
        let list_h = Unit::from(ROWS) * (bh + GAP);
        let footer = bh + 2.0 * GAP;
        let content = [width, list_top + list_h + footer];
        let rect = Rect::new(
            (screen - width - left - right).clamp(0.0, ORIGIN[0]),
            ORIGIN[1],
            content[0] + left + right,
            content[1] + top_border + bottom,
        );
        let chrome = Window::new(
            LabelText::eden(EdenText::PlaybooksTitle),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("playbooks_window");
        // Narrower than it opens, down to the footer's two
        // buttons: the columns squeeze and cut their texts
        // ([`Self::lay`]) as GWToolbox's do.
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [
                (2.0 * FOOTER_W + GAP + left + right).min(rect.w),
                list_top + (bh + GAP) * 2.0 + footer + top_border + bottom,
            ],
            "QolPlaybooks",
        );
        let heads = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(BOX_W, TOP_PAD, cells_w(fit), HEAD_H),
                Box::new(Heads(widths_at(fit))),
            ),
            TOP_WIDE,
        );
        let list = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, list_top, width, list_h),
                Box::new(ScrollView::new(0.0)),
            ),
            TOP_WIDE | frame_flags::BOTTOM,
        );
        tree.set_wheel_catch(list, true);
        let foot_y = list_top + list_h + GAP;
        let bottom_left = frame_flags::LEFT | frame_flags::BOTTOM;
        let new = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, foot_y, FOOTER_W, bh),
                eden_button(EdenText::PlaybooksNew),
            ),
            bottom_left,
        );
        let folder = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(FOOTER_W + GAP, foot_y, FOOTER_W, bh),
                eden_button(EdenText::PlaybooksOpenFolder),
            ),
            bottom_left,
        );
        // Its saved place (else where it opens), once its parts are
        // anchored to the size they were built for: a place the screen
        // shrinks resizes them with it.
        super::toolbox::place(tree, window, super::toolbox::key::PLAYBOOKS);
        Self {
            window,
            list,
            rows: Vec::new(),
            shown: Vec::new(),
            new,
            folder,
            confirm: None,
            row_h: bh,
            need: [0.0; 6],
            laid: None,
            heads,
            widths: widths_at(fit),
        }
    }

    /// Each frame with the resources: every column at least its head's
    /// width and gap, the room taken from the others
    /// ([`super::measure::fit_heads`]), and the columns by the list's width
    /// ([`Self::lay`]). A head not landed yet keeps the needs as they are.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let mut need = [0.0; 6];
        for (n, text) in need.iter_mut().zip(HEADS) {
            let label = LabelText::eden(text);
            // As `text::cell_text` draws it.
            let m = super::measure::Measure::line(text::DEFAULT_STYLE);
            let Some([w, _]) = super::measure::label_size(res, &scale, &label, &[], m) else {
                self.lay(tree);
                return;
            };
            *n = (w + GAP).ceil();
        }
        self.need = need;
        self.lay(tree);
    }

    /// Lays the columns by the list's width, the one place the rows' frames
    /// are moved: the box and the icon buttons keep theirs, the buttons at
    /// the right (beside the list's bar while it shows), and the six columns
    /// share the rest in their proportions (GWToolbox's
    /// `SizingStretchProp` table). It acts when the width, the heads or the
    /// rows changed.
    fn lay(&mut self, tree: &mut Tree) {
        let Some(list) = tree.rect(self.list) else {
            return;
        };
        let inner = tree
            .control_mut::<ScrollView>(self.list)
            .map_or(list, |v| v.content_rect(list));
        let cells = (inner.w - FIXED_W).max(cells_w(MIN_FIT));
        #[allow(clippy::float_cmp, reason = "a re-layout on any change")]
        if self.laid == Some((cells, self.need)) {
            return;
        }
        self.laid = Some((cells, self.need));
        let mut widths = widths_at(cells / cells_w(1.0));
        super::measure::fit_heads(&mut widths, &self.need);
        self.widths = widths;
        if let Some(h) = tree.control_mut::<Heads>(self.heads) {
            h.0 = widths;
        }
        let mut y = 0.0;
        for f in &self.rows {
            if let Some(c) = tree.control_mut::<Cells>(f.cells) {
                c.widths = widths;
            }
            tree.set_rect(f.enabled, Rect::new(0.0, y, BOX_W, self.row_h));
            tree.set_rect(f.cells, Rect::new(BOX_W, y, cells, self.row_h));
            let mut x = BOX_W + cells;
            for id in [f.up, f.down, f.edit, f.delete] {
                tree.set_rect(id, Rect::new(x, y, ICON_W, self.row_h));
                x += ICON_W + GAP;
            }
            y += self.row_h + GAP;
        }
    }

    /// The playbooks' rows; the frames are built again only when they change.
    pub fn set_rows(&mut self, tree: &mut Tree, rows: Vec<PlaybookRow>) {
        if rows == self.shown {
            return;
        }
        for f in self.rows.drain(..) {
            for id in [f.enabled, f.cells, f.up, f.down, f.edit, f.delete] {
                tree.remove(id);
            }
        }
        for row in &rows {
            // Built without a place: `lay` gives each frame its own.
            let add = |tree: &mut Tree, control: Box<dyn Control>| {
                tree.add(self.list, FrameSpec::new(Rect::default(), control))
            };
            let enabled = add(
                tree,
                Box::new(CheckBox::new(
                    LabelText::Authored(RichText::default()),
                    TextSource::Runtime,
                    row.enabled,
                )),
            );
            let cells = add(
                tree,
                Box::new(Cells {
                    row: row.clone(),
                    widths: self.widths,
                }),
            );
            let icon = |glyph, text| -> Box<dyn Control> {
                Box::new(GlyphButton::new(glyph, StringKey::Eden { text, num: None }))
            };
            let up = add(tree, icon(Glyph::ArrowUp, EdenText::PlaybooksUp));
            let down = add(tree, icon(Glyph::ArrowDown, EdenText::PlaybooksDown));
            let edit = add(tree, icon(Glyph::Edit, EdenText::PlaybooksEdit));
            let delete = add(tree, icon(Glyph::Trash, EdenText::PlaybooksDelete));
            self.rows.push(RowFrames {
                enabled,
                cells,
                up,
                down,
                edit,
                delete,
            });
        }
        #[allow(clippy::cast_precision_loss, reason = "a folder's playbooks")]
        let content = rows.len() as Unit * (self.row_h + GAP);
        let rect = tree.rect(self.list);
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(content);
            if let Some(r) = rect {
                v.fit(r);
            }
        }
        self.shown = rows;
        self.laid = None;
        self.lay(tree);
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// GWToolbox's `ConfirmButton`: Delete opens a modal "Delete this
    /// playbook?" with OK and Cancel.
    fn ask_delete(&mut self, tree: &mut Tree, file: String) {
        if let Some((old, _)) = self.confirm.take() {
            old.close(tree);
        }
        let body = (
            LabelText::eden(EdenText::PlaybooksDeleteConfirm),
            TextSource::Runtime,
        );
        let b = ConfirmBox::open_body(tree, body, OK_CANCEL, 0, DELETE_CONFIRM_NAME);
        self.confirm = Some((b, file));
    }

    /// Row `i`'s Delete button.
    #[must_use]
    pub fn delete_button(&self, i: usize) -> Option<FrameId> {
        self.rows.get(i).map(|f| f.delete)
    }

    /// Delete's confirm answer since the last call: the file's
    /// [`PlaybooksAction::Delete`] on OK; the box closes on either answer.
    pub fn take_confirmed(&mut self, tree: &mut Tree) -> Option<PlaybooksAction> {
        let yes = self.confirm.as_ref()?.0.take_answer(tree)?;
        let (b, file) = self.confirm.take()?;
        b.close(tree);
        yes.then_some(PlaybooksAction::Delete(file))
    }

    /// `notify` is a press on one of the window's controls.
    #[must_use]
    pub fn owns(&self, notify: Notify) -> bool {
        let (Notify::Activated(id) | Notify::CheckedOn(id) | Notify::CheckedOff(id)) = notify
        else {
            return false;
        };
        id == self.new
            || id == self.folder
            || self
                .rows
                .iter()
                .any(|f| [f.enabled, f.up, f.down, f.edit, f.delete].contains(&id))
    }

    /// What `notify` asks for; `None` when it is not the window's or is
    /// Delete (which opens its confirm; see [`Self::take_confirmed`]).
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> Option<PlaybooksAction> {
        let (id, on) = match notify {
            Notify::Activated(id) => (id, None),
            Notify::CheckedOn(id) => (id, Some(true)),
            Notify::CheckedOff(id) => (id, Some(false)),
            _ => return None,
        };
        let footer = if id == self.new {
            Some(PlaybooksAction::New)
        } else if id == self.folder {
            Some(PlaybooksAction::OpenFolder)
        } else {
            None
        };
        let row = self
            .rows
            .iter()
            .position(|f| [f.enabled, f.up, f.down, f.edit, f.delete].contains(&id));
        if footer.is_none() && row.is_none() {
            return None;
        }
        if footer.is_some() {
            return footer;
        }
        let i = row?;
        let f = self.rows.get(i)?;
        let file = self.shown.get(i)?.file.clone();
        if id == f.enabled {
            return on.map(|on| PlaybooksAction::Enable(file, on));
        }
        if id == f.up {
            return Some(PlaybooksAction::Up(i));
        }
        if id == f.down {
            return Some(PlaybooksAction::Down(i));
        }
        if id == f.edit {
            return Some(PlaybooksAction::Edit(file));
        }
        self.ask_delete(tree, file);
        None
    }

    /// Removes the window and Delete's confirm.
    pub fn close(mut self, tree: &mut Tree) {
        if let Some((b, _)) = self.confirm.take() {
            b.close(tree);
        }
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::{Notify, PlaybookRow, PlaybooksAction, PlaybooksWindow};

    fn row(file: &str) -> PlaybookRow {
        PlaybookRow {
            file: file.to_owned(),
            enabled: true,
            name: file.to_owned(),
            map: None,
            map_id: 7,
            team: [1, 8],
            professions: vec![1, 6],
            skills: 0,
            entries: 2,
            matches: [true, true, false, true],
            running: false,
        }
    }

    /// Delete opens its confirm ("Delete this playbook?"): OK deletes the
    /// row's file, Cancel nothing; the box, the arrows and the footer say
    /// what they ask for. Fails when Delete acts on its press.
    #[test]
    fn delete_asks_its_confirm_and_the_rows_say_what_they_ask() {
        let mut t = crate::game::test_support::tree([1280, 1024]);
        let mut w = PlaybooksWindow::open(&mut t);
        w.set_rows(&mut t, vec![row("a.json"), row("b.json")]);
        let del = w.rows[1].delete;
        assert!(w.owns(Notify::Activated(del)));
        assert_eq!(w.on_notify(&mut t, Notify::Activated(del)), None);
        assert_eq!(w.take_confirmed(&mut t), None, "asked, not answered");
        w.confirm
            .as_ref()
            .expect("the confirm")
            .0
            .press_for_test(&mut t, true);
        assert_eq!(
            w.take_confirmed(&mut t),
            Some(PlaybooksAction::Delete("b.json".to_owned()))
        );
        assert!(w.confirm.is_none(), "closed on OK");
        // Cancel: nothing deleted, the box closed.
        let _ = w.on_notify(&mut t, Notify::Activated(del));
        w.confirm
            .as_ref()
            .expect("the confirm")
            .0
            .press_for_test(&mut t, false);
        assert_eq!(w.take_confirmed(&mut t), None);
        assert!(w.confirm.is_none(), "closed on Cancel");
        let up = w.rows[1].up;
        assert_eq!(
            w.on_notify(&mut t, Notify::Activated(up)),
            Some(PlaybooksAction::Up(1))
        );
        let edit = w.rows[0].edit;
        assert_eq!(
            w.on_notify(&mut t, Notify::Activated(edit)),
            Some(PlaybooksAction::Edit("a.json".to_owned()))
        );
        let boxed = w.rows[0].enabled;
        assert_eq!(
            w.on_notify(&mut t, Notify::CheckedOff(boxed)),
            Some(PlaybooksAction::Enable("a.json".to_owned(), false))
        );
        assert_eq!(
            w.on_notify(&mut t, Notify::Activated(w.new)),
            Some(PlaybooksAction::New)
        );
        assert!(!w.owns(Notify::Activated(w.window)));
    }

    /// Dragged wider, the six columns share the width in their proportions,
    /// the box and the icon buttons keep theirs and Delete its distance to
    /// the list's right edge; a head wider than its column still fits; back
    /// at the opening size every frame is where it opened. With more rows
    /// than fit, the buttons stand beside the bar. Fails when `lay` uses the
    /// opening width.
    #[test]
    fn the_columns_follow_a_dragged_width() {
        use crate::game::widgets::scroll_view::ScrollView;
        use crate::game::{Rect, Tree};
        let mut t = crate::game::test_support::tree([1600, 1200]);
        let mut res = crate::game::test_support::resources();
        let mut w = PlaybooksWindow::open(&mut t);
        w.set_rows(&mut t, vec![row("a.json"), row("b.json")]);
        w.measure(&mut t, &mut res);
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        let all = |t: &Tree, w: &PlaybooksWindow| -> Vec<Rect> {
            w.rows
                .iter()
                .flat_map(|f| [f.enabled, f.cells, f.up, f.down, f.edit, f.delete])
                .map(|id| t.rect(id).unwrap())
                .collect()
        };
        let (opened, widths) = (all(&t, &w), w.widths);
        for (a, b) in widths.iter().zip(super::COLUMNS) {
            assert!(near(*a, b), "{widths:?}");
        }
        let r = t.rect(w.window).unwrap();
        let drag = |t: &mut Tree, dw: f32| {
            t.set_rect(w.window, Rect::new(0.0, r.y, r.w + dw, r.h));
        };

        drag(&mut t, 295.0);
        w.measure(&mut t, &mut res);
        let wide = all(&t, &w);
        for (i, (a, b)) in opened.iter().zip(&wide).enumerate() {
            let (dx, dw) = match i % 6 {
                0 => (0.0, 0.0),
                1 => (0.0, 295.0),
                _ => (295.0, 0.0),
            };
            assert!(
                near(b.x, a.x + dx) && near(b.w, a.w + dw),
                "{i}: {a:?} {b:?}"
            );
        }
        for (a, b) in w.widths.iter().zip(super::COLUMNS) {
            assert!(near(*a, b * 1.5), "{:?}", w.widths);
        }
        assert_eq!(t.control_mut::<super::Heads>(w.heads).unwrap().0, w.widths);
        // A long head (Team's) takes its room from the others.
        w.need = [0.0, 0.0, 120.0, 0.0, 0.0, 0.0];
        w.lay(&mut t);
        assert!(near(w.widths[2], 120.0), "{:?}", w.widths);
        assert!(near(w.widths.iter().sum(), 885.0), "{:?}", w.widths);
        w.need = [0.0; 6];

        t.set_rect(w.window, r);
        w.lay(&mut t);
        assert_eq!(all(&t, &w), opened);

        let many = (0..20).map(|i| row(&format!("{i}.json"))).collect();
        w.set_rows(&mut t, many);
        let list = t.rect(w.list).unwrap();
        let room = t
            .control_mut::<ScrollView>(w.list)
            .map(|v| v.content_rect(list).w)
            .unwrap();
        assert!(room < list.w, "the bar shows");
        assert!(t.rect(w.rows[0].delete).unwrap().right() <= room);
    }

    /// Dragged as narrow as it goes, the window is narrower than it opened:
    /// the six columns squeeze in their proportions, the icon buttons keep
    /// their width right of the cells and inside the list (beside its bar
    /// too), and both footer buttons stay whole. Fails when the least width is
    /// the opening one.
    #[test]
    fn the_window_goes_narrower_than_it_opens() {
        use crate::game::Rect;
        use crate::game::widgets::scroll_view::ScrollView;
        let mut t = crate::game::test_support::tree([1600, 1200]);
        let mut w = PlaybooksWindow::open(&mut t);
        w.set_rows(&mut t, vec![row("a.json"), row("b.json")]);
        let opened = t.rect(w.window).unwrap();
        let least = t.resize_min(w.window)[0];
        assert!(least < opened.w, "{least} {opened:?}");
        t.set_rect(w.window, Rect { w: least, ..opened });
        for n in [2, 20] {
            let rows = (0..n).map(|i| row(&format!("{i}.json"))).collect();
            w.set_rows(&mut t, rows);
            w.lay(&mut t);
            let list = t.rect(w.list).unwrap();
            let room = t
                .control_mut::<ScrollView>(w.list)
                .map(|v| v.content_rect(list).w)
                .unwrap();
            assert_eq!(n == 20, room < list.w, "the bar shows with 20 rows");
            let k = w.widths[0] / super::COLUMNS[0];
            assert!(k < 1.0, "{:?}", w.widths);
            for (a, b) in w.widths.iter().zip(super::COLUMNS) {
                assert!((a - b * k).abs() < 0.01, "{:?}", w.widths);
            }
            let first = &w.rows[0];
            let cells = t.rect(first.cells).unwrap();
            assert!((w.widths.iter().sum::<f32>() - cells.w).abs() < 0.01);
            let mut end = cells.right();
            for id in [first.up, first.down, first.edit, first.delete] {
                let r = t.rect(id).unwrap();
                assert!((r.w - super::ICON_W).abs() < 0.01 && r.x >= end - 0.01);
                end = r.right();
            }
            assert!(end <= room + 0.01, "{end} {room}");
        }
        let (new, folder) = (t.rect(w.new).unwrap(), t.rect(w.folder).unwrap());
        assert!(new.right() <= folder.x);
        assert!(folder.right() <= t.rect(w.list).unwrap().right() + 0.01);
    }

    /// A profession icon the squeezed column holds only in part draws, cut at
    /// the column's edge. Fails when it is left out, or drawn whole.
    #[test]
    fn a_partly_fitting_profession_icon_is_cut() {
        use crate::game::{Control as _, DrawList, FrameId, FrameView, Rect, UiImage};
        let t = crate::game::test_support::tree([1600, 1200]);
        let mut res = crate::game::test_support::resources();
        res.insert_image(UiImage {
            file_id: crate::game::world_map::PROFESSION_ICONS,
            width: 11,
            height: 1,
            rgba: vec![255_u8; 44].into(),
        });
        let mut shown = |professions: &[u8], width| {
            let cells = super::Cells {
                row: super::PlaybookRow {
                    professions: professions.to_vec(),
                    ..row("a.json")
                },
                widths: [100.0, 100.0, 60.0, width, 60.0, 60.0],
            };
            let rect = Rect::new(0.0, 0.0, 600.0, 24.0);
            let mut out = DrawList::new(t.scale().to_device(rect));
            cells.draw(
                &FrameView::new(FrameId(1), rect, t.scale()),
                &mut out,
                &mut res,
            );
            let art = t.scale().to_device(cells.cell(rect, 3));
            let icons = out.into_draws().into_iter().filter(|d| d.clip == art);
            icons
                .map(|d| d.mesh.vertices.as_chunks::<4>().0.len())
                .sum::<usize>()
        };
        assert_eq!(shown(&[1, 6], 60.0), 2, "both whole");
        assert_eq!(shown(&[1, 6], 40.0), 2, "the second cut");
        assert_eq!(shown(&[1, 6], 20.0), 1, "the second past the edge");
    }

    /// A row's buttons are GWToolbox's icons (arrow up, arrow down, edit,
    /// trash), each `ICON_W` wide, in that order left to right.
    /// Fails with labelled buttons.
    #[test]
    fn a_row_s_buttons_are_gwtoolbox_s_icons() {
        use crate::game::main_window::icons::Glyph;
        use crate::game::widgets::glyph_button::GlyphButton;
        let mut t = crate::game::test_support::tree([1280, 1024]);
        let mut w = PlaybooksWindow::open(&mut t);
        w.set_rows(&mut t, vec![row("a.json")]);
        let f = &w.rows[0];
        let mut left = 0.0;
        for (id, want) in [
            (f.up, Glyph::ArrowUp),
            (f.down, Glyph::ArrowDown),
            (f.edit, Glyph::Edit),
            (f.delete, Glyph::Trash),
        ] {
            let glyph = t.control_mut::<GlyphButton>(id).map(|b| b.glyph());
            assert_eq!(glyph, Some(want));
            let r = t.rect(id).unwrap();
            assert!((r.w - super::ICON_W).abs() < 1e-3 && r.x > left, "{want:?}");
            left = r.x;
        }
    }
}
