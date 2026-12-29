//! A material price viewer after the Kamadan trade site's trader table
//! (`kamadan.gwtoolbox.com`, the site's `redrawTraderQuotes` /
//! `showPricingHistory`). The rules and the bodies; the requests are the
//! composition root's.
//!
//! | here | the site |
//! |---|---|
//! | [`Tab`], [`entries`] | the four `trader-table-tab`s: `common_materials` (per 10), `rare_materials`, runes (`insignias`, `runes`), `dyes`; materials and dyes sorted by name |
//! | [`parse_quotes`], [`Quotes`] | `GET /trader_quotes` (the URL GWToolbox's price checker already fetches): `{buy: {id: {p, t}}, sell: {…}}`, `PricingHistoryItem` |
//! | [`rows`], [`abbreviated`], [`per_100k`] | `drawPrice`: a row only with a quote; `abbrPrice` (`> 999` → `k`, two decimals unless whole); `(100k = ⌊1e5 / buy · per⌋)` on the material tabs |
//! | [`HistoryRange`], [`history_path`] | `pricing_history`: the last 30 days, `graph-prev` / `graph-next` move it 30 days (not past now); `GET /pricing_history/{id}/{from}/{to}` (ms) |
//! | [`parse_history`] | the answer's `[{t, p, m, s?}]` (`t` seconds, `s` a sell), stepped lines held out to the range's ends |
//! | [`parse_favor`], [`SiteFavor::at`] | `GET /favor`, `redrawFavor`: the countdown over the site's list |
//! | [`known_icon`] ([`ICONS`]) | **Eden's**: the site draws its own PNGs; Eden draws the game's icon from a checked-in map (the server names an item's icon file in its item packet; the runes' and insignias' by model id) (`icons`' docs) |
//! | [`IconBook`] | a **dev** tool only, behind [`LEARN_ENV`]: learns the icons of the items the client holds and writes them as [`ICONS`] rows to paste; release builds never read a learned file |
//!
//! The names shown are the game's ([`game_name`]); [`PRICE_INFO`]'s are
//! GWToolbox's English ones, as the site's.
//!
//! **Untrusted input**: both bodies go
//! through [`crate::qol::builds::json::parse`] (at most `MAX_INPUT` bytes,
//! nesting bounded). Minimum input: `{}` / `[]`. Allocation: the entries
//! the body holds, each a few words. An entry of the wrong shape is
//! skipped; a body that is not the expected JSON value is refused whole.
//! [`IconBook`] holds at most [`MAX_ICONS`] and reads nothing back.
//!
//! Source: endpoints, JSON shapes and grouping read from the trade
//! site's bundle; names and ids GWToolbox's (`PriceCheckerModule.cpp`).

use std::collections::BTreeMap;

use crate::eden_text::EdenText;
use crate::inventory::Item;
use crate::qol::builds::json::{self, Value};
use crate::qol::trader_quotes::{PRICE_INFO, PriceInfo, price_info_of};
use crate::ui_strings::Language;

/// The site (`https_host_kmd`); [`history_path`]s are under it.
pub const SITE: &str = "https://kamadan.gwtoolbox.com";
/// The history's window, days (`let days = 30`).
pub const HISTORY_DAYS: u64 = 30;
/// One day, ms.
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// The most icons an [`IconBook`] learns (more than [`PRICE_INFO`]).
pub const MAX_ICONS: usize = 512;
/// The dev switch (set, non-empty): the viewer's host learns icons into an
/// [`IconBook`] and writes its rows (off in a release run).
pub const LEARN_ENV: &str = "EDEN_DEV_LEARN_ICONS";

mod favor;
mod icons;
mod names;
pub use favor::{FAVOR_STALE_SECS, FavorNow, SiteFavor, favor_time, parse_favor};
pub use icons::ICONS;
pub use names::{game_name, name_order};

/// `id`'s icon from the checked-in map, if it has one.
#[must_use]
pub fn known_icon(id: &str) -> Option<ItemIcon> {
    ICONS
        .binary_search_by(|(k, _)| (*k).cmp(id))
        .ok()
        .and_then(|i| ICONS.get(i))
        .map(|&(_, icon)| icon)
        .or_else(|| icons::upgrade_icon(id))
}

/// The item types the viewer quotes: an upgrade (`Rune_Mod`), a dye, a
/// material (item types 8, 10, 11).
const QUOTED_TYPES: [u8; 3] = [8, 10, 11];

/// `price_quote_summary_items`: the three prices over the site's list, in its
/// order (Glob of Ectoplasm, Feather, Plant Fiber).
pub const SUMMARY: [&str; 3] = ["0b03a2", "0b03a5", "0b03a6"];
/// `common_materials`: sold in tens (`per = 10`).
pub const COMMON: [&str; 11] = [
    "0b0399", "0b039d", "0b03a1", "0b03a5", "0b03a6", "0b03ac", "0b03b2", "0b03b4", "0b03b9",
    "0b03ba", "0b03bb",
];
/// A material's id prefix (`Materials_Zcoins`).
const MATERIAL_PREFIX: &str = "0b";
/// A dye's id prefix (model 146 with the dye modifier).
const DYE_PREFIX: &str = "0a0092";

/// One of the viewer's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tab {
    /// `flex-if-common-materials`.
    Common,
    /// `flex-if-rare-materials`.
    Rare,
    /// `flex-if-runes`: insignias and runes.
    Runes,
    /// `flex-if-dyes`.
    Dyes,
}

/// The tabs, in the site's order.
pub const TABS: [Tab; 4] = [Tab::Common, Tab::Rare, Tab::Runes, Tab::Dyes];

impl Tab {
    /// The tab's label.
    #[must_use]
    pub const fn label(self) -> EdenText {
        match self {
            Self::Common => EdenText::MatPricesCommon,
            Self::Rare => EdenText::MatPricesRare,
            Self::Runes => EdenText::MatPricesRunes,
            Self::Dyes => EdenText::MatPricesDyes,
        }
    }

    /// The material tabs show the `(100k = n)` column.
    #[must_use]
    pub const fn shows_100k(self) -> bool {
        matches!(self, Self::Common | Self::Rare)
    }

    /// The tab a [`PRICE_INFO`] row sits on.
    #[must_use]
    pub fn of(info: &PriceInfo) -> Self {
        if info.id.starts_with(DYE_PREFIX) {
            Self::Dyes
        } else if !info.id.starts_with(MATERIAL_PREFIX) {
            Self::Runes
        } else if COMMON.contains(&info.id) {
            Self::Common
        } else {
            Self::Rare
        }
    }
}

/// One item a tab lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its [`PRICE_INFO`] row (the id the quotes key on, the name).
    pub info: &'static PriceInfo,
    /// How many one price buys (`per`: 10 for a common material).
    pub per: u32,
}

impl Entry {
    /// A dye's colour (`DyeColor`, the dye modifier's `arg1`), `None` for
    /// anything else.
    #[must_use]
    pub fn dye_colour(&self) -> Option<u8> {
        if !self.info.id.starts_with(DYE_PREFIX) {
            return None;
        }
        u8::try_from(self.info.modifier >> 8 & 0xff).ok()
    }
}

/// `tab`'s items: the materials and dyes by name, the runes in GWToolbox's
/// order.
#[must_use]
pub fn entries(tab: Tab) -> Vec<Entry> {
    let mut out: Vec<Entry> = PRICE_INFO
        .iter()
        .filter(|info| Tab::of(info) == tab)
        .map(|info| Entry {
            info,
            per: if tab == Tab::Common { 10 } else { 1 },
        })
        .collect();
    if tab != Tab::Runes {
        out.sort_by(|a, b| a.info.name.cmp(b.info.name));
    }
    out
}

/// One quote: its price (gold) and when it was set (Unix seconds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quote {
    /// `p`.
    pub price: u32,
    /// `t`, 0 when absent.
    pub time: u64,
}

/// The trader's quotes by id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Quotes {
    /// What the trader buys at (`buy`).
    pub buy: BTreeMap<String, Quote>,
    /// What the trader sells at (`sell`).
    pub sell: BTreeMap<String, Quote>,
}

impl Quotes {
    /// The newest quote's time (the site's `latest_timestamp`), if any.
    #[must_use]
    pub fn latest(&self) -> Option<u64> {
        self.buy
            .values()
            .chain(self.sell.values())
            .map(|q| q.time)
            .filter(|&t| t > 0)
            .max()
    }
}

/// Why a body was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PricesError {
    /// Not JSON, or too long or too deep.
    #[error("not a JSON body")]
    NotJson,
    /// JSON of the wrong shape (not an object / an array).
    #[error("not the expected JSON shape")]
    WrongShape,
}

fn parse(body: &[u8]) -> Result<Value, PricesError> {
    let text = std::str::from_utf8(body).map_err(|_| PricesError::NotJson)?;
    json::parse(text).map_err(|_| PricesError::NotJson)
}

/// A positive whole number, or one written as a string.
fn number(value: &Value) -> Option<u64> {
    match value {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a finite, positive value below 2^53"
        )]
        Value::Number(n) if n.is_finite() && *n > 0.0 && *n < 9.0e15 => Some(*n as u64),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// One `{id: {p, t}}` map; entries without a price are skipped.
fn quote_map(value: Option<&Value>) -> BTreeMap<String, Quote> {
    let Some(Value::Object(entries)) = value else {
        return BTreeMap::new();
    };
    entries
        .iter()
        .filter_map(|(id, entry)| {
            let price = u32::try_from(number(entry.get("p")?)?).ok()?;
            let time = entry.get("t").and_then(number).unwrap_or(0);
            Some((id.clone(), Quote { price, time }))
        })
        .collect()
}

/// `GET /trader_quotes`'s body.
///
/// # Errors
///
/// [`PricesError`] when the body is not a JSON object.
pub fn parse_quotes(body: &[u8]) -> Result<Quotes, PricesError> {
    let value = parse(body)?;
    if !matches!(value, Value::Object(_)) {
        return Err(PricesError::WrongShape);
    }
    Ok(Quotes {
        buy: quote_map(value.get("buy")),
        sell: quote_map(value.get("sell")),
    })
}

/// One row of a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PriceRow {
    /// The item.
    pub entry: Entry,
    /// The trader's buy quote.
    pub buy: Option<u32>,
    /// The trader's sell quote.
    pub sell: Option<u32>,
}

/// `tab`'s rows over `quotes`: an item with neither quote is left out.
#[must_use]
pub fn rows(tab: Tab, quotes: &Quotes) -> Vec<PriceRow> {
    entries(tab)
        .into_iter()
        .filter_map(|entry| {
            let buy = quotes.buy.get(entry.info.id).map(|q| q.price);
            let sell = quotes.sell.get(entry.info.id).map(|q| q.price);
            (buy.is_some() || sell.is_some()).then_some(PriceRow { entry, buy, sell })
        })
        .collect()
}

/// `abbrPrice(price)`: above 999 thousands with two decimals (none when
/// whole) and `k`, else the gold and `g`.
#[must_use]
pub fn abbreviated(price: u32) -> String {
    if price <= 999 {
        return format!("{price}g");
    }
    let (k, rest) = (price.div_euclid(1000), price.rem_euclid(1000));
    if rest == 0 {
        return format!("{k}k");
    }
    // `toFixed(2)`: rounded to the nearest hundredth.
    let hundredths = u64::from(price).saturating_add(5).div_euclid(10);
    format!(
        "{}.{:02}k",
        hundredths.div_euclid(100),
        hundredths.rem_euclid(100)
    )
}

/// `(100k = n)`: how many units 100k buys at `buy` per `per` units.
#[must_use]
pub fn per_100k(buy: u32, per: u32) -> Option<u32> {
    let n = 100_000_u64
        .checked_mul(u64::from(per))?
        .checked_div(u64::from(buy))?;
    u32::try_from(n).ok()
}

/// The history's window, Unix ms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryRange {
    /// The start.
    pub from_ms: u64,
    /// The end.
    pub to_ms: u64,
}

impl HistoryRange {
    /// The [`HISTORY_DAYS`] up to `now_ms` (the site's first range).
    #[must_use]
    pub const fn last(now_ms: u64) -> Self {
        Self {
            from_ms: now_ms.saturating_sub(HISTORY_DAYS * DAY_MS),
            to_ms: now_ms,
        }
    }

    /// `graph-prev`: [`HISTORY_DAYS`] earlier.
    #[must_use]
    pub const fn earlier(self) -> Self {
        Self {
            from_ms: self.from_ms.saturating_sub(HISTORY_DAYS * DAY_MS),
            to_ms: self.to_ms.saturating_sub(HISTORY_DAYS * DAY_MS),
        }
    }

    /// `graph-next`: [`HISTORY_DAYS`] later; `None` once the range reaches
    /// `now_ms`.
    #[must_use]
    pub const fn later(self, now_ms: u64) -> Option<Self> {
        if self.to_ms >= now_ms {
            return None;
        }
        Some(Self {
            from_ms: self.from_ms.saturating_add(HISTORY_DAYS * DAY_MS),
            to_ms: self.to_ms.saturating_add(HISTORY_DAYS * DAY_MS),
        })
    }
}

/// The local date of `unix` seconds in a zone `zone` seconds east of UTC,
/// short, in `language`'s order (Eden's table of the usual short numeric date
/// per game language; the client has no such string) — month first for English,
/// year first for Korean, Chinese and Japanese, day first with dots for German,
/// Polish and Russian and with slashes for French, Italian and Spanish. `year`
/// adds the year (the range's ends).
#[must_use]
pub fn short_date(unix: u64, zone: i64, language: Language, year: bool) -> String {
    let local = i64::try_from(unix).unwrap_or(i64::MAX).saturating_add(zone);
    let (y, m, d) = crate::daily_quests::civil(local.div_euclid(SECONDS_PER_DAY));
    match (language.0, year) {
        (LANGUAGE_KOREAN, false) => format!("{m}.{d}"),
        (LANGUAGE_KOREAN, true) => format!("{y}.{m}.{d}"),
        (LANGUAGE_CHINESE_TRADITIONAL | LANGUAGE_CHINESE_SIMPLIFIED | LANGUAGE_JAPANESE, false) => {
            format!("{m}/{d}")
        }
        (LANGUAGE_CHINESE_TRADITIONAL | LANGUAGE_CHINESE_SIMPLIFIED | LANGUAGE_JAPANESE, true) => {
            format!("{y}/{m}/{d}")
        }
        (LANGUAGE_GERMAN, false) => format!("{d}.{m}."),
        (LANGUAGE_POLISH | LANGUAGE_RUSSIAN, false) => format!("{d}.{m}"),
        (LANGUAGE_GERMAN | LANGUAGE_POLISH | LANGUAGE_RUSSIAN, true) => format!("{d}.{m}.{y}"),
        (LANGUAGE_FRENCH | LANGUAGE_ITALIAN | LANGUAGE_SPANISH, false) => format!("{d}/{m}"),
        (LANGUAGE_FRENCH | LANGUAGE_ITALIAN | LANGUAGE_SPANISH, true) => format!("{d}/{m}/{y}"),
        (_, false) => format!("{m}/{d}"),
        (_, true) => format!("{m}/{d}/{y}"),
    }
}

/// Seconds a day.
const SECONDS_PER_DAY: i64 = 86_400;
/// The game's language slots whose short date is not the English one.
const LANGUAGE_KOREAN: u8 = 1;
const LANGUAGE_FRENCH: u8 = 2;
const LANGUAGE_GERMAN: u8 = 3;
const LANGUAGE_ITALIAN: u8 = 4;
const LANGUAGE_SPANISH: u8 = 5;
const LANGUAGE_CHINESE_TRADITIONAL: u8 = 6;
const LANGUAGE_CHINESE_SIMPLIFIED: u8 = 7;
const LANGUAGE_JAPANESE: u8 = 8;
const LANGUAGE_POLISH: u8 = 9;
const LANGUAGE_RUSSIAN: u8 = 10;

/// The price a step line shows at `unix` seconds: its last step at or
/// before it.
#[must_use]
pub fn price_at(line: &[Point], unix: u64) -> Option<u32> {
    line.iter().rev().find(|p| p.t <= unix).map(|p| p.price)
}

/// `getPricingHistory`'s path for `id` over `range`.
#[must_use]
pub fn history_path(id: &str, range: HistoryRange) -> String {
    format!("/pricing_history/{id}/{}/{}", range.from_ms, range.to_ms)
}

/// One step of a history line: from `t` (Unix seconds) the price is
/// `price`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    /// When.
    pub t: u64,
    /// The price, gold.
    pub price: u32,
}

/// The buy and sell lines over a range, oldest first, each held out to the
/// range's ends (the site's `unshift` / `push` of the end points).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    /// The range shown.
    pub range: Option<HistoryRange>,
    /// The buy price's steps.
    pub buy: Vec<Point>,
    /// The sell price's steps.
    pub sell: Vec<Point>,
}

impl History {
    /// The lowest and highest price shown, if any.
    #[must_use]
    pub fn price_bounds(&self) -> Option<(u32, u32)> {
        let prices = self.buy.iter().chain(&self.sell).map(|p| p.price);
        let lo = prices.clone().min()?;
        Some((lo, prices.max()?))
    }
}

/// `/pricing_history`'s body over `range`.
///
/// # Errors
///
/// [`PricesError`] when the body is not a JSON array.
pub fn parse_history(body: &[u8], range: HistoryRange) -> Result<History, PricesError> {
    let value = parse(body)?;
    let Value::Array(items) = value else {
        return Err(PricesError::WrongShape);
    };
    let (mut buy, mut sell) = (Vec::new(), Vec::new());
    for item in &items {
        let (Some(t), Some(price)) = (
            item.get("t").and_then(number),
            item.get("p")
                .and_then(number)
                .and_then(|p| u32::try_from(p).ok()),
        ) else {
            continue;
        };
        let is_sell = item.get("s").is_some_and(|s| match s {
            Value::Bool(b) => *b,
            Value::Null => false,
            other => number(other).is_some(),
        });
        let line = if is_sell { &mut sell } else { &mut buy };
        line.push(Point { t, price });
    }
    let (from, to) = (range.from_ms.div_euclid(1000), range.to_ms.div_euclid(1000));
    for line in [&mut buy, &mut sell] {
        line.sort_by_key(|p| p.t);
        if let Some(&first) = line.first()
            && first.t > from
        {
            line.insert(0, Point { t: from, ..first });
        }
        if let Some(&last) = line.last()
            && last.t < to
        {
            line.push(Point { t: to, ..last });
        }
    }
    Ok(History {
        range: Some(range),
        buy,
        sell,
    })
}

/// An item's icon as the server named it: its icon file and dye (the three
/// fields `ItemDye` takes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ItemIcon {
    /// `ItemData.file_id` (masked).
    pub file: u32,
    /// The colour word.
    pub color: u16,
    /// `ItemData.flags`.
    pub flags: u32,
    /// The material id.
    pub material: u8,
}

/// **Dev only** ([`LEARN_ENV`]): the icons learned from the items the
/// client has seen, by [`PRICE_INFO`] id, written as [`ICONS`] rows
/// ([`Self::write`]) to paste into the map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IconBook {
    icons: BTreeMap<String, ItemIcon>,
}

impl IconBook {
    /// Learns `item`'s icon under its [`PRICE_INFO`] id; `true` when that
    /// was new.
    pub fn learn(&mut self, item: &Item) -> bool {
        // An armour piece carries its rune's code too: only the item itself.
        if !QUOTED_TYPES.contains(&item.data.item_type) {
            return false;
        }
        let Some(info) = price_info_of(item) else {
            return false;
        };
        let icon = ItemIcon {
            file: item.data.file_id,
            color: item.data.color,
            flags: item.data.flags,
            material: item.data.material,
        };
        if icon.file == 0 || self.icons.get(info.id) == Some(&icon) {
            return false;
        }
        if self.icons.len() >= MAX_ICONS && !self.icons.contains_key(info.id) {
            return false;
        }
        self.icons.insert(info.id.to_owned(), icon);
        true
    }

    /// Learns `icon` under `id` (tests, shots).
    pub fn insert(&mut self, id: &str, icon: ItemIcon) {
        if self.icons.len() < MAX_ICONS || self.icons.contains_key(id) {
            self.icons.insert(id.to_owned(), icon);
        }
    }

    /// `entry`'s learned icon.
    #[must_use]
    pub fn icon(&self, entry: &Entry) -> Option<ItemIcon> {
        self.icons.get(entry.info.id).copied()
    }

    /// How many icons it holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.icons.len()
    }

    /// Whether it holds none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.icons.is_empty()
    }

    /// One [`ICONS`] row per icon, to paste into the map:
    /// `("id", icon(file, colour, flags, material)), // name`.
    #[must_use]
    pub fn write(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        for (id, i) in &self.icons {
            let name = PRICE_INFO
                .iter()
                .find(|p| p.id == id)
                .map_or("", |p| p.name);
            let _ = writeln!(
                out,
                "    (\"{id}\", icon({}, {:#x}, {:#010x}, {})), // {name}",
                i.file, i.color, i.flags, i.material
            );
        }
        out
    }
}

#[cfg(test)]
mod tests;
