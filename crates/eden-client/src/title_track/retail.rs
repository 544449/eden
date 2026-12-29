//! The title tracker's ids against the retail executable: each title's own name,
//! each map's, and the region and continent of maps whose names place them.
//! `#[ignore]`: needs the game executable beside `EDEN_GAME_DAT`.

use super::{continent, map, region, title};
use crate::retail_dat::{one, plain};
use crate::skill::SkillData;
use crate::ui_missions::MissionNames;
use crate::ui_strings::{Language, StringKey, StringService};

/// Each title with words its English name holds.
const TITLES: [(u32, &str); 48] = [
    (title::HERO, "Hero"),
    (title::TYRIAN_CARTO, "Tyria Exploration"),
    (title::CANTHAN_CARTO, "Cantha Exploration"),
    (title::GLADIATOR, "Gladiator"),
    (title::CHAMPION, "Champion"),
    (title::KURZICK, "Kurzick"),
    (title::LUXON, "Luxon"),
    (title::DRUNKARD, "Drunkard"),
    (title::DEPRECATED_SKILL_HUNTER, "Skill Hunter"),
    (title::SURVIVOR, "Survivor"),
    (title::KOABD, "Big Deal"),
    (title::DEPRECATED_TREASURE_HUNTER, "Treasure Hunter"),
    (title::DEPRECATED_WISDOM, "Wisdom"),
    (title::PROTECTOR_TYRIA, "Tyrian Protector"),
    (title::PROTECTOR_CANTHA, "Canthan Protector"),
    (title::LUCKY, "Lucky"),
    (title::UNLUCKY, "Unlucky"),
    (title::SUNSPEAR, "Sunspear"),
    (title::ELONIAN_CARTO, "Elona Exploration"),
    (title::PROTECTOR_ELONA, "Elonian Protector"),
    (title::LIGHTBRINGER, "Lightbringer"),
    (title::LDOA, "Defender of Ascalon"),
    (title::COMMANDER, "Commander"),
    (title::GAMER, "Gamer"),
    (title::SKILL_HUNTER_TYRIA, "Tyrian Skill Hunter"),
    (title::VANQUISHER_TYRIA, "Tyrian Vanquisher"),
    (title::SKILL_HUNTER_CANTHA, "Canthan Skill Hunter"),
    (title::VANQUISHER_CANTHA, "Canthan Vanquisher"),
    (title::SKILL_HUNTER_ELONA, "Elonian Skill Hunter"),
    (title::VANQUISHER_ELONA, "Elonian Vanquisher"),
    (title::LEGENDARY_CARTO, "Legendary Cartographer"),
    (title::LEGENDARY_GUARDIAN, "Legendary Guardian"),
    (title::LEGENDARY_SKILL_HUNTER, "Legendary Skill Hunter"),
    (title::LEGENDARY_VANQUISHER, "Legendary Vanquisher"),
    (title::SWEETS, "Sweet Tooth"),
    (title::GUARDIAN_TYRIA, "Tyria Guardian"),
    (title::GUARDIAN_CANTHA, "Cantha Guardian"),
    (title::GUARDIAN_ELONA, "Elona Guardian"),
    (title::ASURAN, "Asura"),
    (title::DELDRIMOR, "Deldrimor"),
    (title::VANGUARD, "Vanguard"),
    (title::NORN, "Norn"),
    (title::MASTER_OF_THE_NORTH, "Master of the North"),
    (title::PARTY, "Party Animal"),
    (title::ZAISHEN, "Zaishen"),
    (title::TREASURE_HUNTER, "Treasure Hunter"),
    (title::WISDOM, "Wisdom"),
    (title::CODEX, "Codex"),
];

/// `GetTitlesForMap`'s named maps with words their English names hold.
const MAPS: [(u32, &str); 35] = [
    (map::THE_DEEP, "The Deep"),
    (map::URGOZS_WARREN, "Urgoz"),
    (map::DELDRIMOR[0], "A Time for Heroes"),
    (map::DELDRIMOR[1], "Central Transfer Chamber"),
    (map::DELDRIMOR[2], "Destruction"),
    (map::DELDRIMOR[3], "Destruction"),
    (map::DELDRIMOR[4], "Destruction"),
    (map::DELDRIMOR[5], "Raven"),
    (map::DELDRIMOR[6], "Raven"),
    (map::DELDRIMOR[7], "Raven"),
    (map::DELDRIMOR[8], "Glint"),
    (map::DELDRIMOR[9], "A Gate Too Far"),
    (map::DELDRIMOR[10], "A Gate Too Far"),
    (map::DELDRIMOR[11], "A Gate Too Far"),
    (map::DELDRIMOR[12], "A Gate Too Far"),
    (map::DELDRIMOR[13], "Elusive Golemancer"),
    (map::DELDRIMOR[14], "Elusive Golemancer"),
    (map::DELDRIMOR[15], "Elusive Golemancer"),
    (map::DELDRIMOR[16], "Elusive Golemancer"),
    (map::DELDRIMOR[17], "Genius Operated"),
    (map::GRAND_COURT_OF_SEBELKEH, "Grand Court of Sebelkeh"),
    (map::LIGHTBRINGER[0], "Turai's Procession"),
    (map::LIGHTBRINGER[1], "Jennur's Horde"),
    (map::LIGHTBRINGER[2], "Nundu Bay"),
    (map::LIGHTBRINGER[3], "Dzagonur Bastion"),
    (map::LIGHTBRINGER[4], "Yatendi Canyons"),
    (map::LIGHTBRINGER[5], "Vehtendi Valley"),
    (map::LIGHTBRINGER[6], "Forum Highlands"),
    (map::LIGHTBRINGER[7], "The Mirror of Lyss"),
    (map::VANGUARD[0], "Cathedral of Flames"),
    (map::VANGUARD[1], "Cathedral of Flames"),
    (map::VANGUARD[2], "Cathedral of Flames"),
    (map::VANGUARD[3], "Rragar"),
    (map::VANGUARD[4], "Rragar"),
    (map::VANGUARD[5], "Rragar"),
];

/// Maps whose names place them in a region: `(map, words, region)` (GWCA
/// `MapID`s; the name is the check).
const REGIONS: [(u16, &str, u32); 8] = [
    (640, "Rata Sum", region::TARNISHED_COAST),
    (675, "Boreal Station", region::FAR_SHIVERPEAKS),
    (81, "Ascalon City", region::ASCALON),
    (648, "Doomlore Shrine", region::CHARR_HOMELANDS),
    (478, "Gate of Desolation", region::DESOLATION),
    (474, "Gate of Anguish", region::DOMAIN_OF_ANGUISH),
    (77, "House zu Heltzer", region::KURZICK),
    (193, "Cavalon", region::LUXON),
];

/// Maps whose names place them on a continent.
const CONTINENTS: [(u16, &str, u32); 2] = [
    (449, "Kamadan", continent::ELONA),
    (450, "Gate of Torment", continent::REALM_OF_TORMENT),
];

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_title_tracker_ids_name_their_titles_and_maps_in_the_retail_exe() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let data = SkillData::from_exe(&exe).expect("the skill tables");
    let missions = MissionNames::open(&exe).expect("the mission table");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let mut name =
        |id: u32| one(&mut s, StringKey::Id(id)).map_or_else(|e| format!("<{e}>"), |t| plain(&t));
    let mut wrong = Vec::new();
    for (t, words) in TITLES {
        let got = u8::try_from(t)
            .ok()
            .and_then(|t| data.title_name_id(t))
            .map_or_else(|| "<no row>".to_owned(), &mut name);
        println!("title {t}: {got}");
        if !got.contains(words) {
            wrong.push(format!("title {t}: {words} / {got}"));
        }
    }
    let map_name = |m: u16| missions.name_id(m);
    for (m, words) in MAPS {
        let got = u16::try_from(m)
            .ok()
            .and_then(map_name)
            .map_or_else(|| "<no row>".to_owned(), &mut name);
        println!("map {m}: {got}");
        if !got.contains(words) {
            wrong.push(format!("map {m}: {words} / {got}"));
        }
    }
    for (m, words, r) in REGIONS {
        let got = map_name(m).map_or_else(|| "<no row>".to_owned(), &mut name);
        let at = missions.region(m);
        println!("map {m}: {got}, region {at:?}");
        if !got.contains(words) || at != Some(r) {
            wrong.push(format!("region of {m}: {words} {r} / {got} {at:?}"));
        }
    }
    for (m, words, c) in CONTINENTS {
        let got = map_name(m).map_or_else(|| "<no row>".to_owned(), &mut name);
        let at = missions.continent(m);
        println!("map {m}: {got}, continent {at:?}");
        if !got.contains(words) || at != Some(c) {
            wrong.push(format!("continent of {m}: {words} {c} / {got} {at:?}"));
        }
    }
    assert!(wrong.is_empty(), "ids whose names differ: {wrong:#?}");
}
