//! Synthetic fixtures for the pick: every expected value is worked by hand
//! from the client's rules, not read back from the code under test.

#![allow(
    clippy::float_cmp,
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::indexing_slicing,
    reason = "test fixtures with exact expected values"
)]

use super::agent::{
    Bounds, Candidate, Cylinder, find_agent, intersect_cylinder, intersect_line_circle,
};
use super::geoset::{Geoset, IDENTITY, Scratch, first_geoset_hit, intersect_ray, prop_world};
use super::map::{
    GROUND_PLANE, Ground, WALK_RAY_LENGTH, WalkableProp, map_query_intersection, walkable_prop_hit,
};
use super::terrain::{ChunkBounds, TERRAIN_RAY_CAP, query_intersection, ray_on_terrain};
use super::{
    FRUSTUM_NEAR_W, GR_MATRIX_NON_UNIFORM_SCALE, GR_MATRIX_SCALE, Matrix, frustum_point,
    ndc_from_pixel, pick_ray,
};
use crate::intersect::HeightGrid;

const VIEW_IDENTITY: Matrix = Matrix {
    rows: IDENTITY,
    flags: 0,
};

/// A frustum inverse with the near plane at `near` and half extents `hw`,
/// `hh` (the client's rows for a symmetric rect).
fn frustum(near: f32, hw: f32, hh: f32) -> [[f32; 4]; 3] {
    [
        [hw, 0.0, 0.0, 0.0],
        [0.0, hh, 0.0, 0.0],
        [0.0, 0.0, near, 0.0],
    ]
}

#[test]
fn the_ray_starts_at_the_near_point_not_the_eye() {
    let f = frustum(16.0, 8.0, 4.0);
    let near = frustum_point(&f, &VIEW_IDENTITY, 0.5, -0.25, true).unwrap();
    // (x·w·hw, y·w·hh, w·near), w = 2^-10.
    assert_eq!(
        near,
        [
            0.5 * FRUSTUM_NEAR_W * 8.0,
            -0.25 * FRUSTUM_NEAR_W * 4.0,
            FRUSTUM_NEAR_W * 16.0
        ]
    );
    let far = frustum_point(&f, &VIEW_IDENTITY, 0.5, -0.25, false).unwrap();
    assert_eq!(far, [4.0, -1.0, 16.0]);
    let ray = pick_ray(&f, &VIEW_IDENTITY, [0.5, -0.25]).unwrap();
    assert_eq!(ray.origin, near);
    let len = ray.dir.iter().map(|c| c * c).sum::<f32>().sqrt();
    assert!((len - 1.0).abs() < 0.01, "table-normalised: {len}");
    assert!(ray.dir[2] > 0.0 && ray.dir[0] > 0.0 && ray.dir[1] < 0.0);
}

#[test]
fn the_view_is_undone_transposed_and_a_non_uniform_scale_is_refused() {
    // A view translating world by (-100, 0, 0): world = view + (100, 0, 0).
    let view = Matrix {
        rows: [
            [1.0, 0.0, 0.0, -100.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
        flags: 0,
    };
    let p = frustum_point(&frustum(1.0, 1.0, 1.0), &view, 0.0, 0.0, false).unwrap();
    assert_eq!(p, [100.0, 0.0, 1.0]);
    let bad = Matrix {
        flags: GR_MATRIX_SCALE | GR_MATRIX_NON_UNIFORM_SCALE,
        ..view
    };
    assert!(frustum_point(&frustum(1.0, 1.0, 1.0), &bad, 0.0, 0.0, false).is_none());
}

/// A flat 32 × 32-cell grid (one chunk) at height `z`, over `[0, 3072]²`.
fn flat(z: f32) -> Vec<f32> {
    vec![z; 33 * 33]
}

fn grid(heights: &[f32], water: bool) -> HeightGrid<'_> {
    HeightGrid::new(heights, 33, 33, [0.0, 0.0, 3072.0, 3072.0], water).unwrap()
}

#[test]
fn a_ray_straight_down_hits_flat_ground_at_its_height() {
    let heights = flat(100.0);
    let g = grid(&heights, false);
    let bounds = ChunkBounds::compute(&g).unwrap();
    let mut t = 25_000.0;
    // From 500 above (up is -Z) at the centre of a cell, straight down (+z).
    assert!(ray_on_terrain(
        &g,
        &bounds,
        [1000.0, 1000.0, -500.0],
        [0.0, 0.0, 1.0],
        &mut t
    ));
    // Not exactly 600: the triangle normal is the TABLE inverse square root's, so
    // the plane's offset carries its rounding into the fraction.
    assert!(near(t, 600.0), "{t}");
}

/// Within the table inverse square root's reach on a terrain plane.
fn near(t: f32, want: f32) -> bool {
    (t - want).abs() <= want * 1e-6
}

#[test]
fn a_ray_from_below_passes_through_the_ground() {
    let heights = flat(100.0);
    let g = grid(&heights, false);
    let bounds = ChunkBounds::compute(&g).unwrap();
    let mut t = 25_000.0;
    // Travelling up (-z) from below: the faces point up and are culled.
    assert!(!ray_on_terrain(
        &g,
        &bounds,
        [1000.0, 1000.0, 500.0],
        [0.0, 0.0, -1.0],
        &mut t
    ));
    assert_eq!(t, 25_000.0, "untouched on a miss");
}

#[test]
fn a_segment_that_never_enters_the_map_is_a_miss_that_writes_nothing() {
    let heights = flat(100.0);
    let g = grid(&heights, true);
    let bounds = ChunkBounds::compute(&g).unwrap();
    let mut out = -7.0;
    assert!(!query_intersection(
        &g,
        &bounds,
        [-10.0, -10.0, -500.0],
        [-20.0, -20.0, 500.0],
        0.0,
        &mut out
    ));
    assert_eq!(out, -7.0);
}

#[test]
fn the_sea_plane_wins_over_deeper_ground_and_loses_to_higher() {
    // Ground at +50 (below the water surface z = 0).
    let deep = flat(50.0);
    let g = grid(&deep, true);
    let bounds = ChunkBounds::compute(&g).unwrap();
    let mut t = 25_000.0;
    assert!(ray_on_terrain(
        &g,
        &bounds,
        [1000.0, 1000.0, -500.0],
        [0.0, 0.0, 1.0],
        &mut t
    ));
    assert_eq!(t, 500.0, "the water surface");
    // Ground at -50 (above the water).
    let high = flat(-50.0);
    let g = grid(&high, true);
    let bounds = ChunkBounds::compute(&g).unwrap();
    let mut t = 25_000.0;
    assert!(ray_on_terrain(
        &g,
        &bounds,
        [1000.0, 1000.0, -500.0],
        [0.0, 0.0, 1.0],
        &mut t
    ));
    assert!(near(t, 450.0), "the ground: {t}");
}

#[test]
fn the_terrain_ray_is_capped_at_forty_thousand() {
    let heights = flat(100.0);
    let g = grid(&heights, false);
    let bounds = ChunkBounds::compute(&g).unwrap();
    // A ray that would reach the ground only after 40000 units.
    let mut t = 60_000.0;
    assert!(!ray_on_terrain(
        &g,
        &bounds,
        [1000.0, 1000.0, -45_000.0],
        [0.0, 0.0, 1.0],
        &mut t
    ));
    assert_eq!(TERRAIN_RAY_CAP, 40_000.0);
}

#[test]
fn a_grid_that_is_not_whole_chunks_has_no_bounds() {
    let heights = vec![0.0; 34 * 33];
    let g = HeightGrid::new(&heights, 34, 33, [0.0, 0.0, 3168.0, 3072.0], false).unwrap();
    assert!(ChunkBounds::compute(&g).is_none());
}

/// A unit quad at `z` in model space, `[-1, 1]²`, as two triangles wound so
/// a ray travelling `+z` (down) meets their front.
pub(super) fn quad(z: f32) -> Vec<[f32; 3]> {
    vec![
        [-1.0, -1.0, z],
        [1.0, -1.0, z],
        [1.0, 1.0, z],
        [-1.0, 1.0, z],
    ]
}

pub(super) const QUAD_DOWN: [u16; 6] = [0, 2, 1, 0, 3, 2];
const QUAD_UP: [u16; 6] = [0, 1, 2, 0, 2, 3];

#[test]
fn a_prop_quad_is_hit_from_its_front_and_not_its_back() {
    let v = quad(10.0);
    let mut scratch = Scratch::default();
    let mut t = 25_000.0;
    let front = Geoset {
        vertices: &v,
        indices: &QUAD_DOWN,
    };
    assert!(intersect_ray(
        front,
        &IDENTITY,
        [0.25, 0.25, -100.0],
        [0.0, 0.0, 1.0],
        &mut t,
        &mut scratch
    ));
    assert_eq!(t, 110.0);
    let back = Geoset {
        vertices: &v,
        indices: &QUAD_UP,
    };
    let mut t = 25_000.0;
    assert!(!intersect_ray(
        back,
        &IDENTITY,
        [0.25, 0.25, -100.0],
        [0.0, 0.0, 1.0],
        &mut t,
        &mut scratch
    ));
}

#[test]
fn the_first_geoset_that_hits_wins_not_the_nearest() {
    let far = quad(50.0);
    let near = quad(10.0);
    let geosets = [
        Geoset {
            vertices: &far,
            indices: &QUAD_DOWN,
        },
        Geoset {
            vertices: &near,
            indices: &QUAD_DOWN,
        },
    ];
    let mut scratch = Scratch::default();
    let mut t = 25_000.0;
    let layer = first_geoset_hit(
        &geosets,
        &IDENTITY,
        [0.25, 0.25, -100.0],
        [0.0, 0.0, 1.0],
        &mut t,
        &mut scratch,
    );
    assert_eq!(layer, Some(1), "geoset 0, 1-based");
    assert_eq!(
        t, 150.0,
        "the far geoset's t, although the near one is nearer"
    );
}

#[test]
fn a_prop_world_matrix_places_and_scales_its_geosets() {
    // Default basis: identity rotation; at (100, 200, 0), scale 2.
    let w = prop_world([100.0, 200.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], 2.0);
    let v = quad(10.0);
    let g = Geoset {
        vertices: &v,
        indices: &QUAD_DOWN,
    };
    let mut scratch = Scratch::default();
    let mut t = 25_000.0;
    // Scale 2 puts the quad at z = 20 and spans x in [98, 102].
    assert!(intersect_ray(
        g,
        &w,
        [101.5, 201.5, -100.0],
        [0.0, 0.0, 1.0],
        &mut t,
        &mut scratch
    ));
    assert_eq!(t, 120.0);
    let mut t = 25_000.0;
    assert!(!intersect_ray(
        g,
        &w,
        [103.0, 200.0, -100.0],
        [0.0, 0.0, 1.0],
        &mut t,
        &mut scratch
    ));
    // An invalid basis falls back to the defaults (identity).
    let fallback = prop_world([0.0; 3], [0.0, 3.0, 0.0], [0.0, 0.0, -1.0], 1.0);
    assert_eq!(fallback, IDENTITY);
}

#[test]
fn the_line_circle_roots_come_near_then_far() {
    let (tn, tf) = intersect_line_circle([10.0, 0.0], 2.0, [0.0, 0.0], [1.0, 0.0]).unwrap();
    assert_eq!((tn, tf), (8.0, 12.0));
    assert!(intersect_line_circle([10.0, 5.0], 2.0, [0.0, 0.0], [1.0, 0.0]).is_none());
    assert!(intersect_line_circle([10.0, 0.0], 2.0, [0.0, 0.0], [0.0, 0.0]).is_none());
}

fn char_at(x: f32, bounds: Bounds) -> Cylinder {
    Cylinder {
        centre: [x, 0.0],
        z: 0.0,
        radius: 10.0,
        height: 100.0,
        bounds,
        visible: true,
    }
}

#[test]
fn a_living_character_is_picked_only_in_its_middle_band() {
    let alive = char_at(100.0, Bounds::CharAlive);
    // Horizontal rays along +x at heights z (up is -Z): the band is z in (-80, -20).
    let at = |z: f32| {
        let mut t = 5000.0;
        alive
            .intersect([0.0, 0.0, z], [1.0, 0.0, 0.0], &mut t)
            .then_some(t)
    };
    assert_eq!(at(-50.0), Some(90.0), "the near side of the cylinder");
    assert_eq!(at(-5.0), None, "at the feet");
    assert_eq!(at(-95.0), None, "at the head");
    let dead = char_at(100.0, Bounds::CharDead);
    let mut t = 5000.0;
    assert!(
        dead.intersect([0.0, 0.0, -5.0], [1.0, 0.0, 0.0], &mut t),
        "a corpse at the feet"
    );
}

#[test]
fn an_item_is_at_least_twenty_five_high_and_half_again_as_wide() {
    let item = Cylinder {
        height: 1.0,
        ..char_at(100.0, Bounds::Item)
    };
    let mut t = 5000.0;
    assert!(item.intersect([0.0, 0.0, -20.0], [1.0, 0.0, 0.0], &mut t));
    // z = -20 is inside only because the height was raised to 25.
    assert_eq!(t, 85.0, "radius 15");
    let hidden = Cylinder {
        visible: false,
        ..item
    };
    let mut t = 5000.0;
    assert!(!hidden.intersect([0.0, 0.0, -20.0], [1.0, 0.0, 0.0], &mut t));
}

#[test]
fn the_cylinder_keeps_the_nearer_root_and_respects_the_current_best() {
    let mut t = 50.0;
    assert!(!intersect_cylinder(
        [100.0, 0.0],
        10.0,
        -10.0,
        0.0,
        [0.0, 0.0, -5.0],
        [1.0, 0.0, 0.0],
        &mut t
    ));
    let mut t = 5000.0;
    assert!(intersect_cylinder(
        [100.0, 0.0],
        10.0,
        -10.0,
        0.0,
        [0.0, 0.0, -5.0],
        [1.0, 0.0, 0.0],
        &mut t
    ));
    assert_eq!(t, 90.0);
}

fn candidate(x: f32, rank: f32) -> Candidate {
    Candidate {
        rank: Some(rank),
        cylinder: char_at(x, Bounds::CharAlive),
        model_hit: None,
    }
}

#[test]
fn the_nearer_agent_is_chosen_and_a_later_one_wins_a_tie() {
    let near = [0.0, 0.0, -50.0];
    let dir = [1.0, 0.0, 0.0];
    let list = [candidate(1000.0, 0.0), candidate(600.0, 0.0)];
    assert_eq!(find_agent(&list, near, dir, 5000.0, None), Some(1));
    let tie = [candidate(600.0, 0.0), candidate(600.0, 0.0)];
    assert_eq!(
        find_agent(&tie, near, dir, 5000.0, None),
        Some(1),
        "e <= best_t: the later agent"
    );
}

#[test]
fn rank_one_costs_two_hundred_units() {
    let near = [0.0, 0.0, -50.0];
    let dir = [1.0, 0.0, 0.0];
    // Rank 1 at 600 is effectively 790; rank 0 at 900 is 890: the corpse wins.
    let list = [candidate(600.0, 1.0), candidate(900.0, 0.0)];
    assert_eq!(find_agent(&list, near, dir, 5000.0, None), Some(0));
    // Rank 1 at 800 is effectively 990; the rank-0 agent at 900 wins.
    let list = [candidate(800.0, 1.0), candidate(900.0, 0.0)];
    assert_eq!(find_agent(&list, near, dir, 5000.0, None), Some(1));
}

#[test]
fn an_agent_nearer_than_the_floor_is_not_picked() {
    let near = [0.0, 0.0, -50.0];
    let dir = [1.0, 0.0, 0.0];
    // Without a self agent the floor is 500: an agent at 300 is too near.
    assert_eq!(
        find_agent(&[candidate(300.0, 0.0)], near, dir, 5000.0, None),
        None
    );
    // With the self agent 200 away the floor is 180.
    assert_eq!(
        find_agent(&[candidate(300.0, 0.0)], near, dir, 5000.0, Some(200.0)),
        Some(0)
    );
}

#[test]
fn the_model_fallback_counts_only_without_a_cylinder_winner() {
    let near = [0.0, 0.0, -50.0];
    let dir = [1.0, 0.0, 0.0];
    let miss = |x: f32, mh: f32| Candidate {
        rank: Some(0.0),
        cylinder: Cylinder {
            visible: false,
            ..char_at(x, Bounds::CharAlive)
        },
        model_hit: Some(mh),
    };
    assert_eq!(
        find_agent(&[miss(100.0, 95.0)], near, dir, 5000.0, None),
        Some(0)
    );
    let both = [miss(100.0, 95.0), candidate(900.0, 0.0)];
    assert_eq!(
        find_agent(&both, near, dir, 5000.0, None),
        Some(1),
        "a cylinder winner beats any fallback"
    );
    let unselectable = Candidate {
        rank: None,
        ..candidate(900.0, 0.0)
    };
    assert_eq!(find_agent(&[unselectable], near, dir, 5000.0, None), None);
}

/// A prop at `(x, y)` whose one collision geoset is a 200 × 200 quad at
/// world `z`, as the walk pick sees it.
fn walkable<'a>(index: u32, at: [f32; 3], geosets: &'a [Geoset<'a>]) -> WalkableProp<'a> {
    WalkableProp {
        index,
        world: prop_world(at, [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], 100.0),
        geosets,
    }
}

#[test]
fn a_prop_above_the_ground_wins_the_walk_pick_with_its_path_plane() {
    let heights = flat(100.0);
    let g = grid(&heights, false);
    let bounds = ChunkBounds::compute(&g).unwrap();
    let ground = Ground {
        grid: &g,
        bounds: &bounds,
    };
    let top = quad(0.0);
    let geosets = [Geoset {
        vertices: &top,
        indices: &QUAD_DOWN,
    }];
    // A bridge deck 40 above the ground (z = 60), under the ray.
    let props = [walkable(7, [1000.0, 1000.0, 60.0], &geosets)];
    let mut scratch = Scratch::default();
    let plane_of = |prop: u32, layer: u32| if (prop, layer) == (7, 0) { 3 } else { 0 };
    let (hit, plane) = map_query_intersection(
        &props,
        Some(ground),
        plane_of,
        [1000.0, 1000.0, -500.0],
        [0.0, 0.0, 1.0],
        &mut scratch,
    )
    .unwrap();
    assert_eq!(hit, [1000.0, 1000.0, 60.0]);
    assert_eq!(plane, 3, "the prop-to-plane lookup with (prop, layer - 1)");

    // Beside the bridge: the ground, plane 0.
    let (hit, plane) = map_query_intersection(
        &props,
        Some(ground),
        plane_of,
        [2000.0, 2000.0, -500.0],
        [0.0, 0.0, 1.0],
        &mut scratch,
    )
    .unwrap();
    assert!(near(hit[2], 100.0), "{hit:?}");
    assert_eq!(plane, GROUND_PLANE);

    // A deck BELOW the ground: the terrain, queried with the prop's shorter
    // t, still hits first and resets the plane.
    let buried = [walkable(7, [1000.0, 1000.0, 150.0], &geosets)];
    let (hit, plane) = map_query_intersection(
        &buried,
        Some(ground),
        plane_of,
        [1000.0, 1000.0, -500.0],
        [0.0, 0.0, 1.0],
        &mut scratch,
    )
    .unwrap();
    assert!(near(hit[2], 100.0), "{hit:?}");
    assert_eq!(plane, GROUND_PLANE);

    // Looking up: nothing.
    assert!(
        map_query_intersection(
            &props,
            Some(ground),
            plane_of,
            [1000.0, 1000.0, -500.0],
            [0.0, 0.0, -1.0],
            &mut scratch,
        )
        .is_none()
    );
}

#[test]
fn the_last_prop_that_shortens_the_ray_wins_and_an_exact_tie_keeps_the_earlier() {
    let top = quad(0.0);
    let geosets = [Geoset {
        vertices: &top,
        indices: &QUAD_DOWN,
    }];
    let o = [1000.0, 1000.0, -500.0];
    let d = [0.0, 0.0, 1.0];
    let mut scratch = Scratch::default();
    let high = walkable(1, [1000.0, 1000.0, 20.0], &geosets);
    let low = walkable(2, [1000.0, 1000.0, 60.0], &geosets);
    let tie = walkable(3, [1000.0, 1000.0, 20.0], &geosets);
    let mut t = WALK_RAY_LENGTH;
    assert_eq!(
        walkable_prop_hit(&[low, high], o, d, &mut t, &mut scratch),
        Some((1, 1))
    );
    assert_eq!(t, 520.0);
    let mut t = WALK_RAY_LENGTH;
    assert_eq!(
        walkable_prop_hit(&[high, low], o, d, &mut t, &mut scratch),
        Some((1, 1)),
        "the lower deck no longer shortens t"
    );
    let mut t = WALK_RAY_LENGTH;
    assert_eq!(
        walkable_prop_hit(&[high, tie], o, d, &mut t, &mut scratch),
        Some((1, 1)),
        "an equal t is not a change"
    );
}

#[test]
fn a_pixel_maps_to_ndc_with_y_up_and_the_bottom_row_at_minus_one() {
    let (window, ui, frame) = ([800, 600], [800.0, 600.0], [0.0, 0.0, 800.0, 600.0]);
    let [x, y] = ndc_from_pixel([400, 299], window, ui, frame);
    assert_eq!(x, 0.0);
    assert_eq!(y, 0.0, "(py + 1) / H = 1/2");
    let [x, y] = ndc_from_pixel([0, 599], window, ui, frame);
    assert_eq!((x, y), (-1.0, -1.0), "the bottom row is exactly -1");
    let [_, y] = ndc_from_pixel([0, 0], window, ui, frame);
    assert!(y > 0.99 && y < 1.0, "the top row is 1 - 2/H: {y}");
    assert_eq!(ndc_from_pixel([5, 5], [0, 0], ui, frame), [-1.0, -1.0]);
}
