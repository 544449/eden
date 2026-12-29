//! The weapon bar (F1–F4) and its set model:
//! the server's pairs and active index (`327` / `328`), and the bar's
//! frame-local optimistic highlight, reconciled by the server's activation
//! or its refusal (`316 {code 3}`).
//!
//! | Here | Client |
//! |---|---|
//! | [`EquipSets`] | the sets' pairs (`327`) and the active set (`328`, acted on only when it changes) |
//! | [`WeaponBar::request`] | A weapon slot change: one in flight, the slot's pref flag, re-pressing the active set sends nothing here ([`WeaponBar::repeats`]), else the optimistic highlight and `CtoS 50` |
//! | [`WeaponBar::activated`] | the set changed: commit only the pending set; **always** clear the pending |
//! | [`WeaponBar::rejected`] | refused (`316 {code 3}` only): clear the pending, the highlight back on the committed set |
//! | [`WeaponBar::cycle`] | step over enabled slots with wrap |
//!
//! No client gate on casting, knockdown or death: the server refuses, with `316 {code 3}`
//! and no `328`.

/// The number of sets.
pub const SETS: usize = 4;
/// `316`'s code for a refused set.
pub const ERROR_SET_REFUSED: u8 = 3;

/// One set's pair (item ids; `None` for 0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SetPair {
    /// The lead hand.
    pub lead: Option<u32>,
    /// The off hand.
    pub off: Option<u32>,
}

impl SetPair {
    /// The pair as every reader of a set gets it: a two-handed lead (by its
    /// item flags, `flags`) hides the off-hand the set still stores.
    #[must_use]
    pub fn in_hand(self, flags: impl Fn(u32) -> Option<u32>) -> Self {
        let lead = self.lead.and_then(flags).unwrap_or(0);
        let [_, off_rests] = crate::inventory::hands_at_rest(lead, false);
        Self {
            off: self.off.filter(|_| !off_rests),
            ..self
        }
    }
}

/// The player inventory's sets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EquipSets {
    /// The pairs.
    pub pairs: [SetPair; SETS],
    /// The server's active set.
    pub active: u8,
}

impl EquipSets {
    /// `327`: a set's pair; a set past 3 is refused.
    pub fn update(&mut self, set: u8, lead: u32, off: u32) -> bool {
        let Some(p) = self.pairs.get_mut(usize::from(set)) else {
            return false;
        };
        *p = SetPair {
            lead: (lead != 0).then_some(lead),
            off: (off != 0).then_some(off),
        };
        true
    }

    /// The player inventory's equipped bag changed at slot 0 or 1
    /// (the weapon hands): the active set takes the hands as they now are, with
    /// no `327` from the server. `0` / `None` is an empty hand.
    pub fn hands_changed(&mut self, lead: Option<u32>, off: Option<u32>) {
        let set = self.active;
        let _ = self.update(set, lead.unwrap_or(0), off.unwrap_or(0));
    }

    /// Every set holding `item` loses that hand. The client does this for an
    /// item going into a storage bag (type 4) and on a bag's removal. **Not
    /// modelled**: two exceptions to that. Whether a set changed.
    pub fn remove_item(&mut self, item: u32) -> bool {
        let mut changed = false;
        for p in &mut self.pairs {
            if p.lead == Some(item) {
                p.lead = None;
                changed = true;
            }
            if p.off == Some(item) {
                p.off = None;
                changed = true;
            }
        }
        changed
    }

    /// `328`: `true` only when the set changes.
    pub fn activate(&mut self, set: u8) -> bool {
        if usize::from(set) >= SETS || set == self.active {
            return false;
        }
        self.active = set;
        true
    }
}

/// The bar's frame-local state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WeaponBar {
    /// The committed set.
    pub committed: u8,
    /// The slot drawn highlighted.
    pub highlighted: u8,
    /// The pending set.
    pub pending: Option<u8>,
    /// Pref flags 13..=16.
    pub slots: [bool; SETS],
}

impl Default for WeaponBar {
    fn default() -> Self {
        Self {
            committed: 0,
            highlighted: 0,
            pending: None,
            slots: [true; SETS],
        }
    }
}

impl WeaponBar {
    /// Seeded from the model's active set.
    #[must_use]
    pub fn seeded(active: u8, slots: [bool; SETS]) -> Self {
        Self {
            committed: active,
            highlighted: active,
            pending: None,
            slots,
        }
    }

    /// Whether a press of `slot` asks for the set already active, with no
    /// request pending: the press that drops a carried bundle.
    #[must_use]
    pub fn repeats(&self, slot: u8) -> bool {
        self.pending.is_none()
            && slot == self.committed
            && self.slots.get(usize::from(slot)).copied().unwrap_or(false)
    }

    /// A press of `slot`: the set to send (`CtoS 50`), if any.
    pub fn request(&mut self, slot: u8) -> Option<u8> {
        let enabled = self.slots.get(usize::from(slot)).copied().unwrap_or(false);
        if self.pending.is_some() || !enabled || slot == self.committed {
            return None;
        }
        self.highlighted = slot;
        self.pending = Some(slot);
        Some(slot)
    }

    /// The server activated `set`.
    pub fn activated(&mut self, set: u8) {
        if self.pending == Some(set) {
            self.committed = set;
            self.highlighted = set;
        }
        self.pending = None;
    }

    /// The server refused the change.
    pub fn rejected(&mut self) {
        self.pending = None;
        self.highlighted = self.committed;
    }

    /// `0x57`: the next (`forward`) or previous enabled slot from the
    /// committed one, wrapping: the slot the cycle presses.
    #[must_use]
    pub fn cycle(&self, forward: bool) -> u8 {
        let cur = self.committed;
        let mut s = cur;
        loop {
            s = if forward {
                s.wrapping_add(1) & 3
            } else {
                s.wrapping_sub(1) & 3
            };
            if s == cur || self.slots.get(usize::from(s)).copied().unwrap_or(false) {
                break;
            }
        }
        s
    }
}

#[cfg(test)]
mod tests;
