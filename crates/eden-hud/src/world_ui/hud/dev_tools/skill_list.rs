//! GWToolbox's Skill List window on the world UI: open and
//! closed by `EdenSkillListWindow` (hidden by default), one row per skill
//! of Eden's skill table (`skill_feed`'s `SkillData`, the exe's rows: no
//! second table) with id `0` skipped (`Initialize`), drawn by
//! `eden_ui::game::skill_list_window`. "Export to JSON" is `/exportskills`
//! (`eden_client::qol::skill_export`, the same `ExportToJSON`); a row's Wiki
//! opens `Game_link:Skill_<id>` through the quest wiki's opener
//! (`web_cmds::WebCmds::open_wiki` → `maps_hud::wiki`'s `is_wiki_url`).
//!
//! Source: GWToolbox++ `Windows/SkillListingWindow.cpp` (`upstream/dev`).

use eden_client::eden_text::{EdenText, resolve};
use eden_client::options::{EdenPref, PrefId};
use eden_client::skill::SkillId;
use eden_client::ui_strings::{Language, StringKey};
use eden_ui::game::Tree;
use eden_ui::game::party::PROFESSION_ABBREVIATIONS;
use eden_ui::game::skill_list_window::{SkillListAction, SkillListWindow, SkillRow, Words};

use crate::world_ui::WorldUi;

/// `SKILLFLAG_ELITE`: the icon's gold border.
const ELITE: u32 = 0x4;
/// `GetProfessionAcronym`'s string past the table (`1u`).
const UNKNOWN_ACRONYM: u32 = 1;

/// A hovered row's tip: the skill and the row (absolute); its placement is
/// the skill bar's (`SkillHost::tip_placement`).
pub(crate) type SkillListTip = (eden_client::skillbar::SkillId, eden_ui::game::Rect);

/// The Skill List window's state between frames.
#[derive(Debug, Default)]
pub(crate) struct SkillListHost {
    window: Option<SkillListWindow>,
    /// Clicks since the last frame.
    pub(super) actions: Vec<SkillListAction>,
    /// The pref `HdUi` the rows' icons follow.
    hd_ui: bool,
    /// The hovered row's skill and rect, for its tip.
    hovered: Option<(u32, eden_ui::game::Rect)>,
}

impl SkillListHost {
    /// The open window, for a notify.
    pub(super) const fn window(&self) -> Option<&SkillListWindow> {
        self.window.as_ref()
    }

    /// The hovered row's skill tip owner (the row, absolute).
    pub(crate) fn hovered_tip(&self) -> Option<SkillListTip> {
        let (id, rect) = self.hovered?;
        Some((eden_client::skillbar::SkillId(id), rect))
    }
}

/// `"https://wiki.guildwars.com/wiki/Game_link:Skill_%d"`.
fn wiki_url(id: u32) -> String {
    format!("https://wiki.guildwars.com/wiki/Game_link:Skill_{id}")
}

impl WorldUi {
    /// Each frame: the window open (by its switch) or closed; open, the
    /// search term synced and the clicks answered.
    pub fn skill_list_frame(&mut self, tree: &mut Tree) {
        let shown = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::SkillListWindow))
            != 0;
        if !shown {
            self.hud.dev_tools.skills.actions.clear();
            self.hud.dev_tools.skills.hovered = None;
            if let Some(w) = self.hud.dev_tools.skills.window.take() {
                w.close(tree);
            }
            return;
        }
        let hd_ui = self.options.prefs().flag(eden_client::options::flag::HD_UI);
        let changed = std::mem::replace(&mut self.hud.dev_tools.skills.hd_ui, hd_ui) != hd_ui;
        if changed && let Some(w) = &self.hud.dev_tools.skills.window {
            let data = self.skill_host.data();
            w.set_icons(tree, |id| {
                data.as_ref()?.icon_file_id(SkillId(id), hd_ui, false)
            });
        }
        if self.hud.dev_tools.skills.window.is_none() {
            let Some(data) = self.skill_host.data().filter(|d| !d.is_empty()) else {
                return;
            };
            let rows: Vec<SkillRow> = (1..u32::try_from(data.len()).unwrap_or(0))
                .filter_map(|i| {
                    let r = data.get(SkillId(i))?;
                    let acronym = PROFESSION_ABBREVIATIONS
                        .get(usize::from(r.profession))
                        .copied()
                        .unwrap_or(UNKNOWN_ACRONYM);
                    Some(SkillRow {
                        id: i,
                        icon: data.icon_file_id(SkillId(i), hd_ui, false),
                        border: u32::from(r.flags.has(ELITE)),
                        name: StringKey::Id(r.name_id),
                        attribute: u32::from(r.attribute),
                        profession: StringKey::Id(acronym),
                        kind: r.skill_type.0,
                    })
                })
                .collect();
            let language = self.hud.qol.language.unwrap_or(Language::ENGLISH);
            let title = resolve(EdenText::OptionsSkillListWindow, None, language);
            // GWToolbox's own words (English, as its window).
            let words = Words {
                title: &title,
                heads: ["#", "Name", "Attr", "Prof", "Type"],
                search: "Search",
                export: "Export to JSON",
            };
            self.hud.dev_tools.skills.window = Some(SkillListWindow::open(tree, words, rows));
        }
        let host = &mut self.hud.dev_tools.skills;
        let Some(w) = host.window.as_ref() else {
            host.hovered = None;
            return;
        };
        w.sync_search(tree);
        host.hovered = w.hovered_skill(tree);
        let actions = std::mem::take(&mut host.actions);
        let closed = w.take_closed(tree);
        if closed {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            self.options
                .set_pref(PrefId::Eden(EdenPref::SkillListWindow), 0);
        }
        for action in actions {
            match action {
                SkillListAction::Wiki(id) => self.web.open_wiki(wiki_url(id)),
                SkillListAction::Export => {
                    let typed: Vec<u16> = "/exportskills".encode_utf16().collect();
                    self.chat_command(&typed);
                }
            }
        }
    }
}
