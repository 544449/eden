//! The visibility graph on synthetic maps. Expected rows and counters are hand-traced through
//! `VisGraphWorker`.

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
    reason = "fixture coordinates and small counts"
)]

use std::num::NonZeroUsize;
use std::sync::atomic::AtomicBool;

use eden_assets::map::{Plane, Portal};

use super::*;
use crate::PathMap;
use crate::milepath::query::tests::{convex_room, pillar};
use crate::testing::{map, plane, rect};

fn limits(threads: usize) -> BuildLimits {
    BuildLimits {
        threads: NonZeroUsize::new(threads).unwrap(),
        ..BuildLimits::default()
    }
}

fn build(m: &PathMap, l: BuildLimits) -> MileGraph {
    MileGraph::build(m, l, &AtomicBool::new(false)).unwrap()
}

fn targets(g: &MileGraph, p: u32) -> Vec<u32> {
    g.edges(p).map(|(t, ..)| t).collect()
}

/// `cells` stacked cells alternating narrow and wide: every pair's ends are
/// viable, so `2 * (cells - 1)` points, more than one [`BATCH`].
fn zigzag(cells: u16) -> PathMap {
    let cells: Vec<_> = (0..cells)
        .map(|i| {
            let y = f32::from(i) * 100.0;
            if i % 2 == 0 {
                rect(0.0, 100.0, y, y + 100.0)
            } else {
                rect(-50.0, 150.0, y, y + 100.0)
            }
        })
        .collect();
    map(vec![plane(&cells, &[])])
}

fn add_portal(p: &mut Plane, right: bool, neighbour_plane: u16, shared_id: u16) {
    let index = u16::try_from(p.portals.len()).unwrap();
    p.portals.push(Portal {
        trapezoid_start: u16::try_from(p.portal_trapezoids.len()).unwrap(),
        trapezoid_count: 1,
        neighbour_plane,
        shared_id,
        flags: 0,
    });
    p.portal_trapezoids.push(0);
    p.trapezoids[0].portals[usize::from(right)] = index;
}

/// Plane 0 x 0..100 beside plane 1 x 100..200 through a portal: one pair,
/// points 0 (100,100) and 1 (100,0).
fn bridge() -> PathMap {
    let mut p0 = plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[]);
    add_portal(&mut p0, true, 1, 7);
    let mut p1 = plane(&[rect(100.0, 200.0, 0.0, 100.0)], &[]);
    add_portal(&mut p1, false, 0, 7);
    map(vec![p0, p1])
}

// ---- assertion ---------------------------------------------------------------

/// Every corner of a convex room sees the other three, in DFS row order, and
/// the counters are the traced ones: 4 pops and 3 edges per source.
#[test]
fn every_corner_of_a_convex_room_sees_every_other() {
    let g = build(&convex_room(), limits(1));
    assert_eq!(g.points().viable_count(), 4);
    assert_eq!(targets(&g, 0), vec![2, 3, 1]);
    assert_eq!(targets(&g, 2), vec![3, 1, 0]);
    for p in 0..4 {
        let mut t = targets(&g, p);
        t.sort_unstable();
        let want: Vec<u32> = (0..4).filter(|&q| q != p).collect();
        assert_eq!(t, want, "point {p}");
    }
    assert_eq!(
        g.stats(),
        BuildStats {
            sources: 4,
            pops: 16,
            own_edges: 12
        }
    );
    assert_eq!(g.edge_count(), 12);
    let (_, len, set) = g.edges(0).nth(1).unwrap();
    assert_eq!(len, 20_000.0_f32.sqrt());
    assert_eq!(g.set(set), Vec::<u16>::new());
}

/// A hole: each corner sees its two neighbours along the hole's sides and
/// never the opposite corner across it.
///
/// Fails without the funnel cull (`Cross(fr, nl) < -tol || ...`): the diagonals
/// appear.
#[test]
fn no_edge_crosses_a_pillar() {
    let g = build(&pillar(), limits(1));
    let viable: Vec<u32> = (0..8).filter(|&p| g.points().is_viable(p)).collect();
    assert_eq!(viable, vec![1, 2, 5, 6]);
    assert_eq!(targets(&g, 1), vec![5, 2]);
    for (p, across) in [(1, 6), (6, 1), (2, 5), (5, 2)] {
        assert!(!targets(&g, p).contains(&across), "{p} sees {across}");
        assert_eq!(targets(&g, p).len(), 2, "point {p}");
    }
}

/// An edge found through a portal on plane 1 carries `{1}`; both directions.
///
/// Fails when the layer bit is skipped (the portal's layer is never added): the
/// set is empty.
#[test]
fn an_edge_through_a_bridge_plane_carries_its_set() {
    let g = build(&bridge(), limits(1));
    let (to, _, set) = g.edges(0).next().unwrap();
    assert_eq!(to, 1);
    assert_eq!(g.set(set), &[1]);
    let (to, _, set) = g.edges(1).next().unwrap();
    assert_eq!(to, 0);
    assert_eq!(g.set(set), &[1]);
}

/// The zigzag column of `cells` cells on plane 0, with a bridge cell beside
/// each narrow cell of `bridges` (`(cell, plane)`, x 100..200 on that
/// plane) through a cross-plane portal on the cell's right side.
fn bridged_zigzag(cells: u16, bridges: &[(u16, u16)]) -> PathMap {
    let mut planes = vec![zigzag(cells).chunk().planes[0].clone()];
    for (k, &(cell, layer)) in bridges.iter().enumerate() {
        let shared = u16::try_from(k).unwrap() + 1;
        let y = f32::from(cell) * 100.0;
        let p0 = &mut planes[0];
        let index = u16::try_from(p0.portals.len()).unwrap();
        p0.portals.push(Portal {
            trapezoid_start: u16::try_from(p0.portal_trapezoids.len()).unwrap(),
            trapezoid_count: 1,
            neighbour_plane: layer,
            shared_id: shared,
            flags: 0,
        });
        // A run lists its own plane's cells on the portal.
        p0.portal_trapezoids.push(u32::from(cell));
        p0.trapezoids[usize::from(cell)].portals[1] = index;
        let mut p = plane(&[rect(100.0, 200.0, y, y + 100.0)], &[]);
        p.portals.push(Portal {
            trapezoid_start: 0,
            trapezoid_count: 1,
            neighbour_plane: 0,
            shared_id: shared,
            flags: 0,
        });
        p.portal_trapezoids.push(0);
        p.trapezoids[0].portals[0] = 0;
        assert_eq!(planes.len(), usize::from(layer));
        planes.push(p);
    }
    map(planes)
}

/// Rows, lengths, set ids and set contents do not depend on the worker
/// count. The fixture has four distinct sets (`{}`, `{1}`, `{2}`, `{3}`),
/// the three bridge sets first used in three different batches.
///
/// Fails when each worker's local set gets its own global id (no dedupe by
/// content): the 8-worker graph has more sets and other ids.
#[test]
fn the_graph_is_the_same_for_one_and_eight_threads() {
    let m = bridged_zigzag(100, &[(4, 1), (40, 2), (70, 3)]);
    let one = build(&m, limits(1));
    let n = u32::try_from(one.points().len()).unwrap();
    assert!(one.points().len() > 2 * BATCH);
    assert_eq!(one.set_count(), 4);
    let first_batch = |layer: u16| {
        (0..n)
            .find(|&p| one.edges(p).any(|(.., s)| one.set(s) == [layer]))
            .map(|p| usize::try_from(p).unwrap().div_euclid(BATCH))
            .unwrap()
    };
    let batches: Vec<usize> = (1..=3).map(first_batch).collect();
    assert_eq!(batches, vec![0, 1, 2], "first use of {{1}}, {{2}}, {{3}}");
    for _ in 0..4 {
        let eight = build(&m, limits(8));
        assert_eq!(one.stats(), eight.stats());
        assert_eq!(one.set_count(), eight.set_count());
        for s in 0..u16::try_from(one.set_count()).unwrap() {
            assert_eq!(one.set(s), eight.set(s), "set {s}");
        }
        for p in 0..n {
            let a: Vec<_> = one.edges(p).collect();
            let b: Vec<_> = eight.edges(p).collect();
            assert_eq!(a, b, "row {p}");
        }
    }
}

/// A sees B ⇒ B sees A, after the symmetrise pass. With one pop per source
/// the DFS alone is one-sided (the pass appends edges), so the reverse
/// edges come only from the pass.
///
/// Fails when `symmetrise`'s appended edges are skipped: the one-sided fixture
/// has an edge without its reverse.
#[test]
fn the_graph_is_symmetric() {
    let one_pop = BuildLimits {
        pops_per_source: 2,
        ..limits(2)
    };
    let graphs = [
        build(&convex_room(), one_pop),
        build(&zigzag(70), limits(2)),
        build(&pillar(), limits(2)),
        build(&convex_room(), limits(2)),
    ];
    for g in &graphs {
        for a in 0..u32::try_from(g.points().len()).unwrap() {
            for (b, ..) in g.edges(a) {
                assert!(targets(g, b).contains(&a), "{a} -> {b} has no reverse");
            }
        }
    }
    let one_sided = &graphs[0];
    assert!(
        one_sided.edge_count() > usize::try_from(one_sided.stats().own_edges).unwrap(),
        "the fixture's DFS must be one-sided"
    );
}

// ---- adversarial ---------------------------------------------------------------

/// `while (sp && --cnt)`: a budget of 2 is one pop per source.
#[test]
fn the_pop_budget_is_one_less_than_the_count() {
    let l = BuildLimits {
        pops_per_source: 2,
        ..limits(1)
    };
    assert_eq!(build(&convex_room(), l).stats().pops, 4);
}

/// No expansion: each source pops only its seeds (3 in the convex room).
///
/// Fails without the expansion cap test: 16 pops.
#[test]
fn the_expansion_cap_bounds_the_pops() {
    let l = BuildLimits {
        expand_cap: 0,
        ..limits(1)
    };
    let g = build(&convex_room(), l);
    assert_eq!(g.stats().pops, 12);
    assert_eq!(g.stats().own_edges, 12);
}

/// A zero stack seeds nothing: no pops, no edges, no panic.
#[test]
fn a_zero_stack_finds_nothing() {
    let l = BuildLimits {
        open_capacity: 0,
        ..limits(1)
    };
    let g = build(&convex_room(), l);
    assert_eq!(g.stats().pops, 0);
    assert_eq!(g.edge_count(), 0);
}

/// A set cancel flag: `Err(Cancelled)`, no graph.
#[test]
fn a_cancelled_build_returns_no_graph() {
    let cancel = AtomicBool::new(true);
    assert_eq!(
        MileGraph::build(&zigzag(70), limits(4), &cancel).unwrap_err(),
        MileError::Cancelled
    );
}

#[test]
fn a_map_with_no_planes_builds_an_empty_graph() {
    let g = build(&map(Vec::new()), limits(8));
    assert_eq!(g.edge_count(), 0);
    assert_eq!(g.edges(0).count(), 0);
    assert!(g.heap_bytes() < 1024);
}
