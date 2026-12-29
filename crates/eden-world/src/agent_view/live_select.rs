//! Selection: the target, taking control of a drawn agent, a gadget's state words, selecting a drawn agent.

use super::{AgentId, GameOrder, ItemOrder, Live, qol_guard};

impl Live {
    /// A manual selection of `agent`: a changed target queues `CtoS 193 {agent,
    /// 0}` for the link.
    pub(super) fn select_target(&mut self, agent: u32) {
        self.select_drawn(agent, agent);
    }

    /// `select`'s take-control half: a stood agent or the home player
    /// becomes the set's local player — the one name every view of "self"
    /// reads (the walk, the follow camera, the click's own position, the
    /// viewpoint fade, the name tags' and the compass's viewpoint). The
    /// demo scene's agents are not taken.
    pub(super) fn take_control_of(&mut self, drawn: u32) {
        let Some(set) = self.synthetic.as_mut() else {
            return;
        };
        let id = AgentId(drawn);
        if set.local_player() == Some(id) || set.is_demo(id) {
            return;
        }
        if set.set_controlled(id) {
            eden_base::report(&format_args!("dev menu: agent {drawn} is controlled"));
        }
    }

    /// Drawn gadget `agent`'s last `277` state word and
    /// its class word, this frame's ([`Live::gadgets`]); neither for any other
    /// agent.
    pub(super) fn gadget_state(&self, agent: u32) -> eden_client::qol::select_guard::GadgetWords {
        self.gadgets
            .iter()
            .find(|&&(id, _)| id == agent)
            .map_or_default(|&(_, words)| words)
    }

    /// [`Live::select_target`] of the drawn agent `drawn`, whose session id
    /// is `wire` (the one `CtoS 193` carries).
    pub(super) fn select_drawn(&mut self, drawn: u32, wire: u32) {
        // Every `CtoS 193` passes here; an agent the client
        // could not select (`select_guard`) is never sent, nor selected.
        if !qol_guard::may_select(
            self.looks.get(&drawn),
            self.session.is_some(),
            self.gadget_state(drawn),
            self.pickups.refuses(drawn),
        ) {
            if self.refused.insert(drawn) {
                tracing::warn!(agent = wire, "target: refused, the client cannot select it");
            }
            return;
        }
        if self.selection.select(drawn) {
            tracing::info!(agent = wire, "target: CtoS 193 queued");
            self.orders.push(ItemOrder::Game(GameOrder::AgentSelection {
                active: wire,
                secondary: 0,
            }));
        }
    }
}
