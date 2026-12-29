//! The completion prompt's table columns against the retail executable:
//! the campaign, continent and region type of maps whose names place them, and
//! the Tomb's id. `#[ignore]`: needs the game executable beside
//! `EDEN_GAME_DAT`.

use super::{
    CAMPAIGN_EYE_OF_THE_NORTH, CONTINENT_BATTLE_ISLES, TOMB_OF_THE_PRIMEVAL_KINGS, region_type,
};
use crate::retail_dat::{one, plain};
use crate::ui_missions::MissionNames;
use crate::ui_strings::{Language, StringKey, StringService};

/// `(map, words of its English name, campaign, continent, region type)`;
/// `None` where the column is not asserted.
type Row = (u16, &'static str, Option<u32>, Option<u32>, Option<u32>);

/// GWCA `Campaign` / `Continent` / `RegionType` values the names imply.
const ROWS: [Row; 9] = [
    (81, "Ascalon City", Some(1), Some(0), None),
    (77, "House zu Heltzer", Some(2), Some(2), None),
    (449, "Kamadan", Some(3), Some(4), None),
    (
        675,
        "Boreal Station",
        Some(CAMPAIGN_EYE_OF_THE_NORTH),
        None,
        None,
    ),
    (
        28,
        "Great Northern Wall",
        Some(1),
        None,
        Some(region_type::MISSION_OUTPOST),
    ),
    (
        34,
        "Fissure of Woe",
        None,
        Some(CONTINENT_BATTLE_ISLES),
        Some(region_type::EXPLORABLE_ZONE),
    ),
    (
        72,
        "Underworld",
        None,
        Some(CONTINENT_BATTLE_ISLES),
        Some(region_type::EXPLORABLE_ZONE),
    ),
    (266, "Urgoz", None, None, Some(region_type::ELITE_MISSION)),
    (TOMB, "Tomb of the Primeval Kings", None, None, None),
];

/// [`TOMB_OF_THE_PRIMEVAL_KINGS`] as a table index.
#[allow(clippy::cast_possible_truncation, reason = "82 fits")]
const TOMB: u16 = TOMB_OF_THE_PRIMEVAL_KINGS as u16;

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_prompt_s_columns_match_named_maps_in_the_retail_exe() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let missions = MissionNames::open(&exe).expect("the mission table");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let mut wrong = Vec::new();
    for (m, words, campaign, continent, kind) in ROWS {
        let name = missions.name_id(m).map_or_else(
            || "<no row>".to_owned(),
            |id| one(&mut s, StringKey::Id(id)).map_or_else(|e| format!("<{e}>"), |t| plain(&t)),
        );
        let got = (
            missions.chapter(m),
            missions.continent(m),
            missions.kind_flags(m).map(|(k, _)| k),
        );
        println!("map {m}: {name}, campaign/continent/type {got:?}");
        let ok = name.contains(words)
            && campaign.is_none_or(|c| got.0 == Some(c))
            && continent.is_none_or(|c| got.1 == Some(c))
            && kind.is_none_or(|k| got.2 == Some(k));
        if !ok {
            wrong.push(format!(
                "map {m}: {words} {campaign:?} {continent:?} {kind:?} / {name} {got:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "columns that differ: {wrong:#?}");
}
