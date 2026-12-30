//! The skill GWToolbox's Skill Range Rings draw
//! (GWCA `GetHoveredSkill`: the skill of the tip showing), for
//! `eden_maps::maps_hud`'s rings on the ground.

use eden_ui::game::Tree;

use crate::world_ui::WorldUi;

impl WorldUi {
    /// The record of the skill whose tip shows: a Skills window entry or
    /// slot, the HUD bar's slot (with its tips on), a capture or tome row, a
    /// Skill List row (`paint_over`'s tip sources); `None` without one or
    /// without the exe's table.
    pub fn ring_skill(&self, tree: &Tree) -> Option<eden_client::skill::SkillRecord> {
        let no_tips = self
            .options
            .prefs()
            .flag(eden_client::options::flag::NO_SKILLBAR_TIPS);
        let row =
            |s: Option<(eden_client::skill::SkillId, eden_ui::game::FrameId)>| s.map(|(s, _)| s.0);
        let id = self
            .skills
            .hovered(tree)
            .map(|s| s.0)
            .or_else(|| {
                self.skill_host
                    .hovered_tip(tree, no_tips)
                    .map(|(s, _, _)| s.0)
            })
            .or_else(|| row(self.hud.skill_capture.hovered_skill(tree)))
            .or_else(|| row(self.hud.skill_tome.hovered_skill(tree)))
            .or_else(|| row(self.hud.vendor.hovered_trainer_skill(tree)))
            .or_else(|| self.hud.dev_tools.skill_list_tip().map(|(s, _)| s.0))?;
        eden_feeds::skill_feed::exe_table()?
            .get(eden_client::skill::SkillId(id))
            .copied()
    }
}
