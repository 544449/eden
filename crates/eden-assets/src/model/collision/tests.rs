// Test scaffolding: literal sizes and exact float literals.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    clippy::indexing_slicing
)]

use super::{
    BoundingCylinder, COLLISION_COUNT_OFFSET, CYLINDER_COUNT_OFFSET, CollisionError,
    DEFAULT_CYLINDER, PICK_CYLINDER, bounding_cylinders, collision_geosets,
};
use crate::material::{GEOMETRY_VERSION, MIN_CHUNK_LEN};
use crate::model::{SKELETON_HEADER_LEN, SKELETON_VERSION};

/// A geometry chunk with no materials and no geosets, declaring `count`
/// collision geosets.
fn geometry(count: u16) -> Vec<u8> {
    let mut b = vec![0u8; MIN_CHUNK_LEN];
    b[..4].copy_from_slice(&GEOMETRY_VERSION.to_le_bytes());
    b[COLLISION_COUNT_OFFSET..COLLISION_COUNT_OFFSET + 2].copy_from_slice(&count.to_le_bytes());
    b
}

/// One collision record.
fn record(indices: &[u16], vertices: &[[f32; 3]]) -> Vec<u8> {
    let mut b = u32::try_from(indices.len()).unwrap().to_le_bytes().to_vec();
    b.extend(u32::try_from(vertices.len()).unwrap().to_le_bytes());
    for i in indices {
        b.extend(i.to_le_bytes());
    }
    for v in vertices {
        for c in v {
            b.extend(c.to_le_bytes());
        }
    }
    b
}

#[test]
fn the_records_after_the_geoset_array_decode_in_order() {
    let tri = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, -5.0]];
    let mut chunk = geometry(2);
    // An odd index count: the vertices follow unaligned, as in the client.
    chunk.extend(record(&[0, 1, 2], &tri));
    chunk.extend(record(&[2, 1, 0, 0, 1, 2], &tri[..3]));
    let geosets = collision_geosets(&chunk, 0).unwrap();
    assert_eq!(geosets.len(), 2);
    assert_eq!(geosets[0].indices, vec![0, 1, 2]);
    assert_eq!(geosets[0].vertices, tri.to_vec());
    assert_eq!(geosets[1].indices, vec![2, 1, 0, 0, 1, 2]);
}

#[test]
fn none_declared_is_empty_and_a_zero_count_or_a_short_record_refuses() {
    assert_eq!(collision_geosets(&geometry(0), 0).unwrap(), []);

    let mut zero = geometry(1);
    zero.extend(record(&[], &[[0.0; 3]]));
    assert_eq!(
        collision_geosets(&zero, 0).unwrap_err(),
        CollisionError::ZeroCount { index: 0 }
    );

    let mut full = geometry(1);
    full.extend(record(&[0, 0, 0], &[[1.0; 3]]));
    for cut in MIN_CHUNK_LEN..full.len() {
        assert!(collision_geosets(&full[..cut], 0).is_err(), "cut at {cut}");
    }
}

/// A skeleton chunk declaring these `{kind, R, A, B}` records.
fn skeleton(records: &[(u32, [f32; 3])]) -> Vec<u8> {
    let mut b = vec![0u8; SKELETON_HEADER_LEN];
    b[..4].copy_from_slice(&SKELETON_VERSION.to_le_bytes());
    b[CYLINDER_COUNT_OFFSET..CYLINDER_COUNT_OFFSET + 4]
        .copy_from_slice(&u32::try_from(records.len()).unwrap().to_le_bytes());
    for (kind, [r, a, bottom]) in records {
        b.extend(kind.to_le_bytes());
        for v in [r, a, bottom] {
            b.extend(v.to_le_bytes());
        }
    }
    b
}

fn cyl(radius: f32, top: f32, bottom: f32) -> BoundingCylinder {
    BoundingCylinder {
        radius,
        top,
        bottom,
    }
}

#[test]
fn no_record_gives_the_clients_36_by_72_everywhere() {
    assert_eq!(
        bounding_cylinders(&skeleton(&[])).unwrap(),
        [DEFAULT_CYLINDER; 3]
    );
    assert_eq!(DEFAULT_CYLINDER, cyl(36.0, 72.0, 0.0));
}

#[test]
fn slot_one_is_the_first_kind_one_record_parse_skeleton_looks_at() {
    // rec0 kind 0: slot 1 looks at rec1.
    let c = bounding_cylinders(&skeleton(&[
        (0, [10.0, 50.0, 0.0]),
        (1, [20.0, 90.0, 5.0]),
        (2, [30.0, 99.0, 1.0]),
    ]))
    .unwrap();
    assert_eq!(
        c,
        [
            cyl(10.0, 50.0, 0.0),
            cyl(20.0, 90.0, 5.0),
            cyl(30.0, 99.0, 1.0)
        ]
    );

    // rec0 kind 1: slot 1 looks at rec0 itself, slot 2 at rec1.
    let c =
        bounding_cylinders(&skeleton(&[(1, [10.0, 50.0, 0.0]), (2, [30.0, 99.0, 1.0])])).unwrap();
    assert_eq!(c[PICK_CYLINDER], cyl(10.0, 50.0, 0.0));
    assert_eq!(c[2], cyl(30.0, 99.0, 1.0));

    // The looked-at record has the wrong kind: rec0 stands in, and slot 2
    // looks at the same position again.
    let c =
        bounding_cylinders(&skeleton(&[(0, [10.0, 50.0, 0.0]), (2, [30.0, 99.0, 1.0])])).unwrap();
    assert_eq!(c[PICK_CYLINDER], cyl(10.0, 50.0, 0.0));
    assert_eq!(c[2], cyl(30.0, 99.0, 1.0));

    // One kind-0 record: nothing to look at, every slot is rec0.
    let c = bounding_cylinders(&skeleton(&[(0, [7.0, 8.0, 9.0])])).unwrap();
    assert_eq!(c, [cyl(7.0, 8.0, 9.0); 3]);
}

#[test]
fn a_wrong_version_or_overrun_records_refuse() {
    let mut bad = skeleton(&[]);
    bad[0] = 0x25;
    assert!(matches!(
        bounding_cylinders(&bad),
        Err(CollisionError::SkeletonVersion { found: 0x25 })
    ));
    let full = skeleton(&[(1, [1.0, 2.0, 3.0])]);
    assert!(bounding_cylinders(&full[..full.len() - 1]).is_err());
}
