//! GWToolbox's Market selling path, compiled out upstream
//! (`GWMARKET_SELLING_ENABLED 0`, `GWMarketWindow.cpp` 42) and built here as
//! its dead code reads (`727a07bbb`). Sans-IO, as [`super::Market`].
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`MarketShop`], [`ShopItem`] | `MarketShop` (379–438), `ShopItem` (356–377) |
//! | [`MarketItem::to_json`], [`Price::to_json`], [`WeaponDetails::to_json`] | `ToJson` (209–218, 253–261, 305–326): `glz::generic`, keys in `std::map` order, `null` when not `valid` |
//! | [`Market::save_shop`] | `SaveShop(shop, force)` (868–879): `refreshShop` with the shop; every caller forces it, so the 300 s throttle never applies |
//! | [`Market::close_shop`] | `CloseShop` (888–894): `closeShop` with the uuid; `Disconnect` (912–917) closes the own shop |
//! | [`Market::ask_certification`] | `SendAskForCertification` (812–820): `askPlayerCertification` with the shop's uuid |
//! | [`Market::take_auth_whispers`] | `OnShopCertificationSecret` (821–834): `uuid\|secret` whispered to [`AUTH_NAME`], its echo hidden for 500 ms |
//! | `RefreshShop` → [`Market::shop`] | `OnMyShopInfo` (684–693), `MigrateShop` (851–866) |
//! | `ToasterError` → [`Market::take_warnings`] | `OnShopError` (694–700): `[Market] <text>` |
//! | [`Market::edit_name`], [`Market::edit_orders`] | `DrawEditItemWindow`'s lookup (1424–1442), `OnGetItemOrders` (659–662) |
//! | [`Market::store_item`], [`Market::remove_item`] | the edit window's Save / Remove Item (1475–1536) |
//! | [`Market::can_sell`] | `CanSellItem` (1727–1732) |
//! | [`ShopEdit::for_item`], [`item_name`], [`item_description`] | `CheckPendingAddToSell` (1635–1671), `GetGWMarketItemName` (496–514), `GetGWMarketItemDescription` (516–551) |
//!
//! Unused upstream and not built: `SendAskForShop` / `OnShopInfo`
//! (`getPublicShop`, nothing calls it), `DeleteShop` (nothing calls it).
//!
//! `TextUtils::Replace`'s `^` / `$` are read as line anchors (MSVC's
//! `std::regex`, which GWToolbox builds with).
//!
//! Source: behaviour and wire format transcribed from GWToolbox++ (MIT).

use super::{
    Currency, Market, MarketItem, OrderType, Price, WeaponDetails, boolean, string, uint64,
};
use crate::qol::builds::json::Value;
use crate::web_feeds::json_string;

/// The player the certification is whispered to (831–832).
pub const AUTH_NAME: &str = "Gwmarket Auth";
/// `ChatFilter::BlockMessageForMs(L"Gwmarket Auth", 500)`: how long the
/// whisper's echo stays hidden, ms.
pub const AUTH_ECHO_HIDE_MS: u32 = 500;
/// `EditingShopItem::name_buffer` (`char[256]`): the most bytes a name keeps.
pub const NAME_MAX: usize = 255;
/// `description_buffer` (`char[512]`).
pub const DESCRIPTION_MAX: usize = 511;

/// A JSON number as `glz` writes a `float` (shortest form).
fn num(n: f32) -> String {
    if n.is_finite() {
        format!("{n}")
    } else {
        "null".to_owned()
    }
}

impl Price {
    /// `Price::ToJson`: `null` when not valid.
    #[must_use]
    pub fn to_json(&self) -> String {
        if !self.is_valid() {
            return "null".to_owned();
        }
        format!(
            "{{\"price\":{},\"quantity\":{},\"type\":{},\"unit\":{}}}",
            num(self.price),
            num(self.quantity),
            self.currency.wire(),
            num(self.quantity)
        )
    }
}

impl WeaponDetails {
    /// `WeaponDetails::valid`: a known attribute (here: a name).
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self.attribute.is_empty()
    }

    /// `WeaponDetails::ToJson`.
    #[must_use]
    pub fn to_json(&self) -> String {
        if !self.is_valid() {
            return "null".to_owned();
        }
        format!(
            "{{\"attribute\":{},\"inscription\":{},\"requirement\":{}}}",
            json_string(&self.attribute),
            self.inscribable,
            self.requirement
        )
    }
}

impl MarketItem {
    /// `has_weapon_details`: an attribute.
    #[must_use]
    pub fn has_weapon_details(&self) -> bool {
        self.weapon.as_ref().is_some_and(WeaponDetails::is_valid)
    }

    /// `MarketItem::ToJson`: `null` when not valid.
    #[must_use]
    pub fn to_json(&self) -> String {
        if !self.is_valid() {
            return "null".to_owned();
        }
        let prices: Vec<String> = self.prices.iter().map(Price::to_json).collect();
        let weapon = match &self.weapon {
            Some(w) if self.has_weapon_details() => format!(",\"weaponDetails\":{}", w.to_json()),
            _ => String::new(),
        };
        format!(
            "{{\"description\":{},\"lastRefresh\":{},\"name\":{},\"orderType\":{},\
             \"player\":{},\"prices\":[{}],\"quantity\":{}{weapon}}}",
            json_string(&self.description),
            self.last_refresh.saturating_mul(1000),
            json_string(&self.name),
            self.order_type.wire(),
            json_string(&self.player),
            prices.join(","),
            self.quantity
        )
    }
}

/// One item of the shop (`ShopItem`).
#[derive(Clone, Debug, PartialEq)]
pub struct ShopItem {
    /// The order.
    pub item: MarketItem,
    /// `orderDetails.dedicated`.
    pub dedicated: bool,
    /// `orderDetails.pre`, or a pre-Searing item (`CheckPendingAddToSell`).
    pub pre: bool,
}

impl ShopItem {
    /// `ShopItem::FromJson`.
    #[must_use]
    pub fn from_value(v: &Value) -> Option<Self> {
        let item = MarketItem::from_value(v)?;
        let details = v
            .get("orderDetails")
            .filter(|d| matches!(d, Value::Object(_)));
        Some(Self {
            item,
            dedicated: details.is_some_and(|d| boolean(d, "dedicated")),
            pre: details.is_some_and(|d| boolean(d, "pre")),
        })
    }
}

/// The player's shop (`MarketShop`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarketShop {
    /// The owner.
    pub player: String,
    /// The shop's id (empty: no shop).
    pub uuid: String,
    /// Its items.
    pub items: Vec<ShopItem>,
    /// The characters certified for it.
    pub certified: Vec<String>,
    /// `lastRefresh / 1000`.
    pub last_refresh: u64,
}

impl MarketShop {
    /// `MarketShop::FromJson`: invalid items dropped.
    #[must_use]
    pub fn from_value(v: &Value) -> Self {
        if !matches!(v, Value::Object(_)) {
            return Self::default();
        }
        Self {
            player: string(v, "player"),
            uuid: string(v, "uuid"),
            items: v
                .get("items")
                .map_or_default(Value::items)
                .iter()
                .filter_map(ShopItem::from_value)
                .filter(|i| i.item.is_valid())
                .collect(),
            certified: v
                .get("certified")
                .map_or_default(Value::items)
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            last_refresh: uint64(v, "lastRefresh").checked_div(1000).unwrap_or(0),
        }
    }

    /// `valid`: a uuid.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self.uuid.is_empty()
    }

    /// `is_certified(player)`.
    #[must_use]
    pub fn is_certified(&self, player: &str) -> bool {
        self.certified.iter().any(|c| c == player)
    }

    /// `MarketShop::ToJson`: `null` when not valid.
    #[must_use]
    pub fn to_json(&self) -> String {
        if !self.is_valid() {
            return "null".to_owned();
        }
        let certified: Vec<String> = self.certified.iter().map(|c| json_string(c)).collect();
        let items: Vec<String> = self.items.iter().map(|i| i.item.to_json()).collect();
        format!(
            "{{\"authCertified\":{},\"certified\":[{}],\"daybreakOnline\":true,\"items\":[{}],\
             \"lastRefresh\":{},\"player\":{},\"uuid\":{}}}",
            !self.certified.is_empty(),
            certified.join(","),
            items.join(","),
            self.last_refresh.saturating_mul(1000),
            json_string(&self.player),
            json_string(&self.uuid)
        )
    }

    /// `MigrateShop(from, self)`: `from`'s items not here (by name and
    /// description) added; its uuid, player and certified taken.
    pub fn migrate(&mut self, from: &Self) {
        for item in &from.items {
            let known = self.items.iter().any(|t| {
                t.item.name == item.item.name && t.item.description == item.item.description
            });
            if !known {
                self.items.push(item.clone());
            }
        }
        self.uuid.clone_from(&from.uuid);
        self.player.clone_from(&from.player);
        self.certified.clone_from(&from.certified);
    }
}

/// The edit window's fields (`EditingShopItem`).
#[derive(Clone, Debug, PartialEq)]
pub struct ShopEdit {
    /// The item being edited.
    pub item: ShopItem,
    /// Its first price (`Price`'s defaults: Platinum, 1, 5).
    pub price: Price,
    /// "Item Name".
    pub name: String,
    /// "Description".
    pub description: String,
}

impl Default for ShopEdit {
    /// `Reset`: empty fields, the default price.
    fn default() -> Self {
        Self {
            item: ShopItem {
                item: MarketItem {
                    name: String::new(),
                    player: String::new(),
                    description: String::new(),
                    order_type: OrderType::Sell,
                    quantity: 0,
                    prices: Vec::new(),
                    last_refresh: 0,
                    weapon: None,
                },
                dedicated: false,
                pre: false,
            },
            price: default_price(),
            name: String::new(),
            description: String::new(),
        }
    }
}

/// `Price`'s member defaults (Platinum, 1, 5).
const fn default_price() -> Price {
    Price {
        currency: Currency::Platinum,
        quantity: 1.0,
        price: 5.0,
    }
}

/// `strncpy` into a `char[max + 1]`: at most `max` bytes, on a char boundary.
fn cut(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    text.get(..end).unwrap_or_default().to_owned()
}

impl ShopEdit {
    /// `LoadFrom(item)`: the price is its first (else the default), the
    /// fields its name and description.
    #[must_use]
    pub fn load(item: &ShopItem) -> Self {
        Self {
            item: item.clone(),
            price: item.item.prices.first().copied().unwrap_or(default_price()),
            name: cut(&item.item.name, NAME_MAX),
            description: cut(&item.item.description, DESCRIPTION_MAX),
        }
    }

    /// `CheckPendingAddToSell`: an inventory item's listing: its market
    /// name and description (trimmed), weapon details, pre-Searing,
    /// quantity, and one price of 5 Platinum for 1.
    #[must_use]
    pub fn for_item(
        (name, description): (&str, &str),
        weapon: Option<WeaponDetails>,
        pre: bool,
        quantity: i32,
    ) -> Self {
        let mut item = Self::default().item;
        trim(name).clone_into(&mut item.item.name);
        trim(description).clone_into(&mut item.item.description);
        item.item.weapon = weapon;
        item.item.quantity = quantity;
        item.item.prices = vec![default_price()];
        item.pre = pre;
        Self::load(&item)
    }

    /// The "Quantity" / "Price Per" inputs: never below 0.
    pub fn clamp(&mut self) {
        self.price.quantity = self.price.quantity.max(0.0);
        self.price.price = self.price.price.max(0.0);
    }
}

/// `TextUtils::trim`'s default set.
fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r', '\x0c', '\x0b'])
}

/// What the listing's text needs to know of the item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent item facts, not a mode"
)]
pub struct SellItem {
    /// `type == Rune_Mod`.
    pub rune_mod: bool,
    /// `IsInscription`.
    pub inscription: bool,
    /// `type == Dye`.
    pub dye: bool,
    /// `IsWeapon`.
    pub weapon: bool,
    /// `IsOldSchool`.
    pub old_school: bool,
    /// `GetIsInscribable`.
    pub inscribable: bool,
}

/// `TextUtils::StripTags`: each `<…>` with something inside removed.
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut kept = 0;
    let mut open = s.find('<');
    while let Some(o) = open {
        let Some(close) = s.get(o.saturating_add(1)..).and_then(|r| r.find('>')) else {
            break;
        };
        let close = o.saturating_add(1).saturating_add(close);
        if close == o.saturating_add(1) {
            open = s
                .get(close..)
                .and_then(|r| r.find('<'))
                .map(|n| close.saturating_add(n));
            continue;
        }
        out.push_str(s.get(kept..o).unwrap_or_default());
        kept = close.saturating_add(1);
        open = s
            .get(kept..)
            .and_then(|r| r.find('<'))
            .map(|n| kept.saturating_add(n));
    }
    out.push_str(s.get(kept..).unwrap_or_default());
    out
}

/// `GetGWMarketItemName(item, complete_name, name, _)`.
#[must_use]
pub fn item_name(item: SellItem, complete_name: &str, name: &str) -> String {
    let mut out = if item.rune_mod { complete_name } else { name }.to_owned();
    if item.inscription {
        // `Inscription: \"([^\"]+)\"` → `$1`.
        let re = regex::Regex::new(r#"Inscription: "([^"]+)""#).unwrap_or_else(|_| unreachable!());
        out = re.replace_all(&out, "$1").into_owned();
    }
    if item.dye {
        // `.*\[([^\]]+)\].*` → `$1`, a line at a time.
        let re = regex::Regex::new(r".*\[([^\]]+)\].*").unwrap_or_else(|_| unreachable!());
        let colour = re.replace_all(complete_name, "$1");
        out = format!("{colour} Dye");
    }
    strip_tags(&out)
}

/// `^…$` over each line: a line `blank` takes is emptied (its break kept).
fn blank_lines(s: &str, blank: impl Fn(&str) -> bool) -> String {
    s.split('\n')
        .map(|l| if blank(l) { "" } else { l })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `^<c=@Item(Basic|Dull).*$\n?` → nothing: those lines and their breaks gone.
fn drop_dull(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let (line, next) = match rest.split_once('\n') {
            Some((l, n)) => (l, Some(n)),
            None => (rest, None),
        };
        let dull = line.starts_with("<c=@ItemBasic") || line.starts_with("<c=@ItemDull");
        if !dull {
            out.push_str(line);
            if next.is_some() {
                out.push('\n');
            }
        }
        match next {
            Some(n) => rest = n,
            None => break,
        }
    }
    out
}

/// `(Requires <digit>`.
fn requires_digit(line: &str) -> bool {
    line.match_indices("(Requires ").any(|(i, m)| {
        line.get(i.saturating_add(m.len())..)
            .and_then(|r| r.chars().next())
            .is_some_and(|c| c.is_ascii_digit())
    })
}

/// `GetGWMarketItemDescription(item, _, _, description)`.
#[must_use]
pub fn item_description(item: SellItem, description: &str) -> String {
    let mut out = String::new();
    if item.weapon {
        let mut parts = vec![
            // Lines that say nothing of damage, requirement or armour, emptied.
            blank_lines(description, |l| {
                !(l.contains("Dmg:")
                    || l.contains("Damage:")
                    || requires_digit(l)
                    || l.contains("Armor:"))
            }),
            drop_dull(description),
        ];
        let mut extras = Vec::new();
        if item.old_school {
            extras.push("Old School");
        }
        if item.inscribable {
            extras.push("Inscribable");
        }
        if !extras.is_empty() {
            parts.push(extras.join(", "));
        }
        out = parts.join("\n");
    }
    if item.rune_mod {
        out = drop_dull(description);
    }
    out = blank_lines(&out, |l| l.contains("Inscription:"));
    // `\n+` → `\n`.
    let mut collapsed = String::with_capacity(out.len());
    for c in out.chars() {
        if !(c == '\n' && collapsed.ends_with('\n')) {
            collapsed.push(c);
        }
    }
    strip_tags(&collapsed)
}

impl Market {
    /// The player's shop (`my_shop`).
    #[must_use]
    pub const fn shop(&self) -> &MarketShop {
        &self.shop
    }

    fn emit_value(&mut self, event: &str, value: &str) {
        self.outgoing
            .push(format!("[{},{value}]", json_string(event)));
    }

    /// `EncodeSocketIOMessage(event, data)`: an empty `data` is left out.
    fn emit_text(&mut self, event: &str, data: &str) {
        let arg = (!data.is_empty()).then_some(data);
        self.emit(event, arg);
    }

    /// The player opened My Shop: the shop's events and sends start (OURS:
    /// off until then; GWToolbox has no such switch).
    pub fn open_shop(&mut self) {
        self.shop_on = true;
    }

    /// Whether My Shop was opened this session.
    #[must_use]
    pub const fn shop_on(&self) -> bool {
        self.shop_on
    }

    /// `SaveShop(my_shop, true)`: the shop up as `refreshShop`, when ready
    /// and it has a uuid.
    pub fn save_shop(&mut self) {
        if !self.shop_on || !self.ready || !self.shop.is_valid() {
            return;
        }
        let data = self.shop.to_json();
        self.emit_value("refreshShop", &data);
    }

    /// `CloseShop(shop)`: `closeShop` with its uuid, when ready.
    pub fn close_shop(&mut self, uuid: &str) {
        if !self.ready || uuid.is_empty() {
            return;
        }
        self.emit_text("closeShop", uuid);
    }

    /// `Disconnect`'s `CloseShop(my_shop)`.
    pub fn close_own_shop(&mut self) {
        let uuid = self.shop.uuid.clone();
        self.close_shop(&uuid);
    }

    /// "Verify Shop": `askPlayerCertification` with the shop's uuid.
    pub fn ask_certification(&mut self) {
        if !self.shop_on || !self.ready {
            return;
        }
        let uuid = self.shop.uuid.clone();
        self.emit_text("askPlayerCertification", &uuid);
    }

    /// Whether events wait to be emitted.
    #[must_use]
    pub fn has_outgoing(&self) -> bool {
        !self.outgoing.is_empty()
    }

    /// The `uuid|secret` lines to whisper to [`AUTH_NAME`] (each echo hidden
    /// for [`AUTH_ECHO_HIDE_MS`]).
    pub fn take_auth_whispers(&mut self) -> Vec<String> {
        core::mem::take(&mut self.auth_whispers)
    }

    /// `ToasterError`'s warnings, `[Market] <text>`.
    pub fn take_warnings(&mut self) -> Vec<String> {
        core::mem::take(&mut self.warnings)
    }

    /// The shop events (ignored before [`Self::open_shop`]); `false` for
    /// another event.
    pub(super) fn on_shop_event(&mut self, name: &str, data: &Value) -> bool {
        const SHOP_EVENTS: [&str; 3] = ["ShopCertificationSecret", "RefreshShop", "ToasterError"];
        if !SHOP_EVENTS.contains(&name) {
            return false;
        }
        if !self.shop_on {
            return true;
        }
        match name {
            "ShopCertificationSecret" => {
                let (secret, uuid) = (string(data, "secret"), string(data, "uuid"));
                if secret.is_empty() || uuid.is_empty() {
                    tracing::warn!("market: certification secret or uuid empty");
                } else {
                    self.auth_whispers.push(format!("{uuid}|{secret}"));
                }
            }
            "RefreshShop" => {
                let shop = MarketShop::from_value(data);
                let old = self.shop.uuid.clone();
                self.shop.migrate(&shop);
                if !old.is_empty() && old != self.shop.uuid {
                    self.close_shop(&shop.uuid);
                    self.save_shop();
                }
            }
            "ToasterError" => {
                if let Some(text) = data.as_str() {
                    self.warnings.push(format!("[Market] {text}"));
                }
            }
            _ => return false,
        }
        true
    }

    /// The edit window's "Item Name" became `name`: when non-empty and
    /// different, a listed item of that exact name has its orders asked
    /// for; any other name clears them.
    pub fn edit_name(&mut self, name: &str) {
        if name.is_empty() || name == self.edit_search {
            return;
        }
        name.clone_into(&mut self.edit_search);
        self.edit_orders.clear();
        if self.available.iter().any(|a| a.name == name) {
            name.clone_into(&mut self.edit_item);
            if self.ready {
                self.emit("getItemOrders", Some(name));
            }
        } else {
            self.edit_item.clear();
        }
    }

    /// The edit window closed (Save, Cancel, Remove Item): the lookup reset.
    pub fn edit_closed(&mut self) {
        self.edit_item.clear();
        self.edit_orders.clear();
        self.edit_search.clear();
    }

    /// The edit window's matched item (empty: none) and its orders.
    #[must_use]
    pub fn edit_orders(&self) -> (&str, &[MarketItem]) {
        (&self.edit_item, &self.edit_orders)
    }

    /// Save: `edit` into item `index` (past the end: a new sell order by
    /// the shop's player, refreshed `now_unix`), then the shop up.
    pub fn store_item(&mut self, index: Option<usize>, edit: &ShopEdit, now_unix: u64) {
        let mut item = edit.item.clone();
        item.item.prices = vec![edit.price];
        item.item.name.clone_from(&edit.name);
        if !edit.description.is_empty() {
            item.item.description.clone_from(&edit.description);
        }
        if let Some(slot) = index.and_then(|i| self.shop.items.get_mut(i)) {
            *slot = item;
        } else {
            item.item.player.clone_from(&self.shop.player);
            item.item.order_type = OrderType::Sell;
            item.item.last_refresh = now_unix;
            self.shop.items.push(item);
        }
        self.save_shop();
    }

    /// Remove Item: item `index` gone, the shop up.
    pub fn remove_item(&mut self, index: usize) {
        if index < self.shop.items.len() {
            self.shop.items.remove(index);
            self.save_shop();
        }
    }

    /// `CanSellItem`: a shop, and the item tradable and not customised.
    #[must_use]
    pub fn can_sell(&self, tradable: bool, customized: bool) -> bool {
        self.shop.is_valid() && tradable && !customized
    }
}

/// `IsSuppressedMessage`'s test for [`AUTH_NAME`]: `text` contains it.
#[must_use]
pub fn mentions_auth(text: &[u16]) -> bool {
    let name: Vec<u16> = AUTH_NAME.encode_utf16().collect();
    text.windows(name.len()).any(|w| w == name.as_slice())
}

#[cfg(test)]
mod tests;
