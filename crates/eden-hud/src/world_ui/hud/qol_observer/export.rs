//! GWToolbox's Observer Export window
//! (`Windows/ObserverExportWindow.cpp`, `origin/dev` `090f4ef59`) on the
//! world UI: hidden by default (`ToolboxUIElement::visible`;
//! `EdenObserverExportWindow`), its close box turning the switch off; its
//! match information kept (`EdenObserverMatchType`, `EdenObserverMatRound`,
//! `EdenObserverMatchDate`: `Settings`, saved with the window's); its
//! button writes the match file (`eden_client::qol::observer_export`) into
//! the `observer` folder of Eden's local data root
//! (`Resources::GetPath(L"observer")`), replacing a file of the same name,
//! then says so in chat (`ExportToJSON` 708–765).
//!
//! The parties are the party table's, their guilds the team-party table's
//! (`430`); the agents' names are the player table's (`89`), their
//! professions the class records'; the map is the session's. Not written:
//! the skills' names (`skills.by_id.*.name`: the skill table's coded names
//! are decoded only by the UI's string store).
//!
//! The chat line names the file, not its full path (a path would put the user's
//! folder names into the chat log); a file that cannot be written is a log
//! warning, not a chat line (GWToolbox writes the line either way). A date
//! never typed is today's at each export (GWToolbox saves the first day's); a
//! typed text that is not `YYYY-MM-DD` is kept only this session.
//!
//! Source: GWToolbox++
//! `ObserverExportWindow.cpp` (`origin/dev` `090f4ef59`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eden_client::chat::CommType;
use eden_client::eden_text::{EdenText, resolve};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::observer_export::{self, AgentInfo, Export, Match, PartyInfo};
use eden_client::ui_strings::Language;
use eden_ui::game::Tree;
use eden_ui::game::observer_export_window::{
    ExportEvent, ExportTexts, MatchInfo, ObserverExportWindow,
};

use crate::world_ui::WorldUi;

/// The window, a click and a change waiting for the next frame, and the
/// date's text this session (a text that is not a `YYYY-MM-DD` date is not
/// stored, but is written into the file as typed).
#[derive(Debug, Default)]
pub(super) struct ExportHost {
    window: Option<ObserverExportWindow>,
    pressed: bool,
    changed: bool,
    date: Option<String>,
}

impl ExportHost {
    /// A tree notify: the window's combos, date box and button.
    pub(super) fn on_notify(&mut self, tree: &mut Tree, notify: eden_ui::game::Notify) -> bool {
        let Some(w) = self.window.as_ref().filter(|w| w.owns(tree, notify)) else {
            return false;
        };
        match w.handle(tree, notify) {
            ExportEvent::Export => self.pressed = true,
            ExportEvent::Changed => self.changed = true,
            ExportEvent::None => {}
        }
        true
    }
}

/// Today's local date, `YYYY-MM-DD` (`LoadSettings`' default).
fn today() -> String {
    let now = eden_client::player_stats::filetime_now();
    let offset = eden_platform::utc_offset_seconds(now).unwrap_or(0);
    observer_export::stamp(eden_client::qol::clock::local_filetime(now, offset)).1
}

/// The folder: none in a test build (a test never touches the user's
/// files).
fn folder() -> Option<PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else {
        eden_base::profile::data_file(observer_export::FOLDER)
    }
}

/// Writes `export` into `dir` (made when missing), replacing a file of the
/// same name (`std::filesystem::remove` then `std::ofstream`).
pub(super) fn write(dir: &Path, export: &Export) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(&export.file_name);
    std::fs::write(&path, export.json.as_bytes())?;
    Ok(path)
}

impl WorldUi {
    /// Each frame: the window open by its switch, a click exported.
    pub(super) fn qol_observer_export(&mut self, tree: &mut Tree) {
        let on = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::ObserverExportWindow))
            != 0;
        let host = &mut self.hud.qol_observer.export;
        if !on {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            host.pressed = false;
            return;
        }
        let language = self.hud.qol.language.unwrap_or(Language::ENGLISH);
        if self.hud.qol_observer.export.window.is_none() {
            let text = |key| resolve(key, None, language);
            let texts = ExportTexts {
                title: text(EdenText::OptionsObserverExportWindow),
                export: text(EdenText::QolObserverExportJson),
                heading: text(EdenText::QolObserverExportMatchInfo),
                match_type: text(EdenText::QolObserverExportMatchType),
                mat_round: text(EdenText::QolObserverExportMatRound),
                date: text(EdenText::QolObserverExportMatchDate),
                select: text(EdenText::QolObserverExportSelect),
            };
            let prefs = self.options.prefs();
            let info = MatchInfo {
                match_type: prefs.get(PrefId::Eden(EdenPref::ObserverMatchType)),
                mat_round: prefs.get(PrefId::Eden(EdenPref::ObserverMatRound)),
                date: self.qol_observer_date(),
            };
            self.hud.qol_observer.export.window =
                Some(ObserverExportWindow::open(tree, &texts, &info));
        }
        let host = &mut self.hud.qol_observer.export;
        if host.window.as_ref().is_some_and(|w| w.take_closed(tree)) {
            self.options
                .set_pref(PrefId::Eden(EdenPref::ObserverExportWindow), 0);
            return;
        }
        if std::mem::take(&mut host.changed)
            && let Some(info) = host.window.as_ref().map(|w| w.info_now(tree))
        {
            // `ObserverMatchDate` keeps a date; other text lives this session.
            let stored = observer_export::date_value(&info.date);
            host.date = Some(info.date);
            let prefs = [
                (EdenPref::ObserverMatchType, Some(info.match_type)),
                (EdenPref::ObserverMatRound, Some(info.mat_round)),
                (EdenPref::ObserverMatchDate, stored),
            ];
            for (pref, value) in prefs {
                if let Some(v) = value {
                    self.options.set_pref(PrefId::Eden(pref), v);
                }
            }
        }
        let host = &mut self.hud.qol_observer.export;
        if std::mem::take(&mut host.pressed) {
            let export = self.qol_observer_match();
            self.qol_observer_save(folder().as_deref(), &export, language);
        }
    }

    /// The match file now (`ToJSON_V_1_0`).
    pub(super) fn qol_observer_match(&self) -> Export {
        let parties: Vec<PartyInfo> = self
            .party_host
            .party_ids()
            .into_iter()
            .map(|id| PartyInfo {
                id,
                guild: self.hud.observed.guild(id),
                members: self
                    .party_host
                    .party_bars(id)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|b| b.agent)
                    .collect(),
            })
            .collect();
        let stats = &self.hud.qol_observer.stats;
        let agents: Vec<AgentInfo> = stats
            .agents()
            .map(|(id, _)| AgentInfo {
                id,
                name: self
                    .party_host
                    .player_of(id)
                    .and_then(|p| u16::try_from(p).ok())
                    .and_then(|slot| self.hud.obfuscator.player_name(slot))
                    .map(String::from_utf16_lossy),
                professions: self
                    .party_host
                    .professions_of(id)
                    .map(|(p, s)| (u32::from(p), u32::from(s))),
            })
            .collect();
        let now = eden_client::player_stats::filetime_now();
        let offset = eden_platform::utc_offset_seconds(now).unwrap_or(0);
        let (at, _) = observer_export::stamp(eden_client::qol::clock::local_filetime(now, offset));
        let prefs = self.options.prefs();
        let match_type = observer_export::picked(
            &observer_export::MATCH_TYPES,
            prefs.get(PrefId::Eden(EdenPref::ObserverMatchType)),
        );
        let mat_round = observer_export::picked(
            &observer_export::MAT_ROUNDS,
            prefs.get(PrefId::Eden(EdenPref::ObserverMatRound)),
        );
        let date = self.qol_observer_date();
        observer_export::export_v1(
            stats,
            &Match {
                parties: &parties,
                agents: &agents,
                map_id: self.hud.qol_observer.mission,
                skill_names: &BTreeMap::new(),
                match_type,
                match_date: &date,
                mat_round,
                exported_at_local: &at,
                trim_hench_names: self.options.prefs().on(eden_client::options::PrefId::Eden(
                    eden_client::options::EdenPref::ObserverTrimHench,
                )),
            },
        )
    }

    /// "Match Date": this session's text, else the stored date, else today
    /// (`LoadSettings`).
    fn qol_observer_date(&self) -> String {
        self.hud
            .qol_observer
            .export
            .date
            .clone()
            .or_else(|| {
                observer_export::date_text(
                    self.options
                        .prefs()
                        .get(PrefId::Eden(EdenPref::ObserverMatchDate)),
                )
            })
            .unwrap_or_else(today)
    }

    /// Writes `export` into `dir` and says so in chat; nothing without a
    /// folder.
    pub(super) fn qol_observer_save(
        &mut self,
        dir: Option<&Path>,
        export: &Export,
        language: Language,
    ) {
        let Some(dir) = dir else {
            tracing::warn!("observer export: no local data folder");
            return;
        };
        match write(dir, export) {
            Ok(path) => {
                // The full path only at DEBUG.
                tracing::info!("observer export written");
                tracing::debug!(path = %path.display(), "observer export");
                let line = format!(
                    "{} {}",
                    resolve(EdenText::QolObserverExported, None, language),
                    export.file_name
                );
                self.chat.system_text(CommType::Global.wire(), &line);
            }
            Err(error) => tracing::warn!(%error, "observer export not written"),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]

    use eden_client::agent_text::filter::MissionMap;
    use eden_client::options::{EdenPref, PrefId};
    use eden_link::game::{ItemMessage, MiscMessage};
    use eden_ui::game::{Notify, Tree};

    use super::super::{hit_and_death, members, team_base};
    use crate::world_ui::WorldUi;

    use crate::world_ui::test_support::stepped_1280x800 as tree;
    use eden_base::world_types::NameContext;

    const TOKEN: u32 = 0x6174_7431;
    const PARTY: u16 = 4;
    const A: u32 = 77;
    const B: u32 = 78;

    /// A match party of two in an explorable area, the module on, A
    /// killing B.
    fn ui_with_match(tree: &mut Tree) -> WorldUi {
        let mut ui = WorldUi::default();
        ui.set_name_context(NameContext {
            map: Some(MissionMap::Explorable),
            ..NameContext::default()
        });
        for p in [EdenPref::ObserverModule, EdenPref::ObserverExplorable] {
            ui.set_option_pref(PrefId::Eden(p), 1);
        }
        ui.pump_items(
            vec![
                team_base(PARTY, TOKEN, "Team"),
                ItemMessage::TeamParty(MiscMessage::TeamPartyGuild {
                    a: PARTY,
                    tabard: ([0; 5], 0, 0),
                    values: [0, 0],
                    name: eden_link::guild::EncodedText("Example Guild".encode_utf16().collect()),
                    tag: eden_link::guild::EncodedText("EG".encode_utf16().collect()),
                }),
            ],
            tree,
        );
        ui.pump_party(members(PARTY, &[A, B]), None, tree);
        ui.qol_observer(tree);
        ui.pump_items(hit_and_death(A, B), tree);
        ui
    }

    /// `ToolboxUIElement::visible`: hidden by default; the switch opens the
    /// window, its button's click reaches the host through the HUD's notify
    /// path and is taken by the next frame; the switch off closes it.
    /// Fails when `ExportHost::on_notify` never takes the click.
    #[test]
    fn the_export_window_follows_its_switch_and_takes_its_click() {
        let mut tree = tree();
        let mut ui = ui_with_match(&mut tree);
        assert!(ui.hud.qol_observer.export.window.is_none(), "hidden");
        ui.set_option_pref(PrefId::Eden(EdenPref::ObserverExportWindow), 1);
        ui.qol_observer(&mut tree);
        let button = ui
            .hud
            .qol_observer
            .export
            .window
            .as_ref()
            .expect("open")
            .export;
        assert!(ui.hud.on_notify(&mut tree, Notify::Activated(button), None));
        assert!(ui.hud.qol_observer.export.pressed);
        ui.qol_observer(&mut tree);
        assert!(!ui.hud.qol_observer.export.pressed, "taken");
        ui.set_option_pref(PrefId::Eden(EdenPref::ObserverExportWindow), 0);
        ui.qol_observer(&mut tree);
        assert!(ui.hud.qol_observer.export.window.is_none(), "closed");
    }

    /// The match information: a pick in the window is stored and written
    /// into the file; reopened, the window shows it. Fails when the `changed`
    /// flag is never taken or `qol_observer_match` writes an empty
    /// `match_type`.
    #[test]
    fn the_match_information_is_kept_and_exported() {
        use eden_ui::game::widgets::drop_list::DropList;
        let mut tree = tree();
        let mut ui = ui_with_match(&mut tree);
        ui.set_option_pref(PrefId::Eden(EdenPref::ObserverMatchDate), 20_260_222);
        ui.set_option_pref(PrefId::Eden(EdenPref::ObserverExportWindow), 1);
        ui.qol_observer(&mut tree);
        let w = ui.hud.qol_observer.export.window.as_ref().expect("open");
        assert_eq!(w.info_now(&mut tree).date, "2026-02-22");
        let list = w.type_list();
        if let Some(d) = tree.control_mut::<DropList>(list) {
            d.set_selected(4);
        }
        let n = Notify::Selected { id: list, index: 4 };
        assert!(ui.hud.on_notify(&mut tree, n, None));
        ui.qol_observer(&mut tree);
        let prefs = ui.options.prefs();
        assert_eq!(prefs.get(PrefId::Eden(EdenPref::ObserverMatchType)), 4);
        assert_eq!(
            prefs.get(PrefId::Eden(EdenPref::ObserverMatchDate)),
            20_260_222
        );
        let j = ui.qol_observer_match().json;
        assert!(j.contains("\"match_type\":\"MAT\""), "{j}");
        assert!(j.contains("\"match_date\":\"2026-02-22\""), "{j}");
        ui.set_option_pref(PrefId::Eden(EdenPref::ObserverExportWindow), 0);
        ui.qol_observer(&mut tree);
        ui.set_option_pref(PrefId::Eden(EdenPref::ObserverExportWindow), 1);
        ui.qol_observer(&mut tree);
        let w = ui
            .hud
            .qol_observer
            .export
            .window
            .as_ref()
            .expect("reopened");
        assert_eq!(w.info_now(&mut tree).match_type, 4);
    }

    /// The match file from the world UI's data: the party table's party
    /// named by its guild (`430`), its two members, the kill; written into a
    /// folder made for it, a second export of the same match replacing the
    /// file. Fails when `write` does not make the folder or the party's guild
    /// is not passed.
    #[test]
    fn the_match_file_is_written_into_its_folder() {
        let mut tree = tree();
        let ui = ui_with_match(&mut tree);
        let export = ui.qol_observer_match();
        assert_eq!(export.file_name, "Example_Guild_[EG].json");
        let j = &export.json;
        assert!(
            j.contains("\"agent_ids\":[77,78],\"display_name\":\"Example Guild [EG]\""),
            "{j}"
        );
        assert!(j.contains("\"kills\":1"), "{j}");
        let dir = std::env::temp_dir()
            .join(format!("eden-observer-export-{}", std::process::id()))
            .join(eden_client::qol::observer_export::FOLDER);
        let _ = std::fs::remove_dir_all(&dir);
        let path = super::write(&dir, &export).expect("written");
        assert_eq!(path, dir.join(&export.file_name));
        assert_eq!(std::fs::read_to_string(&path).expect("read"), *j);
        let again = super::write(&dir, &export).expect("replaced");
        assert_eq!(again, path);
        let _ = std::fs::remove_dir_all(dir.parent().expect("the run's folder"));
    }
}
