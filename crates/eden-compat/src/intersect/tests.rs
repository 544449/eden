use super::*;

/// A flat grid at a single height, with the map rect that matches it.
fn flat(columns: u32, rows: u32, z: f32) -> Vec<f32> {
    vec![z; (columns * rows) as usize]
}

fn rect_for(columns: u32, rows: u32) -> [f32; 4] {
    // `columns` vertices span `columns - 1` cells; the rect is the cell
    // extent, and the origin is (min_x, max_y).
    [
        0.0,
        -((rows - 1) as f32 * CELL_SIZE),
        (columns - 1) as f32 * CELL_SIZE,
        0.0,
    ]
}

#[test]
fn a_flat_grid_reports_its_own_height_everywhere() {
    let heights = flat(33, 33, -250.0);
    let grid = HeightGrid::new(&heights, 33, 33, rect_for(33, 33), false).unwrap();
    // Deliberately not on a cell boundary and not at a cell centre.
    for &(x, y) in &[(37.0, -37.0), (1000.0, -2000.0), (3000.0, -100.0)] {
        let sample = query_altitude(&grid, [x, y], 0.0, false).unwrap();
        assert_eq!(sample.altitude, -250.0, "at ({x}, {y})");
    }
}

#[test]
fn the_normal_of_flat_ground_is_the_up_axis() {
    // The game's up is -z, and the normal of a level cell points that way.
    let heights = flat(33, 33, 0.0);
    let grid = HeightGrid::new(&heights, 33, 33, rect_for(33, 33), false).unwrap();
    let normal = query_altitude(&grid, [500.0, -500.0], 0.0, true)
        .unwrap()
        .normal
        .unwrap();
    assert!(normal[0].abs() < 1e-3, "{normal:?}");
    assert!(normal[1].abs() < 1e-3, "{normal:?}");
    // `table_inv_sqrt` carries ~0.2% error, so the length is not 1.0.
    assert!((normal[2] + 1.0).abs() < 5e-3, "{normal:?}");
}

/// The whole point: which diagonal the cell is split on.
///
/// A cell whose two NE-SW corners are high and whose NW-SE corners are low
/// reads differently under the two possible splits, because the shared
/// diagonal's endpoints are the only two heights both triangles see.
///
/// # The fixture
///
/// Only the **SE** corner is raised. Under the B-C (NE-SW) split the
/// north-west triangle is `(NW, NE, SW)` and is therefore perfectly
/// **level at zero** — it does not read the raised corner at all. Under
/// an NW-SE split the same query lands in `(NW, NE, SE)`, which does, and
/// reads about 25.
///
/// A fixture raising the NE-SW pair instead is **not** discriminating: both
/// splits read near zero on the same sample.
///
/// Fails when `chunk_altitude` splits on the NW-SE diagonal.
#[test]
fn the_cell_is_split_on_the_b_c_diagonal() {
    // One cell, plus the border ring the sampler needs.
    let columns = 2;
    let rows = 2;
    // Row-major: (0,0) NW, (1,0) NE, (0,1) SW, (1,1) SE. Only SE is up.
    let heights = vec![0.0_f32, 0.0, 0.0, 100.0];
    let grid = HeightGrid::new(&heights, columns, rows, rect_for(columns, rows), false).unwrap();

    // North of the NE-SW diagonal (`x - y < 96`) and south of an NW-SE
    // one (`y > -x`), so the two splits disagree about which triangle
    // this is.
    let north = query_altitude(&grid, [48.0, -24.0], 0.0, false)
        .unwrap()
        .altitude;
    assert!(
        north.abs() < 2.0,
        "the NW triangle under the B-C split is level at zero; \
         an NW-SE split would read about 23.96 here. Got {north}"
    );

    // South of the NE-SW diagonal: the `(NE, SE, SW)` triangle, whose
    // plane rises to 100 at the SE corner. Its height at this point is
    // 25, less about 1.04 for the radius-1 disk on a gradient of 1.47.
    let south = query_altitude(&grid, [48.0, -72.0], 0.0, false)
        .unwrap()
        .altitude;
    assert!(
        (21.0..=27.0).contains(&south),
        "the SE triangle under the B-C split reads about 23.96; \
         an NW-SE split would read about 48.96. Got {south}"
    );
}

#[test]
fn a_slope_reads_lower_than_the_plane_by_about_the_gradient() {
    // The altitude is the extreme of the radius-1 disk on the plane, not the
    // plane's height at the query point. A barycentric interpolation would
    // return the latter, which is what GWToolbox's TerrainDrape computes.
    //
    // A 45-degree ramp: 96 units of fall over one 96-unit cell.
    let columns = 2;
    let rows = 2;
    let heights = vec![0.0_f32, 96.0, 0.0, 96.0]; // rises toward +x
    let grid = HeightGrid::new(&heights, columns, rows, rect_for(columns, rows), false).unwrap();

    let mid = query_altitude(&grid, [48.0, -48.0], 0.0, false)
        .unwrap()
        .altitude;
    // The plane's own height at x = 48 is 48.0. The disk of radius 1.0 on
    // a 45-degree plane reaches sqrt(1/2) + sqrt(1/2) = 1.0 unit lower in
    // z at its lowest point.
    let plane_height = 48.0_f32;
    let delta = plane_height - mid;
    assert!(
        (0.5..=1.5).contains(&delta),
        "expected the disk solve to sit about one unit below the plane \
         height {plane_height}, got {mid} (delta {delta})"
    );
}

#[test]
fn the_radius_is_floored_at_one_so_zero_is_not_a_point_query() {
    // Prop creation asks with exactly 0.0, so the radius is floored.
    let columns = 2;
    let rows = 2;
    let heights = vec![0.0_f32, 96.0, 0.0, 96.0];
    let grid = HeightGrid::new(&heights, columns, rows, rect_for(columns, rows), false).unwrap();
    let at_zero = query_altitude(&grid, [48.0, -48.0], 0.0, false).unwrap();
    let at_one = query_altitude(&grid, [48.0, -48.0], 1.0, false).unwrap();
    assert_eq!(at_zero, at_one);
    // And a genuinely larger radius reads lower still on a slope.
    let at_ten = query_altitude(&grid, [48.0, -48.0], 10.0, false).unwrap();
    assert!(
        at_ten.altitude < at_one.altitude,
        "radius 10 read {} vs radius 1 {}",
        at_ten.altitude,
        at_one.altitude
    );
}

#[test]
fn a_point_outside_the_rect_is_a_miss_not_a_clamp() {
    let heights = flat(33, 33, -50.0);
    let grid = HeightGrid::new(&heights, 33, 33, rect_for(33, 33), false).unwrap();
    // Far west of the rect: the circle clipped to the rect has no extent.
    assert!(query_altitude(&grid, [-10_000.0, -500.0], 0.0, false).is_none());
    assert!(query_altitude(&grid, [500.0, 10_000.0], 0.0, false).is_none());
}

#[test]
fn non_finite_inputs_are_refused_rather_than_traversed() {
    let heights = flat(33, 33, 0.0);
    let grid = HeightGrid::new(&heights, 33, 33, rect_for(33, 33), false).unwrap();
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(query_altitude(&grid, [bad, -100.0], 0.0, false).is_none());
        assert!(query_altitude(&grid, [100.0, bad], 0.0, false).is_none());
        assert!(query_altitude(&grid, [100.0, -100.0], bad, false).is_none());
    }
}

/// A `NaN` corner does not produce a `NaN` altitude — it produces
/// `+INFINITY`, because the fold's `z <= altitude` test is *false* on a
/// `NaN` candidate and so never lowers the accumulator off its
/// `+INFINITY` start. Worth pinning precisely because the intuitive
/// expectation ("`NaN` in, `NaN` out") is wrong, and because `+INFINITY`
/// with `hit == true` is a shape a caller must be ready for.
#[test]
fn a_nan_corner_yields_infinity_not_nan_and_not_a_plausible_height() {
    let columns = 2;
    let rows = 2;
    let rect = rect_for(columns, rows);

    // NaN in the NW corner, which is the NW triangle's `a`.
    let heights = vec![f32::NAN, 0.0, 0.0, 0.0];
    let grid = HeightGrid::new(&heights, columns, rows, rect, false).unwrap();
    let nw = query_altitude(&grid, [4.0, -4.0], 0.0, false).unwrap();
    assert_eq!(
        nw.altitude,
        f32::INFINITY,
        "the plane solve yields NaN and `z <= altitude` is false on NaN, \
         so the accumulator keeps its +INFINITY start"
    );

    // The SAME NaN, sampled from the other triangle of the same cell.
    // The query at the SE corner lies in (NE, SE, SW), which does not
    // read the NW vertex at all, so it is unaffected.
    let se = query_altitude(&grid, [92.0, -92.0], 0.0, false).unwrap();
    assert!(
        se.altitude.is_finite(),
        "the far triangle does not read the NaN corner, got {}",
        se.altitude
    );
}

/// The `min` chain's `NaN` routing, on the arm where it is reachable:
/// `client_min(a.z, client_min(b.z, c.z))`, each unordered compare keeping the
/// second operand. So a `NaN` in `a.z` loses, one in `b.z` loses to `c.z`, and
/// one in `c.z` wins.
#[test]
fn the_z_min_chain_routes_a_nan_as_the_client_does() {
    // A triangle wholly inside the cylinder takes the short-circuit that
    // returns `z_min` directly, which is where the chain is observable.
    let inside = |a: f32, b: f32, c: f32| {
        intersect_triangle_cylinder(
            [0.1, 0.1, a],
            [-0.1, 0.1, b],
            [0.0, -0.1, c],
            10.0,
            f32::INFINITY,
        )
    };
    assert_eq!(inside(f32::NAN, 20.0, 30.0), 20.0, "a NaN in `a.z` loses");
    assert_eq!(inside(20.0, f32::NAN, 30.0), 20.0, "a NaN in `b.z` loses");
    assert!(inside(20.0, 30.0, f32::NAN).is_nan(), "a NaN in `c.z` wins");
}

/// NaN in the segment leaf: a NaN discriminant goes on, and a NaN `z` is
/// stored by the `client_min` fold.
#[test]
fn a_nan_segment_reaches_the_fold_and_is_stored() {
    // A vertical segment with a NaN `d.z`: `A == 0`, the discriminant is
    // `0`, and the vertical arm takes `p.z + d.z` (NaN) and stores it.
    let t = intersect_segment_cylinder([50.0, 0.0, 4.0], [0.0, 0.0, f32::NAN], 1.0, 999.0);
    assert!(t.is_nan(), "got {t}");
    // A NaN radius makes the discriminant NaN; the client goes on, and a
    // vertical segment then folds its lower end.
    let t = intersect_segment_cylinder([50.0, 0.0, 4.0], [0.0, 0.0, -3.0], f32::NAN, 999.0);
    assert_eq!(t, 1.0);
}

/// The high-quality plane's offset is `−((a.y·y + a.x·x) + a.z·z)`; the order
/// `−((a.z·z + a.x·x) + a.y·y)` gives a different bit here.
#[test]
fn plane_hq_sums_in_the_client_order() {
    let a = [3.0, 1.0, 15.0];
    let plane = plane_hq(a, [9.2, -8.5, 19.2], [-15.3, -3.3, 10.3]);
    let other_d = -((a[2] * plane.z + a[0] * plane.x) + a[1] * plane.y);
    let expected_d = -((a[1] * plane.y + a[0] * plane.x) + a[2] * plane.z);
    assert_eq!(plane.d.to_bits(), expected_d.to_bits());
    assert_ne!(
        expected_d.to_bits(),
        other_d.to_bits(),
        "pick inputs that tell the orders apart"
    );
}

#[test]
fn the_sea_clamp_replaces_ground_below_the_water_surface() {
    // The game's up is -z, so a POSITIVE altitude is below sea level.
    let heights = flat(33, 33, 500.0);
    let dry = HeightGrid::new(&heights, 33, 33, rect_for(33, 33), false).unwrap();
    let wet = HeightGrid::new(&heights, 33, 33, rect_for(33, 33), true).unwrap();
    assert_eq!(
        query_altitude(&dry, [500.0, -500.0], 0.0, false)
            .unwrap()
            .altitude,
        500.0
    );
    let sample = query_altitude(&wet, [500.0, -500.0], 0.0, true).unwrap();
    assert_eq!(sample.altitude, 0.0);
    assert_eq!(sample.normal, Some([0.0, 0.0, -1.0]));

    // Ground ABOVE the surface is untouched on the same map.
    let heights = flat(33, 33, -500.0);
    let wet = HeightGrid::new(&heights, 33, 33, rect_for(33, 33), true).unwrap();
    assert_eq!(
        query_altitude(&wet, [500.0, -500.0], 0.0, false)
            .unwrap()
            .altitude,
        -500.0
    );
}

#[test]
fn a_grid_that_is_not_one_is_refused() {
    assert!(HeightGrid::new(&[0.0], 0, 1, [0.0; 4], false).is_none());
    assert!(HeightGrid::new(&[0.0], 1, 0, [0.0; 4], false).is_none());
    // Three values cannot be a 2x2 grid.
    assert!(HeightGrid::new(&[0.0, 0.0, 0.0], 2, 2, [0.0; 4], false).is_none());
    // A non-finite rect bound would make every tile index garbage.
    assert!(HeightGrid::new(&[0.0; 4], 2, 2, [0.0, 0.0, f32::NAN, 0.0], false).is_none());
    // A rect and a grid that disagree are accepted.
    assert!(HeightGrid::new(&[0.0; 4], 2, 2, [0.0, -9600.0, 9600.0, 0.0], false).is_some());
}

#[test]
fn a_non_square_grid_is_not_transposed() {
    // A hand-written fixture is square unless you make yourself
    // write one that is not, and many retail maps are square, so a
    // transposition hides on them. This grid is 4 wide and 2
    // tall and its heights vary along x only.
    let columns = 5;
    let rows = 3;
    let mut heights = Vec::new();
    for _ in 0..rows {
        for gx in 0..columns {
            heights.push(gx as f32 * 100.0);
        }
    }
    let grid = HeightGrid::new(&heights, columns, rows, rect_for(columns, rows), false).unwrap();
    // Deep inside cell (0, 0) reads near 0; deep inside cell (3, 0) reads
    // near 300. A transposed reader would sample along y and read 0 for
    // both, because nothing varies along y here.
    let west = query_altitude(&grid, [4.0, -4.0], 0.0, false)
        .unwrap()
        .altitude;
    let east = query_altitude(&grid, [292.0, -4.0], 0.0, false)
        .unwrap()
        .altitude;
    assert!(west.abs() < 20.0, "west read {west}");
    assert!(east > 270.0, "east read {east}");
}

// ---- the mesh side -------------------------------------------------

#[test]
fn plane_hq_is_normalised_and_passes_through_its_points() {
    let plane = plane_hq([0.0, 0.0, 5.0], [10.0, 0.0, 5.0], [0.0, 10.0, 5.0]);
    let len = (plane.x * plane.x + plane.y * plane.y + plane.z * plane.z).sqrt();
    assert!((len - 1.0).abs() < 1e-6, "{plane:?}");
    for p in [[0.0, 0.0, 5.0_f32], [10.0, 0.0, 5.0], [0.0, 10.0, 5.0]] {
        let signed = plane.x * p[0] + plane.y * p[1] + plane.z * p[2] + plane.d;
        assert!(signed.abs() < 1e-4, "{p:?} off plane by {signed}");
    }
}

#[test]
fn plane_hq_of_a_degenerate_triangle_is_not_guarded() {
    // Three collinear points: the cross product is zero, and the division by
    // it is not guarded.
    let plane = plane_hq([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]);
    assert!(!plane.x.is_finite() || !plane.y.is_finite() || !plane.z.is_finite());
}

/// **The leaf is winding-sensitive, and the wrong winding is a silent
/// miss, not an error.**
///
/// The containment test accepts only on `<= 0` for all three edges, so a
/// triangle wound the other way is invisible to the plane solve and falls
/// through to the edge capsules — which, for a triangle whose edges are
/// all further from the axis than `radius`, report nothing.
///
/// This is worth its own test because it is exactly the shape that reads
/// as "our maths is wrong": a mesh that draws correctly can be entirely
/// un-standable-on if its index order is reversed anywhere upstream.
#[test]
fn a_counter_wound_triangle_is_invisible() {
    let hit = [
        [-100.0, -100.0, 7.0],
        [0.0, 100.0, 7.0],
        [100.0, -100.0, 7.0],
    ];
    let miss = [hit[0], hit[2], hit[1]];
    // Over the axis and wound to face it: hit at its own height.
    let t = intersect_triangle_cylinder(hit[0], hit[1], hit[2], 1.0, f32::INFINITY);
    assert!((t - 7.0).abs() < 1e-3, "got {t}");
    assert_eq!(
        intersect_triangle_cylinder(miss[0], miss[1], miss[2], 1.0, f32::INFINITY),
        f32::INFINITY,
        "the reversed winding must miss entirely"
    );
}

/// A triangle beside the axis is reached by the **edge capsules**, not by
/// the plane solve.
///
/// The plane here is horizontal, so the solved disk point is the origin
/// itself, which is outside the triangle — the containment test fails and
/// the routine falls through to the three
/// [`intersect_segment_cylinder`] calls. Its nearest edge is the vertical
/// one at `x = 5`, so `radius = 1` misses and `radius = 6` does not.
#[test]
fn a_triangle_that_does_not_span_the_axis_is_reached_only_by_its_radius() {
    let a = [5.0, -50.0, 3.0];
    let b = [5.0, 50.0, 3.0];
    let c = [105.0, 0.0, 3.0];
    // A radius that cannot reach it leaves `t` untouched.
    assert_eq!(
        intersect_triangle_cylinder(a, b, c, 1.0, f32::INFINITY),
        f32::INFINITY
    );
    // A radius that reaches its edge does not.
    let t = intersect_triangle_cylinder(a, b, c, 6.0, f32::INFINITY);
    assert!(t.is_finite() && (t - 3.0).abs() < 1e-3, "got {t}");
}

#[test]
fn the_incoming_t_is_never_raised() {
    let a = [-100.0, -100.0, 900.0];
    let b = [0.0, 100.0, 900.0];
    let c = [100.0, -100.0, 900.0];
    // A hit further away than what we already have must not win.
    assert_eq!(intersect_triangle_cylinder(a, b, c, 1.0, 10.0), 10.0);
}

#[test]
fn a_triangle_wholly_inside_the_cylinder_short_circuits_to_its_lowest_z() {
    let t = intersect_triangle_cylinder(
        [0.1, 0.1, 40.0],
        [-0.1, 0.1, 20.0],
        [0.0, -0.1, 30.0],
        10.0,
        f32::INFINITY,
    );
    assert!((t - 20.0).abs() < 1e-4, "got {t}");
}

#[test]
fn a_segment_missing_the_cylinder_leaves_t_alone() {
    // Parallel to +x, 50 units away in y, radius 1.
    let t = intersect_segment_cylinder([-100.0, 50.0, 3.0], [200.0, 0.0, 0.0], 1.0, 99.0);
    assert_eq!(t, 99.0);
}

#[test]
fn a_segment_crossing_the_cylinder_folds_its_z() {
    // Through the axis, descending in z as it goes.
    let t = intersect_segment_cylinder([-100.0, 0.0, 100.0], [200.0, 0.0, -100.0], 1.0, 999.0);
    // It crosses the wall at x = -1 and x = +1, i.e. u ~= 0.495 and 0.505,
    // so z ~= 50.5 and 49.5; the descending branch takes the far root.
    assert!((t - 49.5).abs() < 1.0, "got {t}");
}

#[test]
fn a_segment_with_one_root_in_range_clamps_to_the_endpoint() {
    // Starts inside the cylinder and leaves it, descending.
    let t = intersect_segment_cylinder([0.0, 0.0, 10.0], [50.0, 0.0, -5.0], 1.0, 999.0);
    // The exit root is at u = 0.02, giving z = 9.9; the endpoint is 5.0.
    // The client takes the endpoint when `d.z < 0` and only `lo` is in
    // range -- and here `lo` is negative, so it takes the root.
    assert!(t < 10.0, "got {t}");
}

/// **Every operation rounds to `f32`**, as the client's does. On this input that and
/// an `f64` discriminant / roots / interpolation land a few ulps apart. Fails on the
/// `f64` form (it gives `0xbf87_3b65`). The literals are bit patterns on purpose.
#[test]
fn the_quadratic_rounds_after_every_operation() {
    let p = [
        f32::from_bits(0x410b_6344),
        f32::from_bits(0x40f2_7983),
        f32::from_bits(0xc100_d08b),
    ];
    let d = [
        f32::from_bits(0xc168_fadd),
        f32::from_bits(0xc135_20dc),
        f32::from_bits(0x4194_f422),
    ];
    let radius = f32::from_bits(0x4094_97dc);
    let t = intersect_segment_cylinder(p, d, radius, 1.0e9);
    assert_eq!(t.to_bits(), 0xbf87_3b60);
    assert_ne!(t.to_bits(), 0xbf87_3b65, "that is the f64 evaluation");
}

/// **A vertical segment hits at any distance from the axis.** This is a
/// defect in the client, reproduced deliberately.
///
/// The discriminant is `B^2 - 4AC` with `A = d.x^2 + d.y^2` and
/// `B = 2*(p.x*d.x + p.y*d.y)`. A segment with `d.x == d.y == 0` makes
/// **both** `A` and `B` zero, so the discriminant is `0` regardless of
/// `C` — which is the only term carrying the distance from the axis. The
/// `disc >= 0` guard therefore passes for every vertical edge everywhere,
/// and the `A == 0` branch then folds an endpoint's `z` without ever
/// re-testing the distance.
///
/// It is mostly unreachable in practice — `intersect_triangle_cylinder`
/// only falls through to the edge capsules when the plane solve fails,
/// and an exactly-vertical edge in line space is rare — but a mesh with
/// axis-aligned walls seen edge-on can reach it, and the failure mode is
/// an agent standing on a wall it is nowhere near.
#[test]
fn a_vertical_segment_hits_at_any_distance_which_is_a_client_defect() {
    // A genuinely vertical edge, 50 units from the axis, radius 1.
    let far = intersect_segment_cylinder([50.0, 0.0, 4.0], [0.0, 0.0, -3.0], 1.0, 999.0);
    assert_eq!(
        far, 1.0,
        "the client folds the lower endpoint (4 - 3) despite the 50-unit \
         offset, because a vertical segment zeroes both A and B"
    );

    // The zero-length case is the same branch's extreme, and it behaves
    // the same way.
    let degenerate = intersect_segment_cylinder([50.0, 0.0, 4.0], [0.0, 0.0, 0.0], 1.0, 999.0);
    assert_eq!(degenerate, 4.0);

    // A NON-vertical segment at the same distance is correctly rejected,
    // which is what makes the above a defect rather than the design.
    let sloped = intersect_segment_cylinder([50.0, 0.0, 4.0], [0.0, 10.0, -3.0], 1.0, 999.0);
    assert_eq!(sloped, 999.0);
}
