#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    reason = "hand-built fixtures: every value is a small literal, compared exactly"
)]

use super::*;
use crate::map::bloat::path::NO_PORTAL;

/// A `width × height` grid over `{0, 0, 96·w, 96·h}`, every triangle
/// `flags` at angle 0.
fn grid(width: u32, height: u32, flags: u32) -> Grid {
    Grid {
        width,
        height,
        rect: [0.0, 0.0, 96.0 * width as f32, 96.0 * height as f32],
        tris: vec![Tri { angle: 0.0, flags }; (width * height * 2) as usize],
    }
}

fn flags_of(g: &Grid, x: u32, y: u32) -> [u32; 2] {
    let i = g.cell(x, y);
    [g.tris[i].flags, g.tris[i + 1].flags]
}

fn point(x: f32, y: f32, flags: u32) -> TracePoint {
    TracePoint { x, y, flags }
}

// ---- classification ----

/// `p` first (its depth is the water rule's), then `q`, `r`.
fn tri(level: u32, water: bool, p: [f32; 3], q: [f32; 3], r: [f32; 3]) -> Tri {
    classify(angles(level), water, p, q, r)
}

#[test]
fn a_flat_triangle_is_walkable() {
    let t = tri(
        0,
        false,
        [0.0, 0.0, 0.0],
        [96.0, 0.0, 0.0],
        [0.0, -96.0, 0.0],
    );
    assert_eq!(t.flags, 0);
    // The client's inverse square root is a table: flat ground measures ~4.5°, not 0.
    assert!(t.angle < 0.1, "{}", t.angle);
}

#[test]
fn a_32_degree_slope_is_steep_below_level_2_and_walkable_from_it() {
    // z = −60/96 · x: atan(0.625) = 32°, between 30° and 35°.
    let (p, q, r) = ([0.0, 0.0, 0.0], [96.0, 0.0, -60.0], [0.0, -96.0, 0.0]);
    assert_eq!(tri(1, false, p, q, r).flags, TRI_STEEP);
    assert_eq!(tri(2, false, p, q, r).flags, 0);
}

#[test]
fn a_40_degree_slope_is_a_wall_below_level_2() {
    // atan(80/96) = 39.8°, past 35°.
    let (p, q, r) = ([0.0, 0.0, 0.0], [96.0, 0.0, -80.0], [0.0, -96.0, 0.0]);
    assert_eq!(tri(0, false, p, q, r).flags, TRI_BLOCKED);
    assert_eq!(tri(2, false, p, q, r).flags, 0);
}

#[test]
fn three_corners_deeper_than_40_are_blocked_even_when_flat() {
    let t = tri(
        0,
        false,
        [0.0, 0.0, 41.0],
        [96.0, 0.0, 41.0],
        [0.0, -96.0, 41.0],
    );
    assert_eq!(t.flags, TRI_BLOCKED);
    // One corner at exactly 40 keeps it walkable (strict `>`).
    let t = tri(
        0,
        false,
        [0.0, 0.0, 40.0],
        [96.0, 0.0, 41.0],
        [0.0, -96.0, 41.0],
    );
    assert_eq!(t.flags, 0);
}

#[test]
fn the_water_rule_clears_a_wall_at_or_below_zero() {
    let (q, r) = ([96.0, 0.0, -200.0], [0.0, -96.0, 0.0]);
    assert_eq!(tri(0, true, [0.0, 0.0, 0.0], q, r).flags, 0);
    // Above the zero plane (negative z) the rule does not apply.
    assert_eq!(tri(0, true, [0.0, 0.0, -1.0], q, r).flags, TRI_BLOCKED);
    // Without the map flag it never applies.
    assert_eq!(tri(0, false, [0.0, 0.0, 0.0], q, r).flags, TRI_BLOCKED);
}

/// A NaN decides each of the per-triangle tests as the client does (every
/// compare puts an unordered result on the not-taken side): a
/// NaN depth is not deep and not at or below zero; a NaN angle is neither a
/// wall nor steep — walkable. Fed to [`flags`] directly, because heights
/// alone do not make a NaN angle: a NaN `s` goes through the inverse-square-root
/// table to a finite value, as the client's does. Chosen against the outcomes
/// a NaN could flip: the other two corners deep (a NaN read as deep blocks), a
/// steep angle with a NaN depth under the water rule (a NaN read as at or below
/// zero clears it), and a NaN angle on shallow corners (a NaN read as a wall or
/// as steep sets a flag).
///
/// Fails when any of `flags`' three predicates is written as `!(x <= limit)` /
/// `!(z < 0.0)`.
#[test]
fn a_nan_depth_or_angle_decides_as_the_client_does() {
    let nan = f32::NAN;
    let (gentle, flat, wall) = (angles(0), 0.0, 1.0);
    for water in [false, true] {
        assert_eq!(
            flags(gentle, water, [41.0, nan, 41.0], flat),
            0,
            "a NaN corner is not deep (water {water})"
        );
        assert_eq!(
            flags(gentle, water, [0.0, 0.0, 0.0], f64::NAN),
            0,
            "a NaN angle is neither a wall nor steep (water {water})"
        );
    }
    assert_eq!(
        flags(gentle, true, [nan, 0.0, 0.0], wall),
        TRI_BLOCKED,
        "a NaN depth is not at or below zero"
    );
    // The controls: each predicate fires on an ordered value.
    assert_eq!(flags(gentle, false, [41.0, 41.0, 41.0], flat), TRI_BLOCKED);
    assert_eq!(flags(gentle, true, [0.0, 0.0, 0.0], wall), 0);
    assert_eq!(flags(gentle, false, [0.0, 0.0, 0.0], wall), TRI_BLOCKED);
    assert_eq!(flags(gentle, false, [0.0, 0.0, 0.0], 0.55), TRI_STEEP);
    // Infinities are ordered: +∞ is deep and at or below zero (`z` is down).
    let inf = f32::INFINITY;
    assert_eq!(flags(gentle, false, [inf, inf, inf], flat), TRI_BLOCKED);
    assert_eq!(flags(gentle, true, [inf, 0.0, 0.0], wall), 0);
}

// ---- the grid ----

#[test]
fn mark_block_flags_the_5x5_window_and_assigns_the_seed_cell() {
    let mut g = grid(7, 7, TRI_BLOCKED);
    g.mark_block(3, 3);
    for y in 0..7 {
        for x in 0..7 {
            let want = if (x, y) == (3, 3) {
                [TRI_SEED_CELL; 2]
            } else if (1..=5).contains(&x) && (1..=5).contains(&y) {
                [TRI_BLOCKED | TRI_NEAR_SEED; 2]
            } else {
                [TRI_BLOCKED; 2]
            };
            assert_eq!(flags_of(&g, x, y), want, "cell ({x},{y})");
        }
    }
}

#[test]
fn mark_block_clamps_at_the_grid_edge() {
    let mut g = grid(4, 4, 0);
    g.mark_block(0, 0);
    assert_eq!(flags_of(&g, 2, 2), [TRI_NEAR_SEED; 2]);
    assert_eq!(flags_of(&g, 3, 0), [0; 2]);
    assert_eq!(flags_of(&g, 0, 0), [TRI_SEED_CELL; 2]);
}

#[test]
fn the_border_ring_is_blocked_at_a_right_angle() {
    let mut g = grid(4, 3, 0);
    border(&mut g);
    for y in 0..3 {
        for x in 0..4 {
            let ring = x == 0 || y == 0 || x == 3 || y == 2;
            let i = g.cell(x, y);
            for t in &g.tris[i..i + 2] {
                assert_eq!(t.flags, if ring { TRI_BLOCKED } else { 0 }, "({x},{y})");
                assert_eq!(t.angle, if ring { BORDER_ANGLE } else { 0.0 });
            }
        }
    }
}

#[test]
fn passability_copies_the_last_column_and_row() {
    // dim 2×2 heights, one interior cell (1,1); column 2 and row 2 copy it.
    let heights = [0.0, 0.0, 0.0, -300.0];
    let input = FloodInput {
        level: 0,
        water: false,
        dims: (2, 2),
        heights: &heights,
        origin: [0.0, 192.0],
        starts: &[],
        portals: &[],
    };
    let g = build_grid(&input).expect("grid");
    assert_eq!((g.width, g.height), (4, 4));
    let cell = flags_of(&g, 1, 1);
    assert_eq!(cell[1], TRI_BLOCKED, "the steep lower-right triangle");
    assert_eq!(flags_of(&g, 2, 1), cell);
    assert_eq!(flags_of(&g, 1, 2), cell);
    assert_eq!(flags_of(&g, 2, 2), cell);
}

#[test]
fn a_grid_under_2x2_heights_is_refused() {
    let input = FloodInput {
        level: 0,
        water: false,
        dims: (1, 2),
        heights: &[0.0, 0.0],
        origin: [0.0, 0.0],
        starts: &[],
        portals: &[],
    };
    assert_eq!(build_grid(&input).err(), Some(PathBloatError::Heights));
}

#[test]
fn an_odd_portal_point_count_is_refused() {
    let mut g = grid(4, 4, 0);
    assert_eq!(
        portal_raster(&mut g, &[[10.0, 10.0]]),
        Err(PathBloatError::OddPortalPoints)
    );
}

#[test]
fn a_portal_line_marks_every_cell_it_crosses() {
    let mut g = grid(8, 3, 0);
    portal_raster(&mut g, &[[48.0, 144.0], [700.0, 144.0]]).expect("raster");
    for x in 0..8 {
        assert_eq!(flags_of(&g, x, 1), [TRI_SEED_CELL; 2], "({x},1)");
    }
}

#[test]
fn the_start_cell_picks_triangle_1_past_the_diagonal() {
    let g = grid(4, 4, 0);
    // Cell (1, 1): x in [96, 192), y in (192, 288] from the top 384.
    let top = 384.0;
    assert_eq!(start_tri(&g, [100.0, top - 100.0]), Ok(g.cell(1, 1)));
    assert_eq!(start_tri(&g, [190.0, top - 190.0]), Ok(g.cell(1, 1) + 1));
    // On the diagonal (sum exactly 1): triangle 0 (strict `>`).
    assert_eq!(start_tri(&g, [144.0, top - 144.0]), Ok(g.cell(1, 1)));
    assert_eq!(
        start_tri(&g, [-1.0, 10.0]),
        Err(PathBloatError::StartOutside)
    );
}

#[test]
fn the_start_block_clamps_the_point_into_the_grid() {
    let rect = [0.0, 0.0, 384.0, 384.0];
    assert_eq!(start_block(rect, [100.0, 284.0]), (1, 1));
    assert_eq!(start_block(rect, [-500.0, 900.0]), (0, 0));
    assert_eq!(start_block(rect, [900.0, -900.0]), (4, 4));
}

// ---- the flood ----

/// A 4×3 grid whose border is blocked and whose interior is the two cells
/// (1,1), (2,1): triangles 10, 11, 12, 13.
fn corridor(steep_angle: f32) -> Grid {
    let mut g = grid(4, 3, 0);
    border(&mut g);
    g.tris[11].angle = 0.1;
    g.tris[12] = Tri {
        angle: steep_angle,
        flags: TRI_STEEP,
    };
    g
}

fn visited(g: &Grid) -> Vec<usize> {
    (0..g.tris.len())
        .filter(|&i| g.tris[i].flags & TRI_VISITED != 0)
        .collect()
}

#[test]
fn a_steep_triangle_is_entered_only_from_a_similar_slope() {
    let step = angles(0).step;
    let mut g = corridor(0.5);
    flood_fill(&mut g, 10, step).expect("flood");
    assert_eq!(visited(&g), vec![10, 11]);
    let mut g = corridor(0.3);
    flood_fill(&mut g, 10, step).expect("flood");
    assert_eq!(visited(&g), vec![10, 11, 12, 13]);
}

#[test]
fn a_blocked_start_floods_nothing() {
    let mut g = corridor(0.3);
    g.tris[10].flags = TRI_BLOCKED;
    flood_fill(&mut g, 10, 1.0).expect("flood");
    assert_eq!(visited(&g), []);
}

// ---- the edge scan and the trace ----

#[test]
fn one_visited_cell_traces_its_four_corners_in_the_clients_order() {
    let mut g = grid(3, 3, 0);
    g.tris[8].flags = TRI_VISITED;
    g.tris[9].flags = TRI_VISITED;
    let mut edges = scan_edges(&g).expect("scan");
    let order: Vec<_> = edges
        .list
        .iter()
        .flatten()
        .map(|e| (e.from, e.to, e.dir))
        .collect();
    assert_eq!(
        order,
        vec![
            ((1, 2), (1, 1), 2),
            ((1, 1), (2, 1), 0),
            ((2, 1), (2, 2), 3),
            ((2, 2), (1, 2), 1),
        ]
    );
    let e0 = edges.take_first().expect("an edge");
    let lattice = trace_loop(&g, &mut edges, e0).expect("trace");
    let corners: Vec<_> = lattice.iter().map(|(p, _)| *p).collect();
    assert_eq!(corners, vec![(1, 2), (1, 1), (2, 1), (2, 2), (1, 2)]);
    assert_eq!(edges.live, 0);
}

#[test]
fn one_visited_triangle_traces_its_diagonal() {
    let mut g = grid(3, 3, 0);
    g.tris[8].flags = TRI_VISITED;
    let mut edges = scan_edges(&g).expect("scan");
    let order: Vec<_> = edges
        .list
        .iter()
        .flatten()
        .map(|e| (e.from, e.to, e.dir))
        .collect();
    assert_eq!(
        order,
        vec![
            ((2, 1), (1, 2), 5),
            ((1, 2), (1, 1), 2),
            ((1, 1), (2, 1), 0)
        ]
    );
    let e0 = edges.take_first().expect("an edge");
    let lattice = trace_loop(&g, &mut edges, e0).expect("trace");
    let corners: Vec<_> = lattice.iter().map(|(p, _)| *p).collect();
    assert_eq!(corners, vec![(2, 1), (1, 2), (1, 1), (2, 1)]);
}

#[test]
fn a_loop_with_a_missing_edge_is_a_trace_error() {
    let mut g = grid(3, 3, 0);
    g.tris[8].flags = TRI_VISITED;
    g.tris[9].flags = TRI_VISITED;
    let mut edges = scan_edges(&g).expect("scan");
    let e0 = edges.take_first().expect("an edge");
    edges.take((1, 1), (2, 1));
    assert_eq!(trace_loop(&g, &mut edges, e0), Err(PathBloatError::Trace));
}

// ---- the simplifier ----

fn strikes(pts: &[TracePoint], grid: &Grid) -> bool {
    let mut tracer = grid.tracer();
    strike(grid, &mut tracer, pts, 0, pts.len() - 1)
}

#[test]
fn a_point_right_of_the_chord_is_a_strike_and_left_is_not() {
    let g = grid(1, 1, 0);
    let right = [
        point(0.0, 0.0, 0),
        point(10.0, 96.0, 0),
        point(0.0, 192.0, 0),
    ];
    let left = [
        point(0.0, 0.0, 0),
        point(-10.0, 96.0, 0),
        point(0.0, 192.0, 0),
    ];
    assert!(strikes(&right, &g));
    assert!(!strikes(&left, &g));
}

#[test]
fn a_deviation_past_136_is_a_strike() {
    let g = grid(1, 1, 0);
    let far = [
        point(0.0, 0.0, 0),
        point(-137.0, 96.0, 0),
        point(0.0, 192.0, 0),
    ];
    let near = [
        point(0.0, 0.0, 0),
        point(-135.0, 96.0, 0),
        point(0.0, 192.0, 0),
    ];
    assert!(strikes(&far, &g));
    assert!(!strikes(&near, &g));
}

#[test]
fn an_accumulated_deviation_past_300_is_a_strike() {
    let g = grid(1, 1, 0);
    let run = |n: usize| -> Vec<TracePoint> {
        let mut pts = vec![point(0.0, 0.0, 0)];
        for i in 1..=n {
            pts.push(point(-99.0, 10.0 * i as f32, 0));
        }
        pts.push(point(0.0, 10.0 * (n + 1) as f32, 0));
        pts
    };
    // Each point is ~99 from the chord, under 136: three sum to ~297, four
    // to ~396.
    assert!(!strikes(&run(3), &g));
    assert!(strikes(&run(4), &g));
}

#[test]
fn a_near_seed_point_strikes_when_the_chord_crosses_a_seed_cell() {
    let mut g = grid(3, 3, 0);
    let i = g.cell(1, 1);
    g.tris[i].flags = TRI_SEED;
    let pts = |flags| {
        [
            point(48.0, 48.0, 0),
            point(40.0, 150.0, flags),
            point(48.0, 240.0, 0),
        ]
    };
    // The chord x = 48 stays in column 0: no seed crossed.
    assert!(!strikes(&pts(TRI_NEAR_SEED), &g));
    let diag = |flags| {
        [
            point(48.0, 48.0, 0),
            point(100.0, 160.0, flags),
            point(240.0, 240.0, 0),
        ]
    };
    assert!(strikes(&diag(TRI_NEAR_SEED), &g));
    assert!(!strikes(&diag(0), &g));
}

#[test]
fn a_sharp_corner_moves_onto_the_longer_leg_and_rounds() {
    // q = (0, 0), p = (100, 10.4), r = (0, 20): the legs point back almost
    // the same way (cos² > 0.75); the longer leg is p → q.
    let mut pts = [
        point(0.0, 0.0, 0),
        point(100.0, 10.4, 0),
        point(0.0, 20.0, 0),
        point(-50.0, 10.0, 0),
        point(0.0, 0.0, 0),
    ];
    relax_corners(&mut pts, 5, IntensityRounding::HalfAway);
    // The projection of r onto p → q: rounded to integers.
    assert_eq!((pts[1].x, pts[1].y), (2.0, 0.0));
}

// ---- segments ----

#[test]
fn a_segment_runs_from_the_higher_point_and_ties_take_the_larger_x() {
    let mut segs = Vec::new();
    let polys = [
        point(0.0, 0.0, 0),
        point(5.0, 9.0, 0),
        point(1.0, 9.0, 0),
        point(1.0, 9.0, 0),
        point(0.0, 0.0, POINT_END),
    ];
    // The pair (1,9)→(1,9) is zero length: an error, as the client asserts.
    assert_eq!(
        emit_segments(&polys, &mut segs),
        Err(PathBloatError::ZeroFloodSegment)
    );
    assert_eq!(segs.len(), 2);
    assert_eq!((segs[0].a, segs[0].b), ([5.0, 9.0], [0.0, 0.0]));
    assert_eq!((segs[1].a, segs[1].b), ([5.0, 9.0], [1.0, 9.0]));
    assert_eq!(segs[1].d, [-4.0, 0.0]);
    assert_eq!((segs[1].map, segs[1].portal), (0, NO_PORTAL));
}

#[test]
fn polylines_end_at_their_terminators() {
    let mut segs = Vec::new();
    let polys = [
        point(0.0, 0.0, 0),
        point(0.0, 9.0, 0),
        point(0.0, 0.0, POINT_END),
        point(3.0, 3.0, 0),
        point(4.0, 3.0, 0),
        point(0.0, 0.0, POINT_END),
    ];
    emit_segments(&polys, &mut segs).expect("segments");
    assert_eq!(segs.len(), 2, "no segment bridges two polylines");
}

#[test]
fn the_shuffle_draws_modulo_the_full_count_from_the_last() {
    // ClientRandom(0): 264553971, 1346969079, 182032190, 1520243613, 2015741486
    // → j = 1, 4, 0, 3, 1 for i = 4..0.
    let mut segs: Vec<Segment> = (0..5)
        .map(|i| Segment::between([f64::from(i), 1.0], [f64::from(i), 0.0], 0, NO_PORTAL))
        .collect();
    shuffle(&mut segs);
    let order: Vec<f64> = segs.iter().map(|s| s.a[0]).collect();
    assert_eq!(order, vec![1.0, 2.0, 0.0, 4.0, 3.0]);
}

// ---- the flood over several start points ----

/// Flat `8 × 8` terrain over `{0, 0, 768, 768}` with a ridge of deep cells
/// down column 4, so the starts below fall in two regions.
const FLAT: (u32, u32) = (8, 8);

fn flat_heights() -> Vec<f32> {
    (0..FLAT.0 * FLAT.1)
        .map(|i| if i % FLAT.0 == 4 { -300.0 } else { 0.0 })
        .collect()
}

fn flood_input<'a>(heights: &'a [f32], starts: &'a [[f32; 2]]) -> FloodInput<'a> {
    FloodInput {
        level: 0,
        water: false,
        dims: FLAT,
        heights,
        origin: [0.0, 768.0],
        starts,
        portals: &[],
    }
}

/// FNV-1a over every field of every segment, in order.
fn fingerprint(segs: &[Segment]) -> u64 {
    let words = segs.iter().flat_map(|s| {
        [s.a, s.b, s.d]
            .into_iter()
            .flatten()
            .map(f64::to_bits)
            .chain([u64::from(s.map), u64::from(s.portal)])
    });
    words.fold(0xcbf2_9ce4_8422_2325, |h, w| {
        w.to_le_bytes()
            .iter()
            .fold(h, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
    })
}

/// Starts in both regions, one region twice: the flood re-emits every region
/// traced so far for each start, as the client does. **Fails if** a start's
/// output is dropped or changed (the plane checksum would no longer match the
/// server's).
#[test]
fn several_starts_emit_what_the_client_emits() {
    let heights = flat_heights();
    let starts = [
        [100.0, 300.0],
        [150.0, 400.0],
        [600.0, 300.0],
        [120.0, 500.0],
    ];
    let segs = flood_segments(
        &flood_input(&heights, &starts),
        IntensityRounding::HalfAway,
        usize::MAX,
    )
    .expect("floods");
    assert_eq!(
        (segs.len(), fingerprint(&segs)),
        (24, 17_442_478_261_233_016_085),
        "the segments: 4 + 4 + 8 + 8"
    );
}

/// Thousands of starts in one region stop at the segment limit rather than
/// rescanning the grid and re-emitting its boundary for every start.
/// **Fails if** the limit is only checked after the loop.
#[test]
fn many_starts_in_one_region_stop_at_the_segment_limit() {
    /// Starts, all in the left region, and the limit.
    const STARTS: usize = 4000;
    const LIMIT: usize = 1000;
    let heights = flat_heights();
    let starts = vec![[100.0, 300.0]; STARTS];
    let result = flood_segments(
        &flood_input(&heights, &starts),
        IntensityRounding::HalfAway,
        LIMIT,
    );
    assert!(
        matches!(result, Err(PathBloatError::TooManySegments { cap: LIMIT })),
        "not refused: {:?}",
        result.map(|s| s.len())
    );
}
