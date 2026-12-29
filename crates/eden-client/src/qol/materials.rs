//! GWToolbox's Materials window
//! (`Windows/MaterialsWindow.cpp`): its tables (the materials by slot, the
//! five crafted bundles and their recipes), its price texts, and the
//! transaction queue its buttons feed (one trader quote at a time, `CtoS 76`;
//! a buy or sell at the quote, `CtoS 74`, with gold management and stock),
//! its status line and its warnings.
//!
//! | here | `MaterialsWindow.cpp` |
//! |---|---|
//! | [`COMMON`], [`RARE`] | `common_materials` / `rare_materials` 92–126 (GWCA `MaterialSlot`) |
//! | [`BUNDLES`] | `Draw`'s five rows (essence, grail, armor, powerstone, res scroll): two materials, their factors, the crafting gold |
//! | [`price_text`] | `GetPrice(mat1, fac1, mat2, fac2, extra)` 263–281 |
//! | [`conset_text`] | `FullConsPriceTooltip` 284–302 |
//! | [`QuoteQueue`] | `Enqueue` / `Dequeue` / `Update`'s `Idle` → `Quoting` → (a `Quote`) `Dequeue` 315–340, the 100 ms gap after a dequeue, the 3 s quote timeout's `Cancel`, `kVendorQuote` 207–221 |
//! | [`QuoteQueue::advance`] | a `Buy`'s `Quoting` → `ManagingGold` → `Transacting` (`Update` 352–409): the gold check (`manage_gold`: `WithdrawGold`), `TryTransaction`, the count change after `kVendorTransComplete`, each 3 s |
//! | [`QuoteQueue::status_text`], [`QuoteQueue::fraction`] | `Draw`'s status line: `"%s [%d / %d]"` and the `ProgressBar` |
//! | [`QuoteQueue::take_warning`], [`Failure`] | `Cancel(error)`'s `Log::Warning` |
//! | [`bundle_purchases`] | the bundle rows' "Buy" (520–700): the material units to buy, less the stock with `use_stock` |
//!
//! Source: tables and rules transcribed from GWToolbox++ `MaterialsWindow.cpp` (MIT). The slot
//! numbers are GWCA `Constants.h` `MaterialSlot` values.

use std::collections::VecDeque;

use crate::eden_text::{EdenText, decimal, resolve_words, template};
use crate::ui_strings::Language;

/// `MaterialSlot::Count` (the Z-coins excluded: they have no trader).
pub const SLOTS: usize = 38;
/// A quote's wait before the queue is cancelled, ms.
pub const QUOTE_TIMEOUT_MS: u64 = 3000;
/// The gap after a dequeue before the next request, ms.
pub const DEQUEUE_GAP_MS: u64 = 100;

/// GWCA `MaterialSlot` numbers used here.
pub mod slot {
    /// Bone.
    pub const BONE: u8 = 0;
    /// Iron Ingot.
    pub const IRON_INGOT: u8 = 1;
    /// Granite Slab.
    pub const GRANITE_SLAB: u8 = 8;
    /// Pile of Glittering Dust.
    pub const DUST: u8 = 9;
    /// Plant Fiber.
    pub const PLANT_FIBER: u8 = 10;
    /// Feather.
    pub const FEATHER: u8 = 11;
}

/// `common_materials`, GWToolbox's order.
pub const COMMON: [u8; 11] = [0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11];
/// `rare_materials`, GWToolbox's order.
pub const RARE: [u8; 25] = [
    12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 29, 30, 31, 32, 33, 34, 35, 36,
    37,
];

/// One crafted bundle row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bundle {
    /// GWToolbox's English name, shown where the game has none.
    pub name: &'static str,
    /// Its name in the game's strings.
    pub name_id: Option<u32>,
    /// Its icon's file id (`LoadTextureFromFileId`).
    pub icon_file: u32,
    /// The two materials and how many of each (per 1, the trader sells 10).
    pub parts: [(u8, f32); 2],
    /// The crafting gold.
    pub gold: u32,
}

/// `Draw`'s five bundle rows.
pub const BUNDLES: [Bundle; 5] = [
    Bundle {
        name: "Essence of Celerity",
        name_id: Some(75121),
        icon_file: 0x458A7,
        parts: [(slot::FEATHER, 5.0), (slot::DUST, 5.0)],
        gold: 250,
    },
    Bundle {
        name: "Grail of Might",
        name_id: Some(75125),
        icon_file: 0x24BB,
        parts: [(slot::IRON_INGOT, 5.0), (slot::DUST, 5.0)],
        gold: 250,
    },
    Bundle {
        name: "Armor of Salvation",
        name_id: Some(75123),
        icon_file: 0x458A4,
        parts: [(slot::IRON_INGOT, 5.0), (slot::BONE, 5.0)],
        gold: 250,
    },
    Bundle {
        name: "Powerstone of Courage",
        name_id: None,
        icon_file: 0x17000,
        parts: [(slot::GRANITE_SLAB, 10.0), (slot::DUST, 10.0)],
        gold: 1000,
    },
    Bundle {
        name: "Scroll of Resurrection",
        name_id: None,
        icon_file: 0x38458,
        parts: [(slot::PLANT_FIBER, 2.5), (slot::BONE, 2.5)],
        gold: 250,
    },
];

/// A material's price state (GWToolbox's negative sentinels and the quote).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Price {
    /// `PRICE_DEFAULT`: never asked.
    #[default]
    Unknown,
    /// `PRICE_COMPUTING_QUEUE`.
    Queued,
    /// `PRICE_COMPUTING_SENT`.
    Sent,
    /// `PRICE_NOT_AVAILABLE`: the open trader does not sell it.
    NotAvailable,
    /// The quote, gold.
    Gold(u32),
}

/// What a price line says after "Price:".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PriceState {
    /// A material the open trader does not sell.
    NotAvailable,
    /// A material never asked for.
    Unknown,
    /// A request sent.
    Sent,
    /// A request queued.
    Queued,
    /// The total, in tens of gold (hundredths of a "k").
    Total(i64),
}

/// `GetPrice(mat1, fac1, mat2, fac2, extra)`'s state.
fn price_state(prices: &[Price; SLOTS], bundle: &Bundle) -> PriceState {
    let [(m1, f1), (m2, f2)] = bundle.parts;
    let p = |m: u8| prices.get(usize::from(m)).copied().unwrap_or_default();
    let (p1, p2) = (p(m1), p(m2));
    let any = |want: Price| p1 == want || p2 == want;
    if any(Price::NotAvailable) {
        return PriceState::NotAvailable;
    }
    if any(Price::Unknown) {
        return PriceState::Unknown;
    }
    if any(Price::Sent) {
        return PriceState::Sent;
    }
    let (Price::Gold(a), Price::Gold(b)) = (p1, p2) else {
        return PriceState::Queued;
    };
    #[allow(clippy::cast_precision_loss, reason = "gold amounts")]
    let total = (a as f32).mul_add(f1, (b as f32).mul_add(f2, bundle.gold as f32));
    #[allow(clippy::cast_possible_truncation, reason = "a gold amount")]
    let tens = (total / 10.0).round() as i64;
    PriceState::Total(tens)
}

/// A price line in `language`: "Price: 1.75 k", "Price: Computing (in
/// queue)" ...
#[must_use]
pub fn price_line(state: PriceState, language: Language) -> String {
    let word = |t| template(t, language).to_owned();
    let value = match state {
        PriceState::NotAvailable => word(EdenText::MaterialsNotAvailable),
        PriceState::Unknown => "-".to_owned(),
        PriceState::Sent => word(EdenText::MaterialsPriceSent),
        PriceState::Queued => word(EdenText::MaterialsPriceQueued),
        PriceState::Total(tens) => format!("{} k", decimal(tens, 2, false, language)),
    };
    resolve_words(EdenText::MaterialsPrice, [0; 3], [&value, ""], language)
}

/// `GetPrice(mat1, fac1, mat2, fac2, extra)`'s text in `language`.
#[must_use]
pub fn price_text(prices: &[Price; SLOTS], bundle: &Bundle, language: Language) -> String {
    price_line(price_state(prices, bundle), language)
}

/// `FullConsPriceTooltip`: the three consets' materials and crafting gold,
/// in `language`.
#[must_use]
pub fn conset_text(prices: &[Price; SLOTS], language: Language) -> String {
    let p = |m: u8| prices.get(usize::from(m)).copied().unwrap_or_default();
    let mats = [slot::FEATHER, slot::DUST, slot::IRON_INGOT, slot::BONE].map(p);
    let value = if mats.contains(&Price::NotAvailable) {
        template(EdenText::MaterialsNotAvailable, language).to_owned()
    } else if let [
        Price::Gold(feather),
        Price::Gold(dust),
        Price::Gold(iron),
        Price::Gold(bone),
    ] = mats
    {
        let total = iron
            .saturating_mul(10)
            .saturating_add(dust.saturating_mul(10))
            .saturating_add(bone.saturating_mul(5))
            .saturating_add(feather.saturating_mul(5))
            .saturating_add(750);
        format!("{} k", decimal(i64::from(total), 3, true, language))
    } else {
        "-".to_owned()
    };
    resolve_words(
        EdenText::MaterialsConsetPrice,
        [0; 3],
        [&value, ""],
        language,
    )
}

/// The status line's text in `language`: `"%s [%d / %d]"`, "Working" while
/// fewer are done than queued, else "Ready" (GWToolbox's "Cancelled" is
/// never set: its `Cancel` counts the dropped transactions as done).
#[must_use]
pub fn status_line(done: usize, queued: usize, language: Language) -> String {
    let text = if done < queued {
        EdenText::MaterialsWorking
    } else {
        EdenText::MaterialsReady
    };
    let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    resolve_words(text, [n(done), n(queued), 0], ["", ""], language)
}

/// Why the queue was cancelled (`Cancel(error)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// A sell past what the character and storage hold.
    TooMuchGold,
    /// A buy past the gold at hand.
    NotEnoughGold,
    /// No quote within [`QUOTE_TIMEOUT_MS`].
    QuoteTimeout,
    /// The gold did not move in time.
    GoldTimeout,
    /// The trade did not complete in time.
    TradeTimeout,
    /// The open trader has no item of the material.
    NoItem,
    /// A quote for another item came in.
    OtherItem,
}

/// The game's own lines for the two gold failures ("You have too much gold
/// to complete the transaction.", "You do not have enough gold.").
const TOO_MUCH_GOLD: u32 = 1085;
const NOT_ENOUGH_GOLD: u32 = 1086;

impl Failure {
    /// The warning as a chat body: the game's string where it has one, else
    /// Eden's in `language`.
    #[must_use]
    pub fn chat_body(self, language: Language) -> Option<Vec<u16>> {
        use crate::guild_window::{coded, strip_final};
        let client = |id| coded(id, &[]).map(|units| strip_final(&units).to_vec());
        let eden = |text| super::lines::literal_body(template(text, language));
        match self {
            Self::TooMuchGold => client(TOO_MUCH_GOLD),
            Self::NotEnoughGold => client(NOT_ENOUGH_GOLD),
            Self::QuoteTimeout => eden(EdenText::TransactQuoteTimeout),
            Self::GoldTimeout => eden(EdenText::TransactGoldTimeout),
            Self::TradeTimeout => eden(EdenText::TransactTimeout),
            Self::NoItem => eden(EdenText::TransactQuoteFailed),
            Self::OtherItem => eden(EdenText::TransactQuoteOther),
        }
    }
}

/// A transaction's type (`Transaction::Type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A price check.
    Quote,
    /// One trader unit (10) bought at the quote.
    Buy,
    /// One trader unit sold at the quote (the
    /// trader's Sell page, `TraderSell`).
    Sell,
}

/// A sell's gold limit on the character: GWToolbox's `gold_on_character +
/// price > 99999` (`MaterialsWindow.cpp` `Update`, `Quoting` / `ManagingGold`).
pub const SELL_CHARACTER_LIMIT: u32 = 99_999;
/// A deposit's room check: `gold_in_storage < 999999 - price`.
pub const SELL_STORAGE_LIMIT: u32 = 999_999;

/// The common / rare row's "Buy" of `qty`
/// (`Draw`'s `common_qty` / `rare_qty`, at least 1): the trader units to
/// queue for material `slot`; with `use_stock` less the stock (`stock`:
/// bags and storage) — a common material's units are 10 (`stock / 10`), a
/// rare one's 1 (`stock`, as GWToolbox writes it).
#[must_use]
pub fn units_to_buy(slot: u8, qty: u32, stock: u32, use_stock: bool) -> u32 {
    let qty = qty.clamp(1, MAX_UNITS);
    if !use_stock {
        return qty;
    }
    let have = if RARE.contains(&slot) {
        stock
    } else {
        stock.checked_div(10).unwrap_or(0)
    };
    qty.saturating_sub(have)
}

/// `Transaction::State` after `Idle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Quoting,
    ManagingGold,
    Transacting,
}

/// The transaction in flight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InFlight {
    slot: u8,
    item: u32,
    sent_at: u64,
    kind: Kind,
    phase: Phase,
    /// The quote (0: none yet).
    price: u32,
    /// `initial_item_count`.
    count: u32,
}

/// The gold a `Buy` checks (`GetGoldAmountOnCharacter` / `InStorage`) and
/// `manage_gold`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wallet {
    /// On the character.
    pub character: u32,
    /// In storage.
    pub storage: u32,
    /// `settings.manage_gold`.
    pub manage_gold: bool,
}

/// The bundle row's "Buy" for `qty` items: the material slots to buy one
/// trader unit (10) of each, in GWToolbox's order (the two materials
/// alternate); with `use_stock` the stock's units (`stock[i] / 10`, bags
/// and storage) are not bought.
#[must_use]
pub fn bundle_purchases(bundle: &Bundle, qty: u32, stock: [u32; 2], use_stock: bool) -> Vec<u8> {
    let [(m1, f), (m2, _)] = bundle.parts;
    // `5 * qty`, `10 * qty`, `ceil(2.5 * qty)`.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a small whole count"
    )]
    let n = (f * qty.max(1) as f32).ceil() as u32;
    let n = n.min(MAX_UNITS);
    let mut out = Vec::new();
    for i in 0..n {
        for (m, s) in [(m1, stock[0]), (m2, stock[1])] {
            if !use_stock || i < n.saturating_sub(s.checked_div(10).unwrap_or(0)) {
                out.push(m);
            }
        }
    }
    out
}

/// The units one "Buy" queues per material (Eden's bound).
pub const MAX_UNITS: u32 = 250;

/// What the queue asks of the host this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuoteStep {
    /// Nothing to do.
    Idle,
    /// Request a quote for the trader's `item` (`CtoS 76`).
    Request(u32),
    /// `WithdrawGold`: as much as the character can carry.
    Withdraw,
    /// `DepositGold`: as much as storage takes (a sell over the
    /// character's limit).
    Deposit,
    /// Request a Sell-page quote for the player's `item` (`CtoS 76`,
    /// `TraderSell`).
    RequestSell(u32),
    /// `TransactItems` on the Sell page: sell `item` at `price`.
    Sell {
        /// The player's item.
        item: u32,
        /// The quote.
        price: u32,
    },
    /// `TransactItems`: buy `item` at `price` (`CtoS 74`).
    Buy {
        /// The trader's item.
        item: u32,
        /// The quote.
        price: u32,
    },
    /// The queue was cancelled (the failure also kept for
    /// [`QuoteQueue::take_warning`]).
    Cancelled(Failure),
}

/// The quote queue (`transactions` of `Quote` type) and the prices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuoteQueue {
    queue: VecDeque<(u8, Kind)>,
    current: Option<InFlight>,
    last_dequeue: Option<u64>,
    prices: [Price; SLOTS],
    /// `trans_done` / `trans_queued`.
    done: usize,
    queued: usize,
    /// `trans_complete` (`kVendorTransComplete`).
    complete: bool,
    /// The last cancel's failure (`Log::Warning`), until taken.
    warning: Option<Failure>,
}

impl Default for QuoteQueue {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            current: None,
            last_dequeue: None,
            prices: [Price::Unknown; SLOTS],
            done: 0,
            queued: 0,
            complete: false,
            warning: None,
        }
    }
}

impl QuoteQueue {
    /// The prices.
    #[must_use]
    pub const fn prices(&self) -> &[Price; SLOTS] {
        &self.prices
    }

    /// Queued and in flight.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.queue
            .len()
            .saturating_add(usize::from(self.current.is_some()))
    }

    /// `[trans_done / trans_queued]` while anything is queued.
    #[must_use]
    pub const fn progress(&self) -> (usize, usize) {
        (self.done, self.queued)
    }

    /// The status line's text in `language` ([`status_line`]).
    #[must_use]
    pub fn status_text(&self, language: Language) -> String {
        status_line(self.done, self.queued, language)
    }

    /// The progress bar's fill, 0..=1 (`trans_done / trans_queued`, 0
    /// when nothing was queued).
    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.queued == 0 {
            return 0.0;
        }
        #[allow(clippy::cast_precision_loss, reason = "small counts")]
        let f = self.done as f32 / self.queued as f32;
        f.clamp(0.0, 1.0)
    }

    /// The last cancel's failure (GWToolbox's `Log::Warning`), once.
    pub const fn take_warning(&mut self) -> Option<Failure> {
        self.warning.take()
    }

    /// `EnqueueQuote(material)` (a "Price Check" button: both of a bundle's).
    pub fn enqueue(&mut self, slot: u8) {
        self.enqueue_kind(slot, Kind::Quote);
    }

    /// `EnqueuePurchase(material)`: one trader unit.
    pub fn enqueue_buy(&mut self, slot: u8) {
        self.enqueue_kind(slot, Kind::Buy);
    }

    /// `EnqueueSell(material)`: one trader unit.
    pub fn enqueue_sell(&mut self, slot: u8) {
        self.enqueue_kind(slot, Kind::Sell);
    }

    /// `kVendorTransComplete`.
    pub const fn on_complete(&mut self) {
        self.complete = true;
    }

    fn enqueue_kind(&mut self, slot: u8, kind: Kind) {
        if usize::from(slot) >= SLOTS {
            return;
        }
        if self.queue.is_empty() && self.current.is_none() {
            self.done = 0;
            self.queued = 0;
        }
        self.queued = self.queued.saturating_add(1);
        self.queue.push_back((slot, kind));
        if let Some(p) = self.prices.get_mut(usize::from(slot))
            && !matches!(p, Price::Gold(_))
        {
            *p = Price::Queued;
        }
    }

    /// `Cancel(error)`: [`Self::cancel`] with the warning kept for
    /// [`Self::take_warning`].
    fn fail(&mut self, why: Failure) -> QuoteStep {
        self.cancel();
        self.warning = Some(why);
        QuoteStep::Cancelled(why)
    }

    /// `Cancel`: everything queued or in flight dropped, each counted as
    /// done (its `Dequeue`); their prices back to unknown.
    pub fn cancel(&mut self) {
        let mut slots: Vec<u8> = self.queue.drain(..).map(|(s, _)| s).collect();
        slots.extend(self.current.take().map(|c| c.slot));
        self.done = self.done.saturating_add(slots.len());
        self.complete = false;
        for s in slots {
            if let Some(p) = self.prices.get_mut(usize::from(s))
                && matches!(p, Price::Queued | Price::Sent)
            {
                *p = Price::Unknown;
            }
        }
    }

    /// `Update` at `now` ms: `trader_open` (the vendor frame); `item_of`
    /// finds the open trader's Buy-page item of a material slot
    /// (`GetVendorItem`).
    pub fn step(
        &mut self,
        now: u64,
        trader_open: bool,
        item_of: impl Fn(u8) -> Option<u32>,
    ) -> QuoteStep {
        self.advance(now, trader_open, item_of, Wallet::default(), |_| 0)
    }

    /// [`Self::step`] with a `Buy`'s inputs: `wallet`, and `count_of` (a
    /// material slot's units in the bags, `CountItemByMaterialSlot`'s
    /// Backpack..Bag 2).
    pub fn advance(
        &mut self,
        now: u64,
        trader_open: bool,
        item_of: impl Fn(u8) -> Option<u32>,
        wallet: Wallet,
        count_of: impl Fn(u8) -> u32,
    ) -> QuoteStep {
        self.advance_with(now, trader_open, |s, _| item_of(s), wallet, count_of)
    }

    /// The quote came in (`Quoting`, a price): the gold step it needs, or a
    /// cancel when the gold cannot be made to fit; then `ManagingGold`.
    fn quoted(&mut self, mut c: InFlight, now: u64, wallet: Wallet) -> QuoteStep {
        let mut out = QuoteStep::Idle;
        if c.kind == Kind::Sell {
            if wallet.character.saturating_add(c.price) > SELL_CHARACTER_LIMIT {
                let room = wallet.storage < SELL_STORAGE_LIMIT.saturating_sub(c.price);
                if !(wallet.manage_gold && room) {
                    return self.fail(Failure::TooMuchGold);
                }
                out = QuoteStep::Deposit;
            }
        } else if wallet.character < c.price {
            let total = wallet.character.saturating_add(wallet.storage);
            if !(wallet.manage_gold && total >= c.price) {
                return self.fail(Failure::NotEnoughGold);
            }
            out = QuoteStep::Withdraw;
        }
        c.phase = Phase::ManagingGold;
        c.sent_at = now;
        self.current = Some(c);
        out
    }

    /// [`Self::advance`] with `item_of` by the
    /// transaction's kind (`GetVendorItem(material, TraderBuy | TraderSell)`:
    /// a `Sell` finds the player's item on the trader's Sell page).
    pub fn advance_with(
        &mut self,
        now: u64,
        trader_open: bool,
        item_of: impl Fn(u8, Kind) -> Option<u32>,
        wallet: Wallet,
        count_of: impl Fn(u8) -> u32,
    ) -> QuoteStep {
        if !trader_open {
            // `if (!GetVendorFrame) { trans->state = Idle; }`: asked again
            // when a trader opens.
            if let Some(c) = self.current.take() {
                self.queue.push_front((c.slot, c.kind));
            }
            return QuoteStep::Idle;
        }
        if let Some(mut c) = self.current {
            let late = now.saturating_sub(c.sent_at) > QUOTE_TIMEOUT_MS;
            match c.phase {
                Phase::Quoting if c.price == 0 => {
                    if late {
                        return self.fail(Failure::QuoteTimeout);
                    }
                    return QuoteStep::Idle;
                }
                Phase::Quoting => return self.quoted(c, now, wallet),
                Phase::ManagingGold => {
                    let waiting = if c.kind == Kind::Sell {
                        wallet.character.saturating_add(c.price) > SELL_CHARACTER_LIMIT
                    } else {
                        wallet.character < c.price
                    };
                    if waiting {
                        if late {
                            return self.fail(Failure::GoldTimeout);
                        }
                        return QuoteStep::Idle;
                    }
                    c.count = count_of(c.slot);
                    c.phase = Phase::Transacting;
                    c.sent_at = now;
                    self.current = Some(c);
                    return if c.kind == Kind::Sell {
                        QuoteStep::Sell {
                            item: c.item,
                            price: c.price,
                        }
                    } else {
                        QuoteStep::Buy {
                            item: c.item,
                            price: c.price,
                        }
                    };
                }
                Phase::Transacting => {
                    if self.complete && count_of(c.slot) != c.count {
                        self.complete = false;
                        self.dequeue(now);
                        return QuoteStep::Idle;
                    }
                    if late {
                        return self.fail(Failure::TradeTimeout);
                    }
                    return QuoteStep::Idle;
                }
            }
        }
        if self
            .last_dequeue
            .is_some_and(|t| now.saturating_sub(t) < DEQUEUE_GAP_MS)
        {
            return QuoteStep::Idle;
        }
        let Some((slot, kind)) = self.queue.pop_front() else {
            return QuoteStep::Idle;
        };
        let Some(item) = item_of(slot, kind) else {
            // GWToolbox cancels ("Failed to quote for item"); the material
            // is marked not available.
            if let Some(p) = self.prices.get_mut(usize::from(slot)) {
                *p = Price::NotAvailable;
            }
            return self.fail(Failure::NoItem);
        };
        if let Some(p) = self.prices.get_mut(usize::from(slot))
            && !matches!(p, Price::Gold(_))
        {
            *p = Price::Sent;
        }
        self.current = Some(InFlight {
            slot,
            item,
            sent_at: now,
            kind,
            phase: Phase::Quoting,
            price: 0,
            count: 0,
        });
        if kind == Kind::Sell {
            QuoteStep::RequestSell(item)
        } else {
            QuoteStep::Request(item)
        }
    }

    /// `Dequeue`: the transaction done.
    fn dequeue(&mut self, now: u64) {
        self.current = None;
        self.done = self.done.saturating_add(1);
        self.last_dequeue = Some(now);
    }

    /// `kVendorQuote(item, price)` at `now`: the price of the quote in
    /// flight; another item's quote cancels (`true` when it was ours).
    pub fn on_quote(&mut self, now: u64, item: u32, price: u32) -> bool {
        let Some(c) = self.current else {
            return false;
        };
        if c.item != item {
            let _ = self.fail(Failure::OtherItem);
            return false;
        }
        if let Some(p) = self.prices.get_mut(usize::from(c.slot)) {
            *p = Price::Gold(price);
        }
        match c.kind {
            Kind::Quote => self.dequeue(now),
            // A `Buy` / `Sell` goes on at the quote (a price of 0 waits, as
            // GWToolbox's).
            Kind::Buy | Kind::Sell => {
                self.current = Some(InFlight { price, ..c });
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
