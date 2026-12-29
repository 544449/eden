//! GWToolbox's
//! `/useskill` loop in the world (`eden_client::qol::use_skill`). It starts
//! only on the player's typed `/useskill <slot>` (`chat_cmds`), and each
//! frame casts that bar slot when GWToolbox would, through the bar's own
//! cast (`SkillHost::use_skill_cast` → the skill-use order, the client's
//! `CtoS`, as a `UseSkill1..8` key), at the current target; each cast is
//! logged. It stops on `/useskill stop|off|0`, the same slot again, leaving
//! the explorable area (a map change), observing, or a slot it must not
//! cast.
//!
//! Inputs: the instance type is the name context's mission map; "observing"
//! is the HUD's observer mode; `IsMapReady`'s window-active test is the
//! typed line itself (a line is typed only into the focused window).
//!
//! Eden-original glue; the rules are `eden_client::qol::use_skill`'s.

use std::time::Instant;

use eden_client::agent_text::filter::MissionMap;
use eden_client::qol::use_skill::{Facts, UseSkill, UseSkillArg};
use eden_ui::game::Tree;

use super::WorldUi;

/// The loop and its clock.
#[derive(Debug)]
pub(super) struct UseSkillHost {
    state: UseSkill,
    epoch: Instant,
}

#[cfg(test)]
impl UseSkillHost {
    /// The running slot, 1..=8; 0 = off.
    pub(super) const fn slot(&self) -> u32 {
        self.state.slot()
    }
}

impl Default for UseSkillHost {
    fn default() -> Self {
        Self {
            state: UseSkill::default(),
            epoch: Instant::now(),
        }
    }
}

impl WorldUi {
    /// `IsMapReady` (`ChatCommands.cpp` 125–128): a map is loaded (not
    /// loading) and the player is not observing.
    pub(super) fn use_skill_map_ready(&self) -> bool {
        matches!(
            self.name_context.map,
            Some(MissionMap::Outpost | MissionMap::Explorable)
        ) && !self.observer()
    }

    /// `CmdUseSkill` past `IsMapReady` and its syntax check.
    pub(super) fn use_skill_command(&mut self, arg: UseSkillArg) {
        self.use_skill.state.command(arg);
        tracing::info!(
            slot = self.use_skill.state.slot(),
            "/useskill: loop set (0 = off)"
        );
    }

    /// Each frame: `SkillToUse::Update`, and its cast sent.
    pub(super) fn use_skill_frame(&mut self, tree: &mut Tree) {
        // The loop pauses while a cinematic plays (the client
        // sends no order then; the loop resumes after).
        if self.cinematic_playing() {
            return;
        }
        let slot = self.use_skill.state.slot();
        let Some(hot_key) = slot.checked_sub(1).and_then(|s| u8::try_from(s).ok()) else {
            return;
        };
        let facts = Facts {
            explorable: self.name_context.map == Some(MissionMap::Explorable),
            observing: self.observer(),
            bar: self.skill_host.use_skill_slot(hot_key),
        };
        let now = self.use_skill.epoch.elapsed().as_secs_f64();
        let Some(cast) = self.use_skill.state.update(now, &facts) else {
            if self.use_skill.state.slot() == 0 {
                tracing::info!(slot, "/useskill: stopped");
            }
            return;
        };
        if let Some(command) = self.skill_host.use_skill_cast(tree, cast, self.selected) {
            tracing::info!(
                slot,
                target = ?self.selected,
                "/useskill: slot cast (the skill-use order)"
            );
            self.push_skill(command);
        }
    }
}
