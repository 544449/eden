//! Dropping an item or gold to the ground: the
//! eligibility, the decision tree, the quantity prompt's clamp and the send
//! gate. Pure rules; the inventory feed drives them and the windows draw the
//! prompts.
//!
//! - [`accepts`]: eligibility. An explorable, no cinematic; an item not `flags & 0x100`; a bag
//!   only when empty.
//! - [`decide`]: the drop. Gold ≤ 1 sends `{1}`, else the gold prompt; a stack (count ≥ 2) the
//!   quantity prompt; a single item during a trade the `0x457` confirm, within 60 s of one the
//!   `0x458` confirm, else `CtoS 44 {item, 1}`.
//! - [`QuantityPrompt`]: the split prompt. Start 1, max = count; a typed value above max is
//!   rejected (the old value stays); OK disabled at 0.
//! - [`TradeClock`]: the 60 000 ms window, expired at a map load.
//! - [`may_send`]: the map gate, re-checked at send.
//! - [`Reservations`]: the loot reservations, `StoC 309`, ended by a client timer.
//!
//! No optimistic removal: the item stays until `333` / `313` (assumed to be the
//! reply).

/// `ItemData.flags & 0x100`: undroppable.
pub const FLAG_UNDROPPABLE: u32 = 0x100;
/// The trade window, ms.
pub const TRADE_WINDOW_MS: u64 = 60_000;
/// The wire's quantity byte bound.
pub const MAX_QUANTITY: u16 = 250;

/// The client strings.
pub mod text {
    /// The item prompt's OK, "Drop".
    pub const ITEM_OK: u32 = 0x326;
    /// "Enter the number of items you wish to drop."
    pub const ITEM_PROMPT: u32 = 0x327;
    /// "Max ({num1})".
    pub const MAX: u32 = 0x3c2;
    /// The confirm while a trade is open.
    pub const CONFIRM_TRADING: u32 = 0x457;
    /// The confirm within 60 s of a trade.
    pub const CONFIRM_TRADED: u32 = 0x458;
    /// "_Yes" (the confirm's accept).
    pub const YES: u32 = 0x19;
    /// "_No".
    pub const NO: u32 = 0x1a;
    /// "Cancel".
    pub const CANCEL: u32 = 0x18;
    /// The gold prompt's text, "Enter the amount of gold you wish to drop.".
    pub const GOLD_PROMPT: u32 = 0x329;
    /// The gold prompt's OK, "Drop".
    pub const GOLD_OK: u32 = 0x328;
}

/// What is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropSource {
    /// An item: its flags and stack count.
    Item {
        /// The item.
        item: u32,
        /// `ItemData.flags`.
        flags: u32,
        /// Its count.
        count: u16,
    },
    /// An equipped bag: its item count.
    Bag {
        /// The bag's item.
        item: u32,
        /// Items inside.
        contents: u32,
    },
    /// Gold: the character's.
    Gold {
        /// The character's gold.
        gold: u32,
    },
}

/// The client-side gates (explorable, cinematic).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DropGate {
    /// An explorable instance.
    pub explorable: bool,
    /// A cinematic plays.
    pub cinematic: bool,
}

/// Whether the world takes what is dragged.
#[must_use]
pub const fn accepts(source: DropSource, gate: DropGate) -> bool {
    if !gate.explorable || gate.cinematic {
        return false;
    }
    match source {
        DropSource::Item { flags, .. } => flags & FLAG_UNDROPPABLE == 0,
        DropSource::Bag { contents, .. } => contents == 0,
        DropSource::Gold { .. } => true,
    }
}

/// When the last trade ended, for the 60 s confirm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TradeClock {
    closed_at: Option<u64>,
}

impl TradeClock {
    /// A trade closed or executed at `now_ms`.
    pub fn closed(&mut self, now_ms: u64) {
        self.closed_at = Some(now_ms);
    }

    /// A map load: the window starts expired.
    pub fn reset(&mut self) {
        self.closed_at = None;
    }

    /// Within 60 s of the last trade (half-open).
    #[must_use]
    pub fn recent(&self, now_ms: u64) -> bool {
        self.closed_at
            .is_some_and(|t| now_ms.saturating_sub(t) < TRADE_WINDOW_MS)
    }
}

/// The loot reservations. `StoC 309` starts one (a re-assign replaces it, the
/// length is `(u32)(seconds × 1000)` ms); a client timer ends it, and so does a
/// pickup (`345`, [`Self::picked_up`]) and an item detail
/// ([`Self::destroy`]); the server sends no clear of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reservations {
    /// Item → (owner agent, end ms).
    by_item: std::collections::BTreeMap<u32, (u16, u64)>,
}

impl Reservations {
    /// `309 {item, owner, seconds}` at `now_ms`.
    pub fn assign(&mut self, item: u32, owner: u16, seconds: f32, now_ms: u64) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the client's (u32) cast; Rust's saturates a negative or NaN to 0"
        )]
        let ms = (seconds * 1000.0) as u32;
        self.by_item
            .insert(item, (owner, now_ms.saturating_add(u64::from(ms))));
    }

    /// The owner while `item` is reserved at `now_ms`.
    #[must_use]
    pub fn owner(&self, item: u32, now_ms: u64) -> Option<u16> {
        self.by_item
            .get(&item)
            .and_then(|&(owner, end)| (now_ms < end).then_some(owner))
    }

    /// The timers that fired by `now_ms`: their items, whose ground agents'
    /// owner display clears.
    pub fn expire(&mut self, now_ms: u64) -> Vec<u32> {
        let ended: Vec<u32> = self
            .by_item
            .iter()
            .filter(|&(_, &(_, end))| now_ms >= end)
            .map(|(&item, _)| item)
            .collect();
        for item in &ended {
            self.by_item.remove(item);
        }
        ended
    }

    /// `345 Pickup` ends `item`'s reservation — the one server-side end.
    /// Whether one was running.
    pub fn picked_up(&mut self, item: u32) -> bool {
        self.destroy(item)
    }

    /// Ends `item`'s reservation, as an item detail does
    /// (`350`/`353` re-adding a known item, `351`/`354` freeing it). Whether
    /// one was running.
    pub fn destroy(&mut self, item: u32) -> bool {
        self.by_item.remove(&item).is_some()
    }

    /// Whether a reservation is running.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_item.is_empty()
    }
}

/// What a release over the world does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropDecision {
    /// `CtoS 44 {item, quantity}`.
    Drop {
        /// The item.
        item: u32,
        /// How many.
        quantity: u16,
    },
    /// `CtoS 47 {amount}`.
    DropGold {
        /// The amount.
        amount: u32,
    },
    /// The quantity prompt, `max` = the count.
    AskQuantity {
        /// The item.
        item: u32,
        /// The count.
        max: u16,
    },
    /// The gold prompt.
    AskGold {
        /// The gold.
        max: u32,
    },
    /// The trade-protection confirm with this text.
    Confirm {
        /// The item.
        item: u32,
        /// `0x457` or `0x458`.
        text: u32,
    },
    /// Not accepted.
    Refused,
}

/// What a release at `now_ms` does.
#[must_use]
pub fn decide(
    source: DropSource,
    gate: DropGate,
    trade_open: bool,
    trades: TradeClock,
    now_ms: u64,
) -> DropDecision {
    if !accepts(source, gate) {
        return DropDecision::Refused;
    }
    let (item, count) = match source {
        DropSource::Gold { gold } => {
            return if gold <= 1 {
                DropDecision::DropGold { amount: 1 }
            } else {
                DropDecision::AskGold { max: gold }
            };
        }
        DropSource::Item { item, count, .. } => (item, count),
        DropSource::Bag { item, .. } => (item, 1),
    };
    if count >= 2 {
        DropDecision::AskQuantity { item, max: count }
    } else if trade_open {
        DropDecision::Confirm {
            item,
            text: text::CONFIRM_TRADING,
        }
    } else if trades.recent(now_ms) {
        DropDecision::Confirm {
            item,
            text: text::CONFIRM_TRADED,
        }
    } else {
        DropDecision::Drop { item, quantity: 1 }
    }
}

/// The send-time gate: `CtoS 44` only in an explorable (`CtoS 47` has
/// none); a quantity past the byte is refused.
#[must_use]
pub fn may_send(decision: DropDecision, gate: DropGate) -> bool {
    match decision {
        DropDecision::Drop { quantity, .. } => {
            gate.explorable && (1..=MAX_QUANTITY).contains(&quantity)
        }
        DropDecision::DropGold { amount } => amount != 0,
        _ => false,
    }
}

/// The split prompt's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuantityPrompt {
    /// The item.
    pub item: u32,
    /// The value.
    pub value: u16,
    /// The count.
    pub max: u16,
}

impl QuantityPrompt {
    /// Opens at 1.
    #[must_use]
    pub const fn new(item: u32, max: u16) -> Self {
        Self {
            item,
            value: 1,
            max,
        }
    }

    /// A typed value: above max is rejected (the old value stays).
    pub fn typed(&mut self, value: u32) {
        if let Ok(v) = u16::try_from(value)
            && v <= self.max
        {
            self.value = v;
        }
    }

    /// The Max button.
    pub fn maximum(&mut self) {
        self.value = self.max;
    }

    /// OK is enabled.
    #[must_use]
    pub const fn ok_enabled(&self) -> bool {
        self.value != 0
    }

    /// The item changed under the split prompt: the
    /// count is read again; when it changed, `max` follows and the value is
    /// clamped down. `true` when it changed (the Max label redraws).
    pub fn set_count(&mut self, count: u16) -> bool {
        if count == self.max {
            return false;
        }
        self.max = count;
        self.value = self.value.min(count);
        true
    }
}

#[cfg(test)]
mod tests;
