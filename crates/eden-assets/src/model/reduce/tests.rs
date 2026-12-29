#![allow(
    clippy::float_cmp,
    reason = "exact compares are on values built to be exact"
)]

use super::{
    EDGE_FLAG_A, EDGE_FLAG_B, EDGE_WEIGHT_A, EDGE_WEIGHT_B, Quadric, ReduceVertex, TexCloud,
    allow_collapse,
};

/// The table roots are within about half a percent of the true root.
fn near(got: f32, want: f32) -> bool {
    (got - want).abs() <= want.abs() * 0.01
}

const FLAT: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

#[test]
fn a_plane_quadric_measures_distance_by_hand() {
    // Plane z = 2 with weight 3: cc = 3, cd = -6, dd = 12. At (0, 0, 5):
    // 2*5*(-6) + 25*3 + 12 = 27, / 3 = 9, root = 3 = |5 - 2|.
    let q = Quadric::from_plane([0.0, 0.0, 1.0, -2.0], 3.0);
    assert_eq!(q.m, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0, -6.0, 12.0]);
    assert!(
        near(q.error([0.0, 0.0, 5.0]), 3.0),
        "{}",
        q.error([0.0, 0.0, 5.0])
    );
}

#[test]
fn a_face_quadric_is_its_plane_weighted_by_half_the_cross_length() {
    let [a, b, c] = FLAT;
    let q = Quadric::from_face(a, b, c);
    assert_eq!(q.area, 0.5);
    // Only the z rows survive: the plane is z = 0.
    assert!(
        q.m.iter().enumerate().all(|(i, e)| i == 7 || *e == 0.0),
        "{:?}",
        q.m
    );
    assert!(
        near(q.error([0.3, 0.2, 2.0]), 2.0),
        "{}",
        q.error([0.3, 0.2, 2.0])
    );
    assert!(q.error([0.3, 0.2, 0.0]) < 1e-6);
}

#[test]
fn an_edge_constraint_stands_on_the_edge_and_takes_the_flag_weights() {
    let weights = (EDGE_WEIGHT_A, EDGE_WEIGHT_B);
    let edge = |flags| Quadric::edge_constraint(FLAT, FLAT[0], FLAT[1], flags, weights);
    // The plane is y = 0 (contains the edge and the face normal); area 0.5 is not
    // scaled, so the error at y = 0.25 is sqrt(weight) * 0.25.
    let one = edge(EDGE_FLAG_A);
    assert_eq!(one.area, 0.5);
    assert!(
        near(one.error([0.5, 0.25, 0.0]), 2.5),
        "{}",
        one.error([0.5, 0.25, 0.0])
    );
    let both = edge(EDGE_FLAG_A | EDGE_FLAG_B);
    assert!(near(both.error([0.5, 0.25, 0.0]), 200.0_f32.sqrt() * 0.25));
    assert_eq!(edge(0).m, [0.0; 10]);
}

#[test]
fn a_texture_cloud_keeps_its_square_sum_unrounded_until_stored() {
    // `3 * (0.6*0.6 + 0.1*0.1)` as one f64 expression; rounding each f32 step
    // instead gives the ulp below (0x3f8e_147b).
    assert_eq!(TexCloud::new([0.1, 0.6], 3.0).sq.to_bits(), 0x3f8e_147c);
}

#[test]
fn a_texture_cloud_errs_by_the_scaled_root_distance() {
    let at = TexCloud::new([0.5, 0.5], 1.0);
    assert!(at.error([0.5, 0.5]) < 1e-6);
    // One point at the origin, asked at (1, 0): s = 1, root(sqrt2 / 2pi).
    let origin = TexCloud::new([0.0, 0.0], 1.0);
    let want = (std::f32::consts::SQRT_2 / std::f32::consts::TAU).sqrt();
    assert!(
        near(origin.error([1.0, 0.0]), want),
        "{}",
        origin.error([1.0, 0.0])
    );
}

/// A unit square fanned around vertex 4, plus three collapse targets.
fn fan() -> (Vec<ReduceVertex>, Vec<[u32; 3]>) {
    let v = |x: f32, y: f32, u: f32, w: f32| ReduceVertex {
        pos: [x, y, 0.0],
        uv: [u, w],
    };
    let vertices = vec![
        v(0.0, 0.0, 0.0, 0.0),
        v(1.0, 0.0, 1.0, 0.0),
        v(1.0, 1.0, 1.0, 1.0),
        v(0.0, 1.0, 0.0, 1.0),
        v(0.5, 0.5, 0.5, 0.5),
        v(2.0, 0.5, 2.0, 0.5), // 5: past the square's edge, flips face (4, 1, 2)
        v(1.0, 0.5, 1.0, 0.5), // 6: on edge 1-2, flattens it
        v(0.4, 0.5, 1.0, 0.0), // 7: fine position, texture coordinate of vertex 1
    ];
    (vertices, vec![[4, 0, 1], [4, 1, 2], [4, 2, 3], [4, 3, 0]])
}

#[test]
fn a_collapse_onto_a_ring_vertex_is_allowed() {
    let (vertices, faces) = fan();
    let v = |i: u32| vertices.get(i as usize).copied();
    assert!(allow_collapse(v, &faces, 4, 0, true));
}

#[test]
fn each_collapse_veto_fires() {
    let (vertices, faces) = fan();
    let v = |i: u32| vertices.get(i as usize).copied();
    let one = &faces[1..2];
    assert!(!allow_collapse(v, one, 4, 5, true), "normal flip");
    assert!(
        !allow_collapse(v, one, 4, 6, true),
        "face area under the minimum"
    );
    assert!(
        !allow_collapse(v, one, 4, 7, true),
        "texture area under 0.6x"
    );
    assert!(
        allow_collapse(v, one, 4, 7, false),
        "no texture: no texture veto"
    );
    assert!(
        !allow_collapse(v, &[[4, 1, 99]], 4, 0, true),
        "corner outside"
    );
}
