//! GWToolbox's GWMarket window (`Windows/GWMarketWindow.cpp`
//! `Draw` 1834–1920, `DrawItemList` 921–963, `DrawItemDetails` 1014–1193)
//! in the client's conventions: a
//! captioned, closable window with the connection status and "Refresh" on
//! top, the "Show:" All / WTS / WTB filter (1866–1872) with the orders'
//! sort and currency drop lists (`##sort_mode` / `##view_currency`,
//! 1023–1047) beside it, the search box under them, then two views side by
//! side: the available listings (one button per item, its seller / buyer
//! counts beside it) and the viewed item's orders (the sell orders, then
//! the buy orders, each with its "Whisper" button).
//!
//! The host (`eden-cli` `world_ui::hud::market_window`) owns the market's
//! state. A click is a [`MarketWindowAction`]; the search box filters the
//! listings as typed (GWToolbox's `search_buffer`, read each frame).
//!
//! **OURS**: the size and the place (GWToolbox's window is 900 × 700 and
//! resizable), a row's layout, the filter as three check boxes (one
//! checked) and the two drop lists on the filter's row (GWToolbox: beside
//! the "Item:" heading); its least width fits the Larger interface's
//! screen, the item buttons narrowing to keep their counts and the offer
//! line under the player taking the row's width. "My Shop" beside
//! "Refresh" opens the selling windows (`super::market_shop`; compiled out
//! upstream, `GWMARKET_SELLING_ENABLED 0`, built as its dead code reads).
//! The viewed item's site and wiki buttons (1057–1075) stand under its
//! heading, "Powered by `<site>`" along the bottom (1913).
//! **Not built**: the favourites list, the relative times, the currency
//! icons.
//!
//! Source: layout from GWToolbox++ (MIT).

use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::layout::frame_flags;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::drop_list::{self, DropList, DropListPopup};
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::scroll_bar;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The window's content width (**OURS**).
pub const WIDTH: Unit = 860.0;
/// The views' height in item rows (**OURS**); more scroll.
pub const ROWS: usize = 16;
/// The gap between the two views and between rows.
const GAP: Unit = 4.0;
/// Each view's width: half the content (`available_width * 0.5`).
pub const VIEW_W: Unit = (WIDTH - GAP) / 2.0;
/// An item's name button (`SameLine(300)` puts the counts at 300).
pub const ITEM_W: Unit = 240.0;
/// The status label's width (**OURS**).
const STATUS_W: Unit = 160.0;
/// "Show:"'s width (**OURS**).
const SHOW_W: Unit = 50.0;
/// One filter check box's width (**OURS**).
const FILTER_W: Unit = 70.0;
/// A drop list's width (`SetNextItemWidth(150.0f)`, 1022 / 1035).
const COMBO_W: Unit = 150.0;
/// The Refresh and Whisper buttons' width (`{100.f, 0.f}`, 1145).
pub const BUTTON_W: Unit = 100.0;
/// The space under the caption (**OURS**).
const TOP_PAD: Unit = 8.0;
/// The counts' least width beside a narrowed item button (**OURS**).
const COUNTS_W: Unit = 110.0;
/// The narrowest a resize, or a small screen, leaves the client area
/// (**OURS**): it fits the Larger interface's screen (590 units at
/// 1280 × 800), the item buttons narrowed to keep their counts.
const MIN_W: Unit = 540.0;
/// The fewest listing rows a resize leaves.
const MIN_ROWS: usize = 4;
/// The search box's height.
const EDIT_H: Unit = 20.0;
/// The longest search typed (`search_buffer[256]`).
pub const MAX_QUERY_UNITS: u32 = 255;
/// A captioned, closable window.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [200.0, 80.0];
/// GWToolbox's colours: "Connected" / "SELL ORDERS:" green, "Connecting..."
/// yellow, "Disconnected" red, "BUY ORDERS:" orange, "Select an item" grey.
pub const GREEN: [u8; 4] = [0x00, 0xff, 0x00, 0xff];
/// `ImVec4(1, 1, 0, 1)`.
pub const YELLOW: [u8; 4] = [0xff, 0xff, 0x00, 0xff];
/// `ImVec4(1, 0, 0, 1)`.
pub const RED: [u8; 4] = [0xff, 0x00, 0x00, 0xff];
/// `ImVec4(1, 0.5, 0, 1)`.
pub const ORANGE: [u8; 4] = [0xff, 0x80, 0x00, 0xff];
/// `ImVec4(0.5, 0.5, 0.5, 1)`.
pub const GREY: [u8; 4] = [0x80, 0x80, 0x80, 0xff];
/// The selected item's counts (**OURS**: `ImGui`'s selectable highlight).
pub const SELECTED: [u8; 4] = [0xff, 0xd7, 0x00, 0xff];

/// The children keep the client area's top-left.
const ANCHOR: u32 = frame_flags::LEFT | frame_flags::TOP;
/// One line, vertically centred.
const ONE_LINE: LayoutFlags = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);

/// What a notify on the window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketWindowAction {
    /// "Refresh" (`Refresh()`).
    Refresh,
    /// "My Shop" (`show_my_shop_window = true`, 1859–1861).
    MyShop,
    /// The item row `i` of the last [`MarketWindow::set_items`] was clicked
    /// (`SendGetItemOrders`).
    Select(usize),
    /// The order row `i` of the last [`MarketWindow::set_orders`] was
    /// whispered.
    Whisper(usize),
    /// The filter `i` was checked (`filter_mode`: 0 All, 1 WTS, 2 WTB).
    Filter(usize),
    /// The sort `i` was picked (`order_sort_mode`: 0 Most Recent,
    /// 1 Currency).
    Sort(usize),
    /// The currency `i` was picked (`order_view_currency`: 0 All, then
    /// `Currency` `i - 1`).
    Currency(usize),
    /// The viewed item's page on the market's website.
    ItemSite,
    /// The viewed item's wiki page.
    ItemWiki,
    /// The website footer.
    Site,
}

/// The window's fixed texts, in the player's language.
#[derive(Clone, Copy, Debug)]
pub struct MarketTexts<'a> {
    /// The title.
    pub title: &'a str,
    /// "Refresh".
    pub refresh: &'a str,
    /// "My Shop".
    pub my_shop: &'a str,
    /// "Whisper".
    pub whisper: &'a str,
    /// "Show:".
    pub show: &'a str,
    /// "All", "WTS", "WTB".
    pub filters: [&'a str; 3],
    /// "Most Recent", "Currency".
    pub sorts: [&'a str; 2],
    /// "All", "Plat", "Ecto", "Zkeys", "Arms".
    pub currencies: [&'a str; 5],
    /// The viewed item's buttons: "GWMarket.net", "Guild Wars Wiki".
    pub links: [&'a str; 2],
    /// "Powered by `<site>`".
    pub footer: &'a str,
}

/// One listing row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarketItemView {
    /// The item's name.
    pub name: StringKey,
    /// "n Sellers, m Buyers".
    pub counts: StringKey,
    /// It is the viewed item.
    pub selected: bool,
}

/// One row of the orders view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderRowView {
    /// "SELL ORDERS:" / "BUY ORDERS:" in its colour.
    Header {
        /// The text.
        text: StringKey,
        /// Its colour.
        colour: [u8; 4],
    },
    /// An order: the player, then "Wants to sell n for p (x each)" under it,
    /// and its "Whisper" button.
    Order {
        /// The player.
        player: StringKey,
        /// The offer line.
        line: StringKey,
    },
}

/// One order row's frames: the two labels and the button.
#[derive(Clone, Copy, Debug)]
struct OrderFrames {
    player: FrameId,
    line: FrameId,
    whisper: FrameId,
}

/// The open window.
#[derive(Debug)]
pub struct MarketWindow {
    /// The window frame.
    pub window: FrameId,
    /// The status label.
    pub status: FrameId,
    /// "Refresh".
    pub refresh: FrameId,
    /// "My Shop".
    pub my_shop: FrameId,
    /// The search box.
    pub edit: FrameId,
    /// The All / WTS / WTB check boxes.
    pub filters: [FrameId; 3],
    /// The sort drop list.
    pub sort: FrameId,
    /// The currency drop list.
    pub currency: FrameId,
    /// The orders' heading ("Item: …" / "Select an item").
    pub heading: FrameId,
    /// The viewed item's site and wiki buttons ([`Self::show_links`]).
    pub links: [FrameId; 2],
    /// The website footer.
    pub footer: FrameId,
    items_view: FrameId,
    orders_view: FrameId,
    row_h: Unit,
    whisper_label: String,
    items: Vec<[FrameId; 2]>,
    orders: Vec<OrderFrames>,
    items_shown: usize,
    orders_shown: usize,
}

fn label(tree: &mut Tree, parent: FrameId, r: Rect) -> FrameId {
    let empty = LabelText::Client(TextSlot::new(StringKey::Id(0)));
    let l = Label::new(empty, TextSource::Runtime, u32::MAX, 0, ONE_LINE);
    tree.add_anchored(parent, FrameSpec::new(r, Box::new(l)), ANCHOR)
}

fn button(tree: &mut Tree, parent: FrameId, r: Rect, text: LabelText) -> FrameId {
    let b = Button::new(text, TextSource::Runtime, ButtonSkin::Standard);
    tree.add_anchored(parent, FrameSpec::new(r, Box::new(b)), ANCHOR)
}

/// An item button's width in a view `inner` wide: [`ITEM_W`], narrowed to
/// leave [`COUNTS_W`] for the counts.
fn item_width(inner: Unit) -> Unit {
    ITEM_W.min(inner - COUNTS_W - GAP).max(0.0)
}

/// `n` rows of `h` each, a gap between.
fn rows_height(n: usize, h: Unit) -> Unit {
    #[allow(clippy::cast_precision_loss, reason = "a few thousand rows at most")]
    let n = n as Unit;
    (n * (h + GAP) - GAP).max(0.0)
}

/// Row `i`'s top.
fn row_y(i: usize, h: Unit) -> Unit {
    #[allow(clippy::cast_precision_loss, reason = "a few thousand rows at most")]
    let i = i as Unit;
    i * (h + GAP)
}

/// Sets a label's text and colour.
fn set_label(tree: &mut Tree, id: FrameId, key: StringKey, colour: Option<[u8; 4]>) {
    if let Some(l) = tree.control_mut::<Label>(id) {
        l.set_key(key);
        l.set_colour(colour);
    }
}

/// Fits a view to `content` high.
fn fit(tree: &mut Tree, view: FrameId, content: Unit) {
    let rect = tree.rect(view);
    if let Some(v) = tree.control_mut::<ScrollView>(view) {
        v.set_content_height(content);
        if let Some(r) = rect {
            v.fit(r);
        }
    }
}

impl MarketWindow {
    /// Opens it with its `texts`: All, Most Recent and All picked.
    #[allow(clippy::too_many_lines, reason = "one window, control by control")]
    pub fn open(tree: &mut Tree, texts: &MarketTexts<'_>) -> Self {
        let bh = button::native_height(tree.scale());
        let show_top = TOP_PAD + bh + GAP;
        let search_top = show_top + bh + GAP;
        let links_top = search_top + EDIT_H + GAP;
        let views_top = links_top + bh + GAP;
        let views_h = rows_height(ROWS, bh);
        let foot = super::toolbox::footer_room(tree);
        let content = [WIDTH, views_top + views_h + foot];
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(
            ORIGIN[0],
            ORIGIN[1],
            content[0] + left + right,
            content[1] + top_border + bottom,
        );
        let chrome = Window::new(
            RichText::from_text(texts.title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("market_window");
        // **OURS**: sized by its grips as
        // GWToolbox's `ImGui` window is; the two views share the
        // width and take the height (`relayout`).
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [
                MIN_W + left + right,
                views_top + rows_height(MIN_ROWS, bh) + foot + top_border + bottom,
            ],
            "QolMarket",
        );
        let status = label(tree, window, Rect::new(0.0, TOP_PAD, STATUS_W, bh));
        let refresh = button(
            tree,
            window,
            Rect::new(STATUS_W + GAP, TOP_PAD, BUTTON_W, bh),
            LabelText::Authored(RichText::from_text(texts.refresh)),
        );
        let my_shop = button(
            tree,
            window,
            Rect::new(STATUS_W + GAP + BUTTON_W + GAP, TOP_PAD, BUTTON_W, bh),
            LabelText::Authored(RichText::from_text(texts.my_shop)),
        );
        let _show = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, show_top, SHOW_W, bh),
                Box::new(Label::new(
                    LabelText::Authored(RichText::from_text(texts.show)),
                    TextSource::Runtime,
                    u32::MAX,
                    0,
                    ONE_LINE,
                )),
            ),
            ANCHOR,
        );
        let mut filters = [window; 3];
        for (i, (slot, text)) in filters.iter_mut().zip(texts.filters).enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "three boxes")]
            let x = SHOW_W + GAP + i as Unit * (FILTER_W + GAP);
            *slot = tree.add_anchored(
                window,
                FrameSpec::new(
                    Rect::new(x, show_top, FILTER_W, bh),
                    Box::new(CheckBox::new(
                        LabelText::Authored(RichText::from_text(text)),
                        TextSource::Runtime,
                        i == 0,
                    )),
                ),
                ANCHOR,
            );
        }
        let mut combo = |x: Unit, items: &[&str]| {
            tree.add_anchored(
                window,
                FrameSpec::new(
                    Rect::new(x, show_top, COMBO_W, bh),
                    Box::new(DropList::new(
                        items
                            .iter()
                            .map(|t| LabelText::Authored(RichText::from_text(t)))
                            .collect(),
                        TextSource::Runtime,
                        0,
                    )),
                ),
                ANCHOR,
            )
        };
        let sort = combo(VIEW_W + GAP, &texts.sorts);
        let currency = combo(VIEW_W + GAP + COMBO_W + GAP, &texts.currencies);
        let mut edit_box = EditBox::new();
        edit_box.set_max_char_count(MAX_QUERY_UNITS);
        let edit = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, search_top, VIEW_W, EDIT_H),
                Box::new(edit_box),
            ),
            ANCHOR,
        );
        let heading = label(
            tree,
            window,
            Rect::new(VIEW_W + GAP, search_top, VIEW_W, EDIT_H),
        );
        let links = texts.links.map(|text| {
            let id = button(
                tree,
                window,
                Rect::new(VIEW_W + GAP, links_top, COMBO_W, bh),
                LabelText::Authored(RichText::from_text(text)),
            );
            tree.set_visible(id, false);
            id
        });
        let mut view = |x: Unit| {
            let v = tree.add_anchored(
                window,
                FrameSpec::new(
                    Rect::new(x, views_top, VIEW_W, views_h),
                    Box::new(ScrollView::new(0.0)),
                ),
                ANCHOR,
            );
            tree.set_wheel_catch(v, true);
            v
        };
        let items_view = view(0.0);
        let orders_view = view(VIEW_W + GAP);
        let footer = super::toolbox::footer(tree, window, texts.footer);
        let mut out = Self {
            window,
            status,
            refresh,
            my_shop,
            edit,
            filters,
            sort,
            currency,
            heading,
            links,
            footer,
            items_view,
            orders_view,
            row_h: bh,
            whisper_label: texts.whisper.to_owned(),
            items: Vec::new(),
            orders: Vec::new(),
            items_shown: 0,
            orders_shown: 0,
        };
        for _ in 0..ROWS {
            out.add_item_row(tree);
        }
        super::toolbox::place(tree, window, super::toolbox::key::MARKET);
        out.relayout(tree);
        out
    }

    /// The listings view's inner width (its bar kept clear).
    const fn inner_w() -> Unit {
        VIEW_W - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP
    }

    /// The search box, the heading and the two views share the
    /// window's width, the views take its height, and each row its view's
    /// width. The host calls it every frame.
    pub fn relayout(&self, tree: &mut Tree) {
        use super::toolbox::put;
        let Some(c) = super::toolbox::client(tree, self.window, WINDOW_STYLE) else {
            return;
        };
        let bh = self.row_h;
        let show_top = TOP_PAD + bh + GAP;
        let search_top = show_top + bh + GAP;
        let links_top = search_top + EDIT_H + GAP;
        let views_top = links_top + bh + GAP;
        let half = ((c.w - GAP) * 0.5).max(0.0);
        let foot = super::toolbox::footer_room(tree);
        let views_h = (c.h - views_top - foot).max(0.0);
        put(
            tree,
            self.edit,
            Rect::new(c.x, c.y + search_top, half, EDIT_H),
        );
        let right = c.x + half + GAP;
        let combo_w = COMBO_W.min(((half - GAP) * 0.5).max(0.0));
        for (top, pair) in [
            (show_top, [self.sort, self.currency]),
            (links_top, self.links),
        ] {
            for (i, id) in pair.into_iter().enumerate() {
                #[allow(clippy::cast_precision_loss, reason = "two in a row")]
                let x = right + i as Unit * (combo_w + GAP);
                put(tree, id, Rect::new(x, c.y + top, combo_w, bh));
            }
        }
        put(
            tree,
            self.heading,
            Rect::new(right, c.y + search_top, half, EDIT_H),
        );
        put(
            tree,
            self.items_view,
            Rect::new(c.x, c.y + views_top, half, views_h),
        );
        put(
            tree,
            self.orders_view,
            Rect::new(right, c.y + views_top, half, views_h),
        );
        let inner = (half - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP).max(0.0);
        let item_w = item_width(inner);
        for &[name, counts] in &self.items {
            if let Some(r) = tree.rect(name) {
                put(tree, name, Rect::new(r.x, r.y, item_w, r.h));
            }
            if let Some(r) = tree.rect(counts) {
                let w = (inner - item_w - GAP).max(0.0);
                put(tree, counts, Rect::new(item_w + GAP, r.y, w, r.h));
            }
        }
        let text_w = (inner - BUTTON_W - GAP).max(0.0);
        for f in &self.orders {
            // The player beside "Whisper"; the offer line under both.
            for (id, w) in [(f.player, text_w), (f.line, inner)] {
                if let Some(r) = tree.rect(id) {
                    put(tree, id, Rect::new(r.x, r.y, w, r.h));
                }
            }
            if let Some(r) = tree.rect(f.whisper) {
                put(tree, f.whisper, Rect::new(text_w + GAP, r.y, r.w, r.h));
            }
        }
    }

    /// One more listing row, hidden.
    fn add_item_row(&mut self, tree: &mut Tree) {
        let (view, h) = (self.items_view, self.row_h);
        let y = row_y(self.items.len(), h);
        let name = button(
            tree,
            view,
            Rect::new(0.0, y, ITEM_W, h),
            LabelText::Client(TextSlot::new(StringKey::Id(0))),
        );
        let counts = label(
            tree,
            view,
            Rect::new(ITEM_W + GAP, y, Self::inner_w() - ITEM_W - GAP, h),
        );
        for id in [name, counts] {
            tree.set_visible(id, false);
        }
        self.items.push([name, counts]);
    }

    /// An order row's height: two lines.
    fn order_h(&self) -> Unit {
        2.0 * self.row_h + GAP
    }

    /// One more order row, hidden.
    fn add_order_row(&mut self, tree: &mut Tree) {
        let (view, h, oh) = (self.orders_view, self.row_h, self.order_h());
        let y = row_y(self.orders.len(), oh);
        let text_w = Self::inner_w() - BUTTON_W - GAP;
        let player = label(tree, view, Rect::new(0.0, y, text_w, h));
        let line = label(tree, view, Rect::new(0.0, y + h + GAP, text_w, h));
        let whisper = button(
            tree,
            view,
            Rect::new(text_w + GAP, y, BUTTON_W, h),
            LabelText::Authored(RichText::from_text(&self.whisper_label)),
        );
        for id in [player, line, whisper] {
            tree.set_visible(id, false);
        }
        self.orders.push(OrderFrames {
            player,
            line,
            whisper,
        });
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// The status line ("Connected" green, "Connecting..." yellow,
    /// "Disconnected" red).
    pub fn set_status(&self, tree: &mut Tree, text: StringKey, colour: [u8; 4]) {
        set_label(tree, self.status, text, Some(colour));
    }

    /// The orders' heading; `colour` none for the style's.
    pub fn set_heading(&self, tree: &mut Tree, text: StringKey, colour: Option<[u8; 4]>) {
        set_label(tree, self.heading, text, colour);
    }

    /// Shows the site and wiki buttons (an item is viewed) or hides them.
    pub fn show_links(&self, tree: &mut Tree, shown: bool) {
        for id in self.links {
            tree.set_visible(id, shown);
        }
    }

    /// Shows the listings `rows`, every one (more scroll); the rest hide.
    pub fn set_items(&mut self, tree: &mut Tree, rows: &[MarketItemView]) {
        while self.items.len() < rows.len() {
            self.add_item_row(tree);
        }
        self.items_shown = rows.len();
        self.relayout(tree);
        fit(tree, self.items_view, rows_height(rows.len(), self.row_h));
        for (i, &[name, counts]) in self.items.iter().enumerate() {
            let row = rows.get(i);
            tree.set_visible(name, row.is_some());
            tree.set_visible(counts, row.is_some());
            let Some(row) = row else {
                continue;
            };
            if let Some(b) = tree.control_mut::<Button>(name) {
                b.set_label_key(row.name);
            }
            set_label(tree, counts, row.counts, row.selected.then_some(SELECTED));
        }
    }

    /// Shows the order `rows` (a header has no button); the rest hide.
    pub fn set_orders(&mut self, tree: &mut Tree, rows: &[OrderRowView]) {
        while self.orders.len() < rows.len() {
            self.add_order_row(tree);
        }
        self.orders_shown = rows.len();
        self.relayout(tree);
        fit(
            tree,
            self.orders_view,
            rows_height(rows.len(), self.order_h()),
        );
        for (i, f) in self.orders.iter().enumerate() {
            let row = rows.get(i).copied();
            match row {
                None => {
                    for id in [f.player, f.line, f.whisper] {
                        tree.set_visible(id, false);
                    }
                }
                Some(OrderRowView::Header { text, colour }) => {
                    tree.set_visible(f.player, true);
                    tree.set_visible(f.line, false);
                    tree.set_visible(f.whisper, false);
                    set_label(tree, f.player, text, Some(colour));
                }
                Some(OrderRowView::Order { player, line }) => {
                    for id in [f.player, f.line, f.whisper] {
                        tree.set_visible(id, true);
                    }
                    set_label(tree, f.player, player, None);
                    set_label(tree, f.line, line, None);
                }
            }
        }
    }

    /// How many listing and order rows show.
    #[must_use]
    pub const fn shown(&self) -> (usize, usize) {
        (self.items_shown, self.orders_shown)
    }

    /// Listing row `i`'s frames (the name button, the counts).
    #[must_use]
    pub fn item_row(&self, i: usize) -> Option<[FrameId; 2]> {
        self.items.get(i).copied()
    }

    /// Order row `i`'s frames (player, line, whisper button).
    #[must_use]
    pub fn order_row(&self, i: usize) -> Option<[FrameId; 3]> {
        self.orders.get(i).map(|f| [f.player, f.line, f.whisper])
    }

    /// The search box's text.
    pub fn query(&self, tree: &mut Tree) -> Vec<u16> {
        tree.control_mut::<EditBox>(self.edit)
            .map_or_default(|e| e.typed_units().to_vec())
    }

    /// Sets the search box's text (as typed).
    pub fn set_query(&self, tree: &mut Tree, units: &[u16]) {
        if let Some(e) = tree.control_mut::<EditBox>(self.edit) {
            let _ = e.set_text(units);
        }
    }

    /// Shows the picked filter, sort and currency (one filter box checked).
    pub fn set_modes(&self, tree: &mut Tree, filter: usize, sort: usize, currency: usize) {
        for (i, &id) in self.filters.iter().enumerate() {
            if let Some(c) = tree.control_mut::<CheckBox>(id) {
                c.set_checked(i == filter);
            }
        }
        for (id, i) in [(self.sort, sort), (self.currency, currency)] {
            if let Some(d) = tree.control_mut::<DropList>(id) {
                d.set_selected(i);
            }
        }
    }

    /// A tree notify: a control of the window clicked. `None` when the
    /// notify is not the window's, or only opened / closed a drop list.
    pub fn on_notify(&self, tree: &mut Tree, notify: Notify) -> Option<MarketWindowAction> {
        // `RadioButton`: the clicked box checked, the others not.
        if let Notify::CheckedOn(id) | Notify::CheckedOff(id) = notify
            && let Some(i) = self.filters.iter().position(|&f| f == id)
        {
            for (k, &f) in self.filters.iter().enumerate() {
                if let Some(c) = tree.control_mut::<CheckBox>(f) {
                    c.set_checked(k == i);
                }
            }
            return Some(MarketWindowAction::Filter(i));
        }
        if let Notify::Activated(id) | Notify::Selected { id, .. } = notify {
            for list in [self.sort, self.currency] {
                let owns = id == list
                    || tree
                        .control_mut::<DropListPopup>(id)
                        .is_some_and(|p| p.owner() == list);
                if !owns {
                    continue;
                }
                let Some(Notify::Activated(owner)) = drop_list::route(tree, notify) else {
                    return None;
                };
                let row = tree.control_mut::<DropList>(owner).map(|d| d.selected())?;
                return Some(if owner == self.sort {
                    MarketWindowAction::Sort(row)
                } else {
                    MarketWindowAction::Currency(row)
                });
            }
        }
        let Notify::Activated(id) = notify else {
            return None;
        };
        if id == self.refresh {
            return Some(MarketWindowAction::Refresh);
        }
        if id == self.my_shop {
            return Some(MarketWindowAction::MyShop);
        }
        if id == self.footer {
            return Some(MarketWindowAction::Site);
        }
        if id == self.links[0] {
            return Some(MarketWindowAction::ItemSite);
        }
        if id == self.links[1] {
            return Some(MarketWindowAction::ItemWiki);
        }
        if let Some(i) = self
            .items
            .get(..self.items_shown)
            .unwrap_or_default()
            .iter()
            .position(|&[name, _]| name == id)
        {
            return Some(MarketWindowAction::Select(i));
        }
        self.orders
            .get(..self.orders_shown)
            .unwrap_or_default()
            .iter()
            .position(|f| f.whisper == id)
            .map(MarketWindowAction::Whisper)
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod resize_tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::*;

    const TEXTS: MarketTexts<'static> = MarketTexts {
        title: "GWMarket",
        refresh: "Refresh",
        my_shop: "My Shop",
        whisper: "Whisper",
        show: "Show:",
        filters: ["All", "WTS", "WTB"],
        sorts: ["Most Recent", "Currency"],
        currencies: ["All", "Plat", "Ecto", "Zkeys", "Arms"],
        links: ["GWMarket.net", "Guild Wars Wiki"],
        footer: "Powered by site",
    };

    /// The site and wiki buttons are hidden until an item is viewed, stand
    /// side by side between the heading and the orders, and each reports its
    /// own link; the footer stands under both views. Catches a button over the
    /// heading or the rows, and the two links swapped.
    #[test]
    fn the_item_s_links_and_the_footer_report_theirs() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let w = MarketWindow::open(&mut t, &TEXTS);
        let [site, wiki] = w.links;
        assert!(!t.visible(site) && !t.visible(wiki));
        w.show_links(&mut t, true);
        assert!(t.visible(site) && t.visible(wiki));
        let [head, s, k, orders, items, foot] =
            [w.heading, site, wiki, w.orders_view, w.items_view, w.footer]
                .map(|id| t.rect(id).unwrap());
        assert!(s.y >= head.bottom() && s.bottom() <= orders.y, "{s:?}");
        assert!(k.x >= s.right() && k.right() <= orders.right(), "{k:?}");
        assert!(foot.y >= orders.bottom() && foot.y >= items.bottom());
        let mut on = |id| w.on_notify(&mut t, Notify::Activated(id));
        assert_eq!(on(site), Some(MarketWindowAction::ItemSite));
        assert_eq!(on(wiki), Some(MarketWindowAction::ItemWiki));
        assert_eq!(on(w.footer), Some(MarketWindowAction::Site));
    }

    /// The filter boxes are one radio group: a click checks the clicked
    /// one, even when it was checked, and unchecks the others; the drop
    /// lists sit on the filter's row, right of the middle. Fails without the
    /// re-check in `on_notify`.
    #[test]
    #[allow(
        clippy::many_single_char_names,
        clippy::float_cmp,
        reason = "test fixtures; rows placed on exact units"
    )]
    fn the_filter_is_one_radio_group_and_the_lists_sit_right() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let w = MarketWindow::open(&mut t, &TEXTS);
        w.relayout(&mut t);
        let checked = |t: &mut Tree| {
            w.filters
                .map(|f| t.control_mut::<CheckBox>(f).is_some_and(|c| c.checked()))
        };
        assert_eq!(checked(&mut t), [true, false, false]);
        let wts = w.filters[1];
        assert_eq!(
            w.on_notify(&mut t, Notify::CheckedOn(wts)),
            Some(MarketWindowAction::Filter(1))
        );
        assert_eq!(checked(&mut t), [false, true, false]);
        assert_eq!(
            w.on_notify(&mut t, Notify::CheckedOff(wts)),
            Some(MarketWindowAction::Filter(1))
        );
        assert_eq!(checked(&mut t), [false, true, false], "stays checked");
        assert_eq!(
            w.on_notify(&mut t, Notify::Activated(w.my_shop)),
            Some(MarketWindowAction::MyShop)
        );
        w.set_modes(&mut t, 2, 1, 3);
        assert_eq!(checked(&mut t), [false, false, true]);
        let sel = |t: &mut Tree, id| t.control_mut::<DropList>(id).map(|d| d.selected());
        assert_eq!(sel(&mut t, w.sort), Some(1));
        assert_eq!(sel(&mut t, w.currency), Some(3));
        let [s, c, f, orders] =
            [w.sort, w.currency, w.filters[2], w.orders_view].map(|id| t.rect(id).unwrap());
        assert!(
            (s.x - orders.x).abs() < 1e-3 && s.y == f.y,
            "{s:?} {orders:?}"
        );
        assert!(
            c.x >= s.x + s.w && c.x + c.w <= orders.x + orders.w,
            "{c:?}"
        );
        assert!(f.x + f.w <= orders.x, "{f:?}");
    }

    /// Opened at every interface size on a 1280 × 800 screen it is on
    /// the screen whole, its least size too; an item button leaves its
    /// counts [`COUNTS_W`] and the offer line takes the row's width.
    /// A `MIN_W` of 724 fails at Large / Larger.
    #[test]
    fn it_fits_the_screen_at_every_interface_size() {
        use crate::game::{ScaleInputs, UiScale, UiScaleLevel};
        for level in UiScaleLevel::ALL {
            let mut t = crate::game::test_support::tree([1280, 800]);
            t.set_scale(UiScale::new(
                ScaleInputs::desktop(level),
                &crate::game::test_support::heights(),
                [1280, 800],
            ));
            let mut w = MarketWindow::open(&mut t, &TEXTS);
            let empty = StringKey::Id(0);
            w.set_orders(
                &mut t,
                &[OrderRowView::Order {
                    player: empty,
                    line: empty,
                }],
            );
            let r = t.rect(w.window).unwrap();
            let [sw, sh] = t.scale().screen;
            assert!(
                r.x >= -1e-3 && r.y >= -1e-3 && r.right() <= sw + 1e-3 && r.bottom() <= sh + 1e-3,
                "{level:?}: {r:?} on {sw} x {sh}"
            );
            let min = t.resize_min(w.window);
            assert!(
                min[0] <= sw + 1e-3 && min[1] <= sh + 1e-3,
                "{level:?}: {min:?}"
            );
            let [name, counts] = w.item_row(0).unwrap().map(|id| t.rect(id).unwrap());
            assert!(counts.w >= COUNTS_W - 1e-3, "{level:?}: {counts:?}");
            assert!((counts.x - name.right() - GAP).abs() < 1e-3, "{level:?}");
            let [player, line, _] = w.order_row(0).unwrap().map(|id| t.rect(id).unwrap());
            assert!(line.w > player.w + BUTTON_W, "{level:?}: {line:?}");
        }
    }

    /// The grip sizes it; the two views share the new width and
    /// take the height lost, and a row's counts its view's width. Fails with
    /// `resizable: [false, false]` or without `relayout`.
    #[test]
    fn its_grip_sizes_it_and_the_views_follow() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let w = MarketWindow::open(&mut t, &TEXTS);
        let [items, orders] = [w.items_view, w.orders_view].map(|v| t.rect(v).unwrap());
        let counts = t.rect(w.item_row(0).unwrap()[1]).unwrap();
        let [before, after] = crate::game::toolbox::drag_grip(&mut t, w.window, [100.0, -40.0]);
        assert!((after.w - before.w - 100.0).abs() < 1e-3, "{after:?}");
        w.relayout(&mut t);
        let [items2, orders2] = [w.items_view, w.orders_view].map(|v| t.rect(v).unwrap());
        assert!((items2.w - items.w - 50.0).abs() < 1e-3, "{items2:?}");
        assert!((items2.h - items.h + 40.0).abs() < 1e-3, "{items2:?}");
        assert!((orders2.x - orders.x - 50.0).abs() < 1e-3, "{orders2:?}");
        let counts2 = t.rect(w.item_row(0).unwrap()[1]).unwrap();
        assert!((counts2.w - counts.w - 50.0).abs() < 1e-3, "{counts2:?}");
    }
}
