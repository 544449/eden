//! Synthetic navmeshes with hand-derived answers, malformed input, and the
//! work bounds. Each rule's test names the change that makes it fail.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]
#![allow(
    clippy::float_cmp,
    reason = "expected values are exact by construction"
)]
#![allow(
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    clippy::unnecessary_wraps,
    reason = "the fixture builder halves small, non-empty index ranges"
)]

use eden_assets::map::{
    NodeRef, ObstacleGrid, PathChunk, Plane, SinkNode, Trapezoid, XNode, YNode,
};

use std::collections::HashMap;

mod fixtures;
mod slide;
mod sloped;
mod walking;

use super::heap::PathQueue;
use super::search::{Node, find_point_on_next_trap};
use super::*;
use crate::testing::{Cell, PortalSpec, map, plane, rect, two_planes};

fn pt(x: f32, y: f32, plane: u32) -> MapPoint {
    MapPoint::new(x, y, plane)
}

fn points(outcome: &PathOutcome) -> Vec<(f32, f32, u32)> {
    match outcome {
        PathOutcome::Found(w) | PathOutcome::Partial(w) | PathOutcome::Walked(w) => w
            .iter()
            .map(|w| (w.point.x, w.point.y, w.point.plane))
            .collect(),
        PathOutcome::NoPath(why) => panic!("no path: {why:?}"),
    }
}

/// The walked points of a [`PathOutcome::Walked`], else a panic.
fn walked(outcome: &PathOutcome) -> Vec<(f32, f32, u32)> {
    assert!(matches!(outcome, PathOutcome::Walked(_)), "{outcome:?}");
    points(outcome)
}

const NONE: BlockedPlanes = BlockedPlanes(std::collections::BTreeSet::new());

/// Three cells stacked in a column.
fn corridor() -> PathMap {
    map(vec![plane(
        &[
            rect(0.0, 100.0, 0.0, 100.0),
            rect(0.0, 100.0, 100.0, 200.0),
            rect(0.0, 100.0, 200.0, 300.0),
        ],
        &[],
    )])
}

/// A wall in the middle band: the way round is the left column (x 0..100);
/// the right column (x 250..300) is the longer way.
fn detour() -> PathMap {
    map(vec![plane(
        &[
            rect(0.0, 300.0, 0.0, 100.0),
            rect(0.0, 100.0, 100.0, 200.0),
            rect(250.0, 300.0, 100.0, 200.0),
            rect(0.0, 300.0, 200.0, 300.0),
        ],
        &[],
    )])
}

// ---- point location ----------------------------------------------------------

#[test]
fn locate_finds_each_cell_and_nothing_outside() {
    let m = detour();
    assert_eq!(find_trapezoid(&m, 150.0, 50.0, 0), Some(TrapId(0)));
    assert_eq!(find_trapezoid(&m, 50.0, 150.0, 0), Some(TrapId(1)));
    assert_eq!(find_trapezoid(&m, 275.0, 150.0, 0), Some(TrapId(2)));
    assert_eq!(find_trapezoid(&m, 150.0, 250.0, 0), Some(TrapId(3)));
    assert_eq!(find_trapezoid(&m, 150.0, 150.0, 0), None, "the wall");
    assert_eq!(find_trapezoid(&m, 150.0, -1.0, 0), None, "below the map");
    assert_eq!(find_trapezoid(&m, 150.0, 301.0, 0), None, "above the map");
    assert_eq!(find_trapezoid(&m, 50.0, 50.0, 1), None, "no such plane");
}

/// Fails when one child is taken per node (GWToolbox `Pathing.cpp`: `d >= 0 →
/// right`, OpenTyria's `>`/`else` Y rule) — the exact-tie point below then
/// dead-ends on the null child and resolves nothing.
#[test]
fn locate_takes_both_children_on_an_exact_tie() {
    let t = Trapezoid {
        neighbours: [Trapezoid::NO_NEIGHBOUR; 4],
        portals: [Trapezoid::NO_PORTAL; 2],
        x_top_left: 0.0,
        x_top_right: 10.0,
        y_top: 10.0,
        x_bottom_left: 0.0,
        x_bottom_right: 10.0,
        y_bottom: 0.0,
    };
    // Y tie: y == 10 and x == pos.x; above is null, below holds the cell.
    let y_tie = Plane {
        binding: None,
        root: NodeRef::Y(0),
        polys: Vec::new(),
        trapezoids: vec![t],
        x_nodes: Vec::new(),
        y_nodes: vec![YNode {
            pos: [5.0, 10.0],
            above: None,
            below: Some(NodeRef::Sink(0)),
        }],
        sink_nodes: vec![SinkNode { trapezoid: 0 }],
        portal_trapezoids: Vec::new(),
        portals: Vec::new(),
    };
    // X tie: on the edge line; the right child (c > 0) is null.
    let mut x_tie = y_tie.clone();
    x_tie.root = NodeRef::X(0);
    x_tie.y_nodes.clear();
    x_tie.x_nodes = vec![XNode {
        pos: [0.0, 0.0],
        dir: [0.0, 10.0],
        left: Some(NodeRef::Sink(0)),
        right: None,
    }];
    // The mirror images: the other child null. Both children are pushed, so
    // either way round the tie resolves.
    let mut y_tie_up = y_tie.clone();
    y_tie_up.y_nodes[0].above = Some(NodeRef::Sink(0));
    y_tie_up.y_nodes[0].below = None;
    let mut x_tie_right = x_tie.clone();
    x_tie_right.x_nodes[0].left = None;
    x_tie_right.x_nodes[0].right = Some(NodeRef::Sink(0));
    let m = map(vec![y_tie, x_tie, y_tie_up, x_tie_right]);
    assert_eq!(find_trapezoid(&m, 5.0, 10.0, 0), Some(TrapId(0)));
    assert_eq!(find_trapezoid(&m, 0.0, 5.0, 1), Some(TrapId(1)));
    assert_eq!(find_trapezoid(&m, 5.0, 10.0, 2), Some(TrapId(2)));
    assert_eq!(find_trapezoid(&m, 0.0, 5.0, 3), Some(TrapId(3)));
    // Off the tie the null side is taken alone.
    assert_eq!(find_trapezoid(&m, 6.0, 10.0, 0), None);
    assert_eq!(find_trapezoid(&m, -1.0, 5.0, 1), None);
}

/// Fails without the iteration cap: a self-referencing node never ends.
#[test]
fn locate_is_bounded_on_a_cyclic_dag() {
    let mut p = plane(&[rect(0.0, 10.0, 0.0, 10.0)], &[]);
    p.x_nodes = vec![XNode {
        pos: [0.0, 0.0],
        dir: [0.0, 1.0],
        left: Some(NodeRef::X(0)),
        right: Some(NodeRef::X(0)),
    }];
    p.root = NodeRef::X(0);
    let m = map(vec![p]);
    // On the line: both children pushed each pop; the stack grows by one per
    // iteration and the cap ends it.
    assert_eq!(find_trapezoid(&m, 0.0, 5.0, 0), None);
    assert_eq!(find_trapezoid(&m, 3.0, 5.0, 0), None);
}

/// The buffer search's empty-stack test follows a null pop too: a chain of
/// 24,999 Y-nodes, each pushing a
/// null and the next, ends at the sink after 24,999 null pops — the stack
/// empties on the 49,999th pop, the last the cap allows, and the best cell
/// is the answer.
///
/// Fails when a null pop `continue`s past the empty test (answers `None`).
#[test]
fn a_null_pop_that_empties_the_stack_answers_the_best() {
    const CHAIN: u32 = 24_999;
    let mut p = plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[]);
    p.y_nodes = (0..CHAIN)
        .map(|i| YNode {
            pos: [0.0, 0.0],
            above: Some(if i + 1 < CHAIN {
                NodeRef::Y(i + 1)
            } else {
                NodeRef::Sink(0)
            }),
            below: None,
        })
        .collect();
    p.sink_nodes = vec![SinkNode { trapezoid: 0 }];
    p.root = NodeRef::Y(0);
    let m = map(vec![p]);
    assert_eq!(2 * CHAIN + 1, LOCATE_ITERATIONS);
    assert_eq!(trapezoid_near(&m, 110.0, 0.0, 0), Some(TrapId(0)));
}

#[test]
fn distance_to_a_cell_is_zero_inside_and_squared_outside() {
    let t = corridor().trapezoid(TrapId(0)).unwrap().1.to_owned();
    let near = |got: f32, want: f32| (got - want).abs() < 0.5;
    assert_eq!(dist_to_trapezoid_sq(50.0, 50.0, &t), 0.0);
    // Mid-edge projections go through the table reciprocal: close, not exact.
    assert!(near(dist_to_trapezoid_sq(50.0, 110.0, &t), 100.0));
    assert!(near(dist_to_trapezoid_sq(-3.0, 50.0, &t), 9.0));
    // Past a corner: the exact endpoint, not a lerp.
    assert_eq!(dist_to_trapezoid_sq(103.0, 104.0, &t), 25.0);
    // On the top edge: not strictly inside the slab, but on an edge.
    assert!(near(dist_to_trapezoid_sq(50.0, 100.0, &t), 0.0));
    assert!(
        !point_in_trapezoid(50.0, 100.0, &t),
        "the slab test is strict"
    );
    assert!(point_in_trapezoid(0.0, 50.0, &t), "the side test is not");
}

/// The snapped lookup: an exact hit is returned verbatim; a miss within 50 units
/// is projected onto the buffer cell's boundary, the sloped side inset by
/// `0.01f`.
///
/// Fails without the inset (the point lands on `x = 0`), or when an exact hit
/// is projected (the point moves).
#[test]
fn a_point_off_the_mesh_snaps_onto_the_nearest_cell() {
    let m = corridor();
    assert_eq!(
        find_trapezoid_snapped(&m, pt(30.0, 40.0, 0)),
        (pt(30.0, 40.0, 0), Some(TrapId(0)))
    );
    assert_eq!(trapezoid_near(&m, -10.0, 50.0, 0), Some(TrapId(0)));
    assert_eq!(find_trapezoid(&m, -10.0, 50.0, 0), None);
    let inset = 0.01_f32;
    assert_eq!(
        find_trapezoid_snapped(&m, pt(-10.0, 50.0, 0)),
        (pt(inset, 50.0, 0), Some(TrapId(0)))
    );
    // Past the buffer's 50-unit reach: nothing.
    assert_eq!(trapezoid_near(&m, -60.0, 50.0, 0), None);
    assert_eq!(
        find_trapezoid_snapped(&m, pt(-60.0, 50.0, 0)),
        (pt(-60.0, 50.0, 0), None)
    );
}

/// The next-cell point: the away-pointing blend weights are `0.9f` and
/// `0x3DCCCCD0` (0.1000000238), not `0.1f`; the clamp takes `lo` first, so
/// an inverted range yields `hi`.
///
/// Fails with `0.1f` (18.0) or `OpenTyria`'s `fclampf` (10).
#[test]
fn the_entry_point_blend_and_clamp_are_the_clients() {
    let x = find_point_on_next_trap(0.0, 100.0, 7.0, [10.0, 5.0], [90.0, 5.0]);
    assert_eq!(x, [18.000_002, 7.0]);
    let inverted = find_point_on_next_trap(10.0, 5.0, 7.0, [0.0, 0.0], [0.0, 20.0]);
    assert_eq!(inverted, [5.0, 7.0]);
}

// ---- search ------------------------------------------------------------------

/// Hand-derived through the funnel's process and add steps: the funnel
/// closes on the left column's right side at both corners.
///
/// Fails when either `precise_cross` sign test is inverted, or the right column
/// is taken: the corners change.
#[test]
fn a_wall_is_rounded_at_its_corners() {
    let out = find_path(
        &detour(),
        &NONE,
        pt(150.0, 50.0, 0),
        pt(150.0, 250.0, 0),
        SearchLimits::MOVEMENT,
    );
    assert_eq!(
        points(&out),
        vec![(100.0, 100.0, 0), (100.0, 200.0, 0), (150.0, 250.0, 0)]
    );
    let PathOutcome::Found(w) = out else { panic!() };
    assert_eq!(
        w.iter().map(|w| w.trapezoid).collect::<Vec<_>>(),
        vec![Some(TrapId(1)), Some(TrapId(3)), Some(TrapId(3))]
    );
}

/// The mirror image: round the wall's right side, where the **left** bound
/// closes the funnel at both corners.
///
/// Fails when a new left bound is kept to the right of the old one (`c <= 0`
/// for `c >= 0`): the first corner is skipped and the path cuts the wall.
#[test]
fn a_wall_is_rounded_on_its_other_side() {
    let m = map(vec![plane(
        &[
            rect(0.0, 300.0, 0.0, 100.0),
            rect(200.0, 300.0, 100.0, 200.0),
            rect(0.0, 300.0, 200.0, 300.0),
        ],
        &[],
    )]);
    let out = find_path(
        &m,
        &NONE,
        pt(150.0, 50.0, 0),
        pt(150.0, 250.0, 0),
        SearchLimits::MOVEMENT,
    );
    assert_eq!(
        points(&out),
        vec![(200.0, 100.0, 0), (200.0, 200.0, 0), (150.0, 250.0, 0)]
    );
}

/// The "last written" point starts at `(+inf, +inf)`, not the origin, so a
/// path ending at `(0, 0)` on plane 0 keeps its only point.
///
/// Fails with `OpenTyria`'s zeroed start: the path comes back empty.
#[test]
fn a_path_to_the_origin_keeps_its_last_point() {
    let out = find_path(
        &corridor(),
        &NONE,
        pt(50.0, 250.0, 0),
        pt(0.0, 0.0, 0),
        SearchLimits::MOVEMENT,
    );
    assert_eq!(points(&out), vec![(0.0, 0.0, 0)]);
}

/// The source cell is the **buffer** search's and the source point is not
/// moved: a start 10 units off the mesh still paths.
///
/// Fails when the source is located with the exact descent: `SourceOffMesh`.
#[test]
fn a_source_just_off_the_mesh_still_paths() {
    let out = find_path(
        &corridor(),
        &NONE,
        pt(-10.0, 50.0, 0),
        pt(50.0, 250.0, 0),
        SearchLimits::MOVEMENT,
    );
    assert_eq!(points(&out), vec![(50.0, 250.0, 0)]);
}

/// The node add leaves a node alone only when its stored estimate is
/// strictly lower (priorities are `-estimate`).
///
/// Fails with `OpenTyria`'s unconditional overwrite, or `<=` for `<`.
#[test]
fn a_node_is_replaced_unless_its_estimate_is_lower() {
    use super::search::replaces;
    assert!(!replaces(-5.0, 7.0), "worse estimate: kept");
    assert!(replaces(-5.0, 5.0), "equal: replaced");
    assert!(replaces(-5.0, 3.0), "better: replaced");
    assert!(replaces(-5.0, f32::NAN));
}

/// The right column is chosen when it is the short way.
#[test]
fn the_search_takes_the_cheaper_way_round() {
    let out = find_path(
        &detour(),
        &NONE,
        pt(290.0, 50.0, 0),
        pt(290.0, 250.0, 0),
        SearchLimits::MOVEMENT,
    );
    assert_eq!(points(&out), vec![(290.0, 250.0, 0)]);
}

/// The search skips a blocked plane and a `0x4`-flagged portal, and falls
/// back to the straight walk. The walk honours the block — it stops at the
/// portal — but **not** the flag: it walks through onto plane 1.
///
/// Fails when [`BlockedPlanes`] is ignored (search or walk), or the flag is
/// ignored in the search or tested in the walk.
#[test]
fn a_blocked_plane_or_flagged_portal_is_not_crossed() {
    let blocked = BlockedPlanes([1].into_iter().collect());
    let (a, b) = (pt(50.0, 50.0, 0), pt(150.0, 50.0, 1));
    let stopped = walked(&find_path(
        &two_planes(0),
        &blocked,
        a,
        b,
        SearchLimits::MOVEMENT,
    ));
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    assert_eq!(
        (stopped[0].0, stopped[0].2),
        (100.0, 0),
        "at the wall on plane 0"
    );
    let through = walked(&find_path(
        &two_planes(0x4),
        &NONE,
        a,
        b,
        SearchLimits::MOVEMENT,
    ));
    assert!(
        through.iter().any(|p| p.2 == 1),
        "the walk crossed: {through:?}"
    );
    // Blocking the plane you stand on does not stop you leaving it.
    let own = BlockedPlanes([0].into_iter().collect());
    assert!(matches!(
        find_path(&two_planes(0), &own, a, b, SearchLimits::MOVEMENT),
        PathOutcome::Found(_)
    ));
    // Other flag bits are not a block.
    assert!(matches!(
        find_path(&two_planes(0x3), &NONE, a, b, SearchLimits::MOVEMENT),
        PathOutcome::Found(_)
    ));
}

/// Unreachable, but the closest cell reached holds the destination point:
/// the client builds the chain to it, ending on **that cell's** plane.
///
/// Fails without the fallback (`DirectionWalk`), or when it ends on the
/// destination's plane (`OpenTyria`).
#[test]
fn an_unreachable_point_over_a_reached_cell_is_partial() {
    // Plane 1's cell now overlaps plane 0's.
    let mut chunk = two_planes(0).chunk().clone();
    chunk.planes[1] = plane(
        &[rect(0.0, 200.0, 0.0, 100.0)],
        &[PortalSpec {
            cells: vec![0],
            right: false,
            run: vec![0],
            neighbour_plane: 0,
            shared_id: 7,
            flags: 0,
        }],
    );
    let m = PathMap::new(chunk).unwrap();
    let blocked = BlockedPlanes([1].into_iter().collect());
    let out = find_path(
        &m,
        &blocked,
        pt(20.0, 50.0, 0),
        pt(50.0, 50.0, 1),
        SearchLimits::MOVEMENT,
    );
    assert_eq!(
        out,
        PathOutcome::Partial(vec![Waypoint {
            point: pt(50.0, 50.0, 0),
            trapezoid: Some(TrapId(0)),
        }])
    );
}

// ---- malformed / degenerate --------------------------------------------------

#[test]
fn degenerate_inputs_answer_no_path() {
    let m = corridor();
    let l = SearchLimits::MOVEMENT;
    let nan = pt(f32::NAN, 1.0, 0);
    let inf = pt(f32::INFINITY, f32::INFINITY, 0);
    assert_eq!(
        find_path(&m, &NONE, nan, pt(1.0, 1.0, 0), l),
        PathOutcome::NoPath(NoPath::NotFinite)
    );
    assert_eq!(
        find_path(&m, &NONE, pt(1.0, 1.0, 0), inf, l),
        PathOutcome::NoPath(NoPath::NotFinite)
    );
    // More than 50 units off: no source cell.
    assert_eq!(
        find_path(&m, &NONE, pt(-60.0, 1.0, 0), pt(1.0, 1.0, 0), l),
        PathOutcome::NoPath(NoPath::SourceOffMesh)
    );
    // A destination plane that does not exist: no destination cell, so the
    // search exhausts; the source's own cell holds the point on plane 0.
    assert_eq!(
        find_path(&m, &NONE, pt(1.0, 1.0, 0), pt(1.0, 2.0, 9), l),
        PathOutcome::Partial(vec![Waypoint {
            point: pt(1.0, 2.0, 0),
            trapezoid: Some(TrapId(0)),
        }])
    );
    // A chunk with no planes, and a plane with no cells.
    let empty = map(Vec::new());
    assert_eq!(find_trapezoid(&empty, 0.0, 0.0, 0), None);
    let hollow = map(vec![plane(&[], &[])]);
    assert_eq!(find_trapezoid(&hollow, 0.0, 0.0, 0), None);
    assert_eq!(hollow.trapezoid_count(), 0);
    let zero = SearchLimits {
        max_cost: MAX_COST,
        max_count: 0,
    };
    assert_eq!(
        find_path(
            &detour(),
            &NONE,
            pt(150.0, 50.0, 0),
            pt(150.0, 250.0, 0),
            zero
        ),
        PathOutcome::NoPath(NoPath::ZeroCapacity)
    );
}

/// Neighbour and portal indices that name nothing are skipped, not followed.
#[test]
fn out_of_range_links_are_skipped() {
    let mut chunk = corridor().chunk().clone();
    chunk.planes[0].trapezoids[0].neighbours = [99, 1, 77, Trapezoid::NO_NEIGHBOUR];
    chunk.planes[0].trapezoids[1].portals = [40, 41];
    let m = PathMap::new(chunk).unwrap();
    let out = find_path(
        &m,
        &NONE,
        pt(50.0, 50.0, 0),
        pt(50.0, 250.0, 0),
        SearchLimits::MOVEMENT,
    );
    assert_eq!(points(&out), vec![(50.0, 250.0, 0)]);
}

/// Portals in a loop, and one onto its own plane: the closed set ends the
/// search.
#[test]
fn portal_cycles_terminate() {
    let spec = |plane_to, id, right| PortalSpec {
        cells: vec![0],
        right,
        run: vec![0],
        neighbour_plane: plane_to,
        shared_id: id,
        flags: 0,
    };
    let m = map(vec![
        plane(
            &[rect(0.0, 100.0, 0.0, 100.0)],
            &[spec(1, 1, true), spec(1, 2, false)],
        ),
        plane(
            &[rect(100.0, 200.0, 0.0, 100.0)],
            &[spec(0, 1, false), spec(0, 2, true)],
        ),
        plane(
            &[rect(500.0, 600.0, 0.0, 100.0)],
            &[spec(2, 3, true), spec(2, 4, false)],
        ),
    ]);
    // Two pairs between 0 and 1; plane 2's portals lead to themselves under
    // two keys and find no partner.
    assert_eq!((m.pairing().paired, m.pairing().unpaired), (4, 2));
    let out = find_path(
        &m,
        &NONE,
        pt(50.0, 50.0, 0),
        pt(550.0, 50.0, 2),
        SearchLimits::MOVEMENT,
    );
    assert!(
        !matches!(out, PathOutcome::Found(_) | PathOutcome::Partial(_)),
        "{out:?}"
    );
}

/// A pairing key inserted twice, or a partner already paired, refuses the map
/// (the client's rule for a duplicate key is unknown and retail has none; a
/// taken partner is one the client refuses).
///
/// Fails when the first key (or the last) is kept and the map built anyway.
#[test]
fn an_ambiguous_pairing_refuses_the_map() {
    let spec = |to, id, right| PortalSpec {
        cells: vec![0],
        right,
        run: vec![0],
        neighbour_plane: to,
        shared_id: id,
        flags: 0,
    };
    let duplicate = PathMap::new(PathChunk {
        sequence: 0,
        planes: vec![
            plane(
                &[rect(0.0, 100.0, 0.0, 100.0)],
                &[spec(1, 5, true), spec(1, 5, false)],
            ),
            plane(&[rect(100.0, 200.0, 0.0, 100.0)], &[]),
        ],
        obstacles: ObstacleGrid::default(),
        checksum: 0,
        checksum_flag: false,
        consumed_bytes: 0,
    });
    assert_eq!(
        duplicate.err(),
        Some(PathMapError::DuplicateKey { plane: 0, index: 1 })
    );
    let taken = PathMap::new(PathChunk {
        sequence: 0,
        planes: vec![
            plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[spec(1, 5, true)]),
            plane(&[rect(100.0, 200.0, 0.0, 100.0)], &[spec(0, 5, false)]),
            plane(&[rect(200.0, 300.0, 0.0, 100.0)], &[spec(0, 5, false)]),
        ],
        obstacles: ObstacleGrid::default(),
        checksum: 0,
        checksum_flag: false,
        consumed_bytes: 0,
    });
    assert_eq!(
        taken.err(),
        Some(PathMapError::PartnerTaken { plane: 2, index: 0 })
    );
    // One unpaired portal is not ambiguous: it builds and is counted.
    let lone = map(vec![
        plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[spec(1, 6, true)]),
        plane(&[rect(100.0, 200.0, 0.0, 100.0)], &[]),
    ]);
    assert_eq!((lone.pairing().paired, lone.pairing().unpaired), (0, 1));
}

// ---- heap --------------------------------------------------------------------

fn node(prio: f32) -> Node {
    Node {
        closed: false,
        cost: 0.0,
        prio,
        slot: None,
        pos: [0.0; 2],
        plane: 0,
        trap: TrapId(0),
        next: None,
    }
}

/// Pops the whole queue, top first.
fn drain(q: &mut PathQueue, nodes: &mut HashMap<u32, Node>) -> Vec<u32> {
    std::iter::from_fn(|| {
        let top = q.top()?;
        q.remove(nodes, 0);
        Some(top)
    })
    .collect()
}

/// `Enqueue` stops at an equal parent and `Remove` sinks past equal
/// children, so equal estimates leave in arrival order.
///
/// Fails with `OpenTyria`'s heap (`<` for `<=`): they leave last-in first.
#[test]
fn queue_ties_leave_in_the_client_order() {
    let mut nodes: HashMap<u32, Node> = (1..=3).map(|id| (id, node(-1.0))).collect();
    let mut q = PathQueue::new(8);
    for id in [1, 2, 3] {
        assert!(q.enqueue(&mut nodes, id));
    }
    assert_eq!(drain(&mut q, &mut nodes), vec![1, 2, 3]);
}

/// The client's NaN rules, where a NaN reaches a compare only through NaN
/// geometry: a NaN priority does not rise; a NaN entry
/// coordinate is not clamped; a NaN top takes the partner's
/// corner.
///
/// Fails with `p <= parent`, `v <= hi` or `next.YT <= cur.YT`.
#[test]
fn nan_takes_the_clients_branches() {
    let mut nodes: HashMap<u32, Node> = [(1, node(5.0)), (2, node(f32::NAN))].into();
    let mut q = PathQueue::new(8);
    for id in [1, 2] {
        assert!(q.enqueue(&mut nodes, id));
    }
    assert_eq!(drain(&mut q, &mut nodes).first(), Some(&1));
    let entry = find_point_on_next_trap(0.0, 100.0, 100.0, [f32::NAN, 50.0], [80.0, 50.0]);
    assert!(entry[0].is_nan(), "{entry:?}");
    let cur = map(vec![plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[])]);
    let cur = *cur.trapezoid(TrapId(0)).unwrap().1;
    let mut next = cur;
    next.y_top = f32::NAN;
    next.x_top_left = 7.0;
    let (top, _) = super::search::portal_edge(&cur, &next, super::search::Side::Right);
    assert_eq!(top[0], 7.0);
    assert!(top[1].is_nan());
}

/// Highest priority (lowest estimate) first; each node knows its slot; a
/// removal from the middle keeps the order; the cap refuses.
#[test]
fn queue_orders_tracks_slots_and_refuses_past_its_cap() {
    let mut nodes = HashMap::new();
    let mut q = PathQueue::new(64);
    let mut x = 12_345_u32;
    for id in 0..64 {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        nodes.insert(id, node(-f32::from(u16::try_from(x >> 20).unwrap_or(0))));
        assert!(q.enqueue(&mut nodes, id));
    }
    nodes.insert(99, node(0.0));
    assert!(!q.enqueue(&mut nodes, 99), "the 65th entry");
    assert_eq!(q.len(), 64);
    for (&id, n) in &nodes {
        if id != 99 {
            assert!(n.slot.is_some(), "node {id} lost its slot");
        }
    }
    let middle = nodes[&17].slot.unwrap();
    q.remove(&mut nodes, middle);
    assert_eq!(nodes[&17].slot, None);
    let order = drain(&mut q, &mut nodes);
    assert_eq!(order.len(), 63);
    assert!(!order.contains(&17));
    let prios: Vec<f32> = order.iter().map(|id| nodes[id].prio).collect();
    assert!(prios.windows(2).all(|w| w[0] >= w[1]), "{prios:?}");
}

// ---- range -------------------------------------------------------------------

#[test]
fn range_within_a_unit_is_the_table_root() {
    let q = PathQuery {
        map: &corridor(),
        blocked: &NONE,
    };
    let d = q.path_distance(pt(10.0, 10.0, 0), pt(10.5, 10.0, 0), 25.0);
    assert_eq!(d, eden_compat::table_sqrt(0.25));
    // Within a unit on one plane the line is taken even through a wall: two
    // columns 0.7 apart, joined only far below.
    let m = map(vec![plane(
        &[
            rect(0.0, 200.0, 0.0, 10.0),
            rect(0.0, 100.0, 10.0, 100.0),
            rect(100.5, 200.0, 10.0, 100.0),
        ],
        &[],
    )]);
    let q = PathQuery {
        map: &m,
        blocked: &NONE,
    };
    let dx = 100.6_f32 - 99.9;
    assert_eq!(
        q.path_distance(pt(99.9, 90.0, 0), pt(100.6, 90.0, 0), 25.0),
        eden_compat::table_sqrt(dx * dx),
        "an always-search version answers the cap of 26"
    );
}

/// Hand-derived: from the higher `y`, the legs
/// `(150,250)→(100,200)→(100,100)→(150,50)` through the table root.
#[test]
fn range_sums_the_path_legs_and_is_symmetric() {
    let m = detour();
    let (a, b) = (pt(150.0, 50.0, 0), pt(150.0, 250.0, 0));
    let d = path_calc_range(&m, &NONE, a, b, 1000.0, false);
    let leg = eden_compat::table_sqrt(5000.0);
    let expected = (leg + eden_compat::table_sqrt(10_000.0)) + leg;
    assert_eq!(d, expected);
    assert_eq!(path_calc_range(&m, &NONE, b, a, 1000.0, false), d);
    // `direct` ignores the wall.
    assert_eq!(
        path_calc_range(&m, &NONE, a, b, 1000.0, true),
        eden_compat::table_sqrt(40_000.0)
    );
}

/// Fails without the cap, or when no path returns the straight line.
#[test]
fn range_caps_at_range_plus_one() {
    let m = detour();
    let far = path_calc_range(
        &m,
        &NONE,
        pt(150.0, 50.0, 0),
        pt(150.0, 250.0, 0),
        25.0,
        false,
    );
    assert_eq!(far, 26.0, "path longer than the range");
    let wall = path_calc_range(
        &m,
        &NONE,
        pt(150.0, 50.0, 0),
        pt(150.0, 150.0, 0),
        25.0,
        false,
    );
    assert_eq!(wall, 26.0, "no path");
    let nan = path_calc_range(
        &m,
        &NONE,
        pt(f32::NAN, 0.0, 0),
        pt(1.0, 1.0, 0),
        25.0,
        false,
    );
    assert_eq!(nan, 26.0);
    // Across planes even within a unit: a search (from the higher plane),
    // not the straight line.
    let q = PathQuery {
        map: &two_planes(0),
        blocked: &NONE,
    };
    let half = eden_compat::table_sqrt(0.25);
    assert_eq!(
        q.path_distance(pt(99.5, 50.0, 0), pt(100.5, 50.0, 1), 25.0),
        half + half
    );
    // Blocked: the search's fallback walks at the destination, stops at the
    // blocked portal, and the range sums that walk like a path.
    let blocked = BlockedPlanes([0].into_iter().collect());
    let q = PathQuery {
        map: &two_planes(0),
        blocked: &blocked,
    };
    assert_eq!(
        q.path_distance(pt(99.5, 50.0, 0), pt(100.5, 50.0, 1), 25.0),
        half + half
    );
}

/// A NaN `d²` searches (an unordered compare is not "within"), and the
/// search refuses a non-finite point,
/// so the answer is the cap. The range is huge so that the straight branch
/// would show: the table root of a NaN is finite (its bits index the table),
/// far below this cap.
///
/// Fails with `!(d² > 1)`: a NaN takes the straight branch and answers the
/// table root of NaN.
#[test]
fn a_nan_square_searches_and_answers_the_cap() {
    let m = detour();
    let range = 1.0e30_f32;
    let cap = range + RANGE_CAP_MARGIN;
    assert!(
        eden_compat::table_sqrt(f32::NAN) < cap,
        "the straight branch would show"
    );
    for (a, b) in [
        (pt(f32::NAN, 0.0, 0), pt(1.0, 1.0, 0)),
        (pt(f32::INFINITY, 1.0, 0), pt(f32::INFINITY, 1.0, 0)),
    ] {
        assert_eq!(path_calc_range(&m, &NONE, a, b, range, false), cap);
    }
}

/// The search runs from the higher `y` (then the higher plane first), so
/// the answer is the same either way round — and it is the client's
/// direction's answer: from `Q`, the off-mesh `P` is snapped to `P'` and the
/// sum adds `|P − P'|` (≈ 10.01 + 206.15); from `P` it would be the straight
/// ≈ 208.8.
///
/// Fails when the arguments' order is kept: `range(P, Q)` comes out ≈ 208.8.
#[test]
fn range_is_symmetric_and_runs_from_the_higher_point() {
    let m = corridor();
    let (p, q) = (pt(-10.0, 50.0, 0), pt(50.0, 250.0, 0));
    let d = path_calc_range(&m, &NONE, p, q, 1000.0, false);
    assert_eq!(d, path_calc_range(&m, &NONE, q, p, 1000.0, false));
    assert!(d > 214.0 && d < 218.0, "{d}");
}

/// `StraightLine` keeps the world model's old squared test exactly.
#[test]
fn straight_line_matches_the_squared_test() {
    let s = StraightLine;
    let o = pt(0.0, 0.0, 0);
    assert_eq!(s.path_distance(o, pt(15.0, 20.0, 0), 25.0), 25.0);
    assert_eq!(s.path_distance(o, pt(15.0, 20.001, 0), 25.0), 26.0);
    assert_eq!(s.path_distance(o, pt(f32::NAN, 0.0, 0), 25.0), 26.0);
    assert_eq!(s.path_distance(o, pt(3.0, 4.0, 7), 25.0), 5.0);
}
