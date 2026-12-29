//! The game side of music: gameplay cues, client-side battle music and the
//! battle-end trigger. Everything here only
//! writes the script globals the map's director script reads; the script
//! chooses the track.
//!
//! - **Music cue(cue)**: a cue below 23 sets the event id `(ev, par)` of its
//!   table row; Eden rejects a negative one. The table is
//!   `eden_client::music_cues`; the host hands it over with
//!   [`MusicDirector::set_cues`].
//! - **Music advance(dt)**: the threat
//!   ratio sampled once a second (0 without a local player); **enter** battle
//!   when the explorable gate holds, the damage timer is `< 30` and
//!   `ratio ≥ 0.5`; **stay** while (gate or timer `< 30`) and (`ratio > 0.1`
//!   or timer `< 5`); **level-triggered** event writes every tick: in battle
//!   with event 0 → `musboss = musepic = 0`, event id (2, 0); out of battle with
//!   event 2 → `musboss = boss`, `musepic = ratio ≥ 1.5`, event id (0, 0); `musbatl`
//!   = the battle flag every tick. The threat ratio's own inputs (agent levels,
//!   distances, flags) are the host's: [`BattleInputs`].
//! - **The battle-end callback** (registered on `batlend`): in battle
//!   with event 2 and `ratio ≤ 0.2` → battle off, event id `(0, 0)`.
//!
//! Keys are named by the token hash, never as literals
//! (`eden_assets::sound::category::token_hash`).
//! Eden-original structure over the client's rules.

use eden_assets::sound::category::token_hash;

use crate::engine::SoundEngine;

/// The music cues a server cue number may name: a cue of this or more is
/// ignored before the cue table is read.
pub const MUSIC_CUE_COUNT: usize = 23;

/// Sound event 0: default / explore.
pub const EVENT_EXPLORE: u32 = 0;
/// Sound event 1: dance allowed, set on loading a mission-map type 0
/// instance.
pub const EVENT_DANCE: u32 = 1;
/// Sound event 2: battle.
pub const EVENT_BATTLE: u32 = 2;

/// The music init's damage-timer start, seconds.
pub const DAMAGE_TIMER_START: f32 = 30.0;
/// Enter battle while the damage timer is below this.
const ENTER_DAMAGE_S: f32 = 30.0;
/// Stay in battle while the damage timer is below this, whatever the ratio.
const STAY_DAMAGE_S: f32 = 5.0;
/// Enter battle at this threat ratio or above.
const ENTER_RATIO: f32 = 0.5;
/// Stay in battle above this ratio.
const STAY_RATIO: f32 = 0.1;
/// `musepic` at this ratio or above.
const EPIC_RATIO: f32 = 1.5;
/// `batlend` ends battle at this ratio or below.
const BATTLE_END_RATIO: f32 = 0.2;
/// The ratio is recomputed when the accumulator reaches this, seconds.
const RATIO_PERIOD_S: f32 = 1.0;

/// What advancing the music reads from the game, sampled by the host.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct BattleInputs {
    /// The in-combat gate (assumed: "in an explorable").
    pub gate: bool,
    /// The local player exists.
    pub player: bool,
    /// `threat / party`, the host's computation.
    pub ratio: f32,
    /// A boss (agent flag `0x800`) counted in the threat.
    pub boss: bool,
}

/// The director. See the module docs.
#[derive(Clone, Debug)]
pub struct MusicDirector {
    cues: Vec<(u32, u32)>,
    damage_s: f32,
    accumulator_s: f32,
    ratio: f32,
    boss: bool,
    battle: bool,
}

impl Default for MusicDirector {
    fn default() -> Self {
        Self {
            cues: Vec::new(),
            damage_s: DAMAGE_TIMER_START,
            accumulator_s: 0.0,
            ratio: 0.0,
            boss: false,
            battle: false,
        }
    }
}

impl MusicDirector {
    /// The `(event, parameter)` cue table.
    pub fn set_cues(&mut self, cues: Vec<(u32, u32)>) {
        self.cues = cues;
    }

    /// A server music cue: `StoC` 411 (receive-only).
    pub fn music_cue(&mut self, engine: &mut SoundEngine, cue: i32) {
        let Ok(index) = usize::try_from(cue) else {
            tracing::debug!(cue, "audio: negative music cue refused");
            return;
        };
        if index >= MUSIC_CUE_COUNT {
            return;
        }
        if let Some(&(event, param)) = self.cues.get(index) {
            engine.set_event(event, param);
        } else {
            tracing::debug!(cue, "audio: no music cue table");
        }
    }

    /// The map load, after its stop over 500 ms: mission id `mission`, then
    /// event id `(mission_map == 0 ? 1 : 0, 0)`.
    pub fn map_load(engine: &mut SoundEngine, mission: u32, mission_map: u32) {
        engine.set_mission(mission);
        let event = if mission_map == 0 {
            EVENT_DANCE
        } else {
            EVENT_EXPLORE
        };
        engine.set_event(event, 0);
    }

    /// The player took damage.
    pub fn on_damage(&mut self) {
        self.damage_s = 0.0;
    }

    /// Advances the music one frame, when the host has inputs.
    pub fn advance(&mut self, engine: &mut SoundEngine, dt_s: f32, inputs: &BattleInputs) {
        self.damage_s += dt_s;
        self.accumulator_s += dt_s;
        if self.accumulator_s >= RATIO_PERIOD_S {
            self.accumulator_s = 0.0;
            self.ratio = if inputs.player { inputs.ratio } else { 0.0 };
            self.boss = inputs.boss;
        }
        if self.battle {
            self.battle = (inputs.gate || self.damage_s < ENTER_DAMAGE_S)
                && (self.ratio > STAY_RATIO || self.damage_s < STAY_DAMAGE_S);
        } else {
            self.battle =
                inputs.gate && self.damage_s < ENTER_DAMAGE_S && self.ratio >= ENTER_RATIO;
        }
        let event = engine.global(token_hash("eventid")).cast_unsigned();
        if self.battle && event == EVENT_EXPLORE {
            engine.set_global(token_hash("musboss"), 0);
            engine.set_global(token_hash("musepic"), 0);
            engine.set_event(EVENT_BATTLE, 0);
        } else if !self.battle && event == EVENT_BATTLE {
            engine.set_global(token_hash("musboss"), i32::from(self.boss));
            engine.set_global(token_hash("musepic"), i32::from(self.ratio >= EPIC_RATIO));
            engine.set_event(EVENT_EXPLORE, 0);
        }
        engine.set_global(token_hash("musbatl"), i32::from(self.battle));
    }

    /// Per frame without game inputs (the pregame, a map browser): nothing
    /// to advance. Kept as the hook the world calls.
    pub fn update(&mut self, _engine: &mut SoundEngine) {}

    /// A script's trigger event `key`: the registrars the client has.
    pub fn trigger(&mut self, engine: &mut SoundEngine, key: u32) {
        if key == token_hash("batlend") {
            let event = engine.global(token_hash("eventid")).cast_unsigned();
            if self.battle && event == EVENT_BATTLE && self.ratio <= BATTLE_END_RATIO {
                self.battle = false;
                engine.set_event(EVENT_EXPLORE, 0);
            }
        }
        // Cinematic captions are not Eden's.
    }
}

#[cfg(test)]
mod tests;
