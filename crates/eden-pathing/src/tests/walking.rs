//! The directional walk, the static-obstacle point test, and the map-level
//! search's straight-first rule. Bit patterns are spelled as literals on
//! purpose.

use eden_assets::map::{NodeRef, Obstacle, ObstacleCell, SinkNode, WorldRect};
use eden_math::Vec2;

use super::*;

fn dir(
    m: &PathMap,
    blocked: &BlockedPlanes,
    from: (f32, f32),
    delta: (f32, f32),
    mode: WalkMode,
    max: usize,
) -> Vec<(f32, f32, u32)> {
    path_along(
        m,
        blocked,
        pt(from.0, from.1, 0),
        Vec2 {
            x: delta.0,
            y: delta.1,
        },
        mode,
        max,
    )
    .iter()
    .map(|w| (w.point.x, w.point.y, w.point.plane))
    .collect()
}

fn wide() -> PathMap {
    map(vec![plane(&[rect(0.0, 1000.0, 0.0, 100.0)], &[])])
}

fn square() -> PathMap {
    map(vec![plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[])])
}

fn bits(v: u32) -> f32 {
    f32::from_bits(v)
}

/// A diagonal into the top wall slides the whole remaining distance.
///
/// Fails when it stops at the wall (walk-only in slide mode), or without the `+
/// 0.5`.
#[test]
fn the_remaining_distance_is_slid_along_the_wall() {
    let got = dir(
        &wide(),
        &NONE,
        (50.0, 50.0),
        (100.0, 100.0),
        WalkMode::Slide,
        9,
    );
    assert_eq!(got, vec![(100.0, 100.0, 0), (bits(0x432B_35EF), 100.0, 0)]);
}

/// A slide into a corner stops there; a walk straight at the
/// corner takes it in one point (the corner test).
///
/// Fails when the corner test prefers the first edge (TOP), or without the
/// corner stop.
#[test]
fn a_slide_stops_in_the_corner() {
    let m = square();
    let got = dir(&m, &NONE, (50.0, 60.0), (100.0, 100.0), WalkMode::Slide, 9);
    assert_eq!(got, vec![(90.0, 100.0, 0), (100.0, 100.0, 0)]);
    let got = dir(&m, &NONE, (50.0, 50.0), (100.0, 100.0), WalkMode::Slide, 9);
    assert_eq!(got, vec![(100.0, 100.0, 0)]);
    // The tie decides here: with a wider cell above, TOP would cross it in
    // one straight walk; RIGHT (the pick made) stops at the corner, emits
    // it, slides off the wall's end and walks on into the cell above.
    let m = map(vec![plane(
        &[rect(0.0, 100.0, 0.0, 100.0), rect(0.0, 200.0, 100.0, 200.0)],
        &[],
    )]);
    let got = dir(&m, &NONE, (50.0, 50.0), (100.0, 100.0), WalkMode::Slide, 9);
    assert_eq!(got, vec![(100.0, 100.0, 0), (150.35355, 150.35355, 0)]);
}

/// A slide that turns onto a shallower wall it is still pressed into emits
/// the corner and slides on at 1:1 along the new wall.
///
/// Fails without the corner emit, or with `cos θ` on the new wall.
#[test]
fn a_slide_emits_the_corner_where_the_wall_turns() {
    // T0's top is a wall from x 0 to 100; T1 above starts there, its left
    // side climbing to the north-east at 1 in 2.
    let m = map(vec![plane(
        &[
            rect(0.0, 400.0, 0.0, 100.0),
            (100.0, 400.0, 100.0, 300.0, 400.0, 200.0),
        ],
        &[],
    )]);
    let got = dir(&m, &NONE, (50.0, 50.0), (60.0, 80.0), WalkMode::Slide, 9);
    assert_eq!(got.len(), 3, "{got:?}");
    assert_eq!(&got[..2], &[(87.5, 100.0, 0), (100.0, 100.0, 0)]);
    // The rest, 100.5 − 62.5 − 12.5 = 25.5, along the unit (2, 1)/√5.
    let (x, y) = (
        100.0 + 25.5 * 2.0 / 5.0_f32.sqrt(),
        100.0 + 25.5 / 5.0_f32.sqrt(),
    );
    assert!(
        (got[2].0 - x).abs() < 1e-3 && (got[2].1 - y).abs() < 1e-3,
        "{got:?}"
    );
}

/// An axis direction is tilted, and the tilt's `y` is positive
/// both ways.
///
/// Fails without the axis snap, or with a signed `y` minor.
#[test]
fn an_axis_direction_is_tilted_north() {
    let m = wide();
    let got = dir(&m, &NONE, (10.0, 50.0), (100.0, 0.0), WalkMode::Slide, 9);
    assert_eq!(got, vec![(bits(0x42DC_FFF3), bits(0x4248_66E9), 0)]);
    let got = dir(&m, &NONE, (500.0, 50.0), (-100.0, 0.0), WalkMode::Slide, 9);
    assert_eq!(got, vec![(bits(0x43C7_C003), bits(0x4248_66E9), 0)]);
}

/// The snap's NaN rules: a NaN component never counts as near an axis, and
/// a NaN major takes the negative sign.
///
/// Fails with `!(|y| >= 0.001)` for the test, or `v <= 0` for the sign.
#[test]
fn the_axis_snap_nan_rules() {
    use super::super::walk::axis_snap;
    let (m, e) = (bits(0x3F7F_FFEF), bits(0x3A83_126F));
    let key = |d: [f32; 2]| d.map(f32::to_bits);
    assert_eq!(key(axis_snap([f32::NAN, 0.0])), key([-m, e]));
    assert_eq!(key(axis_snap([0.0, f32::NAN])), key([e, -m]));
    assert_eq!(key(axis_snap([0.0, 0.0])), key([-m, e]));
    let nan = axis_snap([f32::NAN, f32::NAN]);
    assert!(nan[0].is_nan() && nan[1].is_nan(), "{nan:?}");
    assert_eq!(key(axis_snap([0.6, 0.8])), key([0.6, 0.8]));
}

/// Across a portal, and refused at it when the far plane is
/// blocked (the walk then slides north on the tilt).
///
/// Fails without an emitted point on crossing, or when a blocked plane is
/// crossed.
#[test]
fn a_portal_is_crossed_unless_blocked() {
    let m = two_planes(0);
    let got = dir(&m, &NONE, (50.0, 50.0), (100.0, 0.0), WalkMode::Slide, 9);
    assert_eq!(
        got,
        vec![
            (100.0, bits(0x4248_3333), 1),
            (bits(0x4316_7FFA), bits(0x4248_66E9), 1)
        ]
    );
    let blocked = BlockedPlanes([1].into_iter().collect());
    let got = dir(&m, &blocked, (50.0, 50.0), (100.0, 0.0), WalkMode::Slide, 9);
    assert_eq!(got, vec![(100.0, bits(0x4248_3333), 0), (100.0, 100.0, 0)]);
}

/// A crossing while sliding; walk-only stops at the first wall.
///
/// Fails when it emits at the crossing itself, or slides in walk-only mode.
#[test]
fn a_portal_is_crossed_while_sliding() {
    let m = two_planes(0);
    let got = dir(&m, &NONE, (50.0, 90.0), (60.0, 80.0), WalkMode::Slide, 9);
    assert_eq!(
        got,
        vec![
            (57.5, 100.0, 0),
            (100.0, 100.0, 1),
            (bits(0x4311_8000), 100.0, 1)
        ]
    );
    let got = dir(&m, &NONE, (50.0, 90.0), (60.0, 80.0), WalkMode::WalkOnly, 4);
    assert_eq!(got, vec![(57.5, 100.0, 0)]);
    // Plane 1 blocked: the side is a wall, and the slide stops in the corner.
    let blocked = BlockedPlanes([1].into_iter().collect());
    let got = dir(&m, &blocked, (50.0, 90.0), (60.0, 80.0), WalkMode::Slide, 9);
    assert_eq!(got, vec![(57.5, 100.0, 0), (100.0, 100.0, 0)]);
}

/// Twelve 10-unit planes chained left to right.
fn chain() -> PathMap {
    let planes = (0..12_u16)
        .map(|i| {
            let x = f32::from(i) * 10.0;
            let mut portals = Vec::new();
            if i > 0 {
                portals.push(PortalSpec {
                    cells: vec![0],
                    right: false,
                    run: vec![0],
                    neighbour_plane: i - 1,
                    shared_id: i - 1,
                    flags: 0,
                });
            }
            if i < 11 {
                portals.push(PortalSpec {
                    cells: vec![0],
                    right: true,
                    run: vec![0],
                    neighbour_plane: i + 1,
                    shared_id: i,
                    flags: 0,
                });
            }
            plane(&[rect(x, x + 10.0, 0.0, 100.0)], &portals)
        })
        .collect();
    map(planes)
}

/// The point cap drops the later points, the destination included.
///
/// Fails when the last point is kept past the cap, or a dropped point counted.
#[test]
fn the_point_cap_drops_the_destination() {
    let m = chain();
    assert_eq!(m.pairing().paired, 22);
    let got = dir(&m, &NONE, (5.0, 50.0), (110.0, 0.0), WalkMode::Slide, 9);
    assert_eq!(got.len(), 9);
    assert_eq!(got[0], (10.0, bits(0x4248_051F), 1));
    assert_eq!(got[8], (90.0, bits(0x4248_5707), 9));
    for (i, p) in got.iter().enumerate() {
        assert_eq!(p.2, u32::try_from(i).unwrap() + 1);
    }
}

/// A zero `delta` is the position itself; no room is nothing; a start off
/// the mesh is nothing.
#[test]
fn degenerate_walks() {
    let m = square();
    let zero = Vec2 { x: 0.0, y: 0.0 };
    let got = path_along(&m, &NONE, pt(50.0, 50.0, 0), zero, WalkMode::Slide, 9);
    assert_eq!(
        got,
        vec![Waypoint {
            point: pt(50.0, 50.0, 0),
            trapezoid: Some(TrapId(0)),
        }]
    );
    assert_eq!(
        dir(&m, &NONE, (50.0, 50.0), (10.0, 0.0), WalkMode::Slide, 0),
        []
    );
    assert_eq!(
        dir(&m, &NONE, (5000.0, 50.0), (10.0, 0.0), WalkMode::Slide, 9),
        []
    );
    assert_eq!(
        dir(&m, &NONE, (f32::NAN, 50.0), (10.0, 0.0), WalkMode::Slide, 9),
        []
    );
    // A NaN delta: the snap turns the direction east and the distance stays
    // NaN; the walk ends at the point cap or a stop, never runs on.
    assert!(dir(&m, &NONE, (50.0, 50.0), (f32::NAN, 0.0), WalkMode::Slide, 9).len() <= 9);
}

/// A non-finite start walks nowhere, as [`find_path`] refuses
/// one (the module docs' promise). A NaN descends to a real cell
/// (`locate`'s table), so the fixture is a plane whose root **is** its one
/// cell's sink: every point, NaN or infinite, locates there, and without the
/// guard a zero `delta` answers the non-finite point itself and a walk emits
/// NaN and infinite waypoints. The control: a finite start on the same map
/// walks.
///
/// Fails without either guard (the walk's: NaN waypoints; the zero-`delta`
/// one's: the NaN point).
#[test]
fn a_non_finite_start_walks_nowhere() {
    let mut p = plane(&[rect(0.0, 1000.0, 0.0, 100.0)], &[]);
    p.root = NodeRef::Sink(0);
    p.sink_nodes = vec![SinkNode { trapezoid: 0 }];
    let m = map(vec![p]);
    let east = Vec2 { x: 1.0, y: 0.0 };
    let zero = Vec2 { x: 0.0, y: 0.0 };
    for start in [
        pt(f32::NAN, 50.0, 0),
        pt(50.0, f32::NAN, 0),
        pt(f32::INFINITY, 50.0, 0),
        pt(50.0, f32::NEG_INFINITY, 0),
    ] {
        for mode in [WalkMode::Slide, WalkMode::WalkOnly] {
            let got = path_along(&m, &NONE, start, zero, mode, 9);
            assert!(got.is_empty(), "{start:?} zero {mode:?}: {got:?}");
            let got = path_along(&m, &NONE, start, east, mode, 9);
            assert!(got.is_empty(), "{start:?} east {mode:?}: {got:?}");
            let got = direction_walk(&m, &NONE, start, east, 100.0, mode, 9);
            assert!(got.is_empty(), "{start:?} walk {mode:?}: {got:?}");
        }
    }
    let from = pt(50.0, 50.0, 0);
    assert_ne!(path_along(&m, &NONE, from, zero, WalkMode::Slide, 9), []);
    assert_ne!(
        direction_walk(&m, &NONE, from, east, 100.0, WalkMode::Slide, 9),
        []
    );
}

/// The walk's final point is emitted only within 1024 units of the map rect;
/// a point where it stops at a wall, and a slide's points, are not gated.
///
/// Fails when every point is gated, or none.
#[test]
fn the_final_point_is_gated_by_the_map_rect() {
    let far = |min_x| WorldRect {
        min_x,
        min_y: 0.0,
        max_x: min_x + 10.0,
        max_y: 100.0,
    };
    let near = wide().with_rect(far(-900.0));
    let got = dir(&near, &NONE, (10.0, 50.0), (100.0, 0.0), WalkMode::Slide, 9);
    assert_eq!(got.len(), 1, "110.5 < -890 + 1024");
    let gated = wide().with_rect(far(-1000.0));
    let got = dir(
        &gated,
        &NONE,
        (10.0, 50.0),
        (100.0, 0.0),
        WalkMode::Slide,
        9,
    );
    assert!(got.is_empty(), "{got:?}");
    // Only the walk's own end is gated: the wall point and the slide's end stay.
    let got = dir(
        &gated,
        &NONE,
        (50.0, 60.0),
        (100.0, 100.0),
        WalkMode::Slide,
        9,
    );
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0], (90.0, 100.0, 0));
}

/// A cell that is its own neighbour above and below: the walk crosses into
/// itself until its 500-crossing cap and answers nothing; a NaN cell ends
/// too.
///
/// Fails without `WALK_CAP` (the test hangs) or when the points so far are
/// answered.
#[test]
fn a_self_linked_cell_ends_at_the_crossing_cap() {
    let mut p = plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[]);
    p.trapezoids[0].neighbours = [0, Trapezoid::NO_NEIGHBOUR, 0, Trapezoid::NO_NEIGHBOUR];
    let m = map(vec![p]);
    for mode in [WalkMode::Slide, WalkMode::WalkOnly] {
        assert_eq!(dir(&m, &NONE, (50.0, 50.0), (1.0, 1.0e6), mode, 9), []);
    }
    // A point emitted at a portal before the loop is dropped too.
    let mut chunk = two_planes(0).chunk().clone();
    chunk.planes[1].trapezoids[0].neighbours =
        [0, Trapezoid::NO_NEIGHBOUR, 0, Trapezoid::NO_NEIGHBOUR];
    let m = PathMap::new(chunk).unwrap();
    for mode in [WalkMode::Slide, WalkMode::WalkOnly] {
        assert_eq!(
            dir(&m, &NONE, (99.0, 50.0), (100.0, 400.0), mode, 9),
            vec![],
            "{mode:?}"
        );
    }
    let mut p = plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[]);
    p.trapezoids[0].x_top_right = f32::NAN;
    let m = map(vec![p]);
    for mode in [WalkMode::Slide, WalkMode::WalkOnly] {
        assert!(dir(&m, &NONE, (50.0, 50.0), (30.0, 70.0), mode, 9).len() <= 9);
    }
}

// ---- obstacles and the map-level search --------------------------------------

/// `base` with a 2×2 obstacle grid over `(0, 0)–(2048, 2048)`: obstacle
/// `(500, 1500, r 10)` in cell 0 (row 0 is the top) and `(150, 50, r 10)` in
/// cell 2 (bottom left).
fn obstructed(base: &PathMap) -> PathMap {
    let mut chunk = base.chunk().clone();
    let one = |first| ObstacleCell { first, count: 1 };
    let none = ObstacleCell { first: 0, count: 0 };
    let at = |x, y| Obstacle { x, y, radius: 10.0 };
    chunk.obstacles = ObstacleGrid {
        width: 2,
        height: 2,
        cells: vec![one(0), none, one(1), none],
        obstacles: vec![at(500.0, 1500.0), at(150.0, 50.0)],
    };
    PathMap::new(chunk).unwrap().with_rect(WorldRect {
        min_x: 0.0,
        min_y: 0.0,
        max_x: 2048.0,
        max_y: 2048.0,
    })
}

fn open_field() -> PathMap {
    map(vec![plane(&[rect(0.0, 2048.0, 0.0, 2048.0)], &[])])
}

/// The point test: strict circle, strict rect, row 0 at the top.
///
/// Fails with `<=` in the circle, an inclusive rect, or row 0 at the bottom.
#[test]
fn the_obstacle_point_test_is_strict() {
    let m = obstructed(&open_field());
    assert!(obstacle_at(&m, pt(505.0, 1500.0, 0)));
    assert!(obstacle_at(&m, pt(150.0, 55.0, 0)));
    assert!(!obstacle_at(&m, pt(510.0, 1500.0, 0)), "d² = r²");
    assert!(!obstacle_at(&m, pt(0.0, 1500.0, 0)), "x = min_x is outside");
    assert!(!obstacle_at(&m, pt(500.0, 548.0, 0)), "row 1 is the bottom");
    assert!(!obstacle_at(&m, pt(f32::NAN, 1500.0, 0)));
    assert!(
        !obstacle_at(&square(), pt(50.0, 50.0, 0)),
        "no rect, no test"
    );
    assert_eq!(path_walkable(&m, pt(505.0, 1500.0, 0)), None);
    assert_eq!(path_walkable(&m, pt(600.0, 1500.0, 0)), Some(TrapId(0)));
    assert_eq!(path_walkable(&m, pt(3000.0, 1500.0, 0)), None, "snapped");
    // A NaN rect bound fails no compare, and a NaN cell index floors to 0: both
    // land in cell 0.
    let nan_rect = |min_x, max_x| {
        obstructed(&open_field()).with_rect(WorldRect {
            min_x,
            min_y: 0.0,
            max_x,
            max_y: 2048.0,
        })
    };
    assert!(obstacle_at(&nan_rect(0.0, f32::NAN), pt(505.0, 1500.0, 0)));
    assert!(obstacle_at(
        &nan_rect(f32::NAN, 2048.0),
        pt(505.0, 1500.0, 0)
    ));
    assert!(
        obstacle_at(&nan_rect(f32::NAN, 2048.0), pt(150.0, 55.0, 0)),
        "row 1"
    );
    assert!(!obstacle_at(
        &nan_rect(f32::NAN, 2048.0),
        pt(600.0, 55.0, 0)
    ));
}

/// The map-level search: the straight walk is kept when it reaches a walkable `b`,
/// as `b` itself; an obstacle at `b` or a wall sends it to the search.
///
/// Fails without the straight attempt or the walkable test, or when the walked
/// end point is kept instead of `b`.
#[test]
#[allow(clippy::many_single_char_names, reason = "a and b are the two points")]
fn path_to_point_tries_the_straight_line_first() {
    let m = obstructed(&open_field());
    let limits = SearchLimits {
        max_cost: MAX_COST,
        max_count: 9,
    };
    let a = pt(100.0, 1500.0, 0);
    let b = pt(300.0, 1400.0, 0);
    assert_eq!(
        path_to_point(&m, &NONE, a, b, limits),
        PathOutcome::Found(vec![Waypoint {
            point: b,
            trapezoid: Some(TrapId(0)),
        }])
    );
    // Same point: `b` alone.
    assert_eq!(
        path_to_point(&m, &NONE, b, b, limits),
        PathOutcome::Found(vec![Waypoint {
            point: b,
            trapezoid: Some(TrapId(0)),
        }])
    );
    // Same point off the mesh: `b` as given, no cell (the search would snap).
    let off = pt(3000.0, 1500.0, 0);
    assert_eq!(
        path_to_point(&m, &NONE, off, off, limits),
        PathOutcome::Found(vec![Waypoint {
            point: off,
            trapezoid: None,
        }])
    );
    // Across a portal the straight walk leaves its tilted crossing point
    // (`y = 50.05`) where the search's funnel leaves `y = 50`; the walk's end
    // (`x = 170.5`) becomes `b`.
    let planes = obstructed(&two_planes(0));
    let (a, b) = (pt(50.0, 50.0, 0), pt(170.0, 50.0, 1));
    let straight = path_to_point(&planes, &NONE, a, b, limits);
    assert!(matches!(straight, PathOutcome::Found(_)), "{straight:?}");
    assert_eq!(
        points(&straight),
        vec![(100.0, bits(0x4248_3333), 1), (170.0, 50.0, 1)]
    );
    // `b` in an obstacle: not walkable, so the search answers.
    let inside = pt(150.0, 50.0, 1);
    let searched = path_to_point(&planes, &NONE, a, inside, limits);
    assert_eq!(searched, find_path(&planes, &NONE, a, inside, limits));
    assert_eq!(points(&searched), vec![(100.0, 50.0, 1), (150.0, 50.0, 1)]);
    // Round a wall: the straight walk stops short; the search goes round.
    let d = detour();
    let (a, b) = (pt(150.0, 50.0, 0), pt(150.0, 250.0, 0));
    assert_eq!(
        path_to_point(&d, &NONE, a, b, limits),
        find_path(&d, &NONE, a, b, limits)
    );
    assert!(matches!(
        path_to_point(&d, &NONE, a, b, limits),
        PathOutcome::Found(ref w) if w.len() == 3
    ));
    let zero = SearchLimits {
        max_cost: MAX_COST,
        max_count: 0,
    };
    assert_eq!(
        path_to_point(&d, &NONE, a, b, zero),
        PathOutcome::NoPath(NoPath::ZeroCapacity)
    );
}
