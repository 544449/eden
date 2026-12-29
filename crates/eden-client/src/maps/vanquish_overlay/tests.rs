//! The foe tracker's rules.

use crate::agent_text::filter::{CharType, LIVING_TYPE_WORD, Relation, status};
use crate::target_bar::class_flag;

use super::{FoeSample, FoeState, VanquishTracker, player_dead};

const LOAD: u64 = 1;

fn ty(relation: Relation, class_flags: u32, dead: bool) -> CharType {
    CharType {
        type_word: LIVING_TYPE_WORD,
        relation: Some(relation),
        status: if dead { status::DEAD } else { 0 },
        class_flags,
        player: false,
        state_word: 0,
    }
}

pub(super) fn foe(id: u32, pos: [f32; 2]) -> FoeSample {
    FoeSample {
        id,
        pos,
        facing: 0.5,
        ty: ty(Relation::Enemy, 0, false),
    }
}

fn state(t: &VanquishTracker, id: u32) -> Option<FoeState> {
    t.foes().get(&id).map(|f| f.state)
}

/// Catches: the stale test run only once, when the foe despawns; the 4500 range
/// wrong.
#[test]
fn an_absent_foe_turns_stale_only_once_the_player_comes_near() {
    let mut t = VanquishTracker::default();
    t.update(LOAD, Some([0.0, 0.0]), false, &[foe(7, [6000.0, 0.0])]);
    assert_eq!(state(&t, 7), Some(FoeState::Alive));
    // It despawns while the player is far: still alive at its last place.
    t.update(LOAD, Some([0.0, 0.0]), false, &[]);
    assert_eq!(state(&t, 7), Some(FoeState::Alive));
    // The player walks to 4600 from it: still alive; to 4400: stale.
    t.update(LOAD, Some([1400.0, 0.0]), false, &[]);
    assert_eq!(state(&t, 7), Some(FoeState::Alive));
    t.update(LOAD, Some([1600.0, 0.0]), false, &[]);
    assert_eq!(state(&t, 7), Some(FoeState::Stale));
    assert_eq!(t.foes()[&7].pos, [6000.0, 0.0]);
    // Despawning near the player: stale at once.
    t.update(LOAD, Some([0.0, 0.0]), false, &[foe(8, [100.0, 0.0])]);
    t.update(LOAD, Some([0.0, 0.0]), false, &[]);
    assert_eq!(state(&t, 8), Some(FoeState::Stale));
    // Back in sight: alive again.
    t.update(LOAD, Some([0.0, 0.0]), false, &[foe(8, [120.0, 0.0])]);
    assert_eq!(state(&t, 8), Some(FoeState::Alive));
    assert_eq!(t.counts(), (1, 1));
}

/// Catches: a dead foe kept; a hostile spirit or minion tracked (the relation
/// is Enemy for both - only the class flags tell); an ally or neutral tracked;
/// an invalid position overwriting the last good one.
#[test]
fn only_living_foes_that_are_not_spirits_or_minions_are_tracked() {
    let mut t = VanquishTracker::default();
    let mut dead = foe(1, [10.0, 0.0]);
    let mut spirit = foe(2, [20.0, 0.0]);
    spirit.ty.class_flags = class_flag::SPIRIT;
    let mut minion = foe(3, [30.0, 0.0]);
    minion.ty.class_flags = class_flag::MINION;
    let mut ally = foe(4, [40.0, 0.0]);
    ally.ty = ty(Relation::Ally, 0, false);
    t.update(
        LOAD,
        Some([0.0, 0.0]),
        false,
        &[foe(1, [10.0, 0.0]), spirit, minion, ally],
    );
    assert_eq!(t.foes().keys().copied().collect::<Vec<_>>(), vec![1]);
    // The kill: present but dead, dropped.
    dead.ty = ty(Relation::Enemy, 0, true);
    t.update(LOAD, Some([0.0, 0.0]), false, &[dead]);
    assert!(t.foes().is_empty(), "a dead foe fails the Enemies mask");
    // The game's invalid position: the last good one is kept.
    t.update(LOAD, Some([0.0, 0.0]), false, &[foe(5, [50.0, 0.0])]);
    t.update(
        LOAD,
        Some([0.0, 0.0]),
        false,
        &[foe(5, [f32::INFINITY, f32::INFINITY])],
    );
    assert_eq!(t.foes()[&5].pos, [50.0, 0.0]);
    assert_eq!(state(&t, 5), Some(FoeState::Alive));
}

/// Catches: no reset on a new load (GWToolbox's (map, instance type) key misses
/// re-entering the same map); updates taken while dead, or on the first update
/// alive again.
#[test]
fn a_new_load_empties_and_a_dead_player_freezes() {
    let mut t = VanquishTracker::default();
    t.update(LOAD, Some([0.0, 0.0]), false, &[foe(1, [100.0, 0.0])]);
    // Dead: the foe despawning near is not marked.
    t.update(LOAD, Some([0.0, 0.0]), true, &[]);
    assert_eq!(state(&t, 1), Some(FoeState::Alive));
    // The first update alive again is skipped too.
    t.update(LOAD, Some([0.0, 0.0]), false, &[]);
    assert_eq!(state(&t, 1), Some(FoeState::Alive));
    t.update(LOAD, Some([0.0, 0.0]), false, &[]);
    assert_eq!(state(&t, 1), Some(FoeState::Stale));
    t.update(LOAD + 1, Some([0.0, 0.0]), false, &[]);
    assert!(t.foes().is_empty(), "a new load forgets");
    let own = CharType {
        player: true,
        ..ty(Relation::Ally, 0, false)
    };
    assert!(!player_dead(&own));
    let own_dead = CharType {
        player: true,
        ..ty(Relation::Ally, 0, true)
    };
    assert!(player_dead(&own_dead));
}

/// Catches: nearest by anything but straight distance, stale foes left out.
#[test]
fn the_nearest_foe_is_by_straight_line_alive_or_stale() {
    let mut t = VanquishTracker::default();
    assert_eq!(t.nearest([0.0, 0.0]), None);
    t.update(
        LOAD,
        Some([0.0, 0.0]),
        false,
        &[foe(1, [300.0, 0.0]), foe(2, [0.0, -200.0])],
    );
    // Foe 2 despawns near: stale, still the nearest.
    t.update(LOAD, Some([0.0, 0.0]), false, &[foe(1, [300.0, 0.0])]);
    assert_eq!(state(&t, 2), Some(FoeState::Stale));
    assert_eq!(t.nearest([0.0, 0.0]), Some([0.0, -200.0]));
    assert_eq!(t.nearest([290.0, 0.0]), Some([300.0, 0.0]));
}
