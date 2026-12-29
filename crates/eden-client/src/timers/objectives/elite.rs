//! GWToolbox's elite-area objective sets
//! (`ObjectiveTimerWindow.cpp` `AddDoAObjectiveSet` 609–757,
//! `AddUrgozObjectiveSet` 759–797, `AddDeepObjectiveSet` 799–856,
//! `AddFoWObjectiveSet` 858–876, `AddUWObjectiveSet` 878–897,
//! `AddToPKObjectiveSet` 899–934) and `AddObjectiveSet(map)`'s table
//! (452–577). The ids are GWToolbox's: door object ids, coded-string units of
//! NPC lines and zone messages, quest-goal ids and NPC models; which of them
//! the retail data confirms is in `retail.rs`.
//!
//! Source: transcribed from GWToolbox++ `ObjectiveTimerWindow.cpp` and GWCA
//! `Constants/Maps.h` / `Constants/AgentIDs.h` (`origin/dev` `090f4ef59`). Map
//! ids are checked by `client_ids`; the model and door ids are GWCA's.

use std::time::Instant;

use super::{Completes, Name, Objective, ObjectiveSet, Trigger};

/// GWCA `MapID`s of the elite areas (`Constants/Maps.h` ordinals).
pub mod map {
    /// `The_Fissure_of_Woe`.
    pub const THE_FISSURE_OF_WOE: u32 = 34;
    /// `The_Underworld`.
    pub const THE_UNDERWORLD: u32 = 72;
    /// `Urgozs_Warren`.
    pub const URGOZS_WARREN: u32 = 266;
    /// `The_Deep`.
    pub const THE_DEEP: u32 = 307;
    /// `The_Hall_of_Heroes`.
    pub const THE_HALL_OF_HEROES: u32 = 344;
    /// `The_Courtyard`.
    pub const THE_COURTYARD: u32 = 345;
    /// `Scarred_Earth`.
    pub const SCARRED_EARTH: u32 = 346;
    /// `The_Underworld_PvP`: the Tomb of the Primeval Kings' first map.
    pub const THE_UNDERWORLD_PVP: u32 = 347;
    /// `Domain_of_Anguish` in GWCA; the client names map 474 "Gate of Anguish" (`client_ids`).
    pub const DOMAIN_OF_ANGUISH: u32 = 474;
}

/// `CheckIsMapLoaded`: the Domain of Anguish's map file
/// (`InstanceLoadFile::map_fileID == 219215`).
pub const DOA_MAP_FILE: u32 = 219_215;

/// GWCA `RegionType::ExplorableZone`: the Underworld `PvP` map starts the
/// Tomb's set only as one.
pub const EXPLORABLE_ZONE: u32 = 2;

/// `DoACompleteZone`'s first unit (`packet->message[0] == 0x8101`).
pub const DOA_ZONE_PREFIX: u16 = 0x8101;

/// `ManipulateMapObject::animation_type` of a door opening.
pub const DOOR_OPENING: u8 = 16;
/// `animation_type` of a door closing.
pub const DOOR_CLOSING: u8 = 3;
/// `animation_stage` of the movement's start.
pub const DOOR_STAGE_START: u32 = 2;

/// `DoA_ObjId`: the second unit of a `DoACompleteZone` message.
pub mod doa_zone {
    /// `Foundry`.
    pub const FOUNDRY: u32 = 0x273F;
    /// `Veil`.
    pub const VEIL: u32 = 0x2740;
    /// `Gloom`.
    pub const GLOOM: u32 = 0x2741;
    /// `City`.
    pub const CITY: u32 = 0x2742;
}

/// `DoorID`: the map objects (`ManipulateMapObject::object_id`) whose
/// opening or closing the sets key on. Each is a section-4 prop tag of its
/// set's map in the archive, but `53071` (`elite::retail`).
pub mod door {
    /// `Deep_room_1_first`.
    pub const DEEP_ROOM_1_FIRST: u32 = 12669;
    /// `Deep_room_1_second`.
    pub const DEEP_ROOM_1_SECOND: u32 = 11692;
    /// `Deep_room_2_first`.
    pub const DEEP_ROOM_2_FIRST: u32 = 54552;
    /// `Deep_room_2_second`.
    pub const DEEP_ROOM_2_SECOND: u32 = 1760;
    /// `Deep_room_3_first`.
    pub const DEEP_ROOM_3_FIRST: u32 = 45425;
    /// `Deep_room_3_second`.
    pub const DEEP_ROOM_3_SECOND: u32 = 48290;
    /// `Deep_room_4_first`.
    pub const DEEP_ROOM_4_FIRST: u32 = 40330;
    /// `Deep_room_4_second`.
    pub const DEEP_ROOM_4_SECOND: u32 = 60114;
    /// `Deep_room_5`.
    pub const DEEP_ROOM_5: u32 = 29594;
    /// `Deep_room_6`.
    pub const DEEP_ROOM_6: u32 = 49742;
    /// `Deep_room_7`.
    pub const DEEP_ROOM_7: u32 = 55680;
    /// `Deep_room_11`: always open; starts room 11 when it comes in range.
    pub const DEEP_ROOM_11: u32 = 28961;
    /// `DoA_foundry_entrance_r1`.
    pub const DOA_FOUNDRY_ENTRANCE_R1: u32 = 39534;
    /// `DoA_foundry_r1_r2`.
    pub const DOA_FOUNDRY_R1_R2: u32 = 6356;
    /// `DoA_foundry_r2_r3`.
    pub const DOA_FOUNDRY_R2_R3: u32 = 45276;
    /// `DoA_foundry_r3_r4`.
    pub const DOA_FOUNDRY_R3_R4: u32 = 55421;
    /// `DoA_foundry_r4_r5`.
    pub const DOA_FOUNDRY_R4_R5: u32 = 49719;
    /// `DoA_foundry_r5_bb`.
    pub const DOA_FOUNDRY_R5_BB: u32 = 45667;
    /// `DoA_city_entrance`.
    pub const DOA_CITY_ENTRANCE: u32 = 63939;
    /// `DoA_city_wall`.
    pub const DOA_CITY_WALL: u32 = 54727;
    /// `DoA_veil_360_left`.
    pub const DOA_VEIL_360_LEFT: u32 = 13005;
    /// `DoA_veil_360_middle`.
    pub const DOA_VEIL_360_MIDDLE: u32 = 11772;
    /// `DoA_veil_360_right`.
    pub const DOA_VEIL_360_RIGHT: u32 = 28851;
    /// `DoA_veil_derv`.
    pub const DOA_VEIL_DERV: u32 = 56510;
    /// `DoA_veil_ranger`.
    pub const DOA_VEIL_RANGER: u32 = 4753;
    /// `DoA_veil_trench_necro`.
    pub const DOA_VEIL_TRENCH_NECRO: u32 = 46650;
    /// `DoA_veil_trench_mes` (`Deep_room_5`'s value).
    pub const DOA_VEIL_TRENCH_MES: u32 = 29594;
    /// `DoA_veil_trench_ele` (`Deep_room_6`'s value).
    pub const DOA_VEIL_TRENCH_ELE: u32 = 49742;
    /// `DoA_veil_trench_monk` (`Deep_room_7`'s value).
    pub const DOA_VEIL_TRENCH_MONK: u32 = 55680;
    /// `DoA_veil_trench_gloom` (`Deep_room_11`'s value).
    pub const DOA_VEIL_TRENCH_GLOOM: u32 = 28961;
    /// Urgoz's Warren's zone doors (`AddUrgozObjectiveSet`, literal ids).
    pub const URGOZ_ZONES: [u32; 9] =
        [45420, 11692, 54552, 1760, 40330, 60114, 37191, 35500, 34278];
    /// The three doors any of which starts Urgoz's zone 11; `53071` names
    /// no prop in the retail map (kept as GWToolbox writes it).
    pub const URGOZ_ZONE_11: [u32; 3] = [15529, 45631, 53071];
}

/// NPC models (`AgentLiving::player_number`) and the team tokens
/// (`allegiance_bits`) they change to.
pub mod model {
    /// The Black Beast of Arrgh (`AddDoAObjectiveSet`'s literal; "all 3 are
    /// the same").
    pub const BLACK_BEAST: u32 = 5221;
    /// Its token when it ends (`0x6E6F6E63`).
    pub const BLACK_BEAST_TOKEN: u32 = 0x6E6F_6E63;
    /// GWCA `ModelID::UW::Dhuum`.
    pub const DHUUM: u32 = 2396;
    /// Dhuum's token when his fight starts (`0x6D6F6E31`).
    pub const DHUUM_TOKEN: u32 = 0x6D6F_6E31;
}

/// `UW`'s Dhuum goal (`AddEndEvent(ObjectiveDone, 157)`).
pub const DHUUM_GOAL: u32 = 157;

/// Coded-string units the sets key on (GWToolbox's `count` leading units,
/// `0` matching any).
pub mod line {
    /// The Fury: "Ah, you have finally arrived. …".
    pub const FURY: [u16; 4] = [0x8101, 0x273D, 0x98DB, 0xB91A];
    /// The Veil's Tendrils (GWToolbox writes a fifth unit, `0x1BE4`, past its
    /// count of 4).
    pub const TENDRILS: [u16; 4] = [0x8101, 0x34C1, 0x9FA1, 0xED8F];
    /// The Gloom's cave starts.
    pub const CAVE_START: [u16; 4] = [0x8101, 0x5765, 0x9846, 0xA72B];
    /// The Gloom's cave ends.
    pub const CAVE_END: [u16; 4] = [0x8101, 0x5767, 0xA547, 0xB2C2];
    /// The Gloom's Darknesses.
    pub const DARKNESSES: [u16; 4] = [0x8101, 0x273B, 0xB5DB, 0x8B13];
    /// Kanaxai, room 10: "You mortals may be here to defeat me, …".
    pub const KANAXAI_R10: [u16; 4] = [0x5339, 0xA7BA, 0xC67B, 0x5D81];
    /// Kanaxai, room 12: "So, you have passed through the depths of the
    /// Jade Sea, …".
    pub const KANAXAI_R12: [u16; 4] = [0x533A, 0xED06, 0x815D, 0x5FFB];
    /// Kanaxai, room 13: "I am Kanaxai, creator of nightmares. …".
    pub const KANAXAI_R13: [u16; 4] = [0x533B, 0xCAA6, 0xFDA9, 0x3277];
    /// Kanaxai, room 15: "What gives you the right to enter my lair? …".
    pub const KANAXAI_R15: [u16; 4] = [0x533D, 0x9EB1, 0x8BEE, 0x2637];
    /// Urgoz's end (two server messages).
    pub const URGOZ_END: [[u16; 6]; 2] =
        [[0x6C9C, 0, 0, 0, 0, 0x2810], [0x6C9C, 0, 0, 0, 0, 0x1488]];
    /// Kanaxai's end (two server messages).
    pub const DEEP_END: [[u16; 6]; 2] =
        [[0x6D4D, 0, 0, 0, 0, 0x2810], [0x6D4D, 0, 0, 0, 0, 0x1488]];
}

/// `AddObjectiveSet(map)`: the set a map starts, if any (`zone_kind`: the
/// map's region type, for the Tomb's).
#[must_use]
pub fn for_map(
    mission: u32,
    zone_kind: Option<u32>,
    run_start: Instant,
    now: Instant,
) -> Option<ObjectiveSet> {
    match mission {
        map::URGOZS_WARREN => Some(urgoz(run_start, now)),
        map::THE_DEEP => Some(deep(run_start, now)),
        map::THE_FISSURE_OF_WOE => Some(fow(run_start)),
        map::THE_UNDERWORLD => Some(uw(run_start)),
        map::THE_UNDERWORLD_PVP if zone_kind == Some(EXPLORABLE_ZONE) => Some(topk(run_start, now)),
        _ => ObjectiveSet::dungeon(mission, run_start, now),
    }
}

fn label(name: &'static str) -> Objective {
    Objective::new(Name::Label(name))
}

/// `AddUrgozObjectiveSet`.
#[must_use]
pub fn urgoz(run_start: Instant, now: Instant) -> ObjectiveSet {
    const ZONES: [&str; 9] = [
        "Zone 2 | Life Drain",
        "Zone 3 | Levers",
        "Zone 4 | Bridge Wolves",
        "Zone 5 | More Wolves",
        "Zone 6 | Energy Drain",
        "Zone 7 | Exhaustion",
        "Zone 8 | Pillars",
        "Zone 9 | Blood Drinkers",
        "Zone 10 | Bridge",
    ];
    let mut set = ObjectiveSet::new(map::URGOZS_WARREN, run_start);
    let first = set.add(label("Zone 1 | Weakness"), Completes::Previous(0));
    set.set_started(first, now);
    for (name, door) in ZONES.into_iter().zip(door::URGOZ_ZONES) {
        set.add_after_all(label(name).on_start(Trigger::DoorOpen(door)));
    }
    let mut last = label("Zone 11 | Urgoz");
    for d in door::URGOZ_ZONE_11 {
        last = last.on_start(Trigger::DoorOpen(d));
    }
    for end in &line::URGOZ_END {
        last = last.on_end(Trigger::ServerMessage(end));
    }
    set.add_after_all(last);
    set
}

/// `AddDeepObjectiveSet`.
#[must_use]
#[allow(clippy::similar_names, reason = "the rooms' own numbers")]
pub fn deep(run_start: Instant, now: Instant) -> ObjectiveSet {
    use door::{
        DEEP_ROOM_1_FIRST as R1A, DEEP_ROOM_1_SECOND as R1B, DEEP_ROOM_2_FIRST as R2A,
        DEEP_ROOM_2_SECOND as R2B, DEEP_ROOM_3_FIRST as R3A, DEEP_ROOM_3_SECOND as R3B,
        DEEP_ROOM_4_FIRST as R4A, DEEP_ROOM_4_SECOND as R4B,
    };
    let mut set = ObjectiveSet::new(map::THE_DEEP, run_start);
    let rooms: [(&str, [u32; 2]); 4] = [
        ("Room 1 | Soothing", [R1A, R1B]),
        ("Room 2 | Death", [R2A, R2B]),
        ("Room 3 | Surrender", [R3A, R3B]),
        ("Room 4 | Exposure", [R4A, R4B]),
    ];
    for (name, [a, b]) in rooms {
        let i = set.add(
            label(name)
                .on_end(Trigger::DoorOpen(a))
                .on_end(Trigger::DoorOpen(b)),
            Completes::Previous(0),
        );
        set.set_started(i, now);
    }
    let mut room5 = label("Room 5 | Pain");
    for d in [R1A, R1B, R2A, R2B, R3A, R3B, R4A, R4B] {
        room5 = room5.on_start(Trigger::DoorOpen(d));
    }
    set.add(room5, Completes::Previous(0));
    set.add_after_all(label("Room 6 | Lethargy").on_start(Trigger::DoorOpen(door::DEEP_ROOM_5)));
    set.add_after_all(label("Room 7 | Depletion").on_start(Trigger::DoorOpen(door::DEEP_ROOM_6)));
    // "8 and 9 together because theres no boundary between".
    set.add_after_all(
        label("Room 8-9 | Failure/Shadows").on_start(Trigger::DoorOpen(door::DEEP_ROOM_7)),
    );
    set.add_after_all(
        label("Room 10 | Scorpion").on_start(Trigger::DisplayDialogue(&line::KANAXAI_R10)),
    );
    set.add_after_all(label("Room 11 | Fear").on_start(Trigger::DoorOpen(door::DEEP_ROOM_11)));
    set.add_after_all(
        label("Room 12 | Depletion").on_start(Trigger::DisplayDialogue(&line::KANAXAI_R12)),
    );
    set.add_after_all(
        label("Room 13-14 | Decay/Torment").on_start(Trigger::DisplayDialogue(&line::KANAXAI_R13)),
    );
    let mut last =
        label("Room 15 | Kanaxai").on_start(Trigger::DisplayDialogue(&line::KANAXAI_R15));
    for end in &line::DEEP_END {
        last = last.on_end(Trigger::ServerMessage(end));
    }
    set.add_after_all(last);
    set
}

/// `AddFoWObjectiveSet`: eleven quest goals.
#[must_use]
pub fn fow(run_start: Instant) -> ObjectiveSet {
    const GOALS: [(&str, u32); 11] = [
        ("ToC", 309),
        ("Wailing Lord", 310),
        ("Griffons", 311),
        ("Defend", 312),
        ("Forge", 313),
        ("Menzies", 314),
        ("Restore", 315),
        ("Khobay", 316),
        ("ToS", 317),
        ("Burning Forest", 318),
        ("The Hunt", 319),
    ];
    let mut set = ObjectiveSet::new(map::THE_FISSURE_OF_WOE, run_start);
    for (name, id) in GOALS {
        set.add_quest(name, id);
    }
    set
}

/// `AddUWObjectiveSet`: ten quest goals and Dhuum.
#[must_use]
pub fn uw(run_start: Instant) -> ObjectiveSet {
    const GOALS: [(&str, u32); 10] = [
        ("Chamber", 146),
        ("Restore", 147),
        ("Escort", 148),
        ("UWG", 149),
        ("Vale", 150),
        ("Waste", 151),
        ("Pits", 152),
        ("Planes", 153),
        ("Mnts", 154),
        ("Pools", 155),
    ];
    let mut set = ObjectiveSet::new(map::THE_UNDERWORLD, run_start);
    for (name, id) in GOALS {
        set.add_quest(name, id);
    }
    set.add(
        label("Dhuum")
            .on_start(Trigger::AgentUpdateAllegiance {
                model: model::DHUUM,
                bits: model::DHUUM_TOKEN,
            })
            .on_end(Trigger::ObjectiveDone(DHUUM_GOAL)),
        Completes::Previous(0),
    );
    set
}

/// `AddToPKObjectiveSet`: each of the four maps from its load to its
/// countdown, the first already started (the labels are the maps' English
/// names, where GWToolbox resolves the client's).
#[must_use]
pub fn topk(run_start: Instant, now: Instant) -> ObjectiveSet {
    const MAPS: [(&str, u32); 4] = [
        ("The Underworld", map::THE_UNDERWORLD_PVP),
        ("Scarred Earth", map::SCARRED_EARTH),
        ("The Courtyard", map::THE_COURTYARD),
        ("The Hall of Heroes", map::THE_HALL_OF_HEROES),
    ];
    let mut set = ObjectiveSet::new(map::THE_UNDERWORLD_PVP, run_start);
    for (name, m) in MAPS {
        set.add(
            label(name)
                .on_start(Trigger::InstanceLoadInfo(m))
                .on_end(Trigger::CountdownStart(m)),
            Completes::Previous(0),
        );
    }
    set.set_started(0, now);
    set
}

/// `AddDoAObjectiveSet`'s spawns: Mallyx's, then each area's (foundry,
/// city, veil, gloom).
const MALLYX_SPAWN: [f32; 2] = [-3931.0, -6214.0];
const AREA_SPAWNS: [[f32; 2]; 4] = [
    [-10514.0, 15231.0],
    [-18575.0, -8833.0],
    [364.0, -10445.0],
    [16034.0, 1244.0],
];

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The area nearest `spawn` (`0` foundry … `3` gloom), `None` nearer
/// Mallyx's spawn ("we're doing mallyx, not doa!").
#[must_use]
pub fn doa_start_area(spawn: [f32; 2]) -> Option<usize> {
    let mut best = distance(spawn, MALLYX_SPAWN);
    let mut area = None;
    for (i, &at) in AREA_SPAWNS.iter().enumerate() {
        let d = distance(spawn, at);
        if best > d {
            best = d;
            area = Some(i);
        }
    }
    area
}

/// `AddDoAObjectiveSet`: the four areas from the one spawned in, each started
/// by the zone before it (and the Foundry by its entrance door) and ended by
/// its own `DoACompleteZone`; `detailed` (`show_detailed_objectives`, on)
/// adds their rooms. `None` for a Mallyx run.
#[must_use]
pub fn doa(
    spawn: [f32; 2],
    detailed: bool,
    run_start: Instant,
    now: Instant,
) -> Option<ObjectiveSet> {
    let start = doa_start_area(spawn)?;
    let mut set = ObjectiveSet::new(map::DOMAIN_OF_ANGUISH, run_start);
    let areas: [fn(&mut ObjectiveSet, bool); 4] = [foundry, city, veil, gloom];
    for i in 0..areas.len() {
        if let Some(add) = areas.get(
            start
                .saturating_add(i)
                .checked_rem(areas.len())
                .unwrap_or(0),
        ) {
            add(&mut set, detailed);
        }
    }
    set.set_started(0, now);
    Some(set)
}

fn child(set: &mut ObjectiveSet, parent: usize, objective: Objective, n: usize) {
    let c = set.add(objective, Completes::Previous(n));
    set.add_child(parent, c);
}

fn foundry(set: &mut ObjectiveSet, detailed: bool) {
    use door::{
        DOA_FOUNDRY_ENTRANCE_R1 as E, DOA_FOUNDRY_R1_R2 as D12, DOA_FOUNDRY_R2_R3 as D23,
        DOA_FOUNDRY_R3_R4 as D34, DOA_FOUNDRY_R4_R5 as D45, DOA_FOUNDRY_R5_BB as BB,
    };
    let parent = set.add_after_all(
        label("Foundry")
            .on_start(Trigger::DoACompleteZone(doa_zone::GLOOM))
            .on_start(Trigger::DoorOpen(E))
            .on_end(Trigger::DoACompleteZone(doa_zone::FOUNDRY)),
    );
    if !detailed {
        return;
    }
    let rooms = [
        ("Room 1", E, D12),
        ("Room 2", D12, D23),
        ("Room 3", D23, D34),
        ("Room 4", D34, D45),
    ];
    for (n, (name, close, open)) in rooms.into_iter().enumerate() {
        let room = label(name)
            .on_start(Trigger::DoorClose(close))
            .on_end(Trigger::DoorOpen(open));
        child(set, parent, room, n);
    }
    let beast = label("Black Beast").on_start(Trigger::DoorOpen(BB)).on_end(
        Trigger::AgentUpdateAllegiance {
            model: model::BLACK_BEAST,
            bits: model::BLACK_BEAST_TOKEN,
        },
    );
    child(set, parent, beast, 4);
    let fury = label("Fury")
        .on_start(Trigger::DisplayDialogue(&line::FURY))
        .on_end(Trigger::DoACompleteZone(doa_zone::FOUNDRY));
    child(set, parent, fury, 5);
}

fn city(set: &mut ObjectiveSet, detailed: bool) {
    let parent = set.add_after_all(
        label("City")
            .on_start(Trigger::DoACompleteZone(doa_zone::FOUNDRY))
            .on_end(Trigger::DoACompleteZone(doa_zone::CITY)),
    );
    if !detailed {
        return;
    }
    let outside = label("Outside")
        .on_start(Trigger::DoorOpen(door::DOA_CITY_ENTRANCE))
        .on_end(Trigger::DoorOpen(door::DOA_CITY_WALL));
    child(set, parent, outside, 0);
    let inside = label("Inside")
        .on_start(Trigger::DoorOpen(door::DOA_CITY_WALL))
        .on_end(Trigger::DoACompleteZone(doa_zone::CITY));
    child(set, parent, inside, 1);
}

fn veil(set: &mut ObjectiveSet, detailed: bool) {
    use door::{
        DOA_VEIL_360_LEFT, DOA_VEIL_360_MIDDLE, DOA_VEIL_360_RIGHT, DOA_VEIL_DERV, DOA_VEIL_RANGER,
        DOA_VEIL_TRENCH_ELE, DOA_VEIL_TRENCH_GLOOM, DOA_VEIL_TRENCH_MES, DOA_VEIL_TRENCH_MONK,
        DOA_VEIL_TRENCH_NECRO,
    };
    let parent = set.add_after_all(
        label("Veil")
            .on_start(Trigger::DoACompleteZone(doa_zone::CITY))
            .on_end(Trigger::DoACompleteZone(doa_zone::VEIL)),
    );
    if !detailed {
        return;
    }
    let opens = |name, doors: &[u32]| {
        doors
            .iter()
            .fold(label(name), |o, &d| o.on_start(Trigger::DoorOpen(d)))
    };
    let three_sixty = opens(
        "360",
        &[DOA_VEIL_360_LEFT, DOA_VEIL_360_MIDDLE, DOA_VEIL_360_RIGHT],
    );
    child(set, parent, three_sixty, 0);
    let underlords = opens("Underlords", &[DOA_VEIL_RANGER, DOA_VEIL_DERV]);
    child(set, parent, underlords, 1);
    let lords = opens(
        "Lords",
        &[
            DOA_VEIL_TRENCH_GLOOM,
            DOA_VEIL_TRENCH_MONK,
            DOA_VEIL_TRENCH_ELE,
            DOA_VEIL_TRENCH_MES,
            DOA_VEIL_TRENCH_NECRO,
        ],
    );
    child(set, parent, lords, 2);
    let tendrils = label("Tendrils")
        .on_start(Trigger::DisplayDialogue(&line::TENDRILS))
        .on_end(Trigger::DoACompleteZone(doa_zone::VEIL));
    child(set, parent, tendrils, 3);
}

fn gloom(set: &mut ObjectiveSet, detailed: bool) {
    let parent = set.add_after_all(
        label("Gloom")
            .on_start(Trigger::DoACompleteZone(doa_zone::VEIL))
            .on_end(Trigger::DoACompleteZone(doa_zone::GLOOM)),
    );
    if !detailed {
        return;
    }
    let cave = label("Cave")
        .on_start(Trigger::DisplayDialogue(&line::CAVE_START))
        .on_end(Trigger::DisplayDialogue(&line::CAVE_END));
    child(set, parent, cave, 0);
    let darknesses = label("Darknesses")
        .on_start(Trigger::DisplayDialogue(&line::DARKNESSES))
        .on_end(Trigger::DoACompleteZone(doa_zone::GLOOM));
    child(set, parent, darknesses, 1);
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod retail;
