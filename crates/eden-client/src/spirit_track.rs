//! GWToolbox's
//! `EffectsMonitorWidget` "Track nearby spirit timers"
//! (`track_spirit_effects`, default off; `EffectsMonitorWidget.cpp` 412 at
//! `e5189c58c`). A spirit the player summons shows on the effect monitor
//! as an effect of its skill, timed by the skill's duration, until the
//! spirit dies or leaves. The rules are here and pure; the host feeds them
//! (`eden-cli effect_feed.rs` `EffectHost::spirits`, from `world_ui/hud.rs`:
//! the controlled agent's executed skills, the allied living spirits in view
//! with their name ids, the attribute levels and title tiers).
//! Assumed: a spirit is "spawned" when it first appears among the drawn agents
//! (GWToolbox: on any `kAgentUpdate` of an untracked one) and "removed" when it
//! leaves them or dies (`kAgentDestroy` and `Update`'s liveness check).
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`SPIRITS`] | `spirit_name_id_to_skill_id`: the spirit agent's name (`EncStrToUInt32`) → its skill |
//! | [`effect_id`] | `SpiritEffectId`: `0x0f000000 \| skill` |
//! | [`duration`] | `GetSpiritDuration`: the skill's `duration0..duration15` at the attribute level (Vampirism: at the title rank, out of 5; none: 60 s; Shadowsong: its `const_effect`, `SkillRecord::const_effect`) |
//! | [`SpiritTracker::cast`] | `kAgentSkillActivated` for the controlled character |
//! | [`SpiritTracker::spawn`] | `kAgentUpdate` of an allied, living spirit (`Include_SpiritPet \| Exclude_DeadSpiritPet`) |
//! | [`name_id`] | GWCA `EncStrToUInt32` |
//! | [`SpiritTracker::removed`] | `kAgentDestroy`, and `Update`'s check that each tracked spirit still lives |
//! | [`PAIR_MS`] | the 500 ms either order of cast and spawn is paired within |
//!
//! Source: transcribed from GWToolbox++
//! `GWToolboxdll/Widgets/EffectsMonitorWidget.cpp` (`e5189c58c`); skill numbers
//! from GWCA `Constants/Skills.h`. `EncStrToUInt32`'s rule is GWCA's.

use std::collections::BTreeMap;

use crate::skill::SkillId;

/// The spirit names GWToolbox tracks (`EncStrToUInt32` of the agent's
/// encoded name) and their skills.
pub const SPIRITS: [(u32, SkillId); 10] = [
    (0x4063, SkillId(871)),    // Shadowsong
    (0x4064, SkillId(1247)),   // Pain
    (0x406b, SkillId(921)),    // Dissonance
    (0x406f, SkillId(923)),    // Disenchantment
    (0x4071, SkillId(1253)),   // Bloodsong
    (0x4072, SkillId(1255)),   // Wanderlust
    (0xc537, SkillId(1745)),   // Anguish
    (0xc53a, SkillId(1734)),   // Gaze of Fury
    (0x1_1196, SkillId(2110)), // Vampirism
    (0x1_5c66, SkillId(1239)), // Signet of Spirits
];

/// Vampirism (its duration follows the title rank).
pub const VAMPIRISM: SkillId = SkillId(2110);
/// `SkillID::Shadowsong` (its lifetime is `const_effect`).
pub const SHADOWSONG: SkillId = SkillId(871);
/// `max_effective_rank`: Vampirism's title rank counts up to 5.
pub const VAMPIRISM_MAX_RANK: u32 = 5;
/// A cast and a spawn pair within this many ms, in either order.
pub const PAIR_MS: u32 = 500;
/// `GetSpiritDuration`'s fallback, seconds.
pub const FALLBACK_SECONDS: f32 = 60.0;

/// `SpiritEffectId`: the synthetic effect's id (high byte `0x0f`, clear of
/// the server's buff ids).
#[must_use]
pub const fn effect_id(skill: SkillId) -> u32 {
    0x0f00_0000 | skill.0
}

/// The skill a spirit's name id is, if tracked.
#[must_use]
pub fn skill_of(name_id: u32) -> Option<SkillId> {
    SPIRITS.iter().find(|(n, _)| *n == name_id).map(|&(_, s)| s)
}

/// `EncStrToUInt32` (GWCA `UIMgr.cpp`): the coded string's leading value
/// word as a number (base `0x7F00` digits over `0x100`, `0x8000` = more);
/// `None` for a string that does not begin with a value word or whose
/// value does not fit (more than three digits).
#[must_use]
pub fn name_id(units: &[u16]) -> Option<u32> {
    const BASE: u16 = 0x100;
    const MORE: u16 = 0x8000;
    const RANGE: u32 = 0x7F00;
    let mut val: u32 = 0;
    for (i, &u) in units.iter().enumerate() {
        let digit = (u & !MORE).checked_sub(BASE)?;
        if i >= 3 {
            return None;
        }
        val = val.checked_mul(RANGE)?.checked_add(u32::from(digit))?;
        if u & MORE == 0 {
            return Some(val);
        }
    }
    None
}

/// [`name_id`] of an agent's coded name.
#[must_use]
pub fn name_id_of(name: &crate::ui_strings::WireText) -> Option<u32> {
    name_id(name.units())
}

/// `GetSpiritDuration`: `d0` and `d15` the skill's duration columns,
/// `level` the player's attribute level, or for Vampirism its title rank
/// (capped at [`VAMPIRISM_MAX_RANK`]); Shadowsong is its `const_effect`,
/// whatever the columns.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "durations and levels are small")]
pub fn duration(skill: SkillId, d0: u32, d15: u32, level: u32, const_effect: f32) -> f32 {
    if skill == SHADOWSONG {
        return const_effect;
    }
    if d0 == 0 {
        return FALLBACK_SECONDS;
    }
    let (d0, d15) = (d0 as f32, d15 as f32);
    if skill == VAMPIRISM {
        let rank = level.min(VAMPIRISM_MAX_RANK) as f32;
        return (d15 - d0)
            .mul_add(rank / VAMPIRISM_MAX_RANK as f32, d0)
            .round();
    }
    if level == 0 {
        return d0;
    }
    (d15 - d0).mul_add(level as f32 / 15.0, d0).round()
}

/// What the effect monitor does after an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpiritChange {
    /// Add (or restart) the skill's synthetic effect ([`effect_id`]).
    Track(SkillId),
    /// Remove the skill's synthetic effect.
    Untrack(SkillId),
}

/// The tracker's state between events.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpiritTracker {
    /// Tracked spirit agents → their skill.
    tracked: BTreeMap<u32, SkillId>,
    /// A cast waiting for its spirit: `(skill, ms)`.
    pending_cast: Option<(SkillId, u32)>,
    /// A spirit waiting for its cast: `(agent, skill, ms)`.
    pending_spawn: Option<(u32, SkillId, u32)>,
}

impl SpiritTracker {
    /// `TrackSpirit`: a spirit of the same skill on another agent is
    /// forgotten (its effect is restarted, not removed).
    fn track(&mut self, agent: u32, skill: SkillId) -> SpiritChange {
        self.tracked.retain(|&a, &mut s| s != skill || a == agent);
        self.tracked.insert(agent, skill);
        SpiritChange::Track(skill)
    }

    /// The controlled character activated `skill` at `now_ms`.
    pub fn cast(&mut self, skill: SkillId, now_ms: u32) -> Option<SpiritChange> {
        if !SPIRITS.iter().any(|&(_, s)| s == skill) {
            return None;
        }
        if let Some((agent, s, at)) = self.pending_spawn
            && s == skill
            && now_ms.saturating_sub(at) <= PAIR_MS
        {
            self.pending_spawn = None;
            return Some(self.track(agent, skill));
        }
        self.pending_cast = Some((skill, now_ms));
        None
    }

    /// An allied, living spirit `agent` named `name_id` appeared at
    /// `now_ms`.
    pub fn spawn(&mut self, agent: u32, name_id: u32, now_ms: u32) -> Option<SpiritChange> {
        if self.tracked.contains_key(&agent) {
            return None;
        }
        let skill = skill_of(name_id)?;
        match self.pending_cast {
            Some((_, at)) if now_ms.saturating_sub(at) > PAIR_MS => {
                self.pending_cast = None;
                None
            }
            Some((s, _)) if s == skill => {
                self.pending_cast = None;
                Some(self.track(agent, skill))
            }
            Some(_) => None,
            None => {
                self.pending_spawn = Some((agent, skill, now_ms));
                None
            }
        }
    }

    /// `agent` was destroyed or is no longer a living allied spirit.
    pub fn removed(&mut self, agent: u32) -> Option<SpiritChange> {
        self.tracked.remove(&agent).map(SpiritChange::Untrack)
    }

    /// The tracked spirit agents.
    #[must_use]
    pub fn tracked(&self) -> Vec<u32> {
        self.tracked.keys().copied().collect()
    }

    /// Forgets everything (the switch off, a map change): the skills whose
    /// effects go.
    pub fn clear(&mut self) -> Vec<SpiritChange> {
        let out = self
            .tracked
            .values()
            .map(|&s| SpiritChange::Untrack(s))
            .collect();
        *self = Self::default();
        out
    }

    /// `Update`: pending halves older than [`PAIR_MS`] expire.
    pub fn expire(&mut self, now_ms: u32) {
        if self
            .pending_cast
            .is_some_and(|(_, at)| now_ms.saturating_sub(at) > PAIR_MS)
        {
            self.pending_cast = None;
        }
        if self
            .pending_spawn
            .is_some_and(|(_, _, at)| now_ms.saturating_sub(at) > PAIR_MS)
        {
            self.pending_spawn = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cast then its spirit tracks it; a spawn then its cast too; a
    /// spawn of another skill or past 500 ms does not; a second spirit of
    /// the same skill replaces the first (no untrack); a destroy untracks.
    /// Durations: the attribute's line, Vampirism's rank out of 5, 60 s
    /// without a column. Fails when pairing goes past 500 ms or the old spirit
    /// is kept.
    #[test]
    fn a_cast_and_its_spirit_pair_within_half_a_second() {
        let bloodsong = SkillId(1253);
        let mut t = SpiritTracker::default();
        assert_eq!(t.cast(bloodsong, 1000), None);
        assert_eq!(
            t.spawn(7, 0x4071, 1200),
            Some(SpiritChange::Track(bloodsong))
        );
        assert_eq!(t.spawn(8, 0x4071, 5000), None, "no cast");
        assert_eq!(
            t.cast(bloodsong, 5100),
            Some(SpiritChange::Track(bloodsong))
        );
        assert_eq!(t.removed(7), None, "replaced by agent 8");
        assert_eq!(t.removed(8), Some(SpiritChange::Untrack(bloodsong)));
        assert_eq!(t.cast(bloodsong, 9000), None);
        assert_eq!(t.spawn(9, 0x4071, 9600), None, "past 500 ms");
        assert_eq!(t.cast(SkillId(1), 0), None, "not a spirit");
        assert!((duration(bloodsong, 20, 50, 12, 0.0) - 44.0).abs() < f32::EPSILON);
        assert!((duration(bloodsong, 20, 50, 0, 0.0) - 20.0).abs() < f32::EPSILON);
        assert!((duration(VAMPIRISM, 20, 30, 9, 0.0) - 30.0).abs() < f32::EPSILON);
        assert!((duration(bloodsong, 0, 0, 12, 0.0) - FALLBACK_SECONDS).abs() < f32::EPSILON);
        // Shadowsong is its `const_effect`, not the columns.
        assert!((duration(SHADOWSONG, 20, 50, 12, 45.0) - 45.0).abs() < f32::EPSILON);
        assert_eq!(effect_id(bloodsong), 0x0f00_04e5);
        // `EncStrToUInt32`: 0x4071 is one word `0x4171`; 0x11196 two.
        assert_eq!(name_id(&[0x4171]), Some(0x4071));
        assert_eq!(
            name_id(&[0x8102, 0x1496]),
            Some(0x1_1196),
            "2 · 0x7F00 + 0x1396"
        );
        assert_eq!(skill_of(name_id(&[0x4171]).unwrap_or(0)), Some(bloodsong));
        assert_eq!(name_id(&[0x0001]), None, "a control unit");
    }
}
