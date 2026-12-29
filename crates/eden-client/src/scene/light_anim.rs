//! The pregame scene models' **light animation**, per frame.
//!
//! The client animates a model's lights on every animate: each of the model's
//! light animation records re-colours one of its lights from keyframed tracks at
//! the instance's **own sequence time**, which advances and loops. The table,
//! the search and the two setters are [`eden_assets::material::light_anim`]'s.
//! The client animates every drawn scene model by the frame's `dt`
//! (`crate::uv_clock::Placed::Scene`), so a scene model's lights animate on the
//! clock its sequence-time texture channels run on.
//!
//! What this module adds is the join: which [`SceneOmniLight`] each animated
//! record is, and a clock per model. Positions do not animate (no position
//! track); only colour, intensity and the cutoff (`far`) change.
//!
//! **The clock** is the one `crate::part_stages::UvAnims::seed` gives a scene
//! model: sequence 0 from its start, flags 0 (looping), stepped by
//! `dt * rate` in 1/100000 s ticks, unjittered, `rate` being the chapter's
//! animate scale for that model (`crate::scene::pregame_time_scale`). Assumed:
//! the scene models play sequence 0. A model with no playable sequence 0
//! samples at [`NO_SEQUENCE_TICK`], before every key: its tracks hold their
//! first keys.
//!
//! In the retail archive, 11 of the 34 light-carrying models animate a light;
//! among the pregame scenes, Chapter 1's backdrop 386733 (lights 2 and 3:
//! colour and intensity) and Chapter 4's 301007 (light 2: intensity).
//!
//! The sampling is `eden_assets::material::light_anim`'s.

use eden_assets::material::light_anim::animate_lights;
use eden_assets::material::{LightAnim, LightKind, LightState, ModelLight};
use eden_assets::model::{PROP_DEFAULT_FLAGS, SequencePlayback, Skeleton};
use eden_particles::clock::seconds_to_ticks;

use crate::part_stages::NO_SEQUENCE_TICK;
use crate::scene::geometry::SceneOmniLight;

/// One drawn model's animated lights.
#[derive(Debug, Clone)]
struct AnimatedLights {
    /// The model's file id, for a log line.
    file_id: u32,
    /// Sequence 0 at its start, or `None` (no playable sequence 0).
    seed: Option<SequencePlayback>,
    /// The clock now.
    play: Option<SequencePlayback>,
    /// Its model animate `dt` scale.
    rate: f32,
    /// Every light record of the model, static.
    lights: Vec<ModelLight>,
    /// Its mdl light anim records, in table order.
    anims: Vec<LightAnim>,
    /// Per light record, what the setters last left.
    states: Vec<LightState>,
    /// Per light record, its index in the scene's omni list, or `None` for a
    /// record `scene::geometry` does not hand to the rig (a directional one)
    /// or that no record animates (it keeps the static value).
    slots: Vec<Option<usize>>,
}

impl AnimatedLights {
    fn tick(&self) -> i32 {
        self.play.map_or(NO_SEQUENCE_TICK, |play| play.tick())
    }

    fn step(&mut self, dt: f32) {
        if let Some(play) = self.play.as_mut() {
            let ticks = seconds_to_ticks(dt * self.rate);
            let ticks = i32::try_from(ticks).unwrap_or(if ticks < 0 { i32::MIN } else { i32::MAX });
            play.advance(ticks, PROP_DEFAULT_FLAGS);
        }
    }
}

/// Every drawn scene model whose lights animate, and their clocks.
///
/// Built by `scene::geometry::load_scene`; the composition root clones it,
/// steps it each frame ([`Self::advance`] or [`Self::hold`]) and writes the
/// frame's values over the scene's static omni list ([`Self::apply`]).
#[derive(Debug, Clone, Default)]
pub struct SceneLightAnims {
    models: Vec<AnimatedLights>,
}

impl SceneLightAnims {
    /// Registers one drawn model: its whole light table `lights`, its
    /// animation `anims`, the `0x0FA1` skeleton chunk its clock comes from,
    /// its model animate rate, and `first_omni`, the scene omni index its
    /// first omni record took. Nothing is kept for a model with no
    /// animation.
    pub(crate) fn add(
        &mut self,
        file_id: u32,
        (lights, anims): (Vec<ModelLight>, Vec<LightAnim>),
        skeleton: Option<&[u8]>,
        rate: f32,
        first_omni: usize,
    ) {
        if anims.is_empty() || lights.is_empty() {
            return;
        }
        let seed = skeleton
            .and_then(|bytes| Skeleton::parse(bytes).ok())
            .and_then(|parsed| SequencePlayback::default_for_prop(&parsed));
        // `scene::geometry::omni_lights_in` keeps the omni records in record
        // order, so an omni record's slot counts the omni records before it.
        let driven: Vec<usize> = anims
            .iter()
            .filter_map(|anim| anim.light_index(lights.len()))
            .collect();
        let mut next = first_omni;
        let slots = lights
            .iter()
            .enumerate()
            .map(|(i, light)| {
                let slot = (light.kind == LightKind::Omni).then(|| {
                    let slot = next;
                    next = next.saturating_add(1);
                    slot
                });
                slot.filter(|_| driven.contains(&i))
            })
            .collect();
        let states = lights.iter().map(LightState::at_rest).collect();
        tracing::info!(
            file_id,
            records = anims.len(),
            clock = seed.is_some(),
            "scene model lights animate"
        );
        self.models.push(AnimatedLights {
            file_id,
            seed,
            play: seed,
            rate,
            lights,
            anims,
            states,
            slots,
        });
    }

    /// Whether no drawn model animates a light.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.models.is_empty()
    }

    /// The animated models' file ids, for a log line.
    #[must_use]
    pub fn file_ids(&self) -> Vec<u32> {
        self.models.iter().map(|m| m.file_id).collect()
    }

    /// One frame of `dt` seconds on every model's clock.
    pub fn advance(&mut self, dt: f32) {
        for model in &mut self.models {
            model.step(dt);
        }
    }

    /// Every clock `seconds` from its start, in 60 Hz frames (a headless
    /// shot's `EDEN_ANIM_T`, as `crate::uv_clock::UvClocks::hold` steps).
    /// Restarts first, so holding the same time every frame holds one value.
    pub fn hold(&mut self, seconds: f32) {
        for model in &mut self.models {
            model.play = model.seed;
            for dt in crate::props::animation::prime_steps(seconds) {
                model.step(dt);
            }
        }
    }

    /// Every model's lights at its clock, written over `omni` (the scene's omni
    /// list, positions untouched): colour as the device's RGB over 255,
    /// intensity, and the cutoff. Returns whether any entry changed.
    pub fn apply(&mut self, omni: &mut [SceneOmniLight]) -> bool {
        let mut changed = false;
        for model in &mut self.models {
            let tick = model.tick();
            animate_lights(&model.anims, &model.lights, tick, &mut model.states);
            for (state, slot) in model.states.iter().zip(&model.slots) {
                let Some(entry) = slot.and_then(|slot| omni.get_mut(slot)) else {
                    continue;
                };
                let colour =
                    eden_assets::pregame::device_rgb(state.colour.map(|c| f32::from(c) / 255.0));
                let next = (
                    entry.0,
                    colour,
                    state.intensity,
                    state.attenuation.map(|pair| pair[1]),
                );
                if *entry != next {
                    *entry = next;
                    changed = true;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests;
