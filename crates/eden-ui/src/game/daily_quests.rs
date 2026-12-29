//! GWToolbox's Daily Quests window (`DailyQuests::Draw`,
//! `DailyQuestsWindow.cpp` 1288–1497): a Date column, then one column per
//! rotation, a row per day (Today, Tomorrow, then dates), scrolling.
//! **OURS**: an Eden feature ported from GWToolbox; shown from the Options
//! (`EdenPref::DailyQuestsWindow`, hidden by default as GWToolbox's
//! windows). The rules are `eden_client::daily_quests`'.
//!
//! A click on a cell is the host's ([`DailyQuestsWindow::take_click`]): it
//! sends the travel of GWToolbox's context menu, only on that click. A right
//! click is the host's too ([`DailyQuestsWindow::take_cell_menu`]): it opens
//! that menu.
//!
//! Eden's divergences: GWToolbox's left click subscribes; Eden's is the
//! menu's travel (subscriptions are not ported). A column is
//! GWToolbox's width or its widest text, whichever is wider; a drag on a
//! header column's edge sizes it (saved in the layout file); every other
//! row has a band; the table scrolls sideways when wider than the window
//! (GWToolbox's window starts 300 px wide and clips). The window opens at
//! most [`MAX_WIDTH_PX`] wide. No "other Searing" checkbox in the window
//! (its Options row), no legend lines.
//!
//! Source: layout from GWToolbox++ `DailyQuestsWindow.cpp`
//! (`origin/dev` `090f4ef59`).

use std::cell::Cell;

use eden_client::eden_text::EdenText;
use eden_client::ui_strings::StringKey;

use super::alcohol::plain;
use super::form::Form;
use super::layout::WindowKey;
use super::layout::{FramePosition, frame_flags};
use super::strings::{StringState, slot_values};
use super::text::{self, LabelText};
use super::widgets::scroll_bar::BAR_WIDTH;
use super::widgets::scroll_view::ScrollView;
use super::widgets::table_columns::{self, Drag, ROW_BAND, Shared, SideBar};
use super::widgets::window_frame::{self, Window, client_border};
use super::{
    ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, MouseButton, Notify,
    Rect, Resources, TextSource, Tree, UiScale, Unit,
};

/// The frame name.
pub const FRAME_NAME: &str = "EdenDailyQuests";
/// The Observer Parties table's frame name (`eden-cli` `hud::qol_observer`).
pub const OBSERVER_PARTIES_NAME: &str = "EdenObserverParties";
/// The least width, px (**OURS**).
const MIN_WIDTH_PX: f32 = 200.0;
/// Anchored at the left, top and right (the width follows).
const WIDE: u32 = frame_flags::LEFT | frame_flags::TOP | frame_flags::RIGHT;
/// Anchored at the left, bottom and right (the side bar).
const SIDE: u32 = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::BOTTOM;
/// The window's style word: the salvage dialog's (a close box).
pub const WINDOW_STYLE: u32 = super::salvage::WINDOW_STYLE;
/// A row's height, px (**OURS**).
const LINE_PX: f32 = 18.0;
/// A line's text inset above and below, units
/// (`ImGui`'s `CellPadding.y`): a line is at least the form's line and this.
const CELL_PAD_Y: Unit = 2.0;
/// A footed window's distance from the screen's top
/// and bottom when cut to it (the Hotkeys window's, **OURS**).
const SCREEN_MARGIN: Unit = 24.0;
/// The rows the window shows before it scrolls (**OURS**).
const VISIBLE_ROWS: usize = 20;
/// A cell menu's width, units (`OnNicholasContextMenu`'s buttons,
/// `250 * FontScale`).
const CELL_MENU_W: Unit = 250.0;
/// The columns menu's first width, units (it widens
/// to its labels once drawn).
const MENU_W: Unit = 120.0;
/// The widest the window opens, px (**OURS**); wider columns scroll.
pub const MAX_WIDTH_PX: f32 = 1220.0;

/// The widest a window may open across the
/// screen, device px: its width less `SCREEN_MARGIN` each side.
#[must_use]
pub fn screen_room_px(tree: &Tree) -> f32 {
    let scale = tree.scale();
    ((scale.screen[0] - 2.0 * SCREEN_MARGIN) * scale.px_per_unit).max(0.0)
}
/// The headers' colour (the client's heading gold, **OURS**).
const HEADER: [u8; 4] = [0xe8, 0xd0, 0x8a, 0xff];
/// A resizable column's edge in the header (`ImGuiCol_TableBorderLight`,
/// `ImGui`'s dark default `(0.23, 0.23, 0.25)`), and under the pointer
/// (`ImGuiCol_SeparatorHovered`'s blue, `(0.26, 0.59, 0.98, 0.78)`).
const EDGE: [[u8; 4]; 2] = [[0x3b, 0x3b, 0x40, 0xff], [0x42, 0x96, 0xfa, 0xc7]];
/// GWToolbox's `normal_color`.
const TEXT: [u8; 4] = [0xff; 4];

/// One column: its header and its GWToolbox width, px (its least: it grows
/// to its text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column {
    /// The header.
    pub header: EdenText,
    /// The width, px.
    pub width_px: u32,
}

/// A cell's text: a string key, or literal text
/// (a party's name, a profession's letters).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellText {
    /// A client or Eden string.
    Key(StringKey),
    /// Literal text.
    Text(String),
}

impl From<StringKey> for CellText {
    fn from(key: StringKey) -> Self {
        Self::Key(key)
    }
}

/// One row: its day and a cell per column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayRow {
    /// "Today" / "Tomorrow" ([`StringKey::Eden`]), or `None` for [`Self::date`].
    pub day: Option<StringKey>,
    /// The date, when [`Self::day`] is `None`.
    pub date: String,
    /// Each column's name (`None` while there is none).
    pub cells: Vec<Option<CellText>>,
    /// The row's icon, an image file id (an archive file or a
    /// runtime image, `Resources::insert_image`), drawn square at the row's
    /// left before its day (GWToolbox's Completion rows: `ImGui::Image`
    /// before the name). `None`: no icon.
    pub icon: Option<u32>,
    /// `Some(cell)` when [`Self::icon`] is a skill's: it is
    /// drawn as the skill bar's icon control with that border cell
    /// (`skillbar::slot::draw_skill_icon`).
    pub skill_border: Option<u32>,
    /// Further images drawn over [`Self::icon`] on its
    /// square, in order (GWToolbox's `CompositeIconButton`: a Completion map
    /// row's completion marks).
    pub layers: Vec<u32>,
    /// The sheet frame [`Self::icon`] and
    /// [`Self::layers`] show (GWToolbox's `icon_uv_offset`: an Eye of the
    /// North mission's second sprite when completed).
    pub frame: u32,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DailyView {
    /// The Date column's width, px.
    pub date_px: u32,
    /// The columns after it.
    pub columns: Vec<Column>,
    /// The rows.
    pub rows: Vec<DayRow>,
    /// A row's height, px; 0 is `LINE_PX`. The
    /// Completion window's is GWToolbox's list row (24).
    pub line_px: u32,
}

impl DailyView {
    /// A row's height, px.
    fn row_px(&self) -> f32 {
        #[allow(clippy::cast_precision_loss, reason = "a few px")]
        match self.line_px {
            0 => LINE_PX,
            px => px as f32,
        }
    }

    /// Each column's given width, units at `unit` px per unit, the first
    /// column's first.
    #[allow(clippy::cast_precision_loss, reason = "px widths")]
    fn bases(&self, unit: f32) -> Vec<Unit> {
        let unit = unit.max(f32::EPSILON);
        std::iter::once(self.date_px)
            .chain(self.columns.iter().map(|c| c.width_px))
            .map(|px| px as f32 / unit)
            .collect()
    }
}

/// A landed key's text in `rect` (nothing while pending).
fn draw_key(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    key: StringKey,
    rect: Rect,
    colour: [u8; 4],
) {
    if let StringState::Ready(t) = res.strings().get(key) {
        // A literal name's runs fill its slots.
        let slots = slot_values(&t);
        let version = res.strings().version(key);
        text::cell_text(out, res, view, t.rich(), &slots, rect, colour, version);
    }
}

/// The header line.
#[derive(Debug)]
struct HeaderFrame {
    view: DailyView,
    /// The first column's header (`DailyDate`, or another table's).
    first: EdenText,
    /// The table's columns.
    cols: Shared,
    /// A column edge being dragged.
    drag: Option<Drag>,
    /// Where a right click asked for the columns'
    /// menu (absolute), until the window opens it.
    menu_at: Option<[Unit; 2]>,
}

impl HeaderFrame {
    /// Each column's header key, the first column's first.
    fn keys(&self) -> Vec<StringKey> {
        std::iter::once(self.first)
            .chain(self.view.columns.iter().map(|c| c.header))
            .map(|text| StringKey::Eden { text, num: None })
            .collect()
    }

    /// The columns' spans at `view`'s scale, units.
    fn spans(&self, view: &FrameView<'_>) -> Vec<(Unit, Unit)> {
        let unit = view.scale.px_per_unit;
        self.cols.borrow().spans(&self.view.bases(unit))
    }
}

impl Control for HeaderFrame {
    fn kind(&self) -> &'static str {
        "eden_daily_header"
    }

    /// A window narrower than the columns clips them (no text
    /// past the frame).
    fn clips_self(&self) -> bool {
        true
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let keys = self.keys();
        // The widths the rows measured this frame (they draw first);
        // nothing past the rows' visible width (their bar's column).
        let (spans, off, seen) = {
            let c = self.cols.borrow();
            let spans = c.spans(&self.view.bases(view.scale.px_per_unit));
            (spans, c.offset(), c.seen().unwrap_or(r.w))
        };
        let right = r.x + seen.min(r.w);
        let hot = view
            .pointer
            .and_then(|p| table_columns::edge_at(&spans, p[0] - r.x + off));
        for (i, (&key, &(x, w))) in keys.iter().zip(&spans).enumerate() {
            let at = Rect::new(r.x + x - off, r.y, w, r.h);
            let shown = Rect {
                w: (at.right().min(right) - at.x).max(0.0),
                ..at
            };
            if shown.w > 0.0 {
                draw_key(out, res, view, key, shown, HEADER);
            }
            if at.right() <= right {
                let colour = if hot == Some(i) { EDGE[1] } else { EDGE[0] };
                let edge = Rect::new(at.right() - 1.0, r.y + 2.0, 1.0, (r.h - 4.0).max(0.0));
                super::skin::solid(out, edge, view.scale, colour);
            }
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let spans = self.spans(view);
        table_columns::header_event(&self.cols, &mut self.drag, &spans, view, ev);
        None
    }

    /// A double click on a column's edge gives it back its own width.
    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        if ev.button == MouseButton::Primary && ev.pressed && ev.double {
            let spans = self.spans(view);
            table_columns::header_double(&self.cols, &spans, ev.pos[0]);
        }
        // `TableHeadersRow`'s right click.
        if ev.button == MouseButton::Secondary && ev.pressed && ev.inside {
            self.menu_at = Some([view.rect.x + ev.pos[0], view.rect.y + ev.pos[1]]);
        }
        None
    }

    fn takes_other_buttons(&self) -> bool {
        true
    }
}

/// An entry's icon cell, px (GWToolbox's
/// `Mission::icon_size` 48 at font scale 1).
const CELL_PX: f32 = 48.0;
/// Between two cells, px (`ItemSpacing`, **OURS**).
const CELL_GAP_PX: f32 = 4.0;

/// A row's place, frame-local px: `[x, y, side]` and
/// whether it is an icon cell (else a full-width line `side` tall).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slot {
    x: f32,
    y: f32,
    side: f32,
    cell: bool,
}

/// The rows.
#[derive(Debug, Default)]
struct GridFrame {
    view: DailyView,
    generation: u32,
    /// The cell under the last press.
    pressed: Option<(usize, usize)>,
    /// A cell clicked, for the host.
    clicked: Option<(usize, usize)>,
    /// A cell right-clicked and where (absolute), for the host's menu
    /// (`IsItemClicked(ImGuiMouseButton_Right)`).
    menu_cell: Option<((usize, usize), [Unit; 2])>,
    /// Each `(file, sheet cell)`'s ink box ([`ink_box`]),
    /// computed once when first drawn.
    ink: std::cell::RefCell<std::collections::BTreeMap<(u32, u32), [f32; 4]>>,
    /// The entries as icon cells (GWToolbox's
    /// Completion with "View as list" off), the other rows as lines.
    icons: bool,
    /// A press on a row's first column is one on its first cell
    /// ([`DailyQuestsWindow::click_names`]).
    names: bool,
    /// The least row height, px: the form's line
    /// and its padding at the opening's scale (the text outgrew
    /// [`LINE_PX`] at the larger interface sizes).
    min_line_px: f32,
    /// The table's columns.
    cols: Shared,
    /// The first column's header (measured with the others).
    first: Option<EdenText>,
    /// The generation, unit size and language the cells were last
    /// measured at with every text landed ([`Self::measure`]).
    settled: Cell<Option<(u32, u32, u32)>>,
}

/// (**OURS**): the box, as fractions `[x0, y0, x1, y1]`
/// of `cell`, round the texels of `file` inside it with any alpha (the
/// whole cell when none has, or the pixels cannot be read).
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    reason = "texel maths inside the checked image and its cell"
)]
fn ink_box(res: &mut Resources, file: u32, cell: super::skin::ImageCell) -> [f32; 4] {
    const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    let Some(img) = res.pixels(file) else {
        return WHOLE;
    };
    let (offset, extent) = cell.texels();
    let [w, h] = [img.width, img.height].map(|v| v as usize);
    if img.rgba.len() < w * h * 4 {
        return WHOLE;
    }
    let mut bounds: Option<[u32; 4]> = None;
    for y in 0..extent[1] {
        for x in 0..extent[0] {
            let (ax, ay) = ((offset[0] + x) as usize, (offset[1] + y) as usize);
            if ax >= w || ay >= h || img.rgba[(ay * w + ax) * 4 + 3] == 0 {
                continue;
            }
            let b = bounds.get_or_insert([x, y, x + 1, y + 1]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
        }
    }
    bounds.map_or(WHOLE, |b| {
        let (cw, ch) = (extent[0].max(1) as f32, extent[1].max(1) as f32);
        [
            b[0] as f32 / cw,
            b[1] as f32 / ch,
            b[2] as f32 / cw,
            b[3] as f32 / ch,
        ]
    })
}

impl GridFrame {
    /// Whether `row` is drawn as an icon cell (an entry with an icon, in the
    /// icon grid).
    fn is_cell(&self, row: &DayRow) -> bool {
        self.icons && (row.icon.is_some() || row.skill_border.is_some())
    }

    /// A row's height, px: the view's, at least [`Self::min_line_px`].
    fn line_px(&self) -> f32 {
        self.view.row_px().max(self.min_line_px)
    }

    /// Each row's [`Slot`] over `width` px, and the
    /// content's height, px. Rows: one line each. The icon grid: each run of
    /// entries becomes `per_row = floor(width / pitch)` columns filled
    /// column by column (`ImGui::Columns`, `items_per_col = ceil(n /
    /// per_row)`), the other rows lines between them.
    fn slots(&self, width: f32) -> (Vec<Slot>, f32) {
        let line = self.line_px();
        let pitch = CELL_PX + CELL_GAP_PX;
        let per_row = (width / pitch).floor().max(1.0);
        let mut out = Vec::with_capacity(self.view.rows.len());
        let mut y = 0.0_f32;
        let mut i = 0;
        let rows = &self.view.rows;
        while let Some(row) = rows.get(i) {
            if !self.is_cell(row) {
                out.push(Slot {
                    x: 0.0,
                    y,
                    side: line,
                    cell: false,
                });
                y += line;
                i = i.saturating_add(1);
                continue;
            }
            let run = rows
                .get(i..)
                .map_or(0, |r| r.iter().take_while(|r| self.is_cell(r)).count());
            #[allow(clippy::cast_precision_loss, reason = "a few hundred entries")]
            let per_col = (run as f32 / per_row).ceil().max(1.0);
            for k in 0..run {
                #[allow(clippy::cast_precision_loss, reason = "a few hundred entries")]
                let k = k as f32;
                let (col, r) = ((k / per_col).floor(), k % per_col);
                out.push(Slot {
                    x: col * pitch,
                    y: y + r * pitch,
                    side: CELL_PX,
                    cell: true,
                });
            }
            y += per_col * pitch;
            i = i.saturating_add(run);
        }
        (out, y)
    }

    /// The `(row, column)` at frame-local `p` (units), `px_per_unit`, over
    /// `width` units.
    fn cell_at(&self, p: [Unit; 2], unit: f32, width: Unit) -> Option<(usize, usize)> {
        let (x, y) = (p[0] * unit, p[1] * unit);
        if x < 0.0 || y < 0.0 {
            return None;
        }
        let (slots, _) = self.slots(width * unit);
        let row = slots.iter().position(|s| {
            let w = if s.cell { s.side } else { width * unit };
            x >= s.x && x < s.x + w && y >= s.y && y < s.y + s.side
        })?;
        if slots.get(row).is_some_and(|s| s.cell) {
            return Some((row, 0));
        }
        let cols = self.cols.borrow();
        let tx = p[0] + cols.offset();
        let spans = cols.spans(&self.view.bases(unit));
        if self.names && spans.first().is_some_and(|&(cx, w)| tx < cx + w) {
            return Some((row, 0));
        }
        let col = spans
            .iter()
            .skip(1)
            .position(|&(cx, w)| tx >= cx && tx < cx + w)?;
        Some((row, col))
    }

    /// The icon column's width inside the Date column, a
    /// line square (`line_h` units) when any row has an icon, else 0.
    fn icon_w(&self, line_h: Unit) -> Unit {
        if self
            .view
            .rows
            .iter()
            .any(|r| r.icon.is_some() && !self.is_cell(r))
        {
            line_h
        } else {
            0.0
        }
    }

    /// Each column's widest text, its header or a cell's (the first
    /// column's with the row icon's `icon_w` units), into the columns; skipped once every text
    /// has landed at this generation and scale.
    fn measure(&self, res: &mut Resources, scale: &UiScale, icon_w: Unit) {
        let at = (
            self.generation,
            scale.px_per_unit.to_bits(),
            scale.inputs.language,
        );
        let mut cols = self.cols.borrow_mut();
        if self.settled.get() == Some(at) {
            return;
        }
        let mut pending = false;
        // The headers first (the header line draws after the rows).
        let mut widest: Vec<Unit> = std::iter::once(self.first)
            .chain(self.view.columns.iter().map(|c| Some(c.header)))
            .map(|h| {
                h.and_then(|text| cols.measure_key(res, scale, StringKey::Eden { text, num: None }))
                    .unwrap_or(0.0)
            })
            .collect();
        let mut grow = |widest: &mut Vec<Unit>, i: usize, w: Option<Unit>| match w {
            Some(w) => {
                if let Some(m) = widest.get_mut(i) {
                    *m = m.max(w);
                }
            }
            None => pending = true,
        };
        for row in self.view.rows.iter().filter(|r| !self.is_cell(r)) {
            let day = match row.day {
                Some(key) => cols.measure_key(res, scale, key),
                None => Some(cols.measure_plain(res, scale, &row.date)),
            };
            grow(&mut widest, 0, day.map(|w| w + icon_w));
            for (i, cell) in row.cells.iter().enumerate() {
                let w = match cell {
                    Some(CellText::Key(key)) => cols.measure_key(res, scale, *key),
                    Some(CellText::Text(text)) => Some(cols.measure_plain(res, scale, text)),
                    None => continue,
                };
                grow(&mut widest, i.saturating_add(1), w);
            }
        }
        cols.set_text(widest);
        self.settled.set((!pending).then_some(at));
    }
}

impl Control for GridFrame {
    fn kind(&self) -> &'static str {
        "eden_daily_grid"
    }

    #[allow(
        clippy::too_many_lines,
        clippy::many_single_char_names,
        clippy::similar_names,
        reason = "the grid's rows in order; rect / row terms"
    )]
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let unit = view.scale.px_per_unit.max(f32::EPSILON);
        let line_h = self.line_px() / unit;
        let r = view.rect;
        let icon_w = self.icon_w(line_h);
        // The columns grown to their text, scrolled
        // left by the side bar's offset.
        self.measure(res, view.scale, icon_w);
        let (spans, off) = {
            let c = self.cols.borrow();
            (c.spans(&self.view.bases(unit)), c.offset())
        };
        let ox = r.x - off;
        let date = spans.first().map_or(0.0, |&(_, w)| w);
        // Each row at its slot (rows: one line each).
        let (slots, _) = self.slots(r.w * unit);
        let mut odd = false;
        for (row, slot) in self.view.rows.iter().zip(slots) {
            let line_x = if slot.cell { r.x } else { ox };
            let (sx, y, side) = (
                line_x + slot.x / unit,
                r.y + slot.y / unit,
                slot.side / unit,
            );
            // Every other line's band (`ImGuiTableFlags_RowBg`).
            let band = !slot.cell && odd;
            odd ^= !slot.cell;
            if y + side < view.clip.y || y > view.clip.bottom() {
                continue;
            }
            if band {
                super::skin::solid(out, Rect::new(r.x, y, r.w, side), view.scale, ROW_BAND);
            }
            if let Some(border) = row.skill_border {
                super::skillbar::slot::draw_skill_icon(
                    row.icon,
                    border,
                    Rect::new(sx, y, side, side),
                    TEXT,
                    out,
                    res,
                    view.scale,
                );
            } else if let Some(file) = row.icon {
                // GWToolbox's `CalculateUvCrop`
                // (`ImGuiAddons.cpp`, under `CompositeIconButton`): an image
                // wider or taller than its square keeps its top-left square.
                // A world-map icon's sheet is two frames side by side: frame 0.
                // The layers on the same square, and
                // the row's frame of each sheet (**OURS**: crop the art to
                // its ink):
                // only the union of their ink boxes ([`ink_box`]) is drawn,
                // scaled up to fit the square keeping its aspect, centred
                // (GWToolbox draws the whole frame).
                let layers: Vec<(u32, super::skin::ImageCell)> = std::iter::once(file)
                    .chain(row.layers.iter().copied())
                    .filter_map(|file| {
                        let (_, size) = res.image(file)?;
                        let side = size[0].min(size[1]);
                        Some((
                            file,
                            super::skin::ImageCell {
                                // A sheet of one frame keeps it.
                                index: (size[0].checked_div(side).unwrap_or(1))
                                    .saturating_sub(1)
                                    .min(row.frame),
                                cell: [side, side],
                                sheet: size,
                            },
                        ))
                    })
                    .collect();
                let mut ink: Option<[f32; 4]> = None;
                for &(file, cell) in &layers {
                    let key = (file, cell.index);
                    let cached = self.ink.borrow().get(&key).copied();
                    let b = cached.unwrap_or_else(|| {
                        let b = ink_box(res, file, cell);
                        self.ink.borrow_mut().insert(key, b);
                        b
                    });
                    let u = ink.get_or_insert(b);
                    *u = [
                        u[0].min(b[0]),
                        u[1].min(b[1]),
                        u[2].max(b[2]),
                        u[3].max(b[3]),
                    ];
                }
                let [x0, y0, x1, y1] = ink.unwrap_or([0.0, 0.0, 1.0, 1.0]);
                let (iw, ih) = ((x1 - x0).max(f32::EPSILON), (y1 - y0).max(f32::EPSILON));
                let fit = side / iw.max(ih);
                let (dw, dh) = (iw * fit, ih * fit);
                let dest = Rect::new(sx + (side - dw) * 0.5, y + (side - dh) * 0.5, dw, dh);
                for (file, cell) in layers {
                    let Some((tex, _)) = res.image(file) else {
                        continue;
                    };
                    let (offset, extent) = cell.texels();
                    #[allow(clippy::cast_precision_loss, reason = "texel counts")]
                    let uv = {
                        let axis = |o: u32, e: u32, s: u32, f0: f32, f1: f32| {
                            let (o, e, s) = (o as f32, e as f32, s.max(1) as f32);
                            ((o + f0 * e) / s, (o + f1 * e) / s)
                        };
                        let (u0, u1) = axis(offset[0], extent[0], cell.sheet[0], x0, x1);
                        let (v0, v1) = axis(offset[1], extent[1], cell.sheet[1], y0, y1);
                        [u0, v0, u1, v1]
                    };
                    out.push_quad(
                        view.scale.to_device(dest),
                        uv,
                        tex,
                        TEXT,
                        super::Blend::Alpha,
                    );
                }
            }
            // A cell shows its icon only (its name is the row's in the
            // rows view).
            if slot.cell {
                continue;
            }
            // Generation 0: a glyph band's key holds its characters, so a
            // changed cell bakes its own band and no other's.
            let at = Rect::new(ox + icon_w, y, (date - icon_w).max(0.0), line_h);
            match row.day {
                Some(key) => draw_key(out, res, view, key, at, TEXT),
                None => {
                    text::cell_text(out, res, view, &plain(&row.date), &[], at, TEXT, 0);
                }
            }
            for (cell, &(x, w)) in row.cells.iter().zip(spans.iter().skip(1)) {
                let at = Rect::new(ox + x, y, w, line_h);
                match cell {
                    Some(CellText::Key(key)) => draw_key(out, res, view, *key, at, TEXT),
                    Some(CellText::Text(text)) => {
                        text::cell_text(out, res, view, &plain(text), &[], at, TEXT, 0);
                    }
                    None => {}
                }
            }
        }
    }

    /// The host's controls in the cells scroll sideways with the rows.
    fn child_offset(&self) -> [Unit; 2] {
        [-self.cols.borrow().offset(), 0.0]
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let unit = view.scale.px_per_unit.max(f32::EPSILON);
        match ev {
            FrameEvent::Press(p) => {
                self.pressed = self.cell_at(p, unit, view.rect.w);
                None
            }
            FrameEvent::Release { inside: true } => {
                let cell = self.pressed.take()?;
                self.clicked = Some(cell);
                Some(Notify::Activated(view.id))
            }
            FrameEvent::Release { inside: false } => {
                self.pressed = None;
                None
            }
            _ => None,
        }
    }

    /// A right press on a cell: the host's context menu there.
    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        if ev.button == MouseButton::Secondary && ev.pressed && ev.inside {
            let unit = view.scale.px_per_unit.max(f32::EPSILON);
            if let Some(cell) = self.cell_at(ev.pos, unit, view.rect.w) {
                let at = [view.rect.x + ev.pos[0], view.rect.y + ev.pos[1]];
                self.menu_cell = Some((cell, at));
                // A left button still held is no click any more.
                self.pressed = None;
            }
        }
        None
    }

    fn takes_other_buttons(&self) -> bool {
        true
    }
}

/// The open window.
#[derive(Debug)]
pub struct DailyQuestsWindow {
    /// The window.
    pub window: FrameId,
    view: FrameId,
    header: FrameId,
    grid: FrameId,
    /// The box on the line above the header, if any.
    check: Option<FrameId>,
    /// The side bar under the rows.
    bar: FrameId,
    /// The columns the header, the rows and the bar share.
    cols: Shared,
    /// The layout file's key for the saved widths (its frame name's in
    /// [`super::toolbox::WINDOWS`]; `None`: nothing saved), and each
    /// column's id there, the first column's first.
    saved: (Option<WindowKey>, Vec<u32>),
    /// Each column's given width, px, the first column's first.
    bases_px: Vec<u32>,
    /// The window's width after [`Self::sync`] last widened it to its
    /// measured columns; another width means the user sized it.
    grown: Cell<Option<Unit>>,
    /// It opened at a saved place (then it keeps that width).
    placed: Cell<bool>,
    /// The height [`Self::fit_height`] last gave
    /// the window; `Some(NaN)` once the user sized it (then left alone).
    fitted: Cell<Option<Unit>>,
    /// The widest it opens or widens, px
    /// ([`MAX_WIDTH_PX`], or the screen's room for [`Self::open_wide`]).
    max_px: f32,
    /// The header's open columns menu.
    menu: Cell<Option<FrameId>>,
    /// The open cell menu ([`Self::open_cell_menu`]).
    cell_menu: Cell<Option<FrameId>>,
    /// The rows' width their height was last laid at: the icon grid's
    /// height follows its width ([`Self::sync`]).
    rows_w: Cell<Option<Unit>>,
}

impl DailyQuestsWindow {
    /// Opens it (**OURS** place), `VISIBLE_ROWS` rows tall and as wide as
    /// `view`'s columns.
    #[must_use]
    pub fn open(tree: &mut Tree, view: &DailyView) -> Self {
        Self::open_titled(
            tree,
            view,
            [EdenText::DailyTitle, EdenText::DailyDate],
            FRAME_NAME,
        )
    }

    /// [`Self::open`] as another table (the Completion
    /// and Audio windows): `texts` are its title and its first column's
    /// header, `name` its frame name.
    #[must_use]
    pub fn open_titled(
        tree: &mut Tree,
        view: &DailyView,
        texts: [EdenText; 2],
        name: &'static str,
    ) -> Self {
        Self::open_checked(tree, view, texts, name, None)
    }

    /// [`Self::open_titled`] with, when `check` is `Some((label, on))`, a
    /// check box on a line above the header (the
    /// Completion window's "Hard mode", GWToolbox's `ImGui::Checkbox` on
    /// its top line, `CompletionWindow.cpp` 2199). Its clicks are
    /// [`Self::checked`].
    #[must_use]
    pub fn open_checked(
        tree: &mut Tree,
        view: &DailyView,
        [title, first]: [EdenText; 2],
        name: &'static str,
        check: Option<(EdenText, bool)>,
    ) -> Self {
        Self::open_full(tree, view, [title, first], name, check, MAX_WIDTH_PX)
    }

    /// [`Self::open_titled`] that opens as wide
    /// as its columns up to the screen's room ([`screen_room_px`]), not
    /// [`MAX_WIDTH_PX`] (the Observer Parties' blocks side by side).
    #[must_use]
    pub fn open_wide(
        tree: &mut Tree,
        view: &DailyView,
        texts: [EdenText; 2],
        name: &'static str,
    ) -> Self {
        let max_px = screen_room_px(tree);
        Self::open_full(tree, view, texts, name, None, max_px)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one window build, header to side bar"
    )]
    fn open_full(
        tree: &mut Tree,
        view: &DailyView,
        [title, first]: [EdenText; 2],
        name: &'static str,
        check: Option<(EdenText, bool)>,
        max_px: f32,
    ) -> Self {
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        // The columns and their saved widths; the
        // window opens as wide as they are, at most `max_px`.
        let saved = (super::toolbox::key_named(name), column_ids(first, view));
        let cols = open_columns(tree, &saved);
        let w = cols.borrow().total(&view.bases(unit)).min(max_px / unit);
        // A line is at least the form's (`super::form`).
        let line_h = (LINE_PX / unit).max(Form::at(tree.scale()).line_h + 2.0 * CELL_PAD_Y);
        let min_line_px = line_h * unit;
        // The box's line: the check glyph's height at least.
        let bar_h = if check.is_some() {
            line_h.max(super::widgets::check_box::CHECK_SIZE)
        } else {
            0.0
        };
        #[allow(clippy::cast_precision_loss, reason = "a fixed row count")]
        let h = line_h * VISIBLE_ROWS as Unit;
        let rect = Rect::new(
            20.0,
            80.0,
            left + w + right,
            top + bar_h + line_h + h + bottom,
        );
        // Sized by its grips as GWToolbox's `ImGui` window
        // is; `relayout` follows. Least: a column and three rows.
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::eden(title),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
            [
                left + MIN_WIDTH_PX / unit + right,
                top + bar_h + line_h * 4.0 + bottom,
            ],
            name,
        );
        let check = check.map(|c| add_check(tree, window, Rect::new(0.0, 0.0, w, bar_h), c));
        // The header, the view and the rows follow the window
        // by their anchors (a resize lays them at once, with no frame).
        let scroll = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, bar_h + line_h, w, h),
                Box::new(ScrollView::new(h)),
            ),
            WIDE | frame_flags::BOTTOM,
        );
        let grid = tree.add_anchored(
            scroll,
            FrameSpec::new(
                Rect::new(0.0, 0.0, w, h),
                Box::new(GridFrame {
                    min_line_px,
                    cols: cols.clone(),
                    first: Some(first),
                    ..GridFrame::default()
                }),
            ),
            WIDE,
        );
        // The header after the rows: it draws with this frame's widths.
        let header = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, bar_h, w, line_h),
                Box::new(HeaderFrame {
                    view: DailyView {
                        rows: Vec::new(),
                        ..view.clone()
                    },
                    first,
                    cols: cols.clone(),
                    drag: None,
                    menu_at: None,
                }),
            ),
            WIDE,
        );
        // The side bar, no height until the columns pass the view.
        let bar = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, bar_h + line_h + h, w, 0.0),
                Box::new(SideBar::new(cols.clone())),
            ),
            SIDE,
        );
        let placed = saved
            .0
            .is_some_and(|k| tree.placements().rows.contains_key(&k));
        // After the children: they anchor against the first size.
        if let Some(key) = saved.0 {
            super::toolbox::place(tree, window, key);
        }
        let out = Self {
            window,
            view: scroll,
            header,
            grid,
            check,
            bar,
            cols,
            saved,
            bases_px: std::iter::once(view.date_px)
                .chain(view.columns.iter().map(|c| c.width_px))
                .collect(),
            grown: Cell::new(None),
            placed: Cell::new(placed),
            fitted: Cell::new(None),
            max_px,
            menu: Cell::new(None),
            cell_menu: Cell::new(None),
            rows_w: Cell::new(None),
        };
        out.update(tree, view);
        out
    }

    /// The window's least width holds its check box on one line (GWToolbox's
    /// `ImGui::Checkbox` does not wrap); a narrower window grows to it. Each
    /// frame with the resources; a no-op without a box or while its label is
    /// pending.
    pub fn fit_check(&self, tree: &mut Tree, res: &mut Resources) {
        use super::measure::{Measure, label_size};
        use super::widgets::check_box::{CHECK_GAP, CHECK_SIZE, CheckBox};
        let Some(check) = self.check else {
            return;
        };
        let scale = *tree.scale();
        let Some([label_w, _]) = tree
            .control_mut::<CheckBox>(check)
            .and_then(|c| label_size(res, &scale, c.label(), &[], Measure::line(u32::MAX)))
        else {
            return;
        };
        let [left, _, right, _] = client_border(WINDOW_STYLE);
        let least = left + CHECK_SIZE + CHECK_GAP + label_w + right;
        let [min_w, min_h] = tree.resize_min(self.window);
        if least <= min_w {
            return;
        }
        tree.set_min_size(self.window, [least, min_h]);
        if let Some(r) = tree.rect(self.window)
            && r.w < least
        {
            tree.set_window_rect(self.window, Rect { w: least, ..r });
        }
    }

    /// `Some(on)` when `n` is a click on its box.
    #[must_use]
    pub fn checked(&self, n: Notify) -> Option<bool> {
        match n {
            Notify::CheckedOn(id) if Some(id) == self.check => Some(true),
            Notify::CheckedOff(id) if Some(id) == self.check => Some(false),
            _ => None,
        }
    }

    /// The columns' width as last drawn (grown
    /// to their text, or dragged), device px.
    #[must_use]
    pub fn content_px(&self, tree: &Tree) -> f32 {
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        #[allow(clippy::cast_precision_loss, reason = "px widths")]
        let bases: Vec<Unit> = self.bases_px.iter().map(|&px| px as f32 / unit).collect();
        self.cols.borrow().total(&bases) * unit
    }

    /// No wider than its columns as last
    /// measured (a host that laid them narrower; the reopened window took
    /// the wider one's saved place). That place was the host's, not the
    /// user's: from here the window follows its columns' late text as an
    /// unplaced one does, until the user sizes it.
    pub fn narrow_to_columns(&self, tree: &mut Tree) {
        let Some(r) = tree.rect(self.window) else {
            return;
        };
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        let [left, _, right, _] = client_border(WINDOW_STYLE);
        let w = left + self.content_px(tree) / unit + right;
        self.placed.set(false);
        if w < r.w {
            tree.set_window_rect(self.window, Rect { w, ..r });
        }
        self.grown.set(tree.rect(self.window).map(|r| r.w));
        self.sync(tree);
    }

    /// `ImGui`'s table context menu, a
    /// right click on the header: a check box per switchable column
    /// (`columns`: its header and whether it shows, the host's Options
    /// switches, the one source of truth). Each frame: opens it where the
    /// header was right-clicked; an open one's boxes follow the switches and
    /// its width its labels (a frame after its first draw).
    pub fn header_menu(&self, tree: &mut Tree, columns: &[(EdenText, bool)]) {
        let bits = columns
            .iter()
            .take(32)
            .enumerate()
            .filter(|(_, c)| c.1)
            .fold(0_u32, |b, (i, _)| b | (1 << i));
        let asked = tree
            .control_mut::<HeaderFrame>(self.header)
            .and_then(|h| h.menu_at.take());
        if let Some(at) = asked.filter(|_| !columns.is_empty()) {
            let items = columns
                .iter()
                .map(|&(text, _)| LabelText::eden(text))
                .collect();
            let popup =
                super::widgets::drop_list::DropListPopup::check_menu(items, self.header, bits);
            let size = [MENU_W, popup.check_height()];
            let open = tree.open_popup(self.header, size, Box::new(popup));
            if let Some(id) = open {
                let r = Rect::new(at[0], at[1], size[0], size[1]);
                tree.set_rect(id, super::tree::spec::keep_in_view(r, tree.scale().screen));
            }
            self.menu.set(open);
        }
        let Some(id) = self.menu.get() else {
            return;
        };
        // Closed by the tree (a press outside it, Esc).
        if tree.popup_of(self.header) != Some(id) {
            self.menu.set(None);
            return;
        }
        let need = tree
            .control_mut::<super::widgets::drop_list::DropListPopup>(id)
            .map_or(0.0, |p| {
                p.set_checks(bits);
                p.need_w()
            });
        if let Some(r) = tree.rect(id)
            && need > r.w + 0.5
        {
            let wide = Rect { w: need, ..r };
            tree.set_rect(
                id,
                super::tree::spec::keep_in_view(wide, tree.scale().screen),
            );
        }
    }

    /// The open menu's row `notify` flipped (its
    /// pick), for the host to flip that column's switch; `None` for another
    /// notify.
    pub fn menu_pick(&self, tree: &mut Tree, notify: Notify) -> Option<usize> {
        let id = self
            .menu
            .get()
            .filter(|&id| notify == Notify::Activated(id))?;
        tree.control_mut::<super::widgets::drop_list::DropListPopup>(id)?
            .take_flip()
    }

    /// The open menu's top-left (absolute), for a
    /// host that reopens the window on a column change to open it again
    /// there ([`Self::ask_menu`]).
    #[must_use]
    pub fn menu_at(&self, tree: &Tree) -> Option<[Unit; 2]> {
        let id = self
            .menu
            .get()
            .filter(|&id| tree.popup_of(self.header) == Some(id))?;
        tree.rect(id).map(|r| [r.x, r.y])
    }

    /// Asks for the menu at `at` (absolute), as a
    /// right click there would; the next [`Self::header_menu`] opens it.
    pub fn ask_menu(&self, tree: &mut Tree, at: [Unit; 2]) {
        if let Some(h) = tree.control_mut::<HeaderFrame>(self.header) {
            h.menu_at = Some(at);
        }
    }

    /// `notify` is the open menu's (a pick), for a
    /// host that takes it in its frame ([`Self::menu_pick`]).
    #[must_use]
    pub fn menu_owns(&self, notify: Notify) -> bool {
        self.menu
            .get()
            .is_some_and(|id| notify == Notify::Activated(id))
            || self
                .cell_menu
                .get()
                .is_some_and(|id| notify == Notify::Activated(id))
    }

    /// `notify` is the cell menu's.
    #[must_use]
    pub fn cell_menu_owns(&self, notify: Notify) -> bool {
        self.cell_menu
            .get()
            .is_some_and(|id| notify == Notify::Activated(id))
    }

    /// The cell right-clicked since the last call, `(row, column)`, and
    /// where (absolute units).
    pub fn take_cell_menu(&self, tree: &mut Tree) -> Option<((usize, usize), [Unit; 2])> {
        tree.control_mut::<GridFrame>(self.grid)
            .and_then(|g| g.menu_cell.take())
    }

    /// `ImGui::SetContextMenu`: a menu of `items` at `at` (absolute);
    /// its pick is [`Self::cell_menu_pick`].
    pub fn open_cell_menu(&self, tree: &mut Tree, at: [Unit; 2], items: Vec<LabelText>) {
        let popup =
            super::widgets::drop_list::DropList::new(items, TextSource::Runtime, usize::MAX)
                .popup(self.grid);
        let size = [CELL_MENU_W, popup.check_height()];
        let open = tree.open_popup(self.grid, size, Box::new(popup));
        if let Some(id) = open {
            let r = Rect::new(at[0], at[1], size[0], size[1]);
            tree.set_rect(id, super::tree::spec::keep_in_view(r, tree.scale().screen));
        }
        self.cell_menu.set(open);
    }

    /// The cell menu's row picked by `notify`, the menu closed; `None` for
    /// another notify.
    pub fn cell_menu_pick(&self, tree: &mut Tree, notify: Notify) -> Option<usize> {
        let id = self
            .cell_menu
            .get()
            .filter(|&id| notify == Notify::Activated(id))?;
        let row = tree
            .control_mut::<super::widgets::drop_list::DropListPopup>(id)
            .and_then(super::widgets::drop_list::DropListPopup::take_picked);
        tree.close_popup(id);
        self.cell_menu.set(None);
        row
    }

    /// The columns it was opened with (a change of columns reopens it).
    #[must_use]
    pub fn columns(&self, tree: &mut Tree) -> Vec<Column> {
        tree.control_mut::<HeaderFrame>(self.header)
            .map_or_default(|h| h.view.columns.clone())
    }

    /// Re-projects `view`'s rows (the columns are the opening's) and follows
    /// the window's size.
    pub fn update(&self, tree: &mut Tree, view: &DailyView) {
        let changed = match tree.control_mut::<GridFrame>(self.grid) {
            Some(g) if g.view != *view => {
                g.view = view.clone();
                g.generation = g.generation.wrapping_add(1);
                true
            }
            _ => false,
        };
        if changed {
            self.resize_rows(tree);
        }
        self.sync(tree);
    }

    /// [`Self::sync`] over the columns measured now
    /// at the tree's scale (the draw measures them only after a frame's
    /// sync, so a window opened or rescaled this frame waited a frame to
    /// widen; a shot takes that frame).
    pub fn fit(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let unit = scale.px_per_unit.max(f32::EPSILON);
        if let Some(g) = tree.control_mut::<GridFrame>(self.grid) {
            g.measure(res, &scale, g.icon_w(g.line_px() / unit));
        }
        self.sync(tree);
        // An open menu as wide as its labels now.
        let menu = self.menu.get();
        let need = menu
            .and_then(|id| tree.control_mut::<super::widgets::drop_list::DropListPopup>(id))
            .and_then(|p| p.check_width(res, &scale));
        if let (Some(id), Some(need)) = (menu, need)
            && let Some(r) = tree.rect(id)
        {
            let wide = Rect {
                w: need.max(r.w),
                ..r
            };
            tree.set_rect(id, super::tree::spec::keep_in_view(wide, scale.screen));
        }
    }

    /// Each frame (and on [`Self::update`]): a
    /// finished column drag is saved in the layout file
    /// (`Tree::set_column_width`); the side bar shows, the rows' view
    /// shortened by it, while the columns are wider than the rows' view.
    pub fn sync(&self, tree: &mut Tree) {
        let users = {
            let mut c = self.cols.borrow_mut();
            c.take_dirty().then(|| {
                (0..self.saved.1.len())
                    .map(|i| c.user(i))
                    .collect::<Vec<_>>()
            })
        };
        if let Some(key) = self.saved.0 {
            for (&id, w) in self.saved.1.iter().zip(users.unwrap_or_default()) {
                tree.set_column_width(key, id, w);
            }
        }
        // The icon grid packs as many cells to a line as its width holds, so
        // a new width is a new height and scroll content.
        let rows_w = tree.rect(self.grid).map(|r| r.w);
        if rows_w != self.rows_w.get() {
            self.rows_w.set(rows_w);
            self.resize_rows(tree);
        }
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        #[allow(clippy::cast_precision_loss, reason = "px widths")]
        let bases: Vec<Unit> = self.bases_px.iter().map(|&px| px as f32 / unit).collect();
        let total = self.cols.borrow().total(&bases);
        let (Some(body), Some(bar)) = (tree.rect(self.view), tree.rect(self.bar)) else {
            return;
        };
        let seen = tree
            .control_mut::<ScrollView>(self.view)
            .map_or(body.w, |v| v.content_rect(body).w);
        self.cols.borrow_mut().set_seen(seen);
        // Texts land over several frames (names load late): the window
        // follows each growth until the user sizes it or drags a column.
        let sized = self.grown.get().is_some_and(|w| {
            tree.rect(self.window)
                .is_some_and(|r| (r.w - w).abs() > 0.5)
        });
        let dragged = {
            let c = self.cols.borrow();
            (0..self.bases_px.len()).any(|i| c.user(i).is_some())
        };
        if !sized
            && !dragged
            && self.cols.borrow().measured()
            && total > seen + 0.5
            && self.widen(tree, total - seen)
        {
            self.grown.set(tree.rect(self.window).map(|r| r.w));
            return;
        }
        let need = total > seen + 0.5;
        if need != (bar.h > 0.0) {
            let bar_h = if need { BAR_WIDTH } else { 0.0 };
            let [l, t, _, _] = tree.content_inset(self.window);
            let size = tree.content_size(self.window);
            let rows_h = (body.h + bar.h - bar_h).max(0.0);
            let rows = Rect::new(body.x - l, body.y - t, body.w, rows_h);
            let strip = Rect::new(bar.x - l, rows.bottom(), bar.w, bar_h);
            tree.set_position(
                self.view,
                FramePosition::from_rect(rows, size, WIDE | frame_flags::BOTTOM),
            );
            tree.set_position(self.bar, FramePosition::from_rect(strip, size, SIDE));
        }
        let content = if need { total + (bar.w - seen) } else { 0.0 };
        if let Some(b) = tree.control_mut::<SideBar>(self.bar) {
            b.view.set_content_width(content);
        }
    }

    /// As its columns are measured, a window with no saved
    /// place widens by `more` units (at most its `max_px` wide, kept on
    /// the screen), as it opens as wide as its columns; the next sync fits
    /// the side bar. `true` when its width changed.
    fn widen(&self, tree: &mut Tree, more: Unit) -> bool {
        let Some(r) = tree.rect(self.window) else {
            return false;
        };
        // A saved place read at the open (this widen's own resize saves
        // one too, which must not stop the next).
        if more <= 0.0 || self.placed.get() {
            return false;
        }
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        let [left, _, right, _] = client_border(WINDOW_STYLE);
        let cap = (left + self.max_px / unit + right).max(r.w);
        let w = (r.w + more).min(cap);
        if w <= r.w + 0.5 {
            return false;
        }
        tree.set_window_rect(self.window, Rect { w, ..r });
        tree.rect(self.window)
            .is_some_and(|n| (n.w - r.w).abs() > 0.5)
    }

    /// A click on a row's first column counts as one on its first cell (the
    /// Completion window's names).
    pub fn click_names(&self, tree: &mut Tree) {
        if let Some(g) = tree.control_mut::<GridFrame>(self.grid) {
            g.names = true;
        }
    }

    /// The entries as icon cells (`on`) or rows.
    pub fn set_icons(&self, tree: &mut Tree, on: bool) {
        let Some(g) = tree.control_mut::<GridFrame>(self.grid) else {
            return;
        };
        if g.icons == on {
            return;
        }
        g.icons = on;
        g.generation = g.generation.wrapping_add(1);
        self.resize_rows(tree);
    }

    /// The rows' frame and the scroll content sized to the rows' slots.
    fn resize_rows(&self, tree: &mut Tree) {
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        let Some(r) = tree.rect(self.grid) else {
            return;
        };
        let Some(content) = tree
            .control_mut::<GridFrame>(self.grid)
            .map(|g| g.slots(r.w * unit).1)
        else {
            return;
        };
        let h = content / unit;
        // Anchored: its new height as its position (the width stays the
        // view's).
        let size = tree.content_size(self.view);
        let [l, t, _, _] = tree.content_inset(self.view);
        let local = Rect::new(r.x - l, r.y - t, r.w, h);
        tree.set_position(self.grid, FramePosition::from_rect(local, size, WIDE));
        if let Some(v) = tree.control_mut::<ScrollView>(self.view) {
            v.set_content_height(h);
        }
    }

    /// The window as tall as its rows (the rows'
    /// view shows them all, no empty band), at least its least height, at
    /// most the screen less `SCREEN_MARGIN` above and below, as the Builds
    /// and Enemy windows fit theirs; once the user sizes it, it keeps the
    /// user's height. Call after [`Self::update`].
    pub fn fit_height(&self, tree: &mut Tree) {
        let last = self.fitted.get();
        if last.is_some_and(f32::is_nan) {
            return;
        }
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        let (Some(win), Some(view), Some(grid)) = (
            tree.rect(self.window),
            tree.rect(self.view),
            tree.rect(self.grid),
        ) else {
            return;
        };
        if let Some(h) = last
            && (win.h - h).abs() > 0.5
        {
            self.fitted.set(Some(Unit::NAN));
            return;
        }
        let Some(content) = tree
            .control_mut::<GridFrame>(self.grid)
            .map(|g| g.slots(grid.w * unit).1 / unit)
        else {
            return;
        };
        let min_h = tree.resize_min(self.window)[1];
        let max_h = (tree.scale().screen[1] - 2.0 * SCREEN_MARGIN).max(min_h);
        let want = (win.h - view.h + content).clamp(min_h, max_h);
        if (want - win.h).abs() > 0.5 {
            tree.set_window_rect(self.window, Rect { h: want, ..win });
        }
        self.fitted.set(tree.rect(self.window).map(|r| r.h));
    }

    /// What it shows (tests).
    #[must_use]
    pub fn view(&self, tree: &mut Tree) -> DailyView {
        tree.control_mut::<GridFrame>(self.grid)
            .map_or_default(|g| g.view.clone())
    }

    /// `true` when `n` is a click on its rows.
    #[must_use]
    pub fn is_click(&self, n: Notify) -> bool {
        matches!(n, Notify::Activated(id) if id == self.grid)
    }

    /// The cell last clicked, `(row, column)`, once.
    pub fn take_click(&self, tree: &mut Tree) -> Option<(usize, usize)> {
        tree.control_mut::<GridFrame>(self.grid)
            .and_then(|g| g.clicked.take())
    }

    /// Row `row`'s cell in column `col` in the rows'
    /// frame ([`Self::grid`]), units: a host's control there scrolls with the
    /// rows. `None` past the rows or the columns, or on a cell-grid row.
    pub fn cell_rect(&self, tree: &mut Tree, row: usize, col: usize) -> Option<Rect> {
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        let r = tree.rect(self.grid)?;
        let g = tree.control_mut::<GridFrame>(self.grid)?;
        let (slots, _) = g.slots(r.w * unit);
        let slot = slots.get(row).filter(|s| !s.cell)?;
        let spans = g.cols.borrow().spans(&g.view.bases(unit));
        let &(x, w) = spans.get(col.saturating_add(1))?;
        Some(Rect::new(x, slot.y / unit, w, slot.side / unit))
    }

    /// The rows' frame (tests press it).
    #[must_use]
    pub const fn grid(&self) -> FrameId {
        self.grid
    }

    /// `true` when `n` is its close box.
    #[must_use]
    pub fn closes(&self, n: Notify) -> bool {
        matches!(n, Notify::CloseClicked(id) if id == self.window)
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// Each column's layout-file id, the first column's (`first`) first.
fn column_ids(first: EdenText, view: &DailyView) -> Vec<u32> {
    std::iter::once(first)
        .chain(view.columns.iter().map(|c| c.header))
        .map(table_columns::column_id)
        .collect()
}

/// The columns, with the widths saved under `saved`.
fn open_columns(tree: &Tree, (key, ids): &(Option<WindowKey>, Vec<u32>)) -> Shared {
    let cols = Shared::default();
    if let Some(key) = key {
        let mut c = cols.borrow_mut();
        for (i, &id) in ids.iter().enumerate() {
            c.set_user(i, tree.column_width(*key, id));
        }
    }
    cols
}

/// The box above the header (`label`, ticked when `on`).
fn add_check(
    tree: &mut Tree,
    window: FrameId,
    rect: Rect,
    (label, on): (EdenText, bool),
) -> FrameId {
    tree.add_anchored(
        window,
        FrameSpec::new(
            rect,
            Box::new(super::widgets::check_box::CheckBox::new(
                LabelText::eden(label),
                TextSource::Runtime,
                on,
            )),
        ),
        WIDE,
    )
}

#[cfg(test)]
mod tests {
    use super::{CellText, Column, DailyView, DayRow, GridFrame, MAX_WIDTH_PX};
    use eden_client::eden_text::EdenText;
    use eden_client::ui_strings::StringKey;

    fn view(cols: &[u32]) -> DailyView {
        DailyView {
            date_px: 120,
            columns: cols
                .iter()
                .map(|&w| Column {
                    header: EdenText::DailyZaishenMission,
                    width_px: w,
                })
                .collect(),
            rows: vec![
                DayRow {
                    day: None,
                    date: "2026-11-02".into(),
                    cells: vec![Some(CellText::Key(StringKey::Id(1))); cols.len()],
                    icon: None,
                    skill_border: None,
                    layers: Vec::new(),
                    frame: 0,
                };
                3
            ],
            line_px: 0,
        }
    }

    /// At every interface size a row is at least
    /// the form's line (the text outgrew the 18 px rows at Level4, the lines
    /// overlapped). Fails at Level4 when `line_px` goes back to `row_px`.
    #[test]
    fn a_row_is_at_least_a_form_line_at_every_size() {
        use crate::game::form::Form;
        use crate::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};
        for level in UiScaleLevel::ALL {
            let mut t = Tree::new(UiScale::new(
                ScaleInputs::desktop(level),
                &crate::game::test_support::stepped_heights(),
                [1280, 800],
            ));
            let w = super::DailyQuestsWindow::open(&mut t, &view(&[170, 185]));
            let a = w.cell_rect(&mut t, 0, 0).unwrap();
            let b = w.cell_rect(&mut t, 1, 0).unwrap();
            let line = Form::at(t.scale()).line_h;
            assert!(b.y - a.y >= line - 1e-3, "{level:?} {a:?} {b:?} {line}");
        }
    }

    /// `fit` measures the columns before its sync,
    /// so a window whose text outgrows its given widths widens in the frame
    /// it opens (no draw between). Fails when `fit` is a bare `sync`.
    #[test]
    fn fit_widens_a_window_to_its_text_before_any_draw() {
        let mut narrow = view(&[1]);
        narrow.date_px = 1;
        for row in &mut narrow.rows {
            row.date = "x".repeat(80);
        }
        let mut t = crate::game::test_support::tree([1600, 900]);
        let mut res = crate::game::test_support::resources();
        crate::game::test_support::insert_ascii_faces(&mut res);
        let w = super::DailyQuestsWindow::open(&mut t, &narrow);
        let opened = t.rect(w.window).unwrap().w;
        w.fit(&mut t, &mut res);
        let now = t.rect(w.window).unwrap().w;
        assert!(now > opened + 10.0, "{opened} -> {now}");
    }

    /// GWToolbox's widths are each column's given width; the window
    /// opens as wide as the columns, at most `MAX_WIDTH_PX`. **Fails if**
    /// the columns are scaled down to the cap again (their text clipped).
    #[test]
    fn the_window_opens_as_wide_as_the_columns_up_to_the_cap() {
        let narrow = view(&[170, 185]);
        assert_eq!(narrow.bases(1.0), [120.0, 170.0, 185.0]);
        assert_eq!(narrow.bases(2.0), [60.0, 85.0, 92.5]);
        let mut t = crate::game::test_support::tree([1600, 900]);
        let [l, _, r, _] = super::client_border(super::WINDOW_STYLE);
        let w = super::DailyQuestsWindow::open(&mut t, &narrow);
        let unit = t.scale().px_per_unit;
        let rect = t.rect(w.window).unwrap();
        assert!((rect.w - l - r - 475.0 / unit).abs() < 1e-2, "{rect:?}");
        let wide = view(&[170, 185, 135, 200, 180, 180, 145, 200]);
        let w = super::DailyQuestsWindow::open(&mut t, &wide);
        let rect = t.rect(w.window).unwrap();
        assert!(
            (rect.w - l - r - MAX_WIDTH_PX / unit).abs() < 1e-2,
            "{rect:?}"
        );
        assert_eq!(w.cell_rect(&mut t, 0, 7).map(|c| c.w), Some(200.0 / unit));
    }

    /// A press and release on a cell is that `(row, column)`; the Date
    /// column and below the rows are none.
    /// The vertices of three one-column rows with this icon, its art a
    /// runtime image.
    fn icon_vertices(icon: Option<u32>, skill_border: Option<u32>) -> usize {
        use crate::game::{Rect, ScaleInputs, UiScale, UiScaleLevel};
        let mut res = crate::game::test_support::resources();
        let image = crate::game::jpeg::decode(0xE0E0_0001, crate::game::jpeg::GREY_8X8)
            .expect("the fixture decodes");
        res.insert_image(image);
        let s = UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [800, 600],
        );
        let mut v = view(&[170]);
        for row in &mut v.rows {
            row.cells = vec![None];
            row.icon = icon;
            row.skill_border = skill_border;
        }
        let g = GridFrame {
            view: v,
            ..GridFrame::default()
        };
        let window = Rect::new(0.0, 0.0, 800.0, 600.0);
        super::table_tests::grid_vertices(&g, &s, window, &mut res)
    }

    /// A row's icon (here a runtime image from the JPEG
    /// decode, as the hero portraits will be) draws one more quad at the
    /// row's left; a table without icons draws none.
    #[test]
    fn a_row_icon_draws_an_image_at_the_row_s_left() {
        let without = icon_vertices(None, None);
        let with = icon_vertices(Some(0xE0E0_0001), None);
        assert_eq!(with, without + 3 * 4, "one quad per row (3 rows)");
    }

    /// A skill row's icon is the skill bar's icon control
    /// (black, the icon, then the border where its art is loaded), not the
    /// bare image.
    #[test]
    fn a_skill_row_draws_the_skill_bar_s_icon_control() {
        let plain = icon_vertices(Some(0xE0E0_0001), None);
        let border = Some(crate::game::skillbar::slot::BORDER_ELITE);
        let skill = icon_vertices(Some(0xE0E0_0001), border);
        assert!(
            skill >= plain + 3 * 4,
            "at least the black quad more per row (3 rows): {skill} vs {plain}"
        );
    }

    #[test]
    fn a_cell_is_found_under_the_pointer() {
        let g = GridFrame {
            view: view(&[170, 185]),
            ..GridFrame::default()
        };
        assert_eq!(g.cell_at([300.0, 40.0], 1.0, 1000.0), Some((2, 1)));
        assert_eq!(g.cell_at([125.0, 1.0], 1.0, 1000.0), Some((0, 0)));
        assert_eq!(g.cell_at([60.0, 1.0], 1.0, 1000.0), None, "the Date column");
        let names = GridFrame {
            view: view(&[170, 185]),
            names: true,
            ..GridFrame::default()
        };
        assert_eq!(
            names.cell_at([60.0, 1.0], 1.0, 1000.0),
            Some((0, 0)),
            "the names column"
        );
        assert_eq!(
            g.cell_at([130.0, 60.0], 1.0, 1000.0),
            None,
            "below the rows"
        );
    }

    /// With the icon grid the entries with an icon are
    /// cells, `floor(width / pitch)` columns filled column by column, the
    /// other rows lines around them; a press on a cell finds its row.
    /// **Fails if** the column-major order, the run's height or the lines
    /// after it drift.
    #[test]
    fn the_icon_grid_packs_entries_column_by_column() {
        use super::{CELL_GAP_PX, CELL_PX, LINE_PX};
        let mut v = view(&[170]);
        let line = |icon: Option<u32>| DayRow {
            day: None,
            date: String::new(),
            cells: Vec::new(),
            icon,
            skill_border: None,
            layers: Vec::new(),
            frame: 0,
        };
        v.rows = std::iter::once(line(None))
            .chain((0..5).map(|_| line(Some(7))))
            .chain(std::iter::once(line(None)))
            .collect();
        let g = GridFrame {
            view: v,
            icons: true,
            ..GridFrame::default()
        };
        let pitch = CELL_PX + CELL_GAP_PX;
        // 120 px: 2 columns, 3 to a column.
        let (slots, h) = g.slots(120.0);
        assert!(!slots[0].cell && slots[1].cell);
        assert_eq!((slots[3].x, slots[3].y), (0.0, LINE_PX + 2.0 * pitch));
        assert_eq!((slots[4].x, slots[4].y), (pitch, LINE_PX));
        assert_eq!(slots[6].y, LINE_PX + 3.0 * pitch, "the line after the run");
        assert_eq!(h, 2.0 * LINE_PX + 3.0 * pitch);
        assert_eq!(
            g.cell_at([pitch + 2.0, LINE_PX + 2.0], 1.0, 120.0),
            Some((4, 0))
        );
    }
}

/// The Daily Quests window (and Completion / Audio, which share
/// it) is sized by its grips; its header and rows follow.
/// The columns grow, drag, save and scroll.
#[cfg(test)]
mod table_tests;

#[cfg(test)]
mod resize_tests {
    #![allow(clippy::unwrap_used)]

    use super::{DailyQuestsWindow, DailyView};

    /// A corner drag grows the window; the view and the rows grow with it.
    /// Fails when there is no `relayout` (the view keeps its size).
    #[test]
    fn its_grip_sizes_it_and_the_rows_follow() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let view = DailyView::default();
        let w = DailyQuestsWindow::open(&mut t, &view);
        let before = t.rect(w.window).unwrap();
        let grid = t.rect(w.grid).unwrap();
        let corner = [before.x + before.w - 2.0, before.y + before.h - 2.0];
        let to = [corner[0] + 90.0, corner[1] + 50.0];
        crate::game::test_support::drag(&mut t, corner, to);
        let after = t.rect(w.window).unwrap();
        assert!((after.w - before.w - 90.0).abs() < 1e-3, "{after:?}");
        w.update(&mut t, &view);
        assert!((t.rect(w.grid).unwrap().w - grid.w - 90.0).abs() < 1e-3);
        assert!((t.rect(w.view).unwrap().h - (after.h - before.h)) > 0.0);
    }

    /// A narrower window holds fewer icon cells to a line, so the icon grid
    /// grows taller to keep every cell. Fails if the rows are re-laid only
    /// when the view changes: the grid keeps its old height and the last
    /// cells fall below it.
    #[test]
    fn narrowing_the_icon_grid_re_lays_its_rows() {
        use super::{DayRow, GridFrame};
        use crate::game::Rect;
        let mut t = crate::game::test_support::tree([1280, 800]);
        let view = DailyView {
            rows: (0..40)
                .map(|_| DayRow {
                    day: None,
                    date: String::new(),
                    cells: Vec::new(),
                    icon: Some(7),
                    skill_border: None,
                    layers: Vec::new(),
                    frame: 0,
                })
                .collect(),
            ..DailyView::default()
        };
        let w = DailyQuestsWindow::open(&mut t, &view);
        w.set_icons(&mut t, true);
        let wide = t.rect(w.grid).unwrap();
        let r = t.rect(w.window).unwrap();
        t.set_window_rect(w.window, Rect { w: r.w * 0.6, ..r });
        w.update(&mut t, &view);
        let grid = t.rect(w.grid).unwrap();
        assert!(grid.w < wide.w - 1.0, "{wide:?} -> {grid:?}");
        let unit = t.scale().px_per_unit;
        let need = t
            .control_mut::<GridFrame>(w.grid)
            .map(|g| g.slots(grid.w * unit).1)
            .unwrap()
            / unit;
        assert!(need > wide.h + 1.0, "narrower holds fewer to a line");
        assert!((grid.h - need).abs() < 1e-3, "{} vs {need}", grid.h);
    }
}

#[cfg(test)]
mod menu_tests {
    #![allow(clippy::unwrap_used)]

    use super::{Column, DailyQuestsWindow, DailyView};
    use crate::game::widgets::drop_list::{DropListPopup, row_rect};
    use crate::game::{GameInput, Notify};
    use eden_client::eden_text::EdenText;

    /// A right click on the header opens
    /// a check menu at the pointer, a box per switchable column ticked as
    /// the host's switches; a click on a row flips its box, the menu stays
    /// open and [`DailyQuestsWindow::menu_pick`] names the row; the host's
    /// switches then rule its boxes. Fails when the header's secondary press is
    /// not recorded (no menu).
    #[test]
    #[allow(
        clippy::many_single_char_names,
        reason = "test geometry: tree, window, scale, rects"
    )]
    fn a_right_click_on_the_header_opens_the_columns_menu() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let view = DailyView {
            columns: vec![
                Column {
                    header: EdenText::DailyZaishenMission,
                    width_px: 120,
                },
                Column {
                    header: EdenText::DailyZaishenBounty,
                    width_px: 120,
                },
            ],
            ..DailyView::default()
        };
        let w = DailyQuestsWindow::open(&mut t, &view);
        let columns = [
            (EdenText::DailyZaishenMission, true),
            (EdenText::DailyZaishenBounty, false),
        ];
        w.header_menu(&mut t, &columns);
        assert_eq!(t.popup_of(w.header), None, "no menu before a right click");
        let k = t.scale().px_per_unit;
        let h = t.abs_rect(w.header).unwrap();
        let at = [(h.x + 30.0) * k, (h.y + h.h * 0.5) * k];
        for pressed in [true, false] {
            t.input(GameInput::PointerButton {
                pos: at,
                primary: false,
                pressed,
            });
        }
        w.header_menu(&mut t, &columns);
        let menu = t.popup_of(w.header).expect("the menu");
        let r = t.rect(menu).unwrap();
        assert!(
            (r.x - at[0] / k).abs() < 0.5 && (r.y - at[1] / k).abs() < 0.5,
            "{r:?}"
        );
        let checks = |t: &mut crate::game::Tree| {
            t.control_mut::<DropListPopup>(menu)
                .and_then(|p| p.checks())
        };
        assert_eq!(checks(&mut t), Some(0b01));
        // A click on the second row.
        let row = row_rect(r, 1);
        let p = [(row.x + row.w * 0.5) * k, (row.y + row.h * 0.5) * k];
        t.input(GameInput::PointerMoved(p));
        let mut notifies = Vec::new();
        for pressed in [true, false] {
            notifies.extend(t.input(GameInput::PointerButton {
                pos: p,
                primary: true,
                pressed,
            }));
        }
        let pick = notifies
            .into_iter()
            .find(|&n| w.menu_owns(n))
            .expect("a pick");
        assert_eq!(pick, Notify::Activated(menu));
        assert_eq!(w.menu_pick(&mut t, pick), Some(1));
        assert_eq!(checks(&mut t), Some(0b11), "flipped");
        assert_eq!(t.popup_of(w.header), Some(menu), "still open");
        // The host flips its switch: the boxes follow it.
        w.header_menu(
            &mut t,
            &[
                (EdenText::DailyZaishenMission, false),
                (EdenText::DailyZaishenBounty, true),
            ],
        );
        assert_eq!(checks(&mut t), Some(0b10));
        assert_eq!(w.menu_at(&t), Some([r.x, r.y]));
    }

    /// Catches a right click on a cell not reaching the host, opening a travel,
    /// or the cell menu's pick not naming its row and closing it.
    #[test]
    #[allow(clippy::many_single_char_names, reason = "test fixtures")]
    fn a_right_click_on_a_cell_asks_the_host_for_its_menu() {
        use super::{CellText, DayRow};
        use crate::game::text::LabelText;
        use eden_client::ui_strings::StringKey;
        let mut t = crate::game::test_support::tree([1280, 800]);
        let view = DailyView {
            date_px: 120,
            columns: vec![Column {
                header: EdenText::DailyNicholas,
                width_px: 200,
            }],
            rows: vec![
                DayRow {
                    day: None,
                    date: "day".into(),
                    cells: vec![Some(CellText::Key(StringKey::Id(1)))],
                    icon: None,
                    skill_border: None,
                    layers: Vec::new(),
                    frame: 0,
                };
                3
            ],
            ..DailyView::default()
        };
        let w = DailyQuestsWindow::open(&mut t, &view);
        let k = t.scale().px_per_unit;
        let g = t.abs_rect(w.grid).unwrap();
        let at = [(g.x + 120.0 / k + 20.0) * k, (g.y + 4.0) * k];
        let mut notifies = Vec::new();
        // The second round is the gamepad's: the right click while the left
        // button is held.
        for (primary, pressed) in [
            (false, true),
            (false, false),
            (true, true),
            (false, true),
            (false, false),
            (true, false),
        ] {
            notifies.extend(t.input(GameInput::PointerButton {
                pos: at,
                primary,
                pressed,
            }));
        }
        assert!(!notifies.iter().any(|&n| w.is_click(n)), "{notifies:?}");
        let (cell, menu_at) = w.take_cell_menu(&mut t).expect("the cell");
        assert_eq!(cell, (0, 0));
        assert_eq!(w.take_cell_menu(&mut t), None, "once");
        let items = [EdenText::MapTravelNearest, EdenText::DailyNicholasWithdraw]
            .map(LabelText::eden)
            .to_vec();
        w.open_cell_menu(&mut t, menu_at, items);
        let menu = t.popup_of(w.grid).expect("the menu");
        let r = t.rect(menu).unwrap();
        let row = row_rect(r, 1);
        let p = [(row.x + row.w * 0.5) * k, (row.y + row.h * 0.5) * k];
        t.input(GameInput::PointerMoved(p));
        let mut notifies = Vec::new();
        for pressed in [true, false] {
            notifies.extend(t.input(GameInput::PointerButton {
                pos: p,
                primary: true,
                pressed,
            }));
        }
        let pick = notifies
            .into_iter()
            .find(|&n| w.cell_menu_owns(n))
            .expect("a pick");
        assert!(w.menu_owns(pick));
        assert_eq!(w.cell_menu_pick(&mut t, pick), Some(1));
        assert_eq!(t.popup_of(w.grid), None, "closed");
    }
}
