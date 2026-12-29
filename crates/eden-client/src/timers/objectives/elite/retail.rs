//! The elite sets' data against the retail files: the map ids by their
//! English names (the mission data table, the Tomb's first map's region
//! type), and the NPC lines the sets key on decoded from the archive.
//! `#[ignore]`: needs the game executable beside `EDEN_GAME_DAT`.

use super::{EXPLORABLE_ZONE, line, map};
use crate::retail_dat::{one, plain};
use crate::ui_missions::MissionNames;
use crate::ui_strings::{Language, StringKey, StringService, WireText};

/// `(map, words of its English name)`.
const MAPS: [(u32, &str); 9] = [
    (map::THE_FISSURE_OF_WOE, "Fissure of Woe"),
    (map::THE_UNDERWORLD, "Underworld"),
    (map::URGOZS_WARREN, "Urgoz"),
    (map::THE_DEEP, "Deep"),
    (map::THE_HALL_OF_HEROES, "Hall of Heroes"),
    (map::THE_COURTYARD, "Courtyard"),
    (map::SCARRED_EARTH, "Scarred Earth"),
    (map::THE_UNDERWORLD_PVP, "Underworld"),
    // The client names GWCA's `Domain_of_Anguish` "Gate of Anguish".
    (map::DOMAIN_OF_ANGUISH, "Anguish"),
];

/// `(units, words of the line)`: GWToolbox's comments name each line.
const LINES: [(&[u16], &str); 5] = [
    // The Fury's whole line (GWToolbox's comment's 5 units, its code's third).
    (
        &[0x8101, 0x273D, 0x98DB, 0xB91A, 0x47B8],
        "Ah, you have finally arrived",
    ),
    (&line::KANAXAI_R10, "You mortals may be here to defeat me"),
    (&line::KANAXAI_R12, "depths of the Jade Sea"),
    (&line::KANAXAI_R13, "I am Kanaxai"),
    (
        &line::KANAXAI_R15,
        "What gives you the right to enter my lair",
    ),
];

/// Lines GWToolbox does not name, or names past its count: printed only (a
/// prefix of a `0x8101` string does not decode alone).
const UNNAMED: [(&[u16], &str); 7] = [
    (&line::FURY, "fury"),
    (&line::TENDRILS, "tendrils"),
    (
        &[0x8101, 0x34C1, 0x9FA1, 0xED8F, 0x1BE4],
        "tendrils + 0x1BE4",
    ),
    (&line::CAVE_START, "cave start"),
    (&line::CAVE_END, "cave end"),
    (&line::DARKNESSES, "darknesses"),
    (&[0x8101, 0x273F], "zone 0x273F"),
];

fn decode(s: &mut StringService, units: &[u16]) -> String {
    let mut wire = units.to_vec();
    wire.push(0);
    let handle = s.submit_wire(WireText::from_wire(wire));
    one(s, StringKey::Wire(handle)).map_or_else(|e| format!("<{e}>"), |t| plain(&t))
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_elite_sets_maps_and_lines_match_the_retail_files() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let missions = MissionNames::open(&exe).expect("the mission table");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let mut wrong = Vec::new();
    for (m, words) in MAPS {
        let row = u16::try_from(m).expect("a map id");
        let name = missions.name_id(row).map_or_else(
            || "<no row>".to_owned(),
            |id| one(&mut s, StringKey::Id(id)).map_or_else(|e| format!("<{e}>"), |t| plain(&t)),
        );
        let kind = missions.kind_flags(row).map(|(k, _)| k);
        println!("map {m}: {name}, region type {kind:?}");
        if !name.contains(words) {
            wrong.push(format!("map {m}: {words} / {name}"));
        }
    }
    let tomb = u16::try_from(map::THE_UNDERWORLD_PVP).expect("a map id");
    if missions.kind_flags(tomb).map(|(k, _)| k) != Some(EXPLORABLE_ZONE) {
        wrong.push("the Tomb's first map is not an explorable zone".to_owned());
    }
    for (units, words) in LINES {
        let text = decode(&mut s, units);
        println!("{units:04x?}: {text}");
        if !text.contains(words) {
            wrong.push(format!("{units:04x?}: {words} / {text}"));
        }
    }
    for (units, what) in UNNAMED {
        println!("{what} {units:04x?}: {}", decode(&mut s, units));
    }
    assert!(wrong.is_empty(), "what differs: {wrong:#?}");
}

/// The doors each set keys on (`270`'s tag, one of a map's section-4 prop
/// tags).
fn door_sets() -> [(&'static str, Vec<u32>); 3] {
    use super::door::*;
    let urgoz = URGOZ_ZONES.iter().chain(&URGOZ_ZONE_11).copied().collect();
    let deep = vec![
        DEEP_ROOM_1_FIRST,
        DEEP_ROOM_1_SECOND,
        DEEP_ROOM_2_FIRST,
        DEEP_ROOM_2_SECOND,
        DEEP_ROOM_3_FIRST,
        DEEP_ROOM_3_SECOND,
        DEEP_ROOM_4_FIRST,
        DEEP_ROOM_4_SECOND,
        DEEP_ROOM_5,
        DEEP_ROOM_6,
        DEEP_ROOM_7,
        DEEP_ROOM_11,
    ];
    let doa = vec![
        DOA_FOUNDRY_ENTRANCE_R1,
        DOA_FOUNDRY_R1_R2,
        DOA_FOUNDRY_R2_R3,
        DOA_FOUNDRY_R3_R4,
        DOA_FOUNDRY_R4_R5,
        DOA_FOUNDRY_R5_BB,
        DOA_CITY_ENTRANCE,
        DOA_CITY_WALL,
        DOA_VEIL_360_LEFT,
        DOA_VEIL_360_MIDDLE,
        DOA_VEIL_360_RIGHT,
        DOA_VEIL_DERV,
        DOA_VEIL_RANGER,
        DOA_VEIL_TRENCH_NECRO,
        DOA_VEIL_TRENCH_MES,
        DOA_VEIL_TRENCH_ELE,
        DOA_VEIL_TRENCH_MONK,
        DOA_VEIL_TRENCH_GLOOM,
    ];
    [("Urgoz", urgoz), ("Deep", deep), ("DoA", doa)]
}

/// Every set's doors are prop tags of ONE map in the archive, the `DoA`'s in
/// GWToolbox's `DoA` map file. Each map's tags read from its `Props` chunk's
/// section 4 (`eden_assets::map::prop_lightmaps::tags`). `#[ignore]`: needs
/// `EDEN_GAME_DAT`.
#[test]
#[ignore = "requires the real Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_elite_sets_doors_are_one_maps_prop_tags() {
    use std::collections::{BTreeMap, BTreeSet};

    use eden_assets::map::{ChunkTag, MapChunks};
    use eden_container::legacy::LegacyArchive;

    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let mut archive = LegacyArchive::open_path(&dat).expect("Gw.dat");
    // Several file ids name one MFT slot: a slot's every id, its first read.
    let mut ids: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for r in archive.directory_records() {
        ids.entry(r.mft_index).or_default().push(r.file_id);
    }
    let mut maps: BTreeMap<u32, BTreeSet<u16>> = BTreeMap::new();
    let mut tagless = 0_usize;
    let firsts: Vec<(u32, u32)> = ids.iter().map(|(&slot, f)| (slot, f[0])).collect();
    for (slot, file_id) in firsts {
        let Ok(bytes) = archive.read_plain(file_id) else {
            continue;
        };
        if bytes.get(..4) != Some(&b"ffna"[..]) || bytes.get(4) != Some(&3) {
            continue;
        }
        let Ok(chunks) = MapChunks::parse(&bytes) else {
            continue;
        };
        let tags: BTreeSet<u16> = chunks
            .by_tag(ChunkTag::Props)
            .filter(|c| !c.id.is_path_table())
            .filter_map(|c| eden_assets::map::prop_lightmaps::tags(c.bytes).ok())
            .flatten()
            .map(|t| t.tag)
            .collect();
        if tags.is_empty() {
            tagless += 1;
        }
        maps.insert(slot, tags);
    }
    println!("{} maps, {tagless} without tags", maps.len());
    let doa_slot = archive.find_mft_index(super::DOA_MAP_FILE);
    println!(
        "GWToolbox's DoA map file {}: slot {doa_slot:?}",
        super::DOA_MAP_FILE
    );
    let names = |slot: &u32| ids.get(slot).cloned().unwrap_or_default();
    let mut wrong = Vec::new();
    for (set, doors) in door_sets() {
        let doors: Vec<u16> = doors
            .iter()
            .map(|&d| u16::try_from(d).expect("a u16 tag"))
            .collect();
        let holders: Vec<u32> = maps
            .iter()
            .filter(|(_, tags)| doors.iter().all(|d| tags.contains(d)))
            .map(|(&f, _)| f)
            .collect();
        for d in &doors {
            let n = maps.values().filter(|t| t.contains(d)).count();
            println!("{set} door {d}: in {n} maps");
        }
        let best = maps
            .values()
            .map(|t| doors.iter().filter(|d| t.contains(d)).count())
            .max()
            .unwrap_or(0);
        let mut bests = Vec::new();
        for (slot, t) in maps
            .iter()
            .filter(|(_, t)| doors.iter().filter(|d| t.contains(d)).count() == best)
        {
            let missing: Vec<u16> = doors.iter().copied().filter(|d| !t.contains(d)).collect();
            println!(
                "{set}: slot {slot} (file ids {:?}) holds {best} of {}, missing {missing:?}",
                names(slot),
                doors.len()
            );
            bests.push((*slot, missing));
        }
        // One map holds every door but the ones no map has.
        let absent: Vec<u16> = doors
            .iter()
            .copied()
            .filter(|d| maps.values().all(|t| !t.contains(d)))
            .collect();
        // GWToolbox's third Urgoz zone-11 door names no prop of this archive.
        let known_absent: &[u16] = if set == "Urgoz" { &[53071] } else { &[] };
        if absent != known_absent || bests.iter().any(|(_, m)| *m != absent) {
            wrong.push(format!("{set}: {bests:?}, absent {absent:?}"));
        }
        // The DoA's doors are in two maps, one of them GWToolbox's file.
        if set == "DoA" {
            if !bests.iter().any(|(s, _)| Some(*s) == doa_slot) {
                wrong.push(format!("DoA not in {}: {bests:?}", super::DOA_MAP_FILE));
            }
        } else if bests.len() != 1 {
            wrong.push(format!("{set}: not one map, {bests:?}"));
        }
        println!("{set}: all {} doors in slots {holders:?}", doors.len());
    }
    assert!(wrong.is_empty(), "what differs: {wrong:#?}");
}
