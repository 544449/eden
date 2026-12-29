//! GWToolbox's GWMarket window in the world
//! (`eden_ui::game::market_window`). It is shown by `EdenMarketWindow` (off:
//! GWToolbox's windows start hidden). While it is shown the market's
//! Socket.IO session to `gwmarket.net` stays connected (GWToolbox's
//! `ShouldConnect`: `visible && !collapsed`); hidden, the socket drops.
//!
//! - **Listings**: the available items, sorted by name, filtered by the
//!   "Show:" choice (WTS: with a sell order, WTB: with a buy order;
//!   `filter_mode`, 932–933) and by the search box as typed (`DrawItemList`,
//!   case-insensitive substring); a click views that item's orders
//!   (`SendGetItemOrders`).
//! - **Orders**: the viewed item's valid sell orders, then its buy orders,
//!   most recent first (`OrderSortMode::MostRecent`, the default) or by
//!   currency then price each (`Currency`, 1082–1087), only the picked
//!   currency's (`order_view_currency`, 1101), each with the player,
//!   "Wants to sell n for p (x each)" and "Whisper". The three choices
//!   last the session (GWToolbox's statics), unsaved.
//! - **Whisper** opens a whisper to that player (`kOpenWhisper`), puts
//!   GWToolbox's line in the message edit (`kAppendMessageToChat`, Eden's
//!   `add_text`: "Hi, do you still have X for sale?" / "Hi, are you still
//!   looking for X?"; nothing is sent) and records the click
//!   (`Market::contact`).
//! - **The purchase report** (`OnSendChatMessage`
//!   1582–1599): a whisper the player sends to that player within 60 s
//!   posts the item, the order type and the price to `gwmarket.net`, only
//!   with `EdenMarketPurchaseReport` on (GWToolbox's
//!   `send_anonymous_gameplay_info`; on by default, as there).
//!
//! The players' names and offers are personal data: never logged.

use eden_feeds::wire_release::release_all;
use std::time::Instant;

use eden_client::eden_text::{EdenText, template};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::party_search::literal_text;
use eden_client::quest_path::qol::page_url;
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle};
use eden_client::web_feeds::market::{
    AvailableItem, Currency, MARKET_NAME, MARKET_SITE, Market, MarketItem, MarketPrefs, OrderType,
    item_site,
};
use eden_ui::game::market_window::{
    GREEN, GREY, MarketItemView, MarketTexts, MarketWindow, MarketWindowAction, ORANGE,
    OrderRowView, RED, YELLOW,
};
use eden_ui::game::{Notify, Tree};

use super::super::WorldUi;

/// The window, its texts and the clicks since the last frame.
#[derive(Debug, Default)]
pub struct MarketWindowHost {
    /// The window and the language it was built in.
    window: Option<(MarketWindow, Language)>,
    /// The rows' texts, released when they are built again.
    handles: Vec<WireHandle>,
    /// The listings the rows show, in row order.
    items: Vec<AvailableItem>,
    /// The orders the rows show (`None`: a header row).
    orders: Vec<Option<MarketItem>>,
    /// What the rows were built from (status, query, viewed item, the
    /// listings' and orders' counts): unchanged, nothing is rebuilt.
    built: Option<Built>,
    /// Clicks since the last frame.
    actions: Vec<MarketWindowAction>,
    /// The state used while no driver is installed (offline, shots).
    pub(super) local: Market,
    /// The picked filter (0 All, 1 WTS, 2 WTB), sort (0 Most Recent,
    /// 1 Currency) and currency (0 All, then `Currency::from_wire(i - 1)`).
    modes: [usize; 3],
    /// The shot page shows the window with invented rows, its switch off.
    pub shot: bool,
    /// Until when chat texts naming the shop's auth player are hidden.
    pub(super) auth_echo_until: Option<Instant>,
    /// My Shop and the item window.
    pub shop: super::market_shop_window::MarketShopHost,
    /// An item menu's "Search on GWMarket": the name to put in the search box
    /// and view the orders of (`SearchItem`).
    search: Option<String>,
    /// The link buttons clicked since the last frame.
    links: Vec<MarketLink>,
}

/// A link button's address.
#[derive(Debug, PartialEq, Eq)]
enum MarketLink {
    /// On the market's website.
    Site(String),
    /// On the wiki.
    Wiki(String),
}

/// The shot page.
pub const SHOT_PAGE: &str = "hud_market_window";

impl MarketWindowHost {
    /// The shot page asks for the window: WTS, sorted by currency.
    pub fn open_shot(&mut self) {
        self.shot = true;
        self.modes = [1, 1, 0];
    }

    /// Whether the window is open (a shot page's end still runs the frame
    /// that closes it).
    pub const fn is_open(&self) -> bool {
        self.window.is_some()
    }
}

/// The shot page's market: invented items and orders, no player's.
fn shot_market() -> Market {
    let item = |name: &str, sell_orders, buy_orders| AvailableItem {
        name: name.to_owned(),
        sell_orders,
        buy_orders,
    };
    let order = |player: &str, order_type, quantity, currency, price, last_refresh| MarketItem {
        name: "Glob of Ectoplasm".to_owned(),
        player: player.to_owned(),
        description: String::new(),
        order_type,
        quantity,
        prices: vec![eden_client::web_feeds::market::Price {
            currency,
            quantity: 1.0,
            price,
        }],
        last_refresh,
        weapon: None,
    };
    let mut m = Market::new();
    m.available = vec![
        item("Armbrace of Truth", 0, 3),
        item("Glob of Ectoplasm", 4, 2),
        item("Obsidian Shard", 2, 1),
        item("Zaishen Key", 1, 0),
    ];
    "Glob of Ectoplasm".clone_into(&mut m.current_item);
    m.current_orders = vec![
        order("Seller Ecto", OrderType::Sell, 10, Currency::Zkeys, 3.0, 9),
        order(
            "Seller Cheap",
            OrderType::Sell,
            25,
            Currency::Platinum,
            100.0,
            5,
        ),
        order(
            "Seller Dear",
            OrderType::Sell,
            5,
            Currency::Platinum,
            30.0,
            7,
        ),
        order(
            "Buyer Bulk",
            OrderType::Buy,
            50,
            Currency::Platinum,
            175.0,
            8,
        ),
    ];
    m
}

/// The inputs of the last build.
#[derive(Clone, Debug, PartialEq)]
struct Built {
    status: Status,
    query: Vec<u16>,
    current: String,
    available: Vec<AvailableItem>,
    orders: Vec<MarketItem>,
    modes: [usize; 3],
}

/// The connection status line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Connected,
    Connecting,
    Disconnected,
}

/// What a frame did with the clicks: the players to whisper, each with the
/// line to put in the message edit.
type Whispers = Vec<(Vec<u16>, Vec<u16>)>;

impl MarketWindowHost {
    /// A notify on the window; `true` when taken.
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        if self.shop.on_notify(tree, notify) {
            return true;
        }
        let Some(action) = self
            .window
            .as_ref()
            .and_then(|(w, _)| w.on_notify(tree, notify))
        else {
            return false;
        };
        self.actions.push(action);
        true
    }

    fn close(&mut self, tree: &mut Tree, service: &mut StringService) {
        if let Some((w, _)) = self.window.take() {
            w.close(tree);
        }
        release_all(service, self.handles.drain(..));
        self.items.clear();
        self.orders.clear();
        self.built = None;
        self.actions.clear();
    }

    /// The clicks since the last frame against `state`, then the rows built
    /// again when anything they show changed. Returns the whispers to open.
    #[allow(clippy::too_many_lines, reason = "one window sync, row by row")]
    fn sync(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        state: &mut Market,
        status: Status,
        now: Instant,
    ) -> Whispers {
        let mut whispers = Vec::new();
        for action in std::mem::take(&mut self.actions) {
            match action {
                MarketWindowAction::Refresh => state.refresh(),
                MarketWindowAction::MyShop => {
                    // `show_my_shop_window = true`; the shop starts.
                    state.open_shop();
                    self.shop.show();
                }
                MarketWindowAction::Select(i) => {
                    if let Some(item) = self.items.get(i) {
                        state.search(&item.name);
                    }
                }
                MarketWindowAction::Whisper(i) => {
                    if let Some(Some(order)) = self.orders.get(i) {
                        let player = state.contact(order, now);
                        whispers.push((
                            player.encode_utf16().collect(),
                            Market::whisper_line(order).encode_utf16().collect(),
                        ));
                    }
                }
                MarketWindowAction::Filter(i) => self.modes[0] = i,
                MarketWindowAction::Sort(i) => self.modes[1] = i,
                MarketWindowAction::Currency(i) => self.modes[2] = i,
                MarketWindowAction::Site => {
                    self.links.push(MarketLink::Site(MARKET_SITE.to_owned()));
                }
                MarketWindowAction::ItemSite => {
                    let url = item_site(&state.current_item);
                    self.links.push(MarketLink::Site(url));
                }
                MarketWindowAction::ItemWiki => {
                    let url = page_url(&state.current_item);
                    self.links.push(MarketLink::Wiki(url));
                }
            }
        }
        let Some((window, language)) = self.window.as_mut() else {
            return whispers;
        };
        let language = *language;
        let built = Built {
            status,
            query: window.query(tree),
            current: state.current_item.clone(),
            available: state.available.clone(),
            orders: state.current_orders.clone(),
            modes: self.modes,
        };
        if self.built.as_ref() == Some(&built) {
            return whispers;
        }
        release_all(service, self.handles.drain(..));
        let word = |t: EdenText| template(t, language);
        let handles = &mut self.handles;
        let mut submit = |text: &str| {
            literal_text(text).map_or(StringKey::Id(0), |w| {
                let h = service.submit_wire(w);
                handles.push(h);
                StringKey::Wire(h)
            })
        };
        let (status_text, status_colour) = match status {
            Status::Connected => (EdenText::MarketConnected, GREEN),
            Status::Connecting => (EdenText::MarketConnecting, YELLOW),
            Status::Disconnected => (EdenText::MarketDisconnected, RED),
        };
        window.set_status(tree, submit(word(status_text)), status_colour);
        // `DrawItemList`: sorted by name, filtered by "Show:" and the box.
        let query = String::from_utf16_lossy(&built.query).to_lowercase();
        let [filter, sort, currency] = built.modes;
        let mut items: Vec<AvailableItem> = built
            .available
            .iter()
            .filter(|i| !(filter == 1 && i.sell_orders == 0))
            .filter(|i| !(filter == 2 && i.buy_orders == 0))
            .filter(|i| query.is_empty() || i.name.to_lowercase().contains(&query))
            .cloned()
            .collect();
        items.sort_by(|a, b| a.name.cmp(&b.name));
        let item_rows: Vec<MarketItemView> = items
            .iter()
            .map(|i| MarketItemView {
                name: submit(&i.name),
                counts: submit(&counts(word, i)),
                selected: i.name == built.current,
            })
            .collect();
        window.set_items(tree, &item_rows);
        // `DrawItemDetails`.
        let mut orders: Vec<Option<MarketItem>> = Vec::new();
        let mut order_rows: Vec<OrderRowView> = Vec::new();
        window.show_links(tree, !built.current.is_empty());
        if built.current.is_empty() {
            window.set_heading(tree, submit(word(EdenText::MarketSelectItem)), Some(GREY));
        } else {
            let heading = word(EdenText::MarketItem).replace("%str1%", &built.current);
            window.set_heading(tree, submit(&heading), None);
            let mut sorted: Vec<&MarketItem> = built
                .orders
                .iter()
                .filter(|o| o.is_valid() && shows_currency(o, currency))
                .collect();
            if sort == 1 {
                sorted.sort_by(|a, b| {
                    first_currency(a)
                        .cmp(&first_currency(b))
                        .then(a.price_per().total_cmp(&b.price_per()))
                });
            } else {
                sorted.sort_by_key(|a| std::cmp::Reverse(a.last_refresh));
            }
            for (kind, header, colour, wants) in [
                (
                    OrderType::Sell,
                    EdenText::MarketSellOrders,
                    GREEN,
                    EdenText::MarketWantsToSell,
                ),
                (
                    OrderType::Buy,
                    EdenText::MarketBuyOrders,
                    ORANGE,
                    EdenText::MarketWantsToBuy,
                ),
            ] {
                order_rows.push(OrderRowView::Header {
                    text: submit(word(header)),
                    colour,
                });
                orders.push(None);
                for order in sorted.iter().filter(|o| o.order_type == kind) {
                    order_rows.push(OrderRowView::Order {
                        player: submit(&order.player),
                        line: submit(&offer_line(word, word(wants), order)),
                    });
                    orders.push(Some((*order).clone()));
                }
            }
        }
        window.set_orders(tree, &order_rows);
        self.items = items;
        self.orders = orders;
        self.built = Some(built);
        whispers
    }
}

/// `DrawItemList`'s counts: both, sellers only or buyers only.
fn counts<'a>(word: impl Fn(EdenText) -> &'a str, item: &AvailableItem) -> String {
    let (s, b) = (item.sell_orders, item.buy_orders);
    match (s > 0, b > 0) {
        (true, true) => word(EdenText::MarketSellersBuyers)
            .replace("%num1%", &s.to_string())
            .replace("%num2%", &b.to_string()),
        (true, false) => word(EdenText::MarketSellers).replace("%num1%", &s.to_string()),
        (false, true) => word(EdenText::MarketBuyers).replace("%num1%", &b.to_string()),
        (false, false) => String::new(),
    }
}

/// An order's first price's currency number (`currency()`).
pub(super) fn first_currency(o: &MarketItem) -> u32 {
    o.prices.first().map_or(u32::MAX, |p| p.currency.wire())
}

/// `DrawOrder`'s currency check (1101): all with 0, else the order's
/// first price in currency `pick - 1`.
fn shows_currency(o: &MarketItem, pick: usize) -> bool {
    pick == 0 || usize::try_from(first_currency(o)).is_ok_and(|c| c.saturating_add(1) == pick)
}

/// `GetPriceTypeString` (65–79), as the shop's own currency list names them.
pub(super) const fn currency_name(c: Currency) -> EdenText {
    match c {
        Currency::Platinum => EdenText::MarketShopPlatinum,
        Currency::Ecto => EdenText::MarketShopEcto,
        Currency::Zkeys => EdenText::MarketShopZkeys,
        Currency::Arms => EdenText::MarketShopArms,
        Currency::Other(_) => EdenText::DropTypeUnknown,
    }
}

/// A price as GWToolbox prints it: whole, else `decimals` places.
fn amount(v: f32, decimals: usize) -> String {
    if v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.decimals$}")
    }
}

/// An order's offer line (`DrawOrder`, 1120–1140): the quantity, the first
/// price (`%.0f` whole, else `%.2f`) and the price each (`%.0f` / `%.1f`).
/// `word`: the texts of the shown language.
pub(super) fn offer_line<'a>(
    word: impl Fn(EdenText) -> &'a str,
    template: &str,
    order: &MarketItem,
) -> String {
    let Some(price) = order.prices.first() else {
        return String::new();
    };
    let cur = word(currency_name(price.currency));
    template
        .replace("%num1%", &order.quantity.to_string())
        .replace("%str1%", &format!("{} {cur}", amount(price.price, 2)))
        .replace("%str2%", &format!("{} {cur}", amount(order.price_per(), 1)))
}

impl WorldUi {
    /// One frame of the GWMarket window: opened or closed by its switch
    /// (its close box clears it), the market's session kept while shown,
    /// the clicks applied and the rows kept in step with the market.
    pub fn market_window_frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        // `GWMarketWindow::SearchItem` (1740-1754): the window shown, the
        // name in the search box, its orders asked for (on connect if not
        // ready).
        if let Some(name) = self.inventory_host.take_market_searches().pop() {
            self.options
                .set_pref(PrefId::Eden(EdenPref::MarketWindow), 1);
            self.hud.market_window.search = Some(name);
        }
        self.market_window_rows(tree, service);
        for link in std::mem::take(&mut self.hud.market_window.links) {
            match link {
                MarketLink::Site(url) => self.web.open_link(url),
                MarketLink::Wiki(url) => self.web.open_wiki(url),
            }
        }
        self.market_shop_frame(tree, service);
        self.market_shop_sends(Instant::now());
    }

    #[allow(clippy::too_many_lines, reason = "the window's rows in order")]
    fn market_window_rows(&mut self, tree: &mut Tree, service: &mut StringService) {
        let now = Instant::now();
        // The Options rows' auto-refresh and interval.
        let prefs = MarketPrefs::from_prefs(|p| self.options.prefs().get(PrefId::Eden(p)));
        let shown = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::MarketWindow))
            != 0
            || self.hud.market_window.shot;
        // `ShouldConnect`: My Shop shown keeps the session too.
        let shop_shown = self.hud.market_window.shop.shown();
        let window_host = &mut self.hud.market_window;
        if !shown {
            if window_host.window.is_some() {
                window_host.close(tree, service);
            }
            let _ = self
                .web_feeds
                .with_market(|d| d.frame(now, shop_shown, &prefs));
            return;
        }
        let language = service.language();
        if window_host
            .window
            .as_ref()
            .is_some_and(|&(_, l)| l != language)
        {
            window_host.close(tree, service);
        }
        if window_host.window.is_none() {
            let word = |t: EdenText| template(t, language);
            let all = word(EdenText::MarketAll);
            let window = MarketWindow::open(
                tree,
                &MarketTexts {
                    title: word(EdenText::MarketWindowTitle),
                    refresh: word(EdenText::MarketRefresh),
                    my_shop: word(EdenText::MarketMyShop),
                    whisper: word(EdenText::MarketWhisper),
                    show: word(EdenText::MarketShow),
                    filters: [all, word(EdenText::MarketWts), word(EdenText::MarketWtb)],
                    sorts: [
                        word(EdenText::MarketMostRecent),
                        word(EdenText::MarketSortCurrency),
                    ],
                    currencies: [
                        all,
                        word(currency_name(Currency::Platinum)),
                        word(currency_name(Currency::Ecto)),
                        word(currency_name(Currency::Zkeys)),
                        word(currency_name(Currency::Arms)),
                    ],
                    links: [MARKET_NAME, word(EdenText::GuildWarsWiki)],
                    footer: &word(EdenText::WebsiteFooter).replace("%str1%", MARKET_SITE),
                },
            );
            let [f, s, c] = window_host.modes;
            window.set_modes(tree, f, s, c);
            window_host.window = Some((window, language));
        }
        if let Some((w, _)) = window_host.window.as_ref() {
            w.relayout(tree);
        }
        if window_host
            .window
            .as_ref()
            .is_some_and(|(w, _)| w.take_closed(tree))
        {
            window_host.close(tree, service);
            self.options
                .set_pref(PrefId::Eden(EdenPref::MarketWindow), 0);
            let _ = self
                .web_feeds
                .with_market(|d| d.frame(now, shop_shown, &prefs));
            return;
        }
        let search = window_host.search.take();
        if let (Some(name), Some((w, _))) = (&search, window_host.window.as_ref()) {
            w.set_query(tree, &name.encode_utf16().collect::<Vec<_>>());
        }
        if window_host.shot {
            // The shot page: invented rows, no socket.
            let mut local = shot_market();
            let _ = window_host.sync(tree, service, &mut local, Status::Connected, now);
            return;
        }
        let whispers = self
            .web_feeds
            .with_market(|d| {
                if let Some(name) = &search {
                    d.state.search(name);
                }
                d.frame(now, true, &prefs);
                let status = if d.state.is_ready() {
                    Status::Connected
                } else if d.connected() {
                    Status::Connecting
                } else {
                    Status::Disconnected
                };
                window_host.sync(tree, service, &mut d.state, status, now)
            })
            .unwrap_or_else(|| {
                let mut local = std::mem::take(&mut window_host.local);
                if let Some(name) = &search {
                    local.search(name);
                }
                let w = window_host.sync(tree, service, &mut local, Status::Disconnected, now);
                window_host.local = local;
                w
            });
        // `SendUIMessage(kOpenWhisper, player)` then `kAppendMessageToChat`:
        // the chat's whisper and GWToolbox's line, unsent.
        for (player, line) in whispers {
            tracing::info!("market window: whisper opened (nothing sent)");
            self.chat.start_whisper(tree, &player);
            self.chat.add_text(tree, &line);
        }
    }

    /// The player sent a whisper to `recipient`
    /// (`OnSendChatMessage`): when it answers a "Whisper" click of the last
    /// 60 s, the purchase report goes up with `EdenMarketPurchaseReport` on.
    /// Returns whether a report went (offline: due, and dropped: nothing is
    /// installed to post it).
    pub fn market_whisper_sent(&mut self, recipient: &[u16]) -> bool {
        let on = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::MarketPurchaseReport))
            != 0;
        let name = String::from_utf16_lossy(recipient);
        let now = Instant::now();
        self.web_feeds
            .with_market(|d| d.whisper_sent(&name, now, on))
            .unwrap_or_else(|| {
                self.hud
                    .market_window
                    .local
                    .whisper_sent(&name, now, on)
                    .is_some()
            })
    }
}

#[cfg(test)]
mod tests {
    use eden_client::web_feeds::market::Price;

    use super::*;
    use crate::world_ui::test_support::plain_1280x800 as tree;

    /// Invented items and orders (no player's).
    fn order(player: &str, order_type: OrderType, last_refresh: u64) -> MarketItem {
        MarketItem {
            name: "Glob of Ectoplasm".to_owned(),
            player: player.to_owned(),
            description: String::new(),
            order_type,
            quantity: 4,
            prices: vec![Price {
                currency: Currency::Platinum,
                quantity: 1.0,
                price: 10.0,
            }],
            last_refresh,
            weapon: None,
        }
    }

    /// Off by default nothing opens; shown, the listings are sorted and
    /// filtered by the box, a click views the item, its sell then buy
    /// orders show (most recent first) with the offer line, and Whisper
    /// opens nothing but records the click; the close box clears the switch.
    #[test]
    #[allow(clippy::too_many_lines, reason = "one market session, step by step")]
    fn the_market_window_lists_views_and_whispers() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.market_window_frame(&mut tree, &mut service);
        assert!(ui.hud.market_window.window.is_none(), "off by default");
        ui.options.set_pref(PrefId::Eden(EdenPref::MarketWindow), 1);
        let local = &mut ui.hud.market_window.local;
        local.available = vec![
            AvailableItem {
                name: "Zaishen Key".to_owned(),
                sell_orders: 1,
                buy_orders: 0,
            },
            AvailableItem {
                name: "Glob of Ectoplasm".to_owned(),
                sell_orders: 2,
                buy_orders: 1,
            },
        ];
        ui.market_window_frame(&mut tree, &mut service);
        let names = |ui: &WorldUi| -> Vec<String> {
            ui.hud
                .market_window
                .items
                .iter()
                .map(|i| i.name.clone())
                .collect()
        };
        assert_eq!(
            names(&ui),
            ["Glob of Ectoplasm", "Zaishen Key"],
            "sorted by name"
        );
        assert_eq!(
            counts(
                |t| template(t, Language::ENGLISH),
                &ui.hud.market_window.items[0]
            ),
            "2  Sellers, 1 Buyers"
        );
        let (w, _) = ui.hud.market_window.window.as_ref().expect("open");
        let [glob, _] = w.item_row(0).expect("row 0");
        assert!(
            ui.hud
                .market_window
                .on_notify(&mut tree, Notify::Activated(glob))
        );
        let local = &mut ui.hud.market_window.local;
        local.current_orders = vec![
            order("Buyer Two", OrderType::Buy, 5),
            order("Seller Old", OrderType::Sell, 1),
            order("Seller New", OrderType::Sell, 9),
        ];
        ui.market_window_frame(&mut tree, &mut service);
        assert_eq!(ui.hud.market_window.local.current_item, "Glob of Ectoplasm");
        let players: Vec<Option<String>> = ui
            .hud
            .market_window
            .orders
            .iter()
            .map(|o| o.as_ref().map(|o| o.player.clone()))
            .collect();
        assert_eq!(
            players,
            [
                None,
                Some("Seller New".to_owned()),
                Some("Seller Old".to_owned()),
                None,
                Some("Buyer Two".to_owned()),
            ],
            "sell orders, most recent first, then buy orders"
        );
        assert_eq!(
            offer_line(
                |t| template(t, Language::ENGLISH),
                template(EdenText::MarketWantsToSell, Language::ENGLISH),
                &order("x", OrderType::Sell, 0)
            ),
            "Wants to sell 4 for 10 Platinum (2.5 Platinum each)"
        );
        let (w, _) = ui.hud.market_window.window.as_ref().expect("open");
        let [_, _, whisper] = w.order_row(1).expect("an order row");
        assert!(
            ui.hud
                .market_window
                .on_notify(&mut tree, Notify::Activated(whisper))
        );
        ui.market_window_frame(&mut tree, &mut service);
        assert!(
            ui.hud.market_window.local.take_outgoing().is_empty(),
            "offline: nothing emitted"
        );
        let (w, _) = ui.hud.market_window.window.as_ref().expect("open");
        // The viewed item's two pages and the footer's site.
        let [site, wiki] = w.links;
        assert!(
            tree.visible(site) && tree.visible(wiki),
            "an item is viewed"
        );
        for id in [site, wiki, w.footer] {
            let host = &mut ui.hud.market_window;
            assert!(host.on_notify(&mut tree, Notify::Activated(id)));
        }
        ui.market_window_frame(&mut tree, &mut service);
        assert_eq!(
            ui.web.take_link_urls(),
            [
                "https://gwmarket.net/item/Glob%20of%20Ectoplasm",
                "https://gwmarket.net"
            ]
        );
        assert_eq!(
            ui.web.take_wiki_urls(),
            ["https://wiki.guildwars.com/wiki/Glob_of_Ectoplasm"]
        );
        let (w, _) = ui.hud.market_window.window.as_ref().expect("open");
        w.set_query(&mut tree, &"zai".encode_utf16().collect::<Vec<u16>>());
        ui.market_window_frame(&mut tree, &mut service);
        assert_eq!(names(&ui), ["Zaishen Key"], "filtered by the box");
        ui.options.set_pref(PrefId::Eden(EdenPref::MarketWindow), 0);
        ui.market_window_frame(&mut tree, &mut service);
        assert!(
            ui.hud.market_window.window.is_none(),
            "closed with its switch"
        );
    }

    /// A whisper sent to the player of a "Whisper" click reports the
    /// purchase only with `EdenMarketPurchaseReport` on (on by default);
    /// another recipient reports nothing; the click's line is GWToolbox's.
    #[test]
    fn a_whisper_after_the_click_reports_only_with_its_switch() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.options.set_pref(PrefId::Eden(EdenPref::MarketWindow), 1);
        ui.hud.market_window.local.current_item = "Glob of Ectoplasm".to_owned();
        ui.hud.market_window.local.current_orders = vec![order("Seller One", OrderType::Sell, 3)];
        let mut click = |ui: &mut WorldUi, tree: &mut Tree| {
            ui.market_window_frame(tree, &mut service);
            let (w, _) = ui.hud.market_window.window.as_ref().expect("open");
            let [_, _, whisper] = w.order_row(1).expect("the order row");
            assert!(
                ui.hud
                    .market_window
                    .on_notify(tree, Notify::Activated(whisper))
            );
            ui.market_window_frame(tree, &mut service);
        };
        ui.options
            .set_pref(PrefId::Eden(EdenPref::MarketPurchaseReport), 0);
        click(&mut ui, &mut tree);
        let seller: Vec<u16> = "Seller One".encode_utf16().collect();
        assert!(!ui.market_whisper_sent(&seller), "off: nothing");
        click(&mut ui, &mut tree);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::MarketPurchaseReport), 1);
        assert!(!ui.market_whisper_sent(&"Someone Else".encode_utf16().collect::<Vec<u16>>()));
        assert!(ui.market_whisper_sent(&seller), "on: the report");
        assert!(!ui.market_whisper_sent(&seller), "once per click");
        assert_eq!(
            Market::whisper_line(&order("Seller One", OrderType::Sell, 3)),
            "Hi, do you still have Glob of Ectoplasm for sale?"
        );
        assert_eq!(
            Market::whisper_line(&order("Buyer Two", OrderType::Buy, 3)),
            "Hi, are you still looking for Glob of Ectoplasm?"
        );
    }

    /// "Show:" WTS keeps the items with a sell order, WTB those with a buy
    /// order; the Currency sort orders by currency then price each, and a
    /// currency pick shows only its orders. Fails without the `filter_mode`
    /// filter, the currency sort or the currency check.
    #[test]
    fn the_filter_sort_and_currency_pick_the_rows() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.options.set_pref(PrefId::Eden(EdenPref::MarketWindow), 1);
        let item = |name: &str, sell_orders, buy_orders| AvailableItem {
            name: name.to_owned(),
            sell_orders,
            buy_orders,
        };
        let local = &mut ui.hud.market_window.local;
        local.available = vec![
            item("Zaishen Key", 1, 0),
            item("Glob of Ectoplasm", 2, 1),
            item("Armbrace of Truth", 0, 3),
        ];
        let priced = |player: &str, currency, price, t| MarketItem {
            prices: vec![Price {
                currency,
                quantity: 1.0,
                price,
            }],
            ..order(player, OrderType::Sell, t)
        };
        local.current_item = "Glob of Ectoplasm".to_owned();
        local.current_orders = vec![
            priced("Ecto Seller", Currency::Ecto, 30.0, 9),
            priced("Cheap Seller", Currency::Platinum, 10.0, 5),
            priced("Dear Seller", Currency::Platinum, 40.0, 7),
        ];
        ui.market_window_frame(&mut tree, &mut service);
        let rows = |ui: &WorldUi| -> (Vec<String>, Vec<String>) {
            let host = &ui.hud.market_window;
            (
                host.items.iter().map(|i| i.name.clone()).collect(),
                host.orders
                    .iter()
                    .flatten()
                    .map(|o| o.player.clone())
                    .collect(),
            )
        };
        let (items, orders) = rows(&ui);
        assert_eq!(
            items,
            ["Armbrace of Truth", "Glob of Ectoplasm", "Zaishen Key"]
        );
        assert_eq!(orders, ["Ecto Seller", "Dear Seller", "Cheap Seller"]);
        let (w, _) = ui.hud.market_window.window.as_ref().expect("open");
        let [_, wts, wtb] = w.filters;
        assert!(
            ui.hud
                .market_window
                .on_notify(&mut tree, Notify::CheckedOn(wts))
        );
        ui.market_window_frame(&mut tree, &mut service);
        assert_eq!(rows(&ui).0, ["Glob of Ectoplasm", "Zaishen Key"], "WTS");
        assert!(
            ui.hud
                .market_window
                .on_notify(&mut tree, Notify::CheckedOn(wtb))
        );
        ui.market_window_frame(&mut tree, &mut service);
        assert_eq!(
            rows(&ui).0,
            ["Armbrace of Truth", "Glob of Ectoplasm"],
            "WTB"
        );
        let host = &mut ui.hud.market_window;
        host.actions.push(MarketWindowAction::Sort(1));
        ui.market_window_frame(&mut tree, &mut service);
        assert_eq!(
            rows(&ui).1,
            ["Cheap Seller", "Dear Seller", "Ecto Seller"],
            "by currency, then price each"
        );
        ui.hud
            .market_window
            .actions
            .push(MarketWindowAction::Currency(2));
        ui.market_window_frame(&mut tree, &mut service);
        assert_eq!(rows(&ui).1, ["Ecto Seller"], "Ecto only");
        ui.hud
            .market_window
            .actions
            .push(MarketWindowAction::Sort(0));
        ui.hud
            .market_window
            .actions
            .push(MarketWindowAction::Currency(1));
        ui.market_window_frame(&mut tree, &mut service);
        assert_eq!(
            rows(&ui).1,
            ["Dear Seller", "Cheap Seller"],
            "Platinum, most recent"
        );
    }
}
