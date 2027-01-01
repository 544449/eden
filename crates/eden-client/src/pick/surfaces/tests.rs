use eden_assets::map::HullPlane;

use super::{Triangle, faces_of};
use crate::pick::MapPick;

fn plane(normal: [f32; 3], distance: f32) -> HullPlane {
    HullPlane { normal, distance }
}

/// The box `0..100 × 0..200 × 0..300`.
fn crate_planes() -> Vec<HullPlane> {
    vec![
        plane([-1.0, 0.0, 0.0], 0.0),
        plane([1.0, 0.0, 0.0], -100.0),
        plane([0.0, -1.0, 0.0], 0.0),
        plane([0.0, 1.0, 0.0], -200.0),
        plane([0.0, 0.0, -1.0], 0.0),
        plane([0.0, 0.0, 1.0], -300.0),
    ]
}

fn area(t: &Triangle) -> f32 {
    use eden_math::v3::{cross, length, sub};
    length(cross(sub(t[1], t[0]), sub(t[2], t[0]))) / 2.0
}

/// A box's six planes come out as its six faces: two triangles each, the
/// box's whole surface, no corner outside it. **Fails if** a face keeps the
/// square it was cut from or is cut on the wrong side.
#[test]
fn a_box_of_planes_becomes_its_faces() {
    let faces = faces_of(&crate_planes());
    assert_eq!(faces.len(), 12);
    let total: f32 = faces.iter().map(area).sum();
    assert!((total - 220_000.0).abs() < 50.0, "{total}");
    for p in faces.iter().flatten() {
        for (v, most) in p.iter().zip([100.0, 200.0, 300.0]) {
            assert!((-0.1..=most + 0.1).contains(v), "{p:?}");
        }
    }
}

/// Planes nothing fits inside, a plane without a normal and one that is not
/// a number give no face, and no panic.
#[test]
fn broken_hulls_have_no_faces() {
    let nothing = [plane([1.0, 0.0, 0.0], 10.0), plane([-1.0, 0.0, 0.0], 10.0)];
    assert_eq!(faces_of(&nothing), Vec::<Triangle>::new());
    assert_eq!(faces_of(&[plane([0.0; 3], 1.0)]), Vec::<Triangle>::new());
    assert_eq!(
        faces_of(&[plane([f32::NAN, 0.0, 0.0], 1.0)]),
        Vec::<Triangle>::new()
    );
    assert_eq!(faces_of(&[]), Vec::<Triangle>::new());
}

/// Each cell's two triangles carry that cell's land type, columns along `x`
/// and rows down from the top. **Fails if** rows count from the bottom or a
/// row is a vertex too long.
#[test]
fn the_ground_carries_its_cells_land_type() {
    let side = 33_u32;
    let span = 32.0 * 96.0;
    let mut land = vec![4_u8; 32 * 32];
    // Column 2, row 1: 192..288 along x, 96..192 below the top.
    land[32 + 2] = 11;
    let near = MapPick::new([0.0, 0.0, span, span])
        .with_terrain(
            vec![0.0; (side * side) as usize],
            side,
            side,
            [0.0, 0.0, span, span],
            false,
        )
        .with_land(land)
        .surfaces_near([240.0, span - 144.0, 0.0], 500.0, &[]);
    let snow: Vec<&Triangle> = near
        .ground
        .iter()
        .filter(|(_, l)| *l == 11)
        .map(|(t, _)| t)
        .collect();
    assert_eq!(snow.len(), 2);
    for [x, y, _] in snow.into_iter().flatten() {
        assert!((192.0..=288.0).contains(x), "{x}");
        assert!((span - 192.0..=span - 96.0).contains(y), "{y}");
    }
    assert!(near.ground.iter().any(|(_, l)| *l == 4));
}

/// Beneath the terrain (up is `-z`) the ground is left out, above it is
/// there. **Fails if** the two are swapped.
#[test]
fn the_ground_overhead_is_left_out() {
    let side = 33_u32;
    let span = 32.0 * 96.0;
    let pick = MapPick::new([0.0, 0.0, span, span]).with_terrain(
        vec![-500.0; (side * side) as usize],
        side,
        side,
        [0.0, 0.0, span, span],
        false,
    );
    let ground = |z| pick.surfaces_near([1500.0, 1500.0, z], 500.0, &[]).ground;
    assert_ne!(ground(-600.0), []);
    assert_eq!(ground(-300.0), []);
}
