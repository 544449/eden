//! The agent pick model, on synthetic geometry. The ray is `+z` from the
//! origin, whose line space is the identity, so model space is line space.

use super::super::agent::{Bounds, Candidate, Cylinder, find_agent};
use super::super::geoset::{IDENTITY, OUT_BEHIND, OUT_BEYOND, OUT_X_POS, OUT_Y_NEG, OUT_Y_POS};
use super::{
    AGENT_MODEL_CONE_RADIUS, ConeScratch, ConeSubmodel, SkinnedGeoset, intersect_cone,
    intersect_segment_cone, intersect_triangle_cone, model_cone_hit, outcode_cone, sphere_cone,
};
use crate::Mat3x4;

const O: [f32; 3] = [0.0, 0.0, 0.0];
const D: [f32; 3] = [0.0, 0.0, 1.0];
const R: f32 = AGENT_MODEL_CONE_RADIUS;
/// Far: no hit yet.
const FAR: f32 = 5000.0;

/// A matrix that moves by `(x, y, z)`.
fn moved(x: f32, y: f32, z: f32) -> Mat3x4 {
    [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]]
}

/// A triangle facing the ray (not culled) at depth `z`: its edge `x = dx`
/// from `y = -1` to `y = 1`, its third corner at `(dx + 1, 0)`.
fn facing(dx: f32, z: f32) -> [[f32; 3]; 3] {
    [[dx, -1.0, z], [dx, 1.0, z], [dx + 1.0, 0.0, z]]
}

#[test]
fn the_sphere_test_widens_with_distance_and_ignores_what_is_behind() {
    // Inside the cylinder of radius R·k + radius.
    assert!(sphere_cone([0.5, 0.0, 100.0], 0.1, O, D, R), "inside");
    // Just inside the widened radius 0.01·100 + 0.1.
    assert!(
        sphere_cone([1.09, 0.0, 100.0], 0.1, O, D, R),
        "near the rim"
    );
    assert!(!sphere_cone([1.3, 0.0, 100.0], 0.1, O, D, R), "outside");
    // Behind the apex: k is 0, the plain distance against the radius.
    assert!(!sphere_cone([0.0, 0.0, -5.0], 1.0, O, D, R), "behind");
    assert!(
        sphere_cone([0.0, 0.0, -0.5], 1.0, O, D, R),
        "behind, touching"
    );
}

#[test]
fn the_outcodes_take_the_apex_branch_at_zero_and_count_the_rim_inside() {
    assert_eq!(
        outcode_cone([0.0, -1.0, 0.0], R, FAR),
        OUT_X_POS | OUT_Y_NEG | OUT_BEHIND,
        "z = 0 is behind"
    );
    // |x| = r·z exactly: inside.
    assert_eq!(outcode_cone([1.0, 1.0, 100.0], R, FAR), 0, "on the rim");
    assert_eq!(outcode_cone([0.0, 2.0, 100.0], R, FAR), OUT_Y_POS);
    assert_eq!(outcode_cone([0.0, 0.0, 100.0], R, 50.0), OUT_BEYOND);
    assert_eq!(
        outcode_cone([f32::NAN, f32::NAN, f32::NAN], R, FAR),
        OUT_X_POS | OUT_Y_POS | OUT_BEHIND,
        "NaN codes the positive sides, behind"
    );
}

/// A ray 0.5 beside a triangle edge at distance 100 hits with the cone
/// (half-width 1 there) and misses as a ray.
#[test]
fn the_cone_catches_an_edge_the_ray_misses() {
    let [a, b, c] = facing(0.5, 100.0);
    let mut t = FAR;
    intersect_triangle_cone(a, b, c, R, &mut t);
    assert!(t < FAR, "the cone hits: {t}");
    assert!((t - 100.0).abs() < 1.0, "near the plane: {t}");
    let mut t = FAR;
    intersect_triangle_cone(a, b, c, 0.0, &mut t);
    assert_eq!(t, FAR, "the ray misses");
}

#[test]
fn a_triangle_inside_the_cone_hits_at_its_lowest_vertex() {
    let (a, b, c) = ([0.0, 0.0, 100.0], [0.5, 0.0, 120.0], [0.0, 0.5, 110.0]);
    let mut t = FAR;
    intersect_triangle_cone(a, b, c, R, &mut t);
    assert_eq!(t, 100.0);
    // Nothing nearer than what is already held.
    let mut t = 90.0;
    intersect_triangle_cone(a, b, c, R, &mut t);
    assert_eq!(t, 90.0);
}

/// A plane facing the ray straight on (`p.x = p.y = 0`): the hit is
/// `0 − p.z·p.d`, the plane's own depth.
#[test]
fn a_plane_square_to_the_ray_hits_at_its_depth() {
    let (a, b, c) = ([-10.0, -10.0, 50.0], [0.0, 10.0, 50.0], [10.0, -10.0, 50.0]);
    let mut t = FAR;
    intersect_triangle_cone(a, b, c, R, &mut t);
    assert_eq!(t, 50.0);
}

/// The plane's hit outside the triangle falls through to the edges: a
/// triangle well off the axis is missed by both.
#[test]
fn a_far_triangle_falls_through_to_its_edges_and_misses() {
    let [a, b, c] = facing(5.0, 100.0);
    let mut t = FAR;
    intersect_triangle_cone(a, b, c, R, &mut t);
    assert_eq!(t, FAR);
}

#[test]
fn the_segment_keeps_the_root_the_client_keeps() {
    // Across the cone at depth 100, both roots on it: the depth.
    let mut t = FAR;
    intersect_segment_cone([-2.0, 0.0, 100.0], [4.0, 0.0, 0.0], R, &mut t);
    assert!((t - 100.0).abs() < 1e-3, "{t}");
    // Entering the cone along the axis from outside it: no roots on the
    // segment where it stays outside.
    let mut t = FAR;
    intersect_segment_cone([5.0, 0.0, 100.0], [1.0, 0.0, 0.0], R, &mut t);
    assert_eq!(t, FAR, "none on the segment");
    // Rising (e.z > 0), only the upper root (z = 50) on it, the other on
    // the back nappe: the client takes the segment's START (z = 10).
    let mut t = FAR;
    intersect_segment_cone([0.5, 0.0, 10.0], [0.0, 0.0, 200.0], R, &mut t);
    assert_eq!(t, 10.0, "rising: the start");
    // Falling (e.z < 0), only the lower root on it: the segment's END.
    let mut t = FAR;
    intersect_segment_cone([0.5, 0.0, 210.0], [0.0, 0.0, -200.0], R, &mut t);
    assert_eq!(t, 10.0, "falling: the end");
    // A = 0 (along the slope of a cone of slope 0.5, exact in f32): the one
    // root, s = 0.25, z = 1.5.
    let mut t = FAR;
    intersect_segment_cone([-1.0, 0.0, 1.0], [1.0, 0.0, 2.0], 0.5, &mut t);
    assert_eq!(t, 1.5, "A = 0");
}

/// Both roots on a segment that is not level: the client keeps `lo`
/// rising and `hi` falling, the nearer crossing either way. Slope 0.5, the
/// roots at `s = 0.25` (`z = 5`) and `s = 0.75` (`z = 7`), every step exact.
#[test]
fn both_roots_on_a_sloped_segment_keep_the_nearer_crossing() {
    /// The slope: `x² = (z / 2)²`.
    const SLOPE: f32 = 0.5;
    let mut t = FAR;
    intersect_segment_cone([5.5, 0.0, 4.0], [-12.0, 0.0, 4.0], SLOPE, &mut t);
    assert_eq!(t, 5.0, "rising: lo");
    // The same segment walked the other way.
    let mut t = FAR;
    intersect_segment_cone([-6.5, 0.0, 8.0], [12.0, 0.0, -4.0], SLOPE, &mut t);
    assert_eq!(t, 5.0, "falling: hi");
}

/// The geoset path: each vertex through its own group's matrix.
#[test]
fn each_vertex_moves_by_its_groups_matrix() {
    let [a, b, c] = facing(-0.25, 0.0);
    let vertices = [a, b, c];
    let indices = [0_u16, 1, 2];
    // Group 1 lifts the triangle to depth 80; group 0 would leave it at 0.
    let groups = [1_u32, 1, 1];
    let palette = [IDENTITY, moved(0.0, 0.0, 80.0)];
    let geoset = SkinnedGeoset {
        vertices: &vertices,
        groups: &groups,
        indices: &indices,
    };
    let mut scratch = ConeScratch::default();
    let mut t = FAR;
    assert!(intersect_cone(
        geoset,
        &palette,
        O,
        D,
        R,
        &mut t,
        &mut scratch
    ));
    assert!((t - 80.0).abs() < 1.0, "{t}");
    // A group past the palette takes its last matrix.
    let far_groups = [9_u32, 9, 9];
    let geoset = SkinnedGeoset {
        groups: &far_groups,
        ..geoset
    };
    let mut t = FAR;
    assert!(intersect_cone(
        geoset,
        &palette,
        O,
        D,
        R,
        &mut t,
        &mut scratch
    ));
    assert!((t - 80.0).abs() < 1.0, "{t}");
}

#[test]
fn malformed_input_is_refused_without_a_panic() {
    let mut scratch = ConeScratch::default();
    let empty = SkinnedGeoset {
        vertices: &[],
        groups: &[],
        indices: &[],
    };
    let mut t = FAR;
    assert!(!intersect_cone(
        empty,
        &[IDENTITY],
        O,
        D,
        R,
        &mut t,
        &mut scratch
    ));
    assert!(!intersect_cone(empty, &[], O, D, R, &mut t, &mut scratch));
    let nan = [[f32::NAN; 3]; 3];
    let geoset = SkinnedGeoset {
        vertices: &nan,
        groups: &[],
        indices: &[0, 1, 2, 7],
    };
    let _ = intersect_cone(geoset, &[IDENTITY], O, D, R, &mut t, &mut scratch);
    // A part on the axis: hit along a unit direction, refused along a
    // non-unit one (the client aborts).
    let vertices = facing(-0.25, 50.0);
    let part = ConeSubmodel {
        centre: [0.0, 0.0, 50.0],
        radius: 100.0,
        geoset: SkinnedGeoset {
            vertices: &vertices,
            groups: &[],
            indices: &[0, 1, 2],
        },
        palette: &[IDENTITY],
    };
    assert!(model_cone_hit(&[part], O, D, FAR, &mut scratch).is_some());
    assert_eq!(
        model_cone_hit(&[part], O, [0.0, 0.0, 1.05], FAR, &mut scratch),
        None,
        "a non-unit direction is refused"
    );
}

/// A quad `0..=height` tall and `width` wide in the plane `x = 0`, standing
/// on `z = 0` along `+z`, both windings (so one faces any ray).
fn box_mesh(width: f32, height: f32) -> (Vec<[f32; 3]>, Vec<u16>) {
    let w = width / 2.0;
    let vertices = vec![
        [0.0, -w, 0.0],
        [0.0, w, 0.0],
        [0.0, w, height],
        [0.0, -w, height],
    ];
    (vertices, vec![0, 2, 1, 0, 3, 2, 0, 1, 2, 0, 2, 3])
}

/// A character's cylinder covers only the band `[0.2h, 0.8h]`, so a click on
/// the head misses it; the model fallback then picks the agent, and without it
/// nothing does.
#[test]
fn a_click_on_the_head_misses_the_band_and_hits_the_model() {
    /// The cylinder's radius and height, and the box's.
    const RADIUS: f32 = 20.0;
    const HEIGHT: f32 = 100.0;
    /// The head: above the band's top (0.8 h).
    const HEAD: f32 = 95.0;
    /// The ray starts this far from the agent.
    const AWAY: f32 = 300.0;
    // The game's up is −Z: the agent stands at the origin, its head at z = −95.
    // The ray runs along +x at the head's height, from x = −300.
    let o = [-AWAY, 0.0, -HEAD];
    let d = [1.0, 0.0, 0.0];
    let (vertices, indices) = box_mesh(RADIUS, HEIGHT);
    // Model space up is +z here; the palette turns it to the game's −z.
    let turn: Mat3x4 = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, -1.0, 0.0],
    ];
    let palette = [turn];
    let part = ConeSubmodel {
        centre: [0.0, 0.0, -HEIGHT / 2.0],
        radius: HEIGHT,
        geoset: SkinnedGeoset {
            vertices: &vertices,
            groups: &[],
            indices: &indices,
        },
        palette: &palette,
    };
    let mut scratch = ConeScratch::default();
    let model_hit = model_cone_hit(&[part], o, d, FAR, &mut scratch);
    assert!(
        model_hit.is_some_and(|t| (t - AWAY).abs() < 1.0),
        "{model_hit:?}"
    );
    let candidate = |model_hit| Candidate {
        rank: Some(0.0),
        cylinder: Cylinder {
            centre: [0.0, 0.0],
            z: 0.0,
            radius: RADIUS,
            height: HEIGHT,
            bounds: Bounds::CharAlive,
            visible: true,
        },
        model_hit,
    };
    assert_eq!(
        find_agent(&[candidate(None)], o, d, FAR, None),
        None,
        "the band alone misses the head"
    );
    assert_eq!(
        find_agent(&[candidate(model_hit)], o, d, FAR, None),
        Some(0),
        "the model catches it"
    );
}
