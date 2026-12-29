//! The walk's turn in place (the rotate order at the walk's three
//! rotate sites): standing, the drawn copy spins and
//! `CtoS 64` goes out; walking, neither.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    reason = "tests"
)]

use super::tests::{FRAME_S, PLAYER, run, world};
use super::{TURN_RATE, WalkKeys, WalkSend, Walker};
use crate::world::control::OrderRotate;

fn left() -> WalkKeys {
    WalkKeys {
        turn_left: true,
        ..WalkKeys::default()
    }
}

/// The drawn copy's facing angle now.
fn drawn_angle(w: &crate::world::World) -> f32 {
    let [x, y] = w.motion(PLAYER).expect("player").direction_at(w.now());
    y.atan2(x)
}

/// Holding `A` standing: one `CtoS 64 (+inf, 1)` on the first frame, the
/// drawn copy spinning counter-clockwise at `2π/3` rad/s with the desired
/// direction; releasing sends `(atan2(facing), 1)` then the stop (`71`),
/// and the facing holds after.
#[test]
fn a_held_standing_turn_spins_the_player_and_release_stops_it() {
    let mut w = world();
    let mut walker = Walker::default();
    let mut t = 0;
    let start = drawn_angle(&w);
    let sends = run(&mut w, &mut walker, left(), 30, &mut t);
    assert_eq!(
        sends.iter().map(|(_, s)| *s).collect::<Vec<_>>(),
        [WalkSend::Rotate(OrderRotate {
            angle: f32::INFINITY,
            rate: 1.0,
        })],
        "one rotate"
    );
    let turned = drawn_angle(&w) - start;
    // 29 frames since the first frame's order, each 16 ms of view time.
    let expected = 29.0 * FRAME_S * TURN_RATE;
    assert!(
        (turned - expected).abs() < 0.05,
        "{turned} vs {expected}: the drawn copy spins"
    );
    let desired = walker.desired().expect("a direction");
    let desired_turn = desired[1].atan2(desired[0]) - start;
    assert!(
        (desired_turn - turned).abs() < 0.1,
        "{desired_turn} vs {turned}: the body keeps up with the desired direction"
    );
    assert!(
        !w.motion(PLAYER).expect("player").is_moving(),
        "turning in place"
    );

    let released = run(&mut w, &mut walker, WalkKeys::default(), 1, &mut t);
    let [(_, WalkSend::Rotate(stop)), (_, WalkSend::Stop(_))] = released.as_slice() else {
        panic!("a stop rotate, then the stop: {released:?}");
    };
    let held = drawn_angle(&w);
    assert_eq!(stop.rate, 1.0);
    assert!((stop.angle - held).abs() < 1e-5, "{stop:?} vs {held}");
    assert_eq!(
        run(&mut w, &mut walker, WalkKeys::default(), 20, &mut t),
        []
    );
    assert_eq!(drawn_angle(&w), held, "the facing holds");
}

/// A right turn spins clockwise: `(−inf, 1)`.
#[test]
fn a_right_turn_spins_clockwise() {
    let mut w = world();
    let mut walker = Walker::default();
    let mut t = 0;
    let start = drawn_angle(&w);
    let keys = WalkKeys {
        turn_right: true,
        ..WalkKeys::default()
    };
    let sends = run(&mut w, &mut walker, keys, 10, &mut t);
    assert_eq!(
        sends.iter().map(|(_, s)| *s).collect::<Vec<_>>(),
        [WalkSend::Rotate(OrderRotate {
            angle: f32::NEG_INFINITY,
            rate: 1.0,
        })]
    );
    assert!(drawn_angle(&w) < start, "clockwise");
}

/// Turning once already walking sends no `64`: the order is given (the turn
/// changes) but the moving drawn copy takes no spin and nothing is sent.
/// (Pressing both on one standing frame orders the turn first, while the
/// copy still stands: the client's order, keys changed → rotate → send.)
#[test]
fn turning_while_walking_sends_no_rotation() {
    let mut w = world();
    let mut walker = Walker::default();
    let mut t = 0;
    let forward = WalkKeys {
        forward: true,
        ..WalkKeys::default()
    };
    run(&mut w, &mut walker, forward, 2, &mut t);
    let keys = WalkKeys {
        turn_left: true,
        ..forward
    };
    let sends = run(&mut w, &mut walker, keys, 40, &mut t);
    assert!(
        !sends.iter().any(|(_, s)| matches!(s, WalkSend::Rotate(_))),
        "{sends:?}"
    );
    assert_eq!(
        w.motion(PLAYER).expect("player").stop_rotation,
        0,
        "no spin while moving"
    );
}
