//! Lazy chest looting (`eden_client::qol::lazy_chest`): "target nearest
//! item" with the switch on: the selector's pick goes through
//! `lazy_chest::retarget` (local selection only).
//!
//! Source: GWToolbox++ `GameSettings.cpp` (`origin/dev` `090f4ef59`).

use eden_client::qol::QolPrefs;
use eden_client::qol::lazy_chest::{self, Agent as ChestAgent, Kind as ChestKind};
use eden_client::target_cycle::action as target_action;
use eden_client::world::AgentKind;

use super::super::WorldUi;

impl WorldUi {
    /// A targeting action's pick `agent`: with lazy chest looting on
    /// and "target nearest item", `OnChangeTarget`'s override, else `agent`.
    pub(in crate::world_ui) fn qol_lazy_chest(&self, action: u16, agent: u32) -> u32 {
        if action != target_action::NEAREST_ITEM
            || !QolPrefs::from_prefs(self.options.prefs()).lazy_chest_looting
        {
            return agent;
        }
        let Some(me) = self.party_host.controlled() else {
            return agent;
        };
        let Some(me_at) = self.targeting.position(me) else {
            return agent;
        };
        let agents: Vec<ChestAgent> = self
            .name_context
            .identities
            .iter()
            .filter_map(|(&id, identity)| {
                let kind = match identity.kind {
                    AgentKind::Item => ChestKind::Item {
                        owner: self
                            .inventory_host
                            .reservation_owner(identity.model_id)
                            .map_or(0, u32::from),
                        flags: self
                            .inventory_host
                            .item(identity.model_id)
                            .map(|i| i.data.flags),
                    },
                    AgentKind::Gadget(_) => ChestKind::Gadget,
                    _ => ChestKind::Other,
                };
                Some(ChestAgent {
                    id,
                    position: self.targeting.position(id)?,
                    kind,
                })
            })
            .collect();
        let picked = lazy_chest::retarget(agent, me, me_at, &agents);
        if let Some(p) = picked {
            tracing::debug!(from = agent, to = p, "lazy chest looting: target changed");
        }
        picked.unwrap_or(agent)
    }
}

#[cfg(test)]
mod tests;
