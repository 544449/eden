//! The skill and map ids and item-type values Eden took through GWCA-named
//! constants (directly or via GWToolbox++), checked against the client's own
//! names (a number that matches its name is fine).
//!
//! Each id is looked up in the client's table — skills in the skill data table
//! (the record's `name_id`), maps in the mission table
//! (`MissionNames`), item types in the item type table (the type name word,
//! `use_tool::ITEM_TYPES`) — and its string is read from the string tables.
//! Item model ids have no client table (the wire carries the id and the name):
//! they are checked against the names in item logs (`EDEN_ITEM_LOGS`,
//! `*.items.jsonl` rows), and an id no log holds is listed, not failed.
//! `RegionType` and `Campaign` values are checked through client-named maps
//! that carry them. Hero ids are checked by the hero table's names, attribute
//! ids by the attrib's names and professions, title ids by the title table's
//! names. The expected names are plain English as the client shows them; the
//! comparison keeps letters and digits only, lower-cased, and asks the client's
//! name to begin with the expected one. A mismatch is a finding.
//!
//! Retail-gated: `EDEN_GAME_DAT` (the game executable beside it), and `EDEN_ITEM_LOGS` for
//! the model ids. Without them the tests print `SKIPPED -- NOT A PASS`;
//! `EDEN_REQUIRE_GAME_DAT=1` makes that a failure.
//!
//! Eden-original.

use crate::retail_dat::{letters as norm, one, plain};
use crate::skill::{SkillData, SkillId};
use crate::ui_missions::MissionNames;
use crate::ui_strings::{Language, StringKey, StringService};

/// The skill ids, by the file that holds them.
const SKILLS: &[(u32, &str)] = &[
    // spirit_track.rs
    (871, "Shadowsong"),
    (1247, "Pain"),
    (921, "Dissonance"),
    (923, "Disenchantment"),
    (1253, "Bloodsong"),
    (1255, "Wanderlust"),
    (1745, "Anguish"),
    (1734, "Gaze of Fury"),
    (2110, "Vampirism"),
    (1239, "Signet of Spirits"),
    // timers.rs
    (464, "Edge of Extinction"),
    (475, "Quickening Zephyr"),
    (1288, "Aspect of Exhaustion"),
    (1295, "Aspect of Depletion"),
    (1298, "Scorpion Aspect"),
    (997, "Famine"),
    (468, "Symbiosis"),
    (463, "Winnowing"),
    (911, "Union"),
    (982, "Shelter"),
    (1249, "Displacement"),
    (1251, "Life"),
    (981, "Recuperation"),
    (2422, "Winds"),
    (471, "Frozen Soil"),
    // qol/party_names.rs
    (52, "Panic"),
    (55, "Fevered Dreams"),
    (114, "Aura of the Lich"),
    (121, "Spiteful Spirit"),
    (266, "Peace and Harmony"),
    (381, "Hundred Blades"),
    (395, "Barrage"),
    (812, "Defiant Was Xinrae"),
    (831, "Primal Rage"),
    (892, "Quivering Blade"),
    (992, "Triple Chop"),
    (1045, "Palm Strike"),
    (1123, "Life Sheath"),
    (1198, "Broad Head Arrow"),
    (1199, "Glass Arrows"),
    (1250, "Preservation"),
    (1372, "Sandstorm"),
    (1415, "Crippling Slash"),
    (1649, "Way of the Assassin"),
    // qol/bounty_kills.rs
    (2481, "Asuran Bodyguard"),
    (2434, "Asuran Bodyguard"),
    (2435, "Asuran Bodyguard"),
    (2436, "Asuran Bodyguard"),
    (2548, "Veteran Asuran Bodyguard"),
    (2445, "Dwarven Raider"),
    (2446, "Dwarven Raider"),
    (2447, "Dwarven Raider"),
    (2448, "Dwarven Raider"),
    (2549, "Veteran Dwarven Raider"),
    (2565, "Dwarven Raider"),
    (2566, "Dwarven Raider"),
    (2567, "Dwarven Raider"),
    (2568, "Dwarven Raider"),
    (2457, "Vanguard Patrol"),
    (2458, "Vanguard Patrol"),
    (2459, "Vanguard Patrol"),
    (2460, "Vanguard Patrol"),
    (2550, "Veteran Vanguard Patrol"),
    (2578, "Vanguard Patrol"),
    (2469, "Norn Hunting Party"),
    (2470, "Norn Hunting Party"),
    (2471, "Norn Hunting Party"),
    (2472, "Norn Hunting Party"),
    (2551, "Veteran Norn Hunting Party"),
    (2591, "Norn Hunting Party"),
    (2592, "Norn Hunting Party"),
    (2593, "Norn Hunting Party"),
    (2594, "Norn Hunting Party"),
    (1947, "Blessing of the Luxons"),
    // maps/compass/ranges.rs
    (1032, "Heart of Shadow"),
    (769, "Viper's Defense"),
    (929, "Shadow of Haste"),
    (1650, "Shadow Walk"),
    // skill_rings.rs
    (1091, "Double Dragon"),
    // pcons.rs (the effects)
    (2522, "Essence of Celerity"),
    (2521, "Grail of Might"),
    (2520, "Armor of Salvation"),
    (2973, "Red Rock Candy Rush"),
    (2971, "Blue Rock Candy Rush"),
    (2972, "Green Rock Candy Rush"),
    (1934, "Golden Egg"),
    (2605, "Candy Apple"),
    (2604, "Candy Corn"),
    (1945, "Birthday Cupcake"),
    (2649, "Pie Induced Ecstasy"),
    (3174, "Well Supplied"),
    (1680, "Drake Skin"),
    (1681, "Skale Vigor"),
    (1682, "Pahnai Salad"),
    (1926, "Lunar Blessing"),
    (1927, "Lucky Aura"),
    (1928, "Spiritual Possession"),
    (3438, "Seek and Destroy"),
    (3439, "Bird's Eye View"),
    // qol/auto_sends.rs
    (268, "Unyielding Aura"),
    // qol/dialog/bounty.rs (and 1947 above)
    (593, "Blessing of the Kurzicks"),
    // qol/duping.rs
    (1454, "Call to the Torment"),
    // qol/health.rs
    (2353, "Finish Him"),
    // qol/bonds.rs
    (242, "Balthazar's Spirit"),
    (250, "Essence Bond"),
    (309, "Holy Veil"),
    (244, "Life Attunement"),
    (270, "Life Barrier"),
    (241, "Life Bond"),
    (291, "Live Vicariously"),
    (290, "Mending"),
    (263, "Protective Bond"),
    (2007, "Purifying Veil"),
    (248, "Retribution"),
    (243, "Strength of Honor"),
    (308, "Succor"),
    (289, "Vital Blessing"),
    (255, "Watchful Spirit"),
    (1504, "Watchful Intervention"),
    (3431, "Heroic Refrain"),
    (1576, "Burning Refrain"),
    (1578, "Mending Refrain"),
    (1580, "Bladeturn Refrain"),
    (2075, "Hasty Refrain"),
    (1774, "Aggressive Refrain"),
    // maps/compass/shadow_step.rs
    (925, "Recall"),
    // qol/use_skill.rs
    (1527, "Mystic Healing"),
    (1588, "Cautery Signet"),
];

/// The map ids, by the file that holds them.
const MAPS: &[(u32, &str)] = &[
    // timers.rs, timers/objectives/elite.rs, completion, duping, special_npcs.rs
    (266, "Urgoz's Warren"),
    (307, "The Deep"),
    // GWCA and GWToolbox call it Domain of Anguish; the client, the outpost.
    (474, "Gate of Anguish"),
    // qol/travel.rs DEFAULT_DESTINATIONS
    (449, "Kamadan"),
    (624, "Vlox's Falls"),
    (638, "Gadd's Encampment"),
    (34, "The Fissure of Woe"),
    (72, "The Underworld"),
    (344, "The Hall of Heroes"),
    (345, "The Courtyard"),
    (346, "Scarred Earth"),
    (347, "The Underworld"),
    (82, "Tomb of the Primeval Kings"),
    (125, "Titan's Tears"),
    (837, "Talmark Wilderness"),
    (38, "Augury Rock"),
    (221, "Fort Aspenwood"),
    (223, "The Jade Quarry"),
    (14, "Gates of Kryta"),
    (19, "Sanctum Cay"),
    (21, "The Frost Gate"),
    (224, "Gyala Hatchery"),
    (492, "Blacktide Den"),
    // qol/travel.rs, daily_quests.rs
    (55, "Lion's Arch"),
    (77, "House zu Heltzer"),
    (81, "Ascalon City"),
    (138, "Temple of the Ages"),
    (188, "Random Arenas"),
    (193, "Cavalon"),
    (194, "Kaineng Center"),
    (204, "Unwaking Waters"),
    (215, "Vizunah Square"),
    (248, "Great Temple of Balthazar"),
    (291, "Vizunah Square"),
    (292, "Vizunah Square"),
    (293, "Fort Aspenwood"),
    (294, "Fort Aspenwood"),
    (295, "The Jade Quarry"),
    (296, "The Jade Quarry"),
    (330, "Heroes' Ascent"),
    (570, "Catacombs of Kathandrax"),
    (642, "Eye of the North"),
    (652, "Central Transfer Chamber"),
    (857, "Embark Beach"),
    // qol/chat_commands.rs SCROLL_MAPS (and 138, 857 above)
    (284, "Zin Ku Corridor"),
    (393, "Chantry of Secrets"),
];

/// The item-type values Eden uses that the client names
/// (the item type table's word 1), as the client
/// names them. 3 (bag), 6 (bundle) and 33 (present) have the "no string" id
/// there and 44 / 45 (costumes) the text "...".
const ITEM_TYPES: &[(u32, &str)] = &[
    (0, "Armor"),
    (2, "Axe"),
    (4, "Boots"),
    (5, "Bow"),
    (7, "Chest armor"),
    (8, "Upgrade component"),
    (9, "Consumable"),
    (10, "Dye"),
    (11, "Crafting material"),
    (12, "Focus item"),
    (13, "Gloves"),
    (15, "Hammer"),
    (16, "Helm"),
    (17, "Miscellaneous item"),
    (18, "Key"),
    (19, "Leg armor"),
    (20, "Gold"),
    (21, "Quest item"),
    (22, "Rod"),
    (24, "Shield"),
    (26, "Staff"),
    (27, "Sword"),
    (29, "Tool"),
    (30, "Collectible item"),
    (31, "Scroll"),
    (32, "Dagger"),
    (34, "Miniature"),
    (35, "Scythe"),
    (36, "Spear"),
    (43, "Collection"),
];

/// The archive and executable, or `None` after printing the skip.
fn retail() -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let dat = crate::retail_dat::game_dat()?;
    let exe = dat.with_file_name("Gw.exe");
    Some((dat, exe))
}

/// Each `(id, expected)` whose client name does not begin with `expected`.
fn mismatches(
    s: &mut StringService,
    rows: &[(u32, &str)],
    name_id: impl Fn(u32) -> Option<u32>,
) -> Vec<String> {
    rows.iter()
        .filter_map(|&(id, want)| {
            let got = name_id(id).map_or_else(
                || "<no row>".to_owned(),
                |n| one(s, StringKey::Id(n)).map_or_else(|e| format!("<{e}>"), |t| plain(&t)),
            );
            (!norm(&got).starts_with(&norm(want))).then(|| format!("{id}: {want} / {got}"))
        })
        .collect()
}

/// The Agent Appearance spirit rules' encoded
/// names (GWToolbox `EncStrings.h`, `qol::agent_appearance::SPIRITS`)
/// decode, in the client's string tables, to the five spirits' names.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(clippy::print_stdout, reason = "a retail measurement")]
fn the_spirit_rules_encoded_names_name_their_spirits() {
    let Some((dat, exe)) = retail() else {
        return;
    };
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let want = [
        "Spirit of Extinction",
        "Spirit of Quickening Zephyr",
        "Spirit of Winnowing",
        "Spirit of Frozen Soil",
        "Spirit of Symbiosis",
    ];
    let mut wrong = Vec::new();
    for (&(units, _), want) in crate::qol::agent_appearance::SPIRITS.iter().zip(want) {
        // A coded string ends in `TERM_FINAL` (0) on the wire.
        let mut wire = units.to_vec();
        wire.push(eden_text::TERM_FINAL);
        let h = s.submit_wire(crate::ui_strings::WireText::from_wire(wire));
        let got = one(&mut s, StringKey::Wire(h)).map_or_else(|e| format!("<{e}>"), |t| plain(&t));
        println!("{want}: {got}");
        if norm(&got) != norm(want) {
            wrong.push(format!("{want} / {got}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(clippy::print_stdout, reason = "a retail measurement")]
fn the_skill_ids_name_their_skills_in_the_retail_exe() {
    let Some((dat, exe)) = retail() else {
        return;
    };
    let skills = SkillData::from_exe(&exe).expect("the skill table");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let name_id = |id| {
        skills
            .get(SkillId(id))
            .map(|r| r.name_id)
            .filter(|&n| n != 0)
    };
    let wrong = mismatches(&mut s, SKILLS, name_id);
    println!("{} skill ids checked, {} wrong", SKILLS.len(), wrong.len());
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(clippy::print_stdout, reason = "a retail measurement")]
fn the_map_ids_name_their_maps_in_the_retail_exe() {
    let Some((dat, exe)) = retail() else {
        return;
    };
    let missions = MissionNames::open(&exe).expect("the mission table");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let name_id = |id: u32| u16::try_from(id).ok().and_then(|m| missions.name_id(m));
    let wrong = mismatches(&mut s, MAPS, name_id);
    println!("{} map ids checked, {} wrong", MAPS.len(), wrong.len());
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(clippy::print_stdout, reason = "a retail measurement")]
fn the_item_types_name_their_types_in_the_retail_exe() {
    let Some((dat, exe)) = retail() else {
        return;
    };
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let name_id = |t: u32| {
        let row = crate::inventory::use_tool::ITEM_TYPES.get(usize::try_from(t).ok()?)?;
        row.get(1).copied().filter(|&n| n != 0)
    };
    let wrong = mismatches(&mut s, ITEM_TYPES, name_id);
    println!(
        "{} item types checked, {} wrong",
        ITEM_TYPES.len(),
        wrong.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The Materials window's names: each material slot's string and each
/// bundle's.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(clippy::print_stdout, reason = "a retail measurement")]
fn the_material_strings_name_their_materials_in_the_retail_exe() {
    use crate::qol::{materials, trader_quotes};
    let Some((dat, exe)) = retail() else {
        return;
    };
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let slots: Vec<_> = (0..=u8::MAX)
        .filter_map(|m| Some((u32::from(m), trader_quotes::material_name(m)?)))
        .collect();
    assert_eq!(slots.len(), 36, "every material");
    let mut wrong = mismatches(&mut s, &slots, |m| {
        trader_quotes::material_string(u8::try_from(m).ok()?)
    });
    let bundles: Vec<_> = materials::BUNDLES
        .iter()
        .filter_map(|b| Some((b.name_id?, b.name)))
        .collect();
    wrong.extend(mismatches(&mut s, &bundles, Some));
    println!(
        "{} names checked, {} wrong",
        slots.len() + bundles.len(),
        wrong.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The item model ids Eden uses (GWCA's `ItemID`s), by the name the item
/// arrives with. The client holds no table naming them (they come from the
/// wire), so they are checked against logged detail-report rows
/// ([`logged_items`]).
fn item_models() -> Vec<(u32, &'static str)> {
    use crate::pcons::item as p;
    let mut rows = vec![
        (p::ESSENCE, "Essence of Celerity"),
        (p::ARMOR, "Armor of Salvation"),
        (p::GRAIL, "Grail of Might"),
        (p::RED_ROCK, "Red Rock Candy"),
        (p::BLUE_ROCK, "Blue Rock Candy"),
        (p::GREEN_ROCK, "Green Rock Candy"),
        (p::GOLDEN_EGG, "Golden Egg"),
        (p::CANDY_APPLE, "Candy Apple"),
        (p::CANDY_CORN, "Candy Corn"),
        (p::CUPCAKE, "Birthday Cupcake"),
        (p::PUMPKIN_PIE, "Slice of Pumpkin Pie"),
        (p::WAR_SUPPLIES, "War Supplies"),
        (p::KABOB, "Drake Kabob"),
        (p::SKALEFIN_SOUP, "Bowl of Skalefin Soup"),
        (p::PAHNAI_SALAD, "Pahnai Salad"),
        (p::TRIFECTA, "Trifecta"),
        (p::EMPOWERING_FEAST, "Empowering Feast"),
        (crate::qol::lockpicks::LOCKPICK_MODEL, "Lockpick"),
        (crate::qol::playstyle::LOCKPICK, "Lockpick"),
        (
            crate::qol::chat_commands::enter::FOW_SCROLL,
            "Passage Scroll to the Fissure of Woe",
        ),
        (
            crate::qol::chat_commands::enter::UW_SCROLL,
            "Passage Scroll to the Underworld",
        ),
        (DYE_MODEL, "Vial of Dye"),
    ];
    for (ids, names) in pcon_lists() {
        assert_eq!(ids.len(), names.len(), "{ids:?}");
        rows.extend(ids.iter().copied().zip(names.iter().copied()));
    }
    rows.extend(material_models());
    rows.sort_unstable();
    rows.dedup();
    rows
}

/// The pcons' id lists, with their items' names.
fn pcon_lists() -> [(&'static [u32], &'static [&'static str]); 5] {
    use crate::pcons::item as p;
    [
        (
            &p::CITY,
            &[
                "Crème Brûlée",
                "Chocolate Bunny",
                "Fruitcake",
                "Sugary Blue Drink",
                "Red Bean Cake",
                "Jar of Honey",
                "Krytan Lokum",
                "Mandragor Root Cake",
            ],
        ),
        (&p::LUNARS, &["Lunar Fortune"; 12]),
        (
            &p::SCROLLS,
            &[
                "Scroll of Adventurer's Insight",
                "Scroll of Berserker's Insight",
                "Scroll of Hero's Insight",
                "Scroll of Hunter's Insight",
                "Scroll of Rampager's Insight",
                "Scroll of Slayer's Insight",
                "Scroll of the Lightbringer",
            ],
        ),
        (
            &p::ALCOHOL_1,
            &[
                "Eggnog",
                "Dwarven Ale",
                "Hunter's Ale",
                "Absinthe",
                "Witch's Brew",
                "Rice Wine",
                "Shamrock Ale",
                "Hard Apple Cider",
                "Bottle of Juniberry Gin",
                "Bottle of Vabbian Wine",
                "Zehtuka's Jug",
                "Battle Isle Iced Tea",
            ],
        ),
        (
            &p::ALCOHOL_5,
            &[
                "Grog",
                "Spiked Eggnog",
                "Aged Dwarven Ale",
                "Aged Hunter's Ale",
                "Flask of Firewater",
                "Krytan Brandy",
                "Keg of Aged Hunter's Ale",
            ],
        ),
    ]
}

/// The materials: `trader_quotes`' own rows (`Materials_Zcoins << 16 |
/// model id`, GWToolbox's names) and its slot table.
fn material_models() -> Vec<(u32, &'static str)> {
    let materials = u32::from(crate::inventory::tools::item_type::MATERIALS_ZCOINS);
    let quoted = crate::qol::trader_quotes::PRICE_INFO
        .iter()
        .filter(|r| r.modifier >> 16 == materials);
    let mut rows: Vec<_> = quoted.map(|r| (r.modifier & 0xffff, r.name)).collect();
    for slot in 0..=u8::MAX {
        if let (Some(model), Some(name)) = (
            crate::qol::trader_quotes::material_model(slot),
            crate::qol::trader_quotes::material_name(slot),
        ) {
            rows.push((u32::from(model), name));
        }
    }
    rows
}

/// `material_prices`' dye prefix (`0a0092`: model 146).
const DYE_MODEL: u32 = 146;

/// The model *file* ids Eden matches (the low 31 bits).
fn item_files() -> Vec<(u32, &'static str)> {
    let [copper, gold, silver] = crate::qol::storage_move::ZCOIN_FILES;
    vec![
        (crate::pcons::file::STALKERS_RATION, "Stalker's Ration"),
        (crate::pcons::file::BIRDS_EYE_COMPASS, "Bird's Eye Compass"),
        (copper, "Copper Zaishen Coin"),
        (gold, "Gold Zaishen Coin"),
        (silver, "Silver Zaishen Coin"),
    ]
}

/// One logged item row: model id, model file id, name units.
type Logged = (u32, u32, Vec<u16>);

/// A JSON line's raw `"key":` value (a number, or a string's contents).
fn json_field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let tag = format!("\"{key}\":");
    let at = line.find(&tag)?;
    let rest = line.get(at.saturating_add(tag.len())..)?;
    if let Some(s) = rest.strip_prefix('"') {
        return s.split('"').next();
    }
    rest.split([',', '}']).next()
}

/// `name`'s hex words with their terminator (`eden_text::parse` wants it);
/// `None` for no name.
fn name_units(hex: &str) -> Option<Vec<u16>> {
    let units: Vec<u16> = hex
        .split(' ')
        .map(|w| u16::from_str_radix(w, 16).ok())
        .collect::<Option<_>>()?;
    units.first().is_some_and(|&u| u != 0).then_some(units)
}

/// One log's rows.
fn log_rows(text: &str) -> impl Iterator<Item = Logged> + '_ {
    text.lines().filter_map(|l| {
        let model = json_field(l, "model_id")?.parse().ok()?;
        let file: u32 = json_field(l, "model_file_id")?.parse().ok()?;
        let name = name_units(json_field(l, "name")?)?;
        Some((model, file & 0x7fff_ffff, name))
    })
}

/// Every `*.items.jsonl` row under `EDEN_ITEM_LOGS`, or `None` after
/// printing the skip.
fn logged_items() -> Option<Vec<Logged>> {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(root) = std::env::var_os("EDEN_ITEM_LOGS").map(std::path::PathBuf::from) else {
        assert!(!required, "EDEN_REQUIRE_GAME_DAT=1 but no EDEN_ITEM_LOGS");
        println!("SKIPPED -- NOT A PASS: EDEN_ITEM_LOGS is not set");
        return None;
    };
    let mut dirs = vec![root];
    let mut rows = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).expect("EDEN_ITEM_LOGS").flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.to_string_lossy().ends_with(".items.jsonl") {
                let text = std::fs::read_to_string(&path).expect("an item log");
                rows.extend(log_rows(&text));
            }
        }
    }
    Some(rows)
}

/// Each distinct logged name, decoded once, by model id or by file id.
type Names = std::collections::BTreeMap<u32, std::collections::BTreeSet<String>>;

fn decode_logged(s: &mut StringService, rows: &[Logged]) -> (Names, Names) {
    let mut decoded = std::collections::BTreeMap::<Vec<u16>, String>::new();
    let (mut by_model, mut by_file) = (Names::new(), Names::new());
    for (model, file, units) in rows {
        let text = decoded
            .entry(units.clone())
            .or_insert_with(|| {
                let wire = crate::ui_strings::WireText::from_wire(units.clone());
                let h = s.submit_wire(wire);
                let t = one(s, StringKey::Wire(h)).map_or_else(|e| format!("<{e}>"), |t| plain(&t));
                s.release(h);
                t
            })
            .clone();
        by_model.entry(*model).or_default().insert(text.clone());
        by_file.entry(*file).or_default().insert(text);
    }
    (by_model, by_file)
}

/// `(wrong, never logged)` for `rows` against `names`.
fn logged_mismatches(rows: &[(u32, &str)], names: &Names) -> (Vec<String>, Vec<String>) {
    let (mut wrong, mut absent) = (Vec::new(), Vec::new());
    for &(id, want) in rows {
        match names.get(&id) {
            None => absent.push(format!("{id} {want}")),
            Some(got) if !got.iter().any(|g| norm(g).starts_with(&norm(want))) => {
                wrong.push(format!("{id}: {want} / {got:?}"));
            }
            Some(_) => {}
        }
    }
    (wrong, absent)
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT) and item logs (EDEN_ITEM_LOGS)"]
#[allow(clippy::print_stdout, reason = "a retail measurement")]
fn the_item_model_ids_name_their_items_in_the_logged_rows() {
    let Some((dat, exe)) = retail() else {
        return;
    };
    let Some(rows) = logged_items() else {
        return;
    };
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let (by_model, by_file) = decode_logged(&mut s, &rows);
    let models = item_models();
    let files = item_files();
    let (mut wrong, mut absent) = logged_mismatches(&models, &by_model);
    let (w, a) = logged_mismatches(&files, &by_file);
    wrong.extend(w);
    absent.extend(a.into_iter().map(|a| format!("file {a}")));
    println!(
        "{} logged rows, {} ids: {} wrong, {} never logged: {absent:#?}",
        rows.len(),
        models.len().saturating_add(files.len()),
        wrong.len(),
        absent.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The `RegionType` values Eden uses (GWCA labels), each with one map the
/// client both names and gives that type: `(type, map, client name)`.
const REGION_TYPES: &[(u32, u16, &str)] = &[
    (0, 231, "Kaanai Canyon"),
    (1, 85, "Ascalon Arena"),
    (2, 33, "Old Ascalon"),
    (3, 167, "Burning Isle"),
    (4, 52, "Burning Isle"),
    (5, 12, "Aurora Glade"),
    (6, 215, "Vizunah Square"),
    (7, 221, "Fort Aspenwood"),
    (8, 307, "The Deep"),
    (9, 274, "Dragon's Throat"),
    (10, 143, "Ascalon Academy"),
    (11, 320, "Fort Koga"),
    (12, 330, "Heroes' Ascent"),
    (13, 55, "Lion's Arch"),
    (16, 551, "The Crossing"),
    (17, 766, "Curse of the Nornbear"),
    (18, 615, "Bogroot Growths"),
];

/// The `Campaign` values by the chapter campaign names.
const CAMPAIGNS: &[(u32, &str)] = &[
    (0, "Core"),
    (1, "Prophecies"),
    (2, "Factions"),
    (3, "Nightfall"),
    (4, "Eye of the North"),
    (5, "Bonus Mission Pack"),
];

/// One client-named map per campaign: `(campaign, map, client name)`.
const CAMPAIGN_MAPS: &[(u32, u16, &str)] = &[
    (0, 796, "Codex Arena"),
    (1, 33, "Old Ascalon"),
    (2, 194, "Kaineng Center"),
    (3, 449, "Kamadan, Jewel of Istan"),
    (4, 615, "Bogroot Growths"),
    (5, 770, "The Tengu Accords"),
];

/// `(value, map)` rows whose map is not named `name` or whose column
/// `column(map)` is not `value`.
fn map_column_mismatches(
    s: &mut StringService,
    missions: &MissionNames,
    rows: &[(u32, u16, &str)],
    column: impl Fn(u16) -> Option<u32>,
) -> Vec<String> {
    let named: Vec<(u32, &str)> = rows.iter().map(|&(_, m, n)| (u32::from(m), n)).collect();
    let name_id = |id: u32| u16::try_from(id).ok().and_then(|m| missions.name_id(m));
    let mut wrong = mismatches(s, &named, name_id);
    for &(value, map, name) in rows {
        let got = column(map);
        if got != Some(value) {
            wrong.push(format!("{map} {name}: {value} / {got:?}"));
        }
    }
    wrong
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(clippy::print_stdout, reason = "a retail measurement")]
fn the_region_types_are_the_types_of_client_named_maps() {
    let Some((dat, exe)) = retail() else {
        return;
    };
    let missions = MissionNames::open(&exe).expect("the mission table");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let kind = |m: u16| missions.kind_flags(m).map(|(k, _)| k);
    let wrong = map_column_mismatches(&mut s, &missions, REGION_TYPES, kind);
    println!(
        "{} region types checked, {} wrong",
        REGION_TYPES.len(),
        wrong.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(clippy::print_stdout, reason = "a retail measurement")]
fn the_campaigns_name_their_chapters_in_the_retail_exe() {
    let Some((dat, exe)) = retail() else {
        return;
    };
    // The campaign name words (the table `skills_window::grouping` carries),
    // decoded from the retail string tables.
    let words = crate::skills_window::grouping::text::CAMPAIGN;
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let name_id = |c: u32| words.get(usize::try_from(c).ok()?).copied();
    let mut wrong = mismatches(&mut s, CAMPAIGNS, name_id);
    let missions = MissionNames::open(&exe).expect("the mission table");
    let campaign = |m: u16| missions.chapter(m);
    wrong.extend(map_column_mismatches(
        &mut s,
        &missions,
        CAMPAIGN_MAPS,
        campaign,
    ));
    println!(
        "{} campaigns and {} maps checked, {} wrong",
        CAMPAIGNS.len(),
        CAMPAIGN_MAPS.len(),
        wrong.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The item colour-name table (string ids by dye colour id), read from the game
/// executable.
fn colour_names(exe: &std::path::Path) -> Vec<u32> {
    let bytes = eden_exedata::file::read_exe(exe).expect("Gw.exe");
    let image = eden_exedata::pe::PeImage::parse(&bytes).expect("a PE");
    let options = eden_exedata::idiom::FindOptions::default();
    let table = eden_exedata::idiom::find_by_assertion(
        &image,
        "\\ConstItem.cpp",
        "color < ITEM_COLORS",
        options,
    )
    .expect("the item colour-name table");
    assert_eq!(table.stride, 4, "string ids");
    table
        .bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect()
}

/// `armory::DyeColor`'s values (GWCA `DyeColor` labels) by the client's
/// colour names; 1, which Eden does not use, is the client's "Mixed".
fn dye_colours() -> Vec<(u32, &'static str)> {
    use crate::armory::DyeColor as D;
    let names = [
        "Blue", "Green", "Purple", "Red", "Yellow", "Brown", "Orange", "Silver", "Black", "Gray",
        "White", "Pink",
    ];
    let mut rows = vec![(u32::from(D::None.value()), "Identity")];
    rows.extend(D::DYES.iter().map(|d| u32::from(d.value())).zip(names));
    rows
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(clippy::print_stdout, reason = "a retail measurement")]
fn the_dye_colours_name_their_colours_in_the_retail_exe() {
    let Some((dat, exe)) = retail() else {
        return;
    };
    let words = colour_names(&exe);
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let rows = dye_colours();
    let name_id = |c: u32| words.get(usize::try_from(c).ok()?).copied();
    let wrong = mismatches(&mut s, &rows, name_id);
    println!(
        "{} of {} colours checked, {} wrong",
        rows.len(),
        words.len(),
        wrong.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The client's `@Name` colour (`eden_text::markup::NAMED_COLOURS`, the
/// client's table), `0xAARRGGBB`.
fn client_colour(name: &str) -> u32 {
    let units: Vec<u16> = name.encode_utf16().collect();
    eden_text::markup::named_colour(&units).expect("a client colour")
}

/// The item colours Eden took through GWCA's `Chat::TextColor` names
/// (`ColorItem*`) are the client's own `@Item*` colours. Catches a GWCA-sourced
/// colour that drifted from the client's table.
#[test]
fn the_gwca_item_colours_are_the_client_s() {
    use crate::drop_filter::Rarity as Beacon;
    use crate::qol::colour::{self, rgba};
    use crate::qol::drops::Rarity as Drop;
    let rgb = |name| client_colour(name) & 0x00FF_FFFF;
    let beacons = [
        (Beacon::White, "ItemCommon"),
        (Beacon::Blue, "ItemEnhance"),
        (Beacon::Purple, "ItemUncommon"),
        (Beacon::Gold, "ItemRare"),
        (Beacon::Green, "ItemUnique"),
    ];
    for (r, name) in beacons {
        assert_eq!(
            crate::loot_beacons::rarity_argb(r) & 0x00FF_FFFF,
            rgb(name),
            "{name}"
        );
    }
    let drops = [
        (Drop::White, "ItemCommon"),
        (Drop::Blue, "ItemEnhance"),
        (Drop::Purple, "ItemUncommon"),
        (Drop::Gold, "ItemRare"),
        (Drop::Green, "ItemUnique"),
        (Drop::Unknown, "ItemDull"),
    ];
    for (r, name) in drops {
        assert_eq!(r.colour(), rgba(client_colour(name)), "{name}");
    }
    let prefs = [
        (crate::options::EdenPref::SalvageColour, "ItemBasic"),
        (crate::options::EdenPref::PriceColour, "ItemBasic"),
        (crate::options::EdenPref::NicholasColour, "ItemUnique"),
    ];
    for (pref, name) in prefs {
        assert_eq!(colour::default_of(pref), client_colour(name), "{name}");
    }
}

/// The hero ids Eden uses (`qol::builds::heroes::HEROES`, GWCA `HeroID`
/// numbers) by the client's hero names (
/// `party::hero_name_ids`).
const HEROES: &[(u32, &str)] = &[
    (1, "Norgu"),
    (2, "Goren"),
    (3, "Tahlkora"),
    (4, "Master of Whispers"),
    (5, "Acolyte Jin"),
    (6, "Koss"),
    (7, "Dunkoro"),
    (8, "Acolyte Sousuke"),
    (9, "Melonni"),
    (10, "Zhed Shadowhoof"),
    (11, "General Morgahn"),
    (12, "Margrid the Sly"),
    (13, "Zenmai"),
    (14, "Olias"),
    (15, "Razah"),
    (16, "M.O.X."),
    (17, "Keiran Thackeray"),
    (18, "Jora"),
    (19, "Pyre Fierceshot"),
    (20, "Anton"),
    (21, "Livia"),
    (22, "Hayda"),
    (23, "Kahmu"),
    (24, "Gwen"),
    (25, "Xandra"),
    (26, "Vekk"),
    (27, "Ogden"),
    (28, "Mercenary"),
    (29, "Mercenary"),
    (30, "Mercenary"),
    (31, "Mercenary"),
    (32, "Mercenary"),
    (33, "Mercenary"),
    (34, "Mercenary"),
    (35, "Mercenary"),
    (36, "Miku"),
    (37, "Zei Ri"),
    (38, "Devona"),
    (39, "Ghost of Althea"),
];

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(clippy::print_stdout, reason = "a retail measurement")]
fn the_hero_ids_name_their_heroes_in_the_retail_exe() {
    let Some((dat, exe)) = retail() else {
        return;
    };
    let names = crate::party::hero_name_ids();
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let name_id = |h: u32| names.get(usize::try_from(h).ok()?).copied();
    let mut wrong = mismatches(&mut s, HEROES, name_id);
    let listed: Vec<u32> = HEROES.iter().map(|&(h, _)| h).collect();
    for h in crate::qol::builds::heroes::HEROES {
        if !listed.contains(&h) {
            wrong.push(format!("hero {h}: not in the checked list"));
        }
    }
    println!("{} hero ids checked, {} wrong", HEROES.len(), wrong.len());
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(clippy::print_stdout, reason = "a retail measurement")]
fn the_attribute_ids_name_their_attributes_in_the_retail_exe() {
    let Some((dat, exe)) = retail() else {
        return;
    };
    let skills = SkillData::from_exe(&exe).expect("the skill tables");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    // `skill_export::attribute_name`'s values (GWCA `Attribute` labels).
    let rows: Vec<(u32, &str)> = (0..=44)
        .map(|a| (a, crate::qol::skill_export::attribute_name(a)))
        .filter(|&(_, n)| n != "Unknown")
        .collect();
    let name_id = |a: u32| {
        u8::try_from(a)
            .ok()
            .and_then(|a| skills.attribute_name_id(a))
    };
    let mut wrong = mismatches(&mut s, &rows, name_id);
    // `team_code`'s per-profession lists: each attribute is the row's
    // profession's (the attrib's profession column).
    let lists = crate::qol::builds::team_code::PROFESSION_ATTRIBUTES;
    for (profession, row) in (1_u8..).zip(lists) {
        for a in row.into_iter().flatten() {
            let got = skills.attribute_profession(a);
            if got != Some(profession) {
                wrong.push(format!("attribute {a}: profession {profession} / {got:?}"));
            }
        }
    }
    println!(
        "{} attribute ids checked, {} wrong",
        rows.len(),
        wrong.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(clippy::print_stdout, reason = "a retail measurement")]
fn the_title_ids_name_their_titles_in_the_retail_exe() {
    let Some((dat, exe)) = retail() else {
        return;
    };
    let skills = SkillData::from_exe(&exe).expect("the skill tables");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    // The title ids outside `title_track` (which `title_track::retail`
    // checks): `alcohol`'s and `team_code`'s.
    let rows = [
        (crate::alcohol::DRUNKARD_TITLE, "Drunkard"),
        (
            u32::from(crate::qol::builds::team_code::TITLE_CODEX),
            "Codex",
        ),
    ];
    let name_id = |t: u32| u8::try_from(t).ok().and_then(|t| skills.title_name_id(t));
    let wrong = mismatches(&mut s, &rows, name_id);
    println!("{} title ids checked, {} wrong", rows.len(), wrong.len());
    assert!(wrong.is_empty(), "{wrong:#?}");
}
