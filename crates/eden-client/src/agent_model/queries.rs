//! What the view reads of a drawn agent: its model, clocks, sounds, footsteps
//! and particles.

use super::{
    AgentAnimator, AgentModel, AgentScene, CloudBox, Footstep, ModelSound, Placement, VisLatch,
    clouds, keeps_cloud_spaces, lightning,
};

impl AgentScene {
    /// How many agents are drawn.
    #[must_use]
    pub fn len(&self) -> usize {
        self.agents.len()
    }

    /// Whether no agent is drawn.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }

    /// The agents, by id, with their model index.
    pub fn agents(&self) -> impl Iterator<Item = (u32, usize)> + '_ {
        self.agents.iter().map(|(id, held)| (*id, held.model))
    }

    /// Model `index`, if it loaded.
    #[must_use]
    pub fn model(&self, index: usize) -> Option<&AgentModel> {
        self.models.get(index)?.1.as_ref()
    }

    /// Agent `id`'s model, if it is drawn and loaded.
    #[must_use]
    pub fn agent_model(&self, id: u32) -> Option<&AgentModel> {
        self.model(self.agents.get(&id)?.model)
    }

    /// Agent `id`'s animator.
    #[must_use]
    pub fn animator(&self, id: u32) -> Option<&AgentAnimator> {
        self.agents.get(&id).map(|held| &held.animator)
    }

    /// Agent `id`'s placement and model index.
    #[must_use]
    pub fn placement(&self, id: u32) -> Option<(Placement, usize)> {
        self.agents
            .get(&id)
            .map(|held| (held.placement, held.model))
    }

    /// Drawn agent `id`'s wield.
    #[must_use]
    pub fn wield_of(&self, id: u32) -> Option<u8> {
        self.agents.get(&id).map(|held| held.wield)
    }

    /// The sequence time agent `id`'s instance is posed at this frame: a
    /// placed ghost's own tick, a linked item's clock, a gadget's clip, else
    /// its animator's; `None` at rest. What its material's animated
    /// constants and texture channels read (the shader constants animate on
    /// the instance's own time).
    #[must_use]
    pub fn pose_tick(&self, id: u32) -> Option<i32> {
        let held = self.agents.get(&id)?;
        if let Some((_, tick)) = held.placed {
            return tick;
        }
        if let Some(link) = held.link.as_ref() {
            return link.clock.tick();
        }
        if let Some(clock) = held.gadget.as_ref() {
            return clock.tick();
        }
        held.animator.tick()
    }

    /// Agent `id`'s playing sequence id, `None` at rest.
    #[must_use]
    pub fn sequence_id(&self, id: u32) -> Option<u32> {
        let held = self.agents.get(&id)?;
        let index = held.animator.sequence()?;
        Some(self.model(held.model)?.skeleton()?.sequence(index)?.id())
    }

    /// Agent `id`'s playing sequence's length in seconds at the authored
    /// speed ([`AgentModel::sequence_seconds`]), `None` at rest.
    #[must_use]
    pub fn sequence_length(&self, id: u32) -> Option<f32> {
        let held = self.agents.get(&id)?;
        let index = held.animator.sequence()?;
        self.model(held.model)?.sequence_seconds(index)
    }

    /// Linked item `id`'s clock: its agent's sequence id last handed down and
    /// its own tick (`None`: the rest pose); `None` when it is not linked.
    #[must_use]
    pub fn link_clock(&self, id: u32) -> Option<(Option<u32>, Option<i32>)> {
        let link = self.agents.get(&id)?.link.as_ref()?;
        Some((link.clock.parent(), link.clock.tick()))
    }

    /// Agent `id`'s model and its visibility latch now
    /// ([`AgentModel::vis_latch`]) at its pose's time ([`Self::pose_tick`]:
    /// its clip, a gadget's or a linked item's clock; at rest, sequence 0's
    /// start); [`AgentModel::part_vis_hidden`] says which parts it hides.
    /// `None` for an unknown agent, a model still loading, or one whose
    /// tracks name no part. Allocates nothing.
    #[must_use]
    pub fn vis_latch(&self, id: u32) -> Option<(&AgentModel, VisLatch)> {
        let held = self.agents.get(&id)?;
        let Some((_, Some(model))) = self.models.get(held.model) else {
            return None;
        };
        let tick = self.pose_tick(id).unwrap_or_else(|| model.rest_vis_tick());
        Some((model, model.vis_latch(tick)?))
    }

    /// The footsteps the last [`AgentScene::advance`] fired, in agent order.
    #[must_use]
    pub fn footsteps(&self) -> &[Footstep] {
        &self.steps
    }

    /// The model sounds the last [`AgentScene::advance`] started, in agent
    /// order.
    #[must_use]
    pub fn model_sounds(&self) -> &[ModelSound] {
        &self.sounds
    }

    /// Agent `id`'s emitters on at the last step
    /// ([`clouds::CloudSims::emitting`]); empty when it is not drawn.
    #[must_use]
    pub fn emitters_on(&self, id: u32) -> &[bool] {
        self.agents
            .get(&id)
            .map_or(&[], |held| held.clouds.emitting())
    }

    /// Agent `id`'s particle sprites this frame, per non-empty cloud of its
    /// model ([`clouds::CloudSims::draws`]).
    #[must_use]
    pub fn cloud_draws(&self, id: u32) -> Vec<clouds::CloudDraw> {
        let Some(held) = self.agents.get(&id) else {
            return Vec::new();
        };
        let Some(model) = self.model(held.model) else {
            return Vec::new();
        };
        let mut draws = held.clouds.draws(model.clouds());
        if keeps_cloud_spaces(held.link.is_some(), held.placed.is_some()) {
            for draw in &mut draws {
                draw.emitters = held.clouds.left_behind(model.clouds(), draw.cloud);
            }
        }
        draws
    }

    /// Agent `id`'s live particle count and their box
    /// ([`clouds::CloudSims::bounds`]); `(0, None)` when it is not drawn.
    #[must_use]
    pub fn cloud_stats(&self, id: u32) -> (usize, Option<CloudBox>) {
        let Some(held) = self.agents.get(&id) else {
            return (0, None);
        };
        let bounds = self
            .model(held.model)
            .and_then(|m| held.clouds.bounds(m.clouds()));
        (held.clouds.particle_count(), bounds)
    }

    /// Agent `id`'s lightning ribbons this frame facing `eye`, per lightning
    /// of its model with bolts ([`lightning::LightningSim::triangles`]).
    #[must_use]
    pub fn bolt_draws(&self, id: u32, eye: [f32; 3]) -> Vec<(usize, Vec<lightning::BoltVertex>)> {
        let Some(held) = self.agents.get(&id) else {
            return Vec::new();
        };
        let Some(model) = self.model(held.model) else {
            return Vec::new();
        };
        model
            .lightnings()
            .iter()
            .zip(&held.lightnings.0)
            .enumerate()
            .map(|(index, (bolts, sim))| (index, sim.triangles(bolts, eye)))
            .filter(|(_, triangles)| !triangles.is_empty())
            .collect()
    }
}
