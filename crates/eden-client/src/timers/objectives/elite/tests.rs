use std::time::{Duration, Instant};

use super::super::{Event, Name, ObjectiveSet, Status, Trigger, npc_model};
use super::{
    DHUUM_GOAL, EXPLORABLE_ZONE, doa, doa_start_area, doa_zone, door, for_map, line, map, model,
};

fn at(t0: Instant, ms: u64) -> Instant {
    t0.checked_add(Duration::from_millis(ms)).expect("in range")
}

fn status(set: &ObjectiveSet, name: &'static str) -> Status {
    set.objectives
        .iter()
        .find(|o| o.name == Name::Label(name))
        .map_or_else(|| panic!("{name} is in the set"), |o| o.status)
}

/// `Match` compares the units both have, a `0` matching any.
#[test]
fn text_triggers_compare_their_leading_units_with_wildcards() {
    let fury = Trigger::DisplayDialogue(&line::FURY);
    let said = [0x8101, 0x273D, 0x98DB, 0xB91A, 0x47B8, 0];
    assert!(fury.matches(&Event::DisplayDialogue(&said)));
    let other = [0x8101, 0x273D, 0x98DC, 0xB91A];
    assert!(!fury.matches(&Event::DisplayDialogue(&other)));
    assert!(
        !fury.matches(&Event::ServerMessage(&said)),
        "another event kind"
    );
    let urgoz = Trigger::ServerMessage(&line::URGOZ_END[1]);
    let message = [0x6C9C, 0x10A, 0x2B, 0x101, 0x100, 0x1488, 0x1];
    assert!(urgoz.matches(&Event::ServerMessage(&message)), "0 is any");
    let wrong_tail = [0x6C9C, 0x10A, 0x2B, 0x101, 0x100, 0x2811];
    assert!(!urgoz.matches(&Event::ServerMessage(&wrong_tail)));
}

/// The kind and every non-zero id must agree.
#[test]
fn id_triggers_match_the_same_kind_and_ids() {
    let open = Trigger::DoorOpen(door::DEEP_ROOM_5);
    assert!(open.matches(&Event::DoorOpen(door::DEEP_ROOM_5)));
    assert!(!open.matches(&Event::DoorOpen(door::DEEP_ROOM_6)));
    assert!(!open.matches(&Event::DoorClose(door::DEEP_ROOM_5)));
    let dhuum = Trigger::AgentUpdateAllegiance {
        model: model::DHUUM,
        bits: model::DHUUM_TOKEN,
    };
    let to = |bits| Event::AgentUpdateAllegiance {
        model: model::DHUUM,
        bits,
    };
    assert!(dhuum.matches(&to(model::DHUUM_TOKEN)));
    assert!(!dhuum.matches(&to(model::BLACK_BEAST_TOKEN)));
    assert!(Trigger::DungeonReward.matches(&Event::DungeonReward));
}

/// Each zone is `AddObjectiveAfterAll`; zone 11 ends on `0x6C9C … 0x1488`.
#[test]
fn urgoz_splits_on_its_doors_and_ends_on_the_server_message() {
    let t0 = Instant::now();
    let mut set = for_map(map::URGOZS_WARREN, None, t0, t0).expect("Urgoz");
    assert_eq!(set.objectives.len(), 11);
    assert_eq!(status(&set, "Zone 1 | Weakness"), Status::Started);
    assert!(!set.event(&Event::DoorOpen(door::URGOZ_ZONES[3]), at(t0, 60_000)));
    assert_eq!(status(&set, "Zone 5 | More Wolves"), Status::Started);
    assert_eq!(status(&set, "Zone 1 | Weakness"), Status::Completed);
    assert_eq!(
        status(&set, "Zone 2 | Life Drain"),
        Status::Completed,
        "after all"
    );
    set.event(&Event::DoorOpen(door::URGOZ_ZONE_11[2]), at(t0, 600_000));
    assert_eq!(status(&set, "Zone 10 | Bridge"), Status::Completed);
    let end = [0x6C9C, 0x10A, 0x2B, 0x101, 0x100, 0x2810];
    assert!(set.event(&Event::ServerMessage(&end), at(t0, 700_000)));
    assert!(!set.active);
    assert_eq!(set.duration, Some(700_000));
}

/// Rooms 1–4 start together, each ends on its own doors, and any of them starts
/// room 5 without closing others.
#[test]
fn the_deep_runs_its_first_four_rooms_together() {
    let t0 = Instant::now();
    let mut set = for_map(map::THE_DEEP, None, t0, t0).expect("the Deep");
    for room in [
        "Room 1 | Soothing",
        "Room 2 | Death",
        "Room 3 | Surrender",
        "Room 4 | Exposure",
    ] {
        assert_eq!(status(&set, room), Status::Started, "{room}");
    }
    set.event(&Event::DoorOpen(door::DEEP_ROOM_2_SECOND), at(t0, 90_000));
    assert_eq!(status(&set, "Room 2 | Death"), Status::Completed);
    assert_eq!(status(&set, "Room 1 | Soothing"), Status::Started);
    assert_eq!(status(&set, "Room 5 | Pain"), Status::Started);
    let r10 = [0x5339, 0xA7BA, 0xC67B, 0x5D81, 0x0];
    set.event(&Event::DisplayDialogue(&r10), at(t0, 900_000));
    assert_eq!(status(&set, "Room 10 | Scorpion"), Status::Started);
    assert_eq!(status(&set, "Room 1 | Soothing"), Status::Completed);
}

/// `AddQuestObjective(name, id)`; Dhuum starts on his token and ends on goal
/// 157, and the last goal done ends the run.
#[test]
fn the_underworld_follows_its_goals_and_dhuum_s_token() {
    let t0 = Instant::now();
    let mut set = for_map(map::THE_UNDERWORLD, None, t0, t0).expect("UW");
    set.event(&Event::ObjectiveStarted(147), at(t0, 1_000));
    assert_eq!(status(&set, "Restore"), Status::Started);
    assert_eq!(status(&set, "Chamber"), Status::NotStarted);
    set.event(&Event::ObjectiveDone(147), at(t0, 2_000));
    assert_eq!(status(&set, "Restore"), Status::Completed);
    let token = |bits| Event::AgentUpdateAllegiance {
        model: model::DHUUM,
        bits,
    };
    set.event(&token(model::BLACK_BEAST_TOKEN), at(t0, 3_000));
    assert_eq!(status(&set, "Dhuum"), Status::NotStarted);
    set.event(&token(model::DHUUM_TOKEN), at(t0, 4_000));
    assert_eq!(status(&set, "Dhuum"), Status::Started);
    for id in 146..=155 {
        set.event(&Event::ObjectiveDone(id), at(t0, 5_000));
    }
    assert!(set.active);
    assert!(set.event(&Event::ObjectiveDone(DHUUM_GOAL), at(t0, 6_000)));
    assert!(!set.active);
    let fow = for_map(map::THE_FISSURE_OF_WOE, None, t0, t0).expect("FoW");
    assert_eq!(fow.objectives.len(), 11);
}

/// The nearest spawn picks the first area, the rest follow round; each area's
/// zone message ends it and its rooms and starts the next.
#[test]
fn the_domain_of_anguish_starts_where_the_party_spawns() {
    let t0 = Instant::now();
    assert_eq!(doa_start_area([-3900.0, -6200.0]), None, "Mallyx");
    assert_eq!(doa_start_area([400.0, -10400.0]), Some(2), "the Veil");
    let plain = doa([400.0, -10400.0], false, t0, t0).expect("DoA");
    let names: Vec<Name> = plain.objectives.iter().map(|o| o.name).collect();
    assert_eq!(
        names,
        ["Veil", "Gloom", "Foundry", "City"].map(Name::Label),
        "from the Veil, round"
    );
    let mut set = doa([400.0, -10400.0], true, t0, t0).expect("DoA");
    // Veil + 4 rooms, Gloom + 2, Foundry + 6, City + 2.
    assert_eq!(set.objectives.len(), 5 + 3 + 7 + 3);
    assert_eq!(status(&set, "Veil"), Status::Started);
    set.event(&Event::DoorOpen(door::DOA_VEIL_RANGER), at(t0, 60_000));
    assert_eq!(status(&set, "Underlords"), Status::Started);
    assert_eq!(set.objectives[2].indent, 1);
    set.event(&Event::DoACompleteZone(doa_zone::VEIL), at(t0, 120_000));
    assert_eq!(status(&set, "Underlords"), Status::Completed, "a child");
    assert_eq!(status(&set, "Gloom"), Status::Started);
    assert_eq!(status(&set, "Foundry"), Status::NotStarted);
}

/// Only the `PvP` map as an explorable zone; each map from its load to its
/// countdown.
#[test]
fn the_tomb_times_each_map_to_its_countdown() {
    let t0 = Instant::now();
    assert!(for_map(map::THE_UNDERWORLD_PVP, Some(4), t0, t0).is_none());
    let mut set =
        for_map(map::THE_UNDERWORLD_PVP, Some(EXPLORABLE_ZONE), t0, t0).expect("the Tomb");
    assert_eq!(status(&set, "The Underworld"), Status::Started);
    set.event(
        &Event::CountdownStart(map::THE_UNDERWORLD_PVP),
        at(t0, 30_000),
    );
    assert_eq!(status(&set, "The Underworld"), Status::Completed);
    set.event(&Event::InstanceLoadInfo(map::SCARRED_EARTH), at(t0, 40_000));
    assert_eq!(status(&set, "Scarred Earth"), Status::Started);
}

/// Only the `0x2000_0000` tag.
#[test]
fn an_npc_model_is_the_tagged_id_s_low_bits() {
    assert_eq!(npc_model(0x2000_095C), Some(0x95C));
    assert_eq!(npc_model(0x3000_0001), None);
}
