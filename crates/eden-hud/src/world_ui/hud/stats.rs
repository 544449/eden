//! The player's own health and energy bars (`eden_ui::game::stat_globe`):
//! bound to the controlled agent (`409`), re-read from the party feed's records
//! every frame.
//!
//! A press ([`WorldUi::stat_press`]): with the alert held, a chat alert (needs
//! the agent's status record; dead → `CtoS 35 {0, agent}`, else a health bar
//! `{5, agent}` and an energy bar `{1, agent}`), then the agent is selected as
//! a world click on it would (`CtoS 193` when it changes, `CtoS 68 {my
//! player}` for my own agent). Real sends.
//!
//! Eden-original glue; the rules are the module docs' above and
//! `eden_ui::game::stat_globe`'s.

use eden_client::agent_stats::AgentStats;
use eden_ui::game::Notify;
use eden_ui::game::Tree;
use eden_ui::game::stat_globe::{Stat, StatView, StatWindow};

use super::super::WorldUi;

/// The simple alerts the chat alert send carries.
mod simple_alert {
    /// The agent is dead.
    pub(super) const DEAD: u8 = 0;
    /// Energy.
    pub(super) const ENERGY: u8 = 1;
    /// Health.
    pub(super) const HEALTH: u8 = 5;
}

/// The two bars.
#[derive(Debug, Default)]
pub(crate) struct StatHost {
    health: Option<StatWindow>,
    energy: Option<StatWindow>,
}

impl StatHost {
    /// One frame: open (or close) the bars for `controlled` and show its
    /// records.
    pub(crate) fn frame(&mut self, tree: &mut Tree, controlled: Option<u32>, stats: &AgentStats) {
        let Some(agent) = controlled else {
            for w in [self.health.take(), self.energy.take()]
                .into_iter()
                .flatten()
            {
                w.close(tree);
            }
            return;
        };
        let record = stats.get(agent);
        let dead = record.is_some_and(|h| h.status & eden_client::agent_stats::STATUS_DEAD != 0);
        let health = StatView::health(record);
        let energy = StatView::energy(record.is_some(), stats.energy(agent), dead);
        for (slot, stat, view) in [
            (&mut self.health, Stat::Health, health),
            (&mut self.energy, Stat::Energy, energy),
        ] {
            let w = slot.get_or_insert_with(|| StatWindow::open(tree, stat));
            w.sync(tree, Some(agent), view);
        }
    }

    /// The bar and agent when `n` is a bar's press.
    pub(crate) fn pressed(&self, tree: &mut Tree, n: Notify) -> Option<(Stat, u32)> {
        [self.health.as_ref(), self.energy.as_ref()]
            .into_iter()
            .flatten()
            .find_map(|w| w.pressed(tree, n))
    }
}

impl WorldUi {
    /// A stat bar's press (module docs): the alert, then the selection.
    pub fn stat_press(&mut self, stat: Stat, agent: u32) {
        use eden_client::game_order::GameOrder;
        let stats = self.party_host.stats();
        if self.alert_held()
            && let Some(record) = stats.get(agent)
        {
            let alert = if record.status & eden_client::agent_stats::STATUS_DEAD != 0 {
                simple_alert::DEAD
            } else {
                match stat {
                    Stat::Health => simple_alert::HEALTH,
                    Stat::Energy => simple_alert::ENERGY,
                }
            };
            tracing::info!(alert, agent, "stat bar alert (CtoS 35) sent");
            self.requests
                .push(super::super::WorldRequest::game(GameOrder::AlertSimple {
                    alert,
                    agent,
                }));
        }
        self.select_agent(agent);
    }
}
