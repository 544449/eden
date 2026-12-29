//! Sloped cells: the search, the funnel and the
//! point location on cells whose sides lean. The synthetic fixtures are
//! otherwise rectangles, whose X-nodes all have `dir.x == 0`; on a retail map
//! most sides lean, so the `dy · dir.x` term of the descent's side test is
//! live on every query.
//!
//! What the sloped walking tests already pin is not repeated here:
//! `a_slide_emits_the_corner_where_the_wall_turns` (`walking.rs`) and
//! `a_slanted_wall_slides_at_the_floor_and_walks` (`walk/slide_tests.rs`). Both
//! start in a rectangular slab, so neither locates through a leaning X-node.

use eden_math::Vec2;

use super::*;

/// Two side-by-side parallelograms, both leaning right 1 in 2, sharing the
/// slanted side `x = 100 + y / 2`: A over `x 0..100` at the floor, B over
/// `x 100..200`. Cell 0 is A, cell 1 is B.
fn leaning_pair() -> PathMap {
    map(vec![plane(
        &[
            (0.0, 100.0, 0.0, 50.0, 150.0, 100.0),
            (100.0, 200.0, 0.0, 150.0, 250.0, 100.0),
        ],
        &[],
    )])
}

/// A point left or right of a shared slanted side belongs to the cell on
/// that side, not to the cell a vertical side at the floor's `x` would give.
///
/// Fails when the `dy · dir.x` term of `locate::side` is zeroed: every row with
/// a point whose slanted edge differs from the vertical one fails (`(102, 95)`
/// is B, `(20, 50)` and `(210, 50)` are located).
#[test]
fn locate_follows_a_leaning_side() {
    let m = leaning_pair();
    let at = |x, y| find_trapezoid(&m, x, y, 0);
    // A's right side runs (100, 0) → (150, 100): at y = 95 it is at 147.5.
    assert_eq!(at(102.0, 95.0), Some(TrapId(0)), "left of the slant");
    assert_eq!(at(147.0, 95.0), Some(TrapId(0)));
    assert_eq!(at(148.0, 95.0), Some(TrapId(1)), "right of the slant");
    // At y = 50 the slant is at 125.
    assert_eq!(at(120.0, 50.0), Some(TrapId(0)));
    assert_eq!(at(130.0, 50.0), Some(TrapId(1)));
    // Left of A's leaning left side (x = 25 at y = 50), right of B's
    // leaning right side (x = 225 at y = 50): nothing.
    assert_eq!(at(20.0, 50.0), None);
    assert_eq!(at(30.0, 50.0), Some(TrapId(0)));
    assert_eq!(at(220.0, 50.0), Some(TrapId(1)));
    assert_eq!(at(230.0, 50.0), None);
    // Exactly on the shared slant either cell answers, never nothing.
    assert!(
        matches!(at(125.0, 50.0), Some(TrapId(0 | 1))),
        "{:?}",
        at(125.0, 50.0)
    );
}

#[allow(
    clippy::many_single_char_names,
    reason = "geometry: segment a-b, point p, parameter u"
)]
/// The nearest point of the segment `a → b` to `p`, by `f64` geometry.
fn foot(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> [f64; 2] {
    let s = [b[0] - a[0], b[1] - a[1]];
    let u = ((p[0] - a[0]) * s[0] + (p[1] - a[1]) * s[1]) / (s[0] * s[0] + s[1] * s[1]);
    let u = u.clamp(0.0, 1.0);
    [a[0] + u * s[0], a[1] + u * s[1]]
}

/// A point off the mesh snaps onto the cell's leaning side, inset by `0.01`
/// towards the cell's middle (`SNAP_INSET`), not onto the cell's corner or a
/// vertical line.
///
/// Fails with `SNAP_INSET = 0.0` (the foot moves `0.008` along `x`), or with
/// the buffer descent's side test zeroed as in the locate test (the cell is not
/// found, `None`).
#[test]
fn the_snap_lands_on_the_inset_leaning_side() {
    let m = leaning_pair();
    // Left of A: its left side runs (0.01, 0) → (50.01, 100) after the inset.
    let (p, id) = find_trapezoid_snapped(&m, pt(10.0, 50.0, 0));
    assert_eq!(id, Some(TrapId(0)));
    let want = foot([50.01, 100.0], [0.01, 0.0], [10.0, 50.0]);
    assert!(
        (f64::from(p.x) - want[0]).abs() < 0.002 && (f64::from(p.y) - want[1]).abs() < 0.002,
        "{p:?} vs {want:?}"
    );
    // Right of B: its right side runs (249.99, 100) → (199.99, 0).
    let (p, id) = find_trapezoid_snapped(&m, pt(240.0, 50.0, 0));
    assert_eq!(id, Some(TrapId(1)));
    let want = foot([249.99, 100.0], [199.99, 0.0], [240.0, 50.0]);
    assert!(
        (f64::from(p.x) - want[0]).abs() < 0.002 && (f64::from(p.y) - want[1]).abs() < 0.002,
        "{p:?} vs {want:?}"
    );
}

/// Plane 0's leaning cell with a right portal into plane 1's, whose left
/// side is the same slant: `x = 100 + y / 2`.
fn leaning_portal() -> PathMap {
    let spec = |right, to| PortalSpec {
        cells: vec![0],
        right,
        run: vec![0],
        neighbour_plane: to,
        shared_id: 3,
        flags: 0,
    };
    map(vec![
        plane(&[(0.0, 100.0, 0.0, 50.0, 150.0, 100.0)], &[spec(true, 1)]),
        plane(
            &[(100.0, 200.0, 0.0, 150.0, 250.0, 100.0)],
            &[spec(false, 0)],
        ),
    ])
}

/// A path across a portal whose side leans crosses it on the slant: the
/// waypoint lies on `x = 100 + y / 2` where the line to the target meets it.
///
/// From (90, 20) to (200, 80) the line is `(90 + 110 s, 20 + 60 s)`; it meets
/// the slant at `s = 1/4`, (117.5, 35). A portal edge taken as vertical at
/// `x = 100` would put the waypoint near (100, 20…).
///
/// Fails when `portal_edge` reads its right-side bottom corner from the
/// partner's top-left (`next.x_top_left`): the segment no longer follows the
/// slant and the waypoint leaves it.
#[test]
fn a_portal_on_a_leaning_side_is_crossed_on_the_slant() {
    let m = leaning_portal();
    assert_eq!(m.pairing().paired, 2);
    let out = find_path(
        &m,
        &NONE,
        pt(90.0, 20.0, 0),
        pt(200.0, 80.0, 1),
        SearchLimits::MOVEMENT,
    );
    let got = points(&out);
    assert_eq!(got.len(), 2, "{got:?}");
    let (x, y, plane) = got[0];
    assert_eq!(plane, 1, "the crossing waypoint is on the new plane");
    assert!(
        (x - 117.5).abs() < 0.05 && (y - 35.0).abs() < 0.05,
        "crossing at ({x}, {y})"
    );
    assert!((x - (100.0 + y / 2.0)).abs() < 0.05, "off the slant");
    assert_eq!(got[1], (200.0, 80.0, 1));
}

/// A walk that starts where only a leaning X-node locates it, and runs into
/// the leaning wall, slides along the wall at 1:1.
///
/// The start (120, 50) is inside the cell (its right side is at 125) but right
/// of the vertical line `x = 100` through its floor corner. Direction
/// (0.6, 0.8) meets the wall `x = 100 + y / 2` after 25 units, at (135, 70);
/// the remaining `40 + 0.5 - 25 = 15.5` run up the wall, along (1, 2) / √5.
///
/// Fails when the `dy · dir.x` term of `locate::side` is zeroed: the start is
/// not found and the walk answers nothing.
#[test]
fn a_walk_from_a_leaning_cell_slides_up_its_leaning_wall() {
    let m = map(vec![plane(&[(0.0, 100.0, 0.0, 50.0, 150.0, 100.0)], &[])]);
    let got: Vec<(f32, f32)> = path_along(
        &m,
        &NONE,
        pt(120.0, 50.0, 0),
        Vec2 { x: 24.0, y: 32.0 },
        WalkMode::Slide,
        9,
    )
    .iter()
    .map(|w| (w.point.x, w.point.y))
    .collect();
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(
        (got[0].0 - 135.0).abs() < 1e-2 && (got[0].1 - 70.0).abs() < 1e-2,
        "wall hit {:?}",
        got[0]
    );
    let u = 5.0_f32.sqrt();
    let (x, y) = (135.0 + 15.5 * 1.0 / u, 70.0 + 15.5 * 2.0 / u);
    assert!(
        (got[1].0 - x).abs() < 1e-2 && (got[1].1 - y).abs() < 1e-2,
        "slide end {:?} vs ({x}, {y})",
        got[1]
    );
}
