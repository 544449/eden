//! The walk controller on a world with a local player, no navmesh.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    reason = "tests"
)]

use eden_pathing::{MapPoint, StraightLine};

use super::{WALK_REACH, WalkKeys, WalkSend, Walker};
use crate::world::control::{BACKWARD_SPEED, DIRECTION_CHANGE_SQ, MOVE_BACK};
use crate::world::{AgentId, MovePaths, Replica, Spawn, World, WorldEvent};

pub(super) const PLAYER: AgentId = AgentId(7);
/// A frame, seconds and ms.
pub(super) const FRAME_S: f32 = 0.016;
const FRAME_MS: u32 = 16;
/// The player's speed, units per second.
const RUN: f32 = 288.0;

pub(super) fn world() -> World {
    let mut w = World::new(Replica::View);
    w.apply(WorldEvent::Connect { instance_ms: 1000 })
        .expect("connects");
    w.apply(WorldEvent::Create(Spawn {
        direction: [0.0, 1.0],
        max_speed: RUN,
        ..Spawn::standing(PLAYER, 0x3000_0007, MapPoint::new(0.0, 0.0, 0))
    }))
    .expect("spawns");
    w.set_local_player(PLAYER);
    w
}

/// Runs `frames` frames with `keys`: the server ticks along (`Advance`), the
/// view advances, the walker runs. Every send, with its frame time.
pub(super) fn run(
    w: &mut World,
    walker: &mut Walker,
    keys: WalkKeys,
    frames: u32,
    t: &mut u32,
) -> Vec<(u32, WalkSend)> {
    let mut sends = Vec::new();
    for _ in 0..frames {
        *t += FRAME_MS;
        w.apply(WorldEvent::Advance { delta_ms: FRAME_MS })
            .expect("ticks");
        w.advance_view(FRAME_MS).expect("advances");
        for s in walker
            .advance(w, keys, FRAME_S, *t, None, &StraightLine)
            .expect("walks")
        {
            sends.push((*t, s));
        }
    }
    sends
}

fn forward() -> WalkKeys {
    WalkKeys {
        forward: true,
        ..WalkKeys::default()
    }
}

/// Pressing forward sends one `61` aimed `768` ahead along the facing, type
/// 1, from where the player stands; the drawn copy walks; releasing sends a
/// `71` where it stopped, and nothing more while it stands.
#[test]
fn forward_sends_a_directional_move_and_release_a_stop() {
    let mut w = world();
    let mut walker = Walker::default();
    let mut t = 0;
    let sends = run(&mut w, &mut walker, forward(), 1, &mut t);
    let [(_, WalkSend::MoveDir(order))] = sends.as_slice() else {
        panic!("one move: {sends:?}");
    };
    assert_eq!((order.point.x, order.point.y), (0.0, 0.0));
    assert_eq!(order.move_type, 1);
    assert!((order.delta[1] - WALK_REACH).abs() < 4.0, "{order:?}");
    assert!(order.delta[0].abs() < 1.0);
    // Holding forward for ~1 s sends nothing more (the target is far).
    let held = run(&mut w, &mut walker, forward(), 60, &mut t);
    assert!(held.is_empty(), "{held:?}");
    let here = w.drawn_point(PLAYER).expect("drawn");
    assert!(here.y > 200.0, "the drawn copy walks: {here:?}");
    let released = run(&mut w, &mut walker, WalkKeys::default(), 1, &mut t);
    let [(_, WalkSend::Stop(stop))] = released.as_slice() else {
        panic!("one stop: {released:?}");
    };
    assert!(stop.point.y > 200.0);
    assert_eq!(
        run(&mut w, &mut walker, WalkKeys::default(), 30, &mut t),
        []
    );
    assert!(!w.motion(PLAYER).expect("player").is_moving(), "stopped");
}

/// Held forward re-sends once the player is within 256 units of the target
/// sent: about every 512 units at 288 u/s, i.e. every ~1.78 s.
#[test]
fn holding_forward_resends_when_near_the_target() {
    let mut w = world();
    let mut walker = Walker::default();
    let mut t = 0;
    let sends = run(&mut w, &mut walker, forward(), 250, &mut t);
    let times: Vec<u32> = sends.iter().map(|(t, _)| *t).collect();
    assert!(times.len() >= 2, "{times:?}");
    let gap = times[1] - times[0];
    // (768 − 256) / 288 s, to a frame or two.
    assert!((1700..=1860).contains(&gap), "{times:?}");
    assert!(sends.iter().all(|(_, s)| matches!(s, WalkSend::MoveDir(_))));
}

/// Strafe right alone is type 8 and walks perpendicular to the facing;
/// forward + strafe right is type 3, forward weighted 2:1.
#[test]
fn strafing_sets_the_move_type_and_the_diagonal() {
    let mut w = world();
    let mut walker = Walker::default();
    let mut t = 0;
    let keys = WalkKeys {
        strafe_right: true,
        ..WalkKeys::default()
    };
    let sends = run(&mut w, &mut walker, keys, 1, &mut t);
    let [(_, WalkSend::MoveDir(right))] = sends.as_slice() else {
        panic!("{sends:?}");
    };
    assert_eq!(right.move_type, 8);
    // Facing +y, right is +x.
    assert!(
        right.delta[0] > 760.0 && right.delta[1].abs() < 1.0,
        "{right:?}"
    );
    let both = WalkKeys {
        forward: true,
        strafe_right: true,
        ..WalkKeys::default()
    };
    let sends = run(&mut w, &mut walker, both, 1, &mut t);
    let [(_, WalkSend::MoveDir(diag))] = sends.as_slice() else {
        panic!("{sends:?}");
    };
    assert_eq!(diag.move_type, 3);
    let ratio = diag.delta[1] / diag.delta[0];
    assert!((ratio - 2.0).abs() < 0.02, "{diag:?}");
}

/// Turning left while moving rotates the walk counter-clockwise, slowly at
/// first (the ramp), and re-sends once the walk has turned from the target.
#[test]
fn turning_while_moving_bends_the_walk_and_resends() {
    let mut w = world();
    let mut walker = Walker::default();
    let mut t = 0;
    run(&mut w, &mut walker, forward(), 1, &mut t);
    let keys = WalkKeys {
        forward: true,
        turn_left: true,
        ..WalkKeys::default()
    };
    let sends = run(&mut w, &mut walker, keys, 40, &mut t);
    let dir = walker.desired().expect("a direction");
    // Left of +y is −x.
    assert!(dir[0] < -0.2, "{dir:?}");
    // 40 frames of 16 ms: the ramp reads 0, 0.016, …; 32 frames under 0.5 s
    // at ×0.425, then 8 at ×0.565 (the unramped turn would be 1.34 rad).
    let angle = dir[1].atan2(dir[0]) - std::f32::consts::FRAC_PI_2;
    let expected =
        FRAME_S * super::TURN_RATE * (32.0 * super::RAMP_FIRST + 8.0 * super::RAMP_SECOND);
    assert!((angle - expected).abs() < 0.01, "{angle} vs {expected}");
    assert!(
        sends.iter().any(|(_, s)| matches!(s, WalkSend::MoveDir(_))),
        "the turn re-sends: {sends:?}"
    );
}

/// The drawn copy's speed, units per second.
fn drawn_speed(w: &World) -> f32 {
    let v = w.motion(PLAYER).expect("player").velocity_at(w.now());
    v[0].hypot(v[1])
}

/// Backward is type 4 at [`BACKWARD_SPEED`] of the run speed; the leg runs
/// straight back, so the turn factor `clamp(1 + 0.01, 0.33, 1)` is 1.
#[test]
fn backward_walks_at_the_backward_factor() {
    let mut w = world();
    let order = w
        .order_move_dir([0.0, -1.0], WALK_REACH, -1, 0, true, &StraightLine)
        .expect("orders");
    assert_eq!(order.send.map(|s| s.move_type), Some(MOVE_BACK));
    assert!(
        (drawn_speed(&w) - RUN * BACKWARD_SPEED).abs() < 0.01,
        "{}",
        drawn_speed(&w)
    );
}

/// A stop is sent once; a second stop within a unit of it is not; a move
/// clears the gate, and the next stop is sent again.
#[test]
fn a_stop_is_sent_once_until_the_player_moves() {
    let mut w = world();
    assert!(w.order_stop().expect("stops").is_some());
    assert_eq!(w.order_stop().expect("stops"), None, "inside the gate");
    w.order_move_dir([1.0, 0.0], WALK_REACH, 1, 0, false, &StraightLine)
        .expect("orders");
    let stop = w.order_stop().expect("stops").expect("sent again");
    assert!(
        !w.motion(PLAYER).expect("player").is_moving(),
        "the move ended"
    );
    assert_eq!((stop.point.x, stop.point.y), (0.0, 0.0));
}

/// A directional path of two legs: the second, taken on arrival, is slowed by
/// how far it turns from the asked direction — 45° gives `cos 45° · 1.0`.
#[test]
fn a_directional_path_slows_each_turning_leg() {
    /// A wall-slide answer: 100 units east, then north-east.
    struct Slide;
    impl eden_pathing::PathDistance for Slide {
        fn path_distance(&self, from: MapPoint, to: MapPoint, range: f32) -> f32 {
            StraightLine.path_distance(from, to, range)
        }
    }
    impl MovePaths for Slide {
        fn calc_range(&self, a: MapPoint, b: MapPoint, range: f32, direct: bool) -> f32 {
            StraightLine.calc_range(a, b, range, direct)
        }
        fn path_to_point(&self, _: MapPoint, to: MapPoint, _: f32, _: usize) -> Vec<MapPoint> {
            vec![to]
        }
        fn walkable_buffer(&self, _: MapPoint) -> bool {
            true
        }
        fn path_along(&self, from: MapPoint, _: [f32; 2], _: usize) -> Vec<MapPoint> {
            vec![
                MapPoint::new(from.x + 100.0, from.y, from.plane),
                MapPoint::new(from.x + 200.0, from.y + 100.0, from.plane),
            ]
        }
    }
    let mut w = world();
    let order = w
        .order_move_dir([1.0, 0.0], WALK_REACH, 1, 0, false, &Slide)
        .expect("orders");
    assert_eq!(
        order.outcome,
        crate::world::OrderMoveOutcome::Moving { legs: 2 }
    );
    assert!((drawn_speed(&w) - RUN).abs() < 0.01, "first leg straight");
    // 100 units at 288 u/s: past the first leg after ~0.35 s.
    for _ in 0..30 {
        w.apply(WorldEvent::Advance { delta_ms: FRAME_MS })
            .expect("ticks");
        w.advance_view(FRAME_MS).expect("advances");
    }
    let expected = RUN * std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        (drawn_speed(&w) - expected).abs() < 2.0,
        "{} vs {expected}",
        drawn_speed(&w)
    );
}

/// The stop gate's edges: exactly 1.0 apart on an axis is
/// sent (only `< 1` holds), half a unit is held, and the same point on
/// another plane is sent.
#[test]
fn the_stop_gate_holds_only_inside_a_unit_on_the_same_plane() {
    let mut w = world();
    let place = |w: &mut World, x: f32, y: f32, plane: u32| {
        w.apply(WorldEvent::UpdatePoint {
            agent: PLAYER,
            point: MapPoint::new(x, y, plane),
        })
        .expect("placed");
    };
    assert!(w.order_stop().expect("stops").is_some(), "the first stop");
    place(&mut w, 1.0, 0.0, 0);
    assert!(
        w.order_stop().expect("stops").is_some(),
        "exactly 1.0 apart is sent"
    );
    place(&mut w, 1.0, 0.5, 0);
    assert_eq!(w.order_stop().expect("stops"), None, "half a unit is held");
    place(&mut w, 1.0, 0.0, 1);
    assert!(
        w.order_stop().expect("stops").is_some(),
        "another plane is sent"
    );
}

/// The re-direction threshold's edge: a direction exactly
/// `0.0003` (squared, `f32`) from the last one counts as turned — `>=`.
#[test]
fn a_turn_of_exactly_the_threshold_is_a_turn() {
    // A `d` whose `f32` square is exactly the threshold.
    let d = (0..2_000_u32)
        .map(|k| f32::from_bits(0.017_320_5_f32.to_bits() - 1_000 + k))
        .find(|d| d * d == DIRECTION_CHANGE_SQ)
        .expect("an exact root exists near √0.0003");
    let mut w = world();
    w.order_move_dir([1.0, 0.0], WALK_REACH, 1, 0, false, &StraightLine)
        .expect("orders");
    w.order_move_dir([1.0, d], WALK_REACH, 1, 0, false, &StraightLine)
        .expect("orders");
    assert_eq!(
        w.local_player().map(crate::world::LocalPlayer::direction),
        Some([1.0, d])
    );
}

/// The directional speed clamp as the client runs it: above 1 is 1, below 0.33
/// is 0.33, both edges kept, and NaN passes both compares.
#[test]
fn the_direction_speed_clamp_passes_nan() {
    use crate::world::control::{DIRECTION_SPEED_MIN, clamp_direction_speed};
    assert_eq!(clamp_direction_speed(1.5), 1.0);
    assert_eq!(clamp_direction_speed(1.0), 1.0);
    assert_eq!(clamp_direction_speed(0.5), 0.5);
    assert_eq!(
        clamp_direction_speed(DIRECTION_SPEED_MIN),
        DIRECTION_SPEED_MIN
    );
    assert_eq!(clamp_direction_speed(0.1), DIRECTION_SPEED_MIN);
    assert!(clamp_direction_speed(f32::NAN).is_nan());
}

/// No player: nothing happens and nothing is sent.
#[test]
fn without_a_player_nothing_is_sent() {
    let mut w = World::new(Replica::View);
    let mut walker = Walker::default();
    let sends = walker
        .advance(&mut w, forward(), FRAME_S, FRAME_MS, None, &StraightLine)
        .expect("no error");
    assert_eq!(sends, []);
}
