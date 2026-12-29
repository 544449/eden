//! The faction maps against the retail executable: each mission row's own name
//! (the archive's English text). `#[ignore]`: needs the game executable beside
//! `EDEN_GAME_DAT`.

use super::{KURZICK_MAPS, LUXON_MAPS};
use crate::retail_dat::{one, plain};
use crate::ui_missions::MissionNames;
use crate::ui_strings::{Language, StringKey, StringService};

/// Each map with the words its English name holds, in the lists' order.
const NAMES: [(u32, &str); 10] = [
    (LUXON_MAPS[0], "The Deep"),
    (LUXON_MAPS[1], "Jade Quarry"),
    (LUXON_MAPS[2], "Fort Aspenwood"),
    (LUXON_MAPS[3], "Zos Shivros Channel"),
    (LUXON_MAPS[4], "Aurios Mines"),
    (KURZICK_MAPS[0], "Urgoz"),
    (KURZICK_MAPS[1], "Jade Quarry"),
    (KURZICK_MAPS[2], "Fort Aspenwood"),
    (KURZICK_MAPS[3], "Altrumm Ruins"),
    (KURZICK_MAPS[4], "Amatz Basin"),
];

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_faction_maps_name_their_maps_in_the_retail_exe() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let missions = MissionNames::open(&exe).expect("the mission table");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let mut wrong = Vec::new();
    for (map, words) in NAMES {
        let id = u16::try_from(map)
            .ok()
            .and_then(|m| missions.name_id(m))
            .expect("a named row");
        let name = one(&mut s, StringKey::Id(id)).map_or_else(|e| format!("<{e}>"), |t| plain(&t));
        println!("map {map}: {name}");
        if !name.contains(words) {
            wrong.push((map, words, name));
        }
    }
    assert!(wrong.is_empty(), "maps whose name differs: {wrong:?}");
}
