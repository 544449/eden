//! GWToolbox's elite capture locations on the world map (OURS: the client
//! has none): which rows of its boss table show, the marker's size and the
//! hover text's parts.
//!
//! Source: rules transcribed from GWToolbox++
//! `GWToolboxdll/Widgets/WorldMapWidget.cpp` (e49e6ad6f):
//! `DrawBossLocationOnWorldMap`, `BossInfo`, and the settings
//! `show_any_elite_capture_locations`, `show_elite_capture_locations_val`,
//! `show_elite_capture_locations_campaign_val`, `hide_captured_elites`
//! (`WorldMapWidget.h`). GWCA names are labels only.
//!
//! `color_elite_icons_by_profession` ([`profession_colour`],
//! [`Settings::profession_colours`]). Not built: `EliteBossLocationContextMenu`.

use crate::options::EdenPref;

pub use super::elite_bosses::ELITE_BOSSES;

/// One `EliteBossLocation`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EliteBoss {
    /// `skill_id`.
    pub skill: u16,
    /// `boss_name` (English, as theirs).
    pub name: &'static str,
    /// `map_id`.
    pub map: u16,
    /// `coords`, world-map units; empty: stacked beside the map's own icon
    /// (dungeons and the Realm of Torment have no area on the world map).
    pub coords: &'static [[f32; 2]],
    /// `note`.
    pub note: Option<&'static str>,
}

/// `show_elite_capture_locations[11]`: a bit per profession id.
pub const PROFESSIONS_ALL: u32 = 0x7ff;
/// `show_elite_capture_locations_campaign[4]`: core, Prophecies, Factions,
/// Nightfall.
pub const CAMPAIGNS_ALL: u32 = 0xf;
/// The campaigns the filter knows; a later one always shows.
const CAMPAIGNS: u32 = 4;
/// The marker's side zoomed out and zoomed in (`std::lerp(16, 32, zoom)`).
const SIDE: [f32; 2] = [16.0, 32.0];

/// The four settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// `show_any_elite_capture_locations` (default off).
    pub show: bool,
    /// `show_elite_capture_locations_val`.
    pub professions: u32,
    /// `show_elite_capture_locations_campaign_val`.
    pub campaigns: u32,
    /// `hide_captured_elites` (default off).
    pub hide_captured: bool,
    /// `color_elite_icons_by_profession` (default on).
    pub profession_colours: bool,
}

/// `AgentAppearanceWindow::default_profession_colors`
/// (ARGB, profession id order: none, then Warrior … Dervish), the
/// colours `GetProfessionColor` gives with GWToolbox's default rules.
pub const PROFESSION_COLOURS: [u32; 11] = [
    0xFF66_6666,
    0xFFEE_AA33,
    0xFF55_AA00,
    0xFF44_44BB,
    0xFF00_AA55,
    0xFF88_00AA,
    0xFFBB_3333,
    0xFFAA_0088,
    0xFF00_AAAA,
    0xFF99_6600,
    0xFF77_77CC,
];

/// The frame colour of a marker for a skill of
/// `profession` (`DrawBossLocationOnWorldMap`'s `prof_color`): `None` for no
/// profession or one past the table (GWToolbox: no frame).
#[must_use]
pub fn profession_colour(profession: u8) -> Option<u32> {
    if profession == 0 {
        return None;
    }
    PROFESSION_COLOURS.get(usize::from(profession)).copied()
}

impl Settings {
    /// The settings out of the prefs.
    pub fn from_prefs(get: impl Fn(EdenPref) -> u32) -> Self {
        Self {
            show: get(EdenPref::WorldMapEliteLocations) != 0,
            professions: get(EdenPref::WorldMapEliteProfessions),
            campaigns: get(EdenPref::WorldMapEliteCampaigns),
            hide_captured: get(EdenPref::WorldMapEliteHideCaptured) != 0,
            profession_colours: get(EdenPref::WorldMapEliteProfColours) != 0,
        }
    }

    /// `hide_captured_elites`' test of one skill
    /// (`DrawBossLocationOnWorldMap`, `WorldMapWidget.cpp` 625-638). A skill
    /// of the character's primary or secondary profession (`own_profession`)
    /// is captured when learnt (`GetIsSkillLearnt`). Any other is captured
    /// when the character's Completion record has it
    /// (`CompletionWindow::IsSkillUnlocked`: the record's kept
    /// `unlocked_character_skills` bits), and - their rule without a record
    /// (`record` `None`) - always, so its marker hides.
    #[must_use]
    pub const fn captured(own_profession: bool, learnt: bool, record: Option<bool>) -> bool {
        if own_profession {
            learnt
        } else {
            match record {
                Some(kept) => kept,
                None => true,
            }
        }
    }

    /// [`Self::shows`], less a skill the character has learnt (`learnt`,
    /// `GW::SkillbarMgr::GetIsSkillLearnt`) while `hide_captured_elites` is
    /// on.
    #[must_use]
    pub fn shows_skill(self, profession: u8, campaign: u32, learnt: bool) -> bool {
        self.shows(profession, campaign) && !(self.hide_captured && learnt)
    }

    /// `DrawBossLocationOnWorldMap`'s tests for a skill of `profession` and
    /// `campaign`; the caller keeps the rows whose map is on the shown
    /// continent (`map_info->continent == world_map_context->continent`).
    #[must_use]
    pub fn shows(self, profession: u8, campaign: u32) -> bool {
        self.show
            && self
                .professions
                .checked_shr(u32::from(profession))
                .unwrap_or(0)
                & 1
                != 0
            && (campaign >= CAMPAIGNS || self.campaigns.checked_shr(campaign).unwrap_or(0) & 1 != 0)
    }
}

/// The marker's side, frame units, at zoom `blend` (0 out, 1 in).
#[must_use]
pub fn icon_side(blend: f32) -> f32 {
    let [out, zoomed] = SIDE;
    (zoomed - out).mul_add(blend.clamp(0.0, 1.0), out)
}

/// The client string "Mission".
const MISSION: u32 = 70148;
/// The client string "Challenge Mission".
const CHALLENGE_MISSION: u32 = 820;

/// `BossInfo`'s word in brackets after the map's name by its mission type, a
/// client string id: "Mission" for the client's missions (14 mission area, 6 faction
/// challenge, 5 mission outpost, 17 Eye of the North mission; GWToolbox
/// tests 5, 6 and 17 only; Eden matches the client); "Challenge Mission" for 9 (GWToolbox: "Challenge").
#[must_use]
pub const fn map_suffix(kind: u32) -> Option<u32> {
    match kind {
        5 | 6 | 14 | 17 => Some(MISSION),
        9 => Some(CHALLENGE_MISSION),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eden matches the client: a boss in a mission area (the
    /// client's 14) is shown "(Mission)", as in a mission outpost (5), a
    /// faction challenge (6) or an Eye of the North mission (17). Catches a
    /// return to GWToolbox's 5 / 6 / 17.
    #[test]
    fn a_mission_area_is_suffixed_mission() {
        for kind in [5, 6, 14, 17] {
            assert_eq!(map_suffix(kind), Some(MISSION), "{kind}");
        }
        assert_eq!(map_suffix(9), Some(CHALLENGE_MISSION));
        assert_eq!(map_suffix(2), None);
    }

    /// The table and the filter. Catches a generator slip (an id out of range,
    /// a coordinate outside the `u16` range), and a filter that ignores its
    /// switch or masks.
    #[test]
    fn the_rows_are_sane_and_the_filter_filters() {
        assert_eq!(ELITE_BOSSES.len(), 926);
        for b in &ELITE_BOSSES {
            assert!(b.skill != 0 && b.map != 0 && !b.name.is_empty(), "{b:?}");
            for [x, y] in b.coords {
                assert!(
                    (0.0..=65535.0).contains(x) && (0.0..=65535.0).contains(y),
                    "{b:?}"
                );
            }
        }
        // Prepared Shot (1465) in Ice Cliff Chasms (499), their first row.
        assert_eq!((ELITE_BOSSES[0].skill, ELITE_BOSSES[0].map), (1465, 499));
        let all = Settings {
            show: true,
            professions: PROFESSIONS_ALL,
            campaigns: CAMPAIGNS_ALL,
            hide_captured: false,
            profession_colours: false,
        };
        assert!(all.shows(2, 4), "Eye of the North has no switch");
        assert!(!Settings { show: false, ..all }.shows(2, 1));
        assert!(
            !Settings {
                professions: !(1 << 2),
                ..all
            }
            .shows(2, 1)
        );
        assert!(
            !Settings {
                campaigns: !(1 << 1),
                ..all
            }
            .shows(2, 1)
        );
        assert!((icon_side(0.5) - 24.0).abs() < 1e-6);
    }

    /// `hide_captured_elites` drops a learnt elite's
    /// marker and nothing else; off, a learnt one shows.
    #[test]
    fn hide_captured_drops_a_learnt_elite() {
        let on = Settings {
            show: true,
            professions: PROFESSIONS_ALL,
            campaigns: CAMPAIGNS_ALL,
            hide_captured: true,
            profession_colours: false,
        };
        let off = Settings {
            hide_captured: false,
            ..on
        };
        assert!(!on.shows_skill(2, 1, true), "learnt: hidden");
        assert!(on.shows_skill(2, 1, false), "not learnt: shown");
        assert!(off.shows_skill(2, 1, true), "the switch off: shown");
        assert!(!Settings { show: false, ..off }.shows_skill(2, 1, false));
    }

    /// An own-profession elite is captured by learning it
    /// (the record is not asked); another by the Completion record, and
    /// with no record it counts as captured (GWToolbox hides it).
    #[test]
    fn another_profession_s_elite_is_captured_by_the_record() {
        assert!(Settings::captured(true, true, None));
        assert!(
            !Settings::captured(true, false, Some(true)),
            "own: learnt only"
        );
        assert!(Settings::captured(false, false, Some(true)));
        assert!(
            !Settings::captured(false, true, Some(false)),
            "other: the record only"
        );
        assert!(Settings::captured(false, false, None), "no record: hidden");
    }
}
