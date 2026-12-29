#![allow(
    clippy::expect_used,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    reason = "hand-built fixtures: every value is a small literal, compared exactly"
)]

use super::{CollisionCylinder, CollisionPoint, ModelCollision};
use crate::map::{ChunkId, write_container};

/// A model container of `container_type` holding `(raw chunk id, payload)`.
fn model(container_type: u8, chunks: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let records: Vec<(ChunkId, &[u8])> = chunks
        .iter()
        .map(|(id, bytes)| (ChunkId::from_raw(*id), bytes.as_slice()))
        .collect();
    write_container(container_type, &records).expect("small")
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// A `0x0BBA` chunk: `version, n`, then `records` 16-byte points.
fn points_chunk(version: u32, n: u32, records: usize) -> Vec<u8> {
    let mut b = words(&[version, n]);
    for i in 0..records {
        let i = u8::try_from(i).expect("few");
        b.extend_from_slice(&[i + 1, 2, 3, 4]);
        b.extend_from_slice(&words(&[
            1.5_f32.to_bits(),
            (-2.0_f32).to_bits(),
            u32::from(i),
        ]));
    }
    b
}

/// A `0x0BB9` chunk: a `len`-byte header with `n` at `+0x14`, then
/// `records` cylinders `{kind i, radius 10 + i, top 1, bottom 0}`.
fn skeleton_chunk(len: usize, n: u32, records: u32) -> Vec<u8> {
    let mut b = vec![0_u8; len];
    if let Some(at) = b.get_mut(0x14..0x18) {
        at.copy_from_slice(&n.to_le_bytes());
    }
    for i in 0..records {
        #[allow(clippy::cast_precision_loss, reason = "a small index")]
        let radius = 10.0 + i as f32;
        b.extend_from_slice(&words(&[i, radius.to_bits(), 1.0_f32.to_bits(), 0]));
    }
    b
}

/// **The points are the `0x0BBA` chunk's, gated as bloating a model copies it to
/// `0xFA4`**: version 2, `8 + 16n` within the chunk (trailing bytes dropped, `n
/// == 0` valid), all fields by position; anything else is none. Fails on a short
/// or wrong-version chunk read anyway, a partial list kept, or `b0`..`b3`
/// misassigned.
#[test]
fn points_come_from_the_gated_0x0bba_chunk() {
    let read = |chunk: Vec<u8>| ModelCollision::from_download_form(&model(2, &[(0x0BBA, chunk)]));
    let mut trailing = points_chunk(2, 2, 2);
    trailing.extend_from_slice(&[9; 5]);
    let got = read(trailing);
    assert_eq!(
        got.points,
        [
            CollisionPoint {
                material: 1,
                flags: 2,
                portal: 3,
                portal_material: 4,
                position: [1.5, -2.0, f32::from_bits(0)],
            },
            CollisionPoint {
                material: 2,
                flags: 2,
                portal: 3,
                portal_material: 4,
                position: [1.5, -2.0, f32::from_bits(1)],
            },
        ]
    );
    assert_eq!(got.cylinders, []);
    assert_eq!(read(points_chunk(2, 0, 0)).points, []);
    assert_eq!(read(points_chunk(1, 2, 2)).points, []);
    assert_eq!(read(points_chunk(2, 3, 2)).points, []);
    assert_eq!(read(points_chunk(2, 0x1000_0001, 1)).points, []);
    assert_eq!(read(vec![2, 0, 0]).points, []);
}

/// **The cylinders are the `0x0BB9` skeleton header's**:
/// `N` at `+0x14`, `N` records at `+0x2C`, all or none; a chunk shorter than
/// the header has none. Fails on cylinders read from `0x0BBA` or from another
/// offset, or a partial list kept.
#[test]
fn cylinders_come_from_the_skeleton_header() {
    let read = |chunk: Vec<u8>| ModelCollision::from_download_form(&model(5, &[(0x0BB9, chunk)]));
    let got = read(skeleton_chunk(0x2C, 2, 2));
    assert_eq!(
        got.cylinders,
        [
            CollisionCylinder {
                kind: 0,
                radius: 10.0,
                top: 1.0,
                bottom: 0.0
            },
            CollisionCylinder {
                kind: 1,
                radius: 11.0,
                top: 1.0,
                bottom: 0.0
            },
        ]
    );
    assert_eq!(got.points, []);
    assert_eq!(read(skeleton_chunk(0x2B, 0, 0)).cylinders, []);
    assert_eq!(read(skeleton_chunk(0x2C, 3, 2)).cylinders, []);
}

/// **Only a model container (RIFF type 2 or 5) has collision input**: a
/// map container, or bytes that are no container, read as none. Fails when any
/// container type is read.
#[test]
fn only_model_containers_are_read() {
    let chunks = [(0x0BBA, points_chunk(2, 1, 1))];
    assert_eq!(
        ModelCollision::from_download_form(&model(2, &chunks))
            .points
            .len(),
        1
    );
    assert_eq!(
        ModelCollision::from_download_form(&model(3, &chunks)).points,
        []
    );
    assert_eq!(
        ModelCollision::from_download_form(b"not ffna"),
        ModelCollision::default()
    );
}

/// **The radius is the first kind-0 cylinder's, else the last cylinder's,
/// else 0** (the prop cache lookup). Fails on the first cylinder's, or the last
/// kind-0's.
#[test]
fn the_radius_is_the_first_kind_0_cylinder_else_the_last() {
    let with = |kinds: &[(u32, f32)]| ModelCollision {
        points: Vec::new(),
        cylinders: kinds
            .iter()
            .map(|&(kind, radius)| CollisionCylinder {
                kind,
                radius,
                top: 0.0,
                bottom: 0.0,
            })
            .collect(),
        solids: Vec::new(),
    };
    assert_eq!(with(&[(1, 5.0), (0, 7.0), (0, 9.0)]).radius(), 7.0);
    assert_eq!(with(&[(1, 5.0), (2, 6.0)]).radius(), 6.0);
    assert_eq!(with(&[]).radius(), 0.0);
}

/// **Component `0xB` (stream 11) reads its `0xFA4` points** under the
/// download form's gate; a stream with no `0xFA4`, a wrong-version one or a
/// non-model container reads none. Fails when the `0x0BBA` id is looked for in
/// the stream (no points), the gate is dropped (a short chunk read) or
/// cylinders are invented.
#[test]
fn the_collision_stream_reads_its_0xfa4_points() {
    let stream = model(
        2,
        &[(0xFAC, words(&[1, 0, 2])), (0xFA4, points_chunk(2, 2, 2))],
    );
    let read = ModelCollision::from_collision_stream(&stream);
    assert_eq!(read.points.len(), 2);
    assert_eq!(read.points[1].position, [1.5, -2.0, f32::from_bits(1)]);
    assert_eq!(read.cylinders, []);
    let wrong = model(2, &[(0xFA4, points_chunk(3, 2, 2))]);
    assert_eq!(ModelCollision::from_collision_stream(&wrong).points, []);
    let short = model(2, &[(0xFA4, points_chunk(2, 5, 2))]);
    assert_eq!(ModelCollision::from_collision_stream(&short).points, []);
    let none = model(2, &[(0xFAC, words(&[1, 0, 0]))]);
    assert_eq!(ModelCollision::from_collision_stream(&none).points, []);
    let map = model(3, &[(0xFA4, points_chunk(2, 2, 2))]);
    assert_eq!(ModelCollision::from_collision_stream(&map).points, []);
    assert_eq!(ModelCollision::from_collision_stream(&[0_u8; 3]).points, []);
}
