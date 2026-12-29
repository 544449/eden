//! More event rules, one scene each (the agent's timer, the own and others'
//! contact events, the movement stop and the cell-boundary event).

use eden_pathing::{MapPoint, StraightLine};

use super::super::super::{AgentId, MovePaths, Replica, World, WorldEvent};
use super::super::{FLAG_INVISIBLE, FLAG_SOLID};
use super::{
    AHEAD, BLOCKER, FAR_EAST, LIVING, MOVER, PLAY, START_MS, THIRD, Trees, mover, order, run,
    spawn, world,
};

/// The disk the cell rectangles hold.
const CELL_DISK: f32 = 40.0;
/// One cell, units.
const CELL: f32 = 2048.0;

/// `UpdateMoveTarget` for any agent.
fn order_agent(w: &mut World, agent: AgentId, dest: MapPoint, paths: &dyn MovePaths) {
    w.apply_with(
        WorldEvent::UpdateMoveTarget {
            agent,
            dest,
            plane: 0,
            move_target: 0,
        },
        paths,
    )
    .expect("ordered");
}

/// A world with the mover at `at` and nobody else.
fn alone_at(at: (f32, f32)) -> World {
    let mut w = World::new(Replica::Server);
    w.apply(WorldEvent::Connect {
        instance_ms: START_MS,
    })
    .expect("connect");
    w.apply(spawn(MOVER, at, PLAY, FLAG_SOLID, LIVING))
        .expect("the mover");
    w
}

/// The cell event is timed to the side the copy moves toward: from
/// `x = 500` (cells `[0, 1)`), east meets `2048` after `2048 − 540 = 1508`
/// units, west meets `0` after `500 − 40 = 460` — at run speed 5236.1 and
/// 1597.2 ms, rounded up.
///
/// Fails if the side chosen by `v > 0` is inverted: east gets 1598, west 5237.
#[test]
fn the_cell_event_is_timed_toward_the_side_moved_to() {
    /// The two crossing times above, ms.
    const EAST_MS: u32 = 5237;
    const WEST_MS: u32 = 1598;
    const FROM: (f32, f32) = (500.0, 0.0);
    assert_eq!(CELL - (FROM.0 + CELL_DISK), 1508.0);
    for (dest, want) in [(FAR_EAST.x, EAST_MS), (-FAR_EAST.x, WEST_MS)] {
        let mut w = alone_at(FROM);
        order(&mut w, MapPoint::new(dest, 0.0, 0), 0, &StraightLine);
        assert_eq!(
            mover(&w).body.cell_boundary,
            START_MS + want,
            "toward x = {dest}"
        );
    }
}

/// An arrival forces the cell event (the timer: due **or arrival**): the
/// crossing time watches only the leading side, so the trailing cell the
/// disk left on the way (`x − 40 > 0` from `x = 40` on) is dropped only now
/// — at `x = 300` the rectangle is `[0, 1)`, not the order's `[−1, 1)`.
///
/// Fails with an arrival without the cell event: the rectangle keeps cell −1.
#[test]
fn an_arrival_reregisters_the_cells() {
    /// `cell_rect((300, 0), 40)` and `cell_rect((0, 0), 40)`, both layers.
    const ARRIVED: [i8; 4] = [0, -1, 1, 1];
    const ORDERED: [i8; 4] = [-1, -1, 1, 1];
    let mut w = alone_at((0.0, 0.0));
    order(&mut w, MapPoint::new(300.0, 0.0, 0), 0, &StraightLine);
    assert_eq!(mover(&w).body.cells, [ORDERED; 2]);
    run(&mut w, 2000, &StraightLine);
    let m = mover(&w);
    assert!(!m.is_moving());
    assert_eq!(m.body.cells, [ARRIVED; 2]);
}

/// An obstacle event that changed the leg reruns the whole contact scan: the
/// player stopped at a tree (its destination inside it, at 2623 ms) drops the
/// contact with the agent beyond (due at 3500) instead of keeping it.
///
/// Fails if the rescan leaves out the obstacle event: the stale contact stays
/// armed.
#[test]
fn an_obstacle_stop_rescans_the_contacts() {
    let trees = Trees::new(&[(500.0, 0.0, 30.0)]);
    let mut w = world(&[spawn(BLOCKER, (800.0, 0.0), PLAY, FLAG_SOLID, LIVING)]);
    order(&mut w, MapPoint::new(500.0, 0.0, 0), 0, &trees);
    assert_ne!(mover(&w).body.radius_event, 0, "the agent ahead");
    run(&mut w, 2000, &trees);
    let m = mover(&w);
    assert_eq!(w.stats().body_stops, 1, "at the tree");
    assert!(!m.is_moving());
    assert_eq!(m.body.radius_event, 0);
}

/// An invisible copy is in no cell the other agents' radius events search:
/// walking at an agent that walks at it arms nothing on that agent.
///
/// Fails if an empty rectangle counts as meeting: the other agent's contact
/// event is armed at 382 ms.
#[test]
fn an_invisible_mover_arms_nobody() {
    let mut w = world(&[spawn(
        THIRD,
        (300.0, 0.0),
        PLAY,
        FLAG_SOLID | FLAG_INVISIBLE,
        LIVING,
    )]);
    order(&mut w, FAR_EAST, 0, &StraightLine);
    assert_eq!(
        mover(&w).body.radius_event,
        0,
        "an invisible agent is unseen"
    );
    order_agent(&mut w, THIRD, MapPoint::new(-1000.0, 0.0, 0), &StraightLine);
    assert_eq!(mover(&w).body.radius_event, 0);
}

/// A forced scan takes an agent ahead and within reach even when the two are
/// separating; an unforced one skips it. The blocker runs ahead at 400 u/s,
/// 60 units in front.
///
/// Fails if `force` is ignored: the forced scan skips it too.
#[test]
fn a_forced_scan_takes_a_separating_agent() {
    /// Faster than the mover's run.
    const SPRINT: f32 = 400.0;
    let mut sprinter = spawn(BLOCKER, (60.0, 0.0), PLAY, FLAG_SOLID, LIVING);
    if let WorldEvent::Create(s) = &mut sprinter {
        s.max_speed = SPRINT;
    }
    let mut w = world(&[sprinter]);
    order_agent(&mut w, BLOCKER, FAR_EAST, &StraightLine);
    order(&mut w, FAR_EAST, 0, &StraightLine);
    assert_eq!((w.stats().sidesteps, w.stats().body_stops), (0, 0));
    let (clock, bounds) = (w.server_now, w.bounds);
    let mut space = World::space(
        &mut w.agents,
        &mut w.bodies,
        false,
        clock,
        bounds,
        &StraightLine,
    );
    let mut outcomes = [false; 2];
    for (force, outcome) in [false, true].into_iter().zip(&mut outcomes) {
        let mut me = space.load(MOVER).expect("the mover");
        let p = me.m.point;
        *outcome = space.recalc_own(&mut me, clock, p, true, force);
    }
    assert_eq!(
        outcomes,
        [false, true],
        "[unforced, forced] changed the leg"
    );
}

/// After a sidestep the contact scan restarts at the lowest id: the
/// agent south (id 2), outside the cone of the eastward leg, is ahead of the
/// southward sidestep, so the same scan arms its contact
/// (`(200 − 80) / 288` s).
///
/// Fails without the restart: the scan ends after the blocker (id 3) and arms
/// nothing.
#[test]
fn the_contact_scan_restarts_after_a_sidestep() {
    /// [`the_contact_scan_restarts_after_a_sidestep`]'s contact, ms.
    const SOUTH_MS: u32 = 417;
    let mut w = world(&[
        spawn(BLOCKER, (0.0, -200.0), PLAY, FLAG_SOLID, LIVING),
        spawn(THIRD, (75.0, 5.0), PLAY, FLAG_SOLID, LIVING),
    ]);
    order(&mut w, FAR_EAST, 0, &StraightLine);
    let m = mover(&w);
    assert_eq!(w.stats().sidesteps, 1, "around the blocker, southward");
    assert!(m.velocity[1] < 0.0 && m.velocity[0].abs() < 1.0, "{m:?}");
    assert_eq!(m.body.radius_event, START_MS + SOUTH_MS);
}

/// `44 UpdatePoint` carries the body with it: the cells move and the others'
/// contact events run forced. A blocker teleported off the path no longer stops
/// the mover; one teleported onto it stops the mover there.
///
/// Fails with a point update without its body events: the mover stops at the
/// old spot and walks through the new one.
#[test]
fn a_teleported_blocker_blocks_where_it_lands() {
    /// Far off the path, and the mover's destination past the blocker.
    const AWAY: (f32, f32) = (500.0, 3000.0);
    const PAST: MapPoint = MapPoint::new(520.0, 0.0, 0);
    /// The mover's head start before the teleport, ms; then the rest.
    const BEFORE_MS: u32 = 500;
    const AFTER_MS: u32 = 3000;
    for (from, to, stops) in [(AHEAD, AWAY, 0), (AWAY, AHEAD, 1)] {
        let mut w = world(&[spawn(BLOCKER, from, PLAY, FLAG_SOLID, LIVING)]);
        order(&mut w, PAST, 0, &StraightLine);
        run(&mut w, BEFORE_MS, &StraightLine);
        w.apply(WorldEvent::UpdatePoint {
            agent: BLOCKER,
            point: MapPoint::new(to.0, to.1, 0),
        })
        .expect("a known agent");
        run(&mut w, AFTER_MS, &StraightLine);
        assert_eq!(w.stats().body_stops, stops, "{from:?} -> {to:?}");
        let m = mover(&w);
        if stops == 0 {
            assert_eq!((m.point.x, m.point.y), (PAST.x, PAST.y), "walked through");
        } else {
            assert!(!m.is_moving());
            assert!(m.point.x < PAST.x - PLAY, "stopped short: {m:?}");
        }
    }
}

/// The movement stop drops the obstacle event with the cell event: a mover
/// stopped by an agent no longer waits on the tree beyond it (due at 6063 ms).
///
/// Fails if the stop keeps the obstacle event.
#[test]
fn a_stop_drops_the_obstacle_event() {
    let trees = Trees::new(&[(1500.0, 0.0, 30.0)]);
    let mut w = world(&[spawn(BLOCKER, (500.0, 0.0), PLAY, FLAG_SOLID, LIVING)]);
    order(&mut w, MapPoint::new(520.0, 0.0, 0), 0, &trees);
    assert_ne!(mover(&w).body.external, 0, "the tree ahead");
    run(&mut w, 3000, &trees);
    let m = mover(&w);
    assert_eq!(w.stats().body_stops, 1, "at the agent");
    assert!(!m.is_moving());
    assert_eq!(m.body.external, 0);
}

/// The others' contact events arm another agent's contact only when sooner than the
/// one it has pending: the mover, bound for an agent 300 east (contact at 764 ms),
/// keeps that event when a third agent walking at it from 1500 east would meet it
/// later (2466 ms).
///
/// Fails if armed whenever finite: the later contact replaces the sooner one.
#[test]
fn a_later_contact_does_not_postpone_a_pending_one() {
    let mut w = world(&[
        spawn(BLOCKER, (300.0, 0.0), PLAY, FLAG_SOLID, LIVING),
        spawn(THIRD, (1500.0, 0.0), PLAY, FLAG_SOLID, LIVING),
    ]);
    order(&mut w, FAR_EAST, 0, &StraightLine);
    let pending = mover(&w).body.radius_event;
    assert_ne!(pending, 0);
    order_agent(&mut w, THIRD, MapPoint::new(-1000.0, 0.0, 0), &StraightLine);
    let after = mover(&w).body.radius_event;
    assert_eq!(after, pending, "the sooner contact stays");
    assert!(after.wrapping_sub(START_MS) < 1000, "{after}");
}
