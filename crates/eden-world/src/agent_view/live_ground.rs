//! The agents on the ground: wading, footsteps, ghost sounds, footprints.

use super::effects::{EffectLoad, NO_SCRIPT_VARS};
use super::selection::{FOOTPRINT_KIND_PAYLOAD_0, FOOTPRINT_KIND_PAYLOAD_1, FOOTPRINT_PLANT_ENV};
use super::{
    AgentFrame, AgentKind, GHOST_ID_BASE, Inner, LINK_ID_BASE, Live, Placement, ghost_agent_id,
};

impl Live {
    /// The character's water state for every drawn character
    /// (`eden_client::wading`): a player stepping into the water splashes
    /// (a one-shot ghost) and wades (a looping ghost following it, its clip
    /// switched as it starts and stops), and loses the wade on leaving. A
    /// gadget, an item, a ghost or a link is no character. The effect stands
    /// on the water and plays its own clip. Assumed: the splash follows the
    /// agent's position.
    pub(super) fn wade_frame(&mut self, inner: &Inner, frames: &[AgentFrame]) {
        use eden_client::agent_model::ghost::{DURATION_FOREVER, DURATION_SEQUENCE};
        use eden_client::wading::{WadeEvent, Wader};
        let waders: Vec<Wader> = frames
            .iter()
            .filter(|f| f.agent_id < GHOST_ID_BASE)
            .filter(|f| !self.gadgets.iter().any(|&(id, _)| id == f.agent_id))
            .filter(|f| !matches!(f.kind, AgentKind::GroundItem(_)))
            .map(|f| Wader {
                agent: f.agent_id,
                z: f.placement.position[2],
                moving: f.state.is_some(),
                player: matches!(f.kind, AgentKind::Player { .. }),
            })
            .collect();
        let position = |agent: u32| {
            frames
                .iter()
                .find(|f| f.agent_id == agent)
                .map(|f| f.placement.position)
        };
        self.walks = self
            .player_id()
            .filter(|&id| waders.iter().any(|w| w.agent == id && w.moving))
            .and_then(position);
        let mut pending = std::mem::take(&mut self.wade_pending);
        for event in self.wading.step(&waders, self.water_now) {
            match event {
                WadeEvent::Enter {
                    agent,
                    splash,
                    effect,
                } => {
                    eden_base::report(&format_args!(
                        "wading: agent {agent} steps in: splash {splash:?}, effect {effect:?}"
                    ));
                    if let (Some(file), Some(at)) = (splash, position(agent))
                        && let EffectLoad::Done(Some(model)) = self.effect_model(inner, file)
                    {
                        let id = self.ghosts.create(
                            file,
                            at,
                            DURATION_SEQUENCE,
                            model.sequence.as_ref(),
                            model.length,
                        );
                        self.ghosts.set_follow(id, agent, None);
                    }
                    if let Some(effect) = effect {
                        pending.push((agent, effect));
                    }
                }
                WadeEvent::Turn { agent, sequence } => {
                    let Some(&id) = self.wade_ghosts.get(&agent) else {
                        if let Some((_, (_, seq))) = pending.iter_mut().find(|(a, _)| *a == agent) {
                            *seq = sequence;
                        }
                        continue;
                    };
                    let Some(file) = self.ghosts.get(id).map(|g| g.model_file_id) else {
                        continue;
                    };
                    if let EffectLoad::Done(Some(model)) = self.effect_model(inner, file) {
                        let at = usize::from(sequence != eden_client::wading::SEQUENCE_MOVING);
                        let clip = model.wade_sequences.get(at).copied().flatten();
                        self.ghosts.set_sequence(id, clip.as_ref());
                    }
                }
                WadeEvent::Leave { agent } => {
                    pending.retain(|(a, _)| *a != agent);
                    // The ghost is retired: the emitters stop, the ripples
                    // already made fade out, then the ghost goes.
                    if let Some(id) = self.wade_ghosts.remove(&agent) {
                        let tail = self.world.stop_emitting(ghost_agent_id(id));
                        self.ghosts.retire(id, tail);
                    }
                }
            }
        }
        // The effects whose model loaded (one still loading waits a frame).
        let mut waiting = Vec::new();
        for (agent, (file, sequence)) in pending {
            let Some(at) = position(agent) else {
                continue;
            };
            match self.effect_model(inner, file) {
                EffectLoad::Loading => waiting.push((agent, (file, sequence))),
                EffectLoad::Done(None) => {}
                EffectLoad::Done(Some(model)) => {
                    let index = usize::from(sequence != eden_client::wading::SEQUENCE_MOVING);
                    let clip = model.wade_sequences.get(index).copied().flatten();
                    let id = self
                        .ghosts
                        .create(file, at, DURATION_FOREVER, clip.as_ref(), 0.0);
                    self.ghosts.set_follow(id, agent, None);
                    // The ghost's water flag: it stands on the surface.
                    self.ghosts.set_water(id);
                    if let Some(old) = self.wade_ghosts.insert(agent, id) {
                        self.ghosts.destroy(old);
                    }
                }
            }
        }
        self.wade_pending = waiting;
    }

    /// The footsteps the world's animators fired (trigger 10,
    /// the character's footstep trigger), each handed to the footprints.
    /// Kinds 0/1 (the atlas's narrow soles) are not modelled, so every print
    /// takes kinds 2/3.
    pub(super) fn footstep_frame(&mut self, inner: &Inner) {
        // The models' placed sounds the frame's clocks crossed
        // (the animation's new sounds: the cast animations' chants among them).
        for s in self.world.model_sounds() {
            // A ghost's sounds are its own clock's (`ghost_sounds`); the
            // scene's animator for its agent loops the default state.
            if (GHOST_ID_BASE..LINK_ID_BASE).contains(&s.agent_id) {
                continue;
            }
            // A model's ambient loop starts with its instance: an agent's or
            // a gadget's (Eden starts none for a linked item).
            let ambient = s.flags == eden_client::agent_model::AMBIENT_SOUND_FLAGS;
            if ambient {
                if s.agent_id >= LINK_ID_BASE {
                    continue;
                }
                eden_base::report(&format_args!(
                    "agent {}: ambient sound loop started: file {} at {:?}, radius {} \
                     (flags {:#x})",
                    s.agent_id, s.file, s.position, s.param, s.flags
                ));
            }
            if self.debug_cast.is_some() {
                eden_base::report(&format_args!(
                    "cast: agent {}: model sound file {} (radius {})",
                    s.agent_id, s.file, s.param
                ));
            }
            self.step_sounds.push((
                s.file,
                s.flags,
                s.position,
                s.param,
                NO_SCRIPT_VARS,
                // The instance places its sounds again every frame: the
                // record's position under the agent's root.
                Some(super::effects::SoundFollow::Agent {
                    agent: s.agent_id,
                    instance: s.instance,
                    local: s.local,
                }),
            ));
        }
        self.ghost_sounds();
        // The sound half first (the footstep sound, `eden_client::footstep_sound`):
        // it needs no ground (a land type of 0 reads as the terrain's 4).
        if let Some(sounds) = self.footstep_sounds.as_mut() {
            for step in self.world.footsteps() {
                let [wx, wy, _] = step.walker;
                // A wading agent's steps are the water's
                // (the footstep, `eden_client::wading`).
                let land = self
                    .wading
                    .footstep_land(step.agent_id, self.mission)
                    .or_else(|| inner.ground.as_ref().and_then(|g| g.land_type([wx, wy])))
                    .unwrap_or(0);
                // The class is the primary profession: a player's from its
                // appearance word, an NPC's unknown (0).
                let class = match self.kinds.get(&step.agent_id) {
                    Some(AgentKind::Player { appearance, .. }) => {
                        eden_client::footstep_sound::class_of_appearance(*appearance)
                    }
                    _ => 0,
                };
                // Eden's views have no ground plane on an agent yet: plane 0.
                let file = self.world.model(step.model).and_then(|model| {
                    sounds.step(model, u32::from(step.payload), class, land, false)
                });
                if let Some(file) = file {
                    self.step_sounds.push((
                        file,
                        eden_client::footstep_sound::PLAY_FLAGS,
                        step.walker,
                        0.0,
                        NO_SCRIPT_VARS,
                        None,
                    ));
                } else {
                    tracing::debug!(
                        agent = step.agent_id,
                        land,
                        "footstep: the model has no sound for this step"
                    );
                }
            }
        }
        let Some(ground) = inner.ground.as_ref() else {
            return;
        };
        for step in self.world.footsteps() {
            let kind = eden_client::footprints::FootprintKind(if step.payload != 0 {
                FOOTPRINT_KIND_PAYLOAD_1
            } else {
                FOOTPRINT_KIND_PAYLOAD_0
            });
            let [wx, wy, _] = step.walker;
            let style = self.prints.style(&self.world, step.model, step.payload);
            // Eden's views have no ground plane on an agent yet: plane 0.
            self.footprints.add(
                ground,
                ([wx, wy], 0),
                (step.foot, step.facing),
                (step.scale, kind, style),
            );
        }
        self.plant_footprints(ground);
    }

    /// The ghosts' placed sounds the frame's clocks crossed (the ghost's render
    /// → the model's animate → its new sounds): the cast
    /// effects', the auras', the projectiles' — a cast's sounds are its
    /// effect models'. Each is placed under the
    /// ghost's frame (its link frame, else its position and facing).
    pub(super) fn ghost_sounds(&mut self) {
        for &(id, from, to) in self.ghosts.sound_windows() {
            let Some(ghost) = self.ghosts.get(id) else {
                continue;
            };
            let kind = eden_client::agent_model::ModelKey::from(AgentKind::Npc {
                model_file_id: ghost.model_file_id,
            });
            let Some(model) = self.world.model_of(&kind) else {
                continue;
            };
            // The sequence's index in the model (the ghost holds a copy).
            let Some(sequence) = model
                .skeleton()
                .and_then(|s| (0..s.sequence_count()).find(|&i| s.sequence(i) == ghost.sequence()))
            else {
                continue;
            };
            let frame = ghost.link_frame();
            let root = Placement {
                position: ghost.position,
                facing: ghost.direction,
                scale: 1.0,
            }
            .root();
            let place = |p: [f32; 3]| match frame {
                Some(rows) => rows.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]),
                None => root.transform_point(p),
            };
            for (file, local, param) in model.placed_sounds(sequence, from, to) {
                if self.debug_cast.is_some() {
                    eden_base::report(&format_args!(
                        "cast: ghost model {}: placed sound file {file} (radius {param})",
                        ghost.model_file_id
                    ));
                }
                self.step_sounds.push((
                    file,
                    eden_client::agent_model::MODEL_SOUND_FLAGS,
                    place(local),
                    param,
                    NO_SCRIPT_VARS,
                    None,
                ));
            }
        }
    }

    /// `EDEN_FOOTPRINT_PLANT=x,y` (a headless repro): once, a
    /// grid of prints east of map point `(x, y)`: one column per agent model
    /// (0..`PLANT_MODELS`, each in its own style), `PLANT_ROWS` prints down
    /// it, both feet in turn. Eden's
    /// own; the client has no such switch.
    pub(super) fn plant_footprints(
        &mut self,
        ground: &dyn eden_client::footprints::FootprintGround,
    ) {
        const PLANT_MODELS: usize = 32;
        const PLANT_ROWS: u8 = 4;
        const PLANT_STEP: f32 = 24.0;
        static PLANTED: std::sync::Once = std::sync::Once::new();
        static PLANT: std::sync::OnceLock<Option<[f32; 2]>> = std::sync::OnceLock::new();
        let Some([x, y]) = *PLANT.get_or_init(|| {
            std::env::var(FOOTPRINT_PLANT_ENV).ok().and_then(|v| {
                let mut it = v.split(',').map(|s| s.trim().parse::<f32>().ok());
                Some([it.next()??, it.next()??])
            })
        }) else {
            return;
        };
        // After the client's layer is read (the frame's `footprints`), so the
        // generated styles exist.
        if PLANTED.is_completed() || self.prints.layers.is_empty() {
            return;
        }
        PLANTED.call_once(|| {});
        let mut column = 0.0_f32;
        for model in (0..PLANT_MODELS).filter(|&m| self.world.model(m).is_some()) {
            let mut row = 0.0_f32;
            for k in 0..PLANT_ROWS {
                let payload = k & 1;
                let at = [x + column * PLANT_STEP, y + row * PLANT_STEP];
                let z = ground.height(at).unwrap_or(0.0);
                let style = self.prints.style(&self.world, model, payload);
                let kind = eden_client::footprints::FootprintKind(if payload != 0 {
                    FOOTPRINT_KIND_PAYLOAD_1
                } else {
                    FOOTPRINT_KIND_PAYLOAD_0
                });
                let _landed = self.footprints.add(
                    ground,
                    (at, 0),
                    ([at[0], at[1], z], [0.0, 1.0]),
                    (1.0, kind, style),
                );
                row += 1.0;
            }
            column += 1.0;
        }
    }
}
