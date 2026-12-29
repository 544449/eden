//! GWToolbox's party skill statistics (`Windows/PartyStatisticsWindow.cpp`):
//! how often each party member used each skill, and each skill's share of
//! that member's uses. **OURS** in Eden: local only, nothing is sent
//! (GWToolbox's `/skillstats` and click-to-print to party chat are not
//! ported).
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`SkillStats::notify`] | `SkillCallback` `:495`–`:538` over `GenericValue` / `GenericValueTarget` `:558`–`:578` |
//! | [`COUNTED`] | the five value ids `:502`–`:506` |
//! | [`SkillStats::map_loaded`] | `MapLoadedCallback` `:485`–`:493`: cleared when the last map was not an explorable |
//! | [`SkillStats::share`] | the table's `count / total_skills_used × 100` `:236`–`:239` |
//!
//! The ids (`crate::casting::notify`): GWCA's `attack_skill_finished` 46 =
//! `0x2E` skill execute, `instant_skill_activated` 48 = `0x30` skill used,
//! `attack_skill_activated` 50 = `0x32` skill warmup, `skill_finished` 58 =
//! `0x3A` spell execute, `skill_activated` 60 = `0x3C` spell warmup; the value
//! is the skill id. The caster is the notify's agent (GWToolbox swaps
//! `GenericValueTarget`'s fields, "`caster_id` is victim and `target_id` is
//! caster", which lands on the same agent). As GWToolbox's, a skill with a
//! warmup counts at its warmup and again at its execute.
//!
//! Source: transcribed from GWToolbox++ `PartyStatisticsWindow.{h,cpp}`
//! (`origin/dev` `090f4ef59`). GWCA names are labels only.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use crate::casting::notify;

/// The notifies counted (`SkillCallback`'s cases).
pub const COUNTED: [u32; 5] = [
    notify::SKILL_EXECUTE,
    notify::SKILL_USED,
    notify::SKILL_WARMUP,
    notify::SPELL_EXECUTE,
    notify::SPELL_WARMUP,
];
/// `NONE_SKILL`.
const NO_SKILL: u32 = 0;

/// One member's uses: skill → count, in first-use order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberStats {
    /// `(skill, count)`, in the order first used.
    pub skills: Vec<(u32, u32)>,
    /// `total_skills_used`.
    pub total: u32,
}

/// The statistics.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillStats {
    members: BTreeMap<u32, MemberStats>,
    in_explorable: bool,
}

impl SkillStats {
    /// `agent`'s uses.
    #[must_use]
    pub fn member(&self, agent: u32) -> Option<&MemberStats> {
        self.members.get(&agent)
    }

    /// `MapLoadedCallback`: `explorable` the new instance.
    pub fn map_loaded(&mut self, explorable: bool) {
        if !self.in_explorable {
            self.members.clear();
        }
        self.in_explorable = explorable;
    }

    /// `SkillCallback`: notify `id` on `agent` with `value`; `in_party`
    /// whether the agent is a party member. `true` when it counted.
    pub fn notify(&mut self, id: u32, agent: u32, value: u32, in_party: bool) -> bool {
        if !COUNTED.contains(&id) || value == NO_SKILL || !in_party {
            return false;
        }
        let m = self.members.entry(agent).or_default();
        match m.skills.iter_mut().find(|(s, _)| *s == value) {
            Some((_, n)) => *n = n.saturating_add(1),
            None => m.skills.push((value, 1)),
        }
        m.total = m.total.saturating_add(1);
        true
    }

    /// A skill's share of the member's uses, percent.
    #[must_use]
    #[allow(clippy::cast_precision_loss, reason = "GWToolbox's own float math")]
    pub fn share(count: u32, total: u32) -> f32 {
        if count == 0 || total == 0 {
            0.0
        } else {
            count as f32 / total as f32 * 100.0
        }
    }
}
