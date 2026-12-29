//! The open windows of a page: laid out every frame, closed together.

use eden_client::ui_forms::UiForms;
use eden_ui::game::Tree;

use super::npc::land_npc_answers;
use super::toolbox_pages::faction_rows;
use super::{HudShot, Opened};

impl HudShot {
    /// An open quest log orders its rows by their landed names
    /// (`QuestLogWindow::sort`). Every frame, as the world's hosts lay
    /// theirs out (the quest log in `hud_windows`, the friends list and the
    /// Score Chart in `guild_layout`): a resized page window follows.
    pub(crate) fn sort(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        res: &mut eden_ui::game::Resources,
    ) {
        for w in &mut self.opened {
            match w {
                Opened::Quests(w) => {
                    w.sort(tree, res);
                    w.layout(tree);
                }
                Opened::Friends(w) => w.layout(tree, forms),
                Opened::ScoreChart(w) => w.layout(tree, forms),
                // The guild window measures its wrapping texts.
                Opened::Guild(w) => {
                    super::super::guild::stage_shot_capes(res);
                    w.layout(tree, forms, Some(res));
                }
                // The observer window its help text.
                Opened::Observer(w) => w.layout(tree, forms, Some(res)),
                // The rename dialog its labels.
                Opened::Rename(w) => w.relayout(tree, res),
                // The upgrade window its texts.
                Opened::Upgrade(w) => w.layout(tree, res),
                // The observe switch its tab faces; its roster
                // at its size, as `observe_switch` lays it each frame.
                Opened::ObserveSwitch(w) => {
                    w.stage(tree, res);
                    w.layout(tree);
                }
                // The crafter its cells.
                Opened::Vendor(w) => w.measure(tree, res),
                // Laid out again after the harness resizes it.
                Opened::Registrar(w) => w.measure(tree, res),
                // The clocks' buttons under their digits.
                Opened::Panel(w) => w.layout(tree, res),
                // The help, the tab and the confirm's prompt measured.
                Opened::AcctName(w) => {
                    w.measure(tree, res);
                    w.sync_confirm(tree);
                }
                // The Builds window its buttons; its
                // rows at its size, as `qol_builds` lays them each frame.
                Opened::Builds(w) => {
                    w.measure(tree, res);
                    w.relayout(tree);
                }
                // The toolbox windows at their size, as their
                // hosts lay them each frame.
                Opened::Travel(w) => w.relayout(tree),
                Opened::Notepad(w) => w.relayout(tree),
                // The joins follow the panels' rects, as the host's frame.
                Opened::Hero(p) => p.rejoin(tree),
                // Its hint on one line.
                Opened::Reroll(w) => {
                    w.fit_hint(tree, res);
                    w.relayout(tree);
                }
                // The Toolbox main window's rows, as its host's `update` lays
                // them each frame.
                Opened::QolMain(w) => {
                    w.measure(tree, res);
                    w.relayout(tree);
                }
                Opened::Hotkeys(w) => {
                    w.measure(tree, res);
                    w.relayout(tree);
                }
                // The NPC dialog its body and labels.
                Opened::Npc(w) => {
                    land_npc_answers(res);
                    w.layout(tree, res);
                }
                Opened::UrlAsk(w) => w.layout(tree, res),
                // The storage window its buttons.
                Opened::Storage(w) => w.measure(tree, res),
                // The guild lord's page its help.
                Opened::GuildService(w) => w.measure(tree, res),
                Opened::UnlockSkill(w) => w.measure(tree, res),
                // The gold prompt's Max button its label.
                Opened::Gold(w) => w.measure(tree, res),
                // The hero editor its text buttons.
                Opened::HeroEditor(w) => w.measure(tree, res),
                // The Playstyle window its labels; its body at its size, as
                // its host's `update` each frame.
                Opened::Playstyle(w) => {
                    w.measure(tree, res);
                    w.follow_size(tree);
                }
                // Its rows at its size, as its host lays them each frame.
                Opened::WeatherEditor(w) => w.relayout(tree),
                Opened::DayNight(w) => {
                    w.relayout(tree);
                    w.measure(tree, res);
                }
                // Cut to the screen after a level
                // change, as its host's `update` does each frame; its
                // filter row at its buttons' widths.
                Opened::Appearance(w) => {
                    w.refit(tree);
                    w.fit_filter_row(tree, res);
                }
                // Its check boxes in the width's columns, as its host's `set`.
                Opened::Info(w) => w.lay(tree),
                // Back on screen after a level change.
                Opened::Faction(w) => {
                    w.measure(tree, res);
                    w.update(tree, &faction_rows());
                }
                // A list window on screen (its size kept).
                Opened::QolList(w) => w.fit(tree),
                // The table its columns. Laid out at this level.
                Opened::Table(w) => w.fit(tree, res),
                // The Materials window its columns.
                Opened::Materials(w) => w.measure(tree, res),
                Opened::Tabard(w) => w.stage(tree, res),
                // The party window its size (`PartyFeed::relayout`).
                Opened::Party(w) | Opened::MobileParty(w) => w.relayout_if_resized(tree),
                Opened::Minions(w) => w.relayout(tree),
                Opened::Announcement(w) => w.measure(tree, res),
                Opened::NotifyText(w) => w.layout(tree, res),
                Opened::Book(w) => w.layout(tree, res),
                Opened::Scroll(w) => w.layout(tree, res),
                Opened::Container(w) => w.layout(tree),
                // The tag's name and its placement.
                Opened::Badges(w) => w.frame(tree, res),
                _ => {}
            }
        }
    }

    /// Closes the open page's windows.
    pub(crate) fn close(&mut self, tree: &mut Tree) {
        for w in self.opened.drain(..) {
            match w {
                Opened::Target(w) => w.close(tree),
                Opened::Monitor(w) => w.close(tree),
                Opened::CastBar(w) => w.close(tree),
                Opened::Xp(w) => w.close(tree),
                Opened::Clock(w) => w.close(tree),
                Opened::Panel(w) => w.close(tree),
                Opened::Quests(w) => w.close(tree),
                Opened::Weapons(w) => w.close(tree),
                Opened::Upkeep(w) => w.close(tree),
                Opened::Confirm(w) => w.close(tree),
                Opened::Quantity(w) => w.close(tree),
                Opened::Gold(w) => w.close(tree),
                Opened::Bundle(w) => w.close(tree),
                Opened::Hero(w) => w.close(tree),
                Opened::Pet(w) => w.close(tree),
                Opened::Minions(w) => w.close(tree),
                Opened::Announcement(w) => w.close(tree),
                Opened::NotifyText(w) => w.close(tree),
                Opened::Book(w) => w.close(tree),
                Opened::Scroll(w) => w.close(tree),
                Opened::Container(w) => w.close(tree),
                Opened::Stat(w) => w.close(tree),
                Opened::Compass(w) => w.close(tree),
                Opened::MissionFrame(w) => w.close(tree),
                Opened::Tracker(w) => w.close(tree),
                Opened::Rows(file) => tree.apply_placements(&file),
                Opened::Guild(w) => w.close(tree),
                Opened::Friends(w) => w.close(tree),
                Opened::Rename(w) => w.close(tree),
                Opened::Observer(w) => w.close(tree),
                Opened::Leave(w) => w.close(tree),
                Opened::Observed(w) => w.close(tree),
                Opened::ObserveAuto(w) => w.close(tree),
                Opened::ObserveSwitch(w) => w.close(tree),
                Opened::Qol(w) => w.close(tree),
                Opened::Notepad(w) => w.close(tree),
                Opened::Info(w) => w.close(tree),
                Opened::QolList(w) => w.close(tree),
                Opened::Table(w) => w.close(tree),
                Opened::Bonds(w) => w.close(tree),
                Opened::SkillHistory(w) => w.close(tree),
                Opened::Damage(w) => w.close(tree),
                Opened::SkillbarDemo(w) => w.ui.close(tree),
                Opened::SkillbarEffects(w) => w.close(tree),
                Opened::DropLog(w) => w.close(tree),
                Opened::Destroy(w) => w.close(tree),
                Opened::Builds(w) => w.close(tree),
                Opened::HeroEditor(w) => w.close(tree),
                Opened::Faction(w) => w.close(tree),
                Opened::Appearance(w) => w.close(tree),
                Opened::WeatherEditor(w) => w.close(tree),
                Opened::DayNight(w) => w.close(tree),
                Opened::DropToast(w) => w.close(tree),
                Opened::Playstyle(w) => w.close(tree),
                Opened::Materials(w) => w.close(tree),
                Opened::Travel(w) => w.close(tree),
                Opened::Reroll(w) => w.close(tree),
                Opened::Badges(w) => w.close(tree),
                Opened::Hotkeys(w) => w.close(tree),
                Opened::NetStatus(w) => w.close(tree),
                Opened::ObserverExport(w) => w.close(tree),
                Opened::Vendor(w) => w.close(tree),
                Opened::Salvage(w) => w.close(tree),
                Opened::Upgrade(w) => w.close(tree),
                Opened::ScoreChart(w) => w.close(tree),
                Opened::Npc(w) => w.close(tree),
                Opened::UrlAsk(w) => w.close(tree),
                Opened::Storage(w) => w.close(tree),
                Opened::Unclaimed(w) => w.close(tree),
                Opened::GuildService(w) => w.close(tree),
                Opened::UnlockSkill(w) => w.close(tree),
                Opened::Tabard(w) => w.close(tree),
                Opened::Registrar(w) => w.close(tree),
                Opened::AcctName(w) => w.close(tree),
                Opened::Party(w) => w.close(tree),
                Opened::MobileParty(w) => {
                    w.close(tree);
                    tree.end_mobile_places();
                }
                Opened::QolClock(w) => w.close(tree),
                Opened::QolTimer(w) => w.close(tree),
                Opened::QolMain(w) => w.close(tree),
                Opened::BreakoutButton(f) => tree.remove(f),
                Opened::QolColour(b) => super::super::qol::colours::shot_close(tree, b),
            }
        }
    }
}
