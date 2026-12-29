//! GWToolbox's Drop Tracker window
//! (`Windows/DropTrackerWindow.cpp` `Draw` 284–366): the disabled warning,
//! the Clear button, the totals, the Group By choice, and the table — every
//! drop (Time, Item, Type, Rarity, Qty, Value(Gold), Map), or one row per
//! group (the key, Count, Total Qty; the weapon table's Weapon Type, Count,
//! Damage Range, Requirement, Total Qty, Avg Value). The rules are
//! `eden_client::qol::drops`'; the host builds the [`DropTrackerView`].
//!
//! **OURS**: the window is the client's captioned window at GWToolbox's
//! first-use size (600 × 400), resizable (its place and size are kept); the
//! Group By combo is a button stepping through its entries; the table has no
//! scroll bar — the drop table shows its newest rows that fit, a group table
//! its first; a group row does not open (GWToolbox's tree nodes start closed);
//! every drop row is as tall as the tallest one (GWToolbox's row without an
//! icon is a text line); no "Save to disk". The drop table's Icon column draws
//! each drop's item at "Item Icon Size" (`DrawItemIcon`). The table is
//! `super::widgets::table_columns`' (GWToolbox's `ImGuiTableFlags_Resizable |
//! RowBg`, `Draw` 205/256/316): a column is its width (a stretch column its
//! share) or its widest text, whichever is wider; a header edge drag sizes it
//! (saved in the layout file), a double click resets it; every other row has a
//! band; a side bar scrolls it when wider than the window
//! (`ImGuiTableFlags_ScrollX` **OURS**: GWToolbox's tables clip). The sizes are
//! units (they follow the interface size as the other toolbox windows' do; they
//! were px, so the text outgrew them at the larger sizes), the lines and the
//! button rows the shared form's ([`super::form`]).
//!
//! Source: layout from GWToolbox++ `DropTrackerWindow.cpp`
//! (`origin/dev` `090f4ef59`).

use std::cell::Cell as Cell2;

use eden_client::eden_text::EdenText;
use eden_client::ui_strings::StringKey;

use super::alcohol::plain;
use super::form::Form;
use super::layout::{FramePosition, WindowKey};
use super::strings::StringState;
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::scroll_bar::BAR_WIDTH;
use super::widgets::table_columns::{self, CELL_PAD, Columns, Drag, ROW_BAND, Shared, SideBar};
use super::widgets::window_frame::{self, Window, client_border};
use super::{
    ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, MouseButton, Notify,
    Rect, Resources, TextSource, Tree, UiScale, Unit, skin,
};

/// The frame name.
pub const FRAME_NAME: &str = "EdenDropTracker";
/// The window's style word: the salvage dialog's (a close box).
pub const WINDOW_STYLE: u32 = super::salvage::WINDOW_STYLE;
/// `SetNextWindowSize(ImVec2(600, 400))`, units.
pub const SIZE: [Unit; 2] = [600.0, 400.0];
/// A cell's text inset (**OURS**, `ImGui`'s cell padding).
const PAD: Unit = 4.0;
/// A table row's text inset above and below (`ImGui`'s `CellPadding.y`).
const CELL_PAD_Y: Unit = 2.0;
///The button band's top
/// in the client area: under the "tracking is off" warning line while it
/// shows, else at the top (GWToolbox draws the warning only when off; the
/// line was kept empty above the buttons).
fn band_top(tracking: bool, line: Unit) -> Unit {
    if tracking { 0.0 } else { line }
}
/// The Clear button's width (**OURS**).
const CLEAR_W: Unit = 90.0;
/// The "Group By:" label's width (**OURS**).
const GROUP_LABEL_W: Unit = 110.0;
/// The Group By button's width (`SetNextItemWidth(120)`).
const GROUP_W: Unit = 120.0;
/// The narrowest a resize leaves the table: the button band
/// (**OURS**).
const MIN_W: Unit = CLEAR_W + PAD + GROUP_LABEL_W + GROUP_W;
/// The table fills the client area.
const FILL: u32 = super::layout::frame_flags::LEFT
    | super::layout::frame_flags::RIGHT
    | super::layout::frame_flags::TOP
    | super::layout::frame_flags::BOTTOM;
/// The disabled warning's colour (`ImVec4(1, 1, 0, 1)`), also the gold
/// total's.
pub const YELLOW: [u8; 4] = [0xff, 0xff, 0x00, 0xff];
/// `ImGuiCol_Text`.
pub const TEXT: [u8; 4] = [0xff; 4];
/// The header row's colour (the client's heading gold, **OURS**).
const HEADER: [u8; 4] = [0xe8, 0xd0, 0x8a, 0xff];
/// A column's edge in the header (`ImGuiCol_TableBorderLight`).
const EDGE: [u8; 4] = [0x3b, 0x3b, 0x40, 0xff];
/// The layout file's key for the saved column widths.
const KEY: WindowKey = super::toolbox::key::DROP_TRACKER;
/// Anchored at the left, bottom and right (the side bar).
const SIDE: u32 = super::layout::frame_flags::LEFT
    | super::layout::frame_flags::RIGHT
    | super::layout::frame_flags::BOTTOM;

/// One cell's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellText {
    /// A client string, an Eden string or a coded name, by key.
    Key(StringKey),
    /// Literal text (a time, a number).
    Plain(String),
    /// Keys and literals in a row ("Sword (Slashing)", "9 Swordsmanship"),
    /// drawn once every key has landed; a nested join draws nothing.
    Join(Vec<CellText>),
}

/// One cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Its text.
    pub text: CellText,
    /// Its colour.
    pub colour: [u8; 4],
}

impl Cell {
    /// Literal text in the text colour.
    #[must_use]
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: CellText::Plain(text.into()),
            colour: TEXT,
        }
    }

    /// An Eden string in the text colour.
    #[must_use]
    pub const fn eden(text: EdenText) -> Self {
        Self {
            text: CellText::Key(StringKey::Eden { text, num: None }),
            colour: TEXT,
        }
    }
}

/// One column: its title and its width in units (`None`: it stretches).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Column {
    /// `TableSetupColumn`'s label.
    pub title: EdenText,
    /// `ImGuiTableColumnFlags_WidthFixed`'s width; `None` for
    /// `WidthStretch`.
    pub width: Option<f32>,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DropTrackerView {
    /// `IsTrackingEnabled()` (else the warning line).
    pub tracking: bool,
    /// The Group By button's label (`group_mode_names[mode]`).
    pub mode: Option<EdenText>,
    /// "Total drops: N".
    pub total: u32,
    /// "Total Gold Value: N".
    pub gold: u32,
    /// The table's columns.
    pub columns: Vec<Column>,
    /// The table's rows.
    pub rows: Vec<Vec<Cell>>,
    /// Show the newest rows that fit (the drop table), else the first.
    pub tail: bool,
    /// "Item Icon Size", units (0: no icons).
    pub icon_size: Unit,
    /// Each drop row's icon in the first column (`DrawItemIcon`); empty for
    /// a group table.
    pub icons: Vec<Option<eden_client::qol::drops::DropIcon>>,
}

/// What a press on the window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropAction {
    /// `ClearDropHistory`.
    Clear,
    /// The next Group By mode.
    NextMode,
    /// The close box.
    Close,
}

#[derive(Debug, Default)]
struct TableFrame {
    view: DropTrackerView,
    generation: u32,
    /// The columns.
    cols: Shared,
    /// A header column edge being dragged.
    drag: Option<Drag>,
    /// The generation, unit size and language the texts were last
    /// measured at with every text landed.
    settled: Cell2<Option<(u32, u32, u32)>>,
}

/// Each column's given width over `width` units: a fixed one its
/// width, a stretch one its share of what the fixed ones leave.
fn bases(columns: &[Column], width: Unit) -> Vec<Unit> {
    let fixed: Unit = columns.iter().filter_map(|c| c.width).sum();
    let stretch = columns.iter().filter(|c| c.width.is_none()).count();
    #[allow(clippy::cast_precision_loss, reason = "a few columns")]
    let share = (width - fixed).max(0.0) / (stretch.max(1) as Unit);
    columns.iter().map(|c| c.width.unwrap_or(share)).collect()
}

/// `text`'s width with the cell padding, units; `None` while a key is
/// pending. A join is its parts' widths (a nested join nothing).
fn text_width(
    cols: &mut Columns,
    res: &mut Resources,
    scale: &UiScale,
    text: &CellText,
) -> Option<Unit> {
    match text {
        CellText::Key(key) => cols.measure_key(res, scale, *key),
        CellText::Plain(s) => Some(cols.measure_plain(res, scale, s)),
        CellText::Join(parts) => parts.iter().try_fold(CELL_PAD, |acc, part| match part {
            CellText::Join(_) => Some(acc),
            _ => text_width(cols, res, scale, part).map(|w| acc + w - CELL_PAD),
        }),
    }
}

#[allow(clippy::too_many_arguments, reason = "one text request")]
fn draw_text(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    rich: &eden_client::ui_art::RichText,
    rect: Rect,
    colour: [u8; 4],
    generation: u32,
) {
    let req = TextRequest {
        text: rich,
        rect,
        style: text::DEFAULT_STYLE,
        extra_effects: 0,
        colour: Some(colour),
        flags: LayoutFlags(LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE),
        hovered_anchor: None,
        slots: &[],
        frame: view.id,
        generation,
    };
    let clip = text::client_clip(view).intersect(view.scale.to_device(rect));
    out.with_clip(clip, |l| {
        let _ = text::text(l, res, &req, view.scale);
    });
}

/// A table row's height under the header: a line and the cell padding, or
/// the icon's side and the padding when the drop table shows icons taller.
fn body_row_h(line: Unit, v: &DropTrackerView) -> Unit {
    let icons = v.icon_size > 0.0 && !v.icons.is_empty();
    let content = if icons { line.max(v.icon_size) } else { line };
    content + 2.0 * CELL_PAD_Y
}

/// `DrawItemIcon`: `ImGui::Image` of the drop's item at `at`, its full
/// image, clipped to its column's `cell` (`Resources::GetItemImage`; the
/// inventory's icon of its model file and dye).
fn draw_icon(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    icon: &eden_client::qol::drops::DropIcon,
    at: Rect,
    cell: Rect,
) {
    let dye = eden_client::ui_art::ItemDye {
        flags: icon.flags,
        color: icon.color,
        material: icon.material,
    };
    let Some((tex, _)) = res.item_icon(icon.file_id, dye) else {
        return;
    };
    let clip = text::client_clip(view).intersect(view.scale.to_device(cell));
    out.with_clip(clip, |l| {
        l.push_quad(
            view.scale.to_device(at),
            [0.0, 0.0, 1.0, 1.0],
            tex,
            [0xff; 4],
            super::Blend::Alpha,
        );
    });
}

impl TableFrame {
    /// Draws `cell` in `rect`.
    fn cell(
        &self,
        out: &mut DrawList,
        res: &mut Resources,
        view: &FrameView<'_>,
        cell: &Cell,
        rect: Rect,
    ) {
        match &cell.text {
            CellText::Key(key) => {
                if let StringState::Ready(t) = res.strings().get(*key) {
                    let rich = t.rich().clone();
                    let version = res.strings().version(*key);
                    draw_text(out, res, view, &rich, rect, cell.colour, version);
                }
            }
            CellText::Plain(s) => {
                draw_text(
                    out,
                    res,
                    view,
                    &plain(s),
                    rect,
                    cell.colour,
                    self.generation,
                );
            }
            CellText::Join(parts) => {
                let mut rich = plain("");
                rich.runs.clear();
                let mut generation = self.generation;
                for part in parts {
                    match part {
                        CellText::Key(key) => {
                            let StringState::Ready(t) = res.strings().get(*key) else {
                                return;
                            };
                            rich.runs.extend(t.rich().runs.iter().cloned());
                            generation = generation.wrapping_add(res.strings().version(*key));
                        }
                        CellText::Plain(s) => rich.runs.extend(plain(s).runs),
                        CellText::Join(_) => {}
                    }
                }
                draw_text(out, res, view, &rich, rect, cell.colour, generation);
            }
        }
    }

    /// The header row's top and the row height, frame-local units: the
    /// button band (under the warning line only while tracking is off), then
    /// the totals line, as `draw` lays them out.
    fn header_y(scale: &UiScale, tracking: bool) -> (Unit, Unit) {
        let form = Form::at(scale);
        let row_h = form.line_h + 2.0 * CELL_PAD_Y;
        (
            band_top(tracking, form.line_h) + form.row_h + form.line_h,
            row_h,
        )
    }

    /// The columns' spans over a frame `width` units wide.
    fn spans(&self, width: Unit) -> Vec<(Unit, Unit)> {
        self.cols.borrow().spans(&bases(&self.view.columns, width))
    }

    /// Each column's widest text, its title or a cell's, into the
    /// columns; skipped once every text landed at this generation and
    /// scale.
    fn measure(&self, res: &mut Resources, scale: &UiScale) {
        let at = (
            self.generation,
            scale.px_per_unit.to_bits(),
            scale.inputs.language,
        );
        if self.settled.get() == Some(at) {
            return;
        }
        let mut cols = self.cols.borrow_mut();
        let mut pending = false;
        let mut widest = Vec::with_capacity(self.view.columns.len());
        for c in &self.view.columns {
            let key = StringKey::Eden {
                text: c.title,
                num: None,
            };
            let w = cols.measure_key(res, scale, key);
            pending |= w.is_none();
            widest.push(w.unwrap_or(0.0));
        }
        for row in &self.view.rows {
            for (cell, m) in row.iter().zip(widest.iter_mut()) {
                match text_width(&mut cols, res, scale, &cell.text) {
                    Some(w) => *m = m.max(w),
                    None => pending = true,
                }
            }
        }
        cols.set_text(widest);
        self.settled.set((!pending).then_some(at));
    }
}

impl Control for TableFrame {
    fn kind(&self) -> &'static str {
        "eden_drop_log"
    }

    /// Nothing is drawn past a smaller window's edge.
    fn clips_self(&self) -> bool {
        true
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let form = Form::at(view.scale);
        let (line, pad, button_h) = (form.line_h, PAD, form.row_h);
        let r = view.rect;
        let v = &self.view;
        // The warning line, then the button band with "Group By:".
        if !v.tracking {
            let warning = Cell {
                colour: YELLOW,
                ..Cell::eden(EdenText::DropDisabled)
            };
            self.cell(out, res, view, &warning, Rect::new(r.x, r.y, r.w, line));
        }
        let band = r.y + band_top(v.tracking, line);
        let label = Rect::new(r.x + CLEAR_W + pad, band, GROUP_LABEL_W, button_h);
        self.cell(out, res, view, &Cell::eden(EdenText::DropGroupBy), label);
        // The totals.
        let totals = band + button_h;
        let half = r.w * 0.5;
        let total = Cell {
            text: CellText::Key(StringKey::Eden {
                text: EdenText::DropTotal,
                num: Some(v.total),
            }),
            colour: TEXT,
        };
        self.cell(out, res, view, &total, Rect::new(r.x, totals, half, line));
        let gold = Cell {
            text: CellText::Key(StringKey::Eden {
                text: EdenText::DropGoldTotal,
                num: Some(v.gold),
            }),
            colour: YELLOW,
        };
        self.cell(
            out,
            res,
            view,
            &gold,
            Rect::new(r.x + half, totals, half, line),
        );
        // The table: its header, then the rows that fit, each a line and
        // `ImGui`'s cell padding above and below; a drop row as tall as its
        // icon when that is taller (`ImGui::Image` in the row).
        let row_h = line + 2.0 * CELL_PAD_Y;
        let icons = v.icon_size > 0.0 && !v.icons.is_empty();
        let body_h = body_row_h(line, v);
        let top = totals + line;
        // The columns grown to their text,
        // scrolled left by the side bar's offset.
        self.measure(res, view.scale);
        let spans = self.spans(r.w);
        let ox = r.x - self.cols.borrow().offset();
        for ((x, w), c) in spans.iter().zip(&v.columns) {
            let cell = Cell {
                colour: HEADER,
                ..Cell::eden(c.title)
            };
            let at = Rect::new(ox + x + pad, top, (w - pad).max(0.0), row_h);
            self.cell(out, res, view, &cell, at);
            let edge = Rect::new(ox + x + w - 1.0, top + 2.0, 1.0, (row_h - 4.0).max(0.0));
            skin::solid(out, edge, view.scale, EDGE);
        }
        let first = top + row_h;
        let room = ((r.bottom() - first) / body_h).floor().max(0.0);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a non-negative row count"
        )]
        let fit = room as usize;
        let skip = if v.tail {
            v.rows.len().saturating_sub(fit)
        } else {
            0
        };
        for (i, row) in v.rows.iter().skip(skip).take(fit).enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "a few dozen rows")]
            let y = first + body_h * i as Unit;
            if skip.saturating_add(i) % 2 == 1 {
                skin::solid(out, Rect::new(r.x, y, r.w, body_h), view.scale, ROW_BAND);
            }
            if icons
                && let (Some(Some(icon)), Some(&(x, w))) =
                    (v.icons.get(skip.saturating_add(i)), spans.first())
            {
                let cell = Rect::new(ox + x, y, w, body_h);
                let side = v.icon_size;
                let at = Rect::new(cell.x + PAD, y + CELL_PAD_Y, side, side);
                draw_icon(out, res, view, icon, at, cell);
            }
            for ((x, w), cell) in spans.iter().zip(row) {
                let at = Rect::new(ox + x + pad, y, (w - pad).max(0.0), body_h);
                self.cell(out, res, view, cell, at);
            }
        }
    }

    /// A press on the header row's column edge starts a drag.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if let FrameEvent::Press(p) = ev {
            let (top, row_h) = Self::header_y(view.scale, self.view.tracking);
            if p[1] < top || p[1] >= top + row_h {
                return None;
            }
        }
        let spans = self.spans(view.rect.w);
        table_columns::header_event(&self.cols, &mut self.drag, &spans, view, ev);
        None
    }

    /// A double click on a header column edge resets the column.
    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        let (top, row_h) = Self::header_y(view.scale, self.view.tracking);
        let on_header = ev.pos[1] >= top && ev.pos[1] < top + row_h;
        if ev.button == MouseButton::Primary && ev.pressed && ev.double && on_header {
            let spans = self.spans(view.rect.w);
            table_columns::header_double(&self.cols, &spans, ev.pos[0]);
        }
        None
    }
}

/// Each column's layout-file id.
fn ids(columns: &[Column]) -> impl Iterator<Item = u32> + '_ {
    columns.iter().map(|c| table_columns::column_id(c.title))
}

/// The open window.
#[derive(Debug)]
pub struct DropTrackerWindow {
    /// The window.
    pub window: FrameId,
    table: FrameId,
    clear: FrameId,
    mode: FrameId,
    /// The side bar under the table.
    bar: FrameId,
    /// The columns the table and the bar share.
    cols: Shared,
}

impl DropTrackerWindow {
    /// Opens it centred (`SetNextWindowCenter`) at [`SIZE`].
    #[must_use]
    pub fn open(tree: &mut Tree, view: &DropTrackerView) -> Self {
        let scale = *tree.scale();
        let form = Form::at(&scale);
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let [w, h] = SIZE;
        let size = [
            (left + w + right).min(scale.screen[0]),
            (top + h + bottom).min(scale.screen[1]),
        ];
        let rect = Rect::new(
            ((scale.screen[0] - size[0]) * 0.5).floor().max(0.0),
            ((scale.screen[1] - size[1]) * 0.5).floor().max(0.0),
            size[0],
            size[1],
        );
        // **OURS**: sized by its grips as GWToolbox's
        // `ImGui` window is; the table takes the client area (its columns
        // share the width, the rows that fit the height).
        let button_h = form.row_h;
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::eden(EdenText::OptionsDropTrackerWindow),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
            [
                left + MIN_W + right,
                top + 4.0 * form.line_h + button_h + bottom,
            ],
            FRAME_NAME,
        );
        let cols = Shared::default();
        let client = [size[0] - left - right, size[1] - top - bottom];
        let table = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, 0.0, client[0], client[1]),
                Box::new(TableFrame {
                    cols: cols.clone(),
                    ..TableFrame::default()
                }),
            ),
            FILL,
        );
        // The side bar, no height until the columns pass the table.
        let bar = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, client[1], client[0], 0.0),
                Box::new(SideBar::new(cols.clone())),
            ),
            SIDE,
        );
        let band = top + band_top(view.tracking, form.line_h);
        let button = |tree: &mut Tree, x: Unit, w: Unit, text: EdenText| {
            tree.add(
                window,
                FrameSpec::new(
                    Rect::new(left + x, band, w, button_h),
                    Box::new(Button::new(
                        LabelText::eden(text),
                        TextSource::Runtime,
                        ButtonSkin::Standard,
                    )),
                ),
            )
        };
        let clear = button(tree, 0.0, CLEAR_W, EdenText::DropClear);
        let mode = button(
            tree,
            CLEAR_W + PAD + GROUP_LABEL_W,
            GROUP_W,
            view.mode.unwrap_or(EdenText::DropGroupNone),
        );
        let out = Self {
            window,
            table,
            clear,
            mode,
            bar,
            cols,
        };
        super::toolbox::place(tree, window, super::toolbox::key::DROP_TRACKER);
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// Re-projects `view`; new columns (another Group By) take their
    /// saved widths; then [`Self::sync`].
    pub fn update(&self, tree: &mut Tree, view: &DropTrackerView) {
        let mut new_columns = false;
        if let Some(f) = tree.control_mut::<TableFrame>(self.table)
            && f.view != *view
        {
            new_columns = f.view.columns != view.columns;
            f.view = view.clone();
            f.generation = f.generation.wrapping_add(1);
        }
        if new_columns {
            let saved: Vec<Option<Unit>> = ids(&view.columns)
                .map(|id| tree.column_width(KEY, id))
                .collect();
            let mut c = self.cols.borrow_mut();
            c.clear_widths();
            for (i, w) in saved.into_iter().enumerate() {
                c.set_user(i, w);
            }
        }
        self.sync(tree);
        if let Some(b) = tree.control_mut::<Button>(self.mode) {
            b.set_label_key(StringKey::Eden {
                text: view.mode.unwrap_or(EdenText::DropGroupNone),
                num: None,
            });
        }
        // The band follows the warning line.
        let [_, top, _, _] = client_border(WINDOW_STYLE);
        let line = Form::at(tree.scale()).line_h;
        let y = top + band_top(view.tracking, line);
        for id in [self.clear, self.mode] {
            if let Some(r) = tree.rect(id) {
                super::toolbox::put(tree, id, Rect::new(r.x, y, r.w, r.h));
            }
        }
    }

    /// A finished column drag is saved in the
    /// layout file; the side bar shows, the table shortened by it, while the
    /// columns are wider than the table.
    pub fn sync(&self, tree: &mut Tree) {
        let Some(columns) = tree
            .control_mut::<TableFrame>(self.table)
            .map(|f| f.view.columns.clone())
        else {
            return;
        };
        let users = {
            let mut c = self.cols.borrow_mut();
            c.take_dirty()
                .then(|| (0..columns.len()).map(|i| c.user(i)).collect::<Vec<_>>())
        };
        for (id, w) in ids(&columns).zip(users.unwrap_or_default()) {
            tree.set_column_width(KEY, id, w);
        }
        let (Some(table), Some(bar)) = (tree.rect(self.table), tree.rect(self.bar)) else {
            return;
        };
        let total = self.cols.borrow().total(&bases(&columns, table.w));
        let need = total > table.w + 0.5;
        if need != (bar.h > 0.0) {
            let bar_h = if need { BAR_WIDTH } else { 0.0 };
            let [l, t, _, _] = tree.content_inset(self.window);
            let size = tree.content_size(self.window);
            let rows_h = (table.h + bar.h - bar_h).max(0.0);
            let rows = Rect::new(table.x - l, table.y - t, table.w, rows_h);
            let strip = Rect::new(bar.x - l, rows.bottom(), bar.w, bar_h);
            tree.set_position(self.table, FramePosition::from_rect(rows, size, FILL));
            tree.set_position(self.bar, FramePosition::from_rect(strip, size, SIDE));
        }
        if let Some(b) = tree.control_mut::<SideBar>(self.bar) {
            b.view.set_content_width(if need { total } else { 0.0 });
        }
    }

    /// What it shows (tests).
    #[must_use]
    pub fn view(&self, tree: &mut Tree) -> DropTrackerView {
        tree.control_mut::<TableFrame>(self.table)
            .map_or_default(|f| f.view.clone())
    }

    /// The action `n` asks for, if it is this window's.
    #[must_use]
    pub fn action(&self, n: Notify) -> Option<DropAction> {
        match n {
            Notify::Activated(id) if id == self.clear => Some(DropAction::Clear),
            Notify::Activated(id) if id == self.mode => Some(DropAction::NextMode),
            Notify::CloseClicked(id) if id == self.window => Some(DropAction::Close),
            _ => None,
        }
    }

    /// The Clear and Group By buttons (tests).
    #[must_use]
    pub const fn buttons(&self) -> [FrameId; 2] {
        [self.clear, self.mode]
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{ScaleInputs, UiScale, UiScaleLevel};

    fn tree() -> Tree {
        crate::game::test_support::stepped_tree([1280, 800])
    }

    /// The Clear and Group By buttons and the close box ask for their
    /// actions; nothing else is the window's; the view is kept.
    #[test]
    fn its_buttons_and_close_box_ask_for_their_actions() {
        let mut tree = tree();
        let view = DropTrackerView {
            tracking: true,
            mode: Some(EdenText::DropGroupMap),
            total: 2,
            ..DropTrackerView::default()
        };
        let w = DropTrackerWindow::open(&mut tree, &view);
        let [clear, mode] = w.buttons();
        assert_eq!(w.action(Notify::Activated(clear)), Some(DropAction::Clear));
        assert_eq!(
            w.action(Notify::Activated(mode)),
            Some(DropAction::NextMode)
        );
        assert_eq!(
            w.action(Notify::CloseClicked(w.window)),
            Some(DropAction::Close)
        );
        assert_eq!(w.action(Notify::Activated(w.window)), None);
        assert_eq!(w.view(&mut tree), view);
        w.close(&mut tree);
    }

    fn table_view(item: &str) -> DropTrackerView {
        DropTrackerView {
            tracking: true,
            columns: vec![
                Column {
                    title: EdenText::DropGroupMap,
                    width: Some(70.0),
                },
                Column {
                    title: EdenText::DropTotal,
                    width: None,
                },
            ],
            rows: vec![vec![Cell::plain("12:00"), Cell::plain(item)]; 3],
            ..DropTrackerView::default()
        }
    }

    /// Catches the icon size not growing a drop row, a group table (no icons)
    /// or size 0 growing one.
    #[test]
    #[allow(clippy::float_cmp, reason = "exact unit heights")]
    fn a_drop_row_is_as_tall_as_its_icon() {
        let icon = eden_client::qol::drops::DropIcon {
            file_id: 1,
            flags: 0,
            color: 0,
            material: 0,
        };
        let mut v = table_view("x");
        let line = 16.0;
        let text = line + 2.0 * CELL_PAD_Y;
        v.icon_size = 48.0;
        assert_eq!(body_row_h(line, &v), text, "a group table: no icons");
        v.icons = vec![Some(icon); 3];
        assert_eq!(body_row_h(line, &v), 48.0 + 2.0 * CELL_PAD_Y);
        v.icon_size = 0.0;
        assert_eq!(body_row_h(line, &v), text);
        v.icon_size = 8.0;
        assert_eq!(body_row_h(line, &v), text, "a small icon keeps the line");
    }

    /// A fixed column keeps its width, a stretch one
    /// takes what is left.
    #[test]
    #[allow(clippy::float_cmp, reason = "exact unit widths")]
    fn a_stretch_column_takes_the_rest() {
        let v = table_view("x");
        assert_eq!(bases(&v.columns, 300.0), [70.0, 230.0]);
    }

    /// A drag on the first column's header edge sizes it and the next
    /// sync saves it; another Group By and back, it opens at that width.
    /// **Fails if** the drag, the save or the reload is lost.
    #[test]
    #[allow(clippy::float_cmp, reason = "exact unit widths")]
    #[allow(clippy::many_single_char_names, reason = "the drag's coordinates")]
    fn a_header_drag_sizes_a_column_and_is_kept() {
        let mut tree = tree();
        let v = table_view("x");
        let w = DropTrackerWindow::open(&mut tree, &v);
        let t = tree.abs_rect(w.table).unwrap_or_default();
        let (top, row_h) = TableFrame::header_y(tree.scale(), v.tracking);
        let (x, y) = (t.x + 70.0, t.y + top + row_h * 0.5);
        let unit = tree.scale().px_per_unit;
        let at = |p: [Unit; 2]| [p[0] * unit, p[1] * unit];
        crate::game::test_support::drag(&mut tree, at([x - 1.0, y]), at([x + 29.0, y]));
        assert_eq!(w.cols.borrow().user(0), Some(100.0));
        w.update(&mut tree, &v);
        let id = table_columns::column_id(EdenText::DropGroupMap);
        assert_eq!(tree.column_width(KEY, id), Some(100.0));
        let other = DropTrackerView {
            columns: vec![Column {
                title: EdenText::DropGoldTotal,
                width: Some(50.0),
            }],
            ..v.clone()
        };
        w.update(&mut tree, &other);
        assert_eq!(w.cols.borrow().user(0), None);
        w.update(&mut tree, &v);
        assert_eq!(w.cols.borrow().user(0), Some(100.0));
    }

    /// A cell wider than the window grows its column once drawn and
    /// the side bar shows under the table; narrower again, it goes.
    /// **Fails if** the column does not grow or the bar never shows.
    #[test]
    #[allow(clippy::float_cmp, reason = "exact unit widths")]
    fn a_wide_cell_grows_its_column_and_shows_the_side_bar() {
        let mut tree = tree();
        let mut res = crate::game::test_support::resources();
        crate::game::test_support::insert_ascii_faces(&mut res);
        let wide = table_view(&"W".repeat(200));
        let w = DropTrackerWindow::open(&mut tree, &wide);
        let before = tree.rect(w.table).unwrap_or_default();
        let _ = tree.frame(&mut res);
        w.update(&mut tree, &wide);
        assert_eq!(tree.rect(w.bar).unwrap_or_default().h, BAR_WIDTH);
        let table = tree.rect(w.table).unwrap_or_default();
        assert!((before.h - table.h - BAR_WIDTH).abs() < 1e-3, "{table:?}");
        let narrow = table_view("x");
        w.update(&mut tree, &narrow);
        let _ = tree.frame(&mut res);
        w.update(&mut tree, &narrow);
        assert_eq!(tree.rect(w.bar).unwrap_or_default().h, 0.0);
    }

    /// The grip sizes it and the table takes the client area
    /// (its columns and rows follow its rect); the buttons stay at the top
    /// left. Fails with `resizable: [false, false]`, or with the table added
    /// without the anchor.
    #[test]
    fn its_grip_sizes_it_and_the_table_follows() {
        let mut tree = tree();
        let w = DropTrackerWindow::open(&mut tree, &DropTrackerView::default());
        let table = tree.rect(w.table).unwrap_or_default();
        let clear = tree.rect(w.clear).unwrap_or_default();
        let [before, after] = crate::game::toolbox::drag_grip(&mut tree, w.window, [100.0, 50.0]);
        assert!((after.w - before.w - 100.0).abs() < 1e-3, "{after:?}");
        let grown = tree.rect(w.table).unwrap_or_default();
        assert!((grown.w - table.w - 100.0).abs() < 1e-3, "{grown:?}");
        assert!((grown.h - table.h - 50.0).abs() < 1e-3, "{grown:?}");
        assert_eq!(tree.rect(w.clear), Some(clear));
    }

    /// At every interface size the window is
    /// GWToolbox's 600 x 400 units (cut to the screen) and its buttons are
    /// form rows. Fails with the sizes in px (the Level4 window is narrower
    /// than 600 units).
    #[test]
    fn its_sizes_are_units_and_its_buttons_form_rows() {
        for level in UiScaleLevel::ALL {
            let res = crate::game::test_support::stepped_resources();
            let mut t = Tree::new(UiScale::new(
                ScaleInputs::desktop(level),
                &res.heights(0),
                [1280, 800],
            ));
            let w = DropTrackerWindow::open(&mut t, &DropTrackerView::default());
            let [left, _, right, _] = client_border(WINDOW_STYLE);
            let r = t.rect(w.window).unwrap_or_default();
            // Cut to the screen less the safe padding (`Tree::keep_area`).
            let want = (left + SIZE[0] + right).min(t.keep_area(w.window).w);
            assert!((r.w - want).abs() < 1e-3, "{level:?} {r:?}");
            let form = Form::at(t.scale());
            for b in w.buttons() {
                let h = t.rect(b).unwrap_or_default().h;
                assert!((h - form.row_h).abs() < 1e-3, "{level:?}");
            }
            assert_eq!(
                crate::game::form::row_mismatches(&t, w.window),
                Vec::<String>::new()
            );
        }
    }

    ///While tracking the
    /// buttons sit at the client area's top (no empty warning line above
    /// them); tracking off puts the warning line above them, and turning it
    /// on again moves them back up. Fails if the band is always a line down.
    #[test]
    fn the_buttons_sit_at_the_top_unless_the_warning_shows() {
        let mut tree = tree();
        let on = DropTrackerView {
            tracking: true,
            ..DropTrackerView::default()
        };
        let w = DropTrackerWindow::open(&mut tree, &on);
        let [_, top, _, _] = client_border(WINDOW_STYLE);
        let line = Form::at(tree.scale()).line_h;
        let y = |tree: &Tree| w.buttons().map(|b| tree.rect(b).map(|r| r.y));
        assert_eq!(y(&tree), [Some(top); 2]);
        w.update(&mut tree, &DropTrackerView::default());
        assert_eq!(y(&tree), [Some(top + line); 2], "under the warning");
        w.update(&mut tree, &on);
        assert_eq!(y(&tree), [Some(top); 2]);
    }
}
