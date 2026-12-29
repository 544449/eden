//! Body blocking through the world:
//! synthetic agents and obstacles only.

#![allow(clippy::float_cmp, reason = "exact stops and counters")]

use super::super::{AgentId, AgentKind, MovePaths, Replica, Spawn, World, WorldEvent};
use super::{FLAG_NO_TARGET_STOP, FLAG_SOLID, SIDESTEP_MAX};
use eden_assets::map::{Obstacle, ObstacleCell, ObstacleGrid};
use eden_pathing::{
    MapPoint, ObstacleHit, ObstacleRayError, PathDistance, StraightLine, obstacle_ray,
};

mod event_tests;

/// The instance clock at `Connect`.
const START_MS: u32 = 1000;
/// The mover and the blockers.
const MOVER: AgentId = AgentId(1);
const BLOCKER: AgentId = AgentId(2);
const THIRD: AgentId = AgentId(3);
/// Radii from the client's list: `play`, `nonc`.
const PLAY: f32 = 12.0;
const NONC: f32 = 42.0;
/// Base run speed, units per second.
const RUN: f32 = 288.0;
/// The client's spacing between two agents of one def.
const SPACING: f32 = 56.0;
/// Defs: living, and a ground item (def 4).
const LIVING: u32 = 1;
const ITEM: u32 = 4;
/// A frame, ms.
const STEP_MS: u32 = 16;
/// The body events run on 64-ms boundaries: the most a mover overruns a
/// contact by, in units, at [`RUN`] (`63 ms · 288 u/s`), and a margin.
const OVERRUN: f32 = 18.2;
/// An east-bound mover's destination far behind the blocker.
const FAR_EAST: MapPoint = MapPoint::new(1000.0, 0.0, 0);
/// The blocker straight ahead.
const AHEAD: (f32, f32) = (500.0, 0.0);

/// Two team tokens, four-character tags ("att1", "mon1").
const TEAM_A: u32 = 0x6174_7431;
const TEAM_B: u32 = 0x6d6f_6e31;
/// The `att1` players' team radius.
const ATT1_TEAM_RADIUS: f32 = 12.0;

/// A living, solid `play`-sized agent in team `(token, radius)`.
fn teammate(id: AgentId, at: (f32, f32), (token, team_radius): (u32, f32)) -> WorldEvent {
    let mut e = spawn(id, at, PLAY, FLAG_SOLID, LIVING);
    if let WorldEvent::Create(s) = &mut e {
        s.team_token = token;
        s.team_radius = team_radius;
    }
    e
}

fn spawn(id: AgentId, (x, y): (f32, f32), radius: f32, flags: u32, def: u32) -> WorldEvent {
    WorldEvent::Create(Spawn {
        kind: AgentKind::from_wire(def),
        flags,
        max_speed: RUN,
        radius,
        time: START_MS,
        ..Spawn::standing(id, 0x2000_0001, MapPoint::new(x, y, 0))
    })
}

/// A server-copy world: the mover at the origin and `others`.
fn world(others: &[WorldEvent]) -> World {
    team_world((0, 0.0), others)
}

/// [`world`] with the mover in team `team`.
fn team_world(team: (u32, f32), others: &[WorldEvent]) -> World {
    let mut w = World::new(Replica::Server);
    w.apply(WorldEvent::Connect {
        instance_ms: START_MS,
    })
    .expect("connect");
    w.apply(teammate(MOVER, (0.0, 0.0), team))
        .expect("the mover");
    for &e in others {
        w.apply(e).expect("spawned");
    }
    w
}

fn order(w: &mut World, dest: MapPoint, move_target: u32, paths: &dyn MovePaths) {
    w.apply_with(
        WorldEvent::UpdateMoveTarget {
            agent: MOVER,
            dest,
            plane: 0,
            move_target,
        },
        paths,
    )
    .expect("ordered");
}

/// `ms` of server time in frames.
fn run(w: &mut World, ms: u32, paths: &dyn MovePaths) {
    let mut left = ms;
    while left > 0 {
        let step = left.min(STEP_MS);
        w.apply_with(WorldEvent::Advance { delta_ms: step }, paths)
            .expect("advanced");
        left = left.saturating_sub(step);
    }
}

fn mover(w: &World) -> super::AgentMotion {
    *w.server_motion(MOVER).expect("the mover")
}

fn distance(a: MapPoint, (x, y): (f32, f32)) -> f32 {
    (a.x - x).hypot(a.y - y)
}

/// Head-on into a standing agent whose reach holds the destination: the
/// mover stops at contact — `12 + 12 + 56 = 80` from it, overrun by at most
/// one 64-ms grain — and never reaches it.
///
/// Fails without the contact event: the mover walks through to its destination.
#[test]
fn a_mover_stops_at_a_standing_agent() {
    let mut w = world(&[spawn(BLOCKER, AHEAD, PLAY, FLAG_SOLID, LIVING)]);
    order(&mut w, MapPoint::new(520.0, 0.0, 0), 0, &StraightLine);
    run(&mut w, 3000, &StraightLine);
    let m = mover(&w);
    assert!(!m.is_moving(), "stopped: {m:?}");
    let gap = distance(m.point, AHEAD);
    let reach = PLAY + PLAY + SPACING;
    assert!(
        gap <= reach && gap > reach - OVERRUN,
        "stopped {gap} from it"
    );
    assert_eq!(w.stats().body_stops, 1);
    // The contact is due at 2459 ms and fires on the grain, at 2495: the
    // mover is at 288 · 1.495 = 430.56, 69.44 short — not at 80.
    assert!((gap - GRAIN_GAP).abs() < 0.01, "{gap}");
}

/// [`a_mover_stops_at_a_standing_agent`]'s stop, `500 − 288 · 1.495`.
const GRAIN_GAP: f32 = 69.44;

/// The reach is each agent's own radius: against a 42-unit agent the stop
/// is at `12 + 42 + 56 = 110`, not 80.
///
/// Fails if the mover's radius is used for both: it stops at 80.
#[test]
fn the_reach_reads_each_agents_radius() {
    let mut w = world(&[spawn(BLOCKER, AHEAD, NONC, FLAG_SOLID, LIVING)]);
    order(&mut w, MapPoint::new(520.0, 0.0, 0), 0, &StraightLine);
    run(&mut w, 3000, &StraightLine);
    let gap = distance(mover(&w).point, AHEAD);
    let reach = PLAY + NONC + SPACING;
    assert!(
        gap <= reach && gap > reach - OVERRUN,
        "stopped {gap} from it"
    );
}

/// Two `att1` players (one team token, team radius 12 each, Create f11/f12)
/// touch at `12 + 12 = 24`, not at the `80` of strangers.
///
/// Fails if the spawn's team fields are dropped (both 0): the stop is at 80.
#[test]
fn teammates_touch_at_twice_the_team_radius() {
    let team = (TEAM_A, ATT1_TEAM_RADIUS);
    let mut w = team_world(team, &[teammate(BLOCKER, AHEAD, team)]);
    let dest = MapPoint::new(510.0, 0.0, 0);
    order(&mut w, dest, 0, &StraightLine);
    run(&mut w, 3000, &StraightLine);
    let m = mover(&w);
    assert!(!m.is_moving(), "stopped: {m:?}");
    assert_eq!(w.stats().body_stops, 1, "not walked through to {dest:?}");
    let gap = distance(m.point, AHEAD);
    let reach = ATT1_TEAM_RADIUS + ATT1_TEAM_RADIUS;
    assert!(
        gap <= reach && gap > reach - OVERRUN,
        "stopped {gap} from it"
    );
}

/// Party members (one token, team radius 0) touch at 0: the mover walks
/// through.
///
/// Fails if the token is not carried: the mover stops at 80.
#[test]
fn a_party_member_is_walked_through() {
    let party = (TEAM_A, 0.0);
    let mut w = team_world(party, &[teammate(BLOCKER, AHEAD, party)]);
    order(&mut w, MapPoint::new(520.0, 0.0, 0), 0, &StraightLine);
    run(&mut w, 3000, &StraightLine);
    let m = mover(&w);
    assert_eq!((m.point.x, m.point.y), (520.0, 0.0));
    assert_eq!((w.stats().sidesteps, w.stats().body_stops), (0, 0));
}

/// `StoC` 47 changes the token, so the reach: the party member moved to
/// another team blocks at `12 + 12 + 56` again.
///
/// Fails if `UpdateTeamToken` is ignored: the mover walks through.
#[test]
fn a_team_token_update_changes_the_reach() {
    let party = (TEAM_A, 0.0);
    let mut w = team_world(party, &[teammate(BLOCKER, AHEAD, party)]);
    w.apply(WorldEvent::UpdateTeamToken {
        agent: BLOCKER,
        token: TEAM_B,
    })
    .expect("a known agent");
    order(&mut w, MapPoint::new(520.0, 0.0, 0), 0, &StraightLine);
    run(&mut w, 3000, &StraightLine);
    let gap = distance(mover(&w).point, AHEAD);
    assert!((gap - GRAIN_GAP).abs() < 0.01, "{gap}");
    assert!(
        w.apply(WorldEvent::UpdateTeamToken {
            agent: AgentId(99),
            token: TEAM_B,
        })
        .is_err(),
        "an unknown agent is refused"
    );
}

/// The constructor's check: a radius below the team radius, or a NaN in either,
/// refuses the `Create`; equal is fine.
///
/// Fails if the check is dropped: the bad spawns are taken.
#[test]
fn a_radius_below_the_team_radius_is_refused() {
    for (team_radius, taken) in [(PLAY, true), (PLAY + 1.0, false), (f32::NAN, false)] {
        let mut w = world(&[]);
        let got = w.apply(teammate(BLOCKER, AHEAD, (TEAM_A, team_radius)));
        assert_eq!(got.is_ok(), taken, "team radius {team_radius}");
    }
}

/// Create f16 is the sidestep count of a leg sent mid-walk, and only a
/// moving agent reads it: at the budget, the first
/// touch stops the mover instead of sidestepping.
///
/// Fails if f16 is dropped: the mover sidesteps.
#[test]
fn a_moving_spawn_keeps_its_sidestep_count() {
    /// Four seconds of running due east: `4 · 288` units.
    const LEG_MS: u32 = 4000;
    const LEG_END: MapPoint = MapPoint::new(1152.0, 0.0, 0);
    let created = |moving: bool| {
        let mut e = spawn(THIRD, (0.0, 0.0), PLAY, FLAG_SOLID, LIVING);
        if let WorldEvent::Create(s) = &mut e {
            s.path_around_count = SIDESTEP_MAX;
            if moving {
                s.stop_movement = START_MS + LEG_MS;
                s.velocity = [RUN, 0.0];
                s.target = LEG_END;
                s.segment = LEG_END;
            }
        }
        e
    };
    for (moving, sidesteps) in [(true, 0), (false, 1)] {
        let mut w = world(&[spawn(BLOCKER, AHEAD, PLAY, FLAG_SOLID, LIVING)]);
        w.apply(WorldEvent::Destroy { agent: MOVER }).expect("gone");
        w.apply(created(moving)).expect("spawned");
        let count = w
            .server_motion(THIRD)
            .expect("spawned")
            .body
            .path_around_count;
        assert_eq!(count == SIDESTEP_MAX, moving, "moving {moving}");
        if !moving {
            // The standing copy is sent the same leg as an order.
            w.apply(WorldEvent::UpdateMovePath {
                agent: THIRD,
                dest: LEG_END,
                plane: 0,
            })
            .expect("ordered");
        }
        run(&mut w, 3000, &StraightLine);
        assert_eq!(w.stats().sidesteps, sidesteps, "moving {moving}");
    }
}

/// A destination clear of the blocker: the mover sidesteps it (one
/// path-around), finishes the detour leg — which zeroes the counter — and
/// arrives.
///
/// Fails if the reset in `begin_segment(detour = false)` is dropped: the
/// counter is still 1 on arrival.
#[test]
fn a_mover_sidesteps_and_the_finished_detour_resets_the_count() {
    let mut w = world(&[spawn(BLOCKER, AHEAD, PLAY, FLAG_SOLID, LIVING)]);
    order(&mut w, FAR_EAST, 0, &StraightLine);
    run(&mut w, 6000, &StraightLine);
    let m = mover(&w);
    assert!(!m.is_moving());
    assert_eq!((m.point.x, m.point.y), (FAR_EAST.x, FAR_EAST.y), "arrived");
    assert!(w.stats().sidesteps >= 1);
    assert_eq!(w.stats().body_stops, 0);
    assert_eq!(m.body.path_around_count, 0);
}

/// Walking to an agent (`move_target`) ends at contact even with a clear
/// destination behind it: an arrival, not a sidestep.
///
/// Fails if the move-target test is dropped: the mover sidesteps.
#[test]
fn the_agent_walked_to_ends_the_walk_at_contact() {
    let mut w = world(&[spawn(BLOCKER, AHEAD, PLAY, FLAG_SOLID, LIVING)]);
    order(&mut w, FAR_EAST, BLOCKER.0, &StraightLine);
    run(&mut w, 3000, &StraightLine);
    let m = mover(&w);
    assert!(!m.is_moving());
    assert_eq!(w.stats().sidesteps, 0);
    assert!(distance(m.point, AHEAD) <= PLAY + PLAY + SPACING);
}

/// Items do not block: a ground item (def 4) spawns without the
/// solid bit, and the mover walks through it.
///
/// Fails if the solid test is dropped: the mover stops or sidesteps.
#[test]
fn an_item_never_blocks() {
    let mut w = world(&[spawn(BLOCKER, AHEAD, f32::EPSILON, 0, ITEM)]);
    order(&mut w, FAR_EAST, 0, &StraightLine);
    run(&mut w, 4000, &StraightLine);
    let m = mover(&w);
    assert_eq!((m.point.x, m.point.y), (FAR_EAST.x, FAR_EAST.y));
    assert_eq!((w.stats().sidesteps, w.stats().body_stops), (0, 0));
}

/// A dead agent (solid bit clear) does not block; an invisible one (bit 1)
/// has no layer-0 cell, so it is never a candidate even when solid.
///
/// Fails if the cell for an invisible agent is kept: the mover stops.
#[test]
fn the_dead_and_the_invisible_never_block() {
    for flags in [0, FLAG_SOLID | super::FLAG_INVISIBLE] {
        let mut w = world(&[spawn(BLOCKER, AHEAD, PLAY, flags, LIVING)]);
        order(&mut w, MapPoint::new(520.0, 0.0, 0), 0, &StraightLine);
        run(&mut w, 3000, &StraightLine);
        let m = mover(&w);
        assert_eq!((m.point.x, m.point.y), (520.0, 0.0), "flags {flags:#x}");
        assert_eq!(w.stats().body_stops, 0, "flags {flags:#x}");
    }
}

/// Malformed: a NaN radius never reaches the reach — the constructor's check
/// refuses it ([`a_radius_below_the_team_radius_is_refused`]). An obstacle
/// query the client would assert on is counted and ends the obstacle event.
/// Neither panics.
#[test]
fn malformed_bodies_are_counted_not_fatal() {
    let mut w = world(&[]);
    assert!(
        w.apply(spawn(BLOCKER, AHEAD, f32::NAN, FLAG_SOLID, LIVING))
            .is_err()
    );

    let trees = Trees::new(&[(500.0, 0.0, f32::NAN)]);
    let mut w = world(&[]);
    order(&mut w, FAR_EAST, 0, &trees);
    run(&mut w, 4000, &trees);
    assert!(w.stats().body_asserts > 0);
    let m = mover(&w);
    assert_eq!((m.point.x, m.point.y), (FAR_EAST.x, FAR_EAST.y));
}

/// A solid living agent of radius `radius` at `at`; a negative radius
/// carries the same team radius (the constructor's check, `radius >= team
/// radius`, accepts `−inf` against `−inf`).
fn unbounded(id: AgentId, at: (f32, f32), radius: f32) -> WorldEvent {
    let mut e = spawn(id, at, radius, FLAG_SOLID, LIVING);
    if let WorldEvent::Create(s) = &mut e
        && radius < 0.0
    {
        s.team_radius = radius;
    }
    e
}

/// A server world of `agents`.
fn world_of(agents: &[WorldEvent]) -> World {
    let mut w = World::new(Replica::Server);
    w.apply(WorldEvent::Connect {
        instance_ms: START_MS,
    })
    .expect("connect");
    for &e in agents {
        w.apply(e).expect("spawned");
    }
    w
}

/// Radii the constructor's check accepts can still make a NaN reach — `+inf`
/// against `−inf` — and the contact's time to contact then asserts (negative,
/// NaN): counted (`body_asserts`), never fatal. (a) The mover's own scan meets
/// a standing blocker; (b) a forced scan (`UpdatePoint`) of a standing agent
/// meets one walking away (whose own scan, the other way, sees nothing).
///
/// Fails if either arm's count is dropped: that scene counts nothing.
#[test]
fn a_nan_reach_from_infinite_radii_is_counted() {
    let mut own = world_of(&[
        unbounded(MOVER, (0.0, 0.0), f32::INFINITY),
        unbounded(BLOCKER, AHEAD, f32::NEG_INFINITY),
    ]);
    order(&mut own, FAR_EAST, 0, &StraightLine);
    run(&mut own, 500, &StraightLine);
    assert!(own.stats().body_asserts > 0, "the own scan asserts");

    let mut other = world_of(&[
        unbounded(MOVER, (0.0, 0.0), f32::INFINITY),
        unbounded(BLOCKER, (-200.0, 0.0), f32::NEG_INFINITY),
    ]);
    other
        .apply_with(
            WorldEvent::UpdateMoveTarget {
                agent: BLOCKER,
                dest: MapPoint::new(-1000.0, 0.0, 0),
                plane: 0,
                move_target: 0,
            },
            &StraightLine,
        )
        .expect("ordered");
    run(&mut other, 100, &StraightLine);
    let before = other.stats().body_asserts;
    other
        .apply_with(
            WorldEvent::UpdatePoint {
                agent: MOVER,
                point: MapPoint::new(1.0, 0.0, 0),
            },
            &StraightLine,
        )
        .expect("moved");
    assert!(
        other.stats().body_asserts > before,
        "the forced scan asserts ({before} before)"
    );
}

/// Both copies run it: in a view world the drawn copy, following the server
/// copy's record, stands where the server copy stopped.
#[test]
fn the_drawn_copy_stops_with_the_server_copy() {
    let mut w = World::new(Replica::View);
    w.apply(WorldEvent::Connect {
        instance_ms: START_MS,
    })
    .expect("connect");
    w.apply(spawn(MOVER, (0.0, 0.0), PLAY, FLAG_SOLID, LIVING))
        .expect("the mover");
    w.apply(spawn(BLOCKER, AHEAD, PLAY, FLAG_SOLID, LIVING))
        .expect("the blocker");
    order(&mut w, MapPoint::new(520.0, 0.0, 0), 0, &StraightLine);
    for _ in 0..250 {
        w.apply(WorldEvent::Advance { delta_ms: STEP_MS })
            .expect("advanced");
        w.advance_view(STEP_MS).expect("a frame");
    }
    let drawn = *w.motion(MOVER).expect("drawn");
    assert!(!drawn.is_moving());
    let gap = distance(drawn.point, AHEAD);
    assert!(gap <= PLAY + PLAY + SPACING, "drawn copy {gap} from it");
}

/// The progress test has no solid test: a non-solid item within reach of
/// the mover (`12 + ε`, no spacing between defs) in the sidestep's
/// direction refuses it, so the mover stops instead.
///
/// Fails with a solid test in the progress test: the mover sidesteps.
#[test]
fn an_item_at_the_sidestep_point_refuses_it() {
    // The blocker just north of the path: contact is checked at x ≈ 430.6
    // (the 64-ms grain), and the mover would step south.
    let blocker = (500.0, 10.0);
    let item = (431.0, -8.0);
    let mut w = world(&[
        spawn(BLOCKER, blocker, PLAY, FLAG_SOLID, LIVING),
        spawn(THIRD, item, f32::EPSILON, 0, ITEM),
    ]);
    order(&mut w, FAR_EAST, 0, &StraightLine);
    run(&mut w, 3000, &StraightLine);
    assert_eq!(w.stats().sidesteps, 0);
    assert_eq!(w.stats().body_stops, 1);
    assert!(!mover(&w).is_moving());
}

/// The budget: a touch with the counter already at [`SIDESTEP_MAX`] stops
/// the mover (the old value is tested, `< 6`), one below sidesteps.
///
/// Fails with `<=`: the seventh re-block sidesteps.
#[test]
fn the_seventh_reblock_stops() {
    for (count, sidesteps) in [(SIDESTEP_MAX - 1, 1), (SIDESTEP_MAX, 0)] {
        let mut w = world(&[spawn(BLOCKER, AHEAD, PLAY, FLAG_SOLID, LIVING)]);
        order(&mut w, FAR_EAST, 0, &StraightLine);
        // Mid-detour: the counter as six earlier sidesteps left it.
        if let Some(a) = w.agents.get_mut(&MOVER) {
            a.sync.body.path_around_count = count;
        }
        run(&mut w, 2000, &StraightLine);
        assert_eq!(w.stats().sidesteps, sidesteps, "count {count}");
        assert_eq!(w.stats().body_stops, 1 - sidesteps, "count {count}");
    }
}

/// Order dependence: two agents met at once — the one walked to and
/// a plain blocker — are visited in ascending id. The target first ends the
/// walk; the blocker first sidesteps, after which the target is behind the
/// new leg and skipped.
#[test]
fn the_lower_id_decides_a_double_contact() {
    let left = (500.0, 30.0);
    let right = (500.0, -30.0);
    let mut outcomes = Vec::new();
    for (target, plain) in [(BLOCKER, THIRD), (THIRD, BLOCKER)] {
        let mut w = world(&[
            spawn(target, left, PLAY, FLAG_SOLID, LIVING),
            spawn(plain, right, PLAY, FLAG_SOLID, LIVING),
        ]);
        order(&mut w, FAR_EAST, target.0, &StraightLine);
        run(&mut w, 2000, &StraightLine);
        outcomes.push((w.stats().sidesteps, w.stats().body_stops));
    }
    assert_eq!(outcomes[0], (0, 1), "the target first: stop");
    assert_ne!(
        outcomes[1], outcomes[0],
        "the blocker first: another outcome"
    );
}

/// Tag-13 obstacle circles, through the real ray over one cell.
struct Trees(ObstacleGrid);

impl Trees {
    fn new(circles: &[(f32, f32, f32)]) -> Self {
        let obstacles: Vec<Obstacle> = circles
            .iter()
            .map(|&(x, y, radius)| Obstacle { x, y, radius })
            .collect();
        let count = u8::try_from(obstacles.len()).expect("few");
        Self(ObstacleGrid {
            width: 1,
            height: 1,
            cells: vec![ObstacleCell { first: 0, count }],
            obstacles,
        })
    }
}

/// The map rect the trees' one cell covers.
const MAP: [f32; 4] = [-4096.0, -4096.0, 4096.0, 4096.0];

impl PathDistance for Trees {
    fn path_distance(&self, a: MapPoint, b: MapPoint, range: f32) -> f32 {
        StraightLine.path_distance(a, b, range)
    }
}

impl MovePaths for Trees {
    fn calc_range(&self, a: MapPoint, b: MapPoint, range: f32, direct: bool) -> f32 {
        StraightLine.calc_range(a, b, range, direct)
    }

    fn path_to_point(&self, from: MapPoint, to: MapPoint, cost: f32, n: usize) -> Vec<MapPoint> {
        StraightLine.path_to_point(from, to, cost, n)
    }

    fn walkable_buffer(&self, p: MapPoint) -> bool {
        StraightLine.walkable_buffer(p)
    }

    fn find_obstacle(
        &self,
        p: MapPoint,
        d: [f32; 2],
        r: f32,
        clip: [f32; 4],
    ) -> Result<ObstacleHit, ObstacleRayError> {
        obstacle_ray(&self.0, MAP, [p.x, p.y], d, r, clip)
    }
}

/// A tree on the path: the mover sidesteps it like an agent (the
/// same code), and arrives.
#[test]
fn a_tree_is_sidestepped() {
    let trees = Trees::new(&[(500.0, 0.0, 30.0)]);
    let mut w = world(&[]);
    order(&mut w, FAR_EAST, 0, &trees);
    run(&mut w, 6000, &trees);
    let m = mover(&w);
    assert!(w.stats().sidesteps >= 1);
    assert_eq!((m.point.x, m.point.y), (FAR_EAST.x, FAR_EAST.y));
    assert_eq!(m.body.path_around_count, 0, "the finished detour reset it");
}

/// With the budget spent, a tree is not sidestepped and does not stop the
/// mover either: the obstacle event gives up and it walks on through.
///
/// Fails with a stop at the cap, as the agent event does: it stops.
#[test]
fn a_tree_past_the_budget_is_walked_through() {
    let trees = Trees::new(&[(500.0, 0.0, 30.0)]);
    let mut w = world(&[]);
    order(&mut w, FAR_EAST, 0, &trees);
    if let Some(a) = w.agents.get_mut(&MOVER) {
        a.sync.body.path_around_count = SIDESTEP_MAX;
    }
    run(&mut w, 6000, &trees);
    let m = mover(&w);
    assert_eq!((w.stats().sidesteps, w.stats().body_stops), (0, 0));
    assert_eq!((m.point.x, m.point.y), (FAR_EAST.x, FAR_EAST.y));
}

/// A destination inside a tree's circle stops a player at contact. An NPC
/// (flag 8) skips that stop; its sidestep is the sentinel (the destination
/// is within the tree's reach), so the obstacle event gives up
/// and the NPC walks on to its destination.
///
/// Fails if flag 8 is ignored: the NPC stops too.
#[test]
fn a_destination_inside_a_tree_stops_only_a_player() {
    let trees = Trees::new(&[(500.0, 0.0, 30.0)]);
    let inside = MapPoint::new(510.0, 0.0, 0);
    let mut w = world(&[]);
    order(&mut w, inside, 0, &trees);
    run(&mut w, 3000, &trees);
    assert_eq!(w.stats().body_stops, 1);
    let gap = distance(mover(&w).point, (500.0, 0.0));
    assert!(gap <= PLAY + 30.0 + 0.01, "at contact: {gap}");

    let mut w = World::new(Replica::Server);
    w.apply(WorldEvent::Connect {
        instance_ms: START_MS,
    })
    .expect("connect");
    w.apply(spawn(
        MOVER,
        (0.0, 0.0),
        PLAY,
        FLAG_SOLID | FLAG_NO_TARGET_STOP,
        LIVING,
    ))
    .expect("an NPC");
    order(&mut w, inside, 0, &trees);
    run(&mut w, 3000, &trees);
    assert_eq!((w.stats().body_stops, w.stats().sidesteps), (0, 0));
    let m = mover(&w);
    assert_eq!((m.point.x, m.point.y), (inside.x, inside.y), "walked on");
}

/// Trees and agents share one budget: with five sidesteps spent, a tree just
/// north of the path takes the sixth (the mover steps south, about 42), and an
/// agent standing under that detour leg is met with the budget gone — the mover
/// stops instead of sidestepping again.
///
/// Fails with a counter per kind: the agent is sidestepped too.
#[test]
fn trees_and_agents_share_the_sidestep_budget() {
    let trees = Trees::new(&[(500.0, 10.0, 30.0)]);
    let mut w = world(&[spawn(BLOCKER, (468.0, -90.0), PLAY, FLAG_SOLID, LIVING)]);
    order(&mut w, FAR_EAST, 0, &trees);
    if let Some(a) = w.agents.get_mut(&MOVER) {
        a.sync.body.path_around_count = SIDESTEP_MAX - 1;
    }
    run(&mut w, 3000, &trees);
    assert_eq!((w.stats().sidesteps, w.stats().body_stops), (1, 1));
    assert!(!mover(&w).is_moving());
}

/// The endless loop, on synthetic geometry: a `play` mover (12)
/// ordered behind two blockers — 12 at `(600, 55)`, 42 at `(600, −65)` —
/// whose reach circles (80, 110) overlap across the gap. Each sidestep leg
/// ends before the next contact, the resumption zeroes the counter, and the
/// next contact steps the other way: for 30 s it swings across the gap,
/// never stops, and the counter never passes 1.
///
/// Fails if the reset in `begin_segment(detour = false)` is dropped: the
/// seventh re-block stops it.
#[test]
fn two_overlapping_blockers_loop_the_mover_endlessly() {
    /// The loop's span, s, in 100-ms looks.
    const LOOKS: u32 = 300;
    const LOOK_MS: u32 = 100;
    /// Far more swings than the budget of 6.
    const MANY: u64 = 20;
    let mut w = world(&[
        spawn(BLOCKER, (600.0, 55.0), PLAY, FLAG_SOLID, LIVING),
        spawn(THIRD, (600.0, -65.0), NONC, FLAG_SOLID, LIVING),
    ]);
    order(&mut w, MapPoint::new(720.0, -10.0, 0), 0, &StraightLine);
    let mut most = 0;
    for _ in 0..LOOKS {
        run(&mut w, LOOK_MS, &StraightLine);
        most = most.max(mover(&w).body.path_around_count);
    }
    assert!(mover(&w).is_moving(), "still swinging");
    assert_eq!(w.stats().body_stops, 0);
    assert!(
        w.stats().sidesteps > MANY,
        "{} sidesteps",
        w.stats().sidesteps
    );
    assert!(most <= 1, "the counter reached {most}");
}
