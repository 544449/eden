//! Wading: a character in water, checked every frame.
//!
//! | Here | Client |
//! |---|---|
//! | [`WaterState::of`] | `L` = the water's sea level (the bobbing surface); status `0x8000` (deep) = `z > L + 24`; status `0x4000` (in water) = `z > L` (the game's up is `-Z`: a larger `z` is lower) |
//! | [`Wading::step`]'s [`WadeEvent::Enter`] | the frame `0x4000` is first set, and only for a player (status `0x400000`): by the water type (`mode`), a one-shot splash ghost `[0, 43043, 74047, 0][mode]` and a ghost following the agent, looping until it leaves, `[0, 42631, 74046, 143790][mode]` (mode 0: neither; 3: no splash) |
//! | the effect's sequence | `0x58ef8db8` while moving , else `0xc45a93e0`; it switches as the agent starts or stops ([`WadeEvent::Turn`]) |
//! | [`WadeEvent::Leave`] | out of the water: `0x4000` cleared, the agent's effect destroyed |
//! | [`Wading::footstep_land`] | A footstep: with `0x4000` set, off mission `0x2a5`, the land type is `0x20`, or `0x24` deep, instead of the ground's: sound tiles 8 and 9, the models' water steps; no footprint for either |
//!
//! Assumed: status `0x400000` is "a player" (GWCA's `AgentLiving::type_map`
//! comment). Whether a non-player wading still makes the effect elsewhere is
//! not known.
//!
//! Source: GWCA names, as labels only.

use std::collections::BTreeMap;

/// Deeper than this below the surface is deep (status `0x8000`).
pub const DEEP_BELOW_SURFACE: f32 = 24.0;
/// The footstep's land type for a wading agent.
pub const LAND_WADING: u32 = 0x20;
/// ... and for one in deep water.
pub const LAND_WADING_DEEP: u32 = 0x24;
/// The mission where wading keeps the ground's land type.
pub const DRY_MISSION: u32 = 0x2a5;
/// The splash on entering the water, by `mode`.
pub const SPLASH_MODELS: [u32; 4] = [0, 43_043, 74_047, 0];
/// The effect while in the water, by `mode`.
pub const EFFECT_MODELS: [u32; 4] = [0, 42_631, 74_046, 143_790];
/// The effect's sequence while the agent moves.
pub const SEQUENCE_MOVING: u32 = 0x58ef_8db8;
/// ... and while it stands.
pub const SEQUENCE_STANDING: u32 = 0xc45a_93e0;

/// One agent's water bits (status `0x4000` / `0x8000`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WaterState {
    /// `0x4000`: below the surface.
    pub in_water: bool,
    /// `0x8000`: more than [`DEEP_BELOW_SURFACE`] below it.
    pub deep: bool,
}

impl WaterState {
    /// The bits at agent height `z` under a surface at `sea_level` (both
    /// game world `z`, up is `-Z`).
    #[must_use]
    pub fn of(z: f32, sea_level: f32) -> Self {
        Self {
            in_water: z > sea_level,
            deep: z > sea_level + DEEP_BELOW_SURFACE,
        }
    }
}

/// The effect's sequence for a moving or standing agent.
#[must_use]
pub const fn effect_sequence(moving: bool) -> u32 {
    if moving {
        SEQUENCE_MOVING
    } else {
        SEQUENCE_STANDING
    }
}

/// What one [`Wading::step`] asks of the agent view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WadeEvent {
    /// A player stepped into the water: the splash (played once at the
    /// agent) and the effect (following it, looping, at `sequence`), each
    /// when its table names one.
    Enter {
        /// The agent.
        agent: u32,
        /// The splash's model file.
        splash: Option<u32>,
        /// The effect's model file and sequence id.
        effect: Option<(u32, u32)>,
    },
    /// The wading player started or stopped moving: the effect plays
    /// `sequence`.
    Turn {
        /// The agent.
        agent: u32,
        /// The sequence id.
        sequence: u32,
    },
    /// The agent left the water (or the world): its effect goes.
    Leave {
        /// The agent.
        agent: u32,
    },
}

/// One drawn character this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wader {
    /// The agent.
    pub agent: u32,
    /// Its world `z`.
    pub z: f32,
    /// It moves.
    pub moving: bool,
    /// A player (status `0x400000`).
    pub player: bool,
}

/// Every drawn character's water state, across frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wading {
    agents: BTreeMap<u32, (WaterState, bool)>,
}

impl Wading {
    /// One frame: `waders` under a surface at `sea_level` of `mode` (`None`:
    /// no water on the map, nobody wades). An agent no longer drawn leaves.
    pub fn step(&mut self, waders: &[Wader], water: Option<(f32, u8)>) -> Vec<WadeEvent> {
        let mut events = Vec::new();
        let gone: Vec<u32> = self
            .agents
            .keys()
            .copied()
            .filter(|a| !waders.iter().any(|w| w.agent == *a))
            .collect();
        for agent in gone {
            if self.agents.remove(&agent).is_some_and(|(s, _)| s.in_water) {
                events.push(WadeEvent::Leave { agent });
            }
        }
        for w in waders {
            let now = water.map_or_else(WaterState::default, |(sea, _)| WaterState::of(w.z, sea));
            let (before, was_moving) = self.agents.get(&w.agent).copied().unwrap_or_default();
            self.agents.insert(w.agent, (now, w.moving));
            match (before.in_water, now.in_water) {
                (false, true) if w.player => {
                    let mode = usize::from(water.map_or(0, |(_, mode)| mode));
                    let model = |table: &[u32; 4]| table.get(mode).copied().filter(|&m| m != 0);
                    events.push(WadeEvent::Enter {
                        agent: w.agent,
                        splash: model(&SPLASH_MODELS),
                        effect: model(&EFFECT_MODELS).map(|m| (m, effect_sequence(w.moving))),
                    });
                }
                (true, false) => events.push(WadeEvent::Leave { agent: w.agent }),
                (true, true) if w.player && was_moving != w.moving => {
                    events.push(WadeEvent::Turn {
                        agent: w.agent,
                        sequence: effect_sequence(w.moving),
                    });
                }
                _ => {}
            }
        }
        events
    }

    /// Agent `agent`'s water bits, as last stepped.
    #[must_use]
    pub fn state(&self, agent: u32) -> WaterState {
        self.agents.get(&agent).map_or_default(|&(s, _)| s)
    }

    /// The footstep's land type for agent `agent` on `mission`, when wading
    /// overrides the ground's: [`LAND_WADING`] or [`LAND_WADING_DEEP`].
    #[must_use]
    pub fn footstep_land(&self, agent: u32, mission: Option<u32>) -> Option<u32> {
        let s = self.state(agent);
        (s.in_water && mission != Some(DRY_MISSION)).then_some(if s.deep {
            LAND_WADING_DEEP
        } else {
            LAND_WADING
        })
    }

    /// A new instance: nobody wades.
    pub fn clear(&mut self) {
        self.agents.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wader(agent: u32, z: f32, moving: bool, player: bool) -> Wader {
        Wader {
            agent,
            z,
            moving,
            player,
        }
    }

    /// In the water below the surface (the game's `-Z` up: a larger `z`), deep past
    /// 24 below it.
    #[test]
    fn the_water_bits_follow_the_depth_below_the_surface() {
        let sea = -100.0;
        assert_eq!(WaterState::of(-150.0, sea), WaterState::default(), "above");
        assert_eq!(
            WaterState::of(-90.0, sea),
            WaterState {
                in_water: true,
                deep: false
            }
        );
        assert_eq!(
            WaterState::of(-70.0, sea),
            WaterState {
                in_water: true,
                deep: true
            }
        );
    }

    /// **A PLAYER STEPPING IN SPLASHES AND WADES; LEAVING ENDS IT; A TURN
    /// SWITCHES THE EFFECT'S CLIP**; an NPC wades (its footsteps) but makes
    /// no ghost; mode 3 has no splash; no water, nobody wades.
    #[test]
    fn a_player_entering_the_water_splashes_once_and_wades() {
        let mut w = Wading::default();
        let water = Some((-100.0, 1));
        assert_eq!(w.step(&[wader(1, -150.0, true, true)], water), []);
        assert_eq!(
            w.step(&[wader(1, -90.0, true, true)], water),
            [WadeEvent::Enter {
                agent: 1,
                splash: Some(43_043),
                effect: Some((42_631, SEQUENCE_MOVING))
            }]
        );
        assert_eq!(w.step(&[wader(1, -90.0, true, true)], water), [], "once");
        assert_eq!(
            w.step(&[wader(1, -90.0, false, true)], water),
            [WadeEvent::Turn {
                agent: 1,
                sequence: SEQUENCE_STANDING
            }]
        );
        assert_eq!(
            w.step(&[wader(1, -150.0, false, true)], water),
            [WadeEvent::Leave { agent: 1 }]
        );
        // An NPC: no ghost, but its steps are the water's.
        assert_eq!(w.step(&[wader(2, -90.0, true, false)], water), []);
        assert_eq!(w.footstep_land(2, None), Some(LAND_WADING));
        // Mode 3: the effect alone.
        let mut lava = Wading::default();
        assert_eq!(
            lava.step(&[wader(3, -90.0, false, true)], Some((-100.0, 3))),
            [WadeEvent::Enter {
                agent: 3,
                splash: None,
                effect: Some((143_790, SEQUENCE_STANDING))
            }]
        );
        // No water on the map.
        let mut dry = Wading::default();
        assert_eq!(dry.step(&[wader(4, 500.0, true, true)], None), []);
        assert_eq!(dry.footstep_land(4, None), None);
    }

    /// The footstep's land override: shallow `0x20`, deep `0x24`, the ground's
    /// on mission `0x2a5` and out of the water.
    #[test]
    fn a_wading_step_reads_the_water_land_types() {
        let mut w = Wading::default();
        let water = Some((-100.0, 1));
        w.step(
            &[wader(1, -90.0, true, true), wader(2, -50.0, true, true)],
            water,
        );
        assert_eq!(w.footstep_land(1, Some(1)), Some(LAND_WADING));
        assert_eq!(w.footstep_land(2, Some(1)), Some(LAND_WADING_DEEP));
        assert_eq!(w.footstep_land(1, Some(DRY_MISSION)), None);
        assert_eq!(w.footstep_land(9, Some(1)), None);
        assert_eq!(
            crate::footstep_sound::land_tile(LAND_WADING, false),
            8,
            "the footstep sound's tile"
        );
    }
}
