//! A skill's effects as a timed composite for the Effect viewer: which of
//! its six effect words play, when, and on which stand-in (the caster, the
//! target, or flying between them). Pure: no models, no clock.
//!
//! **Timing** (t = 0 at the skill's start; the warmup animation is left
//! out, its effects keep their times):
//!
//! - caster overhead at 0: the warmup's effect.
//! - caster body at the activation `d` (0 for an instant skill). Assumed: the
//!   execute.
//! - projectiles at `d`, from the caster's launch point to the target, flying
//!   `distance / MISSILE_SPEED`. The client flies a missile for the time the
//!   server sends with it (no speed of its own), so the viewer's speed is OURS.
//! - target body and target overhead at the impact (assumed): `d` plus the
//!   flight when there is a projectile, else `d`.
//!
//! **The target** stands only when a target-side word is set (target body,
//! target overhead or a projectile). An area skill with no target side
//! that still takes a target (a foe or a point: its target type is set)
//! has its **point** out at the distance, where its area ring goes
//! ([`Composite::area_point`]); a self-centred one (no target type) has it
//! around the caster. Its distance defaults from the skill's
//! casting range ([`casting_range`]): touch and half range as they are, a
//! spell range capped at earshot, [`UNKNOWN_DISTANCE`] when the skill has
//! no target type.

use super::SkillRole;
use crate::skill::EFFECT_COUNT;

/// The viewer's missile speed, world units a second (OURS).
pub const MISSILE_SPEED: f32 = 1000.0;
/// The target's distance when the range is unknown (OURS).
pub const UNKNOWN_DISTANCE: f32 = 400.0;
/// The nearest the target stands (OURS: the dummies' radii apart and some).
pub const MIN_DISTANCE: f32 = 60.0;
/// A touch skill's range (GWCA `Range::Touch`).
pub const RANGE_TOUCH: f32 = 144.0;
/// A spell's casting range (GWCA `Range::Spellcast`).
pub const RANGE_SPELLCAST: f32 = 1248.0;
/// The skill flag for a touch skill.
const FLAG_TOUCH: u32 = 0x2;
/// The skill flag for a half-range skill.
const FLAG_HALF_RANGE: u32 = 0x8;

/// What a composite needs of a skill row.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SkillShape {
    /// Activation, seconds.
    pub activation: f32,
    /// The six effect words, in [`SkillRole::ALL`]'s order.
    pub effects: [u32; EFFECT_COUNT],
    /// The target type (0: none).
    pub target: u8,
    /// The flag word.
    pub flags: u32,
    /// The area's radius (0: none).
    pub aoe_range: f32,
}

/// A skill in the index's skill list.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SkillListing {
    /// The skill id.
    pub id: u32,
    /// Its icon file (0: none).
    pub icon: u32,
    /// The profession.
    pub profession: u8,
    /// Its shape (words past the effect table zeroed).
    pub shape: SkillShape,
}

impl SkillShape {
    /// The shape with every effect word at or past `limit` (the effect
    /// table's length, its "none") zeroed.
    #[must_use]
    pub fn with_effect_limit(mut self, limit: u32) -> Self {
        for word in &mut self.effects {
            if *word >= limit {
                *word = 0;
            }
        }
        self
    }

    /// `record`'s shape.
    #[must_use]
    pub const fn of(record: &crate::skill::SkillRecord) -> Self {
        Self {
            activation: record.activation,
            effects: record.effects,
            target: record.target,
            flags: record.flags.0,
            aoe_range: record.aoe_range,
        }
    }
}

/// The skill's casting range, world units (GWCA `GetCastingRange`): 0 with no
/// target type, else touch, half the spell range, or the spell range.
#[must_use]
pub const fn casting_range(shape: &SkillShape) -> f32 {
    if shape.target == 0 {
        0.0
    } else if shape.flags & FLAG_TOUCH != 0 {
        RANGE_TOUCH
    } else if shape.flags & FLAG_HALF_RANGE != 0 {
        RANGE_SPELLCAST / 2.0
    } else {
        RANGE_SPELLCAST
    }
}

/// The target's default distance: the casting range capped at earshot,
/// [`UNKNOWN_DISTANCE`] without one.
#[must_use]
pub fn default_distance(shape: &SkillShape) -> f32 {
    let range = casting_range(shape);
    if range <= 0.0 {
        UNKNOWN_DISTANCE
    } else {
        range.min(crate::maps::compass::ranges::EARSHOT)
    }
}

/// Where an event plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    /// On the caster.
    Caster,
    /// On the target.
    Target,
    /// Flying from the caster to the target.
    Flight,
}

impl SkillRole {
    /// Where this role's effect plays.
    #[must_use]
    pub const fn holder(self) -> Holder {
        match self {
            Self::CasterOverhead | Self::CasterBody => Holder::Caster,
            Self::TargetBody | Self::TargetOverhead => Holder::Target,
            Self::Projectile1 | Self::Projectile2 => Holder::Flight,
        }
    }
}

/// One effect of the composite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event {
    /// Its role.
    pub role: SkillRole,
    /// The effect table id.
    pub effect: u32,
    /// Its start, seconds after the skill's.
    pub start: f32,
}

/// A skill's composite.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Composite {
    /// The effects, by start (stable in role order).
    pub events: Vec<Event>,
    /// The target stands.
    pub target: bool,
    /// The target's distance from the caster, world units.
    pub distance: f32,
    /// A projectile's flight, seconds (0: none).
    pub flight: f32,
    /// The execute, seconds (the activation).
    pub execute: f32,
    /// The impact, seconds.
    pub impact: f32,
    /// The area's radius (0: none).
    pub aoe_range: f32,
    /// No target dummy, but the area is out at the distance (the skill takes
    /// a target); `false` with a target dummy or around the caster.
    pub area_point: bool,
}

impl Composite {
    /// The last event's start.
    #[must_use]
    pub fn last_start(&self) -> f32 {
        self.events.iter().map(|e| e.start).fold(0.0, f32::max)
    }
}

/// The composite of `shape` with the target at `distance` (at least
/// [`MIN_DISTANCE`]); `muted` roles are left out.
#[must_use]
pub fn compose(shape: &SkillShape, distance: f32, muted: &[SkillRole]) -> Composite {
    let effect = |role: SkillRole| shape.effects.get(role as usize).copied().unwrap_or(0);
    let set = |role: SkillRole| effect(role) != 0;
    let target = [
        SkillRole::TargetBody,
        SkillRole::TargetOverhead,
        SkillRole::Projectile1,
        SkillRole::Projectile2,
    ]
    .into_iter()
    .any(set);
    let distance = distance.max(MIN_DISTANCE);
    let execute = if shape.activation.is_finite() {
        shape.activation.max(0.0)
    } else {
        0.0
    };
    let projectile = set(SkillRole::Projectile1) || set(SkillRole::Projectile2);
    let flight = if projectile {
        distance / MISSILE_SPEED
    } else {
        0.0
    };
    let impact = execute + flight;
    let mut events: Vec<Event> = SkillRole::ALL
        .into_iter()
        .filter(|&role| set(role) && !muted.contains(&role))
        .map(|role| Event {
            role,
            effect: effect(role),
            start: match role {
                SkillRole::CasterOverhead => 0.0,
                SkillRole::CasterBody | SkillRole::Projectile1 | SkillRole::Projectile2 => execute,
                SkillRole::TargetBody | SkillRole::TargetOverhead => impact,
            },
        })
        .collect();
    events.sort_by(|a, b| a.start.total_cmp(&b.start));
    Composite {
        events,
        target,
        distance,
        flight,
        execute,
        impact,
        aoe_range: shape.aoe_range.max(0.0),
        area_point: !target && shape.aoe_range > 0.0 && shape.target != 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(effects: [u32; EFFECT_COUNT], target: u8, flags: u32) -> SkillShape {
        SkillShape {
            activation: 1.0,
            effects,
            target,
            flags,
            aoe_range: 0.0,
        }
    }

    #[test]
    fn a_projectile_spell_flies_then_hits() {
        let spell = shape([0x633, 0x2A0, 0x2A1, 0x2A3, 0x2A5, 0], 5, 0);
        assert_eq!(casting_range(&spell), RANGE_SPELLCAST);
        assert_eq!(
            default_distance(&spell),
            crate::maps::compass::ranges::EARSHOT
        );
        let c = compose(&spell, 500.0, &[]);
        assert!(c.target);
        assert!((c.flight - 0.5).abs() < 1e-6);
        let starts: Vec<(SkillRole, f32)> = c.events.iter().map(|e| (e.role, e.start)).collect();
        assert_eq!(
            starts,
            [
                (SkillRole::CasterOverhead, 0.0),
                (SkillRole::CasterBody, 1.0),
                (SkillRole::Projectile1, 1.0),
                (SkillRole::TargetBody, 1.5),
                (SkillRole::TargetOverhead, 1.5),
            ]
        );
        assert!((c.last_start() - 1.5).abs() < 1e-6);
        // Muted roles are left out; the timing stays.
        let quiet = compose(
            &spell,
            500.0,
            &[SkillRole::Projectile1, SkillRole::CasterOverhead],
        );
        assert_eq!(quiet.events.len(), 3);
        assert!((quiet.impact - 1.5).abs() < 1e-6);
    }

    #[test]
    fn a_touch_skill_hits_at_the_execute_and_a_self_skill_has_no_target() {
        let touch = shape([0, 0, 7, 0, 0, 0], 5, FLAG_TOUCH);
        assert_eq!(default_distance(&touch), RANGE_TOUCH);
        let c = compose(&touch, default_distance(&touch), &[]);
        assert!(c.target && c.flight == 0.0);
        assert_eq!(c.events[0].start, 1.0);
        let half = shape([0; EFFECT_COUNT], 5, FLAG_HALF_RANGE);
        assert_eq!(casting_range(&half), RANGE_SPELLCAST / 2.0);
        let own = shape([9, 0, 0, 0, 0, 0], 0, 0);
        assert_eq!(default_distance(&own), UNKNOWN_DISTANCE);
        let c = compose(&own, 10.0, &[]);
        assert!(!c.target);
        assert_eq!(c.distance, MIN_DISTANCE);
        assert_eq!(SkillRole::Projectile2.holder(), Holder::Flight);
        assert!(!c.area_point);
        // An area spell with no target side still lands out at its range; a
        // self-centred one stays on the caster.
        let mut meteor = shape([9, 8, 0, 0, 0, 0], 5, 0);
        meteor.aoe_range = 240.0;
        let c = compose(&meteor, default_distance(&meteor), &[]);
        assert!(!c.target && c.area_point);
        meteor.target = 0;
        assert!(!compose(&meteor, 400.0, &[]).area_point);
    }
}
