//! Shot pages for GWToolbox windows that open by their Options switch and
//! had none: Skill Stats, Skill List, Door Monitor, Game Preferences and
//! Hero Builds, each with invented contents (no file is read, nothing is
//! sent). Their hosts run here each shot frame, as the world's frame runs
//! them in the game.
//!
//! Eden-original glue.

use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::builds::{Build, TeamBuild};
use eden_ui::game::Tree;

use super::WorldUi;

/// The pages, each with the switch that shows its window.
pub(super) const PAGES: [(&str, EdenPref); 5] = [
    ("tb_skill_stats", EdenPref::SkillStatsWindow),
    ("tb_skill_list", EdenPref::SkillListWindow),
    ("tb_door_monitor", EdenPref::DoorMonitorWindow),
    ("tb_game_prefs", EdenPref::GamePreferencesWindow),
    ("tb_hero_builds", EdenPref::HeroBuildsWindow),
];

/// The page names (`super::shot_names::SHOT_PAGE_PARTS`).
pub(super) const NAMES: [&str; 5] = [PAGES[0].0, PAGES[1].0, PAGES[2].0, PAGES[3].0, PAGES[4].0];

/// The Hero Builds page's team: the player and two heroes.
fn hero_team() -> TeamBuild {
    let build = |name: &str, hero: u32| Build {
        name: name.into(),
        hero,
        ..Build::default()
    };
    TeamBuild {
        name: "Speed clear".into(),
        hero_slots: true,
        builds: vec![build("", 0), build("Healer", 6), build("Spiker", 8)],
        ..TeamBuild::default()
    }
}

impl WorldUi {
    /// `name`'s window opened; `true` when it was one of [`PAGES`].
    pub(super) fn open_tb_window_shot(&mut self, tree: &mut Tree, name: &str) -> bool {
        let Some(&(_, pref)) = PAGES.iter().find(|p| p.0 == name) else {
            return false;
        };
        self.tb_window_shot = Some(pref);
        match pref {
            EdenPref::SkillStatsWindow => self.skill_stats_shot(tree),
            EdenPref::DoorMonitorWindow => self.door_monitor_shot(tree, true),
            EdenPref::HeroBuildsWindow => {
                self.set_hero_shot_teams(vec![hero_team()]);
                self.options.set_pref(PrefId::Eden(pref), 1);
            }
            _ => self.options.set_pref(PrefId::Eden(pref), 1),
        }
        self.tb_window_shot_frame(tree);
        true
    }

    /// Each shot frame: the open page's host.
    pub(super) fn tb_window_shot_frame(&mut self, tree: &mut Tree) {
        match self.tb_window_shot {
            Some(EdenPref::SkillStatsWindow) => self.skill_stats_frame(tree),
            Some(EdenPref::SkillListWindow) => self.skill_list_frame(tree),
            Some(EdenPref::DoorMonitorWindow) => self.door_monitor_frame(tree),
            Some(EdenPref::GamePreferencesWindow) => self.game_prefs_frame(tree),
            Some(EdenPref::HeroBuildsWindow) => self.qol_builds(tree),
            _ => {}
        }
    }

    /// The open page's window closed and its switch off.
    pub(super) fn close_tb_window_shot(&mut self, tree: &mut Tree) {
        let Some(pref) = self.tb_window_shot.take() else {
            return;
        };
        match pref {
            EdenPref::SkillStatsWindow => self.skill_stats_close(tree),
            EdenPref::DoorMonitorWindow => self.door_monitor_shot(tree, false),
            _ => {
                self.options.set_pref(PrefId::Eden(pref), 0);
                self.tb_window_shot = Some(pref);
                self.tb_window_shot_frame(tree);
                self.tb_window_shot = None;
            }
        }
    }
}
