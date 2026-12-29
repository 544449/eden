//! Hand-built fixtures. Literal values are spelled out on purpose where they
//! pin a result.
//!
//! The coordinates are small integers and one-operation results, so rounding
//! does not affect them.

use eden_assets::map::{NodeRef, SinkNode, XNode, YNode};

use super::*;

/// A cell as `T(XTL, XTR, YT, XBL, XBR, YB)`.
fn t(xtl: f32, xtr: f32, yt: f32, xbl: f32, xbr: f32, yb: f32) -> Trapezoid {
    Trapezoid {
        neighbours: [Trapezoid::NO_NEIGHBOUR; 4],
        portals: [Trapezoid::NO_PORTAL; 2],
        x_top_left: xtl,
        x_top_right: xtr,
        y_top: yt,
        x_bottom_left: xbl,
        x_bottom_right: xbr,
        y_bottom: yb,
    }
}

fn bare(trapezoids: Vec<Trapezoid>, root: NodeRef) -> Plane {
    Plane {
        binding: None,
        root,
        polys: Vec::new(),
        trapezoids,
        x_nodes: Vec::new(),
        y_nodes: Vec::new(),
        sink_nodes: Vec::new(),
        portal_trapezoids: Vec::new(),
        portals: Vec::new(),
    }
}

/// Two stacked cells, one Y-node; the NaN rules.
#[test]
fn y_node_ties_and_nan() {
    let mut p = bare(
        vec![
            t(0.0, 100.0, 100.0, 0.0, 100.0, 0.0),
            t(0.0, 100.0, 200.0, 0.0, 100.0, 100.0),
        ],
        NodeRef::Y(0),
    );
    p.trapezoids[0].neighbours[0] = 1;
    p.trapezoids[1].neighbours[2] = 0;
    p.y_nodes = vec![YNode {
        pos: [50.0, 100.0],
        above: Some(NodeRef::Sink(1)),
        below: Some(NodeRef::Sink(0)),
    }];
    p.sink_nodes = vec![SinkNode { trapezoid: 0 }, SinkNode { trapezoid: 1 }];
    let m = map(vec![p]);
    let at = |x, y| find_trapezoid(&m, x, y, 0);
    assert_eq!(at(50.0, 150.0), Some(TrapId(1)));
    assert_eq!(at(50.0, 50.0), Some(TrapId(0)));
    assert_eq!(at(50.0, 100.0), Some(TrapId(1)), "tie: above popped first");
    assert_eq!(at(60.0, 100.0), Some(TrapId(1)));
    assert_eq!(at(40.0, 100.0), Some(TrapId(0)));
    assert_eq!(at(f32::NAN, 100.0), Some(TrapId(0)), "dx NaN: below only");
    assert_eq!(
        at(50.0, f32::NAN),
        Some(TrapId(1)),
        "dy NaN: the tie branch"
    );
    assert_eq!(find_trapezoid(&m, 50.0, 50.0, 1), None);
}

/// The buffer search and the snap over one cell and a four-node DAG.
///
/// Fails without the inset (99.99 becomes 100), with `< 2500` as `<=` (150,50
/// is found), or when the best is answered at the cap.
#[test]
fn tolerant_location_table() {
    let mut p = bare(vec![t(0.0, 100.0, 100.0, 0.0, 100.0, 0.0)], NodeRef::Y(0));
    p.y_nodes = vec![
        YNode {
            pos: [0.0, 100.0],
            above: None,
            below: Some(NodeRef::Y(1)),
        },
        YNode {
            pos: [0.0, 0.0],
            above: Some(NodeRef::X(0)),
            below: None,
        },
    ];
    p.x_nodes = vec![
        XNode {
            pos: [0.0, 0.0],
            dir: [0.0, -1.0],
            left: None,
            right: Some(NodeRef::X(1)),
        },
        XNode {
            pos: [100.0, 0.0],
            dir: [0.0, -1.0],
            left: Some(NodeRef::Sink(0)),
            right: None,
        },
    ];
    p.sink_nodes = vec![SinkNode { trapezoid: 0 }];
    let m = map(vec![p]);
    let cell = m.trapezoid(TrapId(0)).unwrap().1.to_owned();
    let snap = |x, y| find_trapezoid_snapped(&m, pt(x, y, 0));
    let buf = |x, y| trapezoid_near(&m, x, y, 0);

    assert_eq!(find_trapezoid(&m, 110.0, 50.0, 0), None);
    assert_eq!(buf(110.0, 50.0), Some(TrapId(0)));
    assert_eq!(dist_to_trapezoid_sq(110.0, 50.0, &cell), 100.0);
    assert_eq!(
        snap(110.0, 50.0),
        (pt(f32::from_bits(0x42C7_FAE1), 50.0, 0), Some(TrapId(0)))
    );

    assert_eq!(buf(160.0, 50.0), None);
    assert_eq!(snap(160.0, 50.0), (pt(160.0, 50.0, 0), None));
    assert_eq!(buf(150.0, 50.0), None, "d² = 2500 is not < 2500");
    assert_eq!(buf(140.0, 140.0), None);

    assert_eq!(buf(-10.0, -10.0), Some(TrapId(0)));
    assert_eq!(dist_to_trapezoid_sq(-10.0, -10.0, &cell), 200.0);
    assert_eq!(snap(-10.0, -10.0), (pt(0.0, 0.0, 0), Some(TrapId(0))));

    assert_eq!(buf(50.0, 140.0), Some(TrapId(0)));
    assert_eq!(dist_to_trapezoid_sq(50.0, 140.0, &cell), 1600.0);
    assert_eq!(snap(50.0, 140.0), (pt(50.0, 100.0, 0), Some(TrapId(0))));
}

/// Three cells, the middle one shifted right.
fn shifted_column() -> PathMap {
    map(vec![plane(
        &[
            rect(0.0, 100.0, 0.0, 100.0),
            rect(50.0, 150.0, 100.0, 200.0),
            rect(0.0, 100.0, 200.0, 300.0),
        ],
        &[],
    )])
}

fn limits(max_cost: f32, max_count: usize) -> SearchLimits {
    SearchLimits {
        max_cost,
        max_count,
    }
}

fn with_traps(outcome: &PathOutcome) -> Vec<(f32, f32, u32, u32)> {
    match outcome {
        PathOutcome::Found(w) | PathOutcome::Partial(w) | PathOutcome::Walked(w) => w
            .iter()
            .map(|w| {
                let trap = w.trapezoid.map_or(u32::MAX, |t| t.0);
                (w.point.x, w.point.y, w.point.plane, trap)
            })
            .collect(),
        PathOutcome::NoPath(why) => panic!("no path: {why:?}"),
    }
}

/// Paths over the shifted column.
#[test]
fn paths_on_the_shifted_column() {
    let m = shifted_column();
    let (a, b) = (pt(10.0, 50.0, 0), pt(10.0, 250.0, 0));
    let whole = find_path(&m, &NONE, a, b, limits(10_000.0, 9));
    assert_eq!(
        with_traps(&whole),
        vec![
            (50.0, 100.0, 0, 1),
            (50.0, 200.0, 0, 2),
            (10.0, 250.0, 0, 2)
        ]
    );
    let truncated = find_path(&m, &NONE, a, b, limits(10_000.0, 2));
    assert_eq!(
        with_traps(&truncated),
        vec![(50.0, 100.0, 0, 1), (50.0, 200.0, 0, 2)],
        "silent truncation, destination dropped"
    );
    let over_budget = find_path(&m, &NONE, a, b, limits(150.0, 9));
    // Over budget: the fallback walks up to the wall at `y = 100`; the axis
    // snap tilts a vertical direction to `(0.001, 0x3F7FFFEF)`, so the 50-unit
    // walk drifts 0.05 right.
    assert!(
        matches!(over_budget, PathOutcome::Walked(_)),
        "{over_budget:?}"
    );
    assert_eq!(with_traps(&over_budget), vec![(10.05, 100.0, 0, 0)]);
    let direct = find_path(&m, &NONE, a, pt(90.0, 20.0, 0), limits(10_000.0, 9));
    assert_eq!(with_traps(&direct), vec![(90.0, 20.0, 0, 0)]);
    let past_end = find_path(&m, &NONE, a, pt(10.0, 305.0, 0), limits(10_000.0, 9));
    assert_eq!(
        with_traps(&past_end),
        vec![
            (50.0, 100.0, 0, 1),
            (50.0, 200.0, 0, 2),
            (10.0, 300.0, 0, 2)
        ],
        "the last point is the snapped destination"
    );
}

/// Equal `f` offers — the second replaces the parent, so the route goes by T2.
/// `OpenTyria` goes by T1.
///
/// Fails when the node add rejects an equal `f` (the T1 route), or with the
/// `OpenTyria` heap ties.
#[test]
fn an_equal_offer_replaces_the_parent() {
    let m = map(vec![plane(
        &[
            rect(0.0, 200.0, 0.0, 100.0),
            rect(0.0, 90.0, 100.0, 200.0),
            rect(110.0, 200.0, 100.0, 200.0),
            rect(0.0, 200.0, 200.0, 300.0),
        ],
        &[],
    )]);
    let out = find_path(
        &m,
        &NONE,
        pt(100.0, 50.0, 0),
        pt(100.0, 250.0, 0),
        limits(10_000.0, 9),
    );
    assert_eq!(
        with_traps(&out),
        vec![
            (110.0, 100.0, 0, 2),
            (110.0, 200.0, 0, 3),
            (100.0, 250.0, 0, 3)
        ]
    );
}

fn two_planes(blocked: bool) -> (PathMap, BlockedPlanes) {
    let spec = |right, to| PortalSpec {
        cells: vec![0],
        right,
        run: vec![0],
        neighbour_plane: to,
        shared_id: 1,
        flags: 0,
    };
    let m = map(vec![
        plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[spec(true, 1)]),
        plane(&[rect(100.0, 200.0, 20.0, 80.0)], &[spec(false, 0)]),
    ]);
    let set = if blocked {
        [1].into_iter().collect()
    } else {
        std::collections::BTreeSet::default()
    };
    (m, BlockedPlanes(set))
}

/// Across a portal (entry `t2 = 1/6`), then with plane 1 closed.
#[test]
fn across_a_portal_and_closed() {
    let (m, open) = two_planes(false);
    let out = find_path(
        &m,
        &open,
        pt(50.0, 90.0, 0),
        pt(150.0, 50.0, 1),
        limits(10_000.0, 9),
    );
    assert_eq!(
        with_traps(&out),
        vec![(100.0, 70.0, 1, 1), (150.0, 50.0, 1, 1)]
    );
    let (m, closed) = two_planes(true);
    let out = find_path(
        &m,
        &closed,
        pt(50.0, 90.0, 0),
        pt(150.0, 50.0, 1),
        limits(10_000.0, 9),
    );
    // Closed: the fallback walks at the destination and stops at the portal.
    assert!(matches!(out, PathOutcome::Walked(_)), "{out:?}");
    let walked = with_traps(&out);
    assert_eq!(walked.len(), 1);
    assert_eq!((walked[0].0, walked[0].2), (100.0, 0));
}

/// A U-turn; `src.y == dst.y` takes the blend (entry (22, 100)).
///
/// Fails with `0.1f` for the blend weight.
#[test]
fn a_u_turn() {
    let m = map(vec![plane(
        &[
            rect(0.0, 40.0, 0.0, 100.0),
            rect(0.0, 100.0, 100.0, 200.0),
            rect(60.0, 100.0, 0.0, 100.0),
        ],
        &[],
    )]);
    let out = find_path(
        &m,
        &NONE,
        pt(20.0, 50.0, 0),
        pt(80.0, 50.0, 0),
        limits(10_000.0, 9),
    );
    assert_eq!(
        with_traps(&out),
        vec![(40.0, 100.0, 0, 1), (60.0, 100.0, 0, 2), (80.0, 50.0, 0, 2)]
    );
    // The entry point itself: 40·0x3DCCCCD0 + 20·0.9f.
    let entry = find_point_on_next_trap(0.0, 40.0, 100.0, [20.0, 50.0], [80.0, 50.0]);
    assert_eq!(entry, [22.0, 100.0]);
}

/// The entry point is `f32((dst.x − cur.x) · t)` then `+ cur.x`,
/// each rounded, not one `f64` expression rounded once. The inputs are chosen
/// so the two models differ.
///
/// Fails with the `f64`-intermediate model.
#[test]
#[allow(
    clippy::cast_possible_truncation,
    reason = "the f64 model, spelled out"
)]
fn the_entry_point_rounds_every_operation_to_f32() {
    let (here, dst) = ([-1.0_f32, 0.0], [2.0_f32, 3.0]);
    let t = 1.0 * eden_compat::table_inv(3.0);
    let per_op = 3.0 * t + -1.0;
    let once = (3.0 * f64::from(t) - 1.0) as f32;
    assert_ne!(
        per_op.to_bits(),
        once.to_bits(),
        "the case must discriminate"
    );
    let got = find_point_on_next_trap(-100.0, 100.0, 1.0, here, dst);
    assert_eq!(got[0].to_bits(), per_op.to_bits());
}

/// The path range's table, bit for bit.
#[test]
fn calc_range_table() {
    assert_eq!(eden_compat::table_sqrt(0.0).to_bits(), 0x1FB5_B99D);
    assert_eq!(eden_compat::table_sqrt(1.0).to_bits(), 0x3F80_7FC0);
    assert_eq!(eden_compat::table_sqrt(100.0).to_bits(), 0x4120_6645);
    let m = corridor();
    let r = |a, b, range, direct| path_calc_range(&m, &NONE, a, b, range, direct);
    let o = pt(0.0, 0.0, 0);
    assert_eq!(r(o, pt(6.0, 8.0, 0), 25.0, true).to_bits(), 0x4120_6645);
    assert_eq!(r(o, pt(30.0, 40.0, 0), 25.0, true).to_bits(), 0x41D0_0000);
    assert_eq!(r(o, pt(1.0, 0.0, 0), 25.0, false).to_bits(), 0x3F80_7FC0);
    // No waypoints (the source is off the mesh): the cap.
    let off = pt(-500.0, 50.0, 0);
    assert_eq!(
        r(off, pt(50.0, 50.0, 0), 25.0, false).to_bits(),
        0x41D0_0000
    );
    assert_eq!(
        r(off, pt(50.0, 50.0, 0), 300.0, false).to_bits(),
        0x4396_8000
    );
    assert_eq!(
        r(o, pt(0.0, 0.5, 1), 1.0, true).to_bits(),
        0x3F00_7FC0,
        "direct across planes"
    );
    // The sum, from the swapped A = (0,10) through (0,5), (3,5), (3,0) to B.
    let wp = |x, y| Waypoint {
        point: pt(x, y, 0),
        trapezoid: Some(TrapId(0)),
    };
    let path = [wp(0.0, 5.0), wp(3.0, 5.0), wp(3.0, 0.0)];
    let sum = super::super::range::sum_legs(pt(0.0, 10.0, 0), pt(3.0, 0.0, 0), &path).unwrap();
    assert_eq!(sum.to_bits(), 0x4150_90DC);
}
