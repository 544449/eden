//! The frame's rows taken in: agents spawn, change model and leave.

use super::{
    AgentAnimator, AgentFrame, AgentModel, AgentModelError, AgentScene, Held, ModelKey, PlacedSlot,
    SyncReport, cloth, clouds, death, emote_effects, lightning,
};

impl AgentScene {
    /// Takes this frame's agents: loads any new kind (once), spawns new ids,
    /// drops missing ones, and updates the placements and states.
    pub fn sync(
        &mut self,
        load: impl Fn(&ModelKey) -> Result<AgentModel, AgentModelError>,
        frames: &[AgentFrame],
    ) -> SyncReport {
        self.sync_ready(|key| Some(load(key)), frames)
    }

    /// [`AgentScene::sync`] with models that load elsewhere: `load` gives
    /// `None` for a kind still loading. Its agents wait, undrawn and not
    /// refused, until a later sync gets the model, as the client links no
    /// model before its preload is ready. A held agent whose kind (or cape)
    /// changed to one still loading keeps its old model until then.
    pub fn sync_ready(
        &mut self,
        mut load: impl FnMut(&ModelKey) -> Option<Result<AgentModel, AgentModelError>>,
        frames: &[AgentFrame],
    ) -> SyncReport {
        let mut report = SyncReport::default();
        let seen: eden_core::ids::IdSet = frames.iter().map(|f| f.agent_id).collect();
        self.agents.retain(|id, _| {
            let keep = seen.contains(id);
            if !keep {
                report.despawned.push(*id);
            }
            keep
        });
        self.class_overridden.retain(|id| seen.contains(id));
        for frame in frames {
            let key = frame.key();
            // A kind that changed under a held agent (a player dressed by its
            // equipment after its spawn, an NPC's `87` pieces, a cape shown
            // or hidden) is a new model: the agent goes and comes back drawn
            // as the new kind.
            let changed = self.agents.get(&frame.agent_id).is_some_and(|held| {
                self.models
                    .get(held.model)
                    .is_some_and(|(held_key, _)| *held_key != key)
            });
            let redrawn = changed && self.model_index(&mut load, &key).is_some();
            if redrawn {
                self.agents.remove(&frame.agent_id);
                report.despawned.push(frame.agent_id);
            }
            if let Some(held) = self.agents.get_mut(&frame.agent_id) {
                held.placement = frame.placement;
                held.state = frame.state;
                if held.wield != frame.wield {
                    held.wield = frame.wield;
                    held.animator.wield_changed();
                }
                continue;
            }
            let Some(model) = self.model_index(&mut load, &key) else {
                continue;
            };
            if self.models.get(model).is_none_or(|(_, m)| m.is_none()) {
                report.refused.push(frame.agent_id);
                continue;
            }
            let cloths = self.model(model).map_or_default(|m| {
                m.cloths()
                    .iter()
                    .map(|(_, r)| cloth::ClothSim::new(r))
                    .collect()
            });
            let clouds = clouds::CloudSims::new(
                self.model(model).map_or(&[], AgentModel::clouds),
                frame.agent_id,
            );
            let bolts = self
                .model(model)
                .map_or(&[][..], AgentModel::lightnings)
                .iter()
                .map(lightning::LightningSim::new)
                .collect();
            let lightnings = (
                bolts,
                eden_particles::MsvcRand::new(frame.agent_id.wrapping_add(1)),
            );
            let animator = self.spawn_animator(model, frame);
            self.instances = self.instances.wrapping_add(1);
            self.agents.insert(
                frame.agent_id,
                Held {
                    model,
                    animator,
                    placement: frame.placement,
                    state: frame.state,
                    wield: frame.wield,
                    cloths,
                    clouds,
                    lightnings,
                    link: None,
                    gadget: None,
                    placed: None,
                    cloud_root: None,
                    placed_carries: false,
                    vertex_parent: None,
                    emote_effects: emote_effects::EmoteEffects::default(),
                    placed_pose: PlacedSlot::default(),
                    culled: false,
                    ambient_started: false,
                    instance: self.instances,
                },
            );
            report.spawned.push((frame.agent_id, model));
        }
        report
    }

    /// A newly held agent's animator on model slot `model`.
    pub(super) fn spawn_animator(&mut self, model: usize, frame: &AgentFrame) -> AgentAnimator {
        let mut animator = AgentAnimator::new(frame.agent_id);
        // A dead agent's word came before its first frame: the fall
        // plays as the client's.
        let dead = self
            .statuses
            .get(&frame.agent_id)
            .is_some_and(|s| s & death::STATUS_DEAD != 0);
        if dead
            && let Some(model) = self.model(model)
            && let Some(skeleton) = model.skeleton()
        {
            animator.death(model.animations_for(frame.wield), &skeleton);
        }
        // `ClassOverride`'s state 15 on the new model.
        if self.class_overridden.remove(&frame.agent_id)
            && let Some(model) = self.model(model)
            && let Some(skeleton) = model.skeleton()
        {
            animator.class_override(model.animations_for(frame.wield), &skeleton);
        }
        animator
    }

    /// `key`'s model, once a sync loaded it (`None`: never asked, still
    /// loading, or refused).
    #[must_use]
    pub fn model_of(&self, key: &ModelKey) -> Option<&AgentModel> {
        self.models
            .iter()
            .find(|(held, _)| held == key)
            .and_then(|(_, model)| model.as_ref())
    }

    /// `key`'s model slot, loading it once; `None` while `load` says it is
    /// still loading.
    pub(super) fn model_index(
        &mut self,
        load: &mut impl FnMut(&ModelKey) -> Option<Result<AgentModel, AgentModelError>>,
        key: &ModelKey,
    ) -> Option<usize> {
        if let Some(at) = self.models.iter().position(|(k, _)| k == key) {
            return Some(at);
        }
        let model = match load(key)? {
            Ok(model) => Some(model),
            Err(error) => {
                tracing::warn!(kind = ?key.kind, %error, "agent model refused");
                None
            }
        };
        self.models.push((key.clone(), model));
        Some(self.models.len().saturating_sub(1))
    }
}
