//! GWToolbox's bulk trader transaction (`InventoryManager.cpp`
//! `PendingTransaction`, `ContinueTransaction` 1476-1541, the quote hook
//! 1126-1173): Ctrl held on a trader's "Request Quote" asks for a quantity
//! instead; then, that many times, a quote is asked (`CtoS 76`), the quote
//! taken (`247 TradeQuote`) and the item bought or sold at it (`CtoS 74`),
//! each counted once the trader's success lands (`204`). A wait over three
//! seconds asks again once, then gives up; a trader error cancels.
//!
//! The rules only: the host (`eden-cli` `hud::vendor`) sends and draws.

use crate::eden_text::EdenText;
use crate::inventory::Item;
use crate::inventory::tools::item_type;

/// `TIMER_DIFF(state_timestamp) > 3000`: a wait's limit, ms.
pub const TIMEOUT_MS: u32 = 3_000;
/// `IsRareMaterial`: the material slot (mod `0x2508`'s `arg1`) past 11.
const LAST_COMMON_SLOT: u8 = 11;
/// A common material's trader unit (`floor(quantity / 10)`).
const COMMON_UNIT: u16 = 10;

/// A line for the chat: GWToolbox's log level and the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// `Log::Flash`.
    Flash(EdenText),
    /// `Log::ErrorW`.
    Error(EdenText),
    /// `Log::WarningW`.
    Warning(EdenText),
}

/// `PendingTransaction::State` past the prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Pending,
    Quoting,
    Quoted,
    Transacting,
}

/// What the host does this tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing.
    Wait,
    /// Ask the trader for a quote on the item (`CtoS 76`).
    Quote,
    /// Buy or sell the item at `price` (`CtoS 74`).
    Transact(u32),
    /// Over (`CancelTransaction`), with its line if any; the prompt closes.
    Done(Option<Line>),
}

/// One running bulk transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulkTransact {
    /// The item quoted (the trader's, or the player's for a sell).
    pub item: u32,
    /// A sell (`TraderSell`), else a buy.
    pub selling: bool,
    /// `pending_transaction_amount`: the transactions left.
    amount: u32,
    state: State,
    since: u32,
    price: u32,
    retries: u32,
    /// `pending_cancel_transaction`.
    cancel: bool,
    /// Ended outside a step (`CancelTransaction` in the quote hook).
    ended: Option<Line>,
}

/// The prompt's first quantity (`Draw` 2091-2098): 1 to buy; to sell, the
/// stack, a tenth of it (rounded down) for a common material at the trader.
#[must_use]
pub fn first_amount(selling: bool, item: Option<&Item>) -> u32 {
    let Some(item) = item.filter(|_| selling) else {
        return 1;
    };
    let common = item.data.item_type == item_type::MATERIALS_ZCOINS
        && crate::qol::storage_move::material_slot(item).is_none_or(|s| s <= LAST_COMMON_SLOT);
    if common {
        u32::from(item.quantity.checked_div(COMMON_UNIT).unwrap_or(0))
    } else {
        u32::from(item.quantity)
    }
}

/// `UpdateQuoteHelpText`: the trader's quote help string `help` with
/// `"\n\n" + tail` after it (`{current}\x2\x108\x107{text}\x1`); `None` when
/// the literal is refused.
#[must_use]
pub fn quote_help(help: u32, tail: &str) -> Option<crate::ui_strings::WireText> {
    let head = crate::guild_window::coded_wire(help, &[])?;
    let mut units = head.units().to_vec();
    if units.last() == Some(&eden_text::TERM_FINAL) {
        units.pop();
    }
    units.push(eden_text::CONCAT_CODED);
    units.extend(crate::qol::lines::literal_body(&format!("\n\n{tail}"))?);
    units.push(eden_text::TERM_FINAL);
    crate::chat::line::valid(&units).then(|| crate::ui_strings::WireText::from_wire(units))
}

/// `InputInt`'s edit: below 1 is 1.
#[must_use]
pub const fn edited_amount(n: u32) -> u32 {
    if n < 1 { 1 } else { n }
}

impl BulkTransact {
    /// "Continue": `amount` transactions of `item` from `now` (ms).
    #[must_use]
    pub const fn start(item: u32, selling: bool, amount: u32, now: u32) -> Self {
        Self {
            item,
            selling,
            amount,
            state: State::Pending,
            since: now,
            price: 0,
            retries: 0,
            cancel: false,
            ended: None,
        }
    }

    /// The transactions left.
    #[must_use]
    pub const fn left(&self) -> u32 {
        self.amount
    }

    /// The progress prompt's Cancel (`pending_cancel_transaction`): it stops
    /// at the next step that checks.
    pub const fn cancel(&mut self) {
        self.cancel = true;
    }

    fn set(&mut self, state: State, now: u32) {
        self.state = state;
        self.since = now;
    }

    /// `kVendorQuote`: the trader's quote for `item`. A quote for another
    /// item ends it (the next step) with GWToolbox's error.
    pub fn on_quote(&mut self, item: u32, price: u32, now: u32) {
        if item != self.item {
            self.cancel = true;
            self.ended = Some(Line::Error(EdenText::TransactQuoteOther));
            return;
        }
        self.price = price;
        self.set(State::Quoted, now);
    }

    /// `kVendorTransComplete`: one done.
    pub fn on_complete(&mut self, now: u32) {
        self.amount = self.amount.saturating_sub(1);
        self.set(State::Pending, now);
    }

    /// `GAME_SMSG_TRANSACTION_REJECT`: cancel, with the warning.
    pub fn on_reject(&mut self) -> Line {
        self.cancel = true;
        Line::Warning(EdenText::TransactRejected)
    }

    /// `ContinueTransaction` at `now`; `ready` is `IsMapReady` (else it
    /// cancels).
    pub fn step(&mut self, now: u32, ready: bool) -> Step {
        if let Some(line) = self.ended.take() {
            return Step::Done(Some(line));
        }
        if !ready {
            self.cancel = true;
        }
        let waited = now.saturating_sub(self.since) > TIMEOUT_MS;
        match self.state {
            State::Pending => {
                if self.cancel {
                    return Step::Done(None);
                }
                if self.amount == 0 {
                    return Step::Done(Some(Line::Flash(EdenText::TransactComplete)));
                }
                self.set(State::Quoting, now);
                Step::Quote
            }
            State::Quoting | State::Transacting if waited => {
                if self.retries > 0 {
                    let why = if self.state == State::Quoting {
                        EdenText::TransactQuoteTimeout
                    } else {
                        EdenText::TransactTimeout
                    };
                    return Step::Done(Some(Line::Error(why)));
                }
                self.retries = self.retries.saturating_add(1);
                self.set(State::Pending, now);
                Step::Wait
            }
            State::Quoting | State::Transacting => Step::Wait,
            State::Quoted => {
                self.retries = 0;
                if self.cancel {
                    return Step::Done(None);
                }
                self.set(State::Transacting, now);
                Step::Transact(self.price)
            }
        }
    }
}

#[cfg(test)]
mod tests;
