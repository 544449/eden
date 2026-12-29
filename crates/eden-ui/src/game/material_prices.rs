//! (**OURS**): the material price viewer, after
//! the Kamadan trade site's trader table (`eden_client::qol::material_prices`
//! holds the rules). A captioned, closable, resizable window: the four tabs,
//! a header, one row per quoted item (the game's icon of an item the client
//! has seen, the name, the trader's buy and sell price, on the material tabs
//! the `(100k = n)` count), then the newest quote's age. A click on a row
//! opens that item's price history in its place: the buy and sell lines as
//! steps over the range, the highest and lowest price, the range's dates
//! under the time axis (its start and end with the year,
//! three ticks between; local time, the game language's short date), the
//! date and prices of the step under the pointer, and Back / Earlier /
//! Later.
//!
//! The host owns the data and the requests; this draws what it is given and
//! reports what was pressed ([`PricesAction`]). The content ([`PricesPane`])
//! also drops from the Trade window's strip (`super::trade_window`).
//!
//! Eden-original layout.

use std::cell::Cell;

use eden_client::eden_text::EdenText;
use eden_client::qol::material_prices::{
    History, ItemIcon, Point, TABS, Tab, abbreviated, price_at, short_date,
};
use eden_client::ui_art::{ItemDye, RichText};
use eden_client::ui_strings::Language;
use eden_client::ui_strings::StringKey;

use super::layout::{FramePosition, frame_flags};
use super::skin;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::label::Label;
use super::widgets::scroll_bar;
use super::widgets::scroll_view::ScrollView;
use super::widgets::tab::Tab as TabButton;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};

/// The frame name.
pub const FRAME_NAME: &str = "EdenMaterialPrices";
/// The first content size (**OURS**).
pub const SIZE: [Unit; 2] = [520.0, 440.0];
/// The least content size (**OURS**; the four tabs' width).
const MIN_SIZE: [Unit; 2] = [4.0 * TAB_W, 240.0];
/// A captioned, closable window, resizable both ways.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [300.0, 120.0];
/// A tab's width (the four across the first width).
const TAB_W: Unit = 130.0;
/// A tab's height.
const TAB_H: Unit = 26.0;
/// A row's height (the icon's side).
pub const ROW_H: Unit = 28.0;
/// Between rows and bands.
const GAP: Unit = 4.0;
/// The icon column.
const ICON_W: Unit = 28.0;
/// The part of an item icon's texture the inventory draws
/// (`inventory::ICON_MODEL`).
const ICON_UV: [f32; 2] = [0.8125, 1.0];
/// The price columns' widths (buy, sell, the 100k count).
const PRICE_W: Unit = 64.0;
const COUNT_W: Unit = 110.0;
/// A text band's height.
const LINE_H: Unit = 20.0;
/// The history's buy line (`#d1c190`) and sell line (`#90d0d1`).
pub const BUY_COLOUR: [u8; 4] = [0xd1, 0xc1, 0x90, 0xff];
/// See [`BUY_COLOUR`].
pub const SELL_COLOUR: [u8; 4] = [0x90, 0xd0, 0xd1, 0xff];
/// The history's frame lines.
const AXIS_COLOUR: [u8; 4] = [0x80, 0x80, 0x80, 0xff];
/// A history line's thickness, units.
const LINE_W: Unit = 2.0;

/// The date labels under the chart, the range's two ends
/// included, and a label's width.
const DATE_LABELS: usize = 5;
const DATE_W: Unit = 90.0;
/// A tick's height on the time axis.
const TICK_H: Unit = 4.0;
/// The pointer's step line.
const HOVER_COLOUR: [u8; 4] = [0xff, 0xff, 0xff, 0x60];
/// The pointer's step text's width (right of the heading).
const HOVER_W: Unit = 300.0;

const ONE_LINE: LayoutFlags = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);
/// A row's name: one too long for its column takes a second line (a row
/// holds two).
const NAME_LINES: LayoutFlags = LayoutFlags(LayoutFlags::V_CENTRE);
const CENTRE_LINE: LayoutFlags =
    LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP | LayoutFlags::H_CENTRE);
const RIGHT_LINE: LayoutFlags =
    LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP | LayoutFlags::RIGHT);
const TOP_LEFT: u32 = frame_flags::LEFT | frame_flags::TOP;
const TOP_WIDE: u32 = TOP_LEFT | frame_flags::RIGHT;
/// Kept at the right edge (a price column).
const TOP_RIGHT: u32 = frame_flags::RIGHT | frame_flags::TOP;
const FILL: u32 = TOP_WIDE | frame_flags::BOTTOM;
const BOTTOM_WIDE: u32 = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::BOTTOM;
const BOTTOM_LEFT: u32 = frame_flags::LEFT | frame_flags::BOTTOM;
const BOTTOM_RIGHT: u32 = frame_flags::RIGHT | frame_flags::BOTTOM;

/// One row as the host gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriceRowView {
    /// The game's icon, when the item has been seen.
    pub icon: Option<ItemIcon>,
    /// The name ("10 Bones" for a common material).
    pub name: PriceName,
    /// The trader's buy price, abbreviated (empty: none).
    pub buy: String,
    /// The trader's sell price, abbreviated.
    pub sell: String,
    /// The `(100k = n)` count, on the material tabs.
    pub per_100k: Option<u32>,
}

/// An item's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PriceName {
    /// The game's, in its language.
    Game(StringKey),
    /// The website's English one.
    Site(String),
}

impl PriceName {
    fn label(&self, flags: LayoutFlags) -> Label {
        match self {
            Self::Game(key) => Label::new(
                LabelText::Client(TextSlot::new(*key)),
                TextSource::None,
                u32::MAX,
                0,
                flags,
            ),
            Self::Site(name) => plain_label(name, flags),
        }
    }
}

/// What a notify on the window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PricesAction {
    /// Show this tab.
    Tab(Tab),
    /// Shown row `i` was clicked: its history.
    Row(usize),
    /// Back from the history to the table.
    Back,
    /// The history's earlier range.
    Earlier,
    /// The history's later range.
    Later,
}

/// `icon` at `r`'s left, `r.h` tall, as the inventory draws it
/// (`Resources::item_icon`; the icon model is `0.8125 × 1` of the texture);
/// nothing while its texture is not loaded.
pub fn draw_item_icon(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &super::UiScale,
    r: Rect,
    icon: ItemIcon,
) {
    let dye = ItemDye {
        flags: icon.flags,
        color: icon.color,
        material: icon.material,
    };
    if let Some((tex, _)) = res.item_icon(icon.file, dye) {
        let quad = Rect::new(r.x, r.y, r.h * ICON_UV[0], r.h);
        out.push_quad(
            scale.to_device(quad),
            [0.0, 0.0, ICON_UV[0], ICON_UV[1]],
            tex,
            [u8::MAX; 4],
            Blend::Alpha,
        );
    }
}

/// An item's game icon (`Resources::item_icon`, the inventory's path),
/// nothing without one.
#[derive(Debug)]
pub(super) struct IconCell {
    icon: Option<ItemIcon>,
    /// The icon's opaque square
    /// (`super::pcons::opaque_square_uv`) by its file.
    crop: Cell<Option<(u32, [f32; 4])>>,
}

impl IconCell {
    pub(super) const fn new(icon: Option<ItemIcon>) -> Self {
        Self {
            icon,
            crop: Cell::new(None),
        }
    }

    /// The icon cut to its opaque square (GWToolbox's `MaterialsWindow`
    /// draws a square cut of the art, UV `4..47 × 9..52` of 64, at 50 × 50;
    /// Eden finds the cut from the texels), as tall as the row, centred in
    /// its cell ([`icon_square`]); the inventory's place
    /// ([`draw_item_icon`]) until its texels load.
    fn draw_cropped(
        &self,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
        icon: ItemIcon,
    ) {
        let r = view.rect;
        let dye = ItemDye {
            flags: icon.flags,
            color: icon.color,
            material: icon.material,
        };
        let uv = match self.crop.get() {
            Some((file, uv)) if file == icon.file => Some(uv),
            _ => {
                let uv = res
                    .item_icon_image(icon.file, dye)
                    .as_deref()
                    .and_then(super::pcons::opaque_square_uv);
                if let Some(uv) = uv {
                    self.crop.set(Some((icon.file, uv)));
                }
                uv
            }
        };
        let (Some(uv), Some((tex, _))) = (uv, res.item_icon(icon.file, dye)) else {
            draw_item_icon(out, res, view.scale, r, icon);
            return;
        };
        let at = icon_square(r);
        out.push_quad(
            view.scale.to_device(at),
            uv,
            tex,
            [u8::MAX; 4],
            Blend::Alpha,
        );
    }
}

/// The icon's square in column `r`: as tall as the row
/// (narrower when the column is), centred in `r`, where the row text's cap
/// band centres too (`text::text_runs`' toolbox centring).
fn icon_square(r: Rect) -> Rect {
    let side = r.h.min(r.w);
    Rect::new(
        r.x + (r.w - side) * 0.5,
        r.y + (r.h - side) * 0.5,
        side,
        side,
    )
}

impl Control for IconCell {
    fn kind(&self) -> &'static str {
        "material_icon"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if let Some(icon) = self.icon {
            self.draw_cropped(view, out, res, icon);
        }
    }
}

/// The faint highlight of the row under the pointer.
pub(super) const ROW_HOVER: [u8; 4] = [0xff, 0xff, 0xff, 0x18];

/// A row's press area, over its cells (drawn: a faint highlight while
/// hovered).
#[derive(Debug, Default)]
struct RowHit {
    pressed: bool,
}

impl Control for RowHit {
    fn kind(&self) -> &'static str {
        "material_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _res: &mut Resources) {
        if view.hovered {
            skin::solid(out, view.rect, view.scale, ROW_HOVER);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(_) => self.pressed = true,
            FrameEvent::Release { inside } => {
                let click = inside && std::mem::take(&mut self.pressed);
                return click.then_some(Notify::Activated(view.id));
            }
            FrameEvent::Enter | FrameEvent::Leave | FrameEvent::Drag(_) => {}
        }
        None
    }
}

/// The history's lines: each price a step line across the range, the price
/// axis from the lowest to the highest price shown.
#[derive(Debug, Default)]
pub struct HistoryChart {
    history: History,
    /// Where across the chart the pointer was at the last
    /// draw (0..=1), `None` off it.
    hover: Cell<Option<f32>>,
}

/// `p`'s place in `rect` over `range` (seconds) and `prices`.
fn place(rect: Rect, range: (u64, u64), prices: (u32, u32), p: Point) -> [Unit; 2] {
    #[allow(clippy::cast_precision_loss, reason = "seconds and gold, plotted")]
    let (span, at) = (
        range.1.saturating_sub(range.0).max(1) as Unit,
        p.t.saturating_sub(range.0) as Unit,
    );
    #[allow(clippy::cast_precision_loss, reason = "gold, plotted")]
    let (lo, hi, v) = (prices.0 as Unit, prices.1 as Unit, p.price as Unit);
    let height = (hi - lo).max(1.0);
    [
        rect.x + (at / span).clamp(0.0, 1.0) * rect.w,
        rect.y + rect.h - ((v - lo) / height).clamp(0.0, 1.0) * rect.h,
    ]
}

/// Label `i`'s place across the range, 0..=1.
fn date_fraction(i: usize) -> f32 {
    let last = u8::try_from(DATE_LABELS.saturating_sub(1))
        .unwrap_or(1)
        .max(1);
    f32::from(u8::try_from(i).unwrap_or(0)) / f32::from(last)
}

/// The time `fraction` across `history`'s range, Unix seconds.
fn time_at(history: &History, fraction: f32) -> Option<u64> {
    let range = history.range?;
    let (from, to) = (range.from_ms.div_euclid(1000), range.to_ms.div_euclid(1000));
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a 30-day span in seconds, scaled by 0..=1"
    )]
    let into = (to.saturating_sub(from) as f32 * fraction.clamp(0.0, 1.0)) as u64;
    Some(from.saturating_add(into))
}

impl HistoryChart {
    /// The step segments of `line` in `rect`: `(x0, y0, x1, y1)`, each
    /// horizontal or vertical.
    #[must_use]
    pub fn segments(&self, rect: Rect, line: &[Point]) -> Vec<[Unit; 4]> {
        let (Some(range), Some(prices)) = (self.history.range, self.history.price_bounds()) else {
            return Vec::new();
        };
        let range = (range.from_ms.div_euclid(1000), range.to_ms.div_euclid(1000));
        let mut out = Vec::new();
        for pair in line.windows(2) {
            let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            let [x0, y0] = place(rect, range, prices, a);
            let [x1, y1] = place(rect, range, prices, b);
            out.push([x0, y0, x1, y0]);
            if (y1 - y0).abs() > f32::EPSILON {
                out.push([x1, y0, x1, y1]);
            }
        }
        out
    }
}

impl Control for HistoryChart {
    fn kind(&self) -> &'static str {
        "material_history"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _res: &mut Resources) {
        let r = view.rect;
        for edge in [
            Rect::new(r.x, r.y + r.h - 1.0, r.w, 1.0),
            Rect::new(r.x, r.y, 1.0, r.h),
        ] {
            skin::solid(out, edge, view.scale, AXIS_COLOUR);
        }
        // A tick at each date label, and the pointer's step.
        for i in 0..DATE_LABELS {
            let x = r.x + date_fraction(i) * (r.w - 1.0);
            let tick = Rect::new(x, r.y + r.h - TICK_H, 1.0, TICK_H);
            skin::solid(out, tick, view.scale, AXIS_COLOUR);
        }
        let over = view
            .pointer
            .filter(|p| view.hovered && r.w > 0.0 && p[0] >= r.x && p[0] <= r.x + r.w);
        self.hover.set(over.map(|p| (p[0] - r.x) / r.w));
        if let Some(p) = over {
            let line = Rect::new(p[0], r.y, 1.0, r.h);
            skin::solid(out, line, view.scale, HOVER_COLOUR);
        }
        for (line, colour) in [
            (&self.history.buy, BUY_COLOUR),
            (&self.history.sell, SELL_COLOUR),
        ] {
            for [x0, y0, x1, y1] in self.segments(r, line) {
                let seg = Rect::new(
                    x0.min(x1) - LINE_W / 2.0,
                    y0.min(y1) - LINE_W / 2.0,
                    (x1 - x0).abs() + LINE_W,
                    (y1 - y0).abs() + LINE_W,
                );
                skin::solid(out, seg, view.scale, colour);
            }
        }
    }
}

/// One row's frames.
#[derive(Clone, Copy, Debug)]
struct RowFrames {
    hit: FrameId,
    icon: FrameId,
    texts: [FrameId; 4],
}

/// The open window.
#[derive(Debug)]
pub struct MaterialPricesWindow {
    /// The window frame.
    pub window: FrameId,
    /// Its content.
    pub pane: PricesPane,
}

/// The tabs, the table and the history, filling a frame's content.
#[derive(Debug)]
pub struct PricesPane {
    /// The frame it fills.
    parent: FrameId,
    tabs: Vec<(Tab, FrameId)>,
    header: Vec<FrameId>,
    /// The tab shown has the 100k column.
    counts: bool,
    list: FrameId,
    rows: Vec<RowFrames>,
    updated: [FrameId; 2],
    /// The history panel: its heading, chart, price labels and buttons.
    heading: FrameId,
    /// The step under the pointer, right of the heading,
    /// and what it says now.
    hover: FrameId,
    hover_text: String,
    /// The dates under the chart, the range's start first,
    /// and the zone they are in (seconds east of UTC).
    dates: [FrameId; DATE_LABELS],
    zone: i64,
    chart: FrameId,
    prices: [FrameId; 2],
    back: FrameId,
    earlier: FrameId,
    later: FrameId,
    /// The tabs' widths last laid ([`Self::measure`]).
    tab_widths: Vec<Unit>,
}

fn eden_label(text: EdenText, num: Option<u32>, flags: LayoutFlags) -> Label {
    Label::new(
        LabelText::Client(TextSlot::new(StringKey::Eden { text, num })),
        TextSource::None,
        u32::MAX,
        0,
        flags,
    )
}

fn plain_label(text: &str, flags: LayoutFlags) -> Label {
    Label::new(
        LabelText::Authored(RichText::from_text(text)),
        TextSource::Runtime,
        u32::MAX,
        0,
        flags,
    )
}

fn add(
    tree: &mut Tree,
    parent: FrameId,
    r: Rect,
    control: Box<dyn Control>,
    flags: u32,
) -> FrameId {
    tree.add_anchored(parent, FrameSpec::new(r, control), flags)
}

fn button_of(text: EdenText) -> Box<Button> {
    Box::new(Button::new(
        LabelText::eden(text),
        TextSource::None,
        ButtonSkin::Standard,
    ))
}

impl MaterialPricesWindow {
    /// Opens it on `tab`'s table.
    pub fn open(tree: &mut Tree, tab: Tab) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(
            ORIGIN[0],
            ORIGIN[1],
            SIZE[0] + left + right,
            SIZE[1] + top + bottom,
        );
        let title = LabelText::eden(EdenText::MatPricesTitle);
        let chrome =
            Window::new(title, TextSource::None, WINDOW_STYLE, [0; 4]).named("material_prices");
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [MIN_SIZE[0] + left + right, MIN_SIZE[1] + top + bottom],
            FRAME_NAME,
        );
        let pane = PricesPane::open(tree, window, tab);
        // Its saved place and size, after the children (they
        // anchor against the first size), kept on screen.
        super::toolbox::place(tree, window, super::toolbox::key::MATERIAL_PRICES);
        Self { window, pane }
    }

    /// The tabs fitted ([`PricesPane::measure`]), the window at
    /// least as wide as the four. Each frame with the resources.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let room = super::toolbox::screen_room(tree.scale()).w - left - right;
        let Some(tabs) = self.pane.measure(tree, res, room) else {
            return;
        };
        let least = [
            left + tabs.max(MIN_SIZE[0]) + right,
            MIN_SIZE[1] + top + bottom,
        ];
        tree.set_min_size(self.window, least);
        if let Some(r) = tree.rect(self.window)
            && r.w < least[0]
        {
            tree.set_window_rect(self.window, Rect::new(r.x, r.y, least[0], r.h));
        }
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

impl PricesPane {
    /// Builds it in `parent`'s content, on `tab`'s table.
    #[allow(clippy::too_many_lines, reason = "one content build, part by part")]
    pub fn open(tree: &mut Tree, parent: FrameId, tab: Tab) -> Self {
        let size = tree.content_size(parent);
        let mut x = 0.0;
        let tabs = TABS
            .iter()
            .map(|&t| {
                let label = LabelText::Client(TextSlot::new(StringKey::Eden {
                    text: t.label(),
                    num: None,
                }));
                let id = add(
                    tree,
                    parent,
                    Rect::new(x, GAP, TAB_W, TAB_H),
                    Box::new(TabButton::new(label, TextSource::None, t == tab)),
                    TOP_LEFT,
                );
                x += TAB_W;
                (t, id)
            })
            .collect();
        let head_y = GAP + TAB_H + GAP;
        let counts = tab.shows_100k();
        let [name_x, buy_x, sell_x, _] = columns(size[0], counts);
        let header = [
            (EdenText::MatPricesItem, name_x, 200.0, ONE_LINE, TOP_LEFT),
            (
                EdenText::MatPricesBuy,
                buy_x,
                PRICE_W,
                RIGHT_LINE,
                TOP_RIGHT,
            ),
            (
                EdenText::MatPricesSell,
                sell_x,
                PRICE_W,
                RIGHT_LINE,
                TOP_RIGHT,
            ),
        ]
        .into_iter()
        .map(|(text, x, w, flags, anchor)| {
            let id = add(
                tree,
                parent,
                Rect::new(x, head_y, w, LINE_H),
                Box::new(eden_label(text, None, flags)),
                anchor,
            );
            tree.set_mouse_enabled(id, false);
            id
        })
        .collect();
        let list_y = head_y + LINE_H + GAP;
        let list_h = size[1] - list_y - LINE_H - GAP;
        let list = add(
            tree,
            parent,
            Rect::new(0.0, list_y, size[0], list_h),
            Box::new(ScrollView::new(0.0)),
            FILL,
        );
        tree.set_wheel_catch(list, true);
        let foot_y = size[1] - LINE_H;
        let updated = [
            add(
                tree,
                parent,
                Rect::new(0.0, foot_y, 90.0, LINE_H),
                Box::new(eden_label(EdenText::MatPricesWaiting, None, ONE_LINE)),
                BOTTOM_LEFT,
            ),
            add(
                tree,
                parent,
                Rect::new(94.0, foot_y, 240.0, LINE_H),
                Box::new(plain_label("", ONE_LINE)),
                BOTTOM_LEFT,
            ),
        ];
        // The history panel, hidden until a row is clicked.
        let heading = add(
            tree,
            parent,
            Rect::new(0.0, head_y, size[0], LINE_H),
            Box::new(plain_label("", ONE_LINE)),
            TOP_WIDE,
        );
        let hover = add(
            tree,
            parent,
            Rect::new(size[0] - HOVER_W, head_y, HOVER_W, LINE_H),
            Box::new(plain_label("", RIGHT_LINE)),
            TOP_RIGHT,
        );
        let bh = button::native_height(tree.scale());
        let chart_x = 70.0;
        let chart = add(
            tree,
            parent,
            Rect::new(
                chart_x,
                list_y,
                size[0] - chart_x - GAP,
                size[1] - list_y - bh - 2.0 * GAP - LINE_H,
            ),
            Box::new(HistoryChart::default()),
            FILL,
        );
        // The dates' band under the chart; `measure` keeps each under its
        // tick.
        let dates = std::array::from_fn(|_| {
            add(
                tree,
                parent,
                Rect::new(chart_x, size[1] - bh - 2.0 * GAP - LINE_H, DATE_W, LINE_H),
                Box::new(plain_label("", ONE_LINE)),
                BOTTOM_LEFT,
            )
        });
        let prices = [
            add(
                tree,
                parent,
                Rect::new(0.0, list_y, chart_x - GAP, LINE_H),
                Box::new(plain_label("", RIGHT_LINE)),
                TOP_LEFT,
            ),
            add(
                tree,
                parent,
                Rect::new(
                    0.0,
                    size[1] - bh - 2.0 * GAP - 2.0 * LINE_H,
                    chart_x - GAP,
                    LINE_H,
                ),
                Box::new(plain_label("", RIGHT_LINE)),
                BOTTOM_LEFT,
            ),
        ];
        let by = size[1] - bh;
        let back = add(
            tree,
            parent,
            Rect::new(0.0, by, 100.0, bh),
            button_of(EdenText::MatPricesBack),
            BOTTOM_LEFT,
        );
        let earlier = add(
            tree,
            parent,
            Rect::new(size[0] - 210.0, by, 100.0, bh),
            button_of(EdenText::MatPricesEarlier),
            BOTTOM_RIGHT,
        );
        let later = add(
            tree,
            parent,
            Rect::new(size[0] - 100.0, by, 100.0, bh),
            button_of(EdenText::MatPricesLater),
            BOTTOM_RIGHT,
        );
        let _ = BOTTOM_WIDE;
        let out = Self {
            parent,
            tabs,
            header,
            counts,
            list,
            rows: Vec::new(),
            updated,
            heading,
            hover,
            hover_text: String::new(),
            dates,
            zone: 0,
            chart,
            prices,
            back,
            earlier,
            later,
            tab_widths: Vec::new(),
        };
        out.show_history(tree, false);
        out
    }

    /// Each tab as wide as its label (at least `TAB_W`, the client's tab
    /// sizes to its text, the rect's native size), side by side: their width
    /// when it changed. Four tabs wider than `room` (the largest interface
    /// size, long labels) narrow in proportion. Each frame with the resources.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources, room: Unit) -> Option<Unit> {
        self.place_dates(tree);
        self.show_step(tree);
        let scale = *tree.scale();
        let mut widths = Vec::with_capacity(self.tabs.len());
        for &(_, id) in &self.tabs {
            let w = tree
                .control_mut::<TabButton>(id)
                .and_then(|t| t.native_width(res, &scale, id))?;
            widths.push(w.max(TAB_W).ceil());
        }
        let room = room.max(0.0);
        let total: Unit = widths.iter().sum();
        if total > room && total > 0.0 {
            let k = room / total;
            for w in &mut widths {
                *w = (*w * k).floor();
            }
        }
        if widths == self.tab_widths {
            return None;
        }
        let [left, top, _, _] = tree.content_inset(self.parent);
        let mut x = 0.0;
        for (&(_, id), &w) in self.tabs.iter().zip(&widths) {
            super::toolbox::put(tree, id, Rect::new(left + x, top + GAP, w, TAB_H));
            x += w;
        }
        self.tab_widths = widths;
        Some(x)
    }

    /// Each date label under its tick — the first from the
    /// chart's left, the last up to its right, the others centred on theirs.
    fn place_dates(&self, tree: &mut Tree) {
        let Some(chart) = tree.rect(self.chart) else {
            return;
        };
        let last = DATE_LABELS.saturating_sub(1);
        for (i, &id) in self.dates.iter().enumerate() {
            let tick = chart.x + date_fraction(i) * chart.w;
            let x = match i {
                0 => tick,
                i if i == last => tick - DATE_W,
                _ => tick - DATE_W / 2.0,
            };
            let rect = Rect::new(x, chart.y + chart.h, DATE_W, LINE_H);
            super::toolbox::put(tree, id, rect);
        }
    }

    /// The date and the two prices of the step under the
    /// pointer, right of the heading; nothing off the chart.
    fn show_step(&mut self, tree: &mut Tree) {
        let language = Language(u8::try_from(tree.scale().inputs.language).unwrap_or(0));
        let zone = self.zone;
        let text = tree
            .control_mut::<HistoryChart>(self.chart)
            .and_then(|c| {
                let t = time_at(&c.history, c.hover.get()?)?;
                let price = |line: &[Point]| price_at(line, t).map(abbreviated);
                let mut parts = vec![short_date(t, zone, language, true)];
                parts.extend(price(&c.history.buy));
                parts.extend(price(&c.history.sell));
                Some(parts.join("   "))
            })
            .unwrap_or_default();
        if text != self.hover_text {
            self.hover = relabel(tree, self.parent, self.hover, &text, RIGHT_LINE, TOP_RIGHT);
            self.hover_text = text;
        }
    }

    /// The table (`false`) or the history panel (`true`).
    pub fn show_history(&self, tree: &mut Tree, history: bool) {
        for &id in self.header.iter().chain([&self.list]).chain(&self.updated) {
            tree.set_visible(id, !history);
        }
        for &(_, id) in &self.tabs {
            tree.set_visible(id, !history);
        }
        for &id in self.dates.iter().chain([&self.hover]) {
            tree.set_visible(id, history);
        }
        for id in [
            self.heading,
            self.chart,
            self.prices[0],
            self.prices[1],
            self.back,
            self.earlier,
            self.later,
        ] {
            tree.set_visible(id, history);
        }
    }

    /// Checks `tab`'s tab and puts the prices' headings over its columns.
    pub fn select_tab(&mut self, tree: &mut Tree, tab: Tab) {
        self.counts = tab.shows_100k();
        let width = tree.rect(self.list).map_or(SIZE[0], |r| r.w);
        let [_, buy_x, sell_x, _] = columns(width, self.counts);
        let size = tree.content_size(self.parent);
        let [_, t, _, _] = tree.content_inset(self.parent);
        for (&id, x) in self.header.iter().skip(1).zip([buy_x, sell_x]) {
            if let Some(r) = tree.rect(id) {
                let rect = Rect::new(x, r.y - t, r.w, r.h);
                tree.set_position(id, FramePosition::from_rect(rect, size, TOP_RIGHT));
            }
        }
        for &(t, id) in &self.tabs {
            if let Some(c) = tree.control_mut::<TabButton>(id) {
                c.set_checked(t == tab);
            }
        }
    }

    /// Shows `rows` (rebuilt: a tab's rows differ in number and text).
    pub fn set_rows(&mut self, tree: &mut Tree, rows: &[PriceRowView]) {
        for r in self.rows.drain(..) {
            for id in [r.hit, r.icon].into_iter().chain(r.texts) {
                tree.remove(id);
            }
        }
        let width = tree.rect(self.list).map_or(SIZE[0], |r| r.w);
        let [name_x, buy_x, sell_x, count_x] = columns(width, self.counts);
        for (i, row) in rows.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "a few hundred rows")]
            let y = i as Unit * (ROW_H + GAP);
            let icon = add(
                tree,
                self.list,
                Rect::new(0.0, y, ICON_W, ROW_H),
                Box::new(IconCell::new(row.icon)),
                TOP_LEFT,
            );
            let mut text = |x: Unit, w: Unit, label: Label, anchor: u32| {
                let id = add(
                    tree,
                    self.list,
                    Rect::new(x, y, w, ROW_H),
                    Box::new(label),
                    anchor,
                );
                tree.set_mouse_enabled(id, false);
                id
            };
            let count = row.per_100k.map_or_else(
                || plain_label("", ONE_LINE),
                |n| eden_label(EdenText::MatPricesPer100k, Some(n), ONE_LINE),
            );
            let texts = [
                // The name widens, the prices keep the right
                // edge (the columns are laid from it).
                text(
                    name_x,
                    buy_x - name_x - GAP,
                    row.name.label(NAME_LINES),
                    TOP_WIDE,
                ),
                text(buy_x, PRICE_W, plain_label(&row.buy, RIGHT_LINE), TOP_RIGHT),
                text(
                    sell_x,
                    PRICE_W,
                    plain_label(&row.sell, RIGHT_LINE),
                    TOP_RIGHT,
                ),
                text(
                    count_x,
                    if self.counts { COUNT_W } else { 0.0 },
                    count,
                    TOP_RIGHT,
                ),
            ];
            tree.set_mouse_enabled(icon, false);
            let hit = add(
                tree,
                self.list,
                Rect::new(
                    0.0,
                    y,
                    width - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP,
                    ROW_H,
                ),
                Box::new(RowHit::default()),
                TOP_WIDE,
            );
            self.rows.push(RowFrames { hit, icon, texts });
        }
        #[allow(clippy::cast_precision_loss, reason = "a few hundred rows")]
        let content = (rows.len() as Unit * (ROW_H + GAP) - GAP).max(0.0);
        let rect = tree.rect(self.list);
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(content);
            if let Some(r) = rect {
                v.fit(r);
            }
        }
    }

    /// The newest quote's age (`key`), or the waiting line.
    pub fn set_updated(&self, tree: &mut Tree, key: Option<StringKey>) {
        let (head, age) = match key {
            Some(k) => (EdenText::MatPricesUpdated, Some(k)),
            None => (EdenText::MatPricesWaiting, None),
        };
        if let Some(l) = tree.control_mut::<Label>(self.updated[0]) {
            l.set_key(StringKey::Eden {
                text: head,
                num: None,
            });
        }
        if let Some(l) = tree.control_mut::<Label>(self.updated[1]) {
            l.set_key(age.unwrap_or(StringKey::Id(0)));
        }
    }

    /// Shows `history` for `name`, with its highest and lowest price and
    /// its dates in the zone `zone` seconds east of UTC.
    pub fn set_history(&mut self, tree: &mut Tree, name: &PriceName, history: History, zone: i64) {
        let bounds = history.price_bounds();
        // The range's ends with the year, the ticks without.
        let language = Language(u8::try_from(tree.scale().inputs.language).unwrap_or(0));
        let last = DATE_LABELS.saturating_sub(1);
        self.zone = zone;
        for i in 0..DATE_LABELS {
            let ends = i == 0 || i == last;
            let text = time_at(&history, date_fraction(i))
                .map_or_default(|t| short_date(t, zone, language, ends));
            let flags = match i {
                0 => ONE_LINE,
                i if i == last => RIGHT_LINE,
                _ => CENTRE_LINE,
            };
            if let Some(slot) = self.dates.get_mut(i) {
                *slot = relabel(tree, self.parent, *slot, &text, flags, BOTTOM_LEFT);
            }
        }
        self.heading = replace(
            tree,
            self.parent,
            self.heading,
            name.label(ONE_LINE),
            TOP_WIDE,
        );
        let [hi, lo] = bounds.map_or([String::new(), String::new()], |(lo, hi)| {
            [abbreviated(hi), abbreviated(lo)]
        });
        self.prices[0] = relabel(tree, self.parent, self.prices[0], &hi, RIGHT_LINE, TOP_LEFT);
        self.prices[1] = relabel(
            tree,
            self.parent,
            self.prices[1],
            &lo,
            RIGHT_LINE,
            BOTTOM_LEFT,
        );
        if let Some(c) = tree.control_mut::<HistoryChart>(self.chart) {
            c.history = history;
        }
    }

    /// The history shown (tests).
    #[must_use]
    pub fn history(&self, tree: &mut Tree) -> Option<History> {
        tree.control_mut::<HistoryChart>(self.chart)
            .map(|c| c.history.clone())
    }

    /// How many rows show.
    #[must_use]
    pub fn shown(&self) -> usize {
        self.rows.len()
    }

    /// Row `i`'s press area and icon cell (tests).
    #[must_use]
    pub fn row(&self, i: usize) -> Option<[FrameId; 2]> {
        self.rows.get(i).map(|r| [r.hit, r.icon])
    }

    /// The icon row `i` draws (tests).
    #[must_use]
    pub fn icon(&self, tree: &mut Tree, i: usize) -> Option<ItemIcon> {
        let id = self.rows.get(i)?.icon;
        tree.control_mut::<IconCell>(id).and_then(|c| c.icon)
    }

    /// Tab `tab`'s frame (tests).
    #[must_use]
    pub fn tab(&self, tab: Tab) -> Option<FrameId> {
        self.tabs
            .iter()
            .find(|&&(t, _)| t == tab)
            .map(|&(_, id)| id)
    }

    /// A tree notify: a tab, a row, or a history button. `None` when it
    /// is not the pane's.
    #[must_use]
    pub fn on_notify(&self, notify: Notify) -> Option<PricesAction> {
        let (Notify::Activated(id) | Notify::CheckedOn(id)) = notify else {
            return None;
        };
        if let Some(&(t, _)) = self.tabs.iter().find(|&&(_, f)| f == id) {
            return Some(PricesAction::Tab(t));
        }
        if let Some(i) = self.rows.iter().position(|r| r.hit == id) {
            return Some(PricesAction::Row(i));
        }
        [
            (self.back, PricesAction::Back),
            (self.earlier, PricesAction::Earlier),
            (self.later, PricesAction::Later),
        ]
        .into_iter()
        .find(|&(f, _)| f == id)
        .map(|(_, a)| a)
    }
}

/// The columns' left edges in a list `width` wide: name, buy, sell, count.
/// Without `counts` the names have the count's room.
fn columns(width: Unit, counts: bool) -> [Unit; 4] {
    let right = width - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP;
    let count = if counts {
        (right - COUNT_W).max(0.0)
    } else {
        right + GAP
    };
    let sell = (count - GAP - PRICE_W).max(0.0);
    let buy = (sell - GAP - PRICE_W).max(0.0);
    [ICON_W + GAP, buy, sell, count]
}

/// `old`'s authored text replaced by `text`: a new label in its place, with
/// its anchors (an authored text keeps its band, so it is not edited in
/// place); its visibility kept.
fn relabel(
    tree: &mut Tree,
    parent: FrameId,
    old: FrameId,
    text: &str,
    flags: LayoutFlags,
    anchor: u32,
) -> FrameId {
    replace(tree, parent, old, plain_label(text, flags), anchor)
}

/// `label` in `old`'s place, as [`relabel`].
fn replace(tree: &mut Tree, parent: FrameId, old: FrameId, label: Label, anchor: u32) -> FrameId {
    let Some(r) = tree.rect(old) else {
        return old;
    };
    let visible = tree.visible(old);
    tree.remove(old);
    let [l, t, _, _] = tree.content_inset(parent);
    let id = add(
        tree,
        parent,
        Rect::new(r.x - l, r.y - t, r.w, r.h),
        Box::new(label),
        anchor,
    );
    tree.set_mouse_enabled(id, false);
    tree.set_visible(id, visible);
    id
}

#[cfg(test)]
mod tests;
