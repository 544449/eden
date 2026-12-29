//! Agents' health as the bars read it: the character agent's health
//! slot and the status word.
//!
//! The server sends the maximum (character notify `0x2A`), the current fraction
//! (`0x22`, or `0x20` full with no rate), the rate (`0x2C`) and damage
//! deltas (`0x10`–`0x12`, fractions of the maximum); the client integrates
//! the rate every frame and rescales on a new maximum keeping the points. The
//! status word arrives whole (`240` / `241`). The bar shows `clamp(min(cap, cur),
//! 0, 1)`; the cap is not sent on these ids, so it stays 1. The level rides the
//! same channel (`0x24` / `0x25`), for the party bars' profession tags.

use std::collections::BTreeMap;

/// The character notify ids that reach the health slot.
pub mod notify {
    /// Damage, critical, kind 2: `value` is a delta (float).
    pub const DAMAGE: [u32; 3] = [0x10, 0x11, 0x12];
    /// Full health, no rate (value ignored).
    pub const FULL: u32 = 0x20;
    /// The health fraction (float).
    pub const HEALTH: u32 = 0x22;
    /// The maximum health (int).
    pub const MAX_HEALTH: u32 = 0x2a;
    /// The health rate (float).
    pub const HEALTH_RATE: u32 = 0x2c;
    /// The level (int).
    pub const LEVEL: u32 = 0x24;
    /// A level change (int).
    pub const LEVEL_UP: u32 = 0x25;
    /// The energy fraction (float).
    pub const ENERGY: u32 = 0x21;
    /// The maximum energy (int).
    pub const MAX_ENERGY: u32 = 0x29;
    /// The energy rate (float).
    pub const ENERGY_RATE: u32 = 0x2b;
    /// An energy points adjust from a spell (float).
    pub const ENERGY_ADJUST: [u32; 2] = [0x34, 0x35];
    /// A heal (or a drain) on the health slot. The server sends `0x37 1.0`
    /// right after a resurrection's status word.
    pub const HEALTH_ADJUST: [u32; 2] = [0x37, 0x38];
    /// Energy spent (float): an energy points adjust.
    pub const ENERGY_SPEND: u32 = 0x3e;
    /// The team colour notify `(agent, value)` (int): the team byte
    /// the consider colour reads on a team map.
    pub const TEAM_COLOR: u32 = 0x41;
}

/// The status word's dead bit.
pub const STATUS_DEAD: u32 = 0x10;

/// One agent's health slot and status word.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AgentHealth {
    /// `cur`, a fraction of the maximum.
    pub cur: f32,
    /// The rate, fractions per second.
    pub rate: f32,
    /// The maximum, points (0: unknown).
    pub max: u32,
    /// The status word.
    pub status: u32,
    /// The level.
    pub level: u32,
}

impl Default for AgentHealth {
    fn default() -> Self {
        Self {
            cur: 1.0,
            rate: 0.0,
            max: 0,
            status: 0,
            level: 0,
        }
    }
}

impl AgentHealth {
    /// The bar's fraction.
    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.cur.is_nan() {
            0.0
        } else {
            self.cur.clamp(0.0, 1.0)
        }
    }

    /// A new maximum keeps the points and adds the increase.
    fn set_max(&mut self, new_max: u32) {
        if self.status & STATUS_DEAD == 0 {
            if new_max == 0 {
                self.cur = 1.0;
                self.rate = 0.0;
            } else if self.max != 0 {
                #[allow(clippy::cast_precision_loss, reason = "health points")]
                let (old, new) = (self.max as f32, new_max as f32);
                self.rate *= old / new;
                let delta = new - old;
                let points = self.cur * old;
                let d = if delta <= 0.0 {
                    delta
                } else {
                    delta.min(new - points)
                };
                self.cur = (points + d) / new;
            }
        }
        self.max = new_max;
    }

    /// A health adjust: `delta` added, at most 1, floored at `min(v, 0)`.
    fn adjust(&mut self, delta: f32) {
        if self.status & STATUS_DEAD != 0 {
            return;
        }
        self.spell_adjust(delta);
    }

    /// A spell adjust: the same write as [`Self::adjust`], with no dead test
    /// (the cap is 1 here).
    fn spell_adjust(&mut self, delta: f32) {
        let v = self.cur;
        let n = delta + v;
        self.cur = if n > 1.0 { 1.0 } else { n.max(v.min(0.0)) };
    }
}

/// Every agent's health.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentStats {
    agents: BTreeMap<u32, AgentHealth>,
    /// The energy slot by agent; `cur`, `rate`, `max` as the health slot's
    /// (`status` and `level` unused: the status word is the health record's).
    energy: BTreeMap<u32, AgentHealth>,
    /// Each agent's team colour id ([`notify::TEAM_COLOR`]), `0` none.
    teams: BTreeMap<u32, u8>,
}

impl AgentStats {
    /// One notify; `value` is the dword or the float's bits. Returns whether a
    /// health slot changed (an energy notify updates the energy slot and
    /// returns `false`).
    pub fn notify(&mut self, id: u32, agent: u32, value: u32, float: bool) -> bool {
        let f = f32::from_bits(value);
        // A float that is not finite (a NaN or infinite fraction, rate or
        // adjust) is dropped: stored, it would keep the bars NaN.
        if float && !f.is_finite() {
            return false;
        }
        if self.notify_energy(id, agent, value, float) {
            return false;
        }
        if id == notify::TEAM_COLOR && !float {
            // The team is a byte: the low byte of the dword.
            self.teams.insert(agent, value.to_le_bytes()[0]);
            return false;
        }
        let known = matches!(
            (id, float),
            (notify::FULL, _)
                | (notify::HEALTH | notify::HEALTH_RATE, true)
                | (notify::MAX_HEALTH | notify::LEVEL | notify::LEVEL_UP, false)
        ) || (float
            && (notify::DAMAGE.contains(&id) || notify::HEALTH_ADJUST.contains(&id)));
        if !known {
            return false;
        }
        let h = self.agents.entry(agent).or_default();
        match id {
            notify::FULL => {
                h.rate = 0.0;
                h.cur = 1.0;
            }
            notify::HEALTH => h.cur = f,
            notify::MAX_HEALTH => h.set_max(value),
            notify::HEALTH_RATE => h.rate = f,
            notify::LEVEL | notify::LEVEL_UP => h.level = value,
            id if notify::HEALTH_ADJUST.contains(&id) => h.spell_adjust(f),
            _ => h.adjust(f),
        }
        true
    }

    /// The energy half of [`Self::notify`]:
    /// `0x21` the fraction, `0x29` the maximum (rescaled as the health slot's;
    /// assumed), `0x2B` the rate (fractions per second), `0x34`/`0x35`/`0x3E` a
    /// signed fraction added (assumed: the sign is as sent; the second pool's
    /// cap is not modelled). `true` when it was an energy id.
    fn notify_energy(&mut self, id: u32, agent: u32, value: u32, float: bool) -> bool {
        let f = f32::from_bits(value);
        let dead = self
            .agents
            .get(&agent)
            .is_some_and(|h| h.status & STATUS_DEAD != 0);
        let e = match (id, float) {
            (notify::ENERGY | notify::ENERGY_RATE | notify::ENERGY_SPEND, true)
            | (notify::MAX_ENERGY, false) => self.energy.entry(agent).or_default(),
            (id, true) if notify::ENERGY_ADJUST.contains(&id) => {
                self.energy.entry(agent).or_default()
            }
            _ => return false,
        };
        // The health record's status word guards the energy pool too.
        e.status = if dead { STATUS_DEAD } else { 0 };
        match id {
            notify::ENERGY => e.cur = f,
            notify::MAX_ENERGY => e.set_max(value),
            notify::ENERGY_RATE => e.rate = f,
            // A spell adjust: no dead test.
            id if notify::ENERGY_ADJUST.contains(&id) => e.spell_adjust(f),
            _ => e.adjust(f),
        }
        true
    }

    /// The energy slot, if an energy notify arrived.
    #[must_use]
    pub fn energy(&self, agent: u32) -> Option<&AgentHealth> {
        self.energy.get(&agent)
    }

    /// `240` / `241`: the status word. The dead bit arriving zeroes the
    /// health and energy `cur` and `rate`, so neither a negative value nor its
    /// regeneration outlives the death.
    pub fn status(&mut self, agent: u32, status: u32) {
        let h = self.agents.entry(agent).or_default();
        let dies = status & STATUS_DEAD != 0 && h.status & STATUS_DEAD == 0;
        h.status = status;
        if dies {
            (h.cur, h.rate) = (0.0, 0.0);
        }
        if let Some(e) = self.energy.get_mut(&agent) {
            e.status = status & STATUS_DEAD;
            if dies {
                (e.cur, e.rate) = (0.0, 0.0);
            }
        }
    }

    /// The rates integrated over `dt`. Returns whether any moved.
    pub fn advance(&mut self, dt: f32) -> bool {
        let mut moved = false;
        for h in self.agents.values_mut() {
            if h.rate != 0.0 {
                let v = h.cur + dt * h.rate;
                h.cur = if v > 1.0 { 1.0 } else { v.max(h.cur.min(0.0)) };
                moved = true;
            }
        }
        // The energy pools integrate alike; the return stays the health bars'.
        for e in self.energy.values_mut() {
            if e.rate != 0.0 {
                let v = e.cur + dt * e.rate;
                e.cur = if v > 1.0 { 1.0 } else { v.max(e.cur.min(0.0)) };
            }
        }
        moved
    }

    /// An agent's record, if one arrived.
    #[must_use]
    pub fn get(&self, agent: u32) -> Option<&AgentHealth> {
        self.agents.get(&agent)
    }

    /// An agent's team colour id ([`notify::TEAM_COLOR`]), `0` with none.
    #[must_use]
    pub fn team(&self, agent: u32) -> u8 {
        self.teams.get(&agent).copied().unwrap_or(0)
    }

    /// The client's removal of an agent's kept data: full health and energy,
    /// no maximum, no status, no team. The level is not part of it.
    pub fn forget(&mut self, agent: u32) {
        if let Some(h) = self.agents.get_mut(&agent) {
            *h = AgentHealth {
                level: h.level,
                ..AgentHealth::default()
            };
        }
        self.energy.remove(&agent);
        self.teams.remove(&agent);
    }

    /// Forgets everything (a map change).
    pub fn clear(&mut self) {
        self.agents.clear();
        self.energy.clear();
        self.teams.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::{AgentStats, STATUS_DEAD, notify};

    /// A NaN or infinite health or energy float from the wire is dropped: the
    /// bars keep their last fraction rather than going NaN until the next
    /// update (a NaN rate would keep it NaN).
    #[test]
    fn a_non_finite_health_or_energy_float_is_dropped() {
        const AGENT: u32 = 6;
        let mut stats = AgentStats::default();
        let float = |s: &mut AgentStats, id, v: f32| s.notify(id, AGENT, v.to_bits(), true);
        float(&mut stats, notify::HEALTH, 0.5);
        float(&mut stats, notify::ENERGY, 0.25);
        assert!(!float(&mut stats, notify::HEALTH, f32::NAN));
        assert!(!float(&mut stats, notify::HEALTH_RATE, f32::INFINITY));
        float(&mut stats, notify::ENERGY, f32::NAN);
        assert_eq!(
            stats.get(AGENT).map(super::AgentHealth::fraction),
            Some(0.5)
        );
        assert_eq!(
            stats.energy(AGENT).map(super::AgentHealth::fraction),
            Some(0.25)
        );
    }

    /// The dead bit arriving zeroes the health and energy `cur` and `rate`, so
    /// a negative value (a health adjust and the advance keep one) and its
    /// regeneration die with the agent. After the resurrect a heal shows at
    /// once. **Fails if** death keeps them (the bar reads 0 and then slowly
    /// fills).
    #[test]
    fn death_zeroes_health_so_a_resurrect_shows_at_once() {
        const AGENT: u32 = 5;
        let mut stats = AgentStats::default();
        let float = |s: &mut AgentStats, id, v: f32| s.notify(id, AGENT, v.to_bits(), true);
        // A health notify stores the value as sent.
        float(&mut stats, notify::HEALTH, -0.3);
        float(&mut stats, notify::HEALTH_RATE, 0.01);
        float(&mut stats, notify::ENERGY, 0.5);
        float(&mut stats, notify::ENERGY_RATE, 0.02);
        assert!(
            stats.get(AGENT).is_some_and(|h| h.cur < 0.0),
            "a negative kept"
        );
        stats.status(AGENT, STATUS_DEAD);
        let h = *stats.get(AGENT).expect("a record");
        assert_eq!((h.cur, h.rate), (0.0, 0.0));
        let e = *stats.energy(AGENT).expect("an energy record");
        assert_eq!((e.cur, e.rate), (0.0, 0.0));
        stats.status(AGENT, 0);
        float(&mut stats, notify::DAMAGE[0], 0.25);
        let shown = stats.get(AGENT).map(super::AgentHealth::fraction);
        assert_eq!(shown, Some(0.25));
    }

    /// An agent that left dead and came back alive with no health notify
    /// (the server sends none for a full bar) has a full bar. Fails when
    /// `forget` does nothing (0).
    #[test]
    fn a_forgotten_agent_comes_back_full() {
        const AGENT: u32 = 9;
        let mut stats = AgentStats::default();
        stats.notify(notify::LEVEL, AGENT, 20, false);
        stats.notify(notify::MAX_HEALTH, AGENT, 480, false);
        stats.notify(notify::ENERGY, AGENT, 0.5_f32.to_bits(), true);
        stats.status(AGENT, STATUS_DEAD);
        stats.forget(AGENT);
        stats.status(AGENT, 0);
        let h = *stats.get(AGENT).expect("a record");
        assert_eq!((h.fraction(), h.max, h.level), (1.0, 0, 20));
        assert_eq!(stats.energy(AGENT), None);
    }

    /// A resurrection is the status word cleared (`241 {agent, 0}`) then `0x37`
    /// (health, 1.0; players and heroes alike) and `0x34` for energy, each
    /// added to its slot. The bar ends full and the agent alive; a heal while
    /// alive adds too, capped at 1. Fails when `0x37` is not read.
    #[test]
    fn a_resurrect_fills_the_bar_from_its_spell_adjust() {
        const AGENT: u32 = 7;
        let mut stats = AgentStats::default();
        let float = |s: &mut AgentStats, id, v: f32| s.notify(id, AGENT, v.to_bits(), true);
        float(&mut stats, notify::HEALTH, 0.6);
        float(&mut stats, notify::ENERGY, 0.5);
        stats.status(AGENT, STATUS_DEAD);
        stats.status(AGENT, 0);
        float(&mut stats, notify::HEALTH_ADJUST[0], 1.0);
        float(&mut stats, notify::ENERGY_ADJUST[0], 1.0);
        let h = *stats.get(AGENT).expect("a record");
        assert_eq!((h.fraction(), h.status & STATUS_DEAD), (1.0, 0));
        assert_eq!(stats.energy(AGENT).map(|e| e.cur), Some(1.0));
        // A heal while alive: added, at most 1.
        float(&mut stats, notify::DAMAGE[0], -0.5);
        float(&mut stats, notify::HEALTH_ADJUST[0], 0.2);
        assert!((stats.get(AGENT).expect("a record").cur - 0.7).abs() < 1e-6);
        float(&mut stats, notify::HEALTH_ADJUST[1], 0.9);
        assert_eq!(stats.get(AGENT).map(|h| h.cur), Some(1.0));
    }
}
