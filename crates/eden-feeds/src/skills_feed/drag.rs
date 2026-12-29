//! The drag of a skill between the list, the bars and the world.

use eden_client::skillbar::SkillId;
use eden_client::skillbar::edit::{
    DragSkill, FROM_SKILL_LIST, SlotDrop, drop_accepts, drop_on_slot, drop_on_world, swap_hot_keys,
};
use eden_client::skills_window::SLOTS;
use eden_client::world::AgentId;
use eden_ui::game::Tree;
use eden_ui::game::inventory::drag_cursor;

use super::{Carry, MOCK_AGENT, SkillsHost};
use crate::world_request::WorldRequest;

impl SkillsHost {
    /// The carry dropped on slot `slot` of the window's bar: refused (`false`)
    /// for the skill the slot already holds, or a list skill outside an
    /// outpost; a list skill is placed (`CtoS 0x5C`), a slot's swaps (`0x5E` /
    /// `0x5F`, no map gate). Both sent ([`Self::take_requests`]).
    pub(super) fn drop_carry(&mut self, c: Carry, slot: u8) -> bool {
        let agent = self.shown.unwrap_or(MOCK_AGENT);
        if !self.accepts(c, slot) {
            return false;
        }
        let drag = DragSkill {
            skill: c.skill,
            agent: AgentId(agent),
            hot_key_index: c.from,
        };
        match drop_on_slot(&self.state, slot, drag) {
            SlotDrop::Acquire(skill) => {
                let table = self.data.clone().unwrap_or_default();
                let player = self.posse.first().copied().unwrap_or(MOCK_AGENT);
                let share = eden_client::skills_window::bar_shares_elites(
                    self.mission_shares_elites,
                    agent,
                    player,
                );
                let orders = self.sheet_for(agent).place(&table, slot, skill, share);
                if orders.is_empty() {
                    // The client's silent `copies == 0` return; logged so the
                    // skill is named.
                    tracing::info!(
                        skill = skill.0,
                        slot,
                        "skills window: list drop refused (not learned)"
                    );
                }
                for cmd in orders {
                    self.send(cmd);
                }
            }
            SlotDrop::Swap { from, to } => {
                let mut events = Vec::new();
                if let Some(cmd) =
                    swap_hot_keys(&mut self.state, AgentId(agent), from, to, &mut events)
                {
                    tracing::info!(?cmd, "skills window: bar swap sent");
                    eden_base::report::ui_demo_report(&format_args!("skills window: {cmd:?} sent"));
                    self.orders.push(WorldRequest::Skill(cmd));
                }
                let bar = &mut self.sheet_for(agent).bar;
                if usize::from(from.max(to)) < SLOTS {
                    bar.swap(usize::from(from), usize::from(to));
                }
            }
            SlotDrop::Nothing => {}
        }
        self.dirty = true;
        true
    }

    /// Whether slot `slot` accepts the drop, as a slot of the shown agent's bar
    /// (the window's, or the HUD's when it is the same agent's): a skill it
    /// does not already hold, a list skill only in an outpost.
    fn accepts(&mut self, c: Carry, slot: u8) -> bool {
        let agent = self.shown.unwrap_or(MOCK_AGENT);
        let map = self.map();
        let target = self
            .sheet_for(agent)
            .bar
            .get(usize::from(slot))
            .copied()
            .unwrap_or(SkillId::NONE);
        let drag = DragSkill {
            skill: c.skill,
            agent: AgentId(agent),
            hot_key_index: c.from,
        };
        drop_accepts(AgentId(agent), target, drag, map)
    }

    /// Esc: drops the carried skill. `true` when there was one.
    pub fn cancel_carry(&mut self) -> bool {
        self.carry.take().is_some()
    }

    /// Whether a skill is carried.
    pub fn carrying(&self) -> bool {
        self.carry.is_some()
    }

    /// The carry dropped on the world: in an outpost a slot's skill leaves the
    /// bar (`CtoS 92 {agent, hotKey, 0, 0}`, sent); a list skill, or outside an
    /// outpost, nothing. The carry ends either way.
    pub fn drop_on_world(&mut self) {
        if let Some(c) = self.carry.take() {
            self.drop_carry_on_world(c);
        }
    }

    /// [`Self::drop_on_world`] for the carry `c`, already taken.
    fn drop_carry_on_world(&mut self, c: Carry) {
        let agent = self.shown.unwrap_or(MOCK_AGENT);
        let drag = DragSkill {
            skill: c.skill,
            agent: AgentId(agent),
            hot_key_index: c.from,
        };
        let mut events = Vec::new();
        let map = self.map();
        if let Some(cmd) = drop_on_world(&mut self.state, map, drag, &mut events) {
            tracing::info!(?cmd, "skills window: slot cleared (CtoS 92) sent");
            eden_base::report::ui_demo_report(&format_args!("skills window: {cmd:?} sent"));
            self.orders.push(WorldRequest::Skill(cmd));
            if let Some(s) = self.sheet_for(agent).bar.get_mut(usize::from(c.from)) {
                *s = SkillId::NONE;
            }
            self.dirty = true;
        }
    }

    /// Where the drag is: the pointer, and once the button is up the place it
    /// was let go (a finger's pointer is gone by then); `None` for a press
    /// that was taken back, which drops nothing.
    pub fn drag_point(&self, tree: &Tree) -> Option<[f32; 2]> {
        let ended = self.carry.is_some_and(|c| c.held) && !tree.has_capture();
        if ended {
            tree.released()
        } else {
            tree.pointer()
        }
    }

    /// The drag this frame (module docs): released → the drop; held → the
    /// drop highlight and the source slot's cursor. The HUD slot to
    /// highlight.
    pub(super) fn drag_frame(&mut self, tree: &mut Tree, hud: Option<(u32, u8)>) -> Option<u8> {
        let shown = self.shown.unwrap_or(MOCK_AGENT);
        let point = self.drag_point(tree);
        let (window_slot, source) = {
            let w = self.window.as_ref()?;
            let source = self
                .carry
                .filter(|c| c.from < FROM_SKILL_LIST)
                .and_then(|c| w.bar.slots.get(usize::from(c.from)).copied());
            (point.and_then(|p| w.slot_at(tree, p)), source)
        };
        // A drop on the HUD bar: the shown agent's own bar only.
        let hud_slot = hud.filter(|&(agent, _)| agent == shown).map(|(_, s)| s);
        let down = tree.has_capture();
        let mut highlight = (None, None);
        match self.carry {
            Some(c) if c.held && !down => {
                self.carry = None;
                // Where each release landed, for a drag that did not take.
                eden_base::report::ui_demo_report(&format_args!(
                    "skills window: drag of skill {} released at {:?}: window slot {:?}, \
                     HUD {:?}",
                    c.skill.0, point, window_slot, hud
                ));
                if let Some(slot) = window_slot.or(hud_slot) {
                    let _ = self.drop_carry(c, slot);
                } else if hud.is_none() && point.is_some() {
                    // A skill dragged out of the skill window's bar is removed:
                    // only drag-target frames count, so a window, a name tag or
                    // a widget under the pointer leaves the world as the
                    // target. Another agent's bar is a target that refuses (no
                    // removal). Assumed: Eden's skill drag targets are the two
                    // bars' slots.
                    self.drop_carry_on_world(c);
                }
            }
            Some(c) if c.held => {
                if let Some(slot) = window_slot.filter(|&s| self.accepts(c, s)) {
                    highlight.0 = Some(slot);
                } else if let Some(slot) = hud_slot.filter(|&s| self.accepts(c, s)) {
                    highlight.1 = Some(slot);
                }
            }
            // The shot's carry: any press ends it.
            Some(c) if !c.held && down => self.carry = None,
            _ => {}
        }
        // A slot drag's cursor is an item drag's.
        if let Some(frame) = source {
            let accepted = highlight != (None, None);
            let cursor = self.carry.map(|_| drag_cursor(accepted));
            tree.set_cursor(frame, cursor);
        }
        if let Some(w) = self.window.as_mut() {
            w.bar.set_drop_target(tree, highlight.0);
        }
        highlight.1
    }
}
