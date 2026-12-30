//! Goals on an island of the navmesh, through [`PlannerCore`]: a main area (x 0..300) and an
//! island right of it without a link.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::many_single_char_names,
    reason = "fixtures"
)]

use std::sync::Arc;

use super::*;
use crate::milepath::query::Scratch;
use crate::milepath::query::tests::{
    add_portal, blocked, bridge_through, graph, pillar, pt, route as found,
};
use crate::milepath::route::connections::Npc;
use crate::milepath::route::{Connection, Connections, Endpoint, NoRoute, RouteQuery};
use crate::milepath::service::{
    Answer, Envelope, PathSource, PlannerConfig, PlannerMeshes, Request, Response,
};
use crate::testing::{map, plane, rect};

mod retail;

const PATH: PathId = PathId(7);
const ISLAND: MapPoint = MapPoint::new(450.0, 50.0, 0);

/// The main area, and an island `gap` units right of it.
fn island_map(gap: f32) -> PathMap {
    map(vec![plane(
        &[
            rect(0.0, 300.0, 0.0, 100.0),
            rect(0.0, 100.0, 100.0, 200.0),
            rect(300.0 + gap, 400.0 + gap, 0.0, 100.0),
        ],
        &[],
    )])
}

fn end(map: u32, x: f32, y: f32) -> Endpoint {
    Endpoint {
        map: MapId(map),
        pos: [x, y],
        world: [0.0, 0.0],
        kind: ConnectionType::Portal,
        npc: Npc::default(),
    }
}

fn link(from: Endpoint, to: Endpoint) -> Connection {
    Connection {
        from,
        to,
        campaign: 0,
        notes: String::new(),
        no_draw: false,
        one_way: false,
    }
}

struct Rig {
    core: PlannerCore,
    seq: u64,
}

impl Rig {
    /// Map 1 current, map 2 loaded before it, `rows` the connections, no reader.
    fn new(one: &PathMap, two: &PathMap, rows: Vec<Connection>) -> Self {
        let mut r = Self {
            core: PlannerCore::new(PlannerConfig::default()),
            seq: 0,
        };
        for (id, m) in [(2, two), (1, one)] {
            r.send(Request::MapLoaded {
                map_id: MapId(id),
                file_id: 500 + id,
                map: Arc::new(m.clone()),
            });
        }
        r.send(Request::SetConnections {
            connections: Arc::new(Connections::from_rows(rows)),
        });
        r
    }

    fn send(&mut self, req: Request) -> Option<Answer> {
        let mut out: Vec<Response> = Vec::new();
        let cancel = Arc::new(AtomicBool::new(false));
        assert!(self.core.serve(vec![Envelope { req, cancel }], &mut out));
        out.pop().map(|r| r.answer)
    }

    fn goal(&mut self, goal: MapPoint) {
        self.send(Request::SetGoal {
            path: PATH,
            goal: Some(goal),
        });
    }

    fn block(&mut self, planes: &[u32]) {
        self.send(Request::Blocked {
            version: 1,
            planes: blocked(planes),
        });
    }

    fn replan(&mut self, from: MapPoint) -> MileOutcome {
        self.seq += 1;
        let seq = self.seq;
        match self.send(Request::Replan {
            path: PATH,
            seq,
            from,
        }) {
            Some(Answer::Path(o)) => o,
            other => panic!("not a path: {other:?}"),
        }
    }

    fn route(&mut self, from: MapPoint, map: u32, at: MapPoint) -> RouteOutcome {
        self.seq += 1;
        let seq = self.seq;
        match self.send(Request::Route {
            path: PATH,
            seq,
            from: (MapId(1), from),
            to: RouteGoal {
                map: MapId(map),
                at: Some(at),
            },
        }) {
            Some(Answer::Route(o)) => o,
            other => panic!("not a route: {other:?}"),
        }
    }

    fn floods(&self) -> u64 {
        self.core.stats().floods
    }
}

/// A route's maps, its last point, and where the goal was moved.
fn ends(o: &RouteOutcome) -> (Vec<u32>, [f32; 2], Option<[f32; 2]>) {
    let RouteOutcome::Found { legs, moved, .. } = o else {
        panic!("no route: {o:?}");
    };
    let last = legs.last().unwrap().points.last().unwrap();
    (
        legs.iter().map(|l| l.map.0).collect(),
        [last.x, last.y],
        moved.map(|p| [p.x, p.y]),
    )
}

fn last(o: &MileOutcome) -> [f32; 2] {
    let p = found(o).points.last().unwrap();
    [p.x, p.y]
}

/// (a) The goal on an island of this map: the path ends at the closest point of the main area
/// (its edge at x 300, 5 units in).
/// (f) Walking on, the re-plans go there with one flood and one route in all.
///
/// Fails without the fix: no route.
#[test]
fn a_goal_on_an_island_moves_to_the_closest_reachable_point() {
    let mut r = Rig::new(&island_map(100.0), &pillar(), Vec::new());
    r.goal(ISLAND);
    let start = pt(50.0, 150.0, 0);
    assert_eq!(r.replan(start), MileOutcome::Unreachable);
    let answer = r.route(start, 1, ISLAND);
    assert_eq!(ends(&answer), (vec![1], [295.0, 50.0], Some([295.0, 50.0])));
    for x in [55.0, 60.0, 90.0, 150.0, 295.0] {
        assert_eq!(last(&r.replan(pt(x, 50.0, 0))), [295.0, 50.0]);
    }
    assert_eq!((r.floods(), r.core.stats().routes), (1, 1));
}

/// The player gets onto the goal's island (a teleporter): the goal itself again, and the moved
/// one back on the main area. A new goal forgets the moved one.
///
/// Fails when the moved goal is kept whatever ground the player stands on.
#[test]
fn other_ground_under_the_player_asks_for_the_goal_itself() {
    let mut r = Rig::new(&island_map(100.0), &pillar(), Vec::new());
    r.goal(ISLAND);
    let start = pt(50.0, 150.0, 0);
    let _ = r.route(start, 1, ISLAND);
    assert_eq!(last(&r.replan(pt(410.0, 50.0, 0))), [450.0, 50.0]);
    assert_eq!(last(&r.replan(start)), [295.0, 50.0]);
    r.goal(pt(200.0, 50.0, 0));
    assert_eq!(last(&r.replan(start)), [200.0, 50.0]);
}

/// (b) The goal on another map's island: the route ends at the closest point the map's arrival
/// points reach. A disabled connection to the island and a one-way one out of it are no arrivals.
///
/// Fails without the fix (no route), or when either connection counts as an arrival.
#[test]
fn a_goal_on_another_maps_island_moves_to_what_its_arrivals_reach() {
    let mut disabled = link(end(1, 50.0, 50.0), end(2, 420.0, 50.0));
    disabled.to.kind = ConnectionType::Disabled;
    let mut out = link(end(2, 480.0, 50.0), end(1, 60.0, 50.0));
    out.one_way = true;
    let rows = vec![
        link(end(1, 250.0, 250.0), end(2, 50.0, 150.0)),
        disabled,
        out,
    ];
    let mut r = Rig::new(&pillar(), &island_map(100.0), rows);
    let want = (vec![1, 2], [295.0, 50.0], Some([295.0, 50.0]));
    for x in [50.0, 60.0, 90.0] {
        assert_eq!(ends(&r.route(pt(x, 50.0, 0), 2, ISLAND)), want);
    }
    assert_eq!(r.floods(), 1);
}

/// Arrivals on separate ground: the closest one the player can get to is taken.
#[test]
fn an_arrival_without_a_route_gives_way_to_the_next() {
    let rows = vec![
        link(end(1, 250.0, 250.0), end(2, 50.0, 150.0)),
        // Map 3 is not there, so nobody comes through here.
        link(end(3, 0.0, 0.0), end(2, 420.0, 50.0)),
    ];
    let cells = [
        rect(0.0, 300.0, 0.0, 100.0),
        rect(0.0, 100.0, 100.0, 200.0),
        rect(400.0, 500.0, 0.0, 100.0),
        rect(600.0, 700.0, 0.0, 100.0),
    ];
    let two = map(vec![plane(&cells, &[])]);
    let mut r = Rig::new(&pillar(), &two, rows);
    let answer = r.route(pt(50.0, 50.0, 0), 2, pt(650.0, 50.0, 0));
    assert_eq!(ends(&answer).1, [295.0, 50.0]);
}

/// (c) A goal on the main area: the path and the route are what the searches alone give.
#[test]
fn a_reachable_goal_is_untouched() {
    let rows = vec![link(end(1, 250.0, 50.0), end(2, 50.0, 50.0))];
    let (one, two) = (island_map(100.0), pillar());
    let mut r = Rig::new(&one, &two, rows.clone());
    let (a, b) = (pt(50.0, 150.0, 0), pt(280.0, 90.0, 0));
    let none = BlockedPlanes::default();
    r.goal(b);
    let want = find(&graph(&one), &one, &none, a, b, &mut Scratch::new());
    assert_eq!(r.replan(a), want);
    for (map, at) in [(1, b), (2, pt(250.0, 250.0, 0))] {
        let q = RouteQuery {
            src: MapId(1),
            start: a,
            dst: MapId(map),
            goal: Some(at),
        };
        let got = r.route(a, map, at);
        let mut meshes = PlannerMeshes {
            core: &mut r.core,
            cancel: &AtomicBool::new(false),
        };
        let conns = Connections::from_rows(rows.clone());
        let mut stats = crate::milepath::route::RouteStats::default();
        let plain: Result<_, NoRoute> =
            crate::milepath::route::find_route(&conns, &mut meshes, &q, &mut stats);
        assert_eq!(got, plain.into());
        assert_eq!(ends(&got).2, None);
    }
    assert_eq!(r.floods(), 0);
}

/// (d) Only a closed gate is in the way: the goal stays, with no route and one flood, and the
/// path is back when the gate opens.
///
/// Fails when the failed search alone decides: a path to the gate.
#[test]
fn a_goal_behind_a_closed_gate_is_not_moved() {
    let mut r = Rig::new(&bridge_through(), &pillar(), Vec::new());
    let (a, b) = (pt(50.0, 50.0, 0), pt(250.0, 50.0, 0));
    r.block(&[1]);
    r.goal(b);
    assert_eq!(r.replan(a), MileOutcome::Unreachable);
    for x in [50.0, 60.0] {
        assert_eq!(r.route(pt(x, 50.0, 0), 1, b), RouteOutcome::NoRoute);
    }
    assert_eq!(r.floods(), 1);
    r.block(&[]);
    assert_eq!(last(&r.replan(a)), [250.0, 50.0]);
}

/// A gate change asks for the goal itself again, without another flood.
#[test]
fn a_gate_change_keeps_the_flood() {
    let mut r = Rig::new(&island_map(100.0), &pillar(), Vec::new());
    r.goal(ISLAND);
    let start = pt(50.0, 150.0, 0);
    let _ = r.route(start, 1, ISLAND);
    r.block(&[5]);
    assert_eq!(r.replan(start), MileOutcome::Unreachable);
    assert_eq!(ends(&r.route(start, 1, ISLAND)).1, [295.0, 50.0]);
    assert_eq!(last(&r.replan(start)), [295.0, 50.0]);
    assert_eq!(r.floods(), 1);
}

/// (e) A pocket entered from another map only: the real route out and back, however near the
/// pocket is, and again on every re-plan without another flood.
///
/// Fails for the near pocket without the second search: the walled direct walk wins the first
/// one (its cost only grows a hundredfold) and the goal is moved.
#[test]
fn a_pocket_entered_from_another_map_gets_its_real_route() {
    for (gap, floods) in [(100.0, 0), (10.0, 1)] {
        let rows = vec![
            link(end(1, 250.0, 50.0), end(2, 50.0, 50.0)),
            link(end(2, 250.0, 250.0), end(1, 390.0 + gap, 50.0)),
        ];
        let mut r = Rig::new(&island_map(gap), &pillar(), rows);
        let goal = pt(305.0 + gap, 50.0, 0);
        r.goal(goal);
        for x in [295.0, 290.0] {
            let start = pt(x, 50.0, 0);
            assert_eq!(r.replan(start), MileOutcome::Unreachable);
            let answer = r.route(start, 1, goal);
            assert_eq!(ends(&answer), (vec![1, 2, 1], [305.0 + gap, 50.0], None));
        }
        assert_eq!(r.floods(), floods, "gap {gap}");
    }
}

/// [`bridge_through`] with a closed pocket (x 110..190) under the bridge, on plane 0.
fn bridge_over_a_pocket() -> PathMap {
    let mut p0 = plane(
        &[
            rect(0.0, 100.0, 0.0, 100.0),
            rect(200.0, 300.0, 0.0, 100.0),
            rect(110.0, 190.0, 20.0, 80.0),
        ],
        &[],
    );
    add_portal(&mut p0, 0, true, &[0], 1, 7);
    add_portal(&mut p0, 1, false, &[1], 1, 8);
    let mut p1 = plane(&[rect(100.0, 200.0, 0.0, 100.0)], &[]);
    add_portal(&mut p1, 0, false, &[0], 0, 7);
    add_portal(&mut p1, 0, true, &[0], 0, 8);
    map(vec![p0, p1])
}

/// On a bridge over a closed pocket the path starts on the bridge: on this map, and on the way to
/// another. In the pocket itself (plane 0) the goal is moved to the pocket's edge.
///
/// Fails when the player's plane is dropped anywhere on the way: the start is in the pocket.
#[test]
fn a_player_on_a_bridge_over_a_pocket_starts_on_the_bridge() {
    let rows = vec![link(end(1, 250.0, 50.0), end(2, 50.0, 50.0))];
    let mut r = Rig::new(&bridge_over_a_pocket(), &pillar(), rows);
    let (bridge, below) = (pt(150.0, 50.0, 1), pt(150.0, 50.0, 0));
    let goal = pt(280.0, 50.0, 0);
    r.goal(goal);
    assert_eq!(last(&r.replan(bridge)), [280.0, 50.0]);
    let away = pt(250.0, 250.0, 0);
    let (maps, at, moved) = ends(&r.route(bridge, 2, away));
    assert_eq!((maps, at, moved), (vec![1, 2], [250.0, 250.0], None));
    assert_eq!(r.floods(), 0);
    assert_eq!(r.replan(below), MileOutcome::Unreachable);
    assert_eq!(ends(&r.route(below, 1, goal)).2, Some([185.0, 50.0]));
    // Back on the bridge: the goal itself.
    assert_eq!(last(&r.replan(bridge)), [280.0, 50.0]);
}

/// A portal at the player's feet on the bridge is crossed at once, not looked for in the pocket.
#[test]
fn a_portal_at_the_players_feet_is_on_the_players_plane() {
    let rows = vec![
        link(end(1, 150.0, 50.0), end(3, 0.0, 0.0)),
        link(end(1, 250.0, 50.0), end(2, 50.0, 50.0)),
    ];
    let mut r = Rig::new(&bridge_over_a_pocket(), &pillar(), rows);
    let answer = r.route(pt(150.0, 50.0, 1), 2, pt(250.0, 250.0, 0));
    assert_eq!(ends(&answer).0, vec![1, 2]);
}

/// The goal is in the closed pocket under the bridge: the path ends on the bridge right above it,
/// here and from another map.
///
/// Fails when only the first plane counts: the path ends beside the pocket or on its edge.
#[test]
fn a_goal_in_a_pocket_under_a_bridge_ends_on_the_bridge_above() {
    let marker = pt(150.0, 50.0, 0);
    let mut r = Rig::new(&bridge_over_a_pocket(), &pillar(), Vec::new());
    r.goal(marker);
    let start = pt(50.0, 50.0, 0);
    assert_eq!(r.replan(start), MileOutcome::Unreachable);
    assert_eq!(ends(&r.route(start, 1, marker)).1, [150.0, 50.0]);
    let end_of = |o: &MileOutcome| *found(o).points.last().unwrap();
    assert_eq!(end_of(&r.replan(pt(60.0, 50.0, 0))), pt(150.0, 50.0, 1));
    assert_eq!(r.floods(), 1);
    let rows = vec![link(end(1, 250.0, 250.0), end(2, 50.0, 50.0))];
    let mut r = Rig::new(&pillar(), &bridge_over_a_pocket(), rows);
    let (maps, at, _) = ends(&r.route(start, 2, marker));
    assert_eq!((maps, at), (vec![1, 2], [150.0, 50.0]));
}

/// (g) The closest point is a corner of the mesh: the path ends beside it, 5 units in. (On some
/// retail corners the search finds no path to the corner itself, as the retail test shows.)
///
/// Fails when the point stays on the corner.
#[test]
fn a_corner_as_the_closest_point_gets_a_path_beside_it() {
    let m = map(vec![plane(
        &[
            rect(-200.0, 0.0, -100.0, 0.0),
            (-200.0, 0.0, 0.0, -200.0, 400.0, 60.0),
            (-200.0, 400.0, 60.0, -200.0, 300.0, 80.0),
            rect(600.0, 700.0, 60.0, 80.0),
        ],
        &[],
    )]);
    let mut r = Rig::new(&m, &pillar(), Vec::new());
    let (start, goal) = (pt(-50.0, -90.0, 0), pt(650.0, 60.0, 0));
    r.goal(goal);
    let (maps, at, _) = ends(&r.route(start, 1, goal));
    assert_eq!(maps, vec![1]);
    let off = (at[0] - 400.0).hypot(at[1] - 60.0);
    assert!((4.9..5.1).contains(&off), "{at:?}");
    assert_eq!(last(&r.replan(start)), at);
}
