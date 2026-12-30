//! The one-shot query on synthetic maps. Each rule's test names the change that makes it
//! fail. Maps come from `pathing`'s builder (one copy); the cross-plane portals the
//! builder does not make are added here.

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
    reason = "fixture coordinates, costs computed the way the query computes them"
)]

use std::sync::atomic::AtomicBool;

use eden_assets::map::{Plane, Portal};

use super::*;
use crate::milepath::BuildLimits;
use crate::testing::{map, plane, rect};

mod retail;

pub(in crate::milepath) fn graph(m: &PathMap) -> MileGraph {
    MileGraph::build(m, BuildLimits::default(), &AtomicBool::new(false)).unwrap()
}

pub(in crate::milepath) fn blocked(planes: &[u32]) -> BlockedPlanes {
    BlockedPlanes(planes.iter().copied().collect())
}

fn query(m: &PathMap, from: MapPoint, to: MapPoint, planes: &[u32]) -> MileOutcome {
    let g = graph(m);
    find(&g, m, &blocked(planes), from, to, &mut Scratch::new())
}

pub(in crate::milepath) fn route(o: &MileOutcome) -> &MileRoute {
    match o {
        MileOutcome::Found(r) => r,
        other => panic!("no route: {other:?}"),
    }
}

pub(in crate::milepath) fn pt(x: f32, y: f32, plane: u32) -> MapPoint {
    MapPoint::new(x, y, plane)
}

/// Adds a portal on `cell`'s left (or right) edge whose run is `run` in
/// `neighbour_plane`.
pub(in crate::milepath) fn add_portal(
    p: &mut Plane,
    cell: usize,
    right: bool,
    run: &[u32],
    neighbour_plane: u16,
    shared_id: u16,
) {
    let index = u16::try_from(p.portals.len()).unwrap();
    p.portals.push(Portal {
        trapezoid_start: u16::try_from(p.portal_trapezoids.len()).unwrap(),
        trapezoid_count: u16::try_from(run.len()).unwrap(),
        neighbour_plane,
        shared_id,
        flags: 0,
    });
    p.portal_trapezoids.extend_from_slice(run);
    p.trapezoids[cell].portals[usize::from(right)] = index;
}

/// Narrow, wide, narrow: the middle cell's four corners are viable.
pub(in crate::milepath) fn convex_room() -> PathMap {
    map(vec![plane(
        &[
            rect(0.0, 100.0, 0.0, 100.0),
            rect(-100.0, 200.0, 100.0, 200.0),
            rect(0.0, 100.0, 200.0, 300.0),
        ],
        &[],
    )])
}

/// A ring of four cells round a square hole x 100..200, y 100..200.
pub(in crate::milepath) fn pillar() -> PathMap {
    map(vec![plane(
        &[
            rect(0.0, 300.0, 0.0, 100.0),
            rect(0.0, 100.0, 100.0, 200.0),
            rect(200.0, 300.0, 100.0, 200.0),
            rect(0.0, 300.0, 200.0, 300.0),
        ],
        &[],
    )])
}

/// Plane 0: A x 0..100 y 0..100. Plane 1: the bridge, B1 x 100..200 beside
/// A through a cross-plane portal, and B2 on top of B1 (y 100..200).
pub(in crate::milepath) fn bridge_chain() -> PathMap {
    let mut p0 = plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[]);
    add_portal(&mut p0, 0, true, &[0], 1, 7);
    let mut p1 = plane(
        &[
            rect(100.0, 200.0, 0.0, 100.0),
            rect(100.0, 200.0, 100.0, 200.0),
        ],
        &[],
    );
    add_portal(&mut p1, 0, false, &[0], 0, 7);
    map(vec![p0, p1])
}

/// Plane 0: A x 0..100 and C x 200..300 (y 0..100); plane 1: the bridge B
/// x 100..200 between them, through cross-plane portals at x 100 and x 200.
/// A run lists its own plane's cells.
pub(in crate::milepath) fn bridge_through() -> PathMap {
    let mut p0 = plane(
        &[rect(0.0, 100.0, 0.0, 100.0), rect(200.0, 300.0, 0.0, 100.0)],
        &[],
    );
    add_portal(&mut p0, 0, true, &[0], 1, 7);
    add_portal(&mut p0, 1, false, &[1], 1, 8);
    let mut p1 = plane(&[rect(100.0, 200.0, 0.0, 100.0)], &[]);
    add_portal(&mut p1, 0, false, &[0], 0, 7);
    add_portal(&mut p1, 0, true, &[0], 0, 8);
    map(vec![p0, p1])
}

/// Plane 0: an L (A1 x 0..100 y 0..100 under A2 x 0..300 y 100..200), its
/// reflex corner at (100, 100). Plane 1: B x -100..0 beside A1 through a
/// portal, and C x 100..200 y 100..150, a deck whose bottom-left corner is
/// the L's corner (no link).
pub(in crate::milepath) fn ramp() -> PathMap {
    let mut p0 = plane(
        &[rect(0.0, 100.0, 0.0, 100.0), rect(0.0, 300.0, 100.0, 200.0)],
        &[],
    );
    add_portal(&mut p0, 0, false, &[0], 1, 7);
    let mut p1 = plane(
        &[
            rect(-100.0, 0.0, 0.0, 100.0),
            rect(100.0, 200.0, 100.0, 150.0),
        ],
        &[],
    );
    add_portal(&mut p1, 0, true, &[0], 0, 7);
    map(vec![p0, p1])
}

/// `wide_rows` wide rows x 0..1000, each between two narrow rows that
/// alternate x 0..100 and x 900..1000: every wide row costs a route two
/// corners, its bottom one and its top one.
pub(in crate::milepath) fn zigzag(wide_rows: u16) -> PathMap {
    let mut cells = Vec::new();
    for i in 0..=wide_rows * 2 {
        let y = f32::from(i) * 100.0;
        let cell = if !i.is_multiple_of(2) {
            rect(0.0, 1000.0, y, y + 100.0)
        } else if i.is_multiple_of(4) {
            rect(0.0, 100.0, y, y + 100.0)
        } else {
            rect(900.0, 1000.0, y, y + 100.0)
        };
        cells.push(cell);
    }
    map(vec![plane(&cells, &[])])
}

/// The zigzag's start (row 0) and goal (its last narrow row).
pub(in crate::milepath) fn zigzag_ends(wide_rows: u16) -> (MapPoint, MapPoint) {
    let top = f32::from(wide_rows * 2) * 100.0 + 50.0;
    let x = if wide_rows.is_multiple_of(2) {
        50.0
    } else {
        950.0
    };
    (pt(50.0, 50.0, 0), pt(x, top, 0))
}

// ---- assertion ---------------------------------------------------------------

/// Same cell: `[start, goal]` at the straight distance, even on a map with
/// no portal at all (GWToolbox returns nothing here, because the goal sees no
/// corner).
///
/// Fails when `goal_edges.is_empty` is tested before line of sight (GWToolbox's
/// order): `Unreachable`.
#[test]
fn a_same_cell_query_is_the_straight_line() {
    let m = map(vec![plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[])]);
    let o = query(&m, pt(10.0, 10.0, 0), pt(40.0, 50.0, 0), &[]);
    let r = route(&o);
    assert_eq!(r.points, vec![pt(10.0, 10.0, 0), pt(40.0, 50.0, 0)]);
    assert_eq!(r.cost, 50.0);
}

/// Across a room: the start sees the goal through two portals, so the route
/// is the straight line, not a corner of the wide cell.
///
/// Fails when the goal test on the far side of a portal (the `extra_pos` funnel
/// test) is dropped: the route bends at a corner.
#[test]
fn line_of_sight_through_portals_is_one_segment() {
    let r = query(&convex_room(), pt(50.0, 50.0, 0), pt(50.0, 250.0, 0), &[]);
    let r = route(&r);
    assert_eq!(r.points, vec![pt(50.0, 50.0, 0), pt(50.0, 250.0, 0)]);
    assert_eq!(r.cost, 200.0);
}

/// Round a pillar: one corner, the cost the two segments' lengths.
#[test]
fn a_route_bends_round_a_pillar() {
    let r = query(&pillar(), pt(150.0, 50.0, 0), pt(50.0, 250.0, 0), &[]);
    let r = route(&r);
    assert_eq!(
        r.points,
        vec![pt(150.0, 50.0, 0), pt(100.0, 100.0, 0), pt(50.0, 250.0, 0)]
    );
    assert_eq!(r.cost, 5_000.0_f32.sqrt() + 25_000.0_f32.sqrt());
}

/// A bridge plane: open, the straight line onto it; blocked, no route (the
/// goal is on the bridge, past a portal of plane 1).
///
/// Fails when the DFS's `blocked` flag is never set: the straight line comes
/// back with plane 1 blocked.
#[test]
fn a_blocked_plane_closes_the_bridge() {
    let m = bridge_chain();
    let (a, b) = (pt(50.0, 50.0, 0), pt(150.0, 120.0, 1));
    let open = query(&m, a, b, &[]);
    assert_eq!(route(&open).points, vec![a, b]);
    assert_eq!(route(&open).cost, 14_900.0_f32.sqrt());
    assert_eq!(query(&m, a, b, &[1]), MileOutcome::Unreachable);
    // A blocked plane the route never uses changes nothing.
    assert_eq!(query(&m, a, b, &[5]), open);
}

/// Through a bridge, plane 0 on both sides: both ends see the bridge's
/// corners unblocked, only the graph edges across the bridge carry `{1}`.
/// Blocked, A* must refuse them.
///
/// Fails when the graph edges' set test is skipped: a route over the corners.
#[test]
fn a_blocked_plane_closes_the_graph_edges_across_it() {
    let m = bridge_through();
    let (a, b) = (pt(50.0, 50.0, 0), pt(250.0, 50.0, 0));
    assert_eq!(route(&query(&m, a, b, &[])).cost, 200.0);
    let g = graph(&m);
    let mut s = Scratch::new();
    assert_eq!(
        find(&g, &m, &blocked(&[1]), a, b, &mut s),
        MileOutcome::Unreachable
    );
    assert!(s.stats().start_edges > 0 && s.stats().goal_edges > 0);
}

/// The plane pass: the L's corner (a plane-0 pair) sits between a plane-1
/// start and the goal, and plane 1's deck holds it, so it is drawn on
/// plane 1. The deck's corner is on its left side: only the exact descent's
/// tie rule finds it.
///
/// Fails when the plane pass is dropped (the corner stays on plane 0), or when
/// locating uses GWToolbox's single descent (`d >= 0` → right only; the deck is
/// missed).
#[test]
fn the_plane_pass_lifts_a_corner_onto_the_deck() {
    let r = query(&ramp(), pt(-50.0, 50.0, 1), pt(250.0, 120.0, 0), &[]);
    let r = route(&r);
    assert_eq!(
        r.points,
        vec![pt(-50.0, 50.0, 1), pt(100.0, 100.0, 1), pt(250.0, 120.0, 0)]
    );
    assert_eq!(r.cost, 25_000.0_f32.sqrt() + 22_900.0_f32.sqrt());
}

/// The heap pops equal priorities in GWToolbox's order: `a, c, b` for
/// pushes `a, b, c`.
///
/// Fails when the sift-up stops on `parent < child` instead of `<=`: `b` rises
/// over `a` and pops first.
#[test]
fn equal_priorities_pop_in_the_reference_order() {
    let mut h = Heap::default();
    for id in [10, 11, 12] {
        h.push(1.0, id);
    }
    let order: Vec<u32> = std::iter::from_fn(|| h.pop().map(|e| e.id)).collect();
    assert_eq!(order, vec![10, 12, 11]);
}

/// Work counters on the pillar. Traced by hand: the
/// start sees corners 1 and 2; the goal sees 5, 1 (through the left side)
/// and 6; A* closes the start and corner 1, relaxing 1, 2, 5 and the goal.
/// The DFS pop count is the expected value.
#[test]
fn the_pillar_query_does_the_traced_work() {
    let m = pillar();
    let g = graph(&m);
    let mut s = Scratch::new();
    let o = find(
        &g,
        &m,
        &BlockedPlanes::default(),
        pt(150.0, 50.0, 0),
        pt(50.0, 250.0, 0),
        &mut s,
    );
    assert!(matches!(o, MileOutcome::Found(_)));
    assert_eq!(
        s.stats(),
        QueryStats {
            dfs_pops: 11,
            start_edges: 2,
            goal_edges: 3,
            expanded: 2,
            relaxed: 4,
        }
    );
}

// ---- adversarial ---------------------------------------------------------------

#[test]
fn a_non_finite_end_is_off_the_mesh() {
    let m = pillar();
    let ok = pt(150.0, 50.0, 0);
    assert_eq!(
        query(&m, pt(f32::NAN, 50.0, 0), ok, &[]),
        MileOutcome::OffMesh(End::Start)
    );
    assert_eq!(
        query(&m, ok, pt(f32::INFINITY, 0.0, 0), &[]),
        MileOutcome::OffMesh(End::Goal)
    );
    assert_eq!(
        query(&map(Vec::new()), ok, ok, &[]),
        MileOutcome::OffMesh(End::Start)
    );
}

/// A goal a million units away snaps to the nearest edge of the map (the
/// top row's far corner) and still gets a route.
///
/// Fails when locating stops after the second tier: `OffMesh(Goal)`.
#[test]
fn a_far_goal_snaps_to_the_nearest_edge() {
    let r = query(&pillar(), pt(150.0, 50.0, 0), pt(1.0e6, 1.0e6, 0), &[]);
    let r = route(&r);
    assert_eq!(r.points.last(), Some(&pt(300.0, 300.0, 0)));
}

/// A goal near the mesh (under 50 units) keeps its position (the second
/// tier does not move it) and takes the cell's plane.
#[test]
fn a_near_goal_keeps_its_position() {
    let m = ramp();
    assert_eq!(
        locate(&m, pt(-120.0, 50.0, 0)).map(|(p, _)| p),
        Some(pt(-120.0, 50.0, 1))
    );
}

/// Two L-shaped islands: both ends see corners, A* runs dry.
#[test]
fn islands_are_unreachable() {
    let m = map(vec![plane(
        &[
            rect(0.0, 100.0, 0.0, 100.0),
            rect(1000.0, 1100.0, 0.0, 100.0),
            rect(0.0, 200.0, 100.0, 200.0),
            rect(1000.0, 1200.0, 100.0, 200.0),
        ],
        &[],
    )]);
    let g = graph(&m);
    let mut s = Scratch::new();
    let o = find(
        &g,
        &m,
        &BlockedPlanes::default(),
        pt(50.0, 50.0, 0),
        pt(1050.0, 50.0, 0),
        &mut s,
    );
    assert_eq!(o, MileOutcome::Unreachable);
    assert!(s.stats().start_edges > 0 && s.stats().goal_edges > 0);
    assert!(s.stats().expanded > 0);
}

/// 128 wide rows: 256 corners, under the cap. 129: 258, past it.
///
/// Fails without the cap: 129 rows come back `Found`.
#[test]
fn a_route_past_the_waypoint_cap_is_too_long() {
    let (s, g) = zigzag_ends(128);
    let r = query(&zigzag(128), s, g, &[]);
    assert_eq!(route(&r).points.len(), 256 + 2);
    let (s, g) = zigzag_ends(129);
    assert_eq!(query(&zigzag(129), s, g, &[]), MileOutcome::TooLong);
}

/// One scratch serves many queries and maps: the answers do not depend on
/// what it searched before.
#[test]
fn a_reused_scratch_gives_the_same_answers() {
    let maps = [pillar(), convex_room(), bridge_chain()];
    let ends = [
        (pt(150.0, 50.0, 0), pt(50.0, 250.0, 0)),
        (pt(50.0, 50.0, 0), pt(50.0, 250.0, 0)),
        (pt(50.0, 50.0, 0), pt(150.0, 120.0, 1)),
    ];
    let mut s = Scratch::new();
    for _ in 0..3 {
        for (m, &(a, b)) in maps.iter().zip(&ends) {
            let g = graph(m);
            let fresh = find(&g, m, &BlockedPlanes::default(), a, b, &mut Scratch::new());
            assert_eq!(find(&g, m, &BlockedPlanes::default(), a, b, &mut s), fresh);
        }
    }
}

/// A zero-length segment (a triangular cell's top edge) is measured to its
/// point, so the third locate tier can choose that cell, and a snap onto it is
/// a finite point. **Fails if** `0/0` reaches the distance again.
#[test]
fn a_zero_length_edge_is_measured_to_its_point() {
    let d = distance_from_line([3.0, 4.0], [3.0, 4.0], [0.0, 0.0]);
    assert_eq!(d, 5.0);
    assert_eq!(segment_param([3.0, 4.0], [3.0, 4.0], [0.0, 0.0]), 0.0);
    assert_eq!(min4([d, 9.0, 7.0, 6.0]), 5.0);
}
