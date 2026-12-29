//! The goal tree on synthetic maps: it answers as `find` does, refuses a stale
//! goal, and honours blocked planes. Fixtures are the query's (`query::tests`).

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

use crate::testing::{map, plane, rect};

use super::*;
use crate::milepath::find;
use crate::milepath::query::tests::{
    blocked, bridge_chain, bridge_through, convex_room, graph, pillar, pt, ramp, route, zigzag,
    zigzag_ends,
};

mod retail;

/// The tree-equals-`find` tolerance, relative.
pub(super) const COST_TOLERANCE: f32 = 1.0e-4;

fn tree(m: &PathMap, goal: MapPoint, planes: &[u32]) -> GoalTree {
    let g = graph(m);
    GoalTree::build(&g, m, &blocked(planes), goal, &mut Scratch::new()).unwrap()
}

fn replan(m: &PathMap, from: MapPoint, goal: MapPoint, planes: &[u32]) -> MileOutcome {
    let g = graph(m);
    let mut s = Scratch::new();
    let t = GoalTree::build(&g, m, &blocked(planes), goal, &mut s).unwrap();
    t.route_from(&g, m, &blocked(planes), from, goal, &mut s)
        .unwrap()
}

/// Whether two outcomes agree: the same kind, and for routes the cost within
/// [`COST_TOLERANCE`].
pub(in crate::milepath) fn agree(a: &MileOutcome, b: &MileOutcome) -> bool {
    match (a, b) {
        (MileOutcome::Found(x), MileOutcome::Found(y)) => {
            (x.cost - y.cost).abs() <= COST_TOLERANCE * y.cost.abs().max(1.0)
                && x.points.first() == y.points.first()
                && x.points.last() == y.points.last()
        }
        _ => a == b,
    }
}

/// Every trapezoid's centre, on its plane.
fn centres(m: &PathMap) -> Vec<MapPoint> {
    (0..m.trapezoid_count())
        .filter_map(|id| {
            let (plane, t) = m.trapezoid(crate::TrapId(id))?;
            let x = (t.x_top_left + t.x_top_right + t.x_bottom_left + t.x_bottom_right) / 4.0;
            Some(pt(x, f32::midpoint(t.y_top, t.y_bottom), plane))
        })
        .collect()
}

/// Two L-shaped islands.
fn islands() -> PathMap {
    map(vec![plane(
        &[
            rect(0.0, 100.0, 0.0, 100.0),
            rect(1000.0, 1100.0, 0.0, 100.0),
            rect(0.0, 200.0, 100.0, 200.0),
            rect(1000.0, 1200.0, 100.0, 200.0),
        ],
        &[],
    )])
}

// ---- assertion ---------------------------------------------------------------

/// On every pair of trapezoid centres of seven maps, open and with plane
/// 1 blocked: the tree's answer is `find`'s (cost within 1e-4 relative, the
/// same ends).
#[test]
fn route_from_agrees_with_find_everywhere() {
    let maps = [
        pillar(),
        convex_room(),
        ramp(),
        bridge_chain(),
        bridge_through(),
        islands(),
        zigzag(6),
    ];
    let mut s = Scratch::new();
    let mut compared = 0;
    for m in &maps {
        let g = graph(m);
        let points = centres(m);
        for planes in [&[][..], &[1][..]] {
            let b = blocked(planes);
            for &goal in &points {
                let t = GoalTree::build(&g, m, &b, goal, &mut s).unwrap();
                for &from in &points {
                    let want = find(&g, m, &b, from, goal, &mut s);
                    let got = t.route_from(&g, m, &b, from, goal, &mut s).unwrap();
                    assert!(
                        agree(&got, &want),
                        "{from:?} -> {goal:?} {planes:?}: tree {got:?} find {want:?}"
                    );
                    compared += 1;
                }
            }
        }
    }
    // 61 centres: 4 + 3 + 4 + 3 + 3 + 4 + 13 per map, squared, twice.
    assert_eq!(compared, 488);
}

/// Round the pillar: the corner and the cost `find` gives, bit for bit
/// (the route is re-summed in A*'s order).
#[test]
fn the_tree_bends_round_a_pillar() {
    let (a, b) = (pt(150.0, 50.0, 0), pt(50.0, 250.0, 0));
    let r = replan(&pillar(), a, b, &[]);
    assert_eq!(
        r,
        find(
            &graph(&pillar()),
            &pillar(),
            &blocked(&[]),
            a,
            b,
            &mut Scratch::new()
        )
    );
    assert_eq!(route(&r).points[1], pt(100.0, 100.0, 0));
}

/// Work counters of the pillar's tree for goal (50, 250) (the CI
/// guard). Traced: the goal sees corners 5, 1 and 6 (3 relaxations), corner
/// 2 is reached from 1 or 6 (1 more), and the four viable corners settle.
/// The DFS pop count is the expected value.
#[test]
fn the_pillar_tree_does_the_expected_work() {
    let t = tree(&pillar(), pt(50.0, 250.0, 0), &[]);
    assert_eq!(
        t.stats(),
        TreeStats {
            dfs_pops: 5,
            goal_edges: 3,
            settled: 4,
            relaxed: 4,
        }
    );
    assert!(t.cost(2).is_finite());
}

// ---- adversarial ---------------------------------------------------------------

#[test]
fn an_off_mesh_goal_builds_no_tree() {
    let m = pillar();
    let g = graph(&m);
    let e = GoalTree::build(
        &g,
        &m,
        &blocked(&[]),
        pt(f32::NAN, 0.0, 0),
        &mut Scratch::new(),
    );
    assert_eq!(e.unwrap_err(), MileOutcome::OffMesh(End::Goal));
}

/// A tree answers only for its goal, its blocked planes and its graph.
///
/// Fails without the goal check: a route to the old goal.
#[test]
fn a_stale_tree_is_refused() {
    let m = pillar();
    let g = graph(&m);
    let mut s = Scratch::new();
    let goal = pt(50.0, 250.0, 0);
    let t = GoalTree::build(&g, &m, &blocked(&[]), goal, &mut s).unwrap();
    let from = pt(150.0, 50.0, 0);
    let moved = pt(50.0, 251.0, 0);
    assert_eq!(
        t.route_from(&g, &m, &blocked(&[]), from, moved, &mut s),
        Err(Stale::Goal)
    );
    assert_eq!(
        t.route_from(&g, &m, &blocked(&[3]), from, goal, &mut s),
        Err(Stale::Blocked)
    );
    let other = convex_room();
    assert_eq!(
        t.route_from(&graph(&other), &other, &blocked(&[]), from, goal, &mut s),
        Err(Stale::Graph)
    );
    assert!(
        t.route_from(&g, &m, &blocked(&[]), from, goal, &mut s)
            .is_ok()
    );
}

/// The waypoint cap holds on the tree's routes too: 128 wide rows give 258
/// points, 129 are too long.
#[test]
fn the_tree_keeps_the_waypoint_cap() {
    let (a, b) = zigzag_ends(128);
    assert_eq!(route(&replan(&zigzag(128), a, b, &[])).points.len(), 258);
    let (a, b) = zigzag_ends(129);
    assert_eq!(replan(&zigzag(129), a, b, &[]), MileOutcome::TooLong);
}
