//! The graph's points on synthetic maps. Each rule's test names the change that makes it
//! fail. Maps come from `pathing`'s builder (one copy); portals and links the builder does
//! not make are added to its `Plane` here.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]
#![allow(
    clippy::float_cmp,
    reason = "expected positions are min/max of input floats, exact by construction"
)]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    reason = "fixture coordinates and small counts"
)]

use eden_assets::map::{Plane, Portal, Trapezoid};

use super::*;
use crate::testing::{Cell, map, plane, rect};

/// Adds a portal on `cell`'s left (or right) edge whose run is `run` in
/// `neighbour_plane`.
fn add_portal(
    p: &mut Plane,
    cell: usize,
    right: bool,
    run: &[u32],
    neighbour_plane: u16,
    shared_id: u16,
    flags: u8,
) {
    let index = u16::try_from(p.portals.len()).unwrap();
    p.portals.push(Portal {
        trapezoid_start: u16::try_from(p.portal_trapezoids.len()).unwrap(),
        trapezoid_count: u16::try_from(run.len()).unwrap(),
        neighbour_plane,
        shared_id,
        flags,
    });
    p.portal_trapezoids.extend_from_slice(run);
    p.trapezoids[cell].portals[usize::from(right)] = index;
}

/// One plane of `cells`, its links replaced by `links` (`[above0, above1,
/// below0, below1]` per cell, `None` for no link).
fn linked(cells: &[Cell], links: &[[Option<u32>; 4]]) -> Plane {
    let mut p = plane(cells, &[]);
    for (t, l) in p.trapezoids.iter_mut().zip(links) {
        t.neighbours = l.map(|n| n.unwrap_or(Trapezoid::NO_NEIGHBOUR));
    }
    p
}

fn positions(set: &PointSet) -> Vec<([f32; 2], bool)> {
    (0..u32::try_from(set.len()).unwrap())
        .map(|p| (set.pos(p).unwrap(), set.is_viable(p)))
        .collect()
}

// ---- assertion ---------------------------------------------------------------

/// Two stacked rectangles share their whole edge: one pair, its ends on the
/// straight walls, neither viable; portals `[0, 1]` and `[1, 0]`.
#[test]
fn two_stacked_cells_make_one_pair() {
    let m = map(vec![plane(
        &[rect(0.0, 100.0, 0.0, 100.0), rect(0.0, 100.0, 100.0, 200.0)],
        &[],
    )]);
    let set = PointSet::build(&m).unwrap();
    assert_eq!(
        positions(&set),
        vec![([0.0, 100.0], false), ([100.0, 100.0], false)]
    );
    assert_eq!(set.viable_count(), 0);
    assert_eq!(set.portal_count(), 2);
    assert_eq!(set.portal_points(0), Some([0, 1]));
    assert_eq!(set.portal_points(1), Some([1, 0]));
    assert_eq!(set.portal_other(0), Some(1));
    assert_eq!(set.portal_trap(0), Some(TrapId(0)));
    assert_eq!(set.portal_trap(1), Some(TrapId(1)));
    assert_eq!(set.point_portals(1), Some([0, 1]));
}

/// An L: the upper cell is narrower, so its right end is a reflex corner
/// (viable) and the left end a straight wall (not).
///
/// Fails when `linkTrapezoids`' `XTR < XBR || XTR > XBR` arm is `false` (one
/// viability sign): point 1 is not viable.
#[test]
fn an_l_makes_the_reflex_corner_viable() {
    let m = map(vec![plane(
        &[rect(0.0, 200.0, 0.0, 100.0), rect(0.0, 100.0, 100.0, 200.0)],
        &[],
    )]);
    let set = PointSet::build(&m).unwrap();
    assert_eq!(
        positions(&set),
        vec![([0.0, 100.0], false), ([100.0, 100.0], true)]
    );
}

/// Equal corners decide by the cross product: a wall bent into the room is
/// viable, one bent out is not unless a portal edge meets it.
///
/// Fails when `Cross(dtl, dbl) > tolerance` is flipped to `<` (the first
/// assert).
#[test]
fn equal_corners_decide_by_the_cross_product() {
    // (xbl, xbr, yb, xtl, xtr, yt)
    let reflex = map(vec![plane(
        &[
            (0.0, 100.0, 0.0, 10.0, 100.0, 100.0),
            (10.0, 100.0, 100.0, 0.0, 100.0, 200.0),
        ],
        &[],
    )]);
    let set = PointSet::build(&reflex).unwrap();
    assert_eq!(
        positions(&set),
        vec![([10.0, 100.0], true), ([100.0, 100.0], false)]
    );

    let concave = |portal: bool| {
        let mut p = plane(
            &[
                (10.0, 100.0, 0.0, 0.0, 100.0, 100.0),
                (0.0, 100.0, 100.0, 10.0, 100.0, 200.0),
            ],
            &[],
        );
        if portal {
            // Unpaired: it only marks the edge.
            add_portal(&mut p, 0, false, &[0], 9, 1, 0);
        }
        PointSet::build(&map(vec![p])).unwrap()
    };
    assert!(!concave(false).is_viable(0));
    assert!(concave(true).is_viable(0));
}

/// A zero-height cell between two cells is walked through: the outer two
/// pair, and the sliver pairs with nothing.
///
/// Fails when degenerate cells are returned as neighbours instead of walked
/// (`ProcessTrapezoid`'s first arm): no pair at y 100 from x 50 to 100.
#[test]
fn a_zero_height_cell_is_walked_through() {
    let p = linked(
        &[
            rect(0.0, 100.0, 0.0, 100.0),
            (0.0, 200.0, 100.0, 0.0, 200.0, 100.0),
            rect(50.0, 150.0, 100.0, 200.0),
        ],
        &[
            [Some(1), None, None, None],
            [Some(2), None, Some(0), None],
            [None, None, Some(1), None],
        ],
    );
    let set = PointSet::build(&map(vec![p])).unwrap();
    assert_eq!(
        positions(&set),
        vec![([50.0, 100.0], true), ([100.0, 100.0], true)]
    );
    assert_eq!(set.portal_trap(0), Some(TrapId(0)));
    assert_eq!(set.portal_trap(1), Some(TrapId(2)));
    assert_eq!(set.trap_portals(TrapId(1)), Vec::<u32>::new());
}

/// Plane 0 x 0..100 with a right portal into plane 1 x 100..200; `flags`
/// on plane 0's portal.
fn two_planes(flags: u8) -> crate::PathMap {
    let mut p0 = plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[]);
    add_portal(&mut p0, 0, true, &[0], 1, 7, flags);
    let mut p1 = plane(&[rect(100.0, 200.0, 0.0, 100.0)], &[]);
    add_portal(&mut p1, 0, false, &[0], 0, 7, 0);
    map(vec![p0, p1])
}

/// A cross-plane portal pairs its two cells; each side carries its own layer,
/// and both ends are viable (the layers differ).
///
/// Fails when portal neighbours are labelled with the walk's layer instead of
/// the partner's plane: portal 1's layer is 0.
#[test]
fn a_cross_plane_portal_pairs_both_layers() {
    let set = PointSet::build(&two_planes(0)).unwrap();
    assert_eq!(
        positions(&set),
        vec![([100.0, 100.0], true), ([100.0, 0.0], true)]
    );
    assert_eq!(set.portal_layer(0), Some(0));
    assert_eq!(set.portal_layer(1), Some(1));
    assert_eq!(set.portal_trap(1), Some(TrapId(1)));
}

/// The skip flag is read on the source-side portal. Plane 0's portal is
/// flagged, so plane 0's walk stops there and the pair is made from plane 1's
/// side (its cell owns portal 0).
///
/// Fails when the flag is read on the partner (GWToolbox): the pair is made
/// from plane 0's side.
#[test]
fn the_skip_flag_is_read_on_the_source_portal() {
    let set = PointSet::build(&two_planes(crate::PORTAL_FLAG_SKIP)).unwrap();
    assert_eq!(set.portal_count(), 2);
    assert_eq!(set.portal_trap(0), Some(TrapId(1)));
    assert_eq!(set.portal_layer(0), Some(1));
}

/// Ids follow GWToolbox's order: pairs by first cell, then list order; a
/// cell's portals in creation order.
///
/// Fails when each pair is linked at its later cell (skip on `n.trap > id`):
/// portal 0 is on cell 1.
#[test]
fn ids_follow_the_reference_order() {
    let m = map(vec![plane(
        &[
            rect(0.0, 100.0, 0.0, 100.0),
            rect(0.0, 100.0, 100.0, 200.0),
            rect(0.0, 100.0, 200.0, 300.0),
        ],
        &[],
    )]);
    let set = PointSet::build(&m).unwrap();
    let traps: Vec<u32> = (0..4).map(|i| set.portal_trap(i).unwrap().0).collect();
    assert_eq!(traps, vec![0, 1, 1, 2]);
    assert_eq!(set.trap_portals(TrapId(1)), &[1, 2]);
    assert_eq!(set.pos(2), Some([0.0, 200.0]));
}

// ---- adversarial -------------------------------------------------------------

/// A shared edge shorter than [`LINK_TOLERANCE`] makes no pair.
///
/// Fails when the tolerance test is dropped: one pair.
#[test]
fn a_shared_edge_under_the_tolerance_makes_no_pair() {
    let m = map(vec![plane(
        &[
            rect(0.0, 100.0, 0.0, 100.0),
            rect(99.95, 200.0, 100.0, 200.0),
        ],
        &[],
    )]);
    assert!(PointSet::build(&m).unwrap().is_empty());
}

/// NaN and infinite coordinates: no panic and no pair (GWToolbox would emit
/// one with finite ends for each of these).
///
/// Fails when the `finite` guard in `link_trapezoids` is dropped: two points.
#[test]
fn non_finite_cells_make_no_pair() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let m = map(vec![plane(
            &[
                rect(0.0, 100.0, 0.0, 100.0),
                (0.0, 100.0, 100.0, 0.0, 100.0, 200.0),
            ],
            &[],
        )]);
        let mut m_cells = m.chunk().planes.clone();
        m_cells[0].trapezoids[1].x_top_right = bad;
        let set = PointSet::build(&map(m_cells)).unwrap();
        assert!(set.is_empty(), "{bad}");
    }
}

#[test]
fn a_map_with_no_planes_is_empty() {
    let set = PointSet::build(&map(Vec::new())).unwrap();
    assert!(set.is_empty());
    assert_eq!(set.viable_count(), 0);
    assert_eq!(set.trap_portals(TrapId(0)), Vec::<u32>::new());
}

/// Cells that touch but carry no links pair with nothing: adjacency comes
/// from the links, never from geometry.
#[test]
fn cells_without_links_make_no_pair() {
    let p = linked(
        &[rect(0.0, 100.0, 0.0, 100.0), rect(0.0, 100.0, 100.0, 200.0)],
        &[[None; 4], [None; 4]],
    );
    assert!(PointSet::build(&map(vec![p])).unwrap().is_empty());
}

/// 189 planes (the retail maximum), chained by portals: 188 pairs, every end
/// viable, the last layer carried.
#[test]
fn the_retail_maximum_of_planes_builds() {
    const PLANES: u16 = 189;
    let planes = (0..PLANES)
        .map(|i| {
            let x = f32::from(i) * 100.0;
            let mut p = plane(&[rect(x, x + 100.0, 0.0, 100.0)], &[]);
            if i > 0 {
                add_portal(&mut p, 0, false, &[0], i - 1, i - 1, 0);
            }
            if i + 1 < PLANES {
                add_portal(&mut p, 0, true, &[0], i + 1, i, 0);
            }
            p
        })
        .collect();
    let set = PointSet::build(&map(planes)).unwrap();
    assert_eq!(set.len(), 2 * 188);
    assert_eq!(set.viable_count(), 2 * 188);
    assert_eq!(set.portal_layer(2 * 188 - 1), Some(188));
}
