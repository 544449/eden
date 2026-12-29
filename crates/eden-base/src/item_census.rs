//! The item census log for live runs.
//! `EDEN_ITEM_LOG=<path>` (off by default) appends one JSON line per unique
//! item the session decodes (keyed by model id, model file id and code
//! stream), with where it was seen: a carried bag, storage, the equipped
//! items, a merchant's / trader's / collector's / crafter's list, a trade
//! offer, a salvage, a trader quote (its price), or only its detail
//! packet (written when the log closes).
//!
//! Each line: the source, the item's type, material, dye word, interaction
//! flags, value, formula, count, the model id and model file id, the code
//! stream (rvals) in hex, the raw name words and the name Eden shows today (the
//! item's coded name without colour or count,
//! `eden_client::inventory::naming::coded_name`). **Privacy:** both strings go
//! through `eden_client::inventory::census::redacted_words`: every literal run
//! (a customized item's or an inscription's player name) is written as
//! `<name>`. Nothing else of the session is written.
//!
//! The item's context arrives after its detail (`353` before `318` / the
//! service list), so a detail is held by item id until its first context;
//! a context seen first waits for the detail. A quote of an item already
//! written adds one quote line for it.
//!
//! Eden-original (diagnostics).

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Write;

use eden_client::inventory::{HighDetail, Item, ItemData, NO_PROFESSION, bag_type, census, naming};
use eden_client::vendor::service;
use eden_link::game::{
    CharacterMisc, ItemDetailHigh, ItemDetailLow, ItemMessage, TradeMessage, WordList,
};

/// The switch: the log's path.
pub const ITEM_LOG_ENV: &str = "EDEN_ITEM_LOG";

/// What a line's item is keyed by: model id, model file id, codes.
type Key = (u32, u32, Vec<u32>);

/// Where an item was seen, and a quote's price.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Context {
    source: &'static str,
    price: Option<u32>,
}

/// An item's last detail.
#[derive(Clone, Debug)]
struct Detail {
    low: ItemDetailLow,
    high: Option<ItemDetailHigh>,
    count: Option<u32>,
}

/// The census: the details held, the bags' types, the lines written.
pub struct ItemCensus {
    details: HashMap<u32, Detail>,
    contexts: HashMap<u32, Context>,
    written_ids: HashSet<u32>,
    bags: HashMap<u16, u8>,
    service_items: Vec<u32>,
    seen: HashSet<Key>,
    quoted: HashSet<Key>,
    out: Box<dyn Write + Send>,
}

impl std::fmt::Debug for ItemCensus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ItemCensus")
            .field("seen", &self.seen.len())
            .finish_non_exhaustive()
    }
}

/// A bag type's source name.
const fn bag_source(bag: Option<u8>) -> &'static str {
    match bag {
        Some(bag_type::INVENTORY) => "inventory",
        Some(bag_type::EQUIPPED) => "equipped",
        Some(bag_type::UNCLAIMED) => "unclaimed",
        Some(bag_type::STORAGE) => "storage",
        Some(bag_type::MATERIALS) => "materials",
        _ => "bag",
    }
}

/// A transaction kind's list name.
const fn service_source(transaction: u8) -> &'static str {
    match transaction {
        service::BUY => "merchant",
        service::SELL => "merchant_sell",
        service::TRADE_BUY => "trader",
        service::TRADE_SELL => "trader_sell",
        service::CRAFT => "crafter",
        service::COLLECT => "collector",
        service::CUSTOMIZE => "customize",
        _ => "service",
    }
}

/// `v` as a JSON string body (the redacted words are ASCII; escaped anyway).
fn json_str(v: &str) -> String {
    let mut s = String::with_capacity(v.len().saturating_add(2));
    s.push('"');
    for c in v.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(s, "\\u{:04x}", u32::from(c));
            }
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

/// `Option<u32>` as JSON.
fn json_opt(v: Option<u32>) -> String {
    v.map_or_else(|| "null".to_owned(), |v| v.to_string())
}

impl ItemCensus {
    /// A census writing to `out`.
    pub fn new(out: Box<dyn Write + Send>) -> Self {
        Self {
            details: HashMap::new(),
            contexts: HashMap::new(),
            written_ids: HashSet::new(),
            bags: HashMap::new(),
            service_items: Vec::new(),
            seen: HashSet::new(),
            quoted: HashSet::new(),
            out,
        }
    }

    /// The census [`ITEM_LOG_ENV`] asks for (appending), if any.
    pub fn from_env() -> Option<Self> {
        let path = std::env::var_os(ITEM_LOG_ENV)?;
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            Ok(f) => {
                // The path only at DEBUG.
                tracing::info!("item census: logging to the {ITEM_LOG_ENV} file");
                tracing::debug!("item census: the log is {}", path.to_string_lossy());
                Some(Self::new(Box::new(std::io::BufWriter::new(f))))
            }
            Err(e) => {
                tracing::warn!(error = %e, "item census: cannot open the log");
                None
            }
        }
    }

    /// One item message.
    pub fn observe(&mut self, m: &ItemMessage) {
        match m {
            ItemMessage::DetailLow(lo) | ItemMessage::DetailLowReset(lo) => {
                self.detail(*lo, None);
            }
            ItemMessage::DetailAll(lo, hi) | ItemMessage::DetailAllReset(lo, hi) => {
                self.detail(*lo, Some(hi.clone()));
            }
            ItemMessage::DetailHigh { item, high } => {
                if let Some(d) = self.details.get_mut(item) {
                    d.high = Some(high.clone());
                    self.written_ids.remove(item);
                    self.try_write(*item);
                }
            }
            &ItemMessage::Count { item, quantity } => {
                if let Some(d) = self.details.get_mut(&item) {
                    d.count = Some(quantity);
                }
            }
            &ItemMessage::AddBag {
                bag_type, bag_id, ..
            } => {
                self.bags.insert(bag_id, bag_type);
            }
            &ItemMessage::Place { item, bag_id, .. } => {
                let source = bag_source(self.bags.get(&bag_id).copied());
                self.context(item, source, None);
            }
            ItemMessage::Trade(TradeMessage::ItemReview { item, .. }) => {
                self.context(*item, "trade", None);
            }
            ItemMessage::SalvageBegin { item, .. } => self.context(*item, "salvage", None),
            ItemMessage::Service(c) => self.service(c),
            _ => {}
        }
    }

    /// The merchant / trader lists and the trader's quotes.
    fn service(&mut self, c: &CharacterMisc) {
        match c {
            CharacterMisc::Words {
                list: WordList::ItemList,
                words,
            } => self.service_items.extend(words.iter().copied()),
            CharacterMisc::ServiceInventory { transaction, .. }
            | CharacterMisc::ServiceTrade { transaction, .. } => {
                let source = service_source(*transaction);
                for item in std::mem::take(&mut self.service_items) {
                    self.context(item, source, None);
                }
            }
            CharacterMisc::TradeQuote {
                values: [item, price],
            } => self.context(*item, "quote", Some(*price)),
            _ => {}
        }
    }

    fn detail(&mut self, low: ItemDetailLow, high: Option<ItemDetailHigh>) {
        let item = low.item;
        self.details.insert(
            item,
            Detail {
                low,
                high,
                count: None,
            },
        );
        self.written_ids.remove(&item);
        self.try_write(item);
    }

    fn context(&mut self, item: u32, source: &'static str, price: Option<u32>) {
        let ctx = Context { source, price };
        let fresh = self.contexts.insert(item, ctx) != Some(ctx);
        if fresh || price.is_some() {
            self.written_ids.remove(&item);
        }
        self.try_write(item);
    }

    /// Writes `item`'s line once it has a detail and a context.
    fn try_write(&mut self, item: u32) {
        if self.written_ids.contains(&item) {
            return;
        }
        let (Some(d), Some(&ctx)) = (self.details.get(&item), self.contexts.get(&item)) else {
            return;
        };
        let d = d.clone();
        self.written_ids.insert(item);
        self.write(&d, ctx);
    }

    /// One line for `d` seen at `ctx`, unless its key was written (a quote:
    /// once more, with the price).
    fn write(&mut self, d: &Detail, ctx: Context) {
        let model = d.high.as_ref().map_or(0, |h| h.field_28);
        let codes = d.high.as_ref().map_or_default(|h| h.codes.clone());
        let key = (model, d.low.file_id, codes);
        let new = if ctx.price.is_some() {
            self.seen.insert(key.clone()) | self.quoted.insert(key)
        } else {
            self.seen.insert(key)
        };
        if !new {
            return;
        }
        let line = line(d, ctx);
        if let Err(e) = writeln!(self.out, "{line}").and_then(|()| self.out.flush()) {
            tracing::warn!(error = %e, "item census: write failed");
        }
    }

    /// Writes every detail never seen in a context (source `detail`).
    pub fn finish(&mut self) {
        let mut ids: Vec<u32> = self
            .details
            .keys()
            .filter(|i| !self.contexts.contains_key(i))
            .copied()
            .collect();
        ids.sort_unstable();
        for item in ids {
            if let Some(d) = self.details.get(&item).cloned() {
                self.write(
                    &d,
                    Context {
                        source: "detail",
                        price: None,
                    },
                );
            }
        }
        self.details.retain(|i, _| self.contexts.contains_key(i));
    }
}

impl Drop for ItemCensus {
    fn drop(&mut self) {
        self.finish();
    }
}

/// `d`'s JSON line at `ctx`.
fn line(d: &Detail, ctx: Context) -> String {
    let lo = &d.low;
    let hi = d.high.as_ref();
    let codes: Vec<String> =
        hi.map_or_default(|h| h.codes.iter().map(|c| format!("\"{c:08x}\"")).collect());
    // The message's name is unterminated; terminated as the store keeps it,
    // else it never parses.
    let name = hi.map(|h| {
        /// `eden_text::TERM_FINAL`.
        const TERM_FINAL: u16 = 0;
        let mut units = h.name.clone();
        if units.last() != Some(&TERM_FINAL) {
            units.push(TERM_FINAL);
        }
        census::redacted_words(&units)
    });
    let shown = item_of(d).and_then(|it| naming::coded_name(&it, naming::flag::NONE, 0));
    let shown = shown.map(|w| w.redacted_words());
    let json_name = |n: Option<String>| n.map_or_else(|| "null".to_owned(), |n| json_str(&n));
    format!(
        "{{\"source\":{},\"price\":{},\"item_type\":{},\"material\":{},\"dye\":{},\
         \"flags\":\"{:08x}\",\"value\":{},\"formula\":{},\"salvageable\":{},\"count\":{},\
         \"model_id\":{},\"model_file_id\":{},\"field_2c\":{},\"codes\":[{}],\"name\":{},\
         \"shown\":{}}}",
        json_str(ctx.source),
        json_opt(ctx.price),
        lo.item_type,
        lo.material,
        lo.field_22,
        lo.flags,
        lo.value,
        lo.formula,
        lo.salvageable,
        json_opt(d.count),
        json_opt(hi.map(|h| h.field_28)),
        lo.file_id,
        json_opt(hi.map(|h| h.field_2c)),
        codes.join(","),
        json_name(name),
        json_name(shown),
    )
}

/// `d` as the store's item (for its shown name).
fn item_of(d: &Detail) -> Option<Item> {
    let hi = d.high.as_ref()?;
    let count = u16::try_from(hi.field_2c & u32::from(u16::MAX)).unwrap_or(u16::MAX);
    Some(Item {
        data: ItemData {
            file_id: d.low.file_id,
            item_type: d.low.item_type,
            material: d.low.material,
            color: d.low.field_22,
            value: d.low.value,
            flags: d.low.flags,
        },
        quantity: d.count.and_then(|c| u16::try_from(c).ok()).unwrap_or(count),
        formula: d.low.formula,
        salvageable: d.low.salvageable,
        high: Some(HighDetail {
            model_id: hi.field_28,
            count,
            name: eden_client::agent_text::names::wire_name(&hi.name),
            codes: hi.codes.clone(),
        }),
        at: None,
        profession: NO_PROFESSION,
        customized: false,
    })
}

#[cfg(test)]
mod tests;
