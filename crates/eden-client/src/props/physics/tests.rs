//! The physics reads: cylinder records, placement, edges, heights, outlines.

use eden_assets::map::path::Trapezoid;
use eden_assets::model::collision::CollisionGeoset;
use eden_compat::pick::geoset::prop_world;

use eden_assets::map::bloat::CollisionPoint;

use super::{
    CylinderRecord, EDGE_STEP, Placed, collision_edges, cylinder_records, height_on, outline,
    walls, world_cylinder,
};

/// A skeleton chunk with `count` at `+0x14` and `records` after the header.
fn skeleton(count: u32, records: &[(u32, f32, f32, f32)]) -> Vec<u8> {
    let mut out = vec![0_u8; eden_assets::model::SKELETON_HEADER_LEN];
    let at = eden_assets::model::collision::CYLINDER_COUNT_OFFSET;
    out[at..at + 4].copy_from_slice(&count.to_le_bytes());
    for &(kind, radius, top, bottom) in records {
        out.extend_from_slice(&kind.to_le_bytes());
        for v in [radius, top, bottom] {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

/// Fails on: Only the first three records kept (the slot table, not the
/// records), the fields read out of order, an overrunning count reading past
/// the chunk or panicking, a short chunk panicking.
#[test]
fn every_cylinder_record_reads_and_a_bad_count_reads_none() {
    let records = [
        (0, 30.0, 200.0, 0.0),
        (1, 25.0, 150.0, 10.0),
        (2, 20.0, 100.0, 0.0),
        (5, 4.0, 8.0, 2.0),
    ];
    let got = cylinder_records(&skeleton(4, &records));
    assert_eq!(got.len(), 4);
    assert_eq!(
        got[1],
        CylinderRecord {
            kind: 1,
            radius: 25.0,
            top: 150.0,
            bottom: 10.0
        }
    );
    assert_eq!(got[3].kind, 5);
    assert!(
        cylinder_records(&skeleton(5, &records)).is_empty(),
        "overruns"
    );
    assert!(
        cylinder_records(&skeleton(u32::MAX, &records)).is_empty(),
        "a count past the bytes"
    );
    assert!(cylinder_records(&[0_u8; 8]).is_empty(), "no count word");
    assert!(
        cylinder_records(&skeleton(0, &[])).is_empty(),
        "a zero count"
    );
}

/// Fails on the cylinder's ends not scaled, z read up instead of down (the
/// client's `z − top · scale` is the higher end), the radius unscaled.
#[test]
fn a_cylinder_stands_on_the_prop_scaled_with_z_down() {
    let record = CylinderRecord {
        kind: 0,
        radius: 10.0,
        top: 100.0,
        bottom: 20.0,
    };
    let c = world_cylinder(&record, [5.0, 6.0, -50.0], 2.0);
    assert_eq!(c.centre, [5.0, 6.0]);
    assert_eq!(c.radius, 20.0);
    assert_eq!(c.z_top, -250.0);
    assert_eq!(c.z_bottom, -90.0);
}

/// Fails on a shared edge drawn twice, an index past the vertices panicking,
/// the world matrix not applied.
#[test]
fn collision_edges_are_unique_and_placed() {
    let quad = CollisionGeoset {
        indices: vec![0, 1, 2, 0, 2, 3, 0, 1, 9],
        vertices: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
    };
    let world = prop_world([100.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], 1.0);
    let (edges, triangles) = collision_edges(&[quad], &world);
    assert_eq!(triangles, 3);
    // 0-1, 1-2, 2-0, 2-3, 3-0 (the third triangle's 0-1 is a repeat; 1-9 and
    // 9-0 name no vertex).
    assert_eq!(edges.len(), 5);
    // Placed at x = 100: every end within the unit quad's diagonal of it.
    let near = |p: [f32; 3]| (p[0] - 100.0).hypot(p[1]) <= 1.5 && p[2].abs() <= 1.5;
    assert!(edges.iter().all(|[a, b]| near(*a) && near(*b)), "{edges:?}");
}

/// Fails on a height off the triangle under the point, a point outside every
/// triangle returning nothing, a degenerate triangle dividing by zero.
#[test]
fn the_height_comes_from_the_triangle_under_the_point() {
    let tri = [[[0.0, 0.0, 0.0], [10.0, 0.0, 10.0], [0.0, 10.0, 0.0]]];
    let z = height_on(&tri, 4.0, 2.0).expect("inside");
    assert!((z - 4.0).abs() < 1e-4, "{z}");
    let outside = height_on(&tri, 20.0, 0.0).expect("clamped to the nearest");
    assert!((outside - 10.0).abs() < 1e-3, "{outside}");
    assert_eq!(height_on(&[[[0.0; 3]; 3]], 1.0, 1.0), None);
    assert_eq!(height_on(&[], 1.0, 1.0), None);
}

/// Fails on an edge longer than one cell drawn straight over the ground, the
/// corners out of order, a NaN or huge trapezoid looping or panicking.
#[test]
fn a_trapezoid_outline_follows_its_floor() {
    let t = Trapezoid {
        neighbours: [Trapezoid::NO_NEIGHBOUR; 4],
        portals: [Trapezoid::NO_PORTAL; 2],
        x_top_left: 0.0,
        x_top_right: 2.0 * EDGE_STEP,
        y_top: 10.0,
        x_bottom_left: 0.0,
        x_bottom_right: 2.0 * EDGE_STEP,
        y_bottom: 0.0,
    };
    let lifted = outline(0, &t, &|x, _| -x);
    // Top edge 2 pieces, right edge 1, bottom 2, left 1.
    assert_eq!(lifted.points.len(), 6);
    assert_eq!(lifted.points[0], [0.0, 10.0, 0.0]);
    assert_eq!(lifted.points[1], [EDGE_STEP, 10.0, -EDGE_STEP]);
    let huge = Trapezoid {
        x_top_right: f32::MAX,
        x_bottom_right: f32::NAN,
        ..t
    };
    assert!(outline(0, &huge, &|_, _| 0.0).points.len() <= 4 * 64);
}

fn point(flags: u8, portal: u8, position: [f32; 3]) -> CollisionPoint {
    CollisionPoint {
        material: 0,
        flags,
        portal,
        portal_material: 0,
        position,
    }
}

/// **`0xB` walls are placed and joined**: a flood seed or a break starts no
/// wall, a portal bit or number marks it passable. Fails on the basis turned
/// the wrong way (`dx`/`dy` swapped), the scale or the position left out, a
/// wall drawn from a flood seed or across a break.
#[test]
fn collision_walls_are_placed_and_joined_as_the_bloat_does() {
    let at = Placed {
        model: 1,
        position: [100.0, 200.0, -10.0],
        world: prop_world(
            [100.0, 200.0, -10.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0],
            2.0,
        ),
        scale: 2.0,
        basis_xy: [1.0, 0.0],
    };
    let points = [
        point(0, 0, [1.0, 0.0, 0.0]),
        point(0x04, 0, [1.0, 1.0, 0.0]),
        point(0x02, 0, [0.0, 1.0, 0.0]),
        point(0x01, 0, [5.0, 5.0, 0.0]),
        point(0, 3, [0.0, 0.0, 1.0]),
        point(0, 0, [0.0, 2.0, 1.0]),
    ];
    let got = walls(&points, &at);
    // 0->1 wall, 1->2 portal, 2 break, 3 flood, 4->5 portal (number 3).
    assert_eq!(got.len(), 3);
    assert_eq!(got[0].from, [100.0, 198.0, -10.0]);
    assert_eq!(got[0].to, [102.0, 198.0, -10.0]);
    assert!(!got[0].portal);
    assert!(got[1].portal);
    assert!(got[2].portal);
    assert_eq!(got[2].from, [100.0, 200.0, -8.0]);
    assert!(walls(&[], &at).is_empty(), "no trapezoids, no walls");
    assert!(walls(&points[..1], &at).is_empty(), "one point is no wall");
}
