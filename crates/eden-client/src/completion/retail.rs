//! The Completion window's lists against the retail executable: every
//! skill, hero and map id names what GWToolbox's constant says (GWCA's
//! enum names, compared as lower-case letters and digits), the elite lists
//! are elite skills, and the area rule over the exe's map table gives the
//! counts of the client's own titles (25 / 13 / 20 missions, the 13 with
//! four alternates; 54 / 33 / 34 vanquishes). `#[ignore]`: needs the game executable beside `EDEN_GAME_DAT`.

use super::data::{self, campaign};
use super::{AreaRow, Areas};
use crate::maps::world_map::tables::MapTables;
use crate::retail_dat::{letters as norm, one, plain};
use crate::skill::{SkillData, SkillId};
use crate::ui_missions::MissionNames;
use crate::ui_strings::{Language, StringKey, StringService};

/// GWCA's name for the id: its words without the map suffixes.
fn want(gwca: &str) -> String {
    let n = norm(gwca);
    let n = n.strip_suffix("mission").unwrap_or(&n);
    n.strip_suffix("level1").unwrap_or(n).to_owned()
}

/// GWCA names whose client name differs: GWCA's spelling ("Seven Weapons
/// Stance", "Judgment Strike" in the client).
const KNOWN: [&str; 2] = ["Seven_Weapon_Stance", "Judgement_Strike"];

const ELITE_CORE: [&str; 40] = [
    "Charge",
    "Battle_Rage",
    "Cleave",
    "Devastating_Hammer",
    "Hundred_Blades",
    "Seven_Weapon_Stance",
    "Together_as_one",
    "Barrage",
    "Escape",
    "Ferocious_Strike",
    "Quick_Shot",
    "Spike_Trap",
    "Blood_is_Power",
    "Grenths_Balance",
    "Lingering_Curse",
    "Plague_Signet",
    "Soul_Taker",
    "Tainted_Flesh",
    "Judgement_Strike",
    "Martyr",
    "Shield_of_Regeneration",
    "Signet_of_Judgment",
    "Spell_Breaker",
    "Word_of_Healing",
    "Crippling_Anguish",
    "Echo",
    "Energy_Drain",
    "Energy_Surge",
    "Mantra_of_Recovery",
    "Time_Ward",
    "Elemental_Attunement",
    "Lightning_Surge",
    "Mind_Burn",
    "Mind_Freeze",
    "Obsidian_Flesh",
    "Over_the_Limit",
    "Shadow_Theft",
    "Weapons_of_Three_Forges",
    "Vow_of_Revolution",
    "Heroic_Refrain",
];
const PVE_CORE: [&str; 10] = [
    "Seven_Weapon_Stance",
    "Together_as_one",
    "Soul_Taker",
    "Judgement_Strike",
    "Time_Ward",
    "Over_the_Limit",
    "Shadow_Theft",
    "Weapons_of_Three_Forges",
    "Vow_of_Revolution",
    "Heroic_Refrain",
];
const ELITE_PROPHECIES: [&str; 60] = [
    "Victory_Is_Mine",
    "Backbreaker",
    "Bulls_Charge",
    "Defy_Pain",
    "Dwarven_Battle_Stance",
    "Earth_Shaker",
    "Eviscerate",
    "Flourish",
    "Gladiators_Defense",
    "Skull_Crack",
    "Warriors_Endurance",
    "Crippling_Shot",
    "Greater_Conflagration",
    "Incendiary_Arrows",
    "Marksmans_Wager",
    "Melandrus_Arrows",
    "Melandrus_Resilience",
    "Oath_Shot",
    "Poison_Arrow",
    "Practiced_Stance",
    "Punishing_Shot",
    "Aura_of_the_Lich",
    "Feast_of_Corruption",
    "Life_Transfer",
    "Offering_of_Blood",
    "Order_of_the_Vampire",
    "Soul_Leech",
    "Spiteful_Spirit",
    "Virulence",
    "Well_of_Power",
    "Wither",
    "Amity",
    "Aura_of_Faith",
    "Healing_Hands",
    "Life_Barrier",
    "Mark_of_Protection",
    "Peace_and_Harmony",
    "Restore_Condition",
    "Shield_of_Deflection",
    "Shield_of_Judgment",
    "Unyielding_Aura",
    "Fevered_Dreams",
    "Illusionary_Weaponry",
    "Ineptitude",
    "Keystone_Signet",
    "Mantra_of_Recall",
    "Migraine",
    "Panic",
    "Power_Block",
    "Signet_of_Midnight",
    "Ether_Prodigy",
    "Ether_Renewal",
    "Glimmering_Mark",
    "Glyph_of_Energy",
    "Glyph_of_Renewal",
    "Mind_Shock",
    "Mist_Form",
    "Thunderclap",
    "Ward_Against_Harm",
    "Water_Trident",
];
const PVE_FACTIONS: [&str; 20] = [
    "Save_Yourselves",
    "Save_Yourselves",
    "Aura_of_Holy_Might",
    "Aura_of_Holy_Might",
    "Elemental_Lord",
    "Elemental_Lord",
    "Ether_Nightmare",
    "Ether_Nightmare",
    "Selfless_Spirit",
    "Selfless_Spirit",
    "Shadow_Sanctuary",
    "Shadow_Sanctuary",
    "Signet_of_Corruption",
    "Signet_of_Corruption",
    "Spear_of_Fury",
    "Spear_of_Fury",
    "Summon_Spirits",
    "Summon_Spirits",
    "Triple_Shot",
    "Triple_Shot",
];
const ELITE_FACTIONS: [&str; 90] = [
    "Coward",
    "Auspicious_Parry",
    "Dragon_Slash",
    "Enraged_Smash",
    "Forceful_Blow",
    "Primal_Rage",
    "Quivering_Blade",
    "Shove",
    "Triple_Chop",
    "Whirling_Axe",
    "Archers_Signet",
    "Broad_Head_Arrow",
    "Enraged_Lunge",
    "Equinox",
    "Famine",
    "Glass_Arrows",
    "Heal_as_One",
    "Lacerate",
    "Melandrus_Shot",
    "Trappers_Focus",
    "Animate_Flesh_Golem",
    "Cultists_Fervor",
    "Discord",
    "Icy_Veins",
    "Order_of_Apostasy",
    "Soul_Bind",
    "Spoil_Victor",
    "Vampiric_Spirit",
    "Wail_of_Doom",
    "Weaken_Knees",
    "Air_of_Enchantment",
    "Blessed_Light",
    "Boon_Signet",
    "Empathic_Removal",
    "Healing_Burst",
    "Healing_Light",
    "Life_Sheath",
    "Ray_of_Judgment",
    "Withdraw_Hexes",
    "Word_of_Censure",
    "Arcane_Languor",
    "Expel_Hexes",
    "Lyssas_Aura",
    "Power_Leech",
    "Psychic_Distraction",
    "Psychic_Instability",
    "Recurring_Insecurity",
    "Shared_Burden",
    "Shatter_Storm",
    "Stolen_Speed",
    "Double_Dragon",
    "Energy_Boon",
    "Gust",
    "Mirror_of_Ice",
    "Ride_the_Lightning",
    "Second_Wind",
    "Shatterstone",
    "Shockwave",
    "Star_Burst",
    "Unsteady_Ground",
    "Assassins_Promise",
    "Aura_of_Displacement",
    "Beguiling_Haze",
    "Dark_Apostasy",
    "Flashing_Blades",
    "Locusts_Fury",
    "Moebius_Strike",
    "Palm_Strike",
    "Seeping_Wound",
    "Shadow_Form",
    "Shadow_Shroud",
    "Shroud_of_Silence",
    "Siphon_Strength",
    "Temple_Strike",
    "Way_of_the_Empty_Palm",
    "Attuned_Was_Songkai",
    "Clamor_of_Souls",
    "Consume_Soul",
    "Defiant_Was_Xinrae",
    "Grasping_Was_Kuurong",
    "Preservation",
    "Ritual_Lord",
    "Signet_of_Spirits",
    "Soul_Twisting",
    "Spirit_Channeling",
    "Spirit_Light_Weapon",
    "Tranquil_Was_Tanasen",
    "Vengeful_Was_Khanhei",
    "Wanderlust",
    "Weapon_of_Quickening",
];
const PVE_NIGHTFALL: [&str; 13] = [
    "Theres_Nothing_to_Fear",
    "Lightbringer_Signet",
    "Lightbringers_Gaze",
    "Critical_Agility",
    "Cry_of_Pain",
    "Eternal_Aura",
    "Intensity",
    "Necrosis",
    "Never_Rampage_Alone",
    "Seed_of_Life",
    "Sunspear_Rebirth_Signet",
    "Vampirism",
    "Whirlwind_Attack",
];
const ELITE_NIGHTFALL: [&str; 110] = [
    "Youre_All_Alone",
    "Charging_Strike",
    "Crippling_Slash",
    "Decapitate",
    "Headbutt",
    "Magehunter_Strike",
    "Magehunters_Smash",
    "Rage_of_the_Ntouka",
    "Soldiers_Stance",
    "Steady_Stance",
    "Burning_Arrow",
    "Experts_Dexterity",
    "Infuriating_Heat",
    "Magebane_Shot",
    "Prepared_Shot",
    "Quicksand",
    "Rampage_as_One",
    "Scavengers_Focus",
    "Smoke_Trap",
    "Strike_as_One",
    "Contagion",
    "Corrupt_Enchantment",
    "Depravity",
    "Jagged_Bones",
    "Order_of_Undeath",
    "Pain_of_Disenchantment",
    "Ravenous_Gaze",
    "Reapers_Mark",
    "Signet_of_Suffering",
    "Toxic_Chill",
    "Balthazars_Pendulum",
    "Defenders_Zeal",
    "Divert_Hexes",
    "Glimmer_of_Light",
    "Healers_Boon",
    "Healers_Covenant",
    "Light_of_Deliverance",
    "Scribes_Insight",
    "Signet_of_Removal",
    "Zealous_Benediction",
    "Air_of_Disenchantment",
    "Enchanters_Conundrum",
    "Extend_Conditions",
    "Hex_Eater_Vortex",
    "Power_Flux",
    "Signet_of_Illusions",
    "Simple_Thievery",
    "Symbols_of_Inspiration",
    "Tease",
    "Visions_of_Regret",
    "Blinding_Surge",
    "Ether_Prism",
    "Icy_Shackles",
    "Invoke_Lightning",
    "Master_of_Magic",
    "Mind_Blast",
    "Sandstorm",
    "Savannah_Heat",
    "Searing_Flames",
    "Stone_Sheath",
    "Assault_Enchantments",
    "Foxs_Promise",
    "Golden_Skull_Strike",
    "Hidden_Caltrops",
    "Mark_of_Insecurity",
    "Shadow_Meld",
    "Shadow_Prison",
    "Shattering_Assault",
    "Wastrels_Collapse",
    "Way_of_the_Assassin",
    "Caretakers_Charge",
    "Destructive_Was_Glaive",
    "Offering_of_Spirit",
    "Reclaim_Essence",
    "Signet_of_Ghostly_Might",
    "Spirits_Strength",
    "Weapon_of_Fury",
    "Weapon_of_Remedy",
    "Wielders_Zeal",
    "Xinraes_Weapon",
    "Arcane_Zeal",
    "Avatar_of_Balthazar",
    "Avatar_of_Dwayna",
    "Avatar_of_Grenth",
    "Avatar_of_Lyssa",
    "Avatar_of_Melandru",
    "Ebon_Dust_Aura",
    "Grenths_Grasp",
    "Onslaught",
    "Pious_Renewal",
    "Reapers_Sweep",
    "Vow_of_Silence",
    "Vow_of_Strength",
    "Wounding_Strike",
    "Zealous_Vow",
    "Incoming",
    "Its_Just_a_Flesh_Wound",
    "The_Power_Is_Yours",
    "Angelic_Bond",
    "Anthem_of_Fury",
    "Anthem_of_Guidance",
    "Cautery_Signet",
    "Crippling_Anthem",
    "Cruel_Spear",
    "Defensive_Anthem",
    "Focused_Anger",
    "Soldiers_Fury",
    "Song_of_Purification",
    "Song_of_Restoration",
    "Stunning_Strike",
];
const PVE_EOTN: [&str; 50] = [
    "Air_of_Superiority",
    "Asuran_Scan",
    "Mental_Block",
    "Mindbender",
    "Pain_Inverter",
    "Radiation_Field",
    "Smooth_Criminal",
    "Summon_Ice_Imp",
    "Summon_Mursaat",
    "Summon_Naga_Shaman",
    "Summon_Ruby_Djinn",
    "Technobabble",
    "By_Urals_Hammer",
    "Dont_Trip",
    "Alkars_Alchemical_Acid",
    "Black_Powder_Mine",
    "Brawling_Headbutt",
    "Breath_of_the_Great_Dwarf",
    "Drunken_Master",
    "Dwarven_Stability",
    "Ear_Bite",
    "Great_Dwarf_Armor",
    "Great_Dwarf_Weapon",
    "Light_of_Deldrimor",
    "Low_Blow",
    "Snow_Storm",
    "Deft_Strike",
    "Ebon_Battle_Standard_of_Courage",
    "Ebon_Battle_Standard_of_Honor",
    "Ebon_Battle_Standard_of_Wisdom",
    "Ebon_Escape",
    "Ebon_Vanguard_Assassin_Support",
    "Ebon_Vanguard_Sniper_Support",
    "Signet_of_Infection",
    "Sneak_Attack",
    "Tryptophan_Signet",
    "Weakness_Trap",
    "Winds",
    "Dodge_This",
    "Finish_Him",
    "I_Am_Unstoppable",
    "I_Am_the_Strongest",
    "You_Are_All_Weaklings",
    "You_Move_Like_a_Dwarf",
    "A_Touch_of_Guile",
    "Club_of_a_Thousand_Bears",
    "Feel_No_Pain",
    "Raven_Blessing",
    "Ursan_Blessing",
    "Volfen_Blessing",
];
const HEROES: [&str; 31] = [
    "Devona",
    "GhostOfAlthea",
    "Miku",
    "ZeiRi",
    "AcolyteJin",
    "AcolyteSousuke",
    "Dunkoro",
    "GeneralMorgahn",
    "Goren",
    "Koss",
    "MargridTheSly",
    "MasterOfWhispers",
    "Melonni",
    "MOX",
    "Norgu",
    "Olias",
    "Razah",
    "Tahlkora",
    "Zenmai",
    "ZhedShadowhoof",
    "Anton",
    "Gwen",
    "Hayda",
    "Jora",
    "Kahmu",
    "KeiranThackeray",
    "Livia",
    "Ogden",
    "PyreFierceshot",
    "Vekk",
    "Xandra",
];
const EOTN_MISSIONS: [&str; 11] = [
    "Finding_the_Bloodstone_mission",
    "The_Elusive_Golemancer_mission",
    "Genius_Operated_Living_Enchanted_Manifestation_mission",
    "Against_the_Charr_mission",
    "Warband_of_brothers_mission",
    "Assault_on_the_Stronghold_mission",
    "Curse_of_the_Nornbear_mission",
    "A_Gate_Too_Far_mission",
    "Blood_Washes_Blood_mission",
    "Destructions_Depths_mission",
    "A_Time_for_Heroes_mission",
];
const DUNGEONS: [&str; 18] = [
    "Catacombs_of_Kathandrax_Level_1",
    "Rragars_Menagerie_Level_1",
    "Cathedral_of_Flames_Level_1",
    "Ooze_Pit_mission",
    "Darkrime_Delves_Level_1",
    "Frostmaws_Burrows_Level_1",
    "Sepulchre_of_Dragrimmar_Level_1",
    "Ravens_Point_Level_1",
    "Vloxen_Excavations_Level_1",
    "Bogroot_Growths_Level_1",
    "Bloodstone_Caves_Level_1",
    "Shards_of_Orr_Level_1",
    "Oolas_Lab_Level_1",
    "Arachnis_Haunt_Level_1",
    "Slavers_Exile_Level_1",
    "Fronis_Irontoes_Lair_mission",
    "Secret_Lair_of_the_Snowmen",
    "Heart_of_the_Shiverpeaks_Level_1",
];

/// The list of `campaign` in `lists`.
fn list(lists: &[(u32, &'static [u32])], campaign: u32) -> &'static [u32] {
    lists
        .iter()
        .find(|(c, _)| *c == campaign)
        .map_or(&[], |(_, l)| l)
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(clippy::too_many_lines, reason = "one pass over every list")]
fn the_lists_name_gwtoolbox_s_entries_in_the_retail_exe() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let skills = SkillData::from_exe(&exe).expect("skill table");
    let missions = MissionNames::open(&exe).expect("the mission table");
    let heroes = crate::party::hero_name_ids();
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let mut wrong = Vec::new();
    let check = |s: &mut StringService, what: &str, id: u32, name: Option<u32>, gwca: &str| {
        let got = name.map_or_else(
            || "<no row>".to_owned(),
            |n| one(s, StringKey::Id(n)).map_or_else(|e| format!("<{e}>"), |t| plain(&t)),
        );
        (!norm(&got).starts_with(&want(gwca)) && !KNOWN.contains(&gwca))
            .then(|| format!("{what} {id}: {gwca} / {got}"))
    };
    let skill_lists: [(&[u32], &[&str], bool); 8] = [
        (list(&data::ELITE_SKILLS, campaign::CORE), &ELITE_CORE, true),
        (list(&data::PVE_SKILLS, campaign::CORE), &PVE_CORE, false),
        (
            list(&data::ELITE_SKILLS, campaign::PROPHECIES),
            &ELITE_PROPHECIES,
            true,
        ),
        (
            list(&data::PVE_SKILLS, campaign::FACTIONS),
            &PVE_FACTIONS,
            false,
        ),
        (
            list(&data::ELITE_SKILLS, campaign::FACTIONS),
            &ELITE_FACTIONS,
            true,
        ),
        (
            list(&data::PVE_SKILLS, campaign::NIGHTFALL),
            &PVE_NIGHTFALL,
            false,
        ),
        (
            list(&data::ELITE_SKILLS, campaign::NIGHTFALL),
            &ELITE_NIGHTFALL,
            true,
        ),
        (
            list(&data::PVE_SKILLS, campaign::EYE_OF_THE_NORTH),
            &PVE_EOTN,
            false,
        ),
    ];
    for (ids, names, elite) in skill_lists {
        assert_eq!(ids.len(), names.len());
        for (&id, name) in ids.iter().zip(names) {
            let row = skills.get(SkillId(id));
            if elite && row.is_none_or(|r| r.flags.0 & crate::skill::SkillFlags::ELITE == 0) {
                wrong.push(format!("skill {id}: {name} is not elite"));
            }
            wrong.extend(check(&mut s, "skill", id, row.map(|r| r.name_id), name));
        }
    }
    let hero_ids: Vec<u32> = data::HEROES
        .iter()
        .flat_map(|(_, l)| l.iter().copied())
        .collect();
    assert_eq!(hero_ids.len(), HEROES.len());
    for (&id, name) in hero_ids.iter().zip(HEROES) {
        let n = usize::try_from(id)
            .ok()
            .and_then(|i| heroes.get(i))
            .copied();
        wrong.extend(check(&mut s, "hero", id, n, name));
    }
    for (ids, names) in [
        (&data::EOTN_MISSIONS[..], &EOTN_MISSIONS[..]),
        (&data::DUNGEONS[..], &DUNGEONS[..]),
    ] {
        for (&id, name) in ids.iter().zip(names) {
            let n = u16::try_from(id).ok().and_then(|m| missions.name_id(m));
            wrong.extend(check(&mut s, "map", id, n, name));
        }
    }
    let tables = MapTables::open(&exe).expect("map tables");
    let rows: Vec<AreaRow> = (0..missions.len())
        .map(|m| {
            let m16 = u16::try_from(m).unwrap_or(u16::MAX);
            let (kind, flags) = missions.kind_flags(m16).unwrap_or_default();
            AreaRow {
                campaign: missions.chapter(m16).unwrap_or_default(),
                region: missions.region(m16).unwrap_or_default(),
                kind,
                flags,
                thumbnail: tables.thumbnails.get(m).copied().unwrap_or_default(),
                name_id: missions.name_id(m16).unwrap_or_default(),
            }
        })
        .collect();
    let areas = Areas::from_rows(&rows);
    let count =
        |m: &std::collections::BTreeMap<u32, Vec<u32>>, c: u32| m.get(&c).map_or(0, Vec::len);
    for c in [
        campaign::PROPHECIES,
        campaign::FACTIONS,
        campaign::NIGHTFALL,
        campaign::EYE_OF_THE_NORTH,
    ] {
        println!(
            "campaign {c}: {} missions, {} outposts, {} vanquishes",
            count(&areas.missions, c),
            count(&areas.outposts, c),
            count(&areas.vanquishes, c)
        );
        let names: Vec<String> = areas
            .missions
            .get(&c)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .map(|&m| {
                u16::try_from(m)
                    .ok()
                    .and_then(|m| missions.name_id(m))
                    .and_then(|n| one(&mut s, StringKey::Id(n)).ok())
                    .map_or_else(String::new, |t| plain(&t))
            })
            .collect();
        println!("  missions: {names:?}");
    }
    let got = [
        count(&areas.missions, campaign::PROPHECIES),
        count(&areas.missions, campaign::FACTIONS),
        count(&areas.missions, campaign::NIGHTFALL),
        count(&areas.vanquishes, campaign::PROPHECIES),
        count(&areas.vanquishes, campaign::FACTIONS),
        count(&areas.vanquishes, campaign::NIGHTFALL),
    ];
    // Factions: the 13 missions and the four alternates GWToolbox's rule
    // also lists (Vizunah Square's two quarters, Unwaking Waters' two sides).
    assert_eq!(got, [25, 17, 20, 54, 33, 34], "the titles' counts");
    assert!(wrong.is_empty(), "entries that differ: {wrong:#?}");
}
