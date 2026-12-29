//! The local player's click-to-move ([`super::control`]): prediction, the
//! waypoint queue, server corrections, the failure path. Each test names the
//! change that fails it.

#![allow(clippy::float_cmp)] // exact: ordered points, placed copies

use eden_pathing::{MapPoint, PathDistance, StraightLine};

use super::control::{
    LocalPlayer, MovePaths, OrderMoveOutcome, OrderMovePos, OrderRotate, PLAYER_FLAG_0X10,
    PLAYER_FLAG_0X100, PLAYER_STATE_0X20, PLAYER_STATE_CONTROLLED, ROTATE_RATE, ROTATE_RATE_MAX,
    ROTATE_RATE_MIN, ROTATE_STOP_RATE, TRACK_BEHIND_RANGE, TRACK_SEGMENT_RANGE,
};
use super::{AgentId, Bounds, Replica, Spawn, World, WorldError, WorldEvent};

const PLAYER: AgentId = AgentId(7);

fn p(x: f32, y: f32) -> MapPoint {
    MapPoint::new(x, y, 0)
}

/// A bounded view world at 1000 ms with the player standing at the origin.
fn world() -> World {
    world_with_flags(5)
}

/// [`world`] with the player created with `flags`.
fn world_with_flags(flags: u32) -> World {
    let mut w = World::with_bounds(
        Replica::View,
        Bounds {
            x0: -1000.0,
            y0: -4000.0,
            x1: 1000.0,
            y1: 1000.0,
        },
    );
    apply(&mut w, WorldEvent::Connect { instance_ms: 1000 });
    apply(
        &mut w,
        WorldEvent::Create(Spawn {
            flags,
            ..Spawn::standing(PLAYER, 0x2000_0001, p(0.0, 0.0))
        }),
    );
    w.set_local_player(PLAYER);
    w
}

fn apply(w: &mut World, event: WorldEvent) {
    w.apply(event).expect("a valid event applies");
}

/// `rounds` of a 100 ms `Advance` then a 100 ms frame.
fn run(w: &mut World, rounds: u32) {
    for _ in 0..rounds {
        apply(w, WorldEvent::Advance { delta_ms: 100 });
        w.advance_view(100).expect("a view world advances");
    }
}

fn drawn(w: &World) -> super::AgentMotion {
    *w.motion(PLAYER).expect("the drawn copy")
}

fn drawn_at(w: &World) -> MapPoint {
    drawn(w).point_or_leg_end(w.now(), None)
}

/// Canned path answers.
struct Canned {
    path: Vec<MapPoint>,
    walkable: bool,
}

impl PathDistance for Canned {
    fn path_distance(&self, from: MapPoint, to: MapPoint, range: f32) -> f32 {
        StraightLine.path_distance(from, to, range)
    }
}

impl MovePaths for Canned {
    fn calc_range(&self, a: MapPoint, b: MapPoint, range: f32, direct: bool) -> f32 {
        StraightLine.calc_range(a, b, range, direct)
    }

    fn path_to_point(&self, _: MapPoint, _: MapPoint, _: f32, max_count: usize) -> Vec<MapPoint> {
        self.path.iter().copied().take(max_count).collect()
    }

    fn walkable_buffer(&self, _: MapPoint) -> bool {
        self.walkable
    }
}

/// A fixed answer for every direct path range, canned points for
/// the path search (the target alone when `path` is empty); the path range is
/// the straight line.
struct Fixed {
    direct: f32,
    path: Vec<MapPoint>,
}

impl PathDistance for Fixed {
    fn path_distance(&self, from: MapPoint, to: MapPoint, range: f32) -> f32 {
        StraightLine.path_distance(from, to, range)
    }
}

impl MovePaths for Fixed {
    fn calc_range(&self, a: MapPoint, b: MapPoint, range: f32, direct: bool) -> f32 {
        if direct {
            self.direct
        } else {
            StraightLine.calc_range(a, b, range, direct)
        }
    }

    fn path_to_point(&self, _: MapPoint, to: MapPoint, _: f32, max_count: usize) -> Vec<MapPoint> {
        let path = if self.path.is_empty() {
            vec![to]
        } else {
            self.path.clone()
        };
        path.into_iter().take(max_count).collect()
    }

    fn walkable_buffer(&self, _: MapPoint) -> bool {
        true
    }
}

/// Records the point each path-range query measures to, and answers 0.
#[derive(Default)]
struct Recorder {
    to: std::cell::RefCell<Vec<MapPoint>>,
}

impl PathDistance for Recorder {
    fn path_distance(&self, _: MapPoint, to: MapPoint, _: f32) -> f32 {
        self.to.borrow_mut().push(to);
        0.0
    }
}

impl MovePaths for Recorder {
    fn calc_range(&self, a: MapPoint, b: MapPoint, range: f32, _: bool) -> f32 {
        self.path_distance(a, b, range)
    }

    fn path_to_point(&self, _: MapPoint, to: MapPoint, _: f32, _: usize) -> Vec<MapPoint> {
        vec![to]
    }

    fn walkable_buffer(&self, _: MapPoint) -> bool {
        true
    }
}

/// Fails if the queued agent move is not called: the drawn copy stands.
#[test]
fn a_click_is_predicted_on_the_drawn_copy_and_sent() {
    let mut w = world();
    let order = w
        .order_move(p(576.0, 0.0), &StraightLine)
        .expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::Moving { legs: 1 });
    assert_eq!(
        order.send,
        Some(OrderMovePos {
            point: p(576.0, 0.0)
        })
    );
    assert!(w.is_client_controlled(PLAYER));
    assert_eq!(drawn(&w).target, Some(p(576.0, 0.0)));
    assert!(!w.server_motion(PLAYER).expect("server copy").is_moving());
    run(&mut w, 10);
    assert!((drawn_at(&w).x - 288.0).abs() < 1.0, "{:?}", drawn_at(&w));
    // The playback leaves a controlled copy alone: the server copy stands.
    assert_eq!(w.stats().playback_snaps, 0);
}

/// The map-rect gate is half-open: `x0` is in, `x1` is
/// out, and nothing is sent for a dropped click.
///
/// Fails with `x <= x1`: the click on the far edge is taken.
#[test]
fn a_click_outside_the_half_open_map_rect_is_dropped() {
    let mut w = world();
    let order = w
        .order_move(p(1000.0, 0.0), &StraightLine)
        .expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::OutsideMap);
    assert_eq!(order.send, None);
    assert!(!w.is_client_controlled(PLAYER));
    let order = w
        .order_move(p(-1000.0, 0.0), &StraightLine)
        .expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::Moving { legs: 1 });
    let order = w
        .order_move(p(f32::NAN, 0.0), &StraightLine)
        .expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::OutsideMap);
}

/// Flag `0x10` drops the order unsent; `0x100` sends it without predicting it.
///
/// Fails if either flag test is removed.
#[test]
fn the_player_flags_drop_or_skip_the_prediction() {
    let mut w = world();
    // The client's literals, not the constants under test.
    assert_eq!((PLAYER_FLAG_0X10, PLAYER_FLAG_0X100), (0x10, 0x100));
    w.set_local_player_flags(0x10, 0);
    let order = w
        .order_move(p(100.0, 0.0), &StraightLine)
        .expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::NotAllowed);
    assert_eq!(order.send, None);
    w.set_local_player_flags(0x100, 0);
    let order = w
        .order_move(p(100.0, 0.0), &StraightLine)
        .expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::NotPredicted);
    assert!(order.send.is_some());
    assert!(!drawn(&w).is_moving());
}

/// Within a unit: nothing moves, the order is still sent.
///
/// Fails if the `> 1` range test is removed: a leg of half a unit.
#[test]
fn a_click_within_a_unit_moves_nothing() {
    let mut w = world();
    let order = w.order_move(p(0.5, 0.0), &StraightLine).expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::AlreadyThere);
    assert!(order.send.is_some());
    assert!(!w.is_client_controlled(PLAYER));
}

/// A NaN range is not "here" at either of the move-position step's compares
/// (both count unordered as less): the order moves, and a leading point is kept.
///
/// Fails with `range > 1` at the first (`AlreadyThere`) or `1 < range` at the
/// second (every point dropped, `Failed`).
#[test]
fn a_nan_range_moves_and_keeps_its_leading_point() {
    let mut w = world();
    let paths = Fixed {
        direct: f32::NAN,
        path: vec![p(0.5, 0.0), p(100.0, 0.0)],
    };
    let order = w.order_move(p(100.0, 0.0), &paths).expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::Moving { legs: 2 });
    assert_eq!(
        drawn(&w).target,
        Some(p(0.5, 0.0)),
        "the leading point kept"
    );
    let player = w.local_player().expect("the player");
    assert_eq!(player.queued(), &[p(100.0, 0.0)]);
}

/// The drawn arrival's notify skips an agent with `0x10000`:
/// its move-complete step never comes, so the queue is not walked.
///
/// Fails if the `FLAG_0X10000` test in the arrival report is removed: the
/// second leg starts.
#[test]
fn an_arrival_with_flag_0x10000_is_not_reported() {
    // The client's literal, not the constant under test.
    assert_eq!(super::FLAG_0X10000, 0x1_0000);
    let mut w = world_with_flags(0x1_0005);
    let paths = Canned {
        path: vec![p(100.0, 0.0), p(100.0, 100.0)],
        walkable: true,
    };
    let order = w.order_move(p(100.0, 100.0), &paths).expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::Moving { legs: 2 });
    run(&mut w, 5); // the first leg (347 ms) is over
    assert!(w.stats().arrivals >= 1, "the leg arrived");
    let player = w.local_player().expect("the player");
    assert_eq!(player.queued(), &[p(100.0, 100.0)], "nothing popped");
    assert_eq!(player.move_id(), 1, "no next leg");
    assert_eq!(drawn_at(&w), p(100.0, 0.0));
    assert!(!drawn(&w).is_moving());
}

/// The range-to-segment test measures to the segment's newer end once the
/// fraction reaches `0.99f` (the constant is `0.99f` widened; it
/// interpolates only for `0.99 > t` or unordered), and to the point on the segment below it.
///
/// Fails with always the point on the segment, always the newer end, or `>
/// 0.99`.
#[test]
fn past_099_the_segment_check_measures_to_the_newer_end() {
    let (older, newer) = (p(0.0, 0.0), p(100.0, 0.0));
    let range = TRACK_SEGMENT_RANGE;
    // `t = 9900 / 10000`, exactly `0.99f`.
    let r = Recorder::default();
    assert!(super::control::check_range_to_segment(
        p(99.0, 10.0),
        older,
        newer,
        range,
        &r
    ));
    assert_eq!(r.to.borrow().as_slice(), &[newer]);
    let r = Recorder::default();
    assert!(super::control::check_range_to_segment(
        p(98.0, 10.0),
        older,
        newer,
        range,
        &r
    ));
    let to = r.to.borrow();
    assert_eq!(to.len(), 1);
    assert!((to[0].x - 98.0).abs() < 1e-3 && to[0].y == 0.0, "{to:?}");
}

/// The track-behind test's last chance is `range <= 300`:
/// exactly 300 stands, the next `f32` up does not.
///
/// Fails with `range < 300`: the prediction at exactly 300 is rejected.
#[test]
fn a_server_copy_exactly_300_off_keeps_the_prediction() {
    // The client's literal, not only the constant under test.
    assert_eq!(TRACK_BEHIND_RANGE, 300.0);
    let just_over = f32::from_bits(TRACK_BEHIND_RANGE.to_bits() + 1);
    for (direct, rejected) in [(TRACK_BEHIND_RANGE, 0), (just_over, 1)] {
        let mut w = world();
        apply(
            &mut w,
            WorldEvent::UpdateMovePath {
                agent: PLAYER,
                dest: p(0.0, -3000.0),
                plane: 0,
            },
        );
        let paths = Fixed {
            direct,
            path: Vec::new(),
        };
        w.order_move(p(576.0, 0.0), &paths).expect("an order");
        run(&mut w, 10);
        // The server copy, ~288 off every recorded segment, re-walks.
        w.apply_with(
            WorldEvent::UpdateMaxSpeed {
                agent: PLAYER,
                max_speed: 288.0,
            },
            &paths,
        )
        .expect("applies");
        assert_eq!(w.stats().prediction_rejected, rejected, "range {direct}");
        assert_eq!(w.is_client_controlled(PLAYER), rejected == 0);
    }
}

/// The path search's points: a leading one within a unit is dropped, the first
/// is walked, the rest queued and walked in turn (the move-complete step).
///
/// Fails if the queue is not popped on arrival: the copy stops at the first.
#[test]
fn a_path_is_walked_waypoint_by_waypoint() {
    let mut w = world();
    let paths = Canned {
        path: vec![p(0.5, 0.0), p(100.0, 0.0), p(100.0, 100.0), p(0.0, 100.0)],
        walkable: true,
    };
    let order = w.order_move(p(0.0, 100.0), &paths).expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::Moving { legs: 3 });
    let player = w.local_player().expect("the player");
    assert_eq!(player.queued(), &[p(100.0, 100.0), p(0.0, 100.0)]);
    assert_eq!(drawn(&w).target, Some(p(100.0, 0.0)));
    run(&mut w, 5); // the first leg (347 ms) is over, the second under way
    let player = w.local_player().expect("the player");
    assert_eq!(player.move_id(), 2, "one id per leg");
    assert_eq!(player.queued(), &[p(0.0, 100.0)]);
    run(&mut w, 20);
    assert_eq!(drawn_at(&w), p(0.0, 100.0));
    assert!(!drawn(&w).is_moving());
    let player = w.local_player().expect("the player");
    assert_eq!(player.queued(), []);
    assert_eq!(player.move_id(), 0, "the last arrival ends the move");
}

/// No path: control goes back to the server copy (the control give-back);
/// off the navmesh every drawn agent is resynced (the resync); the order
/// is sent either way.
///
/// Fails if the give-back or the resync is skipped.
#[test]
fn a_failed_path_gives_control_back_and_resyncs_off_the_mesh() {
    let mut w = world();
    w.order_move(p(576.0, 0.0), &StraightLine)
        .expect("an order");
    run(&mut w, 5);
    assert!(drawn_at(&w).x > 100.0);
    let none = Canned {
        path: Vec::new(),
        walkable: false,
    };
    let order = w.order_move(p(-500.0, 0.0), &none).expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::Failed { resynced: true });
    assert!(order.send.is_some());
    assert!(!w.is_client_controlled(PLAYER));
    assert_eq!(w.stats().resyncs, 1);
    // Put back where the server copy stands.
    assert_eq!(drawn_at(&w), p(0.0, 0.0));
    assert!(!drawn(&w).is_moving());

    // On the navmesh: control goes, the drawn copy keeps its leg.
    let mut w = world();
    w.order_move(p(576.0, 0.0), &StraightLine)
        .expect("an order");
    run(&mut w, 5);
    let on_mesh = Canned {
        path: Vec::new(),
        walkable: true,
    };
    let order = w.order_move(p(-500.0, 0.0), &on_mesh).expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::Failed { resynced: false });
    assert!(!w.is_client_controlled(PLAYER));
    assert!(drawn(&w).is_moving());
    assert_eq!(w.stats().resyncs, 0);
}

/// The server echoes the order mid-path: its copy starts the same leg
/// from where the prediction started it, which the track-behind test finds
/// on the recorded path — the prediction stands.
///
/// Fails if the track-behind test always fails: the drawn copy is resynced.
#[test]
fn a_server_echo_of_the_move_keeps_the_prediction() {
    let mut w = world();
    w.order_move(p(576.0, 0.0), &StraightLine)
        .expect("an order");
    run(&mut w, 3);
    let before = drawn_at(&w);
    apply(
        &mut w,
        WorldEvent::UpdateMovePath {
            agent: PLAYER,
            dest: p(576.0, 0.0),
            plane: 0,
        },
    );
    assert!(w.is_client_controlled(PLAYER));
    assert_eq!(w.stats().prediction_rejected, 0);
    assert_eq!(w.stats().resyncs, 0);
    assert_eq!(drawn_at(&w), before);
}

/// A server correction mid-path that the prediction cannot explain: the
/// server copy walked elsewhere, more than 100 units off every recorded
/// segment and more than 300 from the drawn copy. Control is removed and the
/// drawn copy is put where the server copy is.
///
/// Fails if the track-behind test always succeeds: the copy walks on.
#[test]
fn a_server_correction_mid_path_resyncs_the_drawn_copy() {
    let mut w = world();
    apply(
        &mut w,
        WorldEvent::UpdateMovePath {
            agent: PLAYER,
            dest: p(0.0, -3000.0),
            plane: 0,
        },
    );
    w.order_move(p(576.0, 0.0), &StraightLine)
        .expect("an order");
    run(&mut w, 10);
    assert!(drawn_at(&w).x > 250.0, "predicted along +x");
    // The server copy walked -y all along; a speed change re-walks it.
    apply(
        &mut w,
        WorldEvent::UpdateMaxSpeed {
            agent: PLAYER,
            max_speed: 288.0,
        },
    );
    assert_eq!(w.stats().prediction_rejected, 1);
    assert_eq!(w.stats().resyncs, 1);
    assert!(!w.is_client_controlled(PLAYER));
    let at = drawn_at(&w);
    let server = w
        .server_motion(PLAYER)
        .expect("server copy")
        .point_or_leg_end(w.server_now(), None);
    assert!(
        at.x.abs() < 1.0 && (at.y - server.y).abs() < 30.0,
        "{at:?} vs {server:?}"
    );
}

/// `44 UpdatePoint` takes control back before anything else:
/// both copies are placed, with no prediction
/// test.
///
/// Fails if the control removal is dropped: the prediction test rejects it.
#[test]
fn a_server_point_update_takes_control_back() {
    let mut w = world();
    w.order_move(p(576.0, 0.0), &StraightLine)
        .expect("an order");
    run(&mut w, 3);
    apply(
        &mut w,
        WorldEvent::UpdatePoint {
            agent: PLAYER,
            point: p(0.0, -500.0),
        },
    );
    assert!(!w.is_client_controlled(PLAYER));
    assert_eq!(w.stats().prediction_rejected, 0);
    assert_eq!(drawn_at(&w), p(0.0, -500.0));
    assert!(!drawn(&w).is_moving());
}

/// Skillbar: a cast that drops client movement prediction gives the
/// drawn copy back to the server (the record's control give-back): no longer
/// controlled, and the server's playback then moves it; nothing is sent.
///
/// Fails if `player_stop_client_control` does nothing: still controlled.
#[test]
fn a_cast_can_stop_client_control() {
    let mut w = world();
    w.order_move(p(576.0, 0.0), &StraightLine)
        .expect("an order");
    run(&mut w, 3);
    assert!(w.is_client_controlled(PLAYER));
    w.player_stop_client_control();
    assert!(!w.is_client_controlled(PLAYER));
    // Again, and on a world with no local player: nothing happens.
    w.player_stop_client_control();
    let mut none = World::new(Replica::View);
    none.player_stop_client_control();
}

/// `37`/`45`/`46` skip the drawn copy of the controlled agent — and of the
/// last-controlled one, even once control is gone.
///
/// Fails if the skip is removed: the drawn copy turns.
#[test]
fn turns_skip_the_controlled_and_last_controlled_drawn_copy() {
    let mut w = world();
    w.order_move(p(576.0, 0.0), &StraightLine)
        .expect("an order");
    let turn = WorldEvent::UpdateDirection {
        agent: PLAYER,
        direction: [0.0, 1.0],
        facing: 1,
    };
    apply(&mut w, turn);
    assert_eq!(drawn(&w).direction, [1.0, 0.0]);
    assert_eq!(
        w.server_motion(PLAYER).map(|m| m.direction),
        Some([0.0, 1.0])
    );
    apply(
        &mut w,
        WorldEvent::UpdatePoint {
            agent: PLAYER,
            point: p(0.0, 0.0),
        },
    );
    assert!(!w.is_client_controlled(PLAYER));
    apply(&mut w, turn);
    assert_eq!(drawn(&w).direction, [1.0, 0.0], "still the last controlled");
}

/// A controlled agent's record is the drawn copy's: refreshed from it when
/// 3333 ms old (the tracker's advance, the controlled branch).
///
/// Fails if refreshed from the server copy: a standing record.
#[test]
fn a_controlled_record_is_refreshed_from_the_drawn_copy() {
    let mut w = world();
    w.order_move(p(0.0, -3000.0), &StraightLine)
        .expect("an order");
    let first = w.history(PLAYER).and_then(super::History::newest_time);
    assert_eq!(first, Some(1000));
    run(&mut w, 40);
    let h = w.history(PLAYER).expect("a history");
    let newest = h.records().last().expect("a record");
    assert_eq!(
        newest.time, 4400,
        "the first frame 3333 ms on, at the view clock"
    );
    assert_eq!(newest.velocity, [0.0, -288.0], "the drawn copy's motion");
}

/// A server replica has no drawn copy to predict on.
#[test]
fn a_server_replica_refuses_an_order() {
    let mut w = World::new(Replica::Server);
    assert_eq!(
        w.order_move(p(1.0, 1.0), &StraightLine),
        Err(WorldError::NotAView)
    );
    assert_eq!(w.order_rotate(1.0), Err(WorldError::NotAView));
}

/// The player's turn in place (the rotate): flags `1`, so no persistent
/// rotation.
fn standing_world() -> World {
    world_with_flags(1)
}

/// The drawn copy's facing angle now.
fn drawn_angle(w: &World) -> f32 {
    let [x, y] = drawn(w).direction_at(w.now());
    y.atan2(x)
}

/// Standing, a left turn spins the drawn copy counter-clockwise at
/// `2π/3` rad/s toward `+inf` and returns `CtoS 64 (+inf, 1)`; a right
/// half turn re-aims it at `−inf` at half the rate, `(−inf, 0.5)`; turn `0`
/// aborts the spin where the facing is and sends `(atan2(facing), 1)`, after
/// which the facing holds.
///
/// The re-aim is a rotation update: the new target and rate are
/// written **before** the interpolation, and nothing interpolates between
/// events, so the 300 ms since the spin began are re-integrated at the new rate
/// — the facing jumps to `−0.3 s · 0.5 · 2π/3`, then turns on clockwise.
///
/// Fails if the turn is not queued on the drawn copy (it never turns) or the
/// stop does not abort it (it keeps spinning).
#[test]
fn a_standing_turn_spins_the_drawn_copy_and_a_stop_freezes_it() {
    let mut w = standing_world();
    assert_eq!(
        w.order_rotate(1.0),
        Ok(Some(OrderRotate {
            angle: f32::INFINITY,
            rate: 1.0
        }))
    );
    let d = drawn(&w);
    assert_eq!(
        (d.target_angle, d.rotation_rate),
        (f32::INFINITY, ROTATE_RATE)
    );
    assert!(!w.is_client_controlled(PLAYER), "a turn takes no control");
    run(&mut w, 3);
    let turned = drawn_angle(&w);
    assert!(
        (turned - 0.3 * ROTATE_RATE).abs() < 1e-3,
        "{turned}: 300 ms at 2π/3"
    );
    assert_eq!(
        w.order_rotate(-0.5),
        Ok(Some(OrderRotate {
            angle: f32::NEG_INFINITY,
            rate: 0.5
        }))
    );
    assert_eq!(drawn(&w).rotation_rate, 0.5 * ROTATE_RATE);
    let rebased = drawn_angle(&w);
    assert!(
        (rebased + 0.3 * 0.5 * ROTATE_RATE).abs() < 1e-3,
        "{rebased}: re-based at the new rate"
    );
    run(&mut w, 2);
    let back = drawn_angle(&w);
    assert!(
        (back - (rebased - 0.2 * 0.5 * ROTATE_RATE)).abs() < 1e-3,
        "{back}: clockwise at half the rate"
    );
    let stop = w.order_rotate(0.0).expect("stops").expect("sent");
    assert_eq!(stop.rate, ROTATE_STOP_RATE);
    assert!((stop.angle - back).abs() < 1e-6, "{stop:?} vs {back}");
    assert_eq!(drawn(&w).stop_rotation, 0, "the spin is aborted");
    run(&mut w, 3);
    assert_eq!(drawn_angle(&w), back, "the facing holds");
    assert_eq!(w.local_player().map(LocalPlayer::rotation), Some(0.0));
}

/// `CtoS 64` goes out only when `(angle, rate)` changes: a second identical
/// turn re-queues the spin but sends nothing; the initial pair is
/// `(0, 0)`, so a first stop facing east (`atan2 = 0`, rate 1) is still sent.
///
/// Fails if the `same` test is dropped: the repeat is sent.
#[test]
fn the_same_rotation_is_not_sent_twice() {
    let mut w = standing_world();
    let first = w.order_rotate(0.0).expect("stops");
    assert_eq!(
        first,
        Some(OrderRotate {
            angle: 0.0,
            rate: 1.0
        })
    );
    assert_eq!(w.order_rotate(0.0), Ok(None), "the same stop");
    assert!(w.order_rotate(1.0).expect("turns").is_some());
    assert_eq!(w.order_rotate(1.0), Ok(None), "the same turn");
    assert_ne!(drawn(&w).stop_rotation, 0, "still spinning");
}

/// A walking player: the turn is stored but the moving drawn copy takes no turn
/// (the rotation update's gate) and nothing is sent (the velocity is not zero).
///
/// Fails if the standing test is dropped: `CtoS 64` is sent while walking.
#[test]
fn a_walking_player_neither_turns_nor_sends() {
    let mut w = standing_world();
    w.order_move_dir([1.0, 0.0], 768.0, 1, 0, false, &StraightLine)
        .expect("walks");
    assert_eq!(w.order_rotate(1.0), Ok(None));
    assert_eq!(drawn(&w).stop_rotation, 0, "no spin while moving");
    assert_eq!(w.local_player().map(LocalPlayer::rotation), Some(1.0));
}

/// The rotate's gates: a record that is not `PLAYER_STATE_CONTROLLED`, or
/// carries state bit `0x1`, zeroes the stored turn and does nothing; bit `0x20`
/// does nothing and keeps it; flag `0x10` (the rotate order's own gate) does
/// nothing. The local player is `PLAYER_STATE_CONTROLLED` from the start.
///
/// Fails if the `PLAYER_STATE_CONTROLLED` test is dropped: the first case spins
/// and sends.
#[test]
fn set_rotation_refuses_a_player_it_does_not_control() {
    let mut w = standing_world();
    assert_eq!(
        w.local_player().map(|p| p.state),
        Some(PLAYER_STATE_CONTROLLED)
    );
    w.set_local_player_flags(0, 0);
    assert_eq!(w.order_rotate(1.0), Ok(None));
    assert_eq!(drawn(&w).stop_rotation, 0);

    let mut w = standing_world();
    assert!(w.order_rotate(1.0).expect("turns").is_some());
    w.set_local_player_flags(0, PLAYER_STATE_CONTROLLED | PLAYER_STATE_0X20);
    assert_eq!(w.order_rotate(0.5), Ok(None));
    assert_eq!(
        w.local_player().map(LocalPlayer::rotation),
        Some(1.0),
        "kept"
    );
    w.set_local_player_flags(
        0,
        PLAYER_STATE_CONTROLLED | super::control::PLAYER_STATE_0X1,
    );
    assert_eq!(w.order_rotate(0.5), Ok(None));
    assert_eq!(
        w.local_player().map(LocalPlayer::rotation),
        Some(0.0),
        "zeroed"
    );

    let mut w = standing_world();
    w.set_local_player_flags(PLAYER_FLAG_0X10, PLAYER_STATE_CONTROLLED);
    assert_eq!(w.order_rotate(1.0), Ok(None));
    assert_eq!(drawn(&w).stop_rotation, 0);
}

/// The rotate order requires `−1 <= turn <= 1`: past either end,
/// or NaN, is refused and changes nothing; both ends pass.
///
/// Fails if the range test is dropped: `1.5` spins.
#[test]
fn a_turn_outside_unit_range_is_refused() {
    let mut w = standing_world();
    for bad in [1.5, -1.000_001, f32::NAN, f32::INFINITY] {
        assert!(
            matches!(w.order_rotate(bad), Err(WorldError::Malformed { .. })),
            "{bad}"
        );
    }
    assert_eq!(drawn(&w).stop_rotation, 0);
    assert!(w.order_rotate(-1.0).expect("passes").is_some());
    assert!(w.order_rotate(1.0).expect("passes").is_some());
}

/// The queued rotate clamps the rate into `[π/100, 20π]`: a tiny turn spins
/// at the floor, and the constants are the client's `float`s.
///
/// Fails if the floor clamp is dropped: the drawn rate is `0.01 · 2π/3`.
#[test]
fn a_slow_turn_spins_at_the_rate_floor() {
    assert_eq!(ROTATE_RATE.to_bits(), 0x4006_0a92);
    assert_eq!(ROTATE_RATE_MAX.to_bits(), 0x427b_53d2);
    assert_eq!(ROTATE_RATE_MIN.to_bits(), 0x3d00_adfd);
    let mut w = standing_world();
    assert_eq!(
        w.order_rotate(0.01),
        Ok(Some(OrderRotate {
            angle: f32::INFINITY,
            rate: 0.01
        }))
    );
    assert_eq!(drawn(&w).rotation_rate, ROTATE_RATE_MIN);
}

/// A warmup notify's source turns the agent to face it:
/// the drawn copy at `(0, 0)` facing `+x`
/// aims at `atan2(100, 0)` at `2π/3` rad/s for a source at `(0, 100)`; no
/// source and the agent itself turn nothing. Catches a swapped `atan2` or a
/// facing away from the source.
#[test]
fn a_warmup_source_turns_the_agent_to_face_it() {
    const FOE: AgentId = AgentId(77);
    let mut w = standing_world();
    apply(
        &mut w,
        WorldEvent::Create(Spawn {
            flags: 1,
            ..Spawn::standing(FOE, 0x2000_0002, p(0.0, 100.0))
        }),
    );
    assert_eq!(w.face_source(PLAYER, AgentId(0)), Ok(false), "no source");
    assert_eq!(w.face_source(PLAYER, PLAYER), Ok(false), "itself");
    assert_eq!(w.face_source(PLAYER, FOE), Ok(true));
    let d = drawn(&w);
    assert!((d.target_angle - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    assert_eq!(d.rotation_rate, ROTATE_RATE);
    run(&mut w, 10);
    assert!(
        (drawn_angle(&w) - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
        "it arrives"
    );
}

/// A dead character cannot move: **the status word's dead bit refuses every movement order and
/// stops the walk in progress; resurrection lifts it.** The record's status set
/// stores the `240`/`241` word; on the dead bit's rise it aborts the move and
/// the turn. Catches the status never reaching the local player, or the walk
/// left running.
#[test]
fn a_dead_player_neither_moves_nor_turns_until_resurrected() {
    use crate::agent_stats::STATUS_DEAD;
    let mut w = world();
    let order = w
        .order_move(p(576.0, 0.0), &StraightLine)
        .expect("an order");
    assert!(order.send.is_some(), "alive: the click is sent");
    run(&mut w, 2);
    assert!(drawn(&w).is_moving(), "walking");
    // The rotate `(0.0)` on the now standing copy: its stop (`CtoS 64` at
    // the facing, rate 1), as an ordered stop would send.
    assert_eq!(
        w.set_local_player_status(STATUS_DEAD),
        Ok(Some(OrderRotate {
            angle: 0.0,
            rate: ROTATE_STOP_RATE
        }))
    );
    assert!(!drawn(&w).is_moving(), "the death stops the walk");
    let order = w
        .order_move(p(-300.0, 0.0), &StraightLine)
        .expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::NotAllowed);
    assert_eq!(order.send, None, "dead: no MoveTo");
    let dir = w
        .order_move_dir([1.0, 0.0], 768.0, 1, 0, true, &StraightLine)
        .expect("an order");
    assert_eq!(dir.send, None, "dead: no MoveDir");
    assert_eq!(w.order_rotate(1.0), Ok(None), "dead: no Rotate");
    assert_eq!(w.order_stop(), Ok(None), "dead: no Stop");
    run(&mut w, 2);
    assert!(!drawn(&w).is_moving(), "and no local prediction");
    // Resurrected: the orders go again.
    assert_eq!(w.set_local_player_status(0), Ok(None));
    let order = w
        .order_move(p(-300.0, 0.0), &StraightLine)
        .expect("an order");
    assert!(order.send.is_some(), "alive again: the click is sent");
}

/// **The orders refused while dead are exactly the gated ones**: Interact,
/// Follow, Pickup and a skill (cast or attack skill) are refused (and a
/// gadget's use, a dialog's answer, a transaction and a trade request); Attack,
/// the inventory's use, the target selection and the bar's hot key edits still
/// go. Catches a dead player interacting, following, picking up or casting; or
/// Attack refused, which is still sent.
#[test]
fn a_dead_player_sends_only_the_orders_the_client_lets_through() {
    use super::{refused_while_dead, skill_refused_while_dead};
    use crate::game_order::GameOrder as G;
    use crate::inventory::ItemOrder as I;
    use crate::skill::SkillId;
    use crate::skillbar::SkillbarCommand as S;
    for refused in [
        G::Interact { agent: 9, call: 0 },
        G::Follow { agent: 9 },
        G::Pickup { agent: 9, call: 0 },
        // The use order, the gadget's.
        G::Use { agent: 9, call: 0 },
        // The dialog answers.
        G::InteractResponse { option: 1 },
        G::UseResponse { option: 1 },
    ] {
        assert!(refused_while_dead(&I::Game(refused)), "{refused:?}");
    }
    // The merchant's transact (the transact order).
    assert!(refused_while_dead(&I::Transact(
        crate::vendor::TransactCommand::Buy {
            item: 5,
            quantity: 1,
            gold: 10,
        }
        .order()
    )));
    assert!(refused_while_dead(&I::Trade(
        crate::inventory::trade::TradeOrder::Request { agent: 9 }
    )));
    for sent in [
        I::Game(G::Attack { agent: 9, call: 0 }),
        I::Game(G::AgentSelection {
            active: 9,
            secondary: 0,
        }),
        I::Use { item: 5 },
    ] {
        assert!(!refused_while_dead(&sent), "{sent:?}");
    }
    let (skill, target) = (SkillId(312), AgentId(9));
    for refused in [
        S::OrderSkill {
            skill,
            copy: 0,
            target,
            alert: false,
        },
        S::OrderAttackSkill {
            skill,
            copy: 0,
            target,
            alert: false,
        },
    ] {
        assert!(skill_refused_while_dead(&refused), "{refused:?}");
    }
    assert!(!skill_refused_while_dead(&S::AlertSimple {
        alert: 9,
        agent: target
    }));
}

/// The desired-direction set arms the 250 ms face timer once; in third person
/// its fire turns nothing; in first person a standing 90° look turns the body
/// at the full `2π/3` (k = 0.75 ≥ 0.5) with one `CtoS 64 {π/2, 1}`; a small
/// look (`s < 0.1`) sends nothing; the dead bit's fall re-arms it. Fails
/// without the first-person gate, or without the armed test in
/// `set_desired_direction` (re-arm on every look: the due time moves).
#[test]
fn the_face_timer_turns_a_standing_first_person_body() {
    use super::control::FACE_DELAY_MS;
    use crate::agent_stats::STATUS_DEAD;
    let mut w = standing_world();
    w.set_desired_direction([0.0, 1.0]);
    let due = w
        .local_player()
        .and_then(LocalPlayer::face_timer)
        .expect("armed");
    assert_eq!(due, w.now() + FACE_DELAY_MS);
    run(&mut w, 1);
    w.set_desired_direction([0.0, 1.0]);
    assert_eq!(
        w.local_player().and_then(LocalPlayer::face_timer),
        Some(due),
        "no re-arm"
    );
    run(&mut w, 2);
    assert_eq!(w.face_timer(), Ok(None), "third person: nothing");
    assert_eq!(
        w.local_player().and_then(LocalPlayer::face_timer),
        None,
        "disarmed"
    );
    w.set_first_person(true);
    w.set_desired_direction([0.0, 1.0]);
    assert_eq!(w.face_timer(), Ok(None), "not due yet");
    run(&mut w, 3);
    assert_eq!(
        w.face_timer(),
        Ok(Some(OrderRotate {
            angle: std::f32::consts::FRAC_PI_2,
            rate: 1.0
        }))
    );
    // A look along the drawn facing (`s` under 0.1) sends nothing.
    run(&mut w, 10);
    let facing = drawn(&w).direction_at(w.now());
    w.set_desired_direction(facing);
    run(&mut w, 3);
    assert_eq!(w.face_timer(), Ok(None), "under 6°: nothing");
    assert_eq!(w.set_local_player_status(STATUS_DEAD).map(|_| ()), Ok(()));
    assert_eq!(w.set_local_player_status(0), Ok(None));
    assert_eq!(
        w.local_player().and_then(LocalPlayer::face_timer),
        Some(w.now() + FACE_DELAY_MS),
        "resurrection re-arms"
    );
}
