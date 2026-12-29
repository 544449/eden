//! GWToolbox's Market browser (`Windows/GWMarketWindow.cpp`,
//! `upstream/dev` `e49e6ad6f`) against `gwmarket.net`. Sans-IO: the root
//! runs the Socket.IO session over `eden-web` and hands each event's JSON
//! array in. [`Market::take_outgoing`] gives the events to emit, as JSON
//! arrays the root frames.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`SOCKET_URL`] | `InitWebSocket` (896–899): `wss://gwmarket.net/socket.io/?EIO=4&transport=websocket`, reconnect cost 30 s / 60 s (55–56) |
//! | [`Market::ready`] | `OnNamespaceConnected` (722–735): `SocketStarted`, `Refresh` (`getAvailableOrders`, 1294–1299), the pending search |
//! | [`Market::on_event`] | `OnWebSocketMessage` (766–781): `GetAvailableOrders` (602–627), `GetLastItems` (629–639), `GetItemOrders` (641–665) |
//! | [`Market::search`] | `SearchItem` (1743–1757) |
//! | [`Market::tick`] | `Update`'s auto refresh (1725–1731); [`MarketPrefs`] `Settings` (`.h` 23–25) |
//! | [`MarketItem`], [`Price`], [`WeaponDetails`] | `MarketItem::FromJson` (278–305), `Price::FromJson` (200–208), `WeaponDetails::FromJson` (227–237) |
//! | [`Market::contact`], [`Market::whisper_sent`] | the order's "Whisper" button (1145–1151), `OnSendChatMessage` (1582–1599), `SendPurchaseAnalytics` (1552–1580) |
//!
//! **The purchase request** follows a player click. The player presses
//! "Whisper" on an order, then sends that seller a whisper within 60 s.
//! Then one `POST https://gwmarket.net/api/shop/purchase/` goes up with the
//! item, the order type and the first price. GWToolbox gates it on
//! `send_anonymous_gameplay_info` (on by default, [`super::GAMEPLAY_INFO_DEFAULT`]).
//!
//! **The shop** (compiled out upstream, built as its dead code reads): [`shop`].
//!
//! **Not built**:
//! - favourites;
//! - the sorting and filter UI;
//! - `getLastItemsByFamily` and `SendPing` (never called in GWToolbox).
//!
//! Source: behaviour and wire format transcribed from GWToolbox++
//! (MIT).

use std::time::{Duration, Instant};

use super::json_string;
use crate::qol::builds::json::{self, Value};

/// `market_name` (48): the item page button's label.
pub const MARKET_NAME: &str = "GWMarket.net";
/// The market's website (the window's footer, 1910).
pub const MARKET_SITE: &str = "https://gwmarket.net";
/// The Socket.IO endpoint over a websocket (898).
pub const SOCKET_URL: &str = "wss://gwmarket.net/socket.io/?EIO=4&transport=websocket";
/// `SendPurchaseAnalytics`' endpoint (1570).
pub const PURCHASE_URL: &str = "https://gwmarket.net/api/shop/purchase/";
/// `item`'s page on the market's website (1058): its name URL-encoded. A
/// space is `%20` (**OURS**: GWToolbox leaves it as it is, and Eden's link
/// opener refuses one).
#[must_use]
pub fn item_site(item: &str) -> String {
    use std::fmt::Write as _;
    let mut out = format!("{MARKET_SITE}/item/");
    for byte in item.bytes() {
        if byte.is_ascii_alphanumeric() || b"*-._".contains(&byte) {
            out.push(char::from(byte));
        } else {
            // Writing to a `String` cannot fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}
/// `PendingPurchaseAnalytic::IsActive`: 60 s after the click (350).
pub const PURCHASE_WINDOW: Duration = Duration::from_secs(60);
/// The most listings or orders kept from one event (Eden's bound).
pub const MAX_ENTRIES: usize = 20_000;

/// `GWMarketWindow::Settings` (`.h` 23–25), GWToolbox's defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarketPrefs {
    /// Refresh the listings every `refresh_interval` (on).
    pub auto_refresh: bool,
    /// 60 s.
    pub refresh_interval: Duration,
}

/// `refresh_interval`'s default and its slider's range
/// (`DrawSettingsInternal` 1814: `SliderInt(…, 30, 300)`), seconds.
pub const REFRESH_SECONDS: [u32; 3] = [60, 30, 300];

impl MarketPrefs {
    /// the prefs out of the Options rows
    /// (`EdenPref::MarketAutoRefresh` / `MarketRefreshInterval`).
    #[must_use]
    pub fn from_prefs(get: impl Fn(crate::options::EdenPref) -> u32) -> Self {
        use crate::options::EdenPref as P;
        let secs = get(P::MarketRefreshInterval).clamp(REFRESH_SECONDS[1], REFRESH_SECONDS[2]);
        Self {
            auto_refresh: get(P::MarketAutoRefresh) != 0,
            refresh_interval: Duration::from_secs(u64::from(secs)),
        }
    }
}

impl Default for MarketPrefs {
    fn default() -> Self {
        Self {
            auto_refresh: true,
            refresh_interval: Duration::from_secs(60),
        }
    }
}

/// `Currency` (58).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Currency {
    /// 0.
    Platinum,
    /// 1: Globs of Ectoplasm.
    Ecto,
    /// 2: Zaishen Keys.
    Zkeys,
    /// 3: Armbraces of Truth.
    Arms,
    /// Any other value, kept as sent.
    Other(u32),
}

impl Currency {
    /// From the wire number.
    #[must_use]
    pub const fn from_wire(n: u32) -> Self {
        match n {
            0 => Self::Platinum,
            1 => Self::Ecto,
            2 => Self::Zkeys,
            3 => Self::Arms,
            n => Self::Other(n),
        }
    }

    /// The wire number.
    #[must_use]
    pub const fn wire(self) -> u32 {
        match self {
            Self::Platinum => 0,
            Self::Ecto => 1,
            Self::Zkeys => 2,
            Self::Arms => 3,
            Self::Other(n) => n,
        }
    }
}

/// `OrderType` (60).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderType {
    /// 0: the player sells.
    Sell,
    /// 1: the player buys.
    Buy,
    /// Any other value, kept as sent.
    Other(i32),
}

impl OrderType {
    /// From the wire number.
    #[must_use]
    pub const fn from_wire(n: i32) -> Self {
        match n {
            0 => Self::Sell,
            1 => Self::Buy,
            n => Self::Other(n),
        }
    }

    /// The wire number.
    #[must_use]
    pub const fn wire(self) -> i32 {
        match self {
            Self::Sell => 0,
            Self::Buy => 1,
            Self::Other(n) => n,
        }
    }
}

/// `parseIntFromJson`: a number truncated to `int`, else `default`.
fn int(v: &Value, key: &str, default: i32) -> i32 {
    match v.get(key) {
        #[allow(clippy::cast_possible_truncation, reason = "static_cast<int>(double)")]
        Some(Value::Number(n)) => *n as i32,
        _ => default,
    }
}

/// `parseFloatFromJson`.
fn float(v: &Value, key: &str, default: f32) -> f32 {
    match v.get(key) {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "static_cast<float>(double)"
        )]
        Some(Value::Number(n)) => *n as f32,
        _ => default,
    }
}

/// `parseUint64FromJson`.
fn uint64(v: &Value, key: &str) -> u64 {
    match v.get(key) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "static_cast<uint64_t>(double), saturating"
        )]
        Some(Value::Number(n)) => *n as u64,
        _ => 0,
    }
}

/// `parseStringFromJson`.
fn string(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// `parseBoolFromJson`.
fn boolean(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// One price of an order (`Price`, 195–223).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Price {
    /// The currency.
    pub currency: Currency,
    /// How many items the price buys.
    pub quantity: f32,
    /// The price.
    pub price: f32,
}

impl Price {
    /// `Price::FromJson`: `quantity` as an int, overridden by `unit`.
    #[must_use]
    pub fn from_value(v: &Value) -> Self {
        #[allow(clippy::cast_sign_loss, reason = "static_cast<Currency>(int)")]
        let currency = Currency::from_wire(int(v, "type", 0) as u32);
        #[allow(clippy::cast_precision_loss, reason = "(float)int")]
        let quantity = float(v, "unit", int(v, "quantity", 0) as f32);
        Self {
            currency,
            quantity,
            price: float(v, "price", 0.0),
        }
    }

    /// `valid`: a quantity and a price.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.quantity != 0.0 && self.price != 0.0
    }
}

/// A weapon's details (`WeaponDetails`, 224–262).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeaponDetails {
    /// The attribute's English name, as sent ("Tactics").
    pub attribute: String,
    /// The requirement (`& 0xf`).
    pub requirement: u8,
    /// Inscribable.
    pub inscribable: bool,
}

/// One order (`MarketItem`, 264–330).
#[derive(Clone, Debug, PartialEq)]
pub struct MarketItem {
    /// The item's name.
    pub name: String,
    /// The player who placed the order.
    pub player: String,
    /// The order's text.
    pub description: String,
    /// Sell or buy.
    pub order_type: OrderType,
    /// How many.
    pub quantity: i32,
    /// The valid prices, first is the main one.
    pub prices: Vec<Price>,
    /// `lastRefresh / 1000`: Unix seconds (0: none).
    pub last_refresh: u64,
    /// A weapon's details, if sent.
    pub weapon: Option<WeaponDetails>,
}

impl MarketItem {
    /// `MarketItem::FromJson`; `None` for a non-object.
    #[must_use]
    pub fn from_value(v: &Value) -> Option<Self> {
        if !matches!(v, Value::Object(_)) {
            return None;
        }
        let weapon = v
            .get("weaponDetails")
            .filter(|w| matches!(w, Value::Object(_)))
            .map(|w| WeaponDetails {
                attribute: string(w, "attribute"),
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "& 0xf"
                )]
                requirement: (int(w, "requirement", 0) & 0xf) as u8,
                inscribable: boolean(w, "inscription"),
            });
        let prices = v
            .get("prices")
            .map_or_default(Value::items)
            .iter()
            .map(Price::from_value)
            .filter(Price::is_valid)
            .collect();
        Some(Self {
            name: string(v, "name"),
            player: string(v, "player"),
            description: string(v, "description"),
            order_type: OrderType::from_wire(int(v, "orderType", 0)),
            quantity: int(v, "quantity", 0),
            prices,
            last_refresh: uint64(v, "lastRefresh").checked_div(1000).unwrap_or(0),
            weapon,
        })
    }

    /// `valid`: a price, a refresh stamp and a name.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self.prices.is_empty() && self.last_refresh != 0 && !self.name.is_empty()
    }

    /// `price_per`: the first price over the quantity (0 without one).
    #[must_use]
    pub fn price_per(&self) -> f32 {
        #[allow(clippy::cast_precision_loss, reason = "GWToolbox's float division")]
        self.prices
            .first()
            .map_or(0.0, |p| p.price / self.quantity as f32)
    }
}

/// One item with orders this week (`AvailableItem`, 440–444).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvailableItem {
    /// The item's name.
    pub name: String,
    /// `sellWeek`.
    pub sell_orders: i32,
    /// `buyWeek`.
    pub buy_orders: i32,
}

/// The order a "Whisper" click is waiting on (`PendingPurchaseAnalytic`,
/// 340–354).
#[derive(Clone, Debug, PartialEq)]
struct PendingPurchase {
    player: String,
    item: String,
    order_type: OrderType,
    price: Price,
    since: Instant,
}

/// The market's state.
#[derive(Clone, Debug, Default)]
pub struct Market {
    /// The items with orders, by name.
    pub available: Vec<AvailableItem>,
    /// The latest listings (`GetLastItems`).
    pub last_items: Vec<MarketItem>,
    /// The item being viewed.
    pub current_item: String,
    /// Its orders.
    pub current_orders: Vec<MarketItem>,
    pending_search: Option<String>,
    ready: bool,
    refresh_timer: Duration,
    purchase: Option<PendingPurchase>,
    outgoing: Vec<String>,
    /// `my_shop` ([`shop`]).
    shop: shop::MarketShop,
    /// `OnShopCertificationSecret`'s whispers, for the host.
    auth_whispers: Vec<String>,
    /// `OnShopError`'s warnings, for the host.
    warnings: Vec<String>,
    /// The edit window's last looked-up name (`last_search_name`).
    edit_search: String,
    /// `edit_window_matching_item_name`.
    edit_item: String,
    /// `edit_window_matching_orders`.
    edit_orders: Vec<MarketItem>,
    /// My Shop was opened (OURS: the shop is off until then).
    shop_on: bool,
}

pub mod sell;
pub mod shop;

impl Market {
    /// An empty market.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the session is ready (`IsSocketIOReady`).
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        self.ready
    }

    fn emit(&mut self, event: &str, arg: Option<&str>) {
        let mut array = format!("[{}", json_string(event));
        if let Some(arg) = arg {
            array.push(',');
            array.push_str(&json_string(arg));
        }
        array.push(']');
        self.outgoing.push(array);
    }

    /// The namespace accepted the connection (`OnNamespaceConnected`).
    pub fn ready(&mut self) {
        self.ready = true;
        self.emit("SocketStarted", None);
        self.refresh();
        if let Some(item) = self.pending_search.take() {
            self.emit("getItemOrders", Some(&item));
        }
    }

    /// The session ended.
    pub fn closed(&mut self) {
        self.ready = false;
    }

    /// `Refresh` (1294–1299): ask for the listings, and the shop up
    /// (`SaveShop(my_shop, true)`).
    pub fn refresh(&mut self) {
        if self.ready {
            self.emit("getAvailableOrders", None);
            self.save_shop();
        }
    }

    /// `SearchItem`: view `item`'s orders; asked now when ready, else on
    /// connect.
    pub fn search(&mut self, item: &str) {
        if item.is_empty() {
            return;
        }
        item.clone_into(&mut self.current_item);
        if self.ready {
            self.emit("getItemOrders", Some(item));
        } else {
            self.pending_search = Some(item.to_owned());
        }
    }

    /// `Update` while connected: `delta` more of the refresh timer; at the
    /// interval it restarts, and refreshes when `auto_refresh` is on.
    pub fn tick(&mut self, delta: Duration, prefs: &MarketPrefs) {
        self.refresh_timer = self.refresh_timer.saturating_add(delta);
        if self.refresh_timer >= prefs.refresh_interval {
            self.refresh_timer = Duration::ZERO;
            if prefs.auto_refresh {
                self.refresh();
            }
        }
    }

    /// The events to emit, as JSON arrays `[name, arg?]`.
    pub fn take_outgoing(&mut self) -> Vec<String> {
        core::mem::take(&mut self.outgoing)
    }

    /// One Socket.IO event's JSON array (`[name, data]`); unknown events and
    /// malformed ones are ignored.
    pub fn on_event(&mut self, array: &str) {
        let Ok(value) = json::parse(array) else {
            return;
        };
        let items = value.items();
        let Some(name) = items.first().and_then(Value::as_str) else {
            return;
        };
        let data = items.get(1).unwrap_or(&Value::Null);
        match name {
            "GetAvailableOrders" => self.on_available(data),
            "GetLastItems" => {
                self.last_items = orders(data);
            }
            "GetItemOrders" => {
                let found = orders(data);
                let name = found.first().map_or_default(|o| o.name.clone());
                if !name.is_empty() && name == self.edit_item {
                    self.edit_orders.clone_from(&found);
                }
                if !found.is_empty() && name == self.current_item {
                    self.current_orders = found;
                }
            }
            other => {
                self.on_shop_event(other, data);
            }
        }
    }

    /// `OnGetAvailableOrders`: the object's keys by name.
    fn on_available(&mut self, data: &Value) {
        self.available.clear();
        let Value::Object(members) = data else {
            return;
        };
        self.available = members
            .iter()
            .take(MAX_ENTRIES)
            .map(|(name, v)| AvailableItem {
                name: name.clone(),
                sell_orders: int(v, "sellWeek", 0),
                buy_orders: int(v, "buyWeek", 0),
            })
            .collect();
        self.available.sort_by(|a, b| a.name.cmp(&b.name));
    }

    /// The order's "Whisper" button: remember it for 60 s (when it has a
    /// price) and return the player to open a whisper to. Nothing is sent.
    pub fn contact(&mut self, order: &MarketItem, now: Instant) -> String {
        if let Some(price) = order.prices.first() {
            self.purchase = Some(PendingPurchase {
                player: order.player.clone(),
                item: order.name.clone(),
                order_type: order.order_type,
                price: *price,
                since: now,
            });
        }
        order.player.clone()
    }

    /// The line the "Whisper" button puts in the chat
    /// (`kAppendMessageToChat`, 1162–1167): a buy order is asked whether the
    /// player still looks for the item, any other whether they still sell it.
    #[must_use]
    pub fn whisper_line(order: &MarketItem) -> String {
        if order.order_type == OrderType::Buy {
            format!("Hi, are you still looking for {}?", order.name)
        } else {
            format!("Hi, do you still have {} for sale?", order.name)
        }
    }

    /// The player sent a whisper to `recipient` (`OnSendChatMessage`). When
    /// it answers the remembered order within 60 s, that order is cleared
    /// and, with `gameplay_info` on, the purchase report's JSON body comes
    /// back for a `POST` to [`PURCHASE_URL`].
    pub fn whisper_sent(
        &mut self,
        recipient: &str,
        now: Instant,
        gameplay_info: bool,
    ) -> Option<String> {
        let pending = self.purchase.as_ref()?;
        if pending.player.is_empty()
            || now.saturating_duration_since(pending.since) >= PURCHASE_WINDOW
        {
            return None;
        }
        if recipient != pending.player {
            return None;
        }
        let pending = self.purchase.take()?;
        gameplay_info.then(|| purchase_body(&pending))
    }
}

/// An array of orders (`MarketItem::FromJson` each).
fn orders(data: &Value) -> Vec<MarketItem> {
    data.items()
        .iter()
        .take(MAX_ENTRIES)
        .filter_map(MarketItem::from_value)
        .collect()
}

/// `SendPurchaseAnalytics`' body as `glz::write_json` writes a
/// `glz::generic` (keys in `std::map` order).
fn purchase_body(p: &PendingPurchase) -> String {
    format!(
        "{{\"name\":{},\"orderType\":{},\"price\":{{\"price\":{},\"quantity\":{},\"type\":{}}}}}",
        json_string(&p.item),
        p.order_type.wire(),
        f64::from(p.price.price),
        f64::from(p.price.quantity),
        p.price.currency.wire()
    )
}

#[cfg(test)]
mod tests;
