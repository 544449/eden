//! GWToolbox's `/title` and `/settitle` (`Modules/ChatCommands.cpp`
//! `CmdReapplyTitle` 2885-2921, both words `{L"settitle", …}`, `{L"title", …}`
//! 2016-2017) and `GetTitlesForMap` (`Utils/ToolboxUtils.cpp` 108-185).
//!
//! | GWToolbox / GWCA | Eden |
//! |---|---|
//! | `default_title_id` (`ChatCommands.h` 31: `Lightbringer`), `CMDTITLE_KEEP_CURRENT` `0xfffe`, `CMDTITLE_REMOVE_CURRENT` `0xffff` (66-67) | `EdenPref::TitleCommandDefault`, [`KEEP_CURRENT`], [`REMOVE_CURRENT`] |
//! | `GetTitleForMap(map)`: the first of `GetTitlesForMap` — a map list, then the region, then the continent | [`title_for_map`] |
//! | `GW::PlayerMgr::GetActiveTitleId` | the caller's (the title whose tier my displayed tier is, `crate::titles::TitleBook`) |
//! | `RemoveActiveTitle` / `SetActiveTitle(title)` | `CtoS 89 SetTitleNone` / `CtoS 88 SetTitle {title}` ([`Plan`]) |
//!
//! GWCA's `TitleID`, `Region` and `Continent` numbers (`Constants.h` 236-253,
//! `GameEntities/Map.h` 25-88) and the `MapID`s (`Constants/Maps.h`, its enum
//! order) are transcribed.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT) / GWCA. The numbers
//! above (titles, regions, continents, the map list's 27 ids) are the same
//! values `crate::title_track` holds.

#[cfg(test)]
mod tests;

/// `CMDTITLE_KEEP_CURRENT`.
pub const KEEP_CURRENT: u32 = 0xfffe;
/// `CMDTITLE_REMOVE_CURRENT`.
pub const REMOVE_CURRENT: u32 = 0xffff;

/// GWCA `TitleID`s the map rule names, and the last valid one.
pub mod title {
    /// `Kurzick`.
    pub const KURZICK: u32 = 5;
    /// `Luxon`.
    pub const LUXON: u32 = 6;
    /// `Sunspear`.
    pub const SUNSPEAR: u32 = 17;
    /// `Lightbringer`: `default_title_id`'s default.
    pub const LIGHTBRINGER: u32 = 20;
    /// `Asuran`.
    pub const ASURAN: u32 = 38;
    /// `Deldrimor`.
    pub const DELDRIMOR: u32 = 39;
    /// `Vanguard`.
    pub const VANGUARD: u32 = 40;
    /// `Norn`.
    pub const NORN: u32 = 41;
    /// `Codex`, the last (`title_id > Codex` is "Invalid `title_id`").
    pub const CODEX: u32 = 47;
}

/// GWCA `Region`s the rule reads.
mod region {
    pub(super) const ASCALON: u32 = 2;
    pub(super) const KURZICK: u32 = 9;
    pub(super) const LUXON: u32 = 10;
    pub(super) const DESOLATION: u32 = 14;
    pub(super) const DOMAIN_OF_ANGUISH: u32 = 16;
    pub(super) const TARNISHED_COAST: u32 = 17;
    pub(super) const FAR_SHIVERPEAKS: u32 = 19;
    pub(super) const CHARR_HOMELANDS: u32 = 20;
}

/// GWCA `Continent`s the rule reads.
mod continent {
    pub(super) const ELONA: u32 = 4;
    pub(super) const REALM_OF_TORMENT: u32 = 5;
}

/// `GetTitlesForMap`'s map list (`ToolboxUtils.cpp` 112-149), GWCA `MapID`s.
const MAP_TITLES: [(u32, u32); 27] = [
    (307, title::LUXON),        // The_Deep
    (266, title::KURZICK),      // Urgozs_Warren
    (673, title::DELDRIMOR),    // A_Time_for_Heroes
    (652, title::DELDRIMOR),    // Central_Transfer_Chamber_outpost
    (670, title::DELDRIMOR),    // Destructions_Depths_Level_1
    (671, title::DELDRIMOR),    // Destructions_Depths_Level_2
    (672, title::DELDRIMOR),    // Destructions_Depths_Level_3
    (617, title::DELDRIMOR),    // Ravens_Point_Level_1
    (618, title::DELDRIMOR),    // Ravens_Point_Level_2
    (619, title::DELDRIMOR),    // Ravens_Point_Level_3
    (37, title::DELDRIMOR),     // Glints_Challenge_mission
    (655, title::DELDRIMOR),    // A_Gate_Too_Far_Level_1
    (656, title::DELDRIMOR),    // A_Gate_Too_Far_Level_2
    (657, title::DELDRIMOR),    // A_Gate_Too_Far_Level_3
    (768, title::DELDRIMOR),    // A_Gate_Too_Far_mission
    (658, title::DELDRIMOR),    // The_Elusive_Golemancer_Level_1
    (659, title::DELDRIMOR),    // The_Elusive_Golemancer_Level_2
    (660, title::DELDRIMOR),    // The_Elusive_Golemancer_Level_3
    (769, title::DELDRIMOR),    // The_Elusive_Golemancer_mission
    (760, title::DELDRIMOR),    // Genius_Operated_Living_Enchanted_Manifestation_mission
    (435, title::LIGHTBRINGER), // Grand_Court_of_Sebelkeh
    (560, title::VANGUARD),     // Cathedral_of_Flames_Level_1
    (567, title::VANGUARD),     // Cathedral_of_Flames_Level_2
    (568, title::VANGUARD),     // Cathedral_of_Flames_Level_3
    (573, title::VANGUARD),     // Rragars_Menagerie_Level_1
    (574, title::VANGUARD),     // Rragars_Menagerie_Level_2
    (575, title::VANGUARD),     // Rragars_Menagerie_Level_3
];

/// `GetTitleForMap(map)`: the map's title, `None` for `TitleID::None`.
/// `area` is the map's `(region, continent)` from the mission table, `None`
/// without a row (`GetMapInfo` fails).
#[must_use]
pub fn title_for_map(map: u32, area: Option<(u32, u32)>) -> Option<u32> {
    if let Some(&(_, t)) = MAP_TITLES.iter().find(|(m, _)| *m == map) {
        return Some(t);
    }
    let (region, continent) = area?;
    match region {
        region::TARNISHED_COAST => return Some(title::ASURAN),
        region::FAR_SHIVERPEAKS => return Some(title::NORN),
        region::ASCALON | region::CHARR_HOMELANDS => return Some(title::VANGUARD),
        region::DOMAIN_OF_ANGUISH | region::DESOLATION => return Some(title::LIGHTBRINGER),
        // `{Kurzick, Luxon}`: the first.
        region::KURZICK | region::LUXON => return Some(title::KURZICK),
        _ => {}
    }
    match continent {
        continent::ELONA => Some(title::SUNSPEAR),
        continent::REALM_OF_TORMENT => Some(title::LIGHTBRINGER),
        _ => None,
    }
}

/// `/title [title_id]`'s argument: `None` with none, `Some(None)` for one
/// that is not a number (GWToolbox's "Syntax: /title `title_id`").
#[must_use]
pub fn parse(args: &[String]) -> Option<Option<u32>> {
    args.first().map(|a| crate::qol::dialog::parse_uint(a, 10))
}

/// What `CmdReapplyTitle` sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// `RemoveActiveTitle` first (`CtoS 89`): a title is active.
    pub remove: bool,
    /// `SetActiveTitle(title)` (`CtoS 88`), or nothing.
    pub set: Option<u32>,
    /// "Invalid `title_id` %d": nothing is set.
    pub invalid: Option<u32>,
}

/// `CmdReapplyTitle` after its syntax check: `typed` the argument, `default`
/// `default_title_id`, `map_title` [`title_for_map`] (read only without an
/// argument, once the map is ready), `current` the active title. `None` when
/// the map is not ready and nothing was typed (it returns).
#[must_use]
pub fn plan(
    typed: Option<u32>,
    default: u32,
    (map_ready, map_title): (bool, Option<u32>),
    current: Option<u32>,
) -> Option<Plan> {
    let mut title_id = if let Some(t) = typed {
        t
    } else {
        if !map_ready {
            return None;
        }
        map_title.unwrap_or(default)
    };
    if title_id == KEEP_CURRENT
        && let Some(c) = current
    {
        title_id = c;
    }
    let remove = current.is_some();
    Some(match title_id {
        REMOVE_CURRENT => Plan {
            remove,
            set: None,
            invalid: None,
        },
        t if t > title::CODEX => Plan {
            remove,
            set: None,
            invalid: Some(t),
        },
        t => Plan {
            remove,
            set: Some(t),
            invalid: None,
        },
    })
}
