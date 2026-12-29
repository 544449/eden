//! GWToolbox's Party Statistics window in the world
//! (`eden_client::skill_stats`): the item feed's skill notifies counted for
//! my party's members, and `eden_ui::game::skill_stats::SkillStatsWindow`
//! while `EdenSkillStatsWindow` is on. Nothing is sent.
//!
//! Inputs: the members are `PartyHost::party_members`; the instance type the
//! name context's; a skill's name its skill table row's.
//!
//! Eden-original glue; the rules are `eden_client::skill_stats`'.

use eden_client::agent_text::filter::MissionMap;
use eden_client::options::{EdenPref, PrefId};
use eden_client::skill::SkillId;
use eden_client::skill_stats::SkillStats;
use eden_client::ui_strings::StringKey;
use eden_link::game::ItemMessage;
use eden_ui::game::skill_stats::{SkillStatsWindow, StatLine};
use eden_ui::game::{Notify, Tree};

/// The statistics and the window.
#[derive(Debug, Default)]
pub(crate) struct SkillStatsHost {
    stats: SkillStats,
    window: Option<SkillStatsWindow>,
    /// The instance type last seen (a change is a map load).
    instance: Option<MissionMap>,
    /// Each shown line's member (its header's and its skills').
    line_members: Vec<u32>,
    /// Its shot page's invented lines (the frame keeps them up).
    shot: Option<Vec<StatLine>>,
}

/// `"%u"` and `"%.2f%%"` (`PartyStatisticsWindow.cpp:247`, `:250`), each
/// behind its switch (`show_abs_values`, `show_perc_values`).
pub(super) fn numbers(count: u32, total: u32, abs: bool, perc: bool) -> String {
    let pct = format!("{:.2}%", SkillStats::share(count, total));
    match (abs, perc) {
        (true, true) => format!("{count}   {pct}"),
        (true, false) => count.to_string(),
        (false, true) => pct,
        (false, false) => String::new(),
    }
}

impl super::WorldUi {
    /// One item-feed message: a skill notify (character notify, a dword).
    pub(super) fn skill_stats_item(&mut self, m: &ItemMessage) {
        let &ItemMessage::AgentNotify {
            id,
            agent,
            value,
            float: false,
            ..
        } = m
        else {
            return;
        };
        let in_party = self.party_host.party_members().contains(&agent);
        let _ = self.skill_stats.stats.notify(id, agent, value, in_party);
    }

    /// Each frame: the map loads and the window.
    pub(super) fn skill_stats_frame(&mut self, tree: &mut Tree) {
        let instance = self.name_context.map.unwrap_or(super::VIEWER_MAP);
        if instance != MissionMap::Loading && self.skill_stats.instance != Some(instance) {
            self.skill_stats.instance = Some(instance);
            self.skill_stats
                .stats
                .map_loaded(instance == MissionMap::Explorable);
        }
        if let Some(lines) = self.skill_stats.shot.as_ref() {
            // The window still follows its size (`update`'s relayout).
            if let Some(w) = self.skill_stats.window.as_ref() {
                w.update(tree, lines);
            }
            return;
        }
        let on = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::SkillStatsWindow))
            != 0;
        if !on {
            if let Some(w) = self.skill_stats.window.take() {
                w.close(tree);
            }
            return;
        }
        let data = self.skill_host.data();
        let get = |p| self.options.prefs().get(PrefId::Eden(p)) != 0;
        let (abs, perc) = (
            get(EdenPref::SkillStatsAbsValues),
            get(EdenPref::SkillStatsPercValues),
        );
        let mut lines = Vec::new();
        let mut members = Vec::new();
        for agent in self.party_host.party_members() {
            let Some(m) = self.skill_stats.stats.member(agent) else {
                continue;
            };
            members.extend(std::iter::repeat_n(agent, m.skills.len().saturating_add(1)));
            lines.push(StatLine {
                label: self.party_host.name_of(agent),
                header: true,
                numbers: String::new(),
                ..StatLine::default()
            });
            for &(skill, count) in &m.skills {
                let label = data
                    .as_ref()
                    .and_then(|d| d.get(SkillId(skill)))
                    .map(|r| StringKey::Id(r.name_id));
                lines.push(StatLine {
                    label,
                    header: false,
                    numbers: numbers(count, m.total, abs, perc),
                    ..StatLine::default()
                });
            }
        }
        self.skill_stats.line_members = members;
        match self.skill_stats.window.as_ref() {
            Some(w) => w.update(tree, &lines),
            None => self.skill_stats.window = Some(SkillStatsWindow::open(tree, &lines)),
        }
    }

    /// Ctrl+click on a member's lines (`print_by_click`,
    /// `PartyStatisticsWindow.cpp` 251–253): `WritePlayerStatisticsAllSkills`,
    /// one `GetSkillString` line per skill used, **sent** to team chat once
    /// the names decode (`super::ctrl_prints`). Whether `n` was the lines'.
    pub(super) fn skill_stats_click(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.skill_stats.window.as_ref() else {
            return false;
        };
        if !w.lines_pressed(n) {
            return false;
        }
        let on = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::SkillStatsClickPrint))
            != 0;
        if !on || !self.alert_held() {
            return true;
        }
        let Some((i, _)) = w.hovered_line(tree) else {
            return true;
        };
        let Some(&agent) = self.skill_stats.line_members.get(i) else {
            return true;
        };
        let (Some(name), Some(m), Some(data)) = (
            self.party_host.name_of(agent),
            self.skill_stats.stats.member(agent),
            self.skill_host.data(),
        ) else {
            return true;
        };
        let prints: Vec<_> = m
            .skills
            .iter()
            .filter(|&&(_, count)| count > 0)
            .filter_map(|&(skill, count)| {
                let skill = StringKey::Id(data.get(SkillId(skill))?.name_id);
                Some(super::ctrl_prints::Print::Skill { name, skill, count })
            })
            .collect();
        for print in prints {
            self.ctrl_print(print);
        }
        true
    }

    /// The close box turns the option off. `true` when it was its.
    pub(super) fn skill_stats_notify(&mut self, n: Notify) -> bool {
        if !self
            .skill_stats
            .window
            .as_ref()
            .is_some_and(|w| w.closes(n))
        {
            return false;
        }
        self.options
            .set_pref(PrefId::Eden(EdenPref::SkillStatsWindow), 0);
        true
    }

    /// Its shot page: the window with an invented member's three
    /// skills (their names from the skill table), counts and shares shown.
    pub(super) fn skill_stats_shot(&mut self, tree: &mut Tree) {
        self.skill_stats_close(tree);
        let data = self.skill_host.data();
        let name = |skill: u32| {
            data.as_ref()
                .and_then(|d| d.get(SkillId(skill)))
                .map(|r| StringKey::Id(r.name_id))
        };
        // The member as their profession's name (no character name).
        let mut lines = vec![StatLine {
            label: eden_client::labels::profession_string_id(3).map(StringKey::Id),
            header: true,
            ..StatLine::default()
        }];
        lines.extend([(1, 12), (2, 7), (3, 1)].map(|(skill, count)| StatLine {
            label: name(skill),
            header: false,
            numbers: numbers(count, 20, true, true),
            ..StatLine::default()
        }));
        self.skill_stats.window = Some(SkillStatsWindow::open(tree, &lines));
        self.skill_stats.shot = Some(lines);
    }

    /// Closes the window (a shot page's reset).
    pub(super) fn skill_stats_close(&mut self, tree: &mut Tree) {
        self.skill_stats.shot = None;
        if let Some(w) = self.skill_stats.window.take() {
            w.close(tree);
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::options::{EdenPref, PrefId};
    use eden_ui::game::Tree;
    use eden_ui::game::skill_stats::FRAME_NAME;

    use super::super::WorldUi;
    use crate::world_ui::test_support::plain_1280x800 as tree;

    /// Hidden by default; the option opens it and its close box clears the
    /// option. With the Options dialog open, that unticks the window's box
    /// there, and ticking it again re-opens the window. Fails when the option
    /// is ignored, or `OptionsHost::set_pref` does not resync (the box stays
    /// ticked).
    #[test]
    fn the_close_box_unticks_the_open_options_box_and_a_tick_reopens_it() {
        use eden_ui::game::Notify;
        use eden_ui::game::widgets::check_box::CheckBox;
        let mut tree = tree();
        let mut res = eden_ui::game::test_support::resources();
        let mut ui = WorldUi::default();
        let id = PrefId::Eden(EdenPref::SkillStatsWindow);
        assert!(
            ui.options
                .action(&mut tree, None, eden_ui::game::options::ACTION_OPEN, false)
        );
        let check = ui.options.check_of(id).expect("its box");
        let ticked = |tree: &mut Tree| tree.control_mut::<CheckBox>(check).unwrap().checked();
        let root = tree.root();
        ui.skill_stats_frame(&mut tree);
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None, "hidden");
        let _ = ui.options.on_notify(&mut tree, Notify::CheckedOn(check));
        assert_eq!(ui.options.prefs().get(id), 1);
        ui.skill_stats_frame(&mut tree);
        let window = tree.find_child_by_name(root, FRAME_NAME).expect("open");
        assert!(ui.skill_stats_notify(Notify::CloseClicked(window)));
        assert_eq!(ui.options.prefs().get(id), 0);
        ui.options.frame(&mut tree, &mut res);
        assert!(!ticked(&mut tree), "the close box unticks the box");
        ui.skill_stats_frame(&mut tree);
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
        let _ = ui.options.on_notify(&mut tree, Notify::CheckedOn(check));
        ui.skill_stats_frame(&mut tree);
        assert!(
            tree.find_child_by_name(root, FRAME_NAME).is_some(),
            "re-opened"
        );
        assert!(ticked(&mut tree));
    }

    /// **The Party Statistics rows pick the numbers**: both
    /// on (GWToolbox's default) `"count   pct%"`, one of them alone, or
    /// none. Fails on a switch ignored or swapped.
    #[test]
    fn the_statistics_rows_pick_the_numbers() {
        assert_eq!(super::numbers(3, 4, true, true), "3   75.00%");
        assert_eq!(super::numbers(3, 4, true, false), "3");
        assert_eq!(super::numbers(3, 4, false, true), "75.00%");
        assert_eq!(super::numbers(3, 4, false, false), "");
    }
}
