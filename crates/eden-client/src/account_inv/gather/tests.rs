use std::time::{Duration, Instant};

use super::{
    AREA_GUILD_HALL, AREA_PVP, Gather, STAGE_TIMEOUT, Seen, Stage, Step, toolbox_disabled,
};
use crate::{CharacterCard, CharacterName};

/// A card named `name` in map `map`.
fn card(name: &str, map: u16, pvp: bool) -> CharacterCard {
    CharacterCard {
        name: CharacterName::new(name.to_owned()),
        error: 0,
        last_outpost: map,
        campaign: 1,
        level: 20,
        is_pvp: pvp,
        helm_shown: true,
        has_guild: false,
        primary_profession: 1,
        secondary_profession: 0,
        appearance_word: 0,
        worn: Vec::new(),
        dye: Vec::new(),
        beta_modes: crate::qol::beta_modes::BetaModes::NONE,
    }
}

/// Map 4 is a guild hall, map 5 a `PvP` map, the rest plain outposts.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the gather's area-flags callback shape"
)]
fn flags(map: u16) -> Option<u32> {
    match map {
        4 => Some(AREA_GUILD_HALL),
        5 => Some(1),
        _ => Some(0),
    }
}

fn ready(playing: usize, captured: bool) -> Seen {
    Seen {
        ready: true,
        playing: Some(playing),
        captured,
    }
}

/// `Start` and `NextCharacter`: the others in reverse roster order, the
/// playing one last; a `PvP` character and one in a guild hall or a `PvP`
/// map are skipped. Catches the skip rules dropped or the queue popped from the
/// front.
#[test]
fn every_other_character_is_played_then_the_first_one_again() {
    let cards = [
        card("A", 449, false),
        card("B", 4, false),
        card("C", 449, false),
        card("D", 449, true),
        card("E", 5, false),
        card("F", 55, false),
    ];
    let now = Instant::now();
    let mut g = Gather::begin(&cards, 2, &flags, now).expect("a card");
    assert_eq!(g.remaining(), 3, "C, A, F");
    let mut playing = 2;
    let mut played = Vec::new();
    for _ in 0..20 {
        match g.step(ready(playing, true), now) {
            Some(Step::Switch(to)) => {
                played.push(to);
                playing = to;
            }
            Some(Step::Done) => break,
            Some(Step::TimedOut) => panic!("timed out"),
            None => {}
        }
    }
    assert_eq!(played, [5, 0, 2]);
    assert_eq!(g.step(ready(playing, true), now), Some(Step::Done));
}

/// `WaitForCharacterLoad`: nothing while the map loads or before the asked
/// character's snapshot; a lone character is not played again.
/// Catches a next switch before the snapshot.
#[test]
fn the_next_character_waits_for_the_snapshot() {
    let cards = [card("A", 449, false), card("B", 449, false)];
    let now = Instant::now();
    let mut g = Gather::begin(&cards, 0, &flags, now).expect("a card");
    assert_eq!(g.step(Seen::default(), now), None, "loading");
    assert_eq!(g.step(ready(0, true), now), Some(Step::Switch(1)));
    assert_eq!(g.stage(), Stage::WaitForCharacterLoad);
    g.arrived(now);
    assert_eq!(g.step(ready(1, false), now), None, "no snapshot yet");
    assert_eq!(g.stage(), Stage::WaitForCharacterLoad);
    assert_eq!(g.step(ready(1, true), now), None);
    assert_eq!(g.step(ready(1, true), now), Some(Step::Switch(0)));

    let lone = [card("A", 449, false)];
    let mut g = Gather::begin(&lone, 0, &flags, now).expect("a card");
    assert_eq!(g.step(ready(0, true), now), None, "already playing");
    assert_eq!(g.step(ready(0, true), now), None);
    assert_eq!(g.step(ready(0, true), now), Some(Step::Done));
    assert!(Gather::begin(&lone, 1, &flags, now).is_none());
}

/// The stage clock: past 10 s the scan stops, even while loading; the
/// world's arrival restarts it. Catches the timeout dropped or checked only
/// once the map is ready.
#[test]
fn a_stage_past_ten_seconds_stops_the_scan() {
    let cards = [card("A", 449, false), card("B", 449, false)];
    let now = Instant::now();
    let mut g = Gather::begin(&cards, 0, &flags, now).expect("a card");
    assert_eq!(g.step(ready(0, true), now), Some(Step::Switch(1)));
    let late = now + STAGE_TIMEOUT + Duration::from_millis(1);
    let mut kept = g.clone();
    assert_eq!(g.step(Seen::default(), late), Some(Step::TimedOut));
    kept.arrived(late);
    assert_eq!(kept.step(ready(1, false), late), None, "restarted");
}

/// `ShouldDisableToolbox`: GWCA's `PvP` and guild hall bits; no row is not
/// refused. Catches a bit dropped.
#[test]
fn pvp_and_guild_hall_maps_disable_the_toolbox() {
    assert!(toolbox_disabled(Some(AREA_GUILD_HALL)));
    assert!(toolbox_disabled(Some(1)));
    assert!(toolbox_disabled(Some(AREA_PVP & !1)));
    assert!(!toolbox_disabled(Some(0x20)));
    assert!(!toolbox_disabled(None));
}
