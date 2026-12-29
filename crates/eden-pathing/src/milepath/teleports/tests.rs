//! The teleporters on synthetic maps: a teleporter beats walking, its exit is at the exit
//! (not GWToolbox's enter), one-way links stay one-way in the goal tree, an end off the mesh is
//! skipped, and the heuristic is GWToolbox's.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]
#![allow(
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::many_single_char_names,
    reason = "fixture coordinates, costs computed the way the query computes them; \
              graph g, map m, scratch s, ends a b, tree t as in query.rs"
)]

use std::sync::atomic::AtomicBool;

use crate::BlockedPlanes;

use super::*;
use crate::milepath::query::tests::{pillar, pt, route};
use crate::milepath::{BuildLimits, GoalTree, MileGraph, MileOutcome, Scratch, find};

mod retail;

fn graph(m: &PathMap, t: &[Teleport]) -> MileGraph {
    MileGraph::build_with(m, t, BuildLimits::default(), &AtomicBool::new(false)).unwrap()
}

fn tp(enter: MapPoint, exit: MapPoint, direction: Direction) -> Teleport {
    Teleport {
        enter,
        exit,
        direction,
    }
}

/// Below the pillar to above it.
fn up() -> Teleport {
    tp(pt(150.0, 60.0, 0), pt(150.0, 240.0, 0), Direction::BothWays)
}

fn query(m: &PathMap, t: &[Teleport], a: MapPoint, b: MapPoint) -> MileOutcome {
    find(
        &graph(m, t),
        m,
        &BlockedPlanes::default(),
        a,
        b,
        &mut Scratch::new(),
    )
}

// ---- assertion ---------------------------------------------------------------

/// Through the pillar by teleporter: start → enter → exit → goal, the link
/// paying 0.01 of its length; walking round costs about 241.
///
/// Fails without the 0.01 factor (the cost is 200), or with the exit's point at
/// the enter, as GWToolbox does (the route's third point is (150, 60) and the
/// cost 20).
#[test]
fn a_teleporter_beats_walking() {
    let (a, b) = (pt(150.0, 50.0, 0), pt(150.0, 250.0, 0));
    let m = pillar();
    let walk = route(&query(&m, &[], a, b)).cost;
    let o = query(&m, &[up()], a, b);
    let r = route(&o);
    assert_eq!(
        r.points,
        vec![a, pt(150.0, 60.0, 0), pt(150.0, 240.0, 0), b]
    );
    let link = 180.0_f32 * LINK_FACTOR;
    assert_eq!(r.cost, (10.0 + link) + 10.0);
    assert!(r.cost < walk, "{} vs walking {walk}", r.cost);
}

/// The points join before the DFS: two per teleporter, viable, each on a
/// portal paired with itself on its trapezoid; the links come after the
/// symmetrise pass, both ways.
#[test]
fn teleporter_points_join_the_point_set() {
    let m = pillar();
    let plain = graph(&m, &[]);
    let g = graph(&m, &[up()]);
    let n = u32::try_from(plain.points().len()).unwrap();
    assert_eq!(g.points().len(), plain.points().len() + 2);
    for p in [n, n + 1] {
        assert!(g.points().is_viable(p));
        let [q0, q1] = g.points().point_portals(p).unwrap();
        assert_eq!(q0, q1);
        assert_eq!(g.points().portal_other(q0), Some(q0));
    }
    let link = 180.0_f32 * LINK_FACTOR;
    assert!(g.edges(n).any(|(t, l, _)| t == n + 1 && l == link));
    assert!(g.edges(n + 1).any(|(t, l, _)| t == n && l == link));
}

/// One-way: up is taken, down walks; the goal tree agrees with `find` both
/// ways and from every point of a grid.
///
/// Fails when the tree relaxes a one-way link backwards (no `one_way` check;
/// down uses it), or skips the backward relaxation of one-way links (up walks).
#[test]
fn a_one_way_teleporter_is_one_way_in_the_tree_too() {
    let m = pillar();
    let one = tp(pt(150.0, 60.0, 0), pt(150.0, 240.0, 0), Direction::OneWay);
    let g = graph(&m, &[one]);
    let none = BlockedPlanes::default();
    let mut s = Scratch::new();
    let (low, high) = (pt(150.0, 50.0, 0), pt(150.0, 250.0, 0));
    let upward = find(&g, &m, &none, low, high, &mut s);
    let downward = find(&g, &m, &none, high, low, &mut s);
    assert!(route(&upward).cost < 30.0);
    assert!(route(&downward).cost > 200.0);
    let grid: Vec<MapPoint> = [50.0_f32, 150.0, 250.0]
        .iter()
        .flat_map(|&x| [50.0_f32, 150.0, 250.0].map(|y| pt(x, y, 0)))
        .filter(|p| !(p.x == 150.0 && p.y == 150.0))
        .collect();
    for &goal in &grid {
        let t = GoalTree::build(&g, &m, &none, goal, &mut s).unwrap();
        for &from in &grid {
            let want = find(&g, &m, &none, from, goal, &mut s);
            let got = t.route_from(&g, &m, &none, from, goal, &mut s).unwrap();
            assert!(
                crate::milepath::tree::tests::agree(&got, &want),
                "{from:?} -> {goal:?}: tree {got:?} find {want:?}"
            );
        }
    }
}

/// The heuristic: the distance to the nearest teleporter end (either end
/// when both ways); infinite with no teleporter.
#[test]
fn the_heuristic_is_the_distance_to_the_nearest_end() {
    let t = [up()];
    assert!(has_goal_teleport(&t, [0.0, 0.0]));
    assert!(!has_goal_teleport(&[], [0.0, 0.0]));
    assert_eq!(teleport_h(&t, true, [150.0, 0.0]), 60.0);
    assert_eq!(teleport_h(&t, true, [150.0, 300.0]), 60.0);
    assert_eq!(teleport_h(&t, false, [150.0, 0.0]), f32::INFINITY);
    let one = [tp(up().enter, up().exit, Direction::OneWay)];
    assert_eq!(teleport_h(&one, true, [150.0, 300.0]), 240.0);
}

// ---- adversarial ---------------------------------------------------------------

/// An exit 5,000 units off the mesh: skipped, so no link (the enter keeps
/// its point, as GWToolbox's early `continue` leaves it) and the route
/// walks.
///
/// Fails when the ends are located with the snapping third tier: the exit snaps
/// onto the mesh and is linked.
#[test]
fn an_off_mesh_teleporter_end_is_skipped() {
    let m = pillar();
    let far = tp(
        pt(150.0, 60.0, 0),
        pt(5000.0, 5000.0, 0),
        Direction::BothWays,
    );
    let plain = graph(&m, &[]);
    let g = graph(&m, &[far]);
    assert_eq!(g.points().len(), plain.points().len() + 1);
    let n = u32::try_from(plain.points().len()).unwrap();
    assert!(g.edges(n).all(|(t, ..)| t < n));
    let (a, b) = (pt(150.0, 50.0, 0), pt(150.0, 250.0, 0));
    assert_eq!(
        route(&query(&m, &[far], a, b)).cost,
        route(&query(&m, &[], a, b)).cost
    );
}
