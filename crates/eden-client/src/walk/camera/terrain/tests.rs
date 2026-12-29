//! The terrain clearance and its sphere sweep on hand-built heightfields.

#![allow(clippy::float_cmp, reason = "exact sums of exact binary fractions")]

use eden_compat::intersect::HeightGrid;

use super::{
    CLEARANCE_RADIUS, CLEARANCE_REACH, CameraGround, closest_on_segment, closest_on_triangle,
    sphere_sweep, terrain_clearance,
};

/// Vertices per side of the test grids (4 x 4 cells, plus the border).
const SIDE: u32 = 5;
/// The test rect: `x0 = 0`, `y1 = 384`, four 96-unit cells each way.
const RECT: [f32; 4] = [0.0, 0.0, 384.0, 384.0];

fn ground(heights: &[f32]) -> CameraGround<'_> {
    CameraGround {
        grid: HeightGrid::new(heights, SIDE, SIDE, RECT, false).expect("a grid"),
        map_rect: RECT,
        sight: None,
    }
}

/// Flat ground at `z = 0` (the game world is `−Z` up): an eye 20 above it rises to
/// about 50 above it, one below it the same, and one 300 above it is left
/// where it is (the sweep's reach ends at the eye). "About": the plane's
/// normal is normalised with the client's table root, whose
/// `1/96` is a little short, so the clearance is `−49.84668`, the client's
/// number, not 50.
#[test]
fn the_eye_keeps_fifty_units_above_flat_ground() {
    let heights = vec![0.0; (SIDE * SIDE) as usize];
    let g = ground(&heights);
    let at = |z: f32| terrain_clearance(&g, [150.0, 200.0, z], CLEARANCE_RADIUS);
    let table = -49.846_68;
    assert_eq!(at(-20.0), [150.0, 200.0, table], "lifted");
    assert_eq!(at(30.0), [150.0, 200.0, table], "dug out");
    assert_eq!(at(-300.0), [150.0, 200.0, -300.0], "clear already");
}

/// Outside the map rect (or NaN) the eye is left alone.
#[test]
fn outside_the_map_rect_nothing_moves() {
    let heights = vec![0.0; (SIDE * SIDE) as usize];
    let g = ground(&heights);
    for eye in [
        [-1.0, 200.0, 10.0],
        [150.0, 384.0, 10.0],
        [384.0, 200.0, 10.0],
        [f32::NAN, 200.0, 10.0],
    ] {
        let out = terrain_clearance(&g, eye, CLEARANCE_RADIUS);
        assert!(
            out.iter().zip(eye).all(|(a, b)| a.to_bits() == b.to_bits()),
            "{eye:?} → {out:?}"
        );
    }
}

/// A grid with no whole cell under the rect: the client returns the origin.
#[test]
fn a_rect_with_no_cell_returns_the_origin() {
    let heights = [0.0_f32];
    let g = CameraGround {
        grid: HeightGrid::new(&heights, 1, 1, RECT, false).expect("a grid"),
        map_rect: RECT,
        sight: None,
    };
    assert_eq!(
        terrain_clearance(&g, [150.0, 200.0, -20.0], CLEARANCE_RADIUS),
        [0.0, 0.0, 0.0]
    );
}

/// A raised neighbour: columns 3 and 4 (x ≥ 288) stand 200 high
/// (`z = −200`), a slope between x = 192 and 288. An eye at x = 250 is 38
/// short of the step's top edge: the sphere's contact with the slope's
/// plane would lie past that edge, so it touches the edge itself, with its
/// centre `√(50² − 38²)` above it — not 50 above the flat ground under it.
#[test]
fn a_slope_within_the_radius_lifts_the_eye() {
    let mut heights = vec![0.0; (SIDE * SIDE) as usize];
    for row in 0..SIDE {
        heights[(row * SIDE + 3) as usize] = -200.0;
        heights[(row * SIDE + 4) as usize] = -200.0;
    }
    let g = ground(&heights);
    let eye = terrain_clearance(&g, [250.0, 200.0, -20.0], CLEARANCE_RADIUS);
    let expected = -200.0 - (50.0_f32 * 50.0 - 38.0 * 38.0).sqrt();
    assert!((eye[2] - expected).abs() < 0.01, "{eye:?} vs {expected}");
}

/// The cell's diagonal is NE–SW (the triangles NW-NE-SW and SW-NE-SE): with
/// NE and SW raised 100 (`z = −100`) and NW, SE on the ground, that diagonal
/// is a ridge, and an eye over the cell's centre rests 50 above the ridge.
/// Split the other way it would be a valley.
#[test]
fn the_cell_diagonal_runs_north_east_to_south_west() {
    let mut heights = vec![0.0; (SIDE * SIDE) as usize];
    heights[1] = -100.0; // (col 1, row 0): NE of cell (0, 0)
    heights[SIDE as usize] = -100.0; // (col 0, row 1): SW
    let g = ground(&heights);
    // Cell (0, 0) spans x 0..96, y 288..384; its centre is (48, 336).
    let eye = terrain_clearance(&g, [48.0, 336.0, -20.0], CLEARANCE_RADIUS);
    assert!((eye[2] - -150.0).abs() < 0.1, "{eye:?}");
}

/// The sweep past a triangle's edge: a sphere coming down 30 beside a flat
/// triangle touches its edge when its centre is `√(50² − 30²) = 40` above it,
/// through the closest-point path.
#[test]
fn a_sphere_beside_a_triangle_touches_its_edge() {
    let (a, b, c) = ([0.0, 96.0, 0.0], [96.0, 96.0, 0.0], [0.0, 0.0, 0.0]);
    let origin = [-30.0, 40.0, -10_020.0];
    let t = sphere_sweep(origin, 50.0, [0.0, 0.0, 1.0], CLEARANCE_REACH, a, b, c)
        .expect("touches the edge x = 0");
    assert!((t - 9_980.0).abs() < 0.01, "{t}");
    let beyond = [-60.0, 40.0, -10_020.0];
    assert_eq!(
        sphere_sweep(beyond, 50.0, [0.0, 0.0, 1.0], CLEARANCE_REACH, a, b, c),
        None,
        "60 away misses"
    );
}

/// The rig on a map: the player stands on flat ground (`z = 0`) at x = 960
/// facing east; behind it, everything west of x = 672 is a 300-high plateau
/// (`z = −300`). The settled eye (400 back, x ≈ 570) would sit at `z ≈ −181`,
/// inside the plateau; over the ground it is kept about 50 above it, as the
/// client's rig advance does (`dist > 55`, no flag `4`). Without a
/// ground it stays buried.
#[test]
fn the_follow_camera_keeps_its_eye_out_of_a_hill_behind_the_player() {
    use super::super::tests::Player;
    use super::super::{FollowCamera, FollowTarget};
    const SIDE: u32 = 21;
    const RECT: [f32; 4] = [0.0, 0.0, 1920.0, 1920.0];
    let heights: Vec<f32> = (0..SIDE * SIDE)
        .map(|i| if i % SIDE <= 7 { -300.0 } else { 0.0 })
        .collect();
    let ground = CameraGround {
        grid: HeightGrid::new(&heights, SIDE, SIDE, RECT, false).expect("a grid"),
        map_rect: RECT,
        sight: None,
    };
    let target = FollowTarget {
        position: [960.0, 960.0, 0.0],
        facing: [1.0, 0.0],
        height: 100.0,
        low: false,
        dead: false,
    };
    let settled = |ground: Option<&CameraGround<'_>>| {
        let mut camera = FollowCamera::new(0.86);
        let mut player = Player(None);
        for _ in 0..600 {
            camera.advance_on(1.0 / 60.0, Some(&target), &mut player, ground);
        }
        camera.get().0
    };
    let buried = settled(None);
    assert!(buried[0] < 672.0 && buried[2] > -300.0, "{buried:?}");
    let clear = settled(Some(&ground));
    assert!(
        (clear[2] - -350.0).abs() < 1.0,
        "about 50 above the plateau: {clear:?}"
    );
}

/// A 21 x 21-vertex flat map (`z = 0`), with column `ridge` raised to `z`.
fn wide(ridge: Option<(u32, f32)>) -> Vec<f32> {
    (0..21 * 21)
        .map(|i| match ridge {
            Some((col, z)) if i % 21 == col => z,
            _ => 0.0,
        })
        .collect()
}

fn wide_ground(heights: &[f32]) -> CameraGround<'_> {
    const RECT: [f32; 4] = [0.0, 0.0, 1920.0, 1920.0];
    CameraGround {
        grid: HeightGrid::new(heights, 21, 21, RECT, false).expect("a grid"),
        map_rect: RECT,
        sight: None,
    }
}

/// The slope pitch on flat ground: the camera line from a target 92 above the
/// ground never meets it, so the pitch stands.
#[test]
fn flat_ground_leaves_the_pitch_alone() {
    use super::slope_pitch;
    let heights = wide(None);
    let g = wide_ground(&heights);
    let pitch = 0.224;
    assert_eq!(
        slope_pitch(&g, [1.0, 0.0], pitch, 400.0, [960.0, 960.0, -92.0]),
        pitch
    );
}

/// A 400-high ridge 192 behind the target (x = 768; the camera looks east
/// from the west): the line must clear its top by the margin there (`40 ·
/// 192/400`), so the slope is `(400 + 19.2 − 92) / 192` and the pitch its
/// arctangent, ~60° instead of 12.8°.
#[test]
fn a_ridge_behind_the_target_raises_the_pitch() {
    use super::slope_pitch;
    let heights = wide(Some((8, -400.0)));
    let g = wide_ground(&heights);
    let pitch = slope_pitch(&g, [1.0, 0.0], 0.224, 400.0, [960.0, 960.0, -92.0]);
    let expected = ((400.0_f32 + 19.2 - 92.0) / 192.0).atan();
    assert!((pitch - expected).abs() < 1e-3, "{pitch} vs {expected}");
    // Looking the other way, nothing is behind the target: unchanged.
    assert_eq!(
        slope_pitch(&g, [-1.0, 0.0], 0.224, 400.0, [960.0, 960.0, -92.0]),
        0.224
    );
}

/// The line list's fallback: a segment off the grid gives
/// `[(from, 0), (to, 0)]`; one across it starts and ends at the segment's
/// ends, on the ground, with every cell edge and diagonal crossing between.
#[test]
fn the_line_list_crosses_every_edge_and_falls_back_off_the_grid() {
    use super::line_list;
    let heights = wide(Some((8, -400.0)));
    let g = wide_ground(&heights);
    assert_eq!(
        line_list(&g, [-500.0, 960.0], [-100.0, 960.0]),
        vec![[-500.0, 960.0, 0.0], [-100.0, 960.0, 0.0]]
    );
    let list = line_list(&g, [960.0, 960.0], [560.0, 960.0]);
    let start = list.first().copied().expect("points");
    let end = list.last().copied().expect("points");
    assert_eq!(start, [960.0, 960.0, 0.0]);
    assert_eq!(end, [560.0, 960.0, 0.0]);
    assert!(
        list.contains(&[768.0, 960.0, -400.0]),
        "the ridge vertex: {list:?}"
    );
    // 960 → 560 crosses x = 864, 768, 672, 576.
    assert_eq!(list.len(), 6, "{list:?}");
}

/// A segment inside one cell crossing its NE–SW diagonal gets the crossing
/// as a point; one ending 0.05 past a cell edge loses that edge's point to
/// the client's 0.1 copy rule.
#[test]
fn the_line_list_keeps_diagonals_and_drops_near_duplicates() {
    use super::line_list;
    let heights = wide(None);
    let g = wide_ground(&heights);
    // Cell (0, 0) spans x 0..96, y 1824..1920.
    let inside = line_list(&g, [10.0, 1910.0], [90.0, 1830.0]);
    assert_eq!(inside.len(), 3, "start, the diagonal, end: {inside:?}");
    let near = line_list(&g, [960.0, 960.0], [863.95, 960.0]);
    assert_eq!(
        near,
        vec![[960.0, 960.0, 0.0], [863.95, 960.0, 0.0]],
        "x = 864 is within 0.1 of the end"
    );
}

/// The slope adjust's profile as map points from a target at the
/// origin along `+x`: `(s, z')` becomes the point the profile reads back as
/// `(s, 0, z')` (`z' = z − 40·s/dist`).
fn profile(points: &[(f32, f32)], dist: f32) -> Vec<[f32; 3]> {
    points
        .iter()
        .map(|&(s, z)| [s, 0.0, z + (s * super::SLOPE_MARGIN) / dist])
        .collect()
}

/// The crossing branch's answer, in `f64`: the
/// terrain segment `prev → q` meets the line `z = m·x` at `xi` (`q.x` when
/// parallel); inside the eye circle the slope goes to where the segment
/// meets the circle, `x² + (k·x + c)² = d²`.
#[allow(clippy::many_single_char_names, reason = "the formula's own names")]
fn crossing(prev: (f64, f64), q: (f64, f64), m: f64, d: f64) -> f64 {
    let k = (q.1 - prev.1) / (q.0 - prev.0);
    let c = q.1 - q.0 * k;
    let xi = if (k - m).abs() < 1e-12 {
        q.0
    } else {
        c / (m - k)
    };
    assert!((xi * m).powi(2) + xi * xi < d * d, "inside the circle");
    let (b, qq) = (2.0 * k * c, k * k + 1.0);
    let xe = ((b * b - 4.0 * (c * c - d * d) * qq).sqrt() - b) / (2.0 * qq);
    (xe * k + c) / xe
}

/// The profile rises above the line between the last point inside
/// the eye circle (30, 0) and the first outside it (120, −60), crossing it
/// at x = 30: the slope goes to where that segment meets the circle.
#[test]
fn a_profile_crossing_the_line_inside_the_eye_circle_bends_the_slope() {
    use super::adjust_profile;
    let points = profile(&[(0.0, 0.0), (30.0, 0.0), (120.0, -60.0)], 100.0);
    let m = adjust_profile(points, 0.0, 100.0, [0.0; 3]);
    let want = crossing((30.0, 0.0), (120.0, -60.0), 0.0, 100.0);
    assert!((f64::from(m) - want).abs() < 1e-4, "{m} vs {want}");
    assert!(m < -0.4, "steeper: {m}");
}

/// A terrain segment parallel to the line (`k == m`) takes `q.x`
/// as the crossing; its point (20, −50) is nearer than 25, so it set no
/// slope of its own.
#[test]
fn a_parallel_segment_crosses_at_its_far_point() {
    use super::adjust_profile;
    let points = profile(&[(0.0, 0.0), (20.0, -50.0), (80.0, -80.0)], 100.0);
    let m = adjust_profile(points, -0.5, 100.0, [0.0; 3]);
    let want = crossing((20.0, -50.0), (80.0, -80.0), -0.5, 100.0);
    assert!((f64::from(m) - want).abs() < 1e-4, "{m} vs {want}");
}

/// A point at the previous point's distance after the stop is
/// skipped: the crossing is taken from (90, 0) to (120, −60), not to (90, −50).
#[test]
fn a_point_at_the_same_distance_is_skipped() {
    use super::adjust_profile;
    let points = profile(
        &[(0.0, 0.0), (90.0, 0.0), (90.0, -50.0), (120.0, -60.0)],
        100.0,
    );
    let m = adjust_profile(points, 0.0, 100.0, [0.0; 3]);
    let want = crossing((90.0, 0.0), (120.0, -60.0), 0.0, 100.0);
    assert!((f64::from(m) - want).abs() < 1e-4, "{m} vs {want}");
}

/// A camera following a 10-high agent over flat ground, smoothing off,
/// settled at `distance` with `flags` added: its eye, reversed eye.
fn rig_over(heights: &[f32], distance: f32, flags: u32, facing: [f32; 2]) -> ([f32; 3], [f32; 3]) {
    use super::super::tests::Player;
    use super::super::{FollowCamera, FollowTarget};
    let g = wide_ground(heights);
    let target = FollowTarget {
        position: [960.0, 960.0, 0.0],
        facing,
        height: 10.0,
        low: false,
        dead: false,
    };
    let mut camera = FollowCamera::new(0.86);
    camera.set_smoothing(false);
    camera.distance_target = distance;
    camera.flags |= flags;
    for _ in 0..4 {
        camera.advance_on(1.0 / 60.0, Some(&target), &mut Player::default(), Some(&g));
    }
    (camera.eye.current, camera.eye_reversed.current)
}

/// The clearance needs `dist > 55` and no flag `4`. A 10-high
/// agent's eye at distance 40 sits ~18 above flat ground: left alone; at
/// distance 100 it is lifted to the clearance; with flag `4` it is not.
#[test]
fn the_clearance_waits_for_distance_and_no_flag_4() {
    use super::super::FLAG_NO_PULL_IN;
    // Lifted: about 50 above the ground; not: the rig's own ~18 / ~42.
    const LIFTED: f32 = -49.5;
    const NOT_LIFTED: f32 = -45.0;
    let flat = wide(None);
    let (close, _) = rig_over(&flat, 40.0, 0, [1.0, 0.0]);
    assert!(close[2] > NOT_LIFTED, "within 55: not lifted {close:?}");
    let (far, _) = rig_over(&flat, 100.0, 0, [1.0, 0.0]);
    assert!(far[2] < LIFTED, "lifted {far:?}");
    let (flagged, _) = rig_over(&flat, 100.0, FLAG_NO_PULL_IN, [1.0, 0.0]);
    assert!(flagged[2] > NOT_LIFTED, "flag 4: not lifted {flagged:?}");
}

/// Flag `8` turns the slope step off (`(flags & 0x18) == 0`):
/// over the ridge behind the player the eye stays low.
#[test]
fn flag_8_turns_the_slope_off() {
    use super::super::FLAG_ALTITUDE_FLOOR;
    let ridge = wide(Some((8, -400.0)));
    let (raised, _) = rig_over(&ridge, 400.0, 0, [1.0, 0.0]);
    assert!(raised[2] < -400.0, "over the ridge {raised:?}");
    let (flat, _) = rig_over(&ridge, 400.0, FLAG_ALTITUDE_FLOOR, [1.0, 0.0]);
    assert!(flat[2] > -200.0, "flag 8: no slope {flat:?}");
}

/// The reversed eye (the `Z` view, ahead of the player) gets its
/// own slope pitch along `−dir`: a 400-high ridge 192 ahead steepens it
/// (the eye ~280 higher than its unadjusted ~−100), and not the normal eye
/// behind.
#[test]
fn the_reversed_eye_rises_over_a_ridge_ahead() {
    let ridge = wide(Some((12, -400.0)));
    let (eye, reversed) = rig_over(&ridge, 400.0, 0, [1.0, 0.0]);
    assert!(
        reversed[2] < -300.0,
        "steepened by the ridge ahead {reversed:?}"
    );
    assert!(eye[2] > -200.0, "the normal eye: nothing behind {eye:?}");
}

/// The production path from a `MapPick`'s heightfield
/// (`camera_ground`) through `advance_on`: the plateau of
/// [`the_follow_camera_keeps_its_eye_out_of_a_hill_behind_the_player`]
/// keeps the eye out.
#[test]
fn a_pick_with_a_heightfield_is_the_cameras_ground() {
    use super::super::tests::Player;
    use super::super::{FollowCamera, FollowTarget};
    const RECT: [f32; 4] = [0.0, 0.0, 1920.0, 1920.0];
    let heights: Vec<f32> = (0..21 * 21)
        .map(|i| if i % 21 <= 7 { -300.0 } else { 0.0 })
        .collect();
    let pick = crate::pick::MapPick::new(RECT).with_terrain(heights, 21, 21, RECT, false);
    let ground = pick.camera_ground().expect("a heightfield");
    let target = FollowTarget {
        position: [960.0, 960.0, 0.0],
        facing: [1.0, 0.0],
        height: 100.0,
        low: false,
        dead: false,
    };
    let mut camera = FollowCamera::new(0.86);
    for _ in 0..600 {
        camera.advance_on(
            1.0 / 60.0,
            Some(&target),
            &mut Player::default(),
            Some(&ground),
        );
    }
    let eye = camera.get().0;
    assert!((eye[2] - -350.0).abs() < 1.0, "{eye:?}");
}

/// The cells searched reach `ceil((x − x0 + r)/96)`: an eye at
/// x = 200, y = 184 stands in cell (2, 2), which only the ceiling includes;
/// its plane contact gives the flat clearance (the floor would leave only
/// the neighbours' edges, 49.36 instead).
#[test]
fn the_cell_under_the_eye_is_searched() {
    let heights = vec![0.0; (SIDE * SIDE) as usize];
    let g = ground(&heights);
    let eye = terrain_clearance(&g, [200.0, 184.0, -20.0], CLEARANCE_RADIUS);
    assert_eq!(eye, [200.0, 184.0, -49.846_68]);
}

/// OURS: the line list's heights are the terrain's triangles
/// split NE–SW. In cell (0, 0) with only its NE corner raised 96, a line
/// from (10, 1900) to (90, 1830) reads `−x` on the NW-NE-SW triangle
/// (`−10`, where the NE and SW corners swapped would read `−20`), `−x` again
/// where it crosses the diagonal at x = 45.2, and `−(y − 1824)` on
/// SW-NE-SE.
#[test]
fn the_line_lists_heights_lie_on_the_ne_sw_triangles() {
    use super::line_list;
    let mut heights = wide(None);
    heights[1] = -96.0; // (col 1, row 0): cell (0, 0)'s NE corner
    let g = wide_ground(&heights);
    let list = line_list(&g, [10.0, 1900.0], [90.0, 1830.0]);
    let want = [
        [10.0, 1900.0, -10.0],
        [45.2, 1869.2, -45.2],
        [90.0, 1830.0, -6.0],
    ];
    assert_eq!(list.len(), want.len(), "{list:?}");
    for (got, want) in list.iter().zip(want) {
        assert!(
            got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3),
            "{list:?}"
        );
    }
}

/// The sweep's two compares as the client makes them:
/// a NaN start goes on past the first and misses at the
/// second; nothing NaN is reported.
#[test]
fn a_nan_sweep_reports_nothing() {
    let (a, b, c) = ([0.0, 96.0, 0.0], [96.0, 96.0, 0.0], [0.0, 0.0, 0.0]);
    for origin in [[f32::NAN, 40.0, -100.0], [30.0, 40.0, f32::NAN]] {
        assert_eq!(
            sphere_sweep(origin, 50.0, [0.0, 0.0, 1.0], CLEARANCE_REACH, a, b, c),
            None,
            "{origin:?}"
        );
    }
}

/// The segment's nearest point: before `a` is `a`, past `b` is `b`, else
/// the projection.
#[test]
fn the_nearest_point_of_a_segment() {
    let (a, b) = ([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]);
    assert_eq!(closest_on_segment([-5.0, 3.0, 0.0], a, b), a);
    assert_eq!(closest_on_segment([15.0, 3.0, 0.0], a, b), b);
    assert_eq!(closest_on_segment([4.0, 3.0, 1.0], a, b), [4.0, 0.0, 0.0]);
}

/// The cells searched stop at the grid's last row and column, so a cell's south
/// or east corner is always a grid vertex. Eyes 10 from the south and east
/// edges of a flat grid whose first vertex stands 1000 high (far from both)
/// rest where they rest on an all-flat grid, about 50 up: a row or column past
/// the end would read that vertex (`height_at`'s fallback) as its corners and
/// rest the eye on a 1000-high wall.
#[test]
fn the_cells_searched_stop_at_the_grids_south_and_east_edges() {
    let flat = vec![0.0; (SIDE * SIDE) as usize];
    let mut heights = flat.clone();
    heights[0] = -1000.0;
    let (g, flat) = (ground(&heights), ground(&flat));
    for (x, y) in [(300.0, 10.0), (374.0, 200.0)] {
        let eye = terrain_clearance(&g, [x, y, -20.0], CLEARANCE_RADIUS);
        let want = terrain_clearance(&flat, [x, y, -20.0], CLEARANCE_RADIUS);
        assert_eq!(eye, want, "({x}, {y})");
        assert!((eye[2] - -50.0).abs() < 1.0, "about 50 up: {eye:?}");
    }
}

/// A sphere starting nearer a triangle's plane than its radius
/// (30 above flat ground, radius 50) does not hit it; 60 above, it does.
#[test]
fn a_sphere_starting_inside_the_radius_does_not_hit() {
    let (a, b, c) = ([0.0, 96.0, 0.0], [96.0, 96.0, 0.0], [0.0, 0.0, 0.0]);
    let sweep = |z: f32| sphere_sweep([30.0, 40.0, z], 50.0, [0.0, 0.0, 1.0], 100.0, a, b, c);
    assert_eq!(sweep(-30.0), None, "30 above");
    assert!(sweep(-60.0).is_some(), "60 above");
}

/// The nearest-edge search's ties. Triangle `a (0,0)`, `b (8,0)`, `c
/// (0,8)`: from `(2,2)` the edges `ab` and `ca` are both 2 away (`bc` √8), and
/// `ab` must be STRICTLY nearest, so `ca`'s point `(0,2)` wins. Triangle `a
/// (−8,8)`, `b (8,8)`, `c (0,0)`: from `(0,4)` the edges `ca` and `bc` tie
/// (`ab` 4 away) and `ca`'s `(−2,2)` wins over `bc`'s `(2,2)`.
#[test]
fn the_triangles_nearest_edge_ties_go_to_ca() {
    let point = closest_on_triangle(
        [2.0, 2.0, 0.0],
        [0.0, 0.0, 0.0],
        [8.0, 0.0, 0.0],
        [0.0, 8.0, 0.0],
    );
    assert_eq!(point, [0.0, 2.0, 0.0], "ab ties ca");
    let point = closest_on_triangle(
        [0.0, 4.0, 0.0],
        [-8.0, 8.0, 0.0],
        [8.0, 8.0, 0.0],
        [0.0, 0.0, 0.0],
    );
    assert_eq!(point, [-2.0, 2.0, 0.0], "ca ties bc");
}

/// The nearest-point step's `t <= 0` returns the start itself at `t ==
/// 0`. On a segment too short to square (`1e-30` long: its squared length
/// underflows to 0), a point at the start is the start, not the end.
#[test]
fn a_point_at_a_segments_start_is_the_start() {
    let (a, b) = ([0.0, 0.0, 0.0], [1e-30, 0.0, 0.0]);
    assert_eq!(closest_on_segment(a, a, b), a);
}

/// Terrain exactly [`super::SLOPE_NEAR`] (25) from the target
/// already sets the slope (`25.0 <= x`): a point 50 up at 25 out takes the
/// slope to `−2`.
#[test]
fn terrain_exactly_25_out_sets_the_slope() {
    use super::adjust_profile;
    let points = profile(&[(0.0, 0.0), (25.0, -50.0)], 100.0);
    assert_eq!(adjust_profile(points, 0.0, 100.0, [0.0; 3]), -2.0);
}

/// The 0.1 copy rule runs only on more than two
/// points: a 0.05-long line inside one cell keeps both its points on the
/// ground (50 high), where the copy would drop the first and fall back to
/// `[(from, 0), (to, 0)]`.
#[test]
fn a_two_point_line_list_is_kept_as_is() {
    use super::line_list;
    let heights = vec![-50.0; 21 * 21];
    let g = wide_ground(&heights);
    let list = line_list(&g, [500.0, 510.0], [500.05, 510.0]);
    let z: Vec<f32> = list.iter().map(|p| p[2]).collect();
    assert_eq!(z, [-50.0, -50.0], "{list:?}");
}
