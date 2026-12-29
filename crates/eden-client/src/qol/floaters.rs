//! GWToolbox's floating-number filters (`GameSettings.cpp` 955–982, the
//! `kAgentOverheadNumber` / `kAgentOverheadFloat` pre-hook; settings
//! 1948–1966): a floater the filter blocks is never raised.
//!
//! GWToolbox's packet word `h0004` is the floater's kind: 0 health (damage
//! or heal), 1 energy, 2 a text line ("+N XP" `0x57d` / "+N Faction" `0x57e`
//! on the wire, ids `0x47d` / `0x47e`, `crate::floaters::XP_STRING` /
//! `FACTION_STRING`). Its `agent_id` is the agent the number rises over,
//! Eden's [`NumberSpawn::agent`]; "my id" is the controlled character.
//!
//! Source: transcribed from GWToolbox++ `GameSettings.cpp` (`origin/dev`
//! `090f4ef59`).

use crate::floaters::{FloaterType, NumberSpawn, faction_type};

/// The XP stat (`238 StatUpdate`'s stat 0, `FloaterFeed::stat_update`).
const STAT_EXPERIENCE: u32 = 0;

/// `GameSettings::Settings`' eight floater switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct FloaterFilter {
    /// `block_faction_gain`.
    pub faction: bool,
    /// `block_experience_gain`.
    pub experience: bool,
    /// `block_zero_experience_gain` (also a "+0 Faction").
    pub zero_experience: bool,
    /// `block_zero_damage_or_energy`.
    pub zero: bool,
    /// `block_receiving_damage`.
    pub damage_received: bool,
    /// `block_dealing_damage`.
    pub damage_dealt: bool,
    /// `block_receiving_heals`.
    pub heals_received: bool,
    /// `block_giving_heals`.
    pub heals_given: bool,
}

impl FloaterFilter {
    /// Case 0 and 1: a health or energy number over `n.agent`, `own` the
    /// controlled character.
    #[must_use]
    pub fn blocks_number(&self, n: &NumberSpawn, own: Option<u32>) -> bool {
        let mine = own == Some(n.agent);
        match n.ty {
            FloaterType::Health => {
                (n.amount == 0 && self.zero)
                    || (n.amount > 0 && mine && self.heals_received)
                    || (n.amount > 0 && !mine && self.heals_given)
                    || (n.amount < 0 && mine && self.damage_received)
                    || (n.amount < 0 && !mine && self.damage_dealt)
            }
            FloaterType::Energy => n.amount == 0 && self.zero,
            FloaterType::Text => false,
        }
    }

    /// Case 2: the "+N XP" (stat 0) or "+N Faction" (a faction stat) line
    /// a `238 StatUpdate {stat, delta}` raises; any other stat raises none.
    #[must_use]
    pub const fn blocks_stat(&self, stat: u32, delta: i32) -> bool {
        let zero = delta == 0 && self.zero_experience;
        if stat == STAT_EXPERIENCE {
            self.experience || zero
        } else {
            faction_type(stat).is_some() && (self.faction || zero)
        }
    }
}
