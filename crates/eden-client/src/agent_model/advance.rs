//! The per-agent step of a frame: animation, sounds, footsteps, cloth and
//! particles, then the linked items and the effects on a model's vertices.

use super::{
    AMBIENT_SOUND_FLAGS, AgentModel, AgentScene, BTreeMap, FOOT_POINT_0, FOOT_POINT_1, Footstep,
    Held, MODEL_SOUND_FLAGS, ModelSound, Mutex, PoisonError, advance_cloths, advance_cloths_at,
    advance_emitters_at, advance_lightnings, agent_pose, carry_clouds, clouds, drawn_pose,
    emitter_vertices, ghost, link, placed_points, placed_pose, workers,
};

impl AgentScene {
    /// Advances every agent's animation by `dt` seconds: its movement or
    /// turn state through the priority gate, or the stationary arm standing
    /// (`AgentAnimator::select`), each change cross-faded.
    pub fn advance(&mut self, dt: f32) {
        self.advance_on(dt, None);
    }

    /// [`Self::advance`] with its per-agent stages on `workers`
    /// ([`workers::map_on`]; `None`: this thread): each stage touches only
    /// its own agent and the results are merged in id order, so the output
    /// is the same on any thread count.
    #[allow(
        clippy::too_many_lines,
        reason = "the client's per-agent advance, step by step: animation, links, clouds"
    )]
    pub fn advance_on(&mut self, dt: f32, workers: Option<&dyn workers::AgentWorkers>) {
        self.steps.clear();
        self.sounds.clear();
        // This frame's shared samples, handed to every agent.
        let frame = Some(self.sample_ids.frame(&self.models));
        for (_, held) in self.agents.iter_mut() {
            held.placed_pose.1.clone_from(&frame);
        }
        let (models, wind) = (&self.models, self.wind);
        let advance_one = |agent_id: u32, held: &mut Held| -> (Vec<ModelSound>, Vec<Footstep>) {
            let mut sounds = Vec::new();
            let mut steps = Vec::new();
            let Some((_, Some(model))) = models.get(held.model) else {
                return (sounds, steps);
            };
            // A linked item follows its agent ([`Self::advance_links`]).
            if held.link.is_some() {
                return (sounds, steps);
            }
            // A placed ghost's emitters ride its frame at its own tick
            // (else a projectile's trail falls off the flight).
            if let Some((frame, tick)) = held.placed {
                let root = eden_assets::model::PoseMatrix { rows: frame };
                // A projectile's particles live in their clouds' spaces
                // (`advance_emitters_at`): a world-slot cloud trails. An
                // effect following an agent too
                // (`keeps_cloud_spaces`).
                if !held.placed_carries {
                    held.cloud_root = None;
                }
                advance_cloths_at(model, &mut held.cloths, (tick, root), (dt, wind));
                // One on an agent's model steps after the agents posed
                // ([`Self::advance_vertex_children`]).
                if held.vertex_parent.is_none()
                    || !clouds::CloudSims::uses_model_vertices(model.clouds())
                {
                    // The model's world transform put its frame in slot 0.
                    let zero = Some(&frame);
                    advance_emitters_at(model, held, (tick, root, zero), (dt, None));
                }
                return (sounds, steps);
            }
            // The model's ambient sounds start once, looping, with the model
            // instance, culled or not (no clock plays them).
            if !held.ambient_started {
                held.ambient_started = true;
                let started = (agent_id, held.instance, held.placement.root());
                let ambient = model.ambient_sounds();
                push_sounds(&mut sounds, started, ambient, AMBIENT_SOUND_FLAGS);
            }
            // A culled gadget is not animated at all, so its clip, cloth and
            // particles hold.
            if held.gadget.is_some() && held.culled {
                return (sounds, steps);
            }
            // A gadget plays its state's clip, not a character's states.
            if let Some(clock) = held.gadget.as_mut() {
                clock.advance(
                    i32::try_from(eden_particles::clock::seconds_to_ticks(dt.max(0.0)))
                        .unwrap_or(i32::MAX),
                );
                let at = (clock.tick(), held.placement.root());
                advance_cloths_at(model, &mut held.cloths, at, (dt, wind));
                // Its clouds and lightning too, at
                // the clip's tick.
                let root = held.placement.root();
                let zero = root.rows;
                advance_emitters_at(model, held, (at.0, root, Some(&zero)), (dt, None));
                return (sounds, steps);
            }
            if let Some(skeleton) = model.skeleton() {
                held.animator
                    .select(model.animations_for(held.wield), &skeleton, held.state, dt);
                let started = (agent_id, held.instance, held.placement.root());
                for &(sequence, from, to) in held.animator.sound_windows() {
                    let placed = model.placed_sounds(sequence, from, to);
                    push_sounds(&mut sounds, started, placed, MODEL_SOUND_FLAGS);
                }
                if !held.animator.footsteps().is_empty() {
                    let points = placed_points(model, held);
                    let point = |id: u32| {
                        let at = skeleton.action_points().iter().position(|p| p.id == id)?;
                        let rows = points.get(at)?.rows;
                        Some([rows[0][3], rows[1][3], rows[2][3]])
                    };
                    for &payload in held.animator.footsteps() {
                        let id = if payload != 0 {
                            FOOT_POINT_1
                        } else {
                            FOOT_POINT_0
                        };
                        let walker = held.placement.position;
                        steps.push(Footstep {
                            agent_id,
                            model: held.model,
                            payload,
                            walker,
                            foot: point(id).unwrap_or(walker),
                            facing: held.placement.facing,
                            scale: held.placement.scale,
                        });
                    }
                }
            }
            // A culled agent animates its time alone: no cloth, emitter or
            // lightning animate; its particles hold.
            if held.culled {
                return (sounds, steps);
            }
            advance_cloths(model, held, (dt, wind));
            if !model.clouds().is_empty() || !model.lightnings().is_empty() {
                // Its particles live in each cloud's space
                // (`clouds::CloudFrames`), else in world space carried by
                // the placement's motion.
                let framed = placed_pose(model, held)
                    .and_then(|pose| model.cloud_frames_of(&pose, &held.placement.root().rows));
                if framed.is_some() {
                    held.cloud_root = None;
                } else {
                    carry_clouds(held, held.placement.root());
                }
                let points = placed_points(model, held);
                let tracks = model.vis_tracks();
                let vis = tracks.as_ref().map(|tracks| clouds::VisFrame {
                    tracks,
                    lists: model.cloud_vis(),
                    tick: model.vis_tick(&held.animator),
                });
                let posed = clouds::CloudSims::uses_model_vertices(model.clouds())
                    .then(|| agent_pose(model, held, None));
                let vertices = posed
                    .as_ref()
                    .map(|pose| emitter_vertices::PartVertices::new(model, &pose.palettes));
                let step = (dt, emitter_vertices::as_dyn(vertices.as_ref()));
                match framed {
                    Some(spaced) => {
                        held.clouds
                            .advance_framed(model.clouds(), vis, step, &spaced);
                    }
                    None => held.clouds.advance(model.clouds(), vis, step, &points),
                }
                advance_lightnings(model, held, dt, &points);
            }
            (sounds, steps)
        };
        let began = std::time::Instant::now();
        let agents: Vec<Mutex<(u32, &mut Held)>> = self
            .agents
            .iter_mut()
            .map(|(&id, held)| Mutex::new((id, held)))
            .collect();
        let outcomes = workers::map_on(workers, &agents, |slot| {
            let mut guard = slot.lock().unwrap_or_else(PoisonError::into_inner);
            let (agent_id, held) = &mut *guard;
            advance_one(*agent_id, held)
        });
        drop(agents);
        for (sounds, steps) in outcomes {
            self.sounds.extend(sounds);
            self.steps.extend(steps);
        }
        let linking = std::time::Instant::now();
        self.advance_links(dt, workers);
        self.advance_vertex_children(dt);
        // The agents' step and the links' (measured split).
        self.advance_split = [linking.saturating_duration_since(began), linking.elapsed()];
    }

    /// The last [`Self::advance_on`]'s split: the agents'
    /// step (on the workers), then the links and vertex children.
    #[must_use]
    pub const fn advance_split(&self) -> [std::time::Duration; 2] {
        self.advance_split
    }

    /// The placed effects linked to an agent whose clouds spawn on model
    /// vertices: every shape-2 emitter of the child emits from the parent's
    /// model — burning's flames rise off the burning agent's body. Stepped
    /// after the agents posed, on the parent's pose this frame.
    pub(super) fn advance_vertex_children(&mut self, dt: f32) {
        let children: Vec<(u32, u32)> = self
            .agents
            .iter()
            .filter_map(|(&id, held)| {
                let parent = held.vertex_parent?;
                held.placed?;
                let model = self.model(held.model)?;
                clouds::CloudSims::uses_model_vertices(model.clouds()).then_some((id, parent))
            })
            .collect();
        for (id, parent) in children {
            let posed = self.agents.get(&parent).and_then(|p| {
                let model = self.models.get(p.model)?.1.as_ref()?;
                Some((model, drawn_pose(model, p, None)))
            });
            let Some(held) = self.agents.get_mut(&id) else {
                continue;
            };
            let Some((_, Some(model))) = self.models.get(held.model) else {
                continue;
            };
            let Some((frame, tick)) = held.placed else {
                continue;
            };
            let root = eden_assets::model::PoseMatrix { rows: frame };
            let vertices = posed
                .as_ref()
                .map(|(model, pose)| emitter_vertices::PartVertices::new(model, &pose.palettes));
            let zero = Some(&frame);
            advance_emitters_at(
                model,
                held,
                (tick, root, zero),
                (dt, emitter_vertices::as_dyn(vertices.as_ref())),
            );
        }
    }

    /// The linked items' frame, after their agents advanced: each child's world
    /// frame ([`Self::child_link_frame`]), then its own animation: the time
    /// advance on the sequence its agent's hands it ([`link::LinkClock`]) and
    /// the cloth animate under that frame.
    pub(super) fn advance_links(&mut self, dt: f32, workers: Option<&dyn workers::AgentWorkers>) {
        type Linked = (
            u32,
            Option<ghost::LinkFrame>,
            Option<ghost::LinkFrame>,
            Option<u32>,
        );
        let entries: Vec<(u32, &Held)> = self
            .agents
            .iter()
            .filter(|(_, held)| held.link.is_some())
            .map(|(&id, held)| (id, held))
            .collect();
        let linked: Vec<Linked> = workers::map_on(workers, &entries, |&(id, held)| {
            let link = held.link.as_ref()?;
            let flags = self
                .model(held.model)
                .map_or(0, AgentModel::skeleton_class_flags);
            // The parent's point frame, evaluated once for both frames
            // (`child_link_frame` would pose the parent again).
            let at = link::LINK_POINTS
                .get(link.link)
                .and_then(|&point| self.point_frame(link.parent, point));
            let parent = self.agents.get(&link.parent);
            let frame = at
                .and_then(|at| self.scaled_link_frame(link.parent, at))
                .zip(parent)
                .map(|(rows, parent)| link::child_frame(flags, rows, &parent.placement));
            // Its slot 0 before its bones are posed: the point frame of the
            // parent's action point, unscaled, or the `0x40` / `0x80` frame.
            let zero = at
                .zip(parent)
                .map(|(at, parent)| link::child_frame(flags, at, &parent.placement));
            Some((id, frame, zero, self.sequence_id(link.parent)))
        })
        .into_iter()
        .flatten()
        .collect();
        let ticks =
            i32::try_from(eden_particles::clock::seconds_to_ticks(dt.max(0.0))).unwrap_or(i32::MAX);
        let (models, wind) = (&self.models, self.wind);
        let mut linked: BTreeMap<u32, Linked> =
            linked.into_iter().map(|entry| (entry.0, entry)).collect();
        let held: Vec<Mutex<(Linked, &mut Held)>> = self
            .agents
            .iter_mut()
            .filter_map(|(id, held)| Some(Mutex::new((linked.remove(id)?, held))))
            .collect();
        let sounds = workers::map_on(workers, &held, |slot| {
            let mut sounds = Vec::new();
            let mut guard = slot.lock().unwrap_or_else(PoisonError::into_inner);
            let ((agent_id, frame, zero, parent_sequence), held) = &mut *guard;
            let (agent_id, frame, zero, parent_sequence) =
                (*agent_id, *frame, *zero, *parent_sequence);
            let held: &mut Held = held;
            let Some((_, Some(model))) = models.get(held.model) else {
                return sounds;
            };
            let Some(link) = held.link.as_mut() else {
                return sounds;
            };
            link.frame = frame;
            // Linked under a culled agent: the child's clock, cloth and
            // emitters hold.
            if held.culled {
                return sounds;
            }
            let set = model.animations();
            let fallback = |id: u32| set.model_fallback(id);
            link.clock.advance(
                model.skeleton().as_ref(),
                (parent_sequence, &fallback),
                ticks,
            );
            let Some(frame) = frame else {
                return sounds;
            };
            let root = eden_assets::model::PoseMatrix { rows: frame };
            let tick = link.clock.tick();
            // Its own clip's placed sounds (a bow's release), as the body's
            // are played, at the item in the hand.
            let started = (agent_id, held.instance, root);
            for &(sequence, from, to) in link.clock.sound_windows() {
                let placed = model.placed_sounds(sequence, from, to);
                push_sounds(&mut sounds, started, placed, MODEL_SOUND_FLAGS);
            }
            advance_cloths_at(model, &mut held.cloths, (tick, root), (dt, wind));
            // Its emitters ride the same frame (the action points under the
            // link): the main loop skips a linked item.
            advance_emitters_at(model, held, (tick, root, zero.as_ref()), (dt, None));
            sounds
        });
        drop(held);
        self.sounds.extend(sounds.into_iter().flatten());
    }
}

/// The `placed` sound records `(file, local position, argument)` of one model
/// instance, `(agent id, instance number, root)`, as plays under `flags`.
fn push_sounds(
    into: &mut Vec<ModelSound>,
    (agent_id, instance, root): (u32, u32, eden_assets::model::PoseMatrix),
    placed: impl IntoIterator<Item = (u32, [f32; 3], f32)>,
    flags: u32,
) {
    into.extend(placed.into_iter().map(|(file, local, param)| ModelSound {
        agent_id,
        file,
        position: root.transform_point(local),
        local,
        instance,
        param,
        flags,
    }));
}
