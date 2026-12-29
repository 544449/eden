//! The trader's Buy and Sell pages:
//! a quote per item, then a
//! buy or a sale at the quoted price.

use std::collections::BTreeSet;

use super::{TransactCommand, error_text, service};

/// A price check carries at most this many.
pub const PRICE_CHECK_ITEMS: usize = 16;

/// Both pages' success sound: the merchant Buy's.
pub const SOUND_TRADE_SUCCESS: u32 = super::SOUND_BUY_SUCCESS;

/// Transaction error 10: on the Buy page while a quote is asked, the
/// quoted row leaves the list.
pub const ERROR_ITEM_GONE: u32 = 10;

/// The Buy page's error box.
pub const BUY_ERROR_CHILD: u32 = 0xf;
/// The Sell page's.
pub const SELL_ERROR_CHILD: u32 = 4;

/// The trade catalog ids the Sell page's item filter and the Buy page read.
/// Names are assumed from the item types they take.
pub mod catalog {
    /// Dyes (item type 10, dye colour not 0, 1 or 14).
    pub const DYES: u32 = 10;
    /// Rare materials (type 11 with flag `0x20`).
    pub const RARE_MATERIALS: u32 = 0xb;
    /// Type 14 items; the Buy page's help is [`super::SCROLL_HELP`].
    pub const SCROLLS: u32 = 0xe;
    /// Type 31 items.
    pub const TYPE_31: u32 = 0x1f;
    /// Upgrades (type 8 with component target 0); the Buy page makes the
    /// profession buttons.
    pub const RUNES: u32 = 0x101;
    /// Common materials (type 11 without flags `0x20`, `0x20000`).
    pub const COMMON_MATERIALS: u32 = 0x102;
}

/// The Buy page's help text for [`catalog::SCROLLS`] (`0x18643`, else
/// `0x41b`).
pub const SCROLL_HELP: u32 = 0x1_8643;

/// Profession id 0: the "common" button's filter, and the
/// profession an item with none answers.
pub const PROFESSION_COMMON: u8 = 0;

/// The profession of each button, left to right (the last is
/// [`PROFESSION_COMMON`]; one radio group).
pub const PROFESSION_BUTTONS: [u8; 11] = [1, 2, 3, 4, 5, 6, 7, 8, 10, 9, PROFESSION_COMMON];

/// The first button's id.
pub const PROFESSION_FIRST_CHILD: u32 = 3;

/// The button checked for the player's primary profession (`0..=10`); the
/// inverse of [`PROFESSION_BUTTONS`].
pub const PRESELECT_CHILD: [u32; 11] = [0xd, 3, 4, 5, 6, 7, 8, 9, 0xa, 0xc, 0xb];

/// A profession filter: whether a row whose item has
/// profession `item` shows. [`PROFESSION_COMMON`] shows items
/// with no profession (0, or [`crate::inventory::NO_PROFESSION`]); any
/// other filter shows that profession's items.
#[must_use]
pub const fn shows(filter: u8, item: u8) -> bool {
    if filter == PROFESSION_COMMON {
        item == PROFESSION_COMMON || item == crate::inventory::NO_PROFESSION
    } else {
        item == filter
    }
}

/// Item types [`takes`] tests.
mod item_type {
    /// An upgrade component.
    pub(super) const UPGRADE: u8 = 8;
    /// A dye.
    pub(super) const DYE: u8 = 10;
    /// A material.
    pub(super) const MATERIAL: u8 = 11;
    /// [`super::catalog::SCROLLS`]' type.
    pub(super) const SCROLL: u8 = 14;
    /// [`super::catalog::TYPE_31`]'s type.
    pub(super) const TYPE_31: u8 = 31;
}

/// Item flag bits [`takes`] reads.
mod flag {
    /// Refuses every catalog's material and dye arm.
    pub(super) const UNTRADED: u32 = 0x100;
    /// A rare material.
    pub(super) const RARE: u32 = 0x20;
    /// Refuses a common material.
    pub(super) const NOT_COMMON: u32 = 0x2_0000;
    /// Refuses an upgrade.
    pub(super) const NOT_UPGRADE: u32 = 0x80_0000;
}

/// The dye colour's item-value code (`0x24e`, default `0xe`).
const DYE_COLOR_OPCODE: u32 = 0x24e;
/// Its default (no code).
const DYE_COLOR_NONE: u32 = 0xe;
/// Dye colours the dye catalog refuses (`1 << colour & 0x4003`, colour
/// below 15).
const DYE_COLORS_REFUSED: u32 = 0x4003;
/// The colours the mask covers.
const DYE_COLOR_LIMIT: u32 = 15;
/// The component target type's code (`0x25b`, default `0x2e`),
/// read for a type-8 item.
const TARGET_OPCODE: u32 = 0x25b;
/// Its default.
const TARGET_NONE: u32 = 0x2e;
/// The target type the rune catalog takes.
const TARGET_ANY: u32 = 0;

/// The end of the item-value code stream.
const CODES_END: u32 = 0xc000_0000;
/// A code's opcode: `code >> 20 & 0x3ff`.
const OPCODE_SHIFT: u32 = 20;
/// An item value: `code >> 8 & 0x3ff`.
const RVAL2_SHIFT: u32 = 8;
/// Both fields' width.
const FIELD_MASK: u32 = 0x3ff;

/// An item value for `(opcode, default)`: bits 8..18 of the
/// first code with `opcode`.
pub(super) fn find_rval2(codes: &[u32], opcode: u32, default: u32) -> u32 {
    codes
        .iter()
        .take_while(|&&c| c != CODES_END)
        .find(|&&c| c >> OPCODE_SHIFT & FIELD_MASK == opcode)
        .map_or(default, |&c| c >> RVAL2_SHIFT & FIELD_MASK)
}

/// What the Sell page's item filter reads of one item.
#[derive(Clone, Copy, Debug)]
pub struct FilterItem<'a> {
    /// The item type.
    pub item_type: u8,
    /// The item flags.
    pub flags: u32,
    /// The high-detail code stream; empty when not known (the codes' defaults
    /// answer then).
    pub codes: &'a [u32],
}

/// The Sell page's item filter: whether it lists `item` under `catalog`. Every
/// catalog not named refuses.
#[must_use]
pub fn takes(catalog: u32, item: FilterItem<'_>) -> bool {
    let flags = item.flags;
    match catalog {
        catalog::DYES => {
            if flags & flag::UNTRADED != 0 || item.item_type != item_type::DYE {
                return false;
            }
            let colour =
                crate::agent_model::wield::find_rvals(item.codes, DYE_COLOR_OPCODE, DYE_COLOR_NONE);
            !(colour < DYE_COLOR_LIMIT && (1 << colour) & DYE_COLORS_REFUSED != 0)
        }
        catalog::RARE_MATERIALS => {
            flags & flag::UNTRADED == 0
                && item.item_type == item_type::MATERIAL
                && flags & flag::RARE != 0
        }
        catalog::COMMON_MATERIALS => {
            flags & (flag::UNTRADED | flag::RARE) == 0
                && item.item_type == item_type::MATERIAL
                && flags & flag::NOT_COMMON == 0
        }
        catalog::SCROLLS => item.item_type == item_type::SCROLL,
        catalog::TYPE_31 => item.item_type == item_type::TYPE_31,
        catalog::RUNES => {
            item.item_type == item_type::UPGRADE
                && find_rval2(item.codes, TARGET_OPCODE, TARGET_NONE) == TARGET_ANY
                && flags & flag::NOT_UPGRADE == 0
        }
        _ => false,
    }
}

/// A trader page's state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TraderState {
    /// Created, no list yet.
    #[default]
    Init,
    /// Idle.
    Idle,
    /// A quote was asked.
    QuotePending,
    /// A quote is held.
    HaveQuote,
    /// A buy or sale at the quote was sent.
    TransactPending,
}

/// What a refused transaction does to the page ([`TraderPage::on_error`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraderFailure {
    /// The error box's text (the error's text).
    pub text: u32,
    /// The page's error box ([`BUY_ERROR_CHILD`] / [`SELL_ERROR_CHILD`]).
    pub child: u32,
    /// The idle reset's cancel (a quote was asked).
    pub cancel: Option<TransactCommand>,
}

/// What an inventory change does to the Sell page ([`TraderPage::on_inventory`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InventoryOutcome {
    /// The idle reset's cancel.
    pub cancel: Option<TransactCommand>,
    /// The sale went through: [`SOUND_TRADE_SUCCESS`].
    pub sound: Option<u32>,
}

/// One trader page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TraderPage {
    /// `TRADE_BUY` or `TRADE_SELL`.
    pub service: u8,
    /// The trade catalog id.
    pub catalog: u32,
    /// Each row's count override; the Sell page asks a quote only for a stack
    /// of at least this many.
    pub count_override: u32,
    /// The state.
    pub state: TraderState,
    /// The quoted (or asked) item.
    pub quote_item: u32,
    /// The quoted price.
    pub price: u32,
    /// `(item, shown price)`: the Buy list; on the Sell page the prices the
    /// value list and the sales gave its rows.
    pub rows: Vec<(u32, u32)>,
    /// The Sell rows already price-checked (a row's add sends it once).
    checked: BTreeSet<u32>,
    /// The checked profession button ([`PROFESSION_BUTTONS`]).
    pub profession_checked: Option<u8>,
    /// The profession the rows are filtered by ([`shows`]); a new list
    /// shows every row until a button is checked.
    pub profession_filter: Option<u8>,
    /// A list came: [`Self::preselect`] checks the primary's button.
    preselect_due: bool,
}

impl TraderPage {
    /// A new page for `service` with no catalog (tests, and before the
    /// create's parameters are known).
    #[must_use]
    pub fn new(service: u8) -> Self {
        Self {
            service,
            ..Self::default()
        }
    }

    /// A newly opened page: the Buy page waits for its list; the Sell page
    /// opens idle.
    #[must_use]
    pub fn opened(service: u8, catalog: u32, count_override: u32) -> Self {
        let state = if service == service::TRADE_SELL {
            TraderState::Idle
        } else {
            TraderState::Init
        };
        Self {
            service,
            catalog,
            count_override,
            state,
            ..Self::default()
        }
    }

    /// The Buy page's help override ([`SCROLL_HELP`]).
    #[must_use]
    pub fn help(&self) -> Option<u32> {
        (self.service == service::TRADE_BUY && self.catalog == catalog::SCROLLS)
            .then_some(SCROLL_HELP)
    }

    /// The Sell page's error box, else the Buy page's.
    const fn error_child(&self) -> u32 {
        if self.service == service::TRADE_SELL {
            SELL_ERROR_CHILD
        } else {
            BUY_ERROR_CHILD
        }
    }

    /// The idle reset: a quote asked or held is cancelled (`CtoS 75`);
    /// the item and the price clear; the page is idle.
    pub fn reset(&mut self) -> Option<TransactCommand> {
        let cancel = matches!(
            self.state,
            TraderState::QuotePending | TraderState::HaveQuote
        )
        .then_some(TransactCommand::Cancel {
            service: self.service,
        });
        self.quote_item = 0;
        self.price = 0;
        self.state = TraderState::Idle;
        cancel
    }

    /// The item-value list: the Buy page resets and lists one row per id;
    /// the Sell page prices the rows it holds and stays as it is.
    pub fn set_list(&mut self, ids: &[u32], values: &[u32]) -> Option<TransactCommand> {
        let pairs = ids.iter().copied().zip(values.iter().copied());
        if self.service == service::TRADE_SELL {
            for (item, price) in pairs {
                self.set_price(item, price);
            }
            return None;
        }
        let cancel = self.reset();
        self.rows = pairs.collect();
        // The list is rebuilt with every row shown; the buttons keep their
        // check until the preselect.
        self.profession_filter = None;
        self.preselect_due = self.has_professions();
        cancel
    }

    /// The Buy page of the rune catalog has the profession buttons.
    #[must_use]
    pub fn has_professions(&self) -> bool {
        self.service == service::TRADE_BUY && self.catalog == catalog::RUNES
    }

    /// A profession button turned on (a radio button's click, also when it was
    /// already on): the rows filter by it.
    pub fn check_profession(&mut self, profession: u8) {
        if !self.has_professions() || !PROFESSION_BUTTONS.contains(&profession) {
            return;
        }
        self.profession_checked = Some(profession);
        self.profession_filter = Some(profession);
    }

    /// After every list: the controlled agent's primary profession `p <= 10`
    /// checks its button and filters the rows. Once per list; `None` (not
    /// known) waits.
    pub fn preselect(&mut self, primary: Option<u8>) {
        if !self.preselect_due {
            return;
        }
        let Some(p) = primary else {
            return;
        };
        self.preselect_due = false;
        self.check_profession(p);
    }

    /// The Buy row of an item with profession `item` shows under the
    /// filter.
    #[must_use]
    pub const fn row_shown(&self, item: u8) -> bool {
        match self.profession_filter {
            Some(filter) => shows(filter, item),
            None => true,
        }
    }

    /// One row's shown price, added when the row is new.
    fn set_price(&mut self, item: u32, price: u32) {
        match self.rows.iter_mut().find(|r| r.0 == item) {
            Some(row) => row.1 = price,
            None => self.rows.push((item, price)),
        }
    }

    /// The price a row shows, if the trader named one.
    #[must_use]
    pub fn price_of(&self, item: u32) -> Option<u32> {
        self.rows.iter().find(|r| r.0 == item).map(|r| r.1)
    }

    /// The quote button is enabled: idle, a row selected, and on the Sell
    /// page a stack of at least [`Self::count_override`]
    /// (the selected item's count).
    #[must_use]
    pub fn quote_enabled(&self, selected_count: Option<u32>) -> bool {
        self.state == TraderState::Idle
            && selected_count
                .is_some_and(|c| self.service != service::TRADE_SELL || c >= self.count_override)
    }

    /// Request Quote on `item`: idle only; then the page waits.
    pub fn request_quote(&mut self, item: u32) -> Option<TransactCommand> {
        if self.state != TraderState::Idle || item == 0 {
            return None;
        }
        self.state = TraderState::QuotePending;
        self.quote_item = item;
        Some(TransactCommand::Quote {
            service: self.service,
            item,
        })
    }

    /// `247 TradeQuote`: taken while the page waits for that item.
    pub fn on_quote(&mut self, item: u32, price: u32) -> bool {
        if self.state != TraderState::QuotePending || item != self.quote_item {
            return false;
        }
        self.state = TraderState::HaveQuote;
        self.price = price;
        true
    }

    /// Buy or Sell is enabled: a quote held, and on the Buy page the gold to
    /// pay it (`price <= gold`, re-tested on a gold change).
    #[must_use]
    pub fn can_transact(&self, gold: u32) -> bool {
        self.state == TraderState::HaveQuote
            && (self.service != service::TRADE_BUY || self.price <= gold)
    }

    /// Buy / Sell at the quote (`CtoS 74`); the page then waits.
    pub fn transact(&mut self) -> Option<TransactCommand> {
        if self.state != TraderState::HaveQuote || self.quote_item == 0 {
            return None;
        }
        self.state = TraderState::TransactPending;
        Some(TransactCommand::Quoted {
            service: self.service,
            item: self.quote_item,
            price: self.price,
        })
    }

    /// `204 ServiceSuccess` for this page while it waits: the row takes the
    /// paid price, the page resets, [`SOUND_TRADE_SUCCESS`] plays.
    pub fn on_success(&mut self) -> Option<u32> {
        if self.state != TraderState::TransactPending {
            return None;
        }
        let (item, price) = (self.quote_item, self.price);
        if self.service == service::TRADE_SELL {
            self.set_price(item, price);
        } else if let Some(row) = self.rows.iter_mut().find(|r| r.0 == item) {
            row.1 = price;
        }
        // From `TransactPending` the reset sends nothing.
        let _ = self.reset();
        Some(SOUND_TRADE_SUCCESS)
    }

    /// `198 ServiceError` for this page while a quote or a transaction is
    /// asked: error 10 on a Buy quote drops the row; the error box shows the
    /// error's text; the page resets (a pending quote is cancelled).
    pub fn on_error(&mut self, error: u32) -> Option<TraderFailure> {
        if !matches!(
            self.state,
            TraderState::QuotePending | TraderState::TransactPending
        ) {
            return None;
        }
        if self.service == service::TRADE_BUY
            && error == ERROR_ITEM_GONE
            && self.state == TraderState::QuotePending
        {
            let gone = self.quote_item;
            self.rows.retain(|r| r.0 != gone);
        }
        let text = error_text(self.service, error);
        let child = self.error_child();
        let cancel = self.reset();
        Some(TraderFailure {
            text,
            child,
            cancel,
        })
    }

    /// The Sell page's price check for the rows it lists now: each row not
    /// yet checked is, in batches of at most [`PRICE_CHECK_ITEMS`], a
    /// `CtoS 76` with flag 1. A row that leaves and comes back is checked
    /// again (its add is new).
    pub fn price_checks(&mut self, listed: &[u32]) -> Vec<TransactCommand> {
        if self.service != service::TRADE_SELL {
            return Vec::new();
        }
        let fresh: Vec<u32> = listed
            .iter()
            .copied()
            .filter(|i| !self.checked.contains(i))
            .collect();
        self.checked = listed.iter().copied().collect();
        price_checks(&fresh)
    }

    /// The Sell page after an inventory change, with the quoted item's
    /// count now (`None`: removed). While a quote is asked or held, a stack
    /// gone or below [`Self::count_override`] resets (cancelled); while a
    /// sale waits, the same is the sale done: reset and
    /// [`SOUND_TRADE_SUCCESS`].
    pub fn on_inventory(&mut self, quote_count: Option<u32>) -> InventoryOutcome {
        let short = quote_count.is_none_or(|c| c < self.count_override);
        if self.service != service::TRADE_SELL || self.quote_item == 0 || !short {
            return InventoryOutcome::default();
        }
        match self.state {
            TraderState::QuotePending | TraderState::HaveQuote => InventoryOutcome {
                cancel: self.reset(),
                sound: None,
            },
            TraderState::TransactPending => {
                let _ = self.reset();
                InventoryOutcome {
                    cancel: None,
                    sound: Some(SOUND_TRADE_SUCCESS),
                }
            }
            TraderState::Init | TraderState::Idle => InventoryOutcome::default(),
        }
    }
}

/// The price check over `items`: batches of at most [`PRICE_CHECK_ITEMS`],
/// each a `CtoS 76` with flag 1.
#[must_use]
pub fn price_checks(items: &[u32]) -> Vec<TransactCommand> {
    items
        .chunks(PRICE_CHECK_ITEMS)
        .map(|chunk| {
            let mut out = [0; PRICE_CHECK_ITEMS];
            for (o, &i) in out.iter_mut().zip(chunk) {
                *o = i;
            }
            TransactCommand::PriceCheck {
                items: out,
                count: u8::try_from(chunk.len()).unwrap_or(u8::MAX),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
