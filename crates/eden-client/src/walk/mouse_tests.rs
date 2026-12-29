//! The walk's mouse bits: left and right together walk forward, the right
//! button turns the turn keys into strafes unless the camera's direction is
//! detached.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    reason = "tests"
)]

use super::tests::{run, world};
use super::{
    MOUSE_WALK_FORWARD, MOUSE_WALK_LEFT, MOUSE_WALK_MIDDLE, MOUSE_WALK_RIGHT, WalkKeys, WalkSend,
    Walker,
};
use crate::world::control::{MOVE_FORWARD, MOVE_LEFT};

/// The first send of `frames` frames with `keys` on a fresh player.
fn first_send(keys: WalkKeys) -> Option<WalkSend> {
    let mut w = world();
    let mut walker = Walker::default();
    let mut t = 0;
    run(&mut w, &mut walker, keys, 3, &mut t)
        .first()
        .map(|(_, s)| *s)
}

/// Left and right walk forward (`CtoS 61` type 1, as W); left alone does not
/// (that is the click-hold steering, which needs a press) and right alone does
/// not.
#[test]
fn left_and_right_walk_forward() {
    let both = WalkKeys {
        mouse: MOUSE_WALK_FORWARD,
        ..WalkKeys::default()
    };
    let w_key = WalkKeys {
        forward: true,
        ..WalkKeys::default()
    };
    let Some(WalkSend::MoveDir(order)) = first_send(both) else {
        panic!("a move");
    };
    assert_eq!(order.move_type, MOVE_FORWARD);
    assert_eq!(first_send(both), first_send(w_key), "the same as W");
    for one in [MOUSE_WALK_LEFT, MOUSE_WALK_RIGHT] {
        let keys = WalkKeys {
            mouse: one,
            ..WalkKeys::default()
        };
        assert_eq!(first_send(keys), None, "{one:#x} alone");
    }
}

/// With the right button held, `A` strafes left (type 7) instead of turning:
/// no `CtoS 64`. A detached camera keeps `A` a turn.
#[test]
fn the_right_button_turns_the_turn_keys_into_strafes() {
    let keys = WalkKeys {
        turn_left: true,
        mouse: MOUSE_WALK_RIGHT,
        ..WalkKeys::default()
    };
    let Some(WalkSend::MoveDir(order)) = first_send(keys) else {
        panic!("a strafe: {:?}", first_send(keys));
    };
    assert_eq!(order.move_type, MOVE_LEFT);
    let detached = WalkKeys {
        camera_detached: true,
        ..keys
    };
    assert!(
        matches!(first_send(detached), Some(WalkSend::Rotate(_))),
        "{:?}",
        first_send(detached)
    );
    // Only the right button (bit 4) strafes; the middle one
    // leaves `A` a turn.
    let middle = WalkKeys {
        mouse: MOUSE_WALK_MIDDLE,
        ..keys
    };
    assert!(
        matches!(first_send(middle), Some(WalkSend::Rotate(_))),
        "{:?}",
        first_send(middle)
    );
}
