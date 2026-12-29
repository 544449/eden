//! GWToolbox's elite capture locations for the world map
//! (`eden_client::maps::world_map::elites`): the rows the settings show with their
//! skill icons, and the hovered marker's text.
//!
//! The skill facts (profession, campaign, icon, name) are the run's
//! game executable table (`eden_feeds::skill_feed::exe_table`), read only while the
//! switch is on; without it no marker shows.
//!
//! Source: `BossInfo`'s text layout from GWToolbox++
//! `GWToolboxdll/Widgets/WorldMapWidget.cpp` (e49e6ad6f 2026-11-07).

use eden_client::friends::cat;
use eden_client::guild_window::{Arg, coded, seal};
use eden_client::maps::world_map::elites::{ELITE_BOSSES, EliteBoss, Settings, map_suffix};
use eden_client::skill::{SkillData, SkillId};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_feeds::wire_release::release_all;

use super::world::WorldMapHost;

/// The string a literal is the `%str1%` of.
const LITERAL: u32 = 8;

/// The hovered marker (`hovered_boss`), with what its text needs from the
/// map tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EliteHover {
    /// The row of [`ELITE_BOSSES`].
    pub row: usize,
    /// The map's name.
    pub map_name: Option<u32>,
    /// The instance's map type.
    pub kind: u32,
}

/// The feed's state between frames.
#[derive(Debug, Default)]
pub struct EliteFeed {
    /// The settings and the `HdUi` pref the world map's rows were made for.
    made_for: Option<(Settings, bool)>,
    /// The character's learnt skills
    /// ([`EliteFeed::set_learned`]), sorted.
    learned: Vec<u32>,
    /// The hovered marker's lines in the string service.
    wire: Option<(EliteHover, Vec<WireHandle>)>,
}

impl EliteFeed {
    /// The character's learnt skills (`None` before the
    /// link's), for `hide_captured_elites`; a change makes the rows again.
    pub fn set_learned(&mut self, skills: Option<Vec<u32>>) {
        let mut skills = skills.unwrap_or_default();
        skills.sort_unstable();
        if self.learned != skills {
            self.learned = skills;
            self.made_for = None;
        }
    }

    /// One frame, before the world map's: its rows when the settings
    /// (or `hd_ui`, the pref `HdUi`) changed, and the text of the marker it
    /// reported hovered. `table` answers the skill table, asked only while
    /// the markers show.
    pub fn frame(
        &mut self,
        (settings, hd_ui): (Settings, bool),
        table: impl FnOnce() -> Option<SkillData>,
        world: &mut WorldMapHost,
        service: &mut StringService,
    ) {
        if self.made_for != Some((settings, hd_ui)) {
            self.made_for = Some((settings, hd_ui));
            world.elites = rows(settings, &self.learned, hd_ui, table);
        }
        let hovered = world.elite_hover.filter(|_| settings.show);
        if self.wire.as_ref().map(|(h, _)| *h) != hovered {
            if let Some((_, handles)) = self.wire.take() {
                release_all(service, handles);
            }
            self.wire = hovered.and_then(|h| {
                let lines = info(ELITE_BOSSES.get(h.row)?, h)?;
                let handles = lines
                    .into_iter()
                    .filter_map(|units| Some(service.submit_wire(seal(units)?)))
                    .collect();
                Some((h, handles))
            });
        }
        world.elite_tip = self.wire.as_ref().map(|(h, handles)| {
            let mut lines = [None; ELITE_TIP_LINES];
            for (line, &handle) in lines.iter_mut().zip(handles) {
                *line = Some(StringKey::Wire(handle));
            }
            (h.row, lines)
        });
    }
}

/// The rows `settings` shows on any continent, each with its skill's icon
/// and its profession frame's colour; `learned` (sorted) is the
/// character's learnt skills.
fn rows(
    settings: Settings,
    learned: &[u32],
    hd_ui: bool,
    table: impl FnOnce() -> Option<SkillData>,
) -> Vec<(usize, u32, Option<u32>)> {
    if !settings.show {
        return Vec::new();
    }
    let Some(data) = table() else {
        return Vec::new();
    };
    ELITE_BOSSES
        .iter()
        .enumerate()
        .filter_map(|(row, boss)| {
            let id = SkillId(u32::from(boss.skill));
            let skill = data.get(id)?;
            let learnt = learned.binary_search(&id.0).is_ok();
            if !settings.shows_skill(skill.profession, skill.campaign, learnt) {
                return None;
            }
            let frame = settings
                .profession_colours
                .then(|| eden_client::maps::world_map::elites::profession_colour(skill.profession))
                .flatten();
            Some((row, data.icon_file_id(id, hd_ui, false)?, frame))
        })
        .collect()
}

/// The profession whose icon the elite at `row`
/// shows in front of its tip: its skill's, only with the profession colours
/// on and for a profession (1-10).
pub fn tip_profession(row: usize, settings: Settings) -> Option<u32> {
    if !settings.profession_colours {
        return None;
    }
    let boss = ELITE_BOSSES.get(row)?;
    let table = eden_feeds::skill_feed::exe_table()?;
    let profession = u32::from(table.get(SkillId(u32::from(boss.skill)))?.profession);
    (1..=10).contains(&profession).then_some(profession)
}

/// The tip's most lines: boss and skill, map, note.
pub const ELITE_TIP_LINES: usize = 3;

/// `BossInfo`: `"{boss} - {skill}\n{map} ({type})"`, then `"\n{note}"`. The
/// skill's, the map's and its type's names are the client's strings; the rest is
/// GWToolbox's English. One encoded string per line, as a line tip draws its
/// keys one under the other; a `\n` inside a literal is no line break in Eden's
/// text layout (only markup breaks are).
fn info(boss: &EliteBoss, hover: EliteHover) -> Option<Vec<Vec<u16>>> {
    let skill = eden_feeds::skill_feed::exe_table()?
        .get(SkillId(u32::from(boss.skill)))?
        .name_id;
    info_lines(boss, skill, hover)
}

/// [`info`] for the skill's name string `skill`.
fn info_lines(boss: &EliteBoss, skill: u32, hover: EliteHover) -> Option<Vec<Vec<u16>>> {
    let literal = |s: &str| {
        let text: Vec<u16> = s.encode_utf16().collect();
        coded(LITERAL, &[(7, Arg::Literal(&text))])
    };
    let mut lines = vec![cat(
        &literal(&format!("{} - ", boss.name))?,
        &coded(skill, &[])?,
    )];
    let suffix = match map_suffix(hover.kind) {
        Some(id) => Some(cat(&cat(&literal(" (")?, &coded(id, &[])?), &literal(")")?)),
        None => None,
    };
    let map = match (hover.map_name, suffix) {
        (Some(map), None) => Some(coded(map, &[])?),
        (Some(map), Some(suffix)) => Some(cat(&coded(map, &[])?, &suffix)),
        (None, suffix) => suffix,
    };
    lines.extend(map);
    if let Some(note) = boss.note {
        lines.push(literal(note)?);
    }
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The markers' icons are the HD ones while the pref `HdUi` is on, live.
    ///
    /// Fails when the pref is left out of `made_for`, or of the icon.
    #[test]
    fn the_markers_icons_follow_the_hd_pref() {
        use crate::maps_hud::prefs::MapPrefs;
        use eden_client::options::{EdenPref, OptionsPrefs, PrefId, flag};
        let records = (0..3500)
            .map(|id| eden_client::skill::SkillRecord {
                id: SkillId(id),
                profession: 1,
                icon_file_id: 10_000 + id,
                icon_file_id_hd: 20_000 + id,
                ..Default::default()
            })
            .collect();
        let data = SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new());
        let mut options = OptionsPrefs::default();
        options.set(PrefId::Eden(EdenPref::WorldMapEliteLocations), 1);
        let mut feed = EliteFeed::default();
        let mut world = WorldMapHost::default();
        for on in [true, false, true] {
            options.set(PrefId::Flag(flag::HD_UI), u32::from(on));
            let prefs = MapPrefs::of(&options);
            feed.frame(
                (prefs.elites, prefs.hd_ui),
                || Some(data.clone()),
                &mut world,
                &mut StringService::unavailable(),
            );
            assert_ne!(world.elites, []);
            assert!(world.elites.iter().all(|r| (r.1 >= 20_000) == on), "{on}");
        }
    }

    /// The boss and skill, the map with its suffix, and a note are separate
    /// lines; no line carries a newline (the text layout breaks on markup
    /// only).
    ///
    /// Fails when one string is joined by a literal `\n`.
    #[test]
    fn the_skill_and_the_map_are_separate_lines() {
        let noted = ELITE_BOSSES.iter().find(|b| b.note.is_some());
        for boss in ELITE_BOSSES.iter().take(1).chain(noted) {
            let hover = EliteHover {
                row: 0,
                map_name: Some(0x1234),
                kind: 5,
            };
            let lines = info_lines(boss, 0x4321, hover).expect("lines");
            let want = 2 + usize::from(boss.note.is_some());
            assert_eq!(lines.len(), want, "{}", boss.name);
            assert!(lines.len() <= ELITE_TIP_LINES);
            // The map type's own string, in brackets.
            let kind = coded(map_suffix(hover.kind).unwrap(), &[]).unwrap();
            let kind = eden_client::guild_window::strip_final(&kind);
            assert!(lines[1].windows(kind.len()).any(|w| w == kind));
            assert!(lines.iter().flatten().all(|&u| u != u16::from(b'\n')));
        }
    }

    /// The panel's switches: the Cartographer and
    /// "Show all areas" become pref writes, "Hard mode" a party press, the
    /// profession colours nothing here (an elite setting); "Show all areas"
    /// sets every tag's unlocked bit; the profession frame's colour is
    /// GWToolbox's table, none for no profession. The
    /// locked-area and quest switches write their prefs; the quest tints
    /// follow `DrawQuestMarkerOnWorldMap` (half-alpha white for another
    /// quest, white for the active one, the tint with the overlays on, white
    /// for a tint of alpha 0); only outposts, cities and missions (not the
    /// Gate of Anguish) take a locked disc. Fails when `panel_writes` drops
    /// Hard mode, `tag_unlocked` ignores the switch, or the tint ignores alpha
    /// 0.
    #[test]
    fn the_world_map_panel_switches_reach_the_prefs_and_the_party() {
        use eden_client::maps::world_map::elites::profession_colour;
        use eden_client::options::{EdenPref, PrefId};
        use eden_ui::game::world_map::MapSwitch;
        let mut hud = super::super::MapsHud::default();
        hud.world.panel_writes = vec![
            (MapSwitch::Cartographer, true),
            (MapSwitch::ShowAllAreas, true),
            (MapSwitch::HardMode, true),
            (MapSwitch::ProfessionColours, false),
            (MapSwitch::HighlightLocked, true),
            (MapSwitch::QuestPath, true),
            (MapSwitch::AllQuests, false),
            (MapSwitch::QuestColours, true),
            (MapSwitch::Playbooks, true),
        ];
        super::super::panel_writes(
            &mut hud.world.panel_writes,
            &mut hud.pref_writes,
            &mut hud.hard_mode_presses,
        );
        assert_eq!(
            hud.take_pref_writes(),
            [
                (PrefId::Eden(EdenPref::CartoEnabled), 1),
                (PrefId::Eden(EdenPref::WorldMapShowAllAreas), 1),
                (PrefId::Eden(EdenPref::WorldMapHighlightLocked), 1),
                (PrefId::Eden(EdenPref::QuestPathWorldMap), 1),
                (PrefId::Eden(EdenPref::WorldMapAllQuests), 0),
                (PrefId::Eden(EdenPref::WorldMapQuestColours), 1),
                (PrefId::Eden(EdenPref::PlaybookDrawWorldMap), 1),
            ]
        );
        {
            use super::super::world::PanelPrefs;
            use super::super::world::markers::{highlightable_kind, quest_tint};
            let off = PanelPrefs {
                other_colour: 0x0000_6400,
                active_colour: 0xFF22_EF22,
                ..PanelPrefs::default()
            };
            assert_eq!(quest_tint(off, false), [0xff, 0xff, 0xff, 0x80]);
            assert_eq!(quest_tint(off, true), [0xff; 4]);
            let on = PanelPrefs {
                quest_colours: true,
                ..off
            };
            assert_eq!(quest_tint(on, true), [0x22, 0xef, 0x22, 0xff]);
            assert_eq!(quest_tint(on, false), [0xff; 4], "alpha 0: white");
            assert!(highlightable_kind(81, 13) && highlightable_kind(1, 10));
            assert!(!highlightable_kind(451, 8), "Gate of Anguish");
            assert!(!highlightable_kind(2, 2), "an explorable area");
        }
        assert_eq!(hud.take_hard_mode(), [true]);
        let tables = super::super::map_tables();
        assert_eq!(hud.world.tag_unlocked(tables), None, "the switch off");
        hud.world.show_all = true;
        let all = hud.world.tag_unlocked(tables).unwrap();
        assert!(all.len() >= tables.zones.len() && all.iter().all(|&u| u));
        assert_eq!(profession_colour(0), None);
        assert_eq!(profession_colour(1), Some(0xFFEE_AA33), "Warrior");
        assert_eq!(profession_colour(10), Some(0xFF77_77CC), "Dervish");
    }
}
