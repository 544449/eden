//! The terrain march off the trivial case, the agent loop's clamp and NaN
//! root, and the altitude query's bridge leg. Expected values are worked by
//! hand, or by an independent `f64` reference that shares no code with the
//! port.

#![allow(
    clippy::float_cmp,
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::indexing_slicing,
    reason = "test fixtures with exact expected values"
)]

use super::Vec3;
use super::agent::{Bounds, Candidate, Cylinder, find_agent, intersect_cylinder};
use super::altitude::{FLOOR_LIFT, PropFloor, clamp_to_rect, intersect_floor, map_altitude_at};
use super::geoset::{
    Geoset, IDENTITY, OUT_BEHIND, OUT_BEYOND, OUT_X_NEG, OUT_X_POS, OUT_Y_NEG, OUT_Y_POS, Scratch,
    geoset_intersect_cylinder, intersect_ray, outcode_cylinder,
};
use super::terrain::{ChunkBounds, ray_on_terrain};
use super::tests::{QUAD_DOWN, quad};
use crate::intersect::{CELL_SIZE, HeightGrid};

/// The one-chunk test grid: 33 × 33 vertices over `[0, 3072]²`, row 0 at
/// `y = 3072` (north), so vertex `(c, r)` stands at `(96c, 3072 − 96r)`.
const SIDE: u32 = 33;
const RECT: [f32; 4] = [0.0, 0.0, 3072.0, 3072.0];

fn grid(heights: &[f32]) -> HeightGrid<'_> {
    HeightGrid::new(heights, SIDE, SIDE, RECT, false).unwrap()
}

fn vertex(heights: &[f32], c: u32, r: u32) -> [f64; 3] {
    [
        f64::from(c) * f64::from(CELL_SIZE),
        f64::from(RECT[3]) - f64::from(r) * f64::from(CELL_SIZE),
        f64::from(heights[(r * SIDE + c) as usize]),
    ]
}

/// Möller–Trumbore in `f64`, both sides: the ray parameter of a hit.
fn ray_triangle(o: [f64; 3], d: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> Option<f64> {
    let sub = |p: [f64; 3], q: [f64; 3]| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let cross = |p: [f64; 3], q: [f64; 3]| {
        [
            p[1] * q[2] - p[2] * q[1],
            p[2] * q[0] - p[0] * q[2],
            p[0] * q[1] - p[1] * q[0],
        ]
    };
    let dot = |p: [f64; 3], q: [f64; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = sub(o, a);
    let u = dot(s, p) / det;
    let q = cross(s, e1);
    let v = dot(d, q) / det;
    let t = dot(e2, q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some(t)
}

/// The nearest hit over every cell's two triangles, NE–SW diagonal:
/// `(NW, NE, SW)` and `(NE, SE, SW)`.
fn reference_hit(heights: &[f32], o: Vec3, d: Vec3) -> Option<f64> {
    let (o, d) = (o.map(f64::from), d.map(f64::from));
    let mut best: Option<f64> = None;
    for r in 0..SIDE - 1 {
        for c in 0..SIDE - 1 {
            let nw = vertex(heights, c, r);
            let ne = vertex(heights, c + 1, r);
            let sw = vertex(heights, c, r + 1);
            let se = vertex(heights, c + 1, r + 1);
            for (a, b, cc) in [(nw, ne, sw), (ne, se, sw)] {
                if let Some(t) = ray_triangle(o, d, a, b, cc) {
                    best = Some(best.map_or(t, |x| x.min(t)));
                }
            }
        }
    }
    best
}

/// An oblique ray over uneven ground, crossing more than three
/// cells on both axes before it lands, against the independent reference.
#[test]
fn an_oblique_ray_over_uneven_ground_lands_where_the_reference_says() {
    let mut heights = Vec::new();
    for r in 0..SIDE {
        for c in 0..SIDE {
            let h = 40.0 * ((c * 7 + r * 3) % 5) as f32 - 60.0 * ((c * 2 + r * 5) % 3) as f32;
            heights.push(h);
        }
    }
    let g = grid(&heights);
    let bounds = ChunkBounds::compute(&g).unwrap();
    let o = [200.0, 2900.0, -400.0];
    let len = (600.0_f32 * 600.0 + 500.0 * 500.0 + 300.0 * 300.0).sqrt();
    let d = [600.0 / len, -500.0 / len, 300.0 / len];
    let want = reference_hit(&heights, o, d).expect("the reference lands");
    let mut t = 25_000.0;
    assert!(ray_on_terrain(&g, &bounds, o, d, &mut t));
    assert!(
        (f64::from(t) - want).abs() < 0.05,
        "port {t} vs reference {want}"
    );
    let hit = [o[0] + d[0] * t, o[1] + d[1] * t];
    assert!(
        (hit[0] - o[0]).abs() > 3.0 * CELL_SIZE && (hit[1] - o[1]).abs() > 3.0 * CELL_SIZE,
        "the ray must cross cells on both axes: {hit:?}"
    );
}

/// The cell's split decides hit or miss. One raised vertex (the
/// SE corner of cell `(10, 10)`); a level ray parallel to the NE–SW
/// diagonal, five units into the NW half, crosses only flat triangles and
/// misses. Split NW–SE instead, the same ray meets a ridge 100 high.
#[test]
fn the_ne_sw_diagonal_decides_a_level_ray_over_a_raised_corner() {
    let mut heights = vec![0.0; (SIDE * SIDE) as usize];
    heights[(11 * SIDE + 11) as usize] = -200.0;
    let g = grid(&heights);
    let bounds = ChunkBounds::compute(&g).unwrap();
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let offset = 5.0 * s;
    // The cell's centre, (1008, 2064), moved 5 units toward NW.
    let centre = [1008.0 - offset, 2064.0 + offset];
    let o = [centre[0] - 300.0 * s, centre[1] - 300.0 * s, -50.0];
    let mut t = 25_000.0;
    assert!(!ray_on_terrain(&g, &bounds, o, [s, s, 0.0], &mut t));
    assert_eq!(t, 25_000.0);
    // Straight down at that point: the flat NW triangle, at 0.
    let mut t = 25_000.0;
    assert!(ray_on_terrain(
        &g,
        &bounds,
        [centre[0], centre[1], -500.0],
        [0.0, 0.0, 1.0],
        &mut t
    ));
    assert!((t - 500.0).abs() < 0.01, "{t}");
    // The mirror point in the SE half stands on the raised triangle: 5 of
    // the 96/√2 to the corner, so 200 · 5 / 67.88 ≈ 14.73 up.
    let mirror = [1008.0 + offset, 2064.0 - offset];
    let mut t = 25_000.0;
    assert!(ray_on_terrain(
        &g,
        &bounds,
        [mirror[0], mirror[1], -500.0],
        [0.0, 0.0, 1.0],
        &mut t
    ));
    assert!((t - (500.0 - 14.73)).abs() < 0.05, "{t}");
}

/// Triangle 1's west edge is exact. Column 11 is 96 down, so cell
/// `(10, 10)`'s triangle 1 rises westward at 1 : 1 from 0 at `x = 960`; the
/// cell west of it is flat 0. A ray going west and down crosses `x = 960`
/// half a unit up and lands on the flat cell at `x = 959.5`; triangle 1's
/// plane, extended past its edge, would take it at `x = 959.75`.
#[test]
fn triangle_one_ends_exactly_at_its_west_edge() {
    let mut heights = vec![0.0; (SIDE * SIDE) as usize];
    for r in 0..SIDE {
        heights[(r * SIDE + 11) as usize] = 96.0;
    }
    let g = grid(&heights);
    let bounds = ChunkBounds::compute(&g).unwrap();
    let s = std::f32::consts::FRAC_1_SQRT_2;
    // Row 10's top edge is y = 2112; ten units below it.
    let o = [1050.0, 2102.0, -90.5];
    let d = [-s, 0.0, s];
    let want = reference_hit(&heights, o, d).expect("the flat cell");
    let mut t = 25_000.0;
    assert!(ray_on_terrain(&g, &bounds, o, d, &mut t));
    assert!(
        (f64::from(t) - want).abs() < 0.05,
        "port {t} vs reference {want} (the plane extension is 0.35 nearer)"
    );
}

fn living(x: f32) -> Candidate {
    Candidate {
        rank: Some(1.0),
        cylinder: Cylinder {
            centre: [x, 0.0],
            z: 0.0,
            radius: 10.0,
            height: 100.0,
            bounds: Bounds::CharAlive,
            visible: true,
        },
        model_hit: None,
    }
}

/// A rank-1 agent whose penalised distance passes `t_max` is
/// clamped back to `t_max` and still picked.
#[test]
fn a_rank_one_hit_past_the_ray_end_is_clamped_and_picked() {
    let near = [0.0, 0.0, -50.0];
    let dir = [1.0, 0.0, 0.0];
    // The cylinder's near side at 890; 890 + 200 = 1090 > t_max 1000.
    assert_eq!(
        find_agent(&[living(900.0)], near, dir, 1000.0, None),
        Some(0)
    );
    // Beyond the ray's end it is not hit at all.
    assert_eq!(find_agent(&[living(1100.0)], near, dir, 1000.0, None), None);
}

/// The cylinder intersection keeps `tf` when the root compare is
/// unordered. Roots `(−inf, NaN)` come from an overflowing
/// `b` with a radius whose square is `inf`.
#[test]
fn an_unordered_root_compare_keeps_the_far_root() {
    let mut t = 0.0;
    assert!(intersect_cylinder(
        [0.0, 0.0],
        2.0e19,
        -10.0,
        0.0,
        [1.5e19, 0.0, -5.0],
        [1.2e19, 0.0, 0.0],
        &mut t
    ));
    assert!(t.is_nan(), "tf (NaN), not tn (−inf): {t}");
}

/// The cylinder outcode: `±r` bands with an inside of 0, a NaN inside too.
#[test]
fn the_cylinder_outcode_bands_x_and_y_and_codes_nan_inside() {
    assert_eq!(outcode_cylinder([0.5, -0.5, 1.0], 1.0, 10.0), 0);
    assert_eq!(
        outcode_cylinder([1.0, -1.0, 10.0], 1.0, 10.0),
        0,
        "the edges are in"
    );
    assert_eq!(
        outcode_cylinder([-2.0, 2.0, -1.0], 1.0, 10.0),
        OUT_X_NEG | OUT_Y_POS | OUT_BEHIND
    );
    assert_eq!(
        outcode_cylinder([2.0, -2.0, 11.0], 1.0, 10.0),
        OUT_X_POS | OUT_Y_NEG | OUT_BEYOND
    );
    assert_eq!(
        outcode_cylinder([f32::NAN, f32::NAN, f32::NAN], 1.0, 10.0),
        0
    );
}

/// The geoset cylinder entry: radius `0` is the ray, anything else the
/// cylinder — which reaches a quad the ray passes beside.
#[test]
fn a_cylinder_reaches_a_deck_the_ray_passes_beside() {
    let v = quad(10.0);
    let g = Geoset {
        vertices: &v,
        indices: &QUAD_DOWN,
    };
    let mut scratch = Scratch::default();
    let beside = [1.5, 0.0, -100.0];
    let down = [0.0, 0.0, 1.0];
    let mut t = f32::INFINITY;
    assert!(!geoset_intersect_cylinder(
        g,
        &IDENTITY,
        beside,
        down,
        0.0,
        &mut t,
        &mut scratch
    ));
    let mut ray_t = f32::INFINITY;
    assert!(!intersect_ray(
        g,
        &IDENTITY,
        beside,
        down,
        &mut ray_t,
        &mut scratch
    ));
    let mut t = f32::INFINITY;
    assert!(geoset_intersect_cylinder(
        g,
        &IDENTITY,
        beside,
        down,
        1.0,
        &mut t,
        &mut scratch
    ));
    assert_eq!(t, 110.0);
    // −0 is an ordered zero: the ray.
    let mut t = f32::INFINITY;
    assert!(!geoset_intersect_cylinder(
        g,
        &IDENTITY,
        beside,
        down,
        -0.0,
        &mut t,
        &mut scratch
    ));
}

/// The collision floor intersect: one geoset (the plane's layer), the
/// TOPMOST surface within 12000 above the point.
#[test]
fn the_floor_query_takes_the_topmost_surface_of_its_one_layer() {
    let (upper, lower) = (quad(20.0), quad(60.0));
    let two_decks = [
        Geoset {
            vertices: &upper,
            indices: &QUAD_DOWN,
        },
        Geoset {
            vertices: &lower,
            indices: &QUAD_DOWN,
        },
    ];
    let prop = PropFloor {
        world: IDENTITY,
        geosets: &two_decks,
    };
    let mut scratch = Scratch::default();
    // From the ground at 100, layer 0 is the deck at 20, layer 1 the one at 60.
    assert_eq!(
        intersect_floor(prop, [0.0, 0.0, 100.0], 0, 1.0, &mut scratch),
        Some(20.0)
    );
    assert_eq!(
        intersect_floor(prop, [0.0, 0.0, 100.0], 1, 1.0, &mut scratch),
        Some(60.0)
    );
    assert_eq!(
        intersect_floor(prop, [0.0, 0.0, 100.0], 2, 1.0, &mut scratch),
        None
    );
    // A deck more than 12000 above the point is out of reach.
    let far = quad(100.0 - FLOOR_LIFT - 1.0);
    let out_of_reach = [Geoset {
        vertices: &far,
        indices: &QUAD_DOWN,
    }];
    let prop = PropFloor {
        world: IDENTITY,
        geosets: &out_of_reach,
    };
    assert_eq!(
        intersect_floor(prop, [0.0, 0.0, 100.0], 0, 1.0, &mut scratch),
        None
    );
}

/// The clamp: inside is untouched; outside moves `min(1, extent)` inside per
/// axis; a NaN is outside and lands on the low edge; a rect narrower than
/// one unit insets by its own width.
#[test]
fn the_altitude_clamp_insets_by_at_most_one_unit() {
    let rect = [0.0, 0.0, 100.0, 50.0];
    assert_eq!(clamp_to_rect(rect, 100.0, 50.0), [100.0, 50.0], "closed");
    assert_eq!(clamp_to_rect(rect, 150.0, 20.0), [99.0, 20.0]);
    assert_eq!(clamp_to_rect(rect, -5.0, 70.0), [1.0, 49.0]);
    assert_eq!(clamp_to_rect(rect, f32::NAN, 20.0), [1.0, 20.0]);
    assert_eq!(clamp_to_rect([0.0, 0.0, 0.5, 50.0], 3.0, 20.0), [0.0, 20.0]);
}

/// The map altitude query's fold: plane 0 is the terrain; a prop plane takes the
/// higher of the terrain and the deck (`client_min`; up is −Z).
#[test]
fn the_altitude_takes_the_higher_of_ground_and_deck_on_a_prop_plane() {
    let heights = vec![100.0; (SIDE * SIDE) as usize];
    let g = grid(&heights);
    let deck = quad(0.0);
    let geosets = [Geoset {
        vertices: &deck,
        indices: &QUAD_DOWN,
    }];
    // The deck at z = 40, 200 × 200 (the scale applies to z too).
    let world = super::geoset::prop_world(
        [1000.0, 1000.0, 40.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, -1.0],
        100.0,
    );
    let prop_of = |plane: u32| {
        (plane == 3).then_some((
            PropFloor {
                world,
                geosets: &geosets,
            },
            0,
        ))
    };
    let mut scratch = Scratch::default();
    let at = |plane: u32, scratch: &mut Scratch| {
        map_altitude_at(
            RECT,
            Some(&g),
            (1000.0, 1000.0, plane),
            1.0,
            prop_of,
            scratch,
        )
    };
    assert_eq!(at(0, &mut scratch), 100.0, "the ground plane");
    assert_eq!(at(3, &mut scratch), 40.0, "the deck");
    assert_eq!(at(4, &mut scratch), 100.0, "a plane with no prop");
    // No terrain: a miss reads 0, and the deck (40) is below that.
    let none = map_altitude_at(RECT, None, (1000.0, 1000.0, 3), 1.0, prop_of, &mut scratch);
    assert_eq!(none, 0.0);
}
