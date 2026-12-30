//! The cross-map router on synthetic connections and a fake [`Meshes`]: walks are straight
//! lines, except across a map's wall (x = 0) where a map has one, on maps
//! without data, and on maps never loaded.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]
#![allow(
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    reason = "fixture coordinates and counts"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::connections::Npc;
use super::*;
use crate::milepath::query::tests::{pillar, pt};
use crate::milepath::service::{
    Answer, Envelope, PlannerConfig, PlannerCore, Request, Response, RouteGoal,
};

mod retail;

#[derive(Default)]
struct Fake {
    files: BTreeMap<u32, u32>,
    continents: BTreeMap<u32, u32>,
    walls: BTreeSet<u32>,
    no_data: BTreeSet<u32>,
    walks: u32,
}

impl Fake {
    /// Every map in `maps` loaded, each its own file.
    fn with(maps: &[u32]) -> Self {
        Self {
            files: maps.iter().map(|&m| (m, 1000 + m)).collect(),
            ..Self::default()
        }
    }
}

impl Meshes for Fake {
    fn file_id(&self, map: MapId) -> Option<u32> {
        self.files.get(&map.0).copied()
    }

    fn continent(&self, map: MapId) -> Option<u32> {
        self.continents.get(&map.0).copied()
    }

    fn walk(&mut self, map: MapId, from: MapPoint, to: MapPoint) -> Walk {
        self.walks += 1;
        if !self.files.contains_key(&map.0) {
            return Walk::Unavailable;
        }
        if self.no_data.contains(&map.0) {
            return Walk::NoData;
        }
        if self.walls.contains(&map.0) && (from.x < 0.0) != (to.x < 0.0) {
            return Walk::Unreachable;
        }
        let cost = ((to.x - from.x).powi(2) + (to.y - from.y).powi(2)).sqrt();
        Walk::Route(MileRoute {
            points: vec![from, to],
            cost,
        })
    }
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

fn link(a: Endpoint, b: Endpoint) -> Connection {
    Connection {
        from: a,
        to: b,
        campaign: 0,
        notes: String::new(),
        no_draw: false,
        one_way: false,
    }
}

/// Two-way rows as the loader leaves them (with their reverses).
fn conns(rows: Vec<Connection>) -> Connections {
    let back: Vec<Connection> = rows
        .iter()
        .filter(|r| !r.one_way)
        .map(|r| Connection {
            from: r.to.clone(),
            to: r.from.clone(),
            ..r.clone()
        })
        .collect();
    let mut all = rows;
    all.extend(back);
    Connections::from_rows(all)
}

fn query(src: u32, start: [f32; 2], dst: u32, goal: Option<[f32; 2]>) -> RouteQuery {
    RouteQuery {
        src: MapId(src),
        start: pt(start[0], start[1], 0),
        dst: MapId(dst),
        goal: goal.map(|g| pt(g[0], g[1], 0)),
    }
}

fn run(c: &Connections, m: &mut Fake, q: RouteQuery) -> Result<MapRoute, NoRoute> {
    find_route(c, m, &q, &mut RouteStats::default())
}

fn maps(r: &MapRoute) -> Vec<u32> {
    r.maps.iter().map(|m| m.0).collect()
}

// ---- assertion ---------------------------------------------------------------

/// Nahpui's shape: maps 216 and 265 share one file (0x265f9) but are walled
/// apart, joined by an authored portal; 265 leads on to 3. The route keeps
/// both map ids and crosses the authored portal; each leg is in its own map.
///
/// Fails when nodes are keyed by file, not map id (GWToolbox's old `resolve`):
/// map 265 vanishes from the sequence.
#[test]
fn shared_file_maps_keep_their_ids_and_their_portal() {
    let c = conns(vec![
        link(end(216, -1000.0, 0.0), end(265, 1000.0, 0.0)),
        link(end(265, 2000.0, 0.0), end(3, 0.0, 0.0)),
    ]);
    let mut m = Fake::with(&[216, 265, 3]);
    m.files.insert(265, 0x265f9);
    m.files.insert(216, 0x265f9);
    m.walls.extend([216, 265]);
    let r = run(
        &c,
        &mut m,
        query(216, [-2000.0, 0.0], 3, Some([100.0, 0.0])),
    )
    .unwrap();
    assert_eq!(maps(&r), vec![216, 265, 3]);
    let legs: Vec<(u32, Vec<[f32; 2]>)> = r
        .legs
        .iter()
        .map(|l| (l.map.0, l.points.iter().map(|p| [p.x, p.y]).collect()))
        .collect();
    assert_eq!(
        legs,
        vec![
            (216, vec![[-2000.0, 0.0], [-1000.0, 0.0]]),
            (265, vec![[1000.0, 0.0], [2000.0, 0.0]]),
            (3, vec![[0.0, 0.0], [100.0, 0.0]]),
        ]
    );
    assert_eq!(
        r.cost,
        1000.0 + CROSSING_COST + 1000.0 + CROSSING_COST + 100.0
    );
}

/// One way: taken forwards, never backwards.
///
/// Fails when one-way rows get a reverse edge: the backward route exists.
#[test]
fn a_one_way_connection_is_not_taken_backwards() {
    let mut row = link(end(1, 0.0, 0.0), end(2, 0.0, 0.0));
    row.one_way = true;
    let c = conns(vec![row]);
    let mut m = Fake::with(&[1, 2]);
    assert_eq!(
        maps(&run(&c, &mut m, query(1, [10.0, 0.0], 2, Some([10.0, 0.0]))).unwrap()),
        vec![1, 2]
    );
    assert_eq!(
        run(&c, &mut m, query(2, [10.0, 0.0], 1, Some([10.0, 0.0]))),
        Err(NoRoute::Disconnected)
    );
}

/// `Disabled` is never taken, even as the only link.
///
/// Fails when `Disabled` rows are kept (costed ×1e6): a route.
#[test]
fn a_disabled_connection_is_never_taken() {
    let mut row = link(end(1, 0.0, 0.0), end(2, 0.0, 0.0));
    row.to.kind = ConnectionType::Disabled;
    let c = conns(vec![row]);
    let mut m = Fake::with(&[1, 2]);
    assert_eq!(
        run(&c, &mut m, query(1, [10.0, 0.0], 2, Some([10.0, 0.0]))),
        Err(NoRoute::Disconnected)
    );
}

/// One crossing after a walk of `d`, or two after short walks (5,200):
/// the single crossing wins until the walk saved exceeds 2,500.
///
/// Fails with a zero crossing cost: two crossings win at `d` = 2,000.
#[test]
fn fewer_crossings_win_until_the_detour_saved_exceeds_their_cost() {
    let c_for = |d: f32| {
        conns(vec![
            link(end(1, d, 0.0), end(3, 0.0, 0.0)),
            link(end(1, 100.0, 0.0), end(2, 0.0, 0.0)),
            link(end(2, 100.0, 0.0), end(3, 0.0, 0.0)),
        ])
    };
    let mut m = Fake::with(&[1, 2, 3]);
    let q = query(1, [0.0, 0.0], 3, Some([0.0, 0.0]));
    assert_eq!(maps(&run(&c_for(2000.0), &mut m, q).unwrap()), vec![1, 3]);
    assert_eq!(
        maps(&run(&c_for(3000.0), &mut m, q).unwrap()),
        vec![1, 2, 3]
    );
}

/// A portal behind a wall: its straight estimate is short, its walk has no
/// route (×100), so the far portal wins.
///
/// Fails when the refinement is skipped (the first Dijkstra path taken): the
/// walled portal is chosen, its leg fails and both portals are blacklisted, so
/// there is no route.
#[test]
fn a_walled_off_portal_loses_after_the_refinement() {
    let c = conns(vec![
        link(end(1, 100.0, 0.0), end(2, 0.0, 0.0)),
        link(end(1, -3000.0, 0.0), end(2, 50.0, 0.0)),
    ]);
    let mut m = Fake::with(&[1, 2]);
    m.walls.insert(1);
    let r = run(&c, &mut m, query(1, [-100.0, 0.0], 2, Some([0.0, 0.0]))).unwrap();
    assert_eq!(r.legs[0].points.last().map(|p| p.x), Some(-3000.0));
    assert_eq!(maps(&r), vec![1, 2]);
}

/// A leg with no route on the chosen path (B is walled between its portals,
/// still cheaper than C's long walk even ×100): B's crossings are
/// blacklisted and the second attempt goes through C.
///
/// Fails when a failed leg is given up on (no retry): no route.
#[test]
fn a_failed_leg_blacklists_its_crossings_and_retries() {
    let c = conns(vec![
        link(end(1, 0.0, 0.0), end(2, -50.0, 0.0)),
        link(end(2, 50.0, 0.0), end(4, 0.0, 0.0)),
        link(end(1, 0.0, 10.0), end(3, 0.0, 0.0)),
        link(end(3, 20_000.0, 0.0), end(4, 0.0, 10.0)),
    ]);
    let mut m = Fake::with(&[1, 2, 3, 4]);
    m.walls.insert(2);
    let mut stats = RouteStats::default();
    let r = find_route(
        &c,
        &mut m,
        &query(1, [0.0, 0.0], 4, Some([0.0, 0.0])),
        &mut stats,
    )
    .unwrap();
    assert_eq!(maps(&r), vec![1, 3, 4]);
    assert_eq!(stats.attempts, 2);
}

/// A failed leg with no crossing beside it (a route inside one walled map)
/// has nothing to blacklist, so it is not tried again on the same graph.
///
/// Fails when it retries regardless: four attempts for the same failure.
#[test]
fn a_failed_leg_with_nothing_to_avoid_is_not_retried() {
    let c = conns(Vec::new());
    let mut m = Fake::with(&[1]);
    m.walls.insert(1);
    let mut stats = RouteStats::default();
    let r = find_route(
        &c,
        &mut m,
        &query(1, [-100.0, 0.0], 1, Some([100.0, 0.0])),
        &mut stats,
    );
    assert_eq!(r, Err(NoRoute::Retries));
    assert_eq!(stats.attempts, 1);
}

/// The legs reuse the walks `LazySP` made: a route of one intra edge walks it
/// once, not once more to build its leg.
///
/// Fails when every leg edge is walked again: two walks.
#[test]
fn the_legs_reuse_the_refinements_walks() {
    let c = conns(Vec::new());
    let mut m = Fake::with(&[1]);
    let r = run(&c, &mut m, query(1, [-100.0, 0.0], 1, Some([100.0, 0.0]))).unwrap();
    assert_eq!(maps(&r), vec![1]);
    assert_eq!(m.walks, 1);
}

/// A map without pathing data is crossed in a straight leg.
#[test]
fn a_map_without_data_is_a_straight_leg() {
    let c = conns(vec![
        link(end(1, 0.0, 0.0), end(2, -500.0, 0.0)),
        link(end(2, 500.0, 300.0), end(3, 0.0, 0.0)),
    ]);
    let mut m = Fake::with(&[1, 2, 3]);
    m.no_data.insert(2);
    let r = run(&c, &mut m, query(1, [10.0, 0.0], 3, Some([10.0, 0.0]))).unwrap();
    assert_eq!(maps(&r), vec![1, 2, 3]);
    let mid: Vec<[f32; 2]> = r.legs[1].points.iter().map(|p| [p.x, p.y]).collect();
    assert_eq!(mid, vec![[-500.0, 0.0], [500.0, 300.0]]);
}

/// A route through a map no load has named is unavailable.
///
/// Fails without the file-id check on the legs: a route.
#[test]
fn a_route_through_an_unvisited_map_is_unavailable() {
    let c = conns(vec![
        link(end(1, 0.0, 0.0), end(2, -500.0, 0.0)),
        link(end(2, 500.0, 0.0), end(3, 0.0, 0.0)),
    ]);
    let mut m = Fake::with(&[1, 3]);
    assert_eq!(
        run(&c, &mut m, query(1, [10.0, 0.0], 3, Some([10.0, 0.0]))),
        Err(NoRoute::Unavailable)
    );
}

/// Same continent: a shortcut through another continent's map is pruned.
///
/// Fails without the prune: the shortcut through map 9.
#[test]
fn a_same_continent_route_skips_other_continents() {
    let c = conns(vec![
        link(end(1, 0.0, 0.0), end(9, 0.0, 0.0)),
        link(end(9, 10.0, 0.0), end(2, 0.0, 0.0)),
        link(end(1, 5000.0, 0.0), end(2, 5000.0, 0.0)),
    ]);
    let mut m = Fake::with(&[1, 2, 9]);
    m.continents.extend([(1, 1), (2, 1), (9, 2)]);
    let r = run(&c, &mut m, query(1, [0.0, 0.0], 2, Some([0.0, 0.0]))).unwrap();
    assert_eq!(maps(&r), vec![1, 2]);
}

/// A goal map without a point: joined free on its mesh.
#[test]
fn a_route_to_a_map_needs_no_goal_point() {
    let c = conns(vec![link(end(1, 300.0, 0.0), end(2, 0.0, 0.0))]);
    let mut m = Fake::with(&[1, 2]);
    let r = run(&c, &mut m, query(1, [0.0, 0.0], 2, None)).unwrap();
    assert_eq!(maps(&r), vec![1, 2]);
    assert_eq!(r.cost, 300.0 + CROSSING_COST);
    assert_eq!(r.legs.len(), 2);
    assert!(r.legs.iter().all(|l| l.points.len() >= 2));
}

// ---- adversarial ---------------------------------------------------------------

/// A connection naming a map nobody knows (and map 0) changes nothing.
#[test]
fn an_unknown_map_in_the_connections_is_harmless() {
    let c = conns(vec![
        link(end(1, 300.0, 0.0), end(2, 0.0, 0.0)),
        link(end(1, 0.0, 0.0), end(999_999, 0.0, 0.0)),
        link(end(0, 0.0, 0.0), end(2, 0.0, 0.0)),
    ]);
    let mut m = Fake::with(&[1, 2]);
    let r = run(&c, &mut m, query(1, [0.0, 0.0], 2, Some([0.0, 0.0]))).unwrap();
    assert_eq!(maps(&r), vec![1, 2]);
}

/// A cycle of 600 one-way links: the route from 1 to 600 needs a walk on each
/// map, more refinements than the cap, so it stops at the cap.
///
/// Fails when the cap is lifted: the route resolves.
#[test]
fn a_cycle_of_six_hundred_links_stops_at_the_iteration_cap() {
    let rows: Vec<Connection> = (1..=600_u32)
        .map(|k| {
            let mut r = link(end(k, 1000.0, 0.0), end(k % 600 + 1, 0.0, 0.0));
            r.one_way = true;
            r
        })
        .collect();
    let c = conns(rows);
    let all: Vec<u32> = (1..=600).collect();
    let mut m = Fake::with(&all);
    let mut stats = RouteStats::default();
    let r = find_route(
        &c,
        &mut m,
        &query(1, [0.0, 0.0], 600, Some([1000.0, 0.0])),
        &mut stats,
    );
    assert_eq!(r, Err(NoRoute::IterCap));
    assert_eq!(m.walks, u32::try_from(MAX_LAZYSP_ITERS).unwrap());
}

// ---- the planner ---------------------------------------------------------------

/// Through the planner: two loaded maps (each a pillar, its own file), a
/// user's connections, a `Route`: two legs, each in its own map's
/// coordinates, the walks on the loaded graphs. Map 3 never loaded: no
/// route.
#[test]
fn the_planner_routes_over_its_loaded_maps() {
    let env = |req| Envelope {
        req,
        cancel: Arc::new(AtomicBool::new(false)),
    };
    let load = |map: u32| Request::MapLoaded {
        map_id: MapId(map),
        file_id: 500 + map,
        map: Arc::new(pillar()),
    };
    let c = conns(vec![
        link(end(1, 250.0, 250.0), end(2, 50.0, 50.0)),
        link(end(2, 250.0, 250.0), end(3, 0.0, 0.0)),
    ]);
    let mut core = PlannerCore::new(PlannerConfig::default());
    // One path per request: a path's requests are latest-wins.
    let route = |to: u32, seq| Request::Route {
        path: crate::milepath::PathId(to),
        seq,
        from: (MapId(1), pt(50.0, 50.0, 0)),
        to: RouteGoal {
            map: MapId(to),
            at: Some(pt(250.0, 50.0, 0)),
        },
    };
    let mut out: Vec<Response> = Vec::new();
    // Map 2 in its own drain: of two loads in one drain only the last builds.
    assert!(core.serve(vec![env(load(2))], &mut out));
    let batch = vec![
        load(1),
        Request::SetConnections {
            connections: Arc::new(c),
        },
        route(2, 1),
        route(3, 2),
    ];
    let batch: Vec<Envelope> = batch.into_iter().map(env).collect();
    assert!(core.serve(batch, &mut out));
    let Answer::Route(RouteOutcome::Found { legs, cost, .. }) = &out[0].answer else {
        panic!("no route: {:?}", out[0]);
    };
    assert_eq!(legs.iter().map(|l| l.map.0).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(legs[0].points.first(), Some(&pt(50.0, 50.0, 0)));
    assert_eq!(
        legs[0].points.last().map(|p| [p.x, p.y]),
        Some([250.0, 250.0])
    );
    assert_eq!(
        legs[1].points.first().map(|p| [p.x, p.y]),
        Some([50.0, 50.0])
    );
    assert_eq!(
        legs[1].points.last().map(|p| [p.x, p.y]),
        Some([250.0, 50.0])
    );
    assert!(*cost > CROSSING_COST);
    assert_eq!(out[1].answer, Answer::Route(RouteOutcome::NoRoute));
}

/// A map never loaded this session routes when GWToolbox's map table
/// names its file and the planner's source reads it; the leg carries the map's
/// rect for the world map. Without a source it stays unavailable. **Fails if**
/// the table is not seeded, the source is not read on a walk, or the leg's rect
/// is not filled.
#[test]
fn a_map_not_visited_routes_through_the_table_and_the_source() {
    use crate::milepath::service::{PathSource, default_map_files};
    // Map 3's file, as GWToolbox's `maps_constant_data.h` names it.
    let file3 = *default_map_files().get(&MapId(3)).expect("map 3 tabled");
    assert_eq!(file3, 213_190);
    assert!(
        !default_map_files().contains_key(&MapId(0)),
        "MapID::None left out"
    );
    let env = |req| Envelope {
        req,
        cancel: Arc::new(AtomicBool::new(false)),
    };
    let c = conns(vec![link(end(1, 250.0, 250.0), end(3, 50.0, 50.0))]);
    let route = || Request::Route {
        path: crate::milepath::PathId(3),
        seq: 1,
        from: (MapId(1), pt(50.0, 50.0, 0)),
        to: RouteGoal {
            map: MapId(3),
            at: Some(pt(250.0, 50.0, 0)),
        },
    };
    let rect = [0.0, 0.0, 300.0, 300.0];
    let run = |source: Option<PathSource>| {
        let mut core = PlannerCore::new(PlannerConfig::default()).with_source(source);
        let mut out: Vec<Response> = Vec::new();
        let batch = vec![
            Request::MapLoaded {
                map_id: MapId(1),
                file_id: 501,
                map: Arc::new(pillar()),
            },
            Request::SetConnections {
                connections: Arc::new(c.clone()),
            },
            route(),
        ];
        assert!(core.serve(batch.into_iter().map(env).collect(), &mut out));
        out.remove(0).answer
    };
    assert_eq!(run(None), Answer::Route(RouteOutcome::NoRoute));
    let source = PathSource(Arc::new(move |file| {
        (file == file3).then(|| (pillar(), rect))
    }));
    let Answer::Route(RouteOutcome::Found { legs, .. }) = run(Some(source)) else {
        panic!("no route through the unvisited map");
    };
    assert_eq!(legs.iter().map(|l| l.map.0).collect::<Vec<_>>(), vec![1, 3]);
    assert_eq!(
        legs[1].rect,
        Some(rect),
        "the read map's rect rides on its leg"
    );
}

/// A map whose navmesh will not read is read once a session, not on every
/// walk of every route through it; and a route whose request was cancelled
/// (a newer map, a shutdown) starts no build. **Fails if** the failure is not
/// remembered, or the cancel flag does not reach the walks.
#[test]
fn an_unreadable_map_is_read_once_and_a_cancelled_route_builds_nothing() {
    use crate::milepath::service::PathSource;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let file3 = *crate::milepath::service::default_map_files()
        .get(&MapId(3))
        .expect("map 3 tabled");
    let c = conns(vec![link(end(1, 250.0, 250.0), end(3, 50.0, 50.0))]);
    let route = |seq| Request::Route {
        path: crate::milepath::PathId(3),
        seq,
        from: (MapId(1), pt(50.0, 50.0, 0)),
        to: RouteGoal {
            map: MapId(3),
            at: Some(pt(250.0, 50.0, 0)),
        },
    };
    let serve = |source: PathSource, cancelled: bool, routes: u64| {
        let mut core = PlannerCore::new(PlannerConfig::default()).with_source(Some(source));
        let env = |req| Envelope {
            req,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let batch = vec![
            env(Request::MapLoaded {
                map_id: MapId(1),
                file_id: 501,
                map: Arc::new(pillar()),
            }),
            env(Request::SetConnections {
                connections: Arc::new(c.clone()),
            }),
        ];
        let mut out: Vec<Response> = Vec::new();
        assert!(core.serve(batch, &mut out));
        for seq in 0..routes {
            let request = Envelope {
                req: route(seq),
                cancel: Arc::new(AtomicBool::new(cancelled)),
            };
            assert!(core.serve(vec![request], &mut out));
        }
        out
    };
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&reads);
    let unreadable = PathSource(Arc::new(move |file| {
        if file == file3 {
            counted.fetch_add(1, Ordering::Relaxed);
        }
        None
    }));
    let _ = serve(unreadable, false, 2);
    assert_eq!(reads.load(Ordering::Relaxed), 1, "read once");

    let built = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&built);
    let readable = PathSource(Arc::new(move |file| {
        (file == file3).then(|| {
            counted.fetch_add(1, Ordering::Relaxed);
            (pillar(), [0.0, 0.0, 300.0, 300.0])
        })
    }));
    let out = serve(readable, true, 1);
    assert_eq!(
        built.load(Ordering::Relaxed),
        0,
        "nothing read for a cancelled route"
    );
    assert!(!matches!(
        out.last().map(|r| &r.answer),
        Some(Answer::Route(RouteOutcome::Found { .. }))
    ));
}

/// Over the map-file table: a goal with no point on the marker's map (a
/// positionless custom-marker goal) joins that map with free edges, so its leg
/// is the arrival portal twice: nothing to draw. The leg still carries the
/// map's rect, which places the marker there
/// (`maps::marker::CustomMarker::goal`); routed to that point, the last leg
/// walks from the portal to it. **Fails if** the positionless leg grows a
/// length, the rect is missing from it, or the placed goal's leg does not end
/// at the goal.
#[test]
fn the_last_maps_leg_needs_the_goals_point() {
    use crate::milepath::service::{PathSource, default_map_files};
    let file3 = *default_map_files().get(&MapId(3)).expect("map 3 tabled");
    let env = |req| Envelope {
        req,
        cancel: Arc::new(AtomicBool::new(false)),
    };
    let c = conns(vec![link(end(1, 250.0, 250.0), end(3, 50.0, 50.0))]);
    let rect = [0.0, 0.0, 300.0, 300.0];
    let run = |at: Option<MapPoint>| {
        let source = PathSource(Arc::new(move |file| {
            (file == file3).then(|| (pillar(), rect))
        }));
        let mut core = PlannerCore::new(PlannerConfig::default()).with_source(Some(source));
        let mut out: Vec<Response> = Vec::new();
        let batch = vec![
            Request::MapLoaded {
                map_id: MapId(1),
                file_id: 501,
                map: Arc::new(pillar()),
            },
            Request::SetConnections {
                connections: Arc::new(c.clone()),
            },
            Request::Route {
                path: crate::milepath::PathId(3),
                seq: 1,
                from: (MapId(1), pt(50.0, 50.0, 0)),
                to: RouteGoal { map: MapId(3), at },
            },
        ];
        assert!(core.serve(batch.into_iter().map(env).collect(), &mut out));
        let Answer::Route(RouteOutcome::Found { legs, .. }) = out.remove(0).answer else {
            panic!("no route");
        };
        legs
    };
    let positionless = run(None);
    let last = positionless.last().expect("a last leg");
    assert_eq!(last.map, MapId(3));
    assert_eq!(last.rect, Some(rect), "the rect that places the marker");
    let ends = last.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
    assert!(
        ends.windows(2).all(|w| w[0] == w[1]),
        "a positionless goal leaves the last map's leg without a length: {ends:?}"
    );
    let placed = run(Some(pt(250.0, 50.0, 0)));
    let last = placed.last().expect("a last leg");
    assert_eq!(last.map, MapId(3));
    assert_eq!(last.points.first().map(|p| [p.x, p.y]), Some([50.0, 50.0]));
    assert_eq!(last.points.last().map(|p| [p.x, p.y]), Some([250.0, 50.0]));
}
