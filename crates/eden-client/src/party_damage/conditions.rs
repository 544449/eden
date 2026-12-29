//! GWToolbox's "Show Condition DPS"
//! (`Widgets/PartyDamage.cpp` at `d67747b9b`): the damage the four damage
//! conditions on enemies dealt, estimated from how long each was on them at
//! its fixed rate, as damage per second of combat.
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`RATES`], [`condition_of`] | `CONDITION_DPS_RATES` `{6, 8, 8, 14}` (bleeding, poison, disease, burning) and `CondIdxFromEffectId` (23, 27, 26, 25), 47-58 |
//! | [`Conditions::add`] / [`Conditions::remove`] | `ConditionValueCallback` 337-370: `add_effect` (6) on an enemy starts the clock (at most 64 agents), `remove_effect` (7) adds `rate × seconds` |
//! | [`Conditions::finish`] | `FinalizeAndRemoveTracker` 74-86 (`AgentRemove`, `AgentState` dead `0x10`) |
//! | [`Conditions::dps`] | `Draw` 716-731: `llround(damage × 1000 / combat_ms)` |
//!
//! Eden's divergence: no `AgentRemove` reaches the damage host; a death
//! (`StatusUpdate` bit `0x10`) finishes an agent, and a map load clears the
//! clocks (GWToolbox's `cond_tracker_count = 0`).
//!
//! Source: transcribed from GWToolbox++ `PartyDamage.cpp` (`upstream/dev`
//! `d67747b9b`). GWCA names are labels only.

use std::collections::BTreeMap;

/// The conditions' rates, damage per second: bleeding, poison, disease,
/// burning.
pub const RATES: [u32; 4] = [6, 8, 8, 14];
/// GWCA `GenericValueID::add_effect`.
pub const ADD_EFFECT: u32 = 6;
/// GWCA `GenericValueID::remove_effect`.
pub const REMOVE_EFFECT: u32 = 7;
/// The most agents tracked at once (`cond_trackers[64]`).
const MAX_AGENTS: usize = 64;
/// `AgentState`'s dead bit.
pub const DEAD: u32 = 0x10;

/// `CondIdxFromEffectId`: the condition an effect id is, by [`RATES`] index.
#[must_use]
pub const fn condition_of(effect: u32) -> Option<usize> {
    match effect {
        23 => Some(0),
        27 => Some(1),
        26 => Some(2),
        25 => Some(3),
        _ => None,
    }
}

/// The clocks and the damage so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conditions {
    /// Per agent, when each condition started (ms), if it is on.
    clocks: BTreeMap<u32, [Option<u64>; 4]>,
    /// `cond_damage`.
    damage: [f64; 4],
}

impl Conditions {
    /// `add_effect` of `effect` on `agent` (an `enemy`) at `now_ms`.
    pub fn add(&mut self, agent: u32, effect: u32, enemy: bool, now_ms: u64) {
        let Some(c) = condition_of(effect).filter(|_| enemy) else {
            return;
        };
        if !self.clocks.contains_key(&agent) && self.clocks.len() >= MAX_AGENTS {
            return;
        }
        if let Some(slot) = self.clocks.entry(agent).or_default().get_mut(c) {
            *slot = Some(now_ms);
        }
    }

    /// `remove_effect` of `effect` on `agent` at `now_ms`: its time counted;
    /// an agent with none left is forgotten.
    pub fn remove(&mut self, agent: u32, effect: u32, now_ms: u64) {
        let Some(c) = condition_of(effect) else {
            return;
        };
        let Some(clocks) = self.clocks.get_mut(&agent) else {
            return;
        };
        let Some(start) = clocks.get_mut(c).and_then(Option::take) else {
            return;
        };
        Self::count(&mut self.damage, c, start, now_ms);
        if clocks.iter().all(Option::is_none) {
            self.clocks.remove(&agent);
        }
    }

    /// `FinalizeAndRemoveTracker`: every condition on `agent` counted up to
    /// `now_ms`, the agent forgotten.
    pub fn finish(&mut self, agent: u32, now_ms: u64) {
        let Some(clocks) = self.clocks.remove(&agent) else {
            return;
        };
        for (c, start) in clocks.into_iter().enumerate() {
            if let Some(start) = start {
                Self::count(&mut self.damage, c, start, now_ms);
            }
        }
    }

    /// `MapLoadedCallback`'s `cond_tracker_count = 0`: the clocks dropped,
    /// the damage kept.
    pub fn clear_clocks(&mut self) {
        self.clocks.clear();
    }

    /// `ResetDamage`'s `cond_damage = 0` (the clocks kept).
    pub fn reset_damage(&mut self) {
        self.damage = [0.0; 4];
    }

    /// Condition `c`'s damage per second over `combat_ms` (0 without
    /// combat time), in [`RATES`] order.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "GWToolbox's own double math; a non-negative rate"
    )]
    pub fn dps(&self, combat_ms: u64) -> [u32; 4] {
        self.damage.map(|d| {
            if combat_ms == 0 {
                0
            } else {
                // Averaged as `super::dps`: over at least `MIN_COMBAT_MS`.
                (d * 1000.0 / combat_ms.max(super::MIN_COMBAT_MS) as f64).round() as u32
            }
        })
    }

    /// `cond_damage[c] += rate × seconds`.
    fn count(damage: &mut [f64; 4], c: usize, start: u64, now_ms: u64) {
        let rate = RATES.get(c).copied().unwrap_or(0);
        #[allow(clippy::cast_precision_loss, reason = "a fight's milliseconds")]
        let seconds = now_ms.saturating_sub(start) as f64 / 1000.0;
        if let Some(d) = damage.get_mut(c) {
            *d += f64::from(rate) * seconds;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Conditions, condition_of};

    /// Catches a condition counted on a non-enemy, at the wrong rate, by the
    /// wrong effect id, or not counted on a removal or a death; or the rate not
    /// over combat time.
    #[test]
    fn condition_dps_counts_as_gwtoolbox() {
        assert_eq!(
            [23, 27, 26, 25, 24].map(condition_of),
            [Some(0), Some(1), Some(2), Some(3), None]
        );
        let mut c = Conditions::default();
        c.add(1, 23, false, 0);
        c.remove(1, 23, 10_000);
        assert_eq!(c.dps(10_000), [0; 4], "not an enemy");
        c.add(1, 23, true, 0); // bleeding, 6/s
        c.add(1, 25, true, 0); // burning, 14/s
        c.remove(1, 23, 10_000);
        c.finish(1, 5_000); // burning 5 s
        assert_eq!(c.dps(10_000), [6, 0, 0, 7]);
        c.add(2, 27, true, 0);
        c.clear_clocks();
        c.finish(2, 10_000);
        assert_eq!(c.dps(10_000), [6, 0, 0, 7], "a map load dropped the clock");
        c.reset_damage();
        assert_eq!(c.dps(10_000), [0; 4]);
        assert_eq!(c.dps(0), [0; 4]);
    }

    /// A condition rate over a few milliseconds of combat averages over a
    /// second, as the party's DPS does: 5 s of bleeding (30) over 4 ms reads
    /// 30, not 7,500.
    #[test]
    fn a_condition_rate_averages_over_at_least_a_second() {
        let mut c = Conditions::default();
        c.add(1, 23, true, 0); // bleeding, 6/s
        c.remove(1, 23, 5_000);
        assert_eq!(c.dps(4), [30, 0, 0, 0]);
        assert_eq!(c.dps(10_000), [3, 0, 0, 0], "longer fights unchanged");
    }
}
