//! The roster's selections: a member or an invitation, and the manual target.

use super::{InviteEntry, MemberBar, PartyWindow, RowFrames};
use crate::game::{FrameId, Tree};

impl PartyWindow {
    /// `agent`'s bar was pressed, or became the manual
    /// target, in an outpost (instance type 0) it becomes the roster's
    /// selection, replacing the last. Elsewhere, or for an agent not in the
    /// roster, nothing.
    pub fn select_member(&mut self, tree: &mut Tree, agent: u32) {
        if !self.outpost {
            return;
        }
        let Some(&m) = self.members.iter().find(|(a, _)| *a == agent) else {
            return;
        };
        self.member_selected = Some(m);
        self.sent_selected = None;
        self.apply_selection(tree);
    }

    /// The invitation of `party` becomes the selection of its roster, if it
    /// has one: a sent one the roster's one selection, a received one the
    /// join panel's.
    pub(super) fn select_party(&mut self, party: u32) {
        if self.sent_parties.contains(&party) {
            self.sent_selected = Some(party);
            self.member_selected = None;
        } else if self.received_parties.contains(&party) {
            if self.received_selected != Some(party) {
                self.answered = false;
            }
            self.received_selected = Some(party);
        }
    }

    /// The party the manual target's player is in: an invitation from or to
    /// it is selected when the target changes ([`Self::set_selected`]) and
    /// when its row appears. Set before [`Self::update`] and
    /// [`Self::set_selected`].
    pub const fn set_target_party(&mut self, party: Option<u32>) {
        self.target_party = party;
    }

    /// Kick is shown while membership is unlocked, enabled when the selection
    /// can be kicked (a sent invitation: the leader's).
    pub(super) fn kick_enabled(&self) -> bool {
        if self.locked {
            return false;
        }
        if self.sent_selected.is_some() {
            return self.leader;
        }
        self.member_selected()
            .is_some_and(|m| m.can_kick(self.me, self.leader))
    }

    /// The rows draw the selections; Kick takes a selected sent invitation
    /// (the leader's), Accept / Decline a selected received one.
    pub(super) fn apply_selection(&self, tree: &mut Tree) {
        for (ids, selected) in [
            (&self.sent, self.sent_selected),
            (&self.received, self.received_selected),
        ] {
            for &id in ids {
                if let Some(e) = tree.control_mut::<InviteEntry>(id) {
                    let on = Some(e.party()) == selected;
                    e.set_selected(on);
                }
            }
        }
        let [kick, ..] = self.buttons;
        tree.set_enabled(kick, self.kick_enabled());
        let answer = self.leader && self.received_selected.is_some() && !self.answered;
        for &id in &self.answer {
            tree.set_enabled(id, answer);
        }
        self.draw_bar_selection(tree);
    }

    /// The manual target: each bar showing `agent` draws selected.
    /// In an outpost a target on a member selects it
    /// ([`Self::select_member`]) and the bars draw the member selection.
    pub fn set_selected(&mut self, tree: &mut Tree, agent: Option<u32>) {
        // Only a change of the target selects, not a re-projection.
        let changed = agent != self.target;
        self.target = agent;
        if let Some(a) = agent.filter(|_| changed) {
            self.select_member(tree, a);
            if let Some(p) = self.target_party {
                self.select_party(p);
                self.apply_selection(tree);
            }
        }
        self.draw_bar_selection(tree);
    }

    /// The Enter Mission button greyed (GWToolbox's
    /// `kDisableEnterMissionBtn`) or enabled again.
    pub fn set_mission_enabled(&self, tree: &mut Tree, on: bool) {
        tree.set_enabled(self.mission, on);
    }

    /// Each bar draws selected for the member selection's agent in an
    /// outpost, for the manual target elsewhere.
    pub(super) fn draw_bar_selection(&self, tree: &mut Tree) {
        let agent = if self.outpost {
            self.member_selected.map(|(a, _)| a)
        } else {
            self.target
        };
        let ids: Vec<FrameId> = self
            .rows
            .iter()
            .flat_map(RowFrames::bars)
            .chain(self.henchmen.iter().copied())
            .chain(self.sections.iter().flat_map(|s| s.bars.iter().copied()))
            .chain(
                self.minions
                    .iter()
                    .flatten()
                    .flat_map(|s| s.bars.iter().copied()),
            )
            .collect();
        for id in ids {
            if let Some(b) = tree.control_mut::<MemberBar>(id) {
                b.set_selected(agent);
            }
        }
    }
}
