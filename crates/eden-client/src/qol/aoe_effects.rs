//! GWToolbox's AoE effect tracker (`Utils/AoeEffects.cpp` /
//! `.h`, `e5189c58c`), the model the Minimap's effect circles and the mission
//! map's "Effects" row draw.
//! Pure: the host hands each packet in with the agents' sides and positions
//! resolved (`Sides`); nothing is sent.
//!
//! | here | `AoeEffects.cpp` |
//! |---|---|
//! | [`DEFAULTS`], [`TRIGGERS`] | `LoadDefaults` 330–363 (the `SkillEffect` ids 21–37) |
//! | [`AoeTracker::generic_value`] | `OnGenericValue` 202–227: `skill_activated` (60) records a pending cast at the caster; `effect_on_agent` (21) of a tracked effect at its caster's position |
//! | [`AoeTracker::generic_value_target`] | `OnGenericValueTarget` 229–262: `skill_activated` (the fields swapped: `target` casts at `caster`); `effect_on_target` (20) at the target's position |
//! | [`AoeTracker::play_effect`] | `OnPlayEffect` 264–285: a trap's trigger first (`RemoveTriggeredEffect`), then a tracked effect at the coords; a caster-less one takes the nearest recent cast's side, else enemy |
//! | `add` | `AddEffect` 103–127: overcast Lava Font supersedes the normal one; a wave at the same spot refreshes the ring |
//! | [`AoeTracker::active`] | `GetActiveEffects` 375–386: expired ones pruned |
//! | [`AoeTracker::clear`] | `Clear` (`GameSrvTransfer`) |
//!
//! Only in an explorable area (the host's `explorable`). A trap effect is taken
//! only from `GenericValue` (`stoc_header == GenericValue::STATIC_HEADER`).
//!
//! Source: behaviour and tables transcribed from GWToolbox++
//! `Utils/AoeEffects.cpp`. The ranges are the game's skill radii; GWCA
//! names are labels only.

/// Adjacent: the game's skill radius; GWToolbox/GWCA use 166.
pub const ADJACENT: f32 = 156.0;
/// Nearby: the game's skill radius; GWToolbox/GWCA use 252.
pub const NEARBY: f32 = 240.0;
/// Area: the game's skill radius; GWToolbox/GWCA use 322.
pub const AREA: f32 = 312.0;
/// `GenericValueID::effect_on_target`.
pub const EFFECT_ON_TARGET: u32 = 20;
/// `GenericValueID::effect_on_agent`.
pub const EFFECT_ON_AGENT: u32 = 21;
/// `GenericValueID::skill_activated`.
pub const SKILL_ACTIVATED: u32 = 60;
/// `kMaxPendingCasts`.
pub const MAX_PENDING_CASTS: usize = 32;
/// `kPendingCastTtl`, ms.
pub const PENDING_CAST_TTL_MS: u64 = 8000;
/// A trap's trigger is handled once per spot for this long, ms.
pub const TRIGGER_ONCE_MS: u64 = 5000;
/// The most effects kept (OURS bound).
pub const MAX_EFFECTS: usize = 256;

/// `SkillEffect` ids.
pub mod effect {
    /// Chaos Storm.
    pub const CHAOS_STORM: u32 = 131;
    /// Meteor Shower.
    pub const METEOR_SHOWER: u32 = 341;
    /// Savannah Heat.
    pub const SAVANNAH_HEAT: u32 = 346;
    /// Lava Font.
    pub const LAVA_FONT: u32 = 347;
    /// Lava Font cast while overcast (larger).
    pub const LAVA_FONT_OVERCAST: u32 = 348;
    /// Fire Storm.
    pub const FIRE_STORM: u32 = 350;
    /// Breath of Fire.
    pub const BREATH_OF_FIRE: u32 = 351;
    /// Maelstrom.
    pub const MAELSTROM: u32 = 381;
    /// Barbed Trap.
    pub const BARBED_TRAP: u32 = 772;
    /// Its trigger.
    pub const BARBED_TRAP_ACTIVATE: u32 = 773;
    /// Flame Trap.
    pub const FLAME_TRAP: u32 = 774;
    /// Its trigger.
    pub const FLAME_TRAP_ACTIVATE: u32 = 775;
    /// Spike Trap.
    pub const SPIKE_TRAP: u32 = 777;
    /// Its trigger.
    pub const SPIKE_TRAP_ACTIVATE: u32 = 778;
    /// Bed of Coals.
    pub const BED_OF_COALS: u32 = 875;
    /// Churning Earth.
    pub const CHURNING_EARTH: u32 = 994;
}

/// One tracked effect's settings (`EffectSettings`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectSettings {
    /// Its colour, ARGB (the Minimap's per-skill colour).
    pub colour: u32,
    /// GWToolbox's name.
    pub name: &'static str,
    /// The effect id.
    pub effect: u32,
    /// The circle's radius, game units.
    pub range: f32,
    /// Taken only from `GenericValue` (`stoc_header` set: the traps).
    pub generic_value_only: bool,
    /// How long it lasts, ms.
    pub duration_ms: u32,
}

const fn setting(name: &'static str, effect: u32, range: f32, duration_ms: u32) -> EffectSettings {
    EffectSettings {
        colour: 0xFFFF_0000,
        name,
        effect,
        range,
        generic_value_only: false,
        duration_ms,
    }
}

const fn trap(name: &'static str, effect: u32) -> EffectSettings {
    EffectSettings {
        generic_value_only: true,
        ..setting(name, effect, ADJACENT, 90_000)
    }
}

/// `LoadDefaults`' table.
pub const DEFAULTS: [EffectSettings; 13] = [
    setting("Maelstrom", effect::MAELSTROM, ADJACENT, 10_000),
    setting("Chaos Storm", effect::CHAOS_STORM, ADJACENT, 10_000),
    setting("Savannah Heat", effect::SAVANNAH_HEAT, ADJACENT, 5000),
    setting("Breath of Fire", effect::BREATH_OF_FIRE, ADJACENT, 5000),
    setting("Lava font", effect::LAVA_FONT, ADJACENT, 5000),
    setting(
        "Lava Font (overcast)",
        effect::LAVA_FONT_OVERCAST,
        NEARBY,
        5000,
    ),
    setting("Churning Earth", effect::CHURNING_EARTH, NEARBY, 5000),
    setting("Meteor Shower", effect::METEOR_SHOWER, ADJACENT, 4000),
    setting("Fire Storm", effect::FIRE_STORM, ADJACENT, 4000),
    setting("Bed of Coals", effect::BED_OF_COALS, ADJACENT, 5000),
    trap("Barbed Trap", effect::BARBED_TRAP),
    trap("Flame Trap", effect::FLAME_TRAP),
    trap("Spike Trap", effect::SPIKE_TRAP),
];

/// `effect_triggers`: a trap's trigger effect, the trap it ends, how long the
/// triggered trap stays, and its new radius.
pub const TRIGGERS: [(u32, u32, u32, f32); 3] = [
    (
        effect::BARBED_TRAP_ACTIVATE,
        effect::BARBED_TRAP,
        2000,
        NEARBY,
    ),
    (
        effect::FLAME_TRAP_ACTIVATE,
        effect::FLAME_TRAP,
        2000,
        NEARBY,
    ),
    (
        effect::SPIKE_TRAP_ACTIVATE,
        effect::SPIKE_TRAP,
        2000,
        NEARBY,
    ),
];

fn settings_of(effect: u32) -> Option<&'static EffectSettings> {
    DEFAULTS.iter().find(|s| s.effect == effect)
}

/// An agent's side for the effects (`SourceOf`): `Some(true)` an enemy,
/// `Some(false)` one of ours (`Ally_NonAttackable`), `None` ignored.
pub type Side = Option<bool>;

/// What the host knows of the agents: a side and a position each.
pub trait Sides {
    /// The agent's side ([`Side`]).
    fn side(&self, agent: u32) -> Side;
    /// The agent's position and plane.
    fn pos(&self, agent: u32) -> Option<([f32; 2], u32)>;
}

/// One active effect (`ActiveEffect`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Active {
    /// A unique id.
    pub uid: u64,
    /// The effect.
    pub effect: u32,
    /// Where.
    pub pos: [f32; 2],
    /// Its plane.
    pub plane: u32,
    /// When it started (or was refreshed), ms.
    pub start: u64,
    /// How long it lasts, ms.
    pub duration_ms: u32,
    /// Its radius.
    pub range: f32,
    /// Cast by an enemy.
    pub from_enemy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PendingCast {
    pos: [f32; 2],
    from_enemy: bool,
    at: u64,
}

fn sqr_distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    dx.mul_add(dx, dy * dy)
}

/// The tracker (`effects`, `pending_casts`, the triggers' handled spots).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AoeTracker {
    effects: Vec<Active>,
    pending: Vec<PendingCast>,
    handled: Vec<(u32, [f32; 2], u64)>,
    next_uid: u64,
}

impl AoeTracker {
    /// `Clear` (a map change).
    pub fn clear(&mut self) {
        self.effects.clear();
        self.pending.clear();
        self.handled.clear();
    }

    /// `GetActiveEffects` at `now`: the expired ones pruned.
    pub fn active(&mut self, now: u64) -> &[Active] {
        self.effects
            .retain(|e| now.saturating_sub(e.start) <= u64::from(e.duration_ms));
        &self.effects
    }

    fn add(
        &mut self,
        now: u64,
        effect: u32,
        pos: [f32; 2],
        plane: u32,
        from_enemy: bool,
        s: &EffectSettings,
    ) {
        let near =
            |e: &Active, id: u32| e.effect == id && sqr_distance(pos, e.pos) < ADJACENT * ADJACENT;
        if effect == effect::LAVA_FONT
            && self
                .effects
                .iter()
                .any(|e| near(e, effect::LAVA_FONT_OVERCAST))
        {
            return;
        }
        if effect == effect::LAVA_FONT_OVERCAST {
            self.effects.retain(|e| !near(e, effect::LAVA_FONT));
        }
        if let Some(e) = self.effects.iter_mut().find(|e| near(e, effect)) {
            e.start = now;
            return;
        }
        if self.effects.len() >= MAX_EFFECTS {
            self.effects.remove(0);
        }
        self.next_uid = self.next_uid.wrapping_add(1);
        self.effects.push(Active {
            uid: self.next_uid,
            effect,
            pos,
            plane,
            start: now,
            duration_ms: s.duration_ms,
            range: s.range,
            from_enemy,
        });
    }

    /// `RecordPendingCast(caster, location)`.
    fn record_cast(&mut self, now: u64, sides: &dyn Sides, caster: u32, location: u32) {
        let Some(from_enemy) = sides.side(caster) else {
            return;
        };
        let at = if location != 0 { location } else { caster };
        let Some((pos, _)) = sides.pos(at) else {
            return;
        };
        self.pending
            .retain(|p| now.saturating_sub(p.at) <= PENDING_CAST_TTL_MS);
        self.pending.push(PendingCast {
            pos,
            from_enemy,
            at: now,
        });
        if self.pending.len() > MAX_PENDING_CASTS {
            self.pending.remove(0);
        }
    }

    /// `MatchPendingCast`: the nearest recent cast within `Area`.
    fn match_cast(&self, now: u64, pos: [f32; 2]) -> Side {
        let mut best = None;
        let mut best_d = AREA * AREA;
        for p in &self.pending {
            if now.saturating_sub(p.at) > PENDING_CAST_TTL_MS {
                continue;
            }
            let d = sqr_distance(pos, p.pos);
            if d <= best_d {
                best_d = d;
                best = Some(p.from_enemy);
            }
        }
        best
    }

    /// `StoC GenericValue {agent, value_id, value}` at `now`.
    pub fn generic_value(
        &mut self,
        now: u64,
        explorable: bool,
        sides: &dyn Sides,
        agent: u32,
        value_id: u32,
        value: u32,
    ) {
        if !explorable {
            return;
        }
        if value_id == SKILL_ACTIVATED {
            self.record_cast(now, sides, agent, 0);
            return;
        }
        if value_id != EFFECT_ON_AGENT {
            return;
        }
        let Some(s) = settings_of(value) else {
            return;
        };
        let (Some(from_enemy), Some((pos, plane))) = (sides.side(agent), sides.pos(agent)) else {
            return;
        };
        self.add(now, value, pos, plane, from_enemy, s);
    }

    /// `StoC GenericValueTarget {caster, target, value_id, value}` at `now`.
    #[allow(clippy::too_many_arguments, reason = "the packet's fields")]
    pub fn generic_value_target(
        &mut self,
        now: u64,
        explorable: bool,
        sides: &dyn Sides,
        caster: u32,
        target: u32,
        value_id: u32,
        value: u32,
    ) {
        if !explorable {
            return;
        }
        if value_id == SKILL_ACTIVATED {
            // The fields are swapped: `target` casts, `caster` is the victim.
            self.record_cast(now, sides, target, caster);
            return;
        }
        if value_id != EFFECT_ON_TARGET || caster == target {
            return;
        }
        let Some(s) = settings_of(value).filter(|s| !s.generic_value_only) else {
            return;
        };
        let (Some(from_enemy), Some((pos, plane))) = (sides.side(caster), sides.pos(target)) else {
            return;
        };
        self.add(now, value, pos, plane, from_enemy, s);
    }

    /// `RemoveTriggeredEffect(effect, pos)`: a trap's trigger shortens the
    /// nearest of its trap (2 s, `Nearby`), once per spot per 5 s.
    fn trigger(&mut self, now: u64, effect: u32, pos: [f32; 2]) {
        let Some(&(_, trap, duration_ms, range)) = TRIGGERS.iter().find(|t| t.0 == effect) else {
            return;
        };
        self.handled
            .retain(|h| now.saturating_sub(h.2) < TRIGGER_ONCE_MS);
        // The same trap at the very same spot: bit-exact, as the packet sent it.
        if self
            .handled
            .iter()
            .any(|h| h.0 == effect && h.1.map(f32::to_bits) == pos.map(f32::to_bits))
        {
            return;
        }
        self.handled.push((effect, pos, now));
        let mut best: Option<usize> = None;
        let mut best_d = NEARBY * NEARBY;
        for (i, e) in self.effects.iter().enumerate() {
            if e.effect != trap {
                continue;
            }
            let d = sqr_distance(pos, e.pos);
            if d > best_d {
                continue;
            }
            best = Some(i);
            best_d = d;
        }
        if let Some(e) = best.and_then(|i| self.effects.get_mut(i)) {
            e.start = now;
            e.duration_ms = duration_ms;
            e.range = range;
        }
    }

    /// `StoC PlayEffect {coords, plane, agent, effect_id}` at `now`.
    #[allow(clippy::too_many_arguments, reason = "the packet's fields")]
    pub fn play_effect(
        &mut self,
        now: u64,
        explorable: bool,
        sides: &dyn Sides,
        agent: u32,
        effect: u32,
        coords: [f32; 2],
        plane: u32,
    ) {
        if !explorable {
            return;
        }
        self.trigger(now, effect, coords);
        let Some(s) = settings_of(effect).filter(|s| !s.generic_value_only) else {
            return;
        };
        // Caster-less (Fire Storm, Meteor Shower): the nearest recent
        // cast's side; unknown shows as an enemy's.
        let from_enemy = sides
            .side(agent)
            .or_else(|| self.match_cast(now, coords))
            .unwrap_or(true);
        self.add(now, effect, coords, plane, from_enemy, s);
    }
}

#[cfg(test)]
mod tests;
