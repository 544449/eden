//! Synthetic message sequences in, agent positions over time out.
//!
//! Every sequence is built here from the messages' field meanings.

#![allow(clippy::float_cmp)] // exact values: zero velocity, snapped points

use eden_pathing::MapPoint;

use super::{
    AgentId, AgentKind, Bounds, FLAG_PERSISTENT_ROTATION, MAX_AGENTS, NoGround, Replica, Spawn,
    World, WorldError, WorldEvent, WorldSnapshot,
};

const PLAYER: AgentId = AgentId(7);
const EAST: [f32; 2] = [1.0, 0.0];

fn spawn(agent: AgentId, x: f32, y: f32) -> Spawn {
    Spawn {
        flags: 9,
        time: 0,
        ..Spawn::standing(agent, 0x2000_0001, MapPoint::new(x, y, 0))
    }
}

/// A seeded world at instance time 1000 with the player at the origin.
fn world(replica: Replica) -> World {
    let mut w = World::new(replica);
    apply(&mut w, WorldEvent::Connect { instance_ms: 1000 });
    let mut s = spawn(PLAYER, 0.0, 0.0);
    s.time = 1000;
    apply(&mut w, WorldEvent::Create(s));
    w
}

fn apply(w: &mut World, event: WorldEvent) {
    w.apply(event).expect("a valid event applies");
}

fn advance(w: &mut World, delta_ms: u32) {
    apply(w, WorldEvent::Advance { delta_ms });
}

fn frame(w: &mut World, elapsed_ms: u32) {
    w.advance_view(elapsed_ms).expect("a view world advances");
}

/// The defs: 2 and 3 are gadgets and keep their number (the reach compares
/// defs), 4 is the ground item.
///
/// Fails if 2 maps to `Item`.
#[test]
fn the_defs_are_the_clients() {
    use super::event::{DEF_GADGETS, DEF_ITEM, DEF_LIVING};
    /// Defs without a variant: none, and one past the cinematic camera's 5.
    const UNREGISTERED: [u32; 2] = [0, 6];
    assert_eq!(
        AgentKind::from_wire(UNREGISTERED[1]),
        AgentKind::Other(UNREGISTERED[1])
    );
    assert_eq!(AgentKind::from_wire(DEF_LIVING), AgentKind::Living);
    assert_eq!(AgentKind::from_wire(DEF_ITEM), AgentKind::Item);
    for def in DEF_GADGETS {
        assert_eq!(AgentKind::from_wire(def), AgentKind::Gadget(def));
    }
    let [none, other] = UNREGISTERED;
    for def in [
        none,
        DEF_LIVING,
        DEF_GADGETS[0],
        DEF_GADGETS[1],
        DEF_ITEM,
        other,
    ] {
        assert_eq!(AgentKind::from_wire(def).to_wire(), def, "def {def}");
    }
}

fn row(w: &World) -> super::AgentSnapshot {
    *w.snapshot(&NoGround)
        .agent(PLAYER)
        .expect("the player is in the snapshot")
}

fn walk_to(w: &mut World, x: f32, y: f32, plane: u32) {
    apply(
        w,
        WorldEvent::UpdateMovePath {
            agent: PLAYER,
            dest: MapPoint::new(x, y, plane),
            plane: 0,
        },
    );
}

#[test]
fn a_move_reaches_its_target_when_distance_over_speed_says_and_lands_on_it() {
    let mut w = world(Replica::Server);
    walk_to(&mut w, 1000.0, 0.0, 0); // 3472.2 ms at 288 u/s, floored
    advance(&mut w, 1000);
    let r = row(&w);
    assert!((r.point.x - 288.0).abs() < 1e-3 && r.moving, "{r:?}");
    advance(&mut w, 2471);
    assert!(row(&w).moving, "1 ms short of arrival");
    advance(&mut w, 1);
    let r = row(&w);
    assert_eq!(
        r.point,
        MapPoint::new(1000.0, 0.0, 0),
        "exactly the destination"
    );
    assert!(!r.moving && r.velocity == [0.0, 0.0]);
    assert_eq!(r.movement_animation, None);
    assert_eq!(w.stats().arrivals, 1);
}

#[test]
fn a_moving_agent_runs_forward_and_faces_its_way() {
    let mut w = world(Replica::Server);
    walk_to(&mut w, 0.0, 576.0, 0);
    let r = row(&w);
    assert!((r.facing - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    assert_eq!(r.movement_animation, Some(24), "the middle table, ahead");
}

#[test]
fn the_view_runs_on_frame_time_and_is_caught_up_when_it_lags() {
    let mut w = world(Replica::View);
    walk_to(&mut w, 576.0, 0.0, 0);
    // Frames move the drawn copy; Advance alone does not while it is close.
    frame(&mut w, 16);
    frame(&mut w, 17);
    assert_eq!(w.now(), 1033);
    assert!((row(&w).point.x - 288.0 * 0.033).abs() < 1e-3);
    advance(&mut w, 500);
    assert_eq!(w.now(), 1033, "500 ms behind is within the slack");
    advance(&mut w, 600);
    assert_eq!(w.now(), 2100, "1067 ms behind: pulled to the server clock");
    assert_eq!(w.stats().view_catch_ups, 1);
}

#[test]
fn a_view_far_ahead_is_thrown_forward_and_then_pulled_back() {
    let mut w = world(Replica::View);
    walk_to(&mut w, 576.0, 0.0, 0);
    // Whole seconds of frames against 1 ms Advances: the view runs ahead at
    // 31/32 until it is more than 10 s ahead of the server clock.
    let mut rounds = 0;
    while w.stats().view_far_ahead == 0 {
        frame(&mut w, 1000);
        advance(&mut w, 1);
        rounds += 1;
        assert!(rounds < 20, "never got 10 s ahead");
    }
    // Thrown forward by 0x7fffffff: every timer fired, the walk is over.
    assert_eq!(w.stats().arrivals, 1);
    assert!(!row(&w).moving);
    // The next Advance finds the view ~2³¹ behind and pulls it back.
    let catch_ups = w.stats().view_catch_ups;
    advance(&mut w, 1);
    assert_eq!(w.stats().view_catch_ups, catch_ups + 1);
    assert_eq!(w.now(), w.server_now());
}

#[test]
fn frames_without_advances_stall_the_view_and_report_it() {
    let mut w = world(Replica::View);
    assert_eq!(w.advance_view(1249), Ok(None));
    assert_eq!(w.advance_view(1), Ok(Some(super::StallNotice::Stalled)));
    let before = w.now();
    w.advance_view(1000).expect("a frame"); // 2250 ms in: half speed
    assert_eq!(w.now(), before + 500);
    w.advance_view(1000).expect("a frame"); // 3250 ms: stopped
    let frozen = w.now();
    assert_eq!(w.advance_view(500), Ok(None));
    assert_eq!(w.now(), frozen, "past 3250 ms the view stands still");
    advance(&mut w, 16);
    assert_eq!(w.advance_view(16), Ok(Some(super::StallNotice::Resumed)));
}

#[test]
fn the_server_replica_refuses_frame_time() {
    let mut w = world(Replica::Server);
    assert_eq!(w.advance_view(16), Err(WorldError::NotAView));
    let mut v = world(Replica::View);
    assert!(matches!(
        v.advance_view(0x8000_0000),
        Err(WorldError::Malformed { .. })
    ));
}

#[test]
fn a_speed_change_rewalks_from_here_but_a_move_type_waits_for_the_next_leg() {
    let mut w = world(Replica::Server);
    walk_to(&mut w, 576.0, 0.0, 0);
    advance(&mut w, 1000); // at 288
    apply(
        &mut w,
        WorldEvent::UpdateMaxSpeed {
            agent: PLAYER,
            max_speed: 144.0,
        },
    );
    advance(&mut w, 1000);
    assert!((row(&w).point.x - 432.0).abs() < 1e-3);
    apply(
        &mut w,
        WorldEvent::UpdateMoveType {
            agent: PLAYER,
            move_speed: 0.5,
            facing: 1,
        },
    );
    advance(&mut w, 500);
    assert!(
        (row(&w).point.x - 504.0).abs() < 1e-3,
        "the leg keeps 144 u/s"
    );
    walk_to(&mut w, 504.0, 72.0, 0); // the next leg is at 72 u/s
    advance(&mut w, 500);
    assert!((row(&w).point.y - 36.0).abs() < 1e-3);
}

#[test]
fn a_point_update_moves_a_still_agent_and_stops_a_moving_one() {
    let mut w = world(Replica::Server);
    let p = MapPoint::new(-500.0, 40.0, 2);
    apply(
        &mut w,
        WorldEvent::UpdatePoint {
            agent: PLAYER,
            point: p,
        },
    );
    assert_eq!(row(&w).point, p);

    walk_to(&mut w, 0.0, 40.0, 0);
    advance(&mut w, 500);
    let q = MapPoint::new(-288.0, 40.0, 0);
    apply(
        &mut w,
        WorldEvent::UpdatePoint {
            agent: PLAYER,
            point: q,
        },
    );
    advance(&mut w, 1000);
    let r = row(&w);
    assert_eq!(r.point, q);
    assert!(!r.moving);
    assert_eq!(w.motion(PLAYER).map(|m| m.target), Some(None));
}

/// `44 UpdatePoint` is a teleport: a walking agent is drawn at the new point on
/// the next frame — no playback ease from the old one — standing, its leg gone,
/// and it stays there.
///
/// Fails if the drawn copy is not sent `44`: it walks on from the old point.
#[test]
fn a_point_update_teleports_the_drawn_copy() {
    /// Frames walked before the teleport, and after it.
    const FRAMES: usize = 10;
    const STEP_MS: u32 = 16;
    let mut w = world(Replica::View);
    walk_to(&mut w, 576.0, 0.0, 0);
    for _ in 0..FRAMES {
        advance(&mut w, STEP_MS);
        frame(&mut w, STEP_MS);
    }
    assert!(row(&w).moving);
    let far = MapPoint::new(-1500.0, 900.0, 0);
    apply(
        &mut w,
        WorldEvent::UpdatePoint {
            agent: PLAYER,
            point: far,
        },
    );
    frame(&mut w, STEP_MS);
    let r = row(&w);
    assert_eq!((r.point, r.moving), (far, false), "at once");
    for _ in 0..FRAMES {
        advance(&mut w, STEP_MS);
        frame(&mut w, STEP_MS);
    }
    assert_eq!(row(&w).point, far, "and it stays");
    assert_eq!(w.motion(PLAYER).map(|m| m.target), Some(None));
}

#[test]
fn an_abort_stops_the_agent_where_it_is() {
    let mut w = world(Replica::Server);
    walk_to(&mut w, 576.0, 0.0, 0);
    advance(&mut w, 500);
    apply(&mut w, WorldEvent::UpdateMoveAbort { agent: PLAYER });
    advance(&mut w, 5000);
    let r = row(&w);
    assert!((r.point.x - 144.0).abs() < 1e-3 && !r.moving);
}

#[test]
fn the_plane_the_agent_is_on_and_the_one_it_arrives_on() {
    let mut w = world(Replica::Server);
    apply(
        &mut w,
        WorldEvent::UpdateMovePath {
            agent: PLAYER,
            dest: MapPoint::new(288.0, 0.0, 17),
            plane: 5,
        },
    );
    advance(&mut w, 500);
    assert_eq!(row(&w).point.plane, 5, "field 3 is the current plane");
    advance(&mut w, 500);
    assert_eq!(row(&w).point.plane, 17, "arrival takes the leg end's plane");
}

#[test]
fn a_spawn_mid_move_carries_on_along_its_leg_and_a_detour_walks_on() {
    let mut w = World::new(Replica::Server);
    apply(&mut w, WorldEvent::Connect { instance_ms: 2000 });
    let mut s = spawn(PLAYER, 0.0, 0.0);
    // Valid at 1500, heading +y at 288 u/s, leg ends at (0, 288) at 2500,
    // then on to the destination (288, 288).
    s.time = 1500;
    s.stop_movement = 2500;
    s.velocity = [0.0, 288.0];
    s.segment = MapPoint::new(0.0, 288.0, 0);
    s.target = MapPoint::new(288.0, 288.0, 0);
    apply(&mut w, WorldEvent::Create(s));
    assert!((row(&w).point.y - 144.0).abs() < 1e-3);
    advance(&mut w, 500);
    assert_eq!(row(&w).point, MapPoint::new(0.0, 288.0, 0));
    assert!(row(&w).moving, "the detour's end starts the last leg");
    advance(&mut w, 1000);
    assert_eq!(row(&w).point, MapPoint::new(288.0, 288.0, 0));
    assert_eq!(w.stats().arrivals, 1);
}

#[test]
fn a_view_replica_shifts_a_spawns_stop_time_by_its_lead() {
    let mut w = World::new(Replica::View);
    apply(&mut w, WorldEvent::Connect { instance_ms: 1000 });
    frame(&mut w, 100); // the view leads the server by 100
    let mut s = spawn(PLAYER, 0.0, 0.0);
    s.time = 1000;
    s.stop_movement = 2000;
    s.velocity = [288.0, 0.0];
    s.segment = MapPoint::new(288.0, 0.0, 0);
    s.target = s.segment;
    apply(&mut w, WorldEvent::Create(s));
    assert_eq!(w.motion(PLAYER).map(|m| m.stop_movement), Some(2100));
}

#[test]
fn turns_are_ignored_while_moving_unless_rotation_persists() {
    let mut w = world(Replica::Server);
    walk_to(&mut w, 576.0, 0.0, 0);
    let turn = WorldEvent::UpdateRotation {
        agent: PLAYER,
        target_angle: std::f32::consts::PI,
        rate: std::f32::consts::PI,
    };
    apply(&mut w, turn);
    assert_eq!(w.stats().ignored_rotations, 1);
    apply(
        &mut w,
        WorldEvent::UpdateFlags {
            agent: PLAYER,
            flags: 9 | FLAG_PERSISTENT_ROTATION,
        },
    );
    apply(&mut w, turn);
    advance(&mut w, 1000);
    let r = row(&w);
    assert!(
        (r.facing.abs() - std::f32::consts::PI).abs() < 1e-4,
        "{r:?}"
    );
    assert_eq!(r.movement_animation, Some(18), "backing up");
}

#[test]
fn a_still_agent_turns_the_short_way_and_lands_on_its_target() {
    let mut w = world(Replica::Server);
    let to = -std::f32::consts::FRAC_PI_2;
    apply(
        &mut w,
        WorldEvent::UpdateRotation {
            agent: PLAYER,
            target_angle: to,
            rate: std::f32::consts::PI,
        },
    );
    advance(&mut w, 250);
    assert!((row(&w).facing + std::f32::consts::FRAC_PI_4).abs() < 1e-4);
    advance(&mut w, 250);
    assert_eq!(w.motion(PLAYER).and_then(|m| m.angle), Some(to), "landed");
    assert!((row(&w).facing - to).abs() < 1e-6);
    apply(
        &mut w,
        WorldEvent::UpdateDirection {
            agent: PLAYER,
            direction: [0.0, 1.0],
            facing: 4,
        },
    );
    assert!((row(&w).facing + std::f32::consts::FRAC_PI_2).abs() < 1e-6);
}

#[test]
fn destroy_removes_the_agent_and_later_updates_are_counted_not_applied() {
    let mut w = world(Replica::Server);
    apply(&mut w, WorldEvent::Destroy { agent: PLAYER });
    assert!(w.is_empty());
    assert_eq!(w.snapshot(&NoGround).agents, []);
    assert_eq!(
        w.apply(WorldEvent::UpdateMoveAbort { agent: PLAYER }),
        Err(WorldError::UnknownAgent {
            event: "UpdateMoveAbort",
            agent: PLAYER
        })
    );
    assert_eq!(
        w.apply(WorldEvent::Destroy { agent: PLAYER }),
        Err(WorldError::UnknownAgent {
            event: "Destroy",
            agent: PLAYER
        })
    );
    assert_eq!(w.stats().unknown_agent, 2);
}

#[test]
fn updates_for_an_unknown_agent_change_nothing() {
    let mut w = world(Replica::Server);
    walk_to(&mut w, 576.0, 0.0, 0);
    let before = w.snapshot(&NoGround);
    let ghost = AgentId(9999);
    let p = MapPoint::new(1.0, 2.0, 0);
    let events = [
        WorldEvent::Destroy { agent: ghost },
        WorldEvent::UpdateDirection {
            agent: ghost,
            direction: EAST,
            facing: 1,
        },
        WorldEvent::UpdateFlags {
            agent: ghost,
            flags: 0,
        },
        WorldEvent::UpdateMaxSpeed {
            agent: ghost,
            max_speed: 1.0,
        },
        WorldEvent::UpdateMoveAbort { agent: ghost },
        WorldEvent::UpdateMovePath {
            agent: ghost,
            dest: p,
            plane: 0,
        },
        WorldEvent::UpdateMoveTarget {
            agent: ghost,
            dest: p,
            plane: 0,
            move_target: 0,
        },
        WorldEvent::UpdateMoveType {
            agent: ghost,
            move_speed: 1.0,
            facing: 1,
        },
        WorldEvent::UpdatePoint {
            agent: ghost,
            point: p,
        },
        WorldEvent::UpdateRotateAbort { agent: ghost },
        WorldEvent::UpdateRotation {
            agent: ghost,
            target_angle: 0.0,
            rate: 1.0,
        },
    ];
    let count = u64::try_from(events.len()).expect("small");
    for event in events {
        assert!(
            matches!(w.apply(event), Err(WorldError::UnknownAgent { agent, .. }) if agent == ghost),
            "{event:?}"
        );
    }
    assert_eq!(w.stats().unknown_agent, count);
    assert_eq!(w.snapshot(&NoGround), before);
}

/// Applies each of `events` to a bounded world with the player walking, and
/// asserts every one is refused as malformed, counted, and changes nothing.
fn assert_all_malformed(events: &[WorldEvent]) {
    let mut w = World::with_bounds(
        Replica::Server,
        Bounds {
            x0: -1000.0,
            y0: -1000.0,
            x1: 1000.0,
            y1: 1000.0,
        },
    );
    apply(&mut w, WorldEvent::Connect { instance_ms: 1000 });
    apply(&mut w, WorldEvent::Create(spawn(PLAYER, 0.0, 0.0)));
    walk_to(&mut w, 576.0, 0.0, 0);
    let before = w.snapshot(&NoGround);
    let clock = w.now();
    for &event in events {
        assert!(
            matches!(w.apply(event), Err(WorldError::Malformed { .. })),
            "{event:?}"
        );
    }
    assert_eq!(
        w.stats().malformed,
        u64::try_from(events.len()).expect("small")
    );
    assert_eq!(w.now(), clock);
    assert!(!w.contains(AgentId(8)));
    assert_eq!(w.snapshot(&NoGround), before);
}

/// What a create is refused for.
#[test]
fn malformed_creates_are_refused_counted_and_change_nothing() {
    let with = |f: fn(&mut Spawn)| {
        let mut s = spawn(AgentId(8), 10.0, 10.0);
        f(&mut s);
        WorldEvent::Create(s)
    };
    assert_all_malformed(&[
        WorldEvent::Create(spawn(PLAYER, 1.0, 1.0)), // already exists
        with(|s| s.point.x = f32::INFINITY),
        with(|s| s.point.y = f32::NAN),
        with(|s| s.point.x = 5000.0),
        with(|s| s.direction = [f32::NAN, 0.0]),
        with(|s| s.max_speed = f32::INFINITY),
        with(|s| {
            s.stop_movement = 2000;
            s.target = MapPoint::new(f32::INFINITY, f32::INFINITY, 0);
        }),
    ]);
}

/// What an update is refused for.
#[test]
fn malformed_updates_are_refused_counted_and_change_nothing() {
    let p = |x: f32, y: f32| MapPoint::new(x, y, 0);
    assert_all_malformed(&[
        WorldEvent::Advance {
            delta_ms: 0x8000_0000,
        },
        WorldEvent::UpdateDirection {
            agent: PLAYER,
            direction: [f32::INFINITY, 0.0],
            facing: 1,
        },
        WorldEvent::UpdateFlags {
            agent: PLAYER,
            flags: 9 ^ 2,
        },
        WorldEvent::UpdateMaxSpeed {
            agent: PLAYER,
            max_speed: -1.0,
        },
        WorldEvent::UpdateMaxSpeed {
            agent: PLAYER,
            max_speed: f32::NAN,
        },
        WorldEvent::UpdateMovePath {
            agent: PLAYER,
            dest: p(f32::NAN, 0.0),
            plane: 0,
        },
        WorldEvent::UpdateMovePath {
            agent: PLAYER,
            dest: p(1000.5, 0.0),
            plane: 0,
        },
        WorldEvent::UpdateMoveTarget {
            agent: PLAYER,
            dest: p(0.0, -2000.0),
            plane: 0,
            move_target: 3,
        },
        WorldEvent::UpdateMoveType {
            agent: PLAYER,
            move_speed: 0.001,
            facing: 1,
        },
        WorldEvent::UpdateMoveType {
            agent: PLAYER,
            move_speed: 1.5,
            facing: 1,
        },
        WorldEvent::UpdateMoveType {
            agent: PLAYER,
            move_speed: 1.0,
            facing: 16,
        },
        WorldEvent::UpdatePoint {
            agent: PLAYER,
            point: p(f32::NEG_INFINITY, 0.0),
        },
        WorldEvent::UpdateRotation {
            agent: PLAYER,
            target_angle: 0.0,
            rate: -1.0,
        },
        WorldEvent::UpdateRotation {
            agent: PLAYER,
            target_angle: f32::NAN,
            rate: 1.0,
        },
        // `dt * inf` would make the facing NaN on both copies for days.
        WorldEvent::UpdateRotation {
            agent: PLAYER,
            target_angle: f32::INFINITY,
            rate: f32::INFINITY,
        },
    ]);
}

/// Turn values are not range-checked: a zero rate lands at once, and a target
/// outside `[-π, π]` is taken as sent.
#[test]
fn a_zero_rate_turn_lands_at_once_and_any_finite_target_is_taken() {
    let mut w = world(Replica::Server);
    apply(
        &mut w,
        WorldEvent::UpdateRotation {
            agent: PLAYER,
            target_angle: 1.0,
            rate: 0.0,
        },
    );
    advance(&mut w, 0);
    assert_eq!(w.motion(PLAYER).and_then(|m| m.angle), Some(1.0));
    apply(
        &mut w,
        WorldEvent::UpdateRotation {
            agent: PLAYER,
            target_angle: 4.0,
            rate: 1.0,
        },
    );
    assert_ne!(w.motion(PLAYER).map(|m| m.stop_rotation), Some(0));
}

#[test]
fn the_table_refuses_a_new_agent_past_its_bound() {
    let mut w = World::new(Replica::Server);
    for id in 0..MAX_AGENTS {
        let id = u32::try_from(id).expect("fits");
        apply(&mut w, WorldEvent::Create(spawn(AgentId(id), 0.0, 0.0)));
    }
    let next = u32::try_from(MAX_AGENTS).expect("fits");
    assert_eq!(
        w.apply(WorldEvent::Create(spawn(AgentId(next), 0.0, 0.0))),
        Err(WorldError::Capacity)
    );
    assert_eq!(w.len(), MAX_AGENTS);
    assert_eq!(w.stats().over_capacity, 1);
}

#[test]
fn the_ground_lifts_each_row_and_no_ground_is_none() {
    let mut w = world(Replica::Server);
    apply(&mut w, WorldEvent::Create(spawn(AgentId(8), 100.0, 0.0)));
    let ground = |p: MapPoint| (p.x > 50.0).then_some(-p.x);
    let snap = w.snapshot(&ground);
    assert_eq!(snap.agent(PLAYER).map(|a| a.z), Some(None));
    assert_eq!(snap.agent(AgentId(8)).map(|a| a.z), Some(Some(-100.0)));
    assert!(w.snapshot(&NoGround).agents.iter().all(|a| a.z.is_none()));
}

/// The same stream and the same frames give the same snapshots, bit for bit.
#[test]
fn replaying_one_stream_gives_identical_snapshots() {
    let stream = [
        WorldEvent::Connect {
            instance_ms: 494_312,
        },
        WorldEvent::Create(spawn(PLAYER, -8329.79, 14504.88)),
        WorldEvent::Create(spawn(AgentId(11), -8000.0, 14000.0)),
        WorldEvent::UpdateMovePath {
            agent: PLAYER,
            dest: MapPoint::new(-7000.0, 15000.0, 0),
            plane: 0,
        },
        WorldEvent::Advance { delta_ms: 20 },
        WorldEvent::UpdateMoveType {
            agent: PLAYER,
            move_speed: 0.75,
            facing: 1,
        },
        WorldEvent::Advance { delta_ms: 41 },
        WorldEvent::UpdateMovePath {
            agent: AgentId(11),
            dest: MapPoint::new(-8100.0, 14100.0, 5),
            plane: 0,
        },
        WorldEvent::Advance { delta_ms: 357 },
    ];
    let run = || -> Vec<WorldSnapshot> {
        let mut w = World::new(Replica::View);
        let mut out = Vec::new();
        for event in stream {
            apply(&mut w, event);
            frame(&mut w, 16);
            out.push(w.snapshot(&NoGround));
        }
        out
    };
    assert_eq!(run(), run());
}

/// `41` reaches the server copy only; the drawn copy takes the order from the
/// history on its next frame.
#[test]
fn a_movement_order_reaches_the_drawn_copy_through_the_playback() {
    let mut w = world(Replica::View);
    walk_to(&mut w, 576.0, 0.0, 0);
    let dest = MapPoint::new(576.0, 0.0, 0);
    assert_eq!(w.server_motion(PLAYER).and_then(|m| m.target), Some(dest));
    assert_eq!(w.motion(PLAYER).and_then(|m| m.target), None);
    assert_eq!(w.history(PLAYER).map(|h| h.records().len()), Some(1));
    frame(&mut w, 0);
    assert_eq!(w.motion(PLAYER).and_then(|m| m.target), Some(dest));
    assert_eq!(w.stats().playback_moves, 1);
    assert_eq!(w.stats().playback_snaps, 0);
    // In step, the next frame changes nothing.
    frame(&mut w, 16);
    frame(&mut w, 16);
    assert_eq!(w.stats().playback_moves, 1);
}

/// `43` changes the server copy's move speed only; a `39` then re-walks both
/// copies, at 144 u/s and at 288 u/s. Once the drawn copy is more than 25
/// units off the recorded path, the playback puts it back on it and hands it
/// the record's move type.
#[test]
fn a_drawn_copy_off_the_recorded_path_is_placed_back_on_it() {
    let mut w = world(Replica::View);
    walk_to(&mut w, 10_000.0, 0.0, 0);
    frame(&mut w, 0);
    apply(
        &mut w,
        WorldEvent::UpdateMoveType {
            agent: PLAYER,
            move_speed: 0.5,
            facing: 1,
        },
    );
    apply(
        &mut w,
        WorldEvent::UpdateMaxSpeed {
            agent: PLAYER,
            max_speed: 288.0,
        },
    );
    assert_eq!(w.motion(PLAYER).map(|m| m.move_speed), Some(1.0));
    for _ in 0..4 {
        advance(&mut w, 250);
        frame(&mut w, 250);
        if w.stats().playback_snaps > 0 {
            break;
        }
    }
    assert_eq!(w.stats().playback_snaps, 1);
    let view = *w.motion(PLAYER).expect("the drawn copy");
    assert_eq!(view.move_speed, 0.5, "the record's move type came with it");
    assert!((view.velocity[0] - 144.0).abs() < 1e-3, "{view:?}");
    // It stands on the server copy's recorded path: 144 u/s since 1000.
    let at = w.now();
    let x = row(&w).point.x;
    let expected = 144.0 * f64::from(at - 1000) * 0.001;
    let x = f64::from(x);
    assert!((x - expected).abs() < 1.0, "{x} vs {expected}");
}

/// The snap is `distance > 25`, or an unordered distance: 25 units off stays,
/// 25.5 is placed back.
#[test]
fn the_playback_snaps_past_25_units_and_not_at_25() {
    let w = world(Replica::View);
    let still = *w.motion(PLAYER).expect("the drawn copy");
    let here = still.point;
    let look = |x: f32| super::Lookup {
        point: MapPoint::new(x, 0.0, 0),
        dest: None,
        record: None,
    };
    let line = eden_pathing::StraightLine;
    let mut view = still;
    assert_eq!(
        super::correct(&mut view, &look(25.0), here, 1000, None, &line),
        (false, false)
    );
    assert_eq!(view.point, here, "exactly 25 units: left alone");
    let mut view = still;
    assert_eq!(
        super::correct(&mut view, &look(25.5), here, 1000, None, &line),
        (true, false)
    );
    assert_eq!(view.point, MapPoint::new(25.5, 0.0, 0), "placed back");
}

/// The 25-unit test is a **path** distance: 10 units away
/// in a straight line, but round a wall, is placed back.
///
/// Fails if the straight line is measured: left alone.
#[test]
fn the_playback_snap_is_a_path_distance() {
    /// A navmesh whose every path is 30 units long.
    struct RoundTheWall;
    impl eden_pathing::PathDistance for RoundTheWall {
        fn path_distance(&self, _: MapPoint, _: MapPoint, range: f32) -> f32 {
            30.0_f32.min(range + 1.0)
        }
    }
    let w = world(Replica::View);
    let still = *w.motion(PLAYER).expect("the drawn copy");
    let here = still.point;
    let look = super::Lookup {
        point: MapPoint::new(here.x + 10.0, here.y, 0),
        dest: None,
        record: None,
    };
    let mut view = still;
    assert_eq!(
        super::correct(&mut view, &look, here, 1000, None, &RoundTheWall),
        (true, false)
    );
    let mut view = still;
    assert_eq!(
        super::correct(
            &mut view,
            &look,
            here,
            1000,
            None,
            &eden_pathing::StraightLine
        ),
        (false, false)
    );
}

/// A 300 × 300 plane with a wall at x 100..110, y 100..200: four cells —
/// the bottom band, the middle band's left and right, the top band — built
/// by the `pathing` module's own test builder (one copy).
fn walled_map() -> eden_pathing::PathMap {
    use eden_pathing::testing::{map, plane, rect};
    map(vec![plane(
        &[
            rect(0.0, 300.0, 0.0, 100.0),
            rect(0.0, 100.0, 100.0, 200.0),
            rect(110.0, 300.0, 100.0, 200.0),
            rect(0.0, 300.0, 200.0, 300.0),
        ],
        &[],
    )])
}

/// The renderer's entry point asks its `PathDistance`: across the
/// wall, 20 units in a straight line but more than 25 round it, the drawn
/// copy is placed back through `advance_view_with(&PathQuery)`, and left
/// alone through `advance_view` (the straight line).
///
/// Fails if `advance_view_with` ignores `paths`: no snap.
#[test]
fn the_playback_asks_the_navmesh_it_is_given() {
    let map = walled_map();
    let blocked = eden_pathing::BlockedPlanes::default();
    let query = eden_pathing::PathQuery {
        map: &map,
        blocked: &blocked,
    };
    let (from, to) = (
        MapPoint::new(95.0, 150.0, 0),
        MapPoint::new(115.0, 150.0, 0),
    );
    let distance = |a, b, range| eden_pathing::PathDistance::path_distance(&query, a, b, range);
    // The fixture is a navmesh, not an unlocatable void: the way round the
    // wall's corners is ~110 units (2 × √2525 + 10, table roots).
    let round = distance(to, from, 1000.0);
    assert!((105.0..115.0).contains(&round), "round the wall: {round}");
    assert_eq!(
        distance(to, from, super::PLAYBACK_SNAP),
        26.0,
        "past the range"
    );
    let run = |navmesh: bool| {
        let mut w = World::new(Replica::View);
        apply(&mut w, WorldEvent::Connect { instance_ms: 1000 });
        let mut s = spawn(PLAYER, from.x, from.y);
        s.time = 1000;
        apply(&mut w, WorldEvent::Create(s));
        walk_to(&mut w, to.x, to.y, 0); // 20 units: arrives at 1069
        advance(&mut w, 100); // the drawn copy still stands at `from`
        if navmesh {
            w.advance_view_with(0, &query)
                .expect("a view world advances");
        } else {
            frame(&mut w, 0);
        }
        w
    };
    let w = run(true);
    assert_eq!(w.stats().playback_snaps, 1);
    assert_eq!(w.motion(PLAYER).map(|m| m.point), Some(to));
    let w = run(false);
    assert_eq!(w.stats().playback_snaps, 0);
    assert_eq!(w.motion(PLAYER).map(|m| m.point), Some(from));
}

/// A leg that ends on its timer is recorded at the timer's own time, not at
/// the `Advance` that passed it: the clock is set to each timer's time before
/// it fires.
#[test]
fn an_arrival_is_recorded_at_its_timers_time() {
    let mut w = world(Replica::View);
    walk_to(&mut w, 288.0, 0.0, 0); // ends at 2000
    advance(&mut w, 1500);
    let newest = *w
        .history(PLAYER)
        .and_then(|h| h.records().last())
        .expect("a record");
    assert_eq!(newest.time, 2000, "{newest:?}");
    assert_eq!(newest.point, MapPoint::new(288.0, 0.0, 0));
    assert_eq!(newest.velocity, [0.0, 0.0]);
}

/// Rounds of `advance_ms` then a `frame_ms` frame until the playback
/// refreshes the history (the newest record changes); returns the view time
/// the playback ran at and the server time then.
fn frames_until_refresh(w: &mut World, advance_ms: u32, frame_ms: u32) -> (u32, u32) {
    let before = w.history(PLAYER).and_then(super::History::newest_time);
    for _ in 0..100 {
        advance(w, advance_ms);
        let t = w.now();
        frame(w, frame_ms);
        if w.history(PLAYER).and_then(super::History::newest_time) != before {
            return (t, w.server_now());
        }
    }
    panic!("the history was never refreshed");
}

fn still_record_at_1000(w: &mut World) {
    apply(
        w,
        WorldEvent::UpdatePoint {
            agent: PLAYER,
            point: MapPoint::new(0.0, 0.0, 0),
        },
    );
    assert_eq!(
        w.history(PLAYER).and_then(super::History::newest_time),
        Some(1000)
    );
}

/// A history whose newest record is more than 3333 ms older than the view time
/// is refreshed from the server copy, at the first frame past it.
#[test]
fn a_history_older_than_3333_ms_is_refreshed_by_the_playback() {
    let mut w = world(Replica::View);
    still_record_at_1000(&mut w);
    let (t, _) = frames_until_refresh(&mut w, 100, 100);
    assert_eq!(t, 4400, "the first frame more than 3333 ms after 1000");
}

/// The refresh records at the server copy's own clock, not at the view time the
/// playback runs at.
#[test]
fn the_refresh_records_at_the_server_clock_not_the_view_clock() {
    let mut w = world(Replica::View);
    still_record_at_1000(&mut w);
    advance(&mut w, 900); // the view now lags by 900, inside the slack
    let (t, server) = frames_until_refresh(&mut w, 100, 100);
    assert!(server.wrapping_sub(t) >= 500, "view {t}, server {server}");
    let newest = w.history(PLAYER).and_then(super::History::newest_time);
    assert_eq!(newest, Some(server));
}

/// A drawn agent with agent flags `& 0x10000` is left alone by the playback:
/// no playback of a `41`, and no 3333 ms refresh of its history.
#[test]
fn a_drawn_agent_with_flag_0x10000_gets_no_playback_and_no_refresh() {
    let mut w = World::new(Replica::View);
    apply(&mut w, WorldEvent::Connect { instance_ms: 1000 });
    let mut s = spawn(PLAYER, 0.0, 0.0);
    s.time = 1000;
    s.flags = 9 | 0x0001_0000; // the client's literal, not the constant under test
    apply(&mut w, WorldEvent::Create(s));
    walk_to(&mut w, 576.0, 0.0, 0);
    assert_eq!(w.history(PLAYER).map(|h| h.records().len()), Some(1));
    for _ in 0..40 {
        advance(&mut w, 100);
        frame(&mut w, 100);
    }
    assert_eq!(w.motion(PLAYER).and_then(|m| m.target), None, "not played");
    assert_eq!(w.stats().playback_moves + w.stats().playback_snaps, 0);
    // The server copy arrived at 3000 and was recorded then; 3333 ms after
    // that the playback would have refreshed it, and does not.
    assert_eq!(
        w.history(PLAYER).and_then(super::History::newest_time),
        Some(3000)
    );
    for _ in 0..40 {
        advance(&mut w, 100);
        frame(&mut w, 100);
    }
    assert_eq!(
        w.history(PLAYER).and_then(super::History::newest_time),
        Some(3000),
        "no refresh"
    );
    assert!(w.motion(PLAYER).is_some_and(|m| m.flags & 0x0001_0000 != 0));
}

/// A movement order is recorded at the server clock, the clock of the copy
/// it moves, even while the view clock lags it.
#[test]
fn an_order_is_recorded_at_the_server_clock_while_the_view_lags() {
    let mut w = world(Replica::View);
    advance(&mut w, 500); // inside the 1000 ms slack: the view stays at 1000
    assert_eq!((w.now(), w.server_now()), (1000, 1500));
    walk_to(&mut w, 576.0, 0.0, 0);
    let newest = *w
        .history(PLAYER)
        .and_then(|h| h.records().last())
        .expect("a record");
    assert_eq!(newest.time, 1500, "{newest:?}");
    assert_eq!(newest.velocity, [288.0, 0.0]);
}

/// An update the server copy accepts is applied to it even when the
/// lagging drawn copy's state refuses it; the refusal is counted apart.
#[test]
fn a_drawn_copy_refusal_does_not_roll_back_the_server_copy() {
    let mut w = world(Replica::View);
    walk_to(&mut w, 288.0, 0.0, 0);
    frame(&mut w, 16); // the drawn copy takes the leg
    advance(&mut w, 1000); // the server copy arrives; the drawn one lags
    assert!(!w.server_motion(PLAYER).expect("server copy").is_moving());
    assert!(w.motion(PLAYER).expect("drawn copy").is_moving());
    let toggle = WorldEvent::UpdateFlags {
        agent: PLAYER,
        flags: 9 ^ 2,
    };
    assert_eq!(w.apply(toggle), Ok(()));
    assert_eq!(w.server_motion(PLAYER).map(|m| m.flags & 0xffff), Some(11));
    assert_eq!(w.motion(PLAYER).map(|m| m.flags & 0xffff), Some(9));
    assert_eq!(w.stats().drawn_copy_refusals, 1);
    assert_eq!(w.stats().malformed, 0);
}

/// With `EDEN_BLESS` set, replaces the rows of the const `name` in `file` (a
/// path under this crate's `src/`) with `rows`, one per line; otherwise does
/// nothing. The rows are Eden's own regression vectors.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "bless only: the offsets come from finds in the same text"
)]
pub(super) fn bless_rows(file: &str, name: &str, rows: &[String]) {
    if std::env::var_os("EDEN_BLESS").is_none() {
        return;
    }
    let path = format!("{}/src/{file}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let open = text
        .find(&format!("const {name}: "))
        .and_then(|at| text.get(at..)?.find("= [\n").map(|i| at + i + 4));
    let close = open.and_then(|open| text.get(open..)?.find("    ];\n").map(|i| open + i));
    let (Some(open), Some(close)) = (open, close) else {
        panic!("{path}: no `const {name}` row block");
    };
    let body: String = rows
        .iter()
        .flat_map(|r| ["        ", r.as_str(), ",\n"])
        .collect();
    let out = format!("{}{body}{}", &text[..open], &text[close..]);
    let wrote = std::fs::write(&path, out);
    assert!(wrote.is_ok(), "{path}: {wrote:?}");
}
