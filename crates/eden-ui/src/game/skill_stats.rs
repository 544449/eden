//! GWToolbox's Party Statistics window (`PartyStatisticsWindow::Draw`): per
//! party member a header with the name, then each skill used with its count
//! and its share of the member's uses (`show_abs_values`,
//! `show_perc_values`, both on). An Eden feature taken from GWToolbox; shown
//! from the Options (`EdenPref::SkillStatsWindow`, hidden by default as
//! GWToolbox's windows). The rules are `eden_client::skill_stats`'.
//!
//! Eden's divergences: a list of lines (GWToolbox: a collapsing header per
//! member over a table of skill icons with the numbers under each); the
//! skill's name instead of its icon; no print buttons (they send to party
//! chat). Its grips size it as GWToolbox's `ImGui` window's do.
//!
//! Source: layout from GWToolbox++ `PartyStatisticsWindow.cpp`
//! (`origin/dev` `090f4ef59`).

use eden_client::eden_text::EdenText;
use eden_client::qol::material_prices::ItemIcon;
use eden_client::ui_strings::StringKey;

use super::alcohol::plain;
use super::strings::{StringState, TextSlot, plain_text, slot_values};
use super::text::{self, LabelText};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::edit_box::EditBox;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border};
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, UiScale, Unit,
};

/// The frame name.
pub const FRAME_NAME: &str = "EdenSkillStats";
/// The window's style word: the salvage dialog's (a close box).
pub const WINDOW_STYLE: u32 = super::salvage::WINDOW_STYLE;
/// A line's height. This module's sizes are frame units, so the lines, the
/// icons and the cells grow with the interface size as their text does.
const LINE_H: Unit = 18.0;
/// The window's content width.
const WIDTH: Unit = 300.0;
/// The numbers' column, from the left.
const NUMBERS_X: Unit = 190.0;
/// A skill line's indent.
const INDENT: Unit = 12.0;
/// The most lines a list window (`open_sized`) is sized for.
const MAX_LINES: usize = 24;
/// The Party Statistics window's content height at first open: GWToolbox's
/// `SetNextWindowSize(300, 250, FirstUseEver)` (`PartyStatisticsWindow.cpp`
/// 611), its 300 being [`WIDTH`].
const PARTY_STATS_H: Unit = 250.0;
/// The smallest the window is sized to, wide and lines tall (a header and its
/// first skill).
const MIN_WIDTH: Unit = 200.0;
/// See [`MIN_WIDTH`].
const MIN_LINES: usize = 2;
/// A header's colour (the client's heading gold).
const HEADER: [u8; 4] = [0xe8, 0xd0, 0x8a, 0xff];
/// A line's colour.
const TEXT: [u8; 4] = [0xff; 4];
/// The icon's width over its height (`material_prices::draw_item_icon`).
const ICON_UV_W: f32 = 0.8125;

/// One line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatLine {
    /// A member's name (a header) or a skill's name.
    pub label: Option<StringKey>,
    /// A header line.
    pub header: bool,
    /// The numbers: `"count  pct%"` (empty on a header).
    pub numbers: String,
    /// An item line's location column (first) and icon (before the label); a
    /// list with an icon has [`ITEM_LINE_H`] lines.
    pub location: Option<StringKey>,
    /// See [`Self::location`].
    pub icon: Option<ItemIcon>,
    /// Another account's item line, drawn grey (GWToolbox's
    /// `ImGuiCol_TextDisabled`).
    pub dim: bool,
    /// An item line's model id (the "Model ID" filter).
    pub model: Option<u32>,
    /// The "Location / Hero" filter's text;
    /// `None`: the location column's.
    pub place: Option<String>,
}

/// An item list's line height (the icon's side).
pub const ITEM_LINE_H: Unit = 26.0;
/// The location column's width.
const LOCATION_W: Unit = 120.0;
/// Between the icon and the name.
const ICON_GAP: Unit = 4.0;
/// An item list's count column (a merged stack's).
const COUNT_W: Unit = 50.0;
/// A filter column's least width.
const MIN_BOX: Unit = 40.0;
/// Room beside a header's text.
const HEADER_PAD: Unit = 8.0;
/// The Account Inventory window's content width at first open: its four header
/// columns, the item filter and its count fit in it.
pub const ACCOUNT_INV_WIDTH: Unit = 460.0;
/// A dimmed line's colour (`ImGui`'s default `TextDisabled`, 0.5 grey).
const DIM: [u8; 4] = [0x80, 0x80, 0x80, 0xff];

/// The line height `lines` are drawn at.
fn line_h(lines: &[StatLine]) -> Unit {
    if lines.iter().any(|l| l.icon.is_some()) {
        ITEM_LINE_H
    } else {
        LINE_H
    }
}

/// A grid cell's side (GWToolbox's `3.3 * GetTextLineHeight()` button at font
/// scale 1, about 40 px at Normal).
const GRID_CELL: Unit = 40.0;
/// Between two cells (`ItemSpacing`).
const GRID_GAP: Unit = 4.0;
/// The count's inset from a cell's top-left.
const GRID_COUNT_INSET: Unit = 2.0;

#[derive(Debug, Default)]
struct LinesFrame {
    lines: Vec<StatLine>,
    generation: u32,
    /// The lines shown, in order (indices into `lines`); `None`: every line as
    /// given.
    order: Option<Vec<usize>>,
    /// The lines as icon cells (GWToolbox's Account
    /// Inventory with "Detailed View" off), not rows.
    grid: bool,
}

impl LinesFrame {
    /// The shown lines' indices, in order.
    fn shown(&self) -> Vec<usize> {
        self.order
            .clone()
            .unwrap_or_else(|| (0..self.lines.len()).collect())
    }

    /// The grid's columns over `w` units and its cell pitch, units
    /// (`cols = max(1, inner_width / (button_height + item_spacing))`).
    fn grid_cols(w: Unit) -> (usize, Unit) {
        let pitch = GRID_CELL + GRID_GAP;
        let cols = (w / pitch).floor().clamp(1.0, f32::from(u16::MAX));
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 1..=65535 above"
        )]
        let cols = cols as usize;
        (cols, pitch)
    }

    /// The content's height for `count` shown lines over `w` units.
    fn content_h(&self, count: usize, w: Unit) -> Unit {
        #[allow(clippy::cast_precision_loss, reason = "a few hundred lines")]
        if self.grid {
            let (cols, pitch) = Self::grid_cols(w);
            count.div_ceil(cols) as Unit * pitch
        } else {
            line_h(&self.lines) * count as Unit
        }
    }

    /// Shown position `pos`'s rect in `area` (a row, or a grid cell).
    fn slot_rect(&self, area: Rect, pos: usize) -> Rect {
        #[allow(clippy::cast_precision_loss, reason = "a few hundred lines")]
        if self.grid {
            let (cols, pitch) = Self::grid_cols(area.w);
            let (row, col) = (
                pos.checked_div(cols).unwrap_or(0),
                pos.checked_rem(cols).unwrap_or(0),
            );
            let side = GRID_CELL;
            Rect::new(
                area.x + col as Unit * pitch,
                area.y + row as Unit * pitch,
                side,
                side,
            )
        } else {
            let line_h = line_h(&self.lines);
            Rect::new(area.x, area.y + pos as Unit * line_h, area.w, line_h)
        }
    }

    /// The shown position under `[x, y]` (absolute) in `area`, if any.
    fn slot_at(&self, area: Rect, [x, y]: [Unit; 2]) -> Option<usize> {
        let to_index = |v: Unit| {
            (0.0..f32::from(u16::MAX)).contains(&v).then(|| {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "checked in 0..65535"
                )]
                let i = v as usize;
                i
            })
        };
        if self.grid {
            let (cols, pitch) = Self::grid_cols(area.w);
            let col = to_index((x - area.x) / pitch)?;
            let row = to_index((y - area.y) / pitch)?;
            let pos = row.checked_mul(cols)?.checked_add(col)?;
            let cell = self.slot_rect(area, pos);
            let inside = x < cell.x + cell.w && y < cell.y + cell.h;
            (col < cols && inside).then_some(pos)
        } else {
            to_index((y - area.y) / (line_h(&self.lines)))
        }
    }

    /// The grid's cells: each shown line's icon (`"???"` without one),
    /// its count at the top-left (`color_quantity`).
    fn draw_grid(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        for (pos, line) in self
            .shown()
            .iter()
            .filter_map(|&k| self.lines.get(k))
            .enumerate()
        {
            let at = self.slot_rect(r, pos);
            if at.bottom() < view.clip.y || at.y > view.clip.bottom() {
                continue;
            }
            let colour = if line.dim { DIM } else { TEXT };
            match line.icon {
                Some(icon) => {
                    super::material_prices::draw_item_icon(out, res, view.scale, at, icon);
                }
                None => text::cell_text(
                    out,
                    res,
                    view,
                    &plain("???"),
                    &[],
                    at,
                    colour,
                    self.generation,
                ),
            }
            if !line.numbers.is_empty() {
                let inset = GRID_COUNT_INSET;
                let count = Rect::new(at.x + inset, at.y, at.w, LINE_H);
                text::cell_text(
                    out,
                    res,
                    view,
                    &plain(&line.numbers),
                    &[],
                    count,
                    colour,
                    self.generation,
                );
            }
        }
    }
}

impl Control for LinesFrame {
    fn kind(&self) -> &'static str {
        "eden_skill_stats"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if self.grid {
            self.draw_grid(view, out, res);
            return;
        }
        let (line_h, indent) = (line_h(&self.lines), INDENT);
        let r = view.rect;
        // An item list's label runs to the right edge.
        let items = self
            .lines
            .iter()
            .any(|l| l.icon.is_some() || l.location.is_some());
        // An item list with counts keeps their column at the right.
        let numbers = match (items, self.lines.iter().any(|l| !l.numbers.is_empty())) {
            (true, true) => (r.w - COUNT_W).max(0.0),
            (true, false) => r.w,
            (false, _) => NUMBERS_X,
        };
        let shown = self.shown();
        for (i, line) in shown.iter().filter_map(|&k| self.lines.get(k)).enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "a few hundred lines")]
            let y = r.y + line_h * i as Unit;
            if y + line_h > r.bottom() {
                break;
            }
            // Scrolled out of the view (the lines scroll).
            if y + line_h < view.clip.y || y > view.clip.bottom() {
                continue;
            }
            let mut x = if line.header || items {
                r.x
            } else {
                r.x + indent
            };
            let colour = match (line.header, line.dim) {
                (true, _) => HEADER,
                (false, true) => DIM,
                (false, false) => TEXT,
            };
            if items {
                let location = LOCATION_W;
                if let Some(key) = line.location
                    && let StringState::Ready(t) = res.strings().get(key)
                {
                    let slots = slot_values(&t);
                    let version = res.strings().version(key);
                    let at = Rect::new(x, y, location - INDENT, line_h);
                    let tint = if line.dim { DIM } else { HEADER };
                    text::cell_text(out, res, view, t.rich(), &slots, at, tint, version);
                }
                x += location;
                if let Some(icon) = line.icon {
                    let at = Rect::new(x, y, line_h, line_h);
                    super::material_prices::draw_item_icon(out, res, view.scale, at, icon);
                }
                x += line_h * ICON_UV_W + ICON_GAP;
            }
            if let Some(key) = line.label
                && let StringState::Ready(t) = res.strings().get(key)
            {
                // A wire name's literal runs fill its slots.
                let slots = slot_values(&t);
                let version = res.strings().version(key);
                let w = (r.x + numbers - x).max(0.0);
                text::cell_text(
                    out,
                    res,
                    view,
                    t.rich(),
                    &slots,
                    Rect::new(x, y, w, line_h),
                    colour,
                    version,
                );
            }
            if !line.numbers.is_empty() {
                let at = Rect::new(r.x + numbers, y, (r.w - numbers).max(0.0), line_h);
                text::cell_text(
                    out,
                    res,
                    view,
                    &plain(&line.numbers),
                    &[],
                    at,
                    if line.dim { DIM } else { TEXT },
                    self.generation,
                );
            }
        }
    }

    /// A press on the lines activates them (the host reads the
    /// line with [`SkillStatsWindow::hovered_line`]).
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// The column a `SortHeader` sorts by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortColumn {
    /// `Location / Hero`.
    Location,
    /// `Item`: the name.
    Name,
}

/// The gap between the item filter and its count (`ImGui`'s `SameLine` item
/// spacing).
const COUNT_GAP: Unit = 8.0;

/// GWToolbox's item table's column headers, in its order
/// (`TableSetupColumn`: Character, Location / Hero, Model ID, Item), each
/// over its filter box, and the column a press sorts by (Eden sorts by the
/// location column and the name only).
const HEADER_TEXTS: [(EdenText, Option<SortColumn>); 4] = [
    (EdenText::AccountInvCharacter, Some(SortColumn::Location)),
    (EdenText::AccountInvLocation, None),
    (EdenText::AccountInvModelId, None),
    (EdenText::AccountInvItem, Some(SortColumn::Name)),
];

/// `s`'s one-line width in frame units at `scale`.
fn text_width(res: &mut Resources, scale: &UiScale, frame: FrameId, s: &str) -> Unit {
    let rich = plain(s);
    let req = text::TextRequest {
        text: &rich,
        rect: Rect::new(0.0, 0.0, 10_000.0, 100.0),
        style: text::DEFAULT_STYLE,
        extra_effects: 0,
        colour: None,
        flags: text::LayoutFlags(text::LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots: &[],
        frame,
        generation: 0,
    };
    text::measure(res, &req, scale)[0]
}

/// The count's text, once it has resolved.
fn count_text(res: &mut Resources, (shown, all): (usize, usize)) -> Option<(String, u32)> {
    let key = StringKey::EdenArgs {
        text: EdenText::AccountInvFilterCount,
        nums: [
            u32::try_from(shown).unwrap_or(u32::MAX),
            u32::try_from(all).unwrap_or(u32::MAX),
            0,
        ],
        strs: [None, None],
    };
    let StringState::Ready(t) = res.strings().get(key) else {
        return None;
    };
    Some((plain_text(&t), res.strings().version(key)))
}

/// GWToolbox's `Filter %d/%d Items` after the item filter, on its row: the
/// shown lines and all of them.
#[derive(Debug, Default)]
struct FilterCount {
    counts: (usize, usize),
    /// The text's measured width; zero until measured.
    width: Unit,
    generation: u32,
}

impl Control for FilterCount {
    fn kind(&self) -> &'static str {
        "eden_filter_count"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((t, version)) = count_text(res, self.counts) else {
            return;
        };
        // Left out where the row has no room for it.
        if text_width(res, view.scale, view.id, &t) > view.rect.w {
            return;
        }
        let generation = self.generation.wrapping_add(version);
        text::cell_text(out, res, view, &plain(&t), &[], view.rect, TEXT, generation);
    }
}

/// The shown lines' order: the lines whose `names` hold `query` (case-blind
/// while it has no capital, GWToolbox's `item_is_lower`), sorted by `sort`
/// (`true` ascending; `location` reads a line's location in `locations`),
/// stably over the given order.
fn filter_order(
    names: &[String],
    query: &str,
    sort: Option<(SortColumn, bool)>,
    locations: &[String],
) -> Vec<usize> {
    let lower = !query.chars().any(char::is_uppercase);
    let mut order: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            query.is_empty()
                || if lower {
                    n.to_lowercase().contains(query)
                } else {
                    n.contains(query)
                }
        })
        .map(|(i, _)| i)
        .collect();
    if let Some((column, ascending)) = sort {
        let key = |i: usize| match column {
            SortColumn::Location => locations.get(i).cloned().unwrap_or_default(),
            SortColumn::Name => names.get(i).cloned().unwrap_or_default(),
        };
        let keys: Vec<(usize, String)> = order.iter().map(|&i| (i, key(i))).collect();
        let mut keyed = keys;
        keyed.sort_by(|a, b| {
            let o = a.1.cmp(&b.1);
            if ascending { o } else { o.reverse() }
        });
        order = keyed.into_iter().map(|(i, _)| i).collect();
    }
    order
}

/// `text` holds `query` (empty: any), case-blind while `query`
/// has no capital (GWToolbox's `name_is_lower`).
fn holds(text: &str, query: &str) -> bool {
    query.is_empty()
        || if query.chars().any(char::is_uppercase) {
            text.contains(query)
        } else {
            text.to_lowercase().contains(query)
        }
}

/// The column headers; a press on one sorts by it, a press on the sorted one
/// turns the order (`ImGuiTableSortSpecs`).
#[derive(Debug, Default)]
struct SortHeader {
    sort: Option<(SortColumn, bool)>,
    /// The press's column, set by the press, taken by the release.
    pressed: Option<SortColumn>,
    generation: u32,
    /// Each [`HEADER_TEXTS`] column's cell, frame-local, over its filter
    /// box (`None`: no such box).
    cells: [Option<Rect>; 4],
    /// Each column's header width with its sort mark and room, as
    /// measured (GWToolbox's fixed-fit columns); zero until measured.
    natural: [Unit; 4],
}

impl SortHeader {
    fn column_at(&self, x: Unit) -> Option<SortColumn> {
        self.cells
            .iter()
            .zip(HEADER_TEXTS)
            .find_map(|(cell, (_, column))| {
                cell.filter(|c| x >= c.x && x < c.x + c.w).map(|_| column)
            })
            .flatten()
    }
}

impl Control for SortHeader {
    fn kind(&self) -> &'static str {
        "eden_sort_header"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        for (cell, (label, column)) in self.cells.iter().zip(HEADER_TEXTS) {
            let Some(cell) = cell else { continue };
            let at = cell.translate([r.x, r.y]);
            let mark = match (self.sort, column) {
                (Some((c, true)), Some(k)) if c == k => " ^",
                (Some((c, false)), Some(k)) if c == k => " v",
                _ => "",
            };
            let key = StringKey::Eden {
                text: label,
                num: None,
            };
            let StringState::Ready(t) = res.strings().get(key) else {
                continue;
            };
            let text = plain(&format!("{}{mark}", plain_text(&t)));
            let version = self.generation.wrapping_add(res.strings().version(key));
            text::cell_text(out, res, view, &text, &[], at, HEADER, version);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press([x, _]) => {
                self.pressed = self.column_at(x);
                None
            }
            FrameEvent::Release { inside: true } => {
                let column = self.pressed.take()?;
                self.sort = Some(match self.sort {
                    Some((c, ascending)) if c == column => (c, !ascending),
                    _ => (column, true),
                });
                self.generation = self.generation.wrapping_add(1);
                Some(Notify::Activated(view.id))
            }
            FrameEvent::Release { .. } => {
                self.pressed = None;
                None
            }
            _ => None,
        }
    }
}

/// The gap above the button row.
const BUTTON_GAP: Unit = 6.0;

/// Sets `id`'s rect when it changed.
fn set_rect(tree: &mut Tree, id: FrameId, r: Rect) {
    if tree.rect(id) != Some(r) {
        tree.set_rect(id, r);
    }
}

/// The open window.
#[derive(Debug)]
pub struct SkillStatsWindow {
    /// The window.
    pub window: FrameId,
    /// The scrolling view over the lines.
    view: FrameId,
    lines: FrameId,
    /// The button under the lines, if any.
    button: Option<FrameId>,
    /// The column headers and the item search, if on.
    filter: Option<(FrameId, FrameId)>,
    /// The character search under the `Location / Hero` column
    /// (`name_filter_buf`), with the filter.
    who: Option<FrameId>,
    /// The "Model ID" filter (`model_ID_filter_buf`), with the filter.
    model: Option<FrameId>,
    /// The "Location" filter
    /// (`location_filter_buf`), with the filter.
    place: Option<FrameId>,
    /// The count after the item filter, with the filter.
    count: Option<FrameId>,
}

impl SkillStatsWindow {
    /// Opens it (Eden's place) at GWToolbox's first-use size
    /// (`PartyStatisticsWindow.cpp` 611: `300 x 250`).
    #[must_use]
    pub fn open(tree: &mut Tree, lines: &[StatLine]) -> Self {
        let size = [WIDTH, PARTY_STATS_H];
        Self::open_at(tree, lines, EdenText::SkillStatsTitle, FRAME_NAME, size)
    }

    /// The same list window under `title` and frame
    /// `name` (GWToolbox's Account Inventory lists its items in it).
    #[must_use]
    pub fn open_titled(
        tree: &mut Tree,
        lines: &[StatLine],
        title: EdenText,
        name: &'static str,
    ) -> Self {
        Self::open_sized(tree, lines, title, name, WIDTH)
    }

    /// [`Self::open_titled`], its content `w` wide at first open.
    #[must_use]
    pub fn open_sized(
        tree: &mut Tree,
        lines: &[StatLine],
        title: EdenText,
        name: &'static str,
        w: Unit,
    ) -> Self {
        #[allow(clippy::cast_precision_loss, reason = "a fixed line count")]
        let h = LINE_H * MAX_LINES as Unit;
        Self::open_at(tree, lines, title, name, [w, h])
    }

    /// [`Self::open_sized`], its content `[w, h]` at first open.
    fn open_at(
        tree: &mut Tree,
        lines: &[StatLine],
        title: EdenText,
        name: &'static str,
        [w, h]: [Unit; 2],
    ) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(260.0, 120.0, left + w + right, top + h + bottom);
        // Sized by its grips as GWToolbox's `ImGui` window is; `relayout`
        // follows.
        #[allow(clippy::cast_precision_loss, reason = "a fixed line count")]
        let min_h = LINE_H * MIN_LINES as Unit;
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::eden(title),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
            [left + MIN_WIDTH + right, top + min_h + bottom],
            name,
        );
        // Its saved place and size, kept on screen.
        if let Some(key) = super::toolbox::key_named(name) {
            super::toolbox::place(tree, window, key);
        }
        let view = tree.add(
            window,
            FrameSpec::new(Rect::new(left, top, w, h), Box::new(ScrollView::new(h))),
        );
        let frame = tree.add(
            view,
            FrameSpec::new(Rect::new(0.0, 0.0, w, h), Box::new(LinesFrame::default())),
        );
        let out = Self {
            window,
            view,
            lines: frame,
            button: None,
            filter: None,
            who: None,
            model: None,
            place: None,
            count: None,
        };
        out.update(tree, lines);
        out
    }

    /// GWToolbox's items table header (`Location / Hero` and `Item`, a click
    /// sorts by that column, again the other way) and its item filter box under
    /// the `Item` column (`AccountInventoryWindow::Draw`'s `item_filter_buf`: a
    /// line shows when its name holds the text, case-blind while the text has
    /// no capital).
    pub fn enable_filter(&mut self, tree: &mut Tree) {
        if self.filter.is_some() {
            return;
        }
        let header = tree.add(
            self.window,
            FrameSpec::new(Rect::default(), Box::new(SortHeader::default())),
        );
        let search = tree.add(
            self.window,
            FrameSpec::new(Rect::default(), Box::new(EditBox::new())),
        );
        self.filter = Some((header, search));
        // `name_filter_buf` under the character column.
        self.who = Some(tree.add(
            self.window,
            FrameSpec::new(Rect::default(), Box::new(EditBox::new())),
        ));
        // `model_ID_filter_buf`, before the item filter.
        self.model = Some(tree.add(
            self.window,
            FrameSpec::new(Rect::default(), Box::new(EditBox::new())),
        ));
        // `location_filter_buf`, after the
        // character search.
        self.place = Some(tree.add(
            self.window,
            FrameSpec::new(Rect::default(), Box::new(EditBox::new())),
        ));
        self.count = Some(tree.add(
            self.window,
            FrameSpec::new(Rect::default(), Box::new(FilterCount::default())),
        ));
        self.relayout(tree);
    }

    /// The search and the sort applied to the lines (each frame: the names land
    /// late); `res` reads the names.
    pub fn sync_filter(&self, tree: &mut Tree, res: &mut Resources) {
        self.apply_filter(tree, res);
        let Some((header, _)) = self.filter else {
            return;
        };
        let counts = tree
            .control_mut::<LinesFrame>(self.lines)
            .map_or((0, 0), |f| {
                (
                    f.order.as_ref().map_or(f.lines.len(), Vec::len),
                    f.lines.len(),
                )
            });
        let scale = *tree.scale();
        // GWToolbox's fixed-fit columns: each as wide as its header (the
        // sort mark's room included).
        let mut natural = [0.0; 4];
        for (n, (label, column)) in natural.iter_mut().zip(HEADER_TEXTS) {
            let key = StringKey::Eden {
                text: label,
                num: None,
            };
            if let StringState::Ready(t) = res.strings().get(key) {
                let mark = if column.is_some() { " ^" } else { "" };
                let s = format!("{}{mark}", plain_text(&t));
                *n = (text_width(res, &scale, header, &s) + HEADER_PAD).ceil();
            }
        }
        let width = count_text(res, counts)
            .map_or(0.0, |(t, _)| text_width(res, &scale, header, &t).ceil());
        let mut moved = false;
        #[allow(clippy::float_cmp, reason = "a change test on the widths last set")]
        let changed = |h: &SortHeader| h.natural != natural;
        if let Some(h) = tree.control_mut::<SortHeader>(header)
            && changed(h)
        {
            h.natural = natural;
            h.generation = h.generation.wrapping_add(1);
            moved = true;
        }
        if let Some(c) = self
            .count
            .and_then(|id| tree.control_mut::<FilterCount>(id))
            && (c.counts, c.width) != (counts, width)
        {
            moved |= (c.width - width).abs() > f32::EPSILON;
            c.counts = counts;
            c.width = width;
            c.generation = c.generation.wrapping_add(1);
        }
        if moved {
            self.relayout(tree);
        }
    }

    /// [`Self::sync_filter`]'s search and sort.
    fn apply_filter(&self, tree: &mut Tree, res: &mut Resources) {
        let Some((header, search)) = self.filter else {
            return;
        };
        let typed = |tree: &mut Tree, id: FrameId| {
            tree.control_mut::<EditBox>(id)
                .map_or_default(|e| String::from_utf16_lossy(e.typed_units()))
        };
        let query = typed(tree, search);
        let who = self.who.map_or_default(|id| typed(tree, id));
        let model = self.model.map_or_default(|id| typed(tree, id));
        let place = self.place.map_or_default(|id| typed(tree, id));
        let sort = tree.control_mut::<SortHeader>(header).and_then(|h| h.sort);
        let Some(frame) = tree.control_mut::<LinesFrame>(self.lines) else {
            return;
        };
        let filtered =
            !query.is_empty() || !who.is_empty() || !model.is_empty() || !place.is_empty();
        // Nothing typed and no sort: the lines in their own order, without
        // reading a column.
        if !filtered && sort.is_none() {
            if frame.order.take().is_some() {
                frame.generation = frame.generation.wrapping_add(1);
                self.resize_content(tree);
            }
            return;
        }
        let text =
            |res: &mut Resources, key: Option<StringKey>| match key.map(|k| res.strings().get(k)) {
                Some(StringState::Ready(t)) => plain_text(&t),
                _ => String::new(),
            };
        let names: Vec<String> = frame.lines.iter().map(|l| text(res, l.label)).collect();
        let locations: Vec<String> = frame.lines.iter().map(|l| text(res, l.location)).collect();
        // The model id filter: the id's decimal text, whole
        // (`model_ID_filter != std::to_string(model_id)`).
        let models: Vec<bool> = frame
            .lines
            .iter()
            .map(|l| model.is_empty() || l.model.is_some_and(|m| m.to_string() == model))
            .collect();
        // The location filter (`location_filter`, case-blind while it
        // has no capital) over each line's place, else its location column.
        let places: Vec<bool> = frame
            .lines
            .iter()
            .zip(&locations)
            .map(|(l, loc)| holds(l.place.as_deref().unwrap_or(loc), &place))
            .collect();
        // The character search over the location column
        // (`name_filter`, case-blind while it has no capital).
        let order: Vec<usize> = filter_order(&names, &query, sort, &locations)
            .into_iter()
            .filter(|&i| holds(locations.get(i).map_or("", String::as_str), &who))
            .filter(|&i| models.get(i).copied().unwrap_or(false))
            .filter(|&i| places.get(i).copied().unwrap_or(false))
            .collect();
        let order = Some(order);
        if frame.order == order {
            return;
        }
        frame.order = order;
        frame.generation = frame.generation.wrapping_add(1);
        self.resize_content(tree);
    }

    /// The lines as icon cells (`on`) or rows; the
    /// header and the filter boxes stay above either.
    pub fn set_grid(&self, tree: &mut Tree, on: bool) {
        let Some(frame) = tree.control_mut::<LinesFrame>(self.lines) else {
            return;
        };
        if frame.grid == on {
            return;
        }
        frame.grid = on;
        frame.generation = frame.generation.wrapping_add(1);
        self.resize_content(tree);
    }

    /// The lines' frame and the scroll content sized to the shown lines.
    fn resize_content(&self, tree: &mut Tree) {
        let Some(r) = tree.rect(self.lines) else {
            return;
        };
        let Some(frame) = tree.control_mut::<LinesFrame>(self.lines) else {
            return;
        };
        let count = frame.order.as_ref().map_or(frame.lines.len(), Vec::len);
        let h = frame.content_h(count, r.w);
        if (r.h - h).abs() > f32::EPSILON {
            tree.set_rect(self.lines, Rect::new(r.x, r.y, r.w, h));
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.view) {
            v.set_content_height(h);
        }
    }

    /// A standard button labelled `label` under the
    /// lines (Eden's place); `None` removes it. The window keeps its (saved)
    /// size; the list gives the button its row.
    pub fn set_button(&mut self, tree: &mut Tree, label: Option<StringKey>) {
        let Some(v) = tree.rect(self.view) else {
            return;
        };
        let row = button::native_height(tree.scale()) + BUTTON_GAP;
        match (self.button, label) {
            (None, Some(label)) => {
                let b = Button::new(
                    LabelText::Client(TextSlot::new(label)),
                    TextSource::Runtime,
                    ButtonSkin::Standard,
                );
                let at = Rect::new(v.x, v.y + v.h + BUTTON_GAP, v.w, row - BUTTON_GAP);
                self.button = Some(tree.add(self.window, FrameSpec::new(at, Box::new(b))));
            }
            (Some(id), None) => {
                tree.remove(id);
                self.button = None;
            }
            _ => {}
        }
        // The least height keeps the button's row under the
        // least lines (else the button spills past a window at its least).
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        #[allow(clippy::cast_precision_loss, reason = "a fixed line count")]
        let lines = LINE_H * MIN_LINES as Unit;
        let extra = if self.button.is_some() { row } else { 0.0 };
        let min = [left + MIN_WIDTH + right, top + lines + extra + bottom];
        tree.set_min_size(self.window, min);
        if let Some(r) = tree.rect(self.window)
            && r.h < min[1]
        {
            tree.set_window_rect(self.window, Rect::new(r.x, r.y, r.w, min[1]));
        }
        self.relayout(tree);
    }

    /// `true` when `n` is the button's press.
    #[must_use]
    pub fn button_pressed(&self, n: Notify) -> bool {
        matches!(n, Notify::Activated(id) if Some(id) == self.button)
    }

    /// The button, if any (tests press it).
    #[must_use]
    pub const fn button(&self) -> Option<FrameId> {
        self.button
    }

    /// The view, the lines and the button follow the window's
    /// size (each frame, so a grip drag re-lays at once).
    fn relayout(&self, tree: &mut Tree) {
        let Some(r) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let w = (r.w - left - right).max(0.0);
        let mut h = (r.h - top - bottom).max(0.0);
        if let Some(b) = self.button {
            let gap = BUTTON_GAP;
            let row = button::native_height(tree.scale());
            h = (h - row - gap).max(0.0);
            set_rect(tree, b, Rect::new(left, top + h + gap, w, row));
        }
        let mut top = top;
        if let Some((header, search)) = self.filter {
            let row = LINE_H;
            let edit_h = super::widgets::edit_box::native_height(tree.scale());
            set_rect(tree, header, Rect::new(left, top, w, row));
            let gap = BUTTON_GAP;
            let natural = tree
                .control_mut::<SortHeader>(header)
                .map_or([0.0; 4], |h| h.natural);
            // GWToolbox's columns in its order, each as wide as its header
            // (fixed fit); the item filter takes the rest but its count.
            let mut x = left;
            let cols = [self.who, self.place, self.model];
            let want: Unit = cols
                .iter()
                .zip(natural)
                .filter(|(id, _)| id.is_some())
                .map(|(_, n)| n.max(MIN_BOX) + gap)
                .sum();
            // Narrower than the columns, they shrink alike (their headers cut)
            // and the item filter keeps its least width.
            let room = (w - MIN_BOX).max(0.0);
            let fit = if want > room && want > 0.0 {
                room / want
            } else {
                1.0
            };
            for (id, n) in cols.into_iter().zip(natural) {
                let Some(id) = id else { continue };
                let col = (n.max(MIN_BOX) + gap) * fit - gap;
                let col = col.max(0.0);
                set_rect(tree, id, Rect::new(x, top + row, col, edit_h));
                x += col + gap;
            }
            let count_w = self
                .count
                .and_then(|id| tree.control_mut::<FilterCount>(id))
                .map_or(0.0, |c| c.width);
            // The item column holds the filter and its count (GWToolbox's
            // `SameLine`): the count's room when the row holds it, else the
            // box takes the row and the count is left out.
            let rest = (left + w - x).max(0.0);
            let box_w = if rest >= MIN_BOX + COUNT_GAP + count_w {
                rest - COUNT_GAP - count_w
            } else {
                rest
            };
            set_rect(tree, search, Rect::new(x, top + row, box_w, edit_h));
            if let Some(id) = self.count {
                let cx = x + box_w + COUNT_GAP;
                let cw = (left + w - cx).max(0.0);
                set_rect(tree, id, Rect::new(cx, top + row, cw, edit_h));
            }
            // Each header over its box (frame-local to the header).
            let cell = |id: Option<FrameId>, tree: &mut Tree| {
                id.and_then(|id| tree.rect(id))
                    .map(|b| Rect::new(b.x - left, 0.0, b.w, row))
            };
            let cells = [
                cell(self.who, tree),
                cell(self.place, tree),
                cell(self.model, tree),
                Some(Rect::new(x - left, 0.0, rest, row)),
            ];
            if let Some(h) = tree.control_mut::<SortHeader>(header)
                && h.cells != cells
            {
                h.cells = cells;
                h.generation = h.generation.wrapping_add(1);
            }
            let used = row + edit_h + BUTTON_GAP;
            top += used;
            h = (h - used).max(0.0);
        }
        set_rect(tree, self.view, Rect::new(left, top, w, h));
        if let Some(l) = tree.rect(self.lines) {
            set_rect(tree, self.lines, Rect::new(l.x, l.y, w, l.h));
        }
        // A grid's rows follow its width.
        if tree
            .control_mut::<LinesFrame>(self.lines)
            .is_some_and(|f| f.grid)
        {
            self.resize_content(tree);
        }
    }

    /// Re-projects `lines` (the view scrolls once they pass its height) and
    /// follows the window's size.
    pub fn update(&self, tree: &mut Tree, lines: &[StatLine]) {
        self.relayout(tree);
        let changed = match tree.control_mut::<LinesFrame>(self.lines) {
            Some(f) if f.lines != lines => {
                f.lines = lines.to_vec();
                f.generation = f.generation.wrapping_add(1);
                true
            }
            _ => false,
        };
        if changed {
            self.resize_content(tree);
        }
    }

    /// The line under the pointer and its rect (the tip's owner); `None` off
    /// the lines.
    #[must_use]
    pub fn hovered_line(&self, tree: &mut Tree) -> Option<(usize, Rect)> {
        if tree.hovered()? != self.lines {
            return None;
        }
        let pointer = tree.pointer()?;
        let area = tree.abs_rect(self.lines)?;
        let frame = tree.control_mut::<LinesFrame>(self.lines)?;
        let row = frame.slot_at(area, pointer)?;
        let i = *frame.shown().get(row)?;
        Some((i, self.line_rect(tree, i)?))
    }

    /// `n` is a press on the lines.
    #[must_use]
    pub fn lines_pressed(&self, n: Notify) -> bool {
        matches!(n, Notify::Activated(id) if id == self.lines)
    }

    /// Line `i`'s rect (the shot page's tip owner).
    #[must_use]
    pub fn line_rect(&self, tree: &mut Tree, i: usize) -> Option<Rect> {
        let area = tree.abs_rect(self.lines)?;
        let frame = tree.control_mut::<LinesFrame>(self.lines)?;
        let row = frame.shown().iter().position(|&k| k == i)?;
        Some(frame.slot_rect(area, row))
    }

    /// The lines it shows (tests).
    #[must_use]
    pub fn lines(&self, tree: &mut Tree) -> Vec<StatLine> {
        tree.control_mut::<LinesFrame>(self.lines)
            .map_or_default(|f| f.lines.clone())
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::super::GameInput;
    use super::*;

    fn tree() -> Tree {
        crate::game::test_support::tree([1280, 800])
    }

    /// An item list's lines are [`ITEM_LINE_H`] tall and the line under the
    /// pointer is the hovered one (the tip's row), its rect that line's. Fails
    /// on the hovered line off by the line height or off the list.
    #[test]
    fn the_hovered_line_is_the_one_under_the_pointer() {
        let mut t = tree();
        let item = StatLine {
            label: Some(StringKey::Id(1)),
            icon: Some(ItemIcon {
                file: 7,
                color: 0,
                flags: 0,
                material: 0,
            }),
            ..StatLine::default()
        };
        let w = SkillStatsWindow::open(&mut t, &[item.clone(), item.clone(), item]);
        let area = t.abs_rect(w.lines).unwrap();
        let line_h = ITEM_LINE_H;
        assert!((area.h - 3.0 * line_h).abs() < 1e-3, "{area:?}");
        t.input(GameInput::PointerMoved([
            area.x + 10.0,
            area.y + 1.5 * line_h,
        ]));
        let (i, r) = w.hovered_line(&mut t).expect("a line");
        assert_eq!(i, 1);
        assert!((r.y - (area.y + line_h)).abs() < 1e-3 && (r.h - line_h).abs() < 1e-3);
        t.input(GameInput::PointerMoved([
            area.x + 10.0,
            area.y + 3.5 * line_h,
        ]));
        assert_eq!(w.hovered_line(&mut t), None, "below the last line");
    }

    /// Party Statistics opens at GWToolbox's first-use size (content 300 x
    /// 250); a list window (`open_sized`) keeps its `MAX_LINES` height.
    /// Fails when `open` goes through `open_titled` (24 lines tall).
    #[test]
    fn party_statistics_opens_at_gwtoolboxs_size() {
        let mut t = tree();
        let w = SkillStatsWindow::open(&mut t, &[]);
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let r = t.rect(w.window).unwrap();
        assert!((r.w - (left + WIDTH + right)).abs() < 1e-3, "{r:?}");
        assert!((r.h - (top + PARTY_STATS_H + bottom)).abs() < 1e-3, "{r:?}");
        let list = SkillStatsWindow::open_titled(&mut t, &[], EdenText::SkillStatsTitle, "X");
        let r = t.rect(list.window).unwrap();
        #[allow(clippy::cast_precision_loss, reason = "a fixed line count")]
        let tall = LINE_H * MAX_LINES as Unit;
        assert!((r.h - (top + tall + bottom)).abs() < 1e-3, "{r:?}");
    }

    /// The window's bottom-right grip sizes it, and the
    /// list (and a button under it) follow the new size. Fails when the window
    /// is not resizable (the drag leaves it as it was).
    #[test]
    fn its_grip_sizes_it_and_the_list_follows() {
        let mut t = tree();
        let mut w = SkillStatsWindow::open(&mut t, &[]);
        w.set_button(&mut t, Some(StringKey::Id(1)));
        let before = t.rect(w.window).unwrap();
        let view = t.rect(w.view).unwrap();
        let corner = [before.x + before.w - 2.0, before.y + before.h - 2.0];
        let to = [corner[0] + 80.0, corner[1] + 60.0];
        crate::game::test_support::drag(&mut t, corner, to);
        let after = t.rect(w.window).unwrap();
        assert!((after.w - before.w - 80.0).abs() < 1e-3, "{after:?}");
        assert!((after.h - before.h - 60.0).abs() < 1e-3, "{after:?}");
        w.update(&mut t, &[]);
        let grown = t.rect(w.view).unwrap();
        assert!((grown.w - view.w - 80.0).abs() < 1e-3, "{grown:?}");
        assert!((grown.h - view.h - 60.0).abs() < 1e-3, "{grown:?}");
        assert!((t.rect(w.lines).unwrap().w - grown.w).abs() < 1e-3);
        let b = t.rect(w.button().unwrap()).unwrap();
        assert!(b.y >= grown.y + grown.h, "the button under the list");
        let [_, _, _, bottom] = client_border(WINDOW_STYLE);
        assert!(b.y + b.h <= after.h - bottom + 1e-3, "inside the window");
    }

    /// GWToolbox's item filter (`contains`, case-blind while the text has no
    /// capital) and the column sort (a second press turns it), stable over the
    /// given order.
    ///
    /// Fails with a case-sensitive lowercase query.
    #[test]
    fn the_filter_and_the_sort_order_the_lines() {
        let names: Vec<String> = ["Iron Ingot", "Bone", "iron Sword", "Dye"]
            .map(String::from)
            .to_vec();
        let locations: Vec<String> = ["(Chest)", "Zed", "Ann", "(Chest)"]
            .map(String::from)
            .to_vec();
        assert_eq!(filter_order(&names, "", None, &locations), [0, 1, 2, 3]);
        assert_eq!(filter_order(&names, "iron", None, &locations), [0, 2]);
        assert_eq!(
            filter_order(&names, "Iron", None, &locations),
            [0],
            "a capital: exact case"
        );
        let by_name = Some((SortColumn::Name, true));
        assert_eq!(filter_order(&names, "", by_name, &locations), [1, 3, 0, 2]);
        let by_location = Some((SortColumn::Location, false));
        assert_eq!(
            filter_order(&names, "", by_location, &locations),
            [1, 2, 0, 3]
        );
        // The character search's rule (`name_filter`).
        assert!(holds("Ann Example", "ann") && holds("Ann", ""));
        assert!(!holds("Ann", "ANN"), "a capital: exact case");
    }

    /// Three lines labelled 0, 1 and 2.
    fn lines3() -> Vec<StatLine> {
        (0..3)
            .map(|i| StatLine {
                label: Some(StringKey::Id(i)),
                ..StatLine::default()
            })
            .collect()
    }

    /// GWToolbox's column headers stand each over its filter box, in its
    /// order (Character, Location / Hero, Model ID, Item), each column as
    /// wide as its header; the count follows the item filter on its row
    /// when the row holds it. Fails with fixed column widths (a header wider
    /// than its column) or with the count in the item header.
    #[test]
    fn each_filter_box_has_its_column_header_and_the_count() {
        let mut t = tree();
        let lines = lines3();
        let mut w = SkillStatsWindow::open_sized(
            &mut t,
            &lines,
            EdenText::AccountInvTitle,
            FRAME_NAME,
            ACCOUNT_INV_WIDTH,
        );
        w.enable_filter(&mut t);
        let (header, search) = w.filter.expect("on");
        let count = w.count.expect("a count");
        let natural = [70.0, 100.0, 60.0, 40.0];
        t.control_mut::<SortHeader>(header).unwrap().natural = natural;
        t.control_mut::<FilterCount>(count).unwrap().width = 100.0;
        w.relayout(&mut t);
        let head = t.abs_rect(header).unwrap();
        let cells = t.control_mut::<SortHeader>(header).unwrap().cells;
        let boxes = [w.who, w.place, w.model, Some(search)];
        let mut last_x = 0.0;
        for ((cell, id), n) in cells.iter().zip(boxes).zip(natural) {
            let filter = t.abs_rect(id.unwrap()).unwrap();
            let column = cell.expect("a header");
            assert_eq!(head.x + column.x, filter.x, "over its box");
            // The item column also holds the count.
            assert!(
                id == Some(search) || (column.w - filter.w).abs() < 1.0,
                "as wide as its box"
            );
            assert!(column.w >= n, "the header fits its column");
            assert!(filter.x > last_x, "GWToolbox's order");
            last_x = filter.x;
        }
        let item = t.abs_rect(search).unwrap();
        let shown = t.abs_rect(count).unwrap();
        assert!(
            shown.x >= item.x + item.w && shown.w >= 100.0,
            "after the item box"
        );
        assert_eq!(shown.y, item.y, "on the filter row");
        // Too narrow for it: the item box takes the row.
        let frame = t.rect(w.window).unwrap();
        t.set_rect(
            w.window,
            Rect::new(frame.x, frame.y, frame.w - 200.0, frame.h),
        );
        w.relayout(&mut t);
        assert!(t.abs_rect(count).unwrap().w < 100.0, "left out");
        // Narrower than the columns: they shrink, the row stays inside.
        let frame = t.rect(w.window).unwrap();
        t.set_rect(w.window, Rect::new(frame.x, frame.y, 200.0, frame.h));
        w.relayout(&mut t);
        let item = t.abs_rect(search).unwrap();
        let win = t.abs_rect(w.window).unwrap();
        assert!(item.x + item.w <= win.x + win.w, "inside the window");
        assert!(item.w >= MIN_BOX - 0.01, "the item filter keeps its width");
        let mut res = Resources::synthetic(crate::game::test_support::stepped_heights());
        if let Some(f) = t.control_mut::<LinesFrame>(w.lines) {
            f.order = Some(vec![1]);
        }
        w.sync_filter(&mut t, &mut res);
        assert_eq!(
            t.control_mut::<FilterCount>(count).unwrap().counts,
            (3, 3),
            "nothing typed: every line"
        );
    }

    /// A header press sorts by its column ascending, a second press on it
    /// descending, a press on the other column ascending by that one; the
    /// filtered window maps a shown row to its line.
    #[test]
    fn a_header_press_sorts_and_rows_map_through_the_order() {
        let mut t = tree();
        let lines = lines3();
        let mut w = SkillStatsWindow::open(&mut t, &lines);
        w.enable_filter(&mut t);
        let (header, _) = w.filter.expect("on");
        let r = t.abs_rect(header).unwrap();
        let click = |t: &mut Tree, x: f32| {
            let at = [r.x + x, r.y + r.h / 2.0];
            t.input(GameInput::PointerMoved(at));
            for pressed in [true, false] {
                t.input(GameInput::PointerButton {
                    pos: at,
                    primary: true,
                    pressed,
                });
            }
        };
        let sort = |t: &mut Tree| t.control_mut::<SortHeader>(header).and_then(|h| h.sort);
        let cells = t.control_mut::<SortHeader>(header).unwrap().cells;
        let mid = |i: usize| cells[i].map(|c| c.x + c.w / 2.0).unwrap();
        click(&mut t, mid(3));
        assert_eq!(sort(&mut t), Some((SortColumn::Name, true)));
        click(&mut t, mid(3));
        assert_eq!(sort(&mut t), Some((SortColumn::Name, false)));
        // The model id column does not sort.
        click(&mut t, mid(2));
        assert_eq!(sort(&mut t), Some((SortColumn::Name, false)));
        click(&mut t, mid(0));
        assert_eq!(sort(&mut t), Some((SortColumn::Location, true)));
        if let Some(f) = t.control_mut::<LinesFrame>(w.lines) {
            f.order = Some(vec![2, 0]);
        }
        let first = w.line_rect(&mut t, 2).expect("shown first");
        let second = w.line_rect(&mut t, 0).expect("shown second");
        assert!(first.y < second.y);
        assert!(w.line_rect(&mut t, 1).is_none(), "filtered out");
    }

    /// With nothing typed and no sort the lines keep their own order and a
    /// frame changes nothing; a sort orders them, and dropping it gives the own
    /// order back. **Fails if** the unsorted, unfiltered frame keeps the last
    /// sort's order.
    #[test]
    fn no_filter_and_no_sort_keep_the_lines_own_order() {
        let mut t = tree();
        let mut res = crate::game::test_support::resources();
        let lines = lines3();
        let mut w = SkillStatsWindow::open(&mut t, &lines);
        w.enable_filter(&mut t);
        let (header, _) = w.filter.expect("on");
        let state = |t: &mut Tree| {
            let f = t.control_mut::<LinesFrame>(w.lines).unwrap();
            (f.order.clone(), f.generation)
        };
        w.sync_filter(&mut t, &mut res);
        let (order, generation) = state(&mut t);
        assert_eq!(order, None);
        w.sync_filter(&mut t, &mut res);
        assert_eq!(state(&mut t), (None, generation), "a still frame");
        t.control_mut::<SortHeader>(header).unwrap().sort = Some((SortColumn::Name, true));
        w.sync_filter(&mut t, &mut res);
        let (sorted, _) = state(&mut t);
        assert_eq!(sorted.map(|o| o.len()), Some(3));
        t.control_mut::<SortHeader>(header).unwrap().sort = None;
        w.sync_filter(&mut t, &mut res);
        assert_eq!(state(&mut t).0, None, "the own order again");
    }

    /// In the grid the lines are cells of
    /// `GRID_CELL`, `cols = width / pitch` to a row; the cell under the
    /// pointer is the hovered line, the content as tall as its rows; back to
    /// rows, the rows' height. **Fails if** a cell is placed or hovered off
    /// its slot, or the content keeps the rows' height.
    #[test]
    fn the_grid_places_and_hovers_cells() {
        let mut t = tree();
        let item = StatLine {
            label: Some(StringKey::Id(1)),
            icon: Some(ItemIcon {
                file: 7,
                color: 0,
                flags: 0,
                material: 0,
            }),
            numbers: "250".into(),
            ..StatLine::default()
        };
        let lines = vec![item; 9];
        let w = SkillStatsWindow::open(&mut t, &lines);
        w.set_grid(&mut t, true);
        let area = t.abs_rect(w.lines).unwrap();
        let (cols, pitch) = LinesFrame::grid_cols(area.w);
        assert!(cols >= 2, "{cols}");
        #[allow(clippy::cast_precision_loss, reason = "a few cells")]
        let rows = 9_usize.div_ceil(cols) as Unit;
        assert!((area.h - rows * pitch).abs() < 1e-3, "{area:?}");
        let second_row = w.line_rect(&mut t, cols).unwrap();
        assert!(
            (second_row.x - area.x).abs() < 1e-3 && (second_row.y - (area.y + pitch)).abs() < 1e-3
        );
        t.input(GameInput::PointerMoved([
            area.x + pitch + 2.0,
            area.y + pitch + 2.0,
        ]));
        assert_eq!(w.hovered_line(&mut t).map(|(i, _)| i), Some(cols + 1));
        w.set_grid(&mut t, false);
        let area = t.abs_rect(w.lines).unwrap();
        assert!((area.h - 9.0 * ITEM_LINE_H).abs() < 1e-3, "{area:?}");
    }
}
