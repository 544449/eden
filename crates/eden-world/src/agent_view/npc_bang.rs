//! The quest NPC's "!" (`eden_client::npc_bang`)
//! and the caster's warmup effects for every
//! warmup (`agent_model::cast::caster_effects`), on the agent view.
//!
//! - `CastView::Bang` sets the agent's wanted bang; each frame the links
//!   follow it ([`npc_bang::Bangs::changes`]): a changed or cleared bang's
//!   ghost goes, a wanted one is made as the client links it: the class-flag
//!   file ([`npc_bang::file`]), looping its sequence 0, following model point
//!   [`LINK_POINT`] (the agent's placement when its model has none), as an
//!   aura's ghost follows ([`Live::aura`]'s divergences: no link scale, removed
//!   at once).
//! - A corpse gets no bang.
//! - **Eden's** (the client is assumed to link at the notify): here a bang
//!   whose model is still loading, or whose agent is not drawn yet, is linked
//!   on the first frame both are there, and an agent no longer drawn loses its
//!   ghost until it is drawn again (the wanted bang stays until `0x0C`).

use std::collections::BTreeMap;

use eden_client::agent_model::cast::{caster_effects, chants_visibly};
use eden_client::agent_model::ghost::{DURATION_FOREVER, GhostId};
use eden_client::npc_bang::{self, Bangs, LINK_POINT};
use eden_client::world::AgentId;

use super::effects::EffectLoad;
use super::{Inner, Live};

/// The bangs the agent view holds between frames.
#[derive(Debug, Default)]
pub(super) struct NpcBangs {
    /// Each agent's bang, as the notifies left it.
    wanted: Bangs,
    /// Each agent's linked bang and its ghost.
    held: BTreeMap<u32, (u32, GhostId)>,
}

impl NpcBangs {
    /// The agents whose status carries the bang's quest bit (`Bangs::status`),
    /// for the name tags' pick-type test.
    pub(super) fn quest_agents(&self) -> std::collections::BTreeSet<u32> {
        self.wanted
            .iter()
            .map(|(agent, _)| agent)
            .filter(|&agent| self.wanted.status(agent) != 0)
            .collect()
    }
}

impl Live {
    /// `CastView::Bang`: `agent`'s bang is `bang`, or none.
    pub(super) fn bang(&mut self, agent: u32, bang: Option<u32>) {
        match bang {
            Some(bang) => self.npc_bangs.wanted.available(agent, bang),
            None => self.npc_bangs.wanted.unavailable(agent),
        }
    }

    /// The frame's bang links: an undrawn agent's go, then the links follow
    /// the wanted bangs.
    pub(super) fn bang_frame(&mut self, inner: &Inner) {
        let world = &self.world;
        let undrawn: Vec<u32> = self
            .npc_bangs
            .held
            .keys()
            .copied()
            .filter(|&agent| world.placement(agent).is_none())
            .collect();
        for agent in undrawn {
            self.drop_bang(agent);
        }
        let held: BTreeMap<u32, u32> = self
            .npc_bangs
            .held
            .iter()
            .map(|(&agent, &(bang, _))| (agent, bang))
            .collect();
        let changes = self.npc_bangs.wanted.changes(&held);
        for agent in changes.drop {
            self.drop_bang(agent);
        }
        for (agent, bang) in changes.make {
            self.link_bang(inner, agent, bang);
        }
    }

    fn drop_bang(&mut self, agent: u32) {
        if let Some((_, id)) = self.npc_bangs.held.remove(&agent) {
            self.ghosts.destroy(id);
        }
    }

    /// Links the bang, once the agent is drawn and the model is back.
    fn link_bang(&mut self, inner: &Inner, agent: u32, bang: u32) {
        use eden_client::char_bar::TYPE_DEAD;
        if self
            .looks
            .get(&agent)
            .is_some_and(|look| look.type_bits & TYPE_DEAD != 0)
        {
            return;
        }
        let (_, class_flags) = self.model_and_class_flags(agent);
        let Some(file) = npc_bang::file(bang, class_flags) else {
            return;
        };
        let EffectLoad::Done(Some(model)) = self.effect_model(inner, file) else {
            return;
        };
        let Some(position) = self
            .world
            .point(agent, LINK_POINT)
            .or_else(|| self.world.placement(agent).map(|(p, _)| p.position))
        else {
            return;
        };
        let id = self.ghosts.create(
            file,
            position,
            DURATION_FOREVER,
            model.sequence.as_ref(),
            model.length,
        );
        self.ghosts.set_follow(id, agent, Some(LINK_POINT));
        self.npc_bangs.held.insert(agent, (bang, id));
        tracing::debug!(agent, bang, file, "npc bang linked");
    }

    /// `agent`'s tagged model id and its class's flags (`86`'s); `(0, 0)`
    /// offline or for an agent the session does not know.
    fn model_and_class_flags(&self, agent: u32) -> (u32, u32) {
        let Some(session) = self.session.as_ref() else {
            return (0, 0);
        };
        let Some((model_id, _, _)) = session
            .with_world(|world| world.identity(AgentId(agent)))
            .flatten()
        else {
            return (0, 0);
        };
        (model_id, session.class_flags(model_id))
    }

    /// A warmup's effects on its caster: the chant's, the skill's cast effect,
    /// the attack's.
    pub(super) fn warmup_effects(
        &mut self,
        inner: &Inner,
        agent: u32,
        cast_effect: u32,
        kind: u32,
        duration: f32,
    ) {
        let (model_id, class_flags) = self.model_and_class_flags(agent);
        let chanter = chants_visibly(model_id, class_flags);
        for effect in caster_effects(cast_effect, kind, duration, chanter) {
            self.cast_effect(inner, agent, effect);
        }
    }
}
