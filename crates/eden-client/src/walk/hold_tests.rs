//! The click-hold steering (holding the left button on
//! the ground keeps walking toward the cursor), and the walk-target dedup the
//! click shares with it (the last walk target).

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    reason = "tests"
)]

use super::tests::{run, world};
use super::{
    HOLD_REPEAT_MS, HOLD_START_MS, LastWalk, MOUSE_WALK_LEFT, MOUSE_WALK_RIGHT, WALK_REACH,
    WalkKeys, WalkSend, Walker,
};
use crate::world::control::MOVE_FORWARD;

/// The left button held on the game view.
fn left() -> WalkKeys {
    WalkKeys {
        mouse: MOUSE_WALK_LEFT,
        ..WalkKeys::default()
    }
}

/// The moves among `sends`, with their times.
fn moves(sends: &[(u32, WalkSend)]) -> Vec<(u32, crate::world::control::OrderMoveDir)> {
    sends
        .iter()
        .filter_map(|&(t, s)| match s {
            WalkSend::MoveDir(order) => Some((t, order)),
            _ => None,
        })
        .collect()
}

/// A press at `t = 0`, then the left button held over ground at
/// `(300, 400)` from the player at the origin: nothing for the first
/// `HOLD_START_MS`, then a forward walk (`CtoS 61`, type 1) along
/// `(0.6, 0.8)`, 768 ahead; the next aims come at least `HOLD_REPEAT_MS`
/// apart, toward where the pointer is now.
#[test]
fn holding_the_left_button_steers_toward_the_pointer() {
    let mut w = world();
    let mut walker = Walker::default();
    let mut t = 0;
    walker.on_mouse_down(t);
    walker.set_pointer_ground(Some([300.0, 400.0]));
    let early = run(&mut w, &mut walker, left(), 46, &mut t);
    assert!(early.is_empty(), "held {t} ms: {early:?}");
    assert!(t <= HOLD_START_MS);
    let sends = run(&mut w, &mut walker, left(), 2, &mut t);
    let first = moves(&sends);
    let &[(at, order)] = first.as_slice() else {
        panic!("one walk: {sends:?}");
    };
    assert!(at > HOLD_START_MS);
    assert_eq!(order.move_type, MOVE_FORWARD);
    let [dx, dy] = order.delta;
    assert!(
        (dx / dy - 0.75).abs() < 1e-4 && dx > 0.0,
        "along (0.6, 0.8): {dx}, {dy}"
    );
    let aimed = *walker.last_walk_mut();
    assert_eq!(aimed.plane, LastWalk::DIRECTIONAL);
    // 768 ahead, through the table's approximate normalise.
    assert!(
        (aimed.x.hypot(aimed.y) - 768.0).abs() < 2.0,
        "768 ahead: {aimed:?}"
    );
    assert!(walker.steering());

    walker.set_pointer_ground(Some([-400.0, 300.0]));
    let later = moves(&run(&mut w, &mut walker, left(), 30, &mut t));
    assert!(later.len() >= 2, "{later:?}");
    let mut last = at;
    for &(when, _) in &later {
        assert!(when - last > HOLD_REPEAT_MS, "{later:?}");
        last = when;
    }
    let [dx, dy] = later[0].1.delta;
    assert!(dx < 0.0 && dy > 0.0, "toward the new point: {dx}, {dy}");
}

/// Releasing after the steering stops the player (`CtoS 71`) and resets
/// the last walk target; a short click (released before the steering) sends no
/// stop. A look button pressed while steering stops it too.
#[test]
fn the_release_or_a_look_button_ends_the_steering() {
    for end in [0, MOUSE_WALK_LEFT | MOUSE_WALK_RIGHT] {
        let mut w = world();
        let mut walker = Walker::default();
        let mut t = 0;
        walker.on_mouse_down(t);
        walker.set_pointer_ground(Some([300.0, 400.0]));
        run(&mut w, &mut walker, left(), 60, &mut t);
        assert!(walker.steering());
        let keys = WalkKeys {
            mouse: end,
            ..WalkKeys::default()
        };
        let sends = run(&mut w, &mut walker, keys, 1, &mut t);
        assert!(
            matches!(sends.first(), Some((_, WalkSend::Stop(_)))),
            "{end:#x}: {sends:?}"
        );
        assert!(!walker.steering());
        if end == 0 {
            assert_eq!(*walker.last_walk_mut(), LastWalk::RESET);
        } else {
            // Left and right: the stop, then the both-buttons forward walk.
            assert!(
                matches!(sends.get(1), Some((_, WalkSend::MoveDir(_)))),
                "{sends:?}"
            );
        }
    }

    let mut w = world();
    let mut walker = Walker::default();
    let mut t = 0;
    walker.on_mouse_down(t);
    run(&mut w, &mut walker, left(), 10, &mut t);
    let released = run(&mut w, &mut walker, WalkKeys::default(), 2, &mut t);
    assert!(released.is_empty(), "a click: {released:?}");
}

/// While the left button is held from a press, the keys wait: W sends
/// nothing before the steering, and walks once the button is up.
#[test]
fn the_held_left_button_takes_the_frame_from_the_keys() {
    let mut w = world();
    let mut walker = Walker::default();
    let mut t = 0;
    walker.on_mouse_down(t);
    let held = WalkKeys {
        forward: true,
        ..left()
    };
    assert_eq!(run(&mut w, &mut walker, held, 10, &mut t), []);
    let free = WalkKeys {
        forward: true,
        ..WalkKeys::default()
    };
    let sends = run(&mut w, &mut walker, free, 1, &mut t);
    assert!(
        matches!(sends.first(), Some((_, WalkSend::MoveDir(_)))),
        "{sends:?}"
    );
}

/// The walk's sends store the last walk target with plane `-1`, where the
/// click's dedup reads it: a click after the keyboard walked is never its
/// equal.
#[test]
fn the_walk_stores_its_target_in_the_shared_last_walk() {
    let mut w = world();
    let mut walker = Walker::default();
    let mut t = 0;
    let forward = WalkKeys {
        forward: true,
        ..WalkKeys::default()
    };
    run(&mut w, &mut walker, forward, 1, &mut t);
    let last = *walker.last_walk_mut();
    assert_eq!(last.plane, LastWalk::DIRECTIONAL);
    assert_eq!(last.x, 0.0, "ahead along +y: {last:?}");
    assert!(
        last.y > WALK_REACH - 4.0,
        "768 ahead of the drawn point: {last:?}"
    );
}

// The edges the other tests leave
// unpinned.

/// One `advance` of the left button alone at `now`, no camera; the sends.
fn hold_at(w: &mut crate::world::World, walker: &mut Walker, now: u32) -> Vec<WalkSend> {
    walker
        .advance(w, left(), 0.0, now, None, &eden_pathing::StraightLine)
        .expect("walks")
}

/// A press stamp's time, ms (any non-zero clock).
const PRESS: u32 = 1000;

/// The steering starts at `held >= 0x2ee`, not at `0x2ed`; it re-aims at
/// `>= 100` ms, not at 99.
#[test]
fn the_steering_thresholds_are_the_clients_edges() {
    let mut w = world();
    let mut walker = Walker::default();
    walker.on_mouse_down(PRESS);
    walker.set_pointer_ground(Some([300.0, 400.0]));
    assert_eq!(hold_at(&mut w, &mut walker, PRESS + HOLD_START_MS), []);
    assert!(!walker.steering(), "0x2ed held: not yet");
    let first = PRESS + HOLD_START_MS + 1;
    assert_eq!(
        hold_at(&mut w, &mut walker, first).len(),
        1,
        "0x2ee: steers"
    );
    walker.set_pointer_ground(Some([-400.0, 300.0]));
    assert!(
        hold_at(&mut w, &mut walker, first + HOLD_REPEAT_MS).is_empty(),
        "99 ms: no re-aim"
    );
    assert_eq!(
        hold_at(&mut w, &mut walker, first + HOLD_REPEAT_MS + 1).len(),
        1,
        "100 ms: re-aims"
    );
}

/// The mouse up sets the desired direction to the
/// camera's (`unit(camera vector)`).
#[test]
fn the_steerings_end_takes_the_cameras_direction() {
    let mut w = world();
    let mut walker = Walker::default();
    walker.on_mouse_down(PRESS);
    walker.set_pointer_ground(Some([300.0, 400.0]));
    hold_at(&mut w, &mut walker, PRESS + HOLD_START_MS + 1);
    assert!(walker.steering());
    let camera = [-1.0, 0.0];
    walker
        .advance(
            &mut w,
            WalkKeys::default(),
            0.0,
            PRESS + HOLD_START_MS + 2,
            Some(camera),
            &eden_pathing::StraightLine,
        )
        .expect("walks");
    // West, through the table's approximate normalise.
    let [x, y] = walker.desired().expect("set");
    assert!((x + 1.0).abs() < 1e-2 && y.abs() < 1e-3, "{x}, {y}");
}

/// A release clears the press stamp, so a left button held
/// again with no new stamp (an agent took that press) never steers.
#[test]
fn a_release_clears_the_press() {
    let mut w = world();
    let mut walker = Walker::default();
    walker.on_mouse_down(PRESS);
    walker.set_pointer_ground(Some([300.0, 400.0]));
    hold_at(&mut w, &mut walker, PRESS + 1);
    walker
        .advance(
            &mut w,
            WalkKeys::default(),
            0.0,
            PRESS + 2,
            None,
            &eden_pathing::StraightLine,
        )
        .expect("walks");
    let late = PRESS + 10 * HOLD_START_MS;
    assert_eq!(hold_at(&mut w, &mut walker, late), []);
    assert!(!walker.steering());
}

/// The dedup compares the plane too: the same `(x, y)` on
/// another plane is a new target.
#[test]
fn the_last_walk_compares_the_plane() {
    let last = LastWalk {
        x: 10.0,
        y: 20.0,
        plane: 0,
    };
    assert!(last.is(10.0, 20.0, 0));
    assert!(!last.is(10.0, 20.0, 2), "another plane");
    assert!(!last.is(10.0, 20.0, LastWalk::DIRECTIONAL), "a walk's");
}
