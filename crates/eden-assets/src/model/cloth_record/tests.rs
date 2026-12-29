#![allow(clippy::expect_used, clippy::float_cmp, reason = "fixtures")]

use super::{ClothRecord, ClothRecordError, ObstacleKind, record};
use crate::model::cloth::CLOTH_RECORD_OUT_LEN;
use eden_core::{Cursor, CursorErrorKind};

/// Where the fixture's arrays start: the head, `a[0]`, `groups[0]`, three
/// 20-byte vertices, three indices, one obstacle and two soft locks.
const A_AT: usize = CLOTH_RECORD_OUT_LEN;
const B_AT: usize = A_AT + 4;
const VERTICES_AT: usize = B_AT + 4;
const INDICES_AT: usize = VERTICES_AT + 3 * 20;
const OBSTACLES_AT: usize = INDICES_AT + 3 * 2;
const SOFT_LOCKS_AT: usize = OBSTACLES_AT + 0x24;
const CONSTRAINTS_AT: usize = SOFT_LOCKS_AT + 2 * 4;

/// One no-reduction record: three vertices (one UV set), one locked, one
/// triangle, a sphere obstacle on bone 4, two soft locks, two constraints.
fn bytes() -> Vec<u8> {
    let mut b = Vec::new();
    let w = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
    let f = |b: &mut Vec<u8>, v: f32| b.extend_from_slice(&v.to_le_bytes());
    w(&mut b, 1); // a
    w(&mut b, 0); // b
    w(&mut b, 0); // +0x08
    b.push(0x02); // flags: no reduction
    f(&mut b, 1.5); // scale
    b.push(4); // rigidness
    b.push(0); // bend
    b.push(1); // uv sets
    b.extend_from_slice(&3_u16.to_le_bytes());
    w(&mut b, 3); // indices
    w(&mut b, 1); // locks
    w(&mut b, 1); // obstacles
    b.extend_from_slice(&2_u16.to_le_bytes()); // soft locks
    b.extend_from_slice(&2_u16.to_le_bytes()); // constraints
    b.extend_from_slice(&[0; 8]);
    w(&mut b, 17); // a[0]
    w(&mut b, 5); // groups[0]
    for (i, p) in [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        .iter()
        .enumerate()
    {
        for c in p {
            f(&mut b, *c);
        }
        #[allow(clippy::cast_precision_loss, reason = "a fixture")]
        f(&mut b, i as f32);
        f(&mut b, 0.5);
    }
    for i in [0_u16, 1, 2] {
        b.extend_from_slice(&i.to_le_bytes());
    }
    w(&mut b, 4); // bone
    w(&mut b, 2); // sphere
    for v in [1.0, 2.0, 3.0, 0.0, 0.0, 1.0, 9.0] {
        f(&mut b, v);
    }
    f(&mut b, 0.25);
    f(&mut b, 0.75);
    for (x, y) in [(0_u16, 1_u16), (0, 2)] {
        b.extend_from_slice(&x.to_le_bytes());
        b.extend_from_slice(&y.to_le_bytes());
    }
    f(&mut b, 1.0);
    f(&mut b, 1.0);
    b
}

/// **A record reads as the cloth build hands it to the cloth**: the
/// transform table, the locked vertices' groups, rest positions and UVs,
/// the obstacle, the soft locks and constraint set 0 (pairs, then rest
/// lengths). Fails on: the groups sized by vertex count without `0x40`; the
/// constraints read interleaved.
#[test]
fn a_record_reads_its_arrays_in_order() {
    let bytes = bytes();
    let r = record(&mut Cursor::new(&bytes)).expect("reads");
    assert_eq!((r.scale, r.rigidness, r.lock_count), (1.5, 4, 1));
    assert_eq!(r.transforms, [17]);
    assert_eq!(r.groups, [5]);
    assert_eq!(r.positions[1], [1.0, 0.0, 0.0]);
    assert_eq!(r.uvs[2], [2.0, 0.5]);
    assert_eq!(r.indices, [0, 1, 2]);
    assert_eq!(r.obstacles[0].kind, ObstacleKind::Sphere);
    assert_eq!((r.obstacles[0].bone, r.obstacles[0].radius), (4, 9.0));
    assert_eq!(r.soft_locks, [0.25, 0.75]);
    assert_eq!(r.constraints, [(0, 1, 1.0), (0, 2, 1.0)]);
}

/// **Every truncation of a valid record is refused as a cursor error, never
/// read as a shorter record.** The cut lands in every array in turn (head,
/// tables, vertices, indices, obstacle, soft locks, both halves of the
/// constraint set). Fails on: a `?` on the last array's reads
/// (`constraint_set`) turned into `unwrap_or_default`, so the record parses
/// short. A default on an earlier read is NOT visible here: the read after it
/// refuses the same cut. [`every_huge_count_is_refused_at_the_count`] pins the
/// counts instead.
#[test]
fn every_truncation_is_refused() {
    let bytes = bytes();
    assert!(record(&mut Cursor::new(&bytes)).is_ok(), "the whole record");
    for len in 0..bytes.len() {
        let got = record(&mut Cursor::new(&bytes[..len]));
        assert!(
            matches!(got, Err(ClothRecordError::Cursor(_))),
            "cut at {len} of {}: {got:?}",
            bytes.len()
        );
    }
}

/// **Every count word at its maximum is refused at its own array, as an
/// implausible count of that array's stride, before the array is read or
/// reserved.** Each case changes one word of the valid fixture: `a`, `b`,
/// the lock count (the groups), the vertex, index and obstacle counts, the
/// soft-lock and constraint counts. Fails on: any of those counts not passed
/// through `bounded_count`, or its `?` turned into `unwrap_or_default` (the
/// array reads empty, or reads to a `Truncated` at a later byte, or the next
/// array reads its bytes and the record parses).
#[test]
fn every_huge_count_is_refused_at_the_count() {
    // (name, word offset in the head, word width, stride, array start)
    let cases: [(&str, usize, usize, u32, usize); 8] = [
        ("a", 0, 4, 4, A_AT),
        ("b", 4, 4, 4, B_AT),
        ("locks", 26, 4, 4, B_AT),
        ("vertices", 20, 2, 20, VERTICES_AT),
        ("indices", 22, 4, 2, INDICES_AT),
        ("obstacles", 30, 4, 0x24, OBSTACLES_AT),
        ("soft locks", 34, 2, 4, SOFT_LOCKS_AT),
        ("constraints", 36, 2, 8, CONSTRAINTS_AT),
    ];
    for (name, word, width, stride, at) in cases {
        let mut bytes = bytes();
        let max = if width == 2 {
            u32::from(u16::MAX)
        } else {
            u32::MAX
        };
        bytes[word..word + width].copy_from_slice(&max.to_le_bytes()[..width]);
        let Err(ClothRecordError::Cursor(error)) = record(&mut Cursor::new(&bytes)) else {
            panic!("{name}: a {max} count must not read");
        };
        assert_eq!(
            usize::try_from(error.at).ok(),
            Some(at),
            "{name}: {error:?}"
        );
        assert!(
            matches!(
                error.kind,
                CursorErrorKind::ImplausibleCount { count, stride: s, .. } if count == max && s == stride
            ),
            "{name}: {error:?}"
        );
    }
}

/// **The module docs' allocation bound: a parsed record is under six times
/// the `0x2E`-byte head that can back it.** Fails on: a field added to
/// [`ClothRecord`] that breaks the documented bound.
#[test]
fn a_record_is_under_six_heads() {
    assert!(size_of::<ClothRecord>() < 6 * CLOTH_RECORD_OUT_LEN);
}

/// [`bytes`] as a reduced record: no no-reduction bit, set 1 `(0, 1)`, the
/// prefix `0..2` with one triangle over it, and vertex 2 rebuilt as
/// `0.25 * v0 + 0.75 * v1 + 0 * v0`.
fn reduced_bytes(triangle: [u16; 3]) -> Vec<u8> {
    let mut b = bytes();
    *b.get_mut(0x0C).expect("flags") = 0;
    b.splice(
        0x26..0x2E,
        [1_u16.to_le_bytes(), 2_u16.to_le_bytes()]
            .concat()
            .into_iter()
            .chain(3_u32.to_le_bytes()),
    );
    for v in [0_u16, 1] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&1.0_f32.to_le_bytes());
    for i in triangle {
        b.extend_from_slice(&i.to_le_bytes());
    }
    for w in [0.25_f32, 0.75, 0.0] {
        b.extend_from_slice(&w.to_le_bytes());
    }
    for i in [0_u16, 1, 0] {
        b.extend_from_slice(&i.to_le_bytes());
    }
    b
}

/// **A reduced record reads its LOD 1 in the cloth build's order**: set 1,
/// the reduced indices, the barycentric weights, then their vertex triples;
/// every byte of the size rule's payload is read, and a LOD whose indices
/// leave the prefix is dropped (the piece stays at LOD 0). Fails on: the
/// weights and triples read interleaved.
#[test]
fn a_reduced_record_reads_its_lod_1() {
    let r = record(&mut Cursor::new(&reduced_bytes([0, 1, 0]))).expect("reads");
    let lod = r.lod.expect("a LOD 1");
    assert_eq!(lod.vertex_count, 2);
    assert_eq!(lod.constraints, [(0, 1, 1.0)]);
    assert_eq!(lod.indices, [0, 1, 0]);
    assert_eq!(lod.transitions, [([0.25, 0.75, 0.0], [0, 1, 0])]);
    let outside = record(&mut Cursor::new(&reduced_bytes([0, 1, 2]))).expect("reads");
    assert!(
        outside.lod.is_none(),
        "an index past the prefix: LOD 0 only"
    );
    let no_reduction = record(&mut Cursor::new(&bytes())).expect("reads");
    assert!(no_reduction.lod.is_none());
    let mut long = bytes();
    long.push(0);
    assert_eq!(
        record(&mut Cursor::new(&long)),
        Err(ClothRecordError::Trailing(1))
    );
}

/// Record `+0x13`: the vertex's UV set count.
const UV_SETS_AT: usize = 0x13;
/// Bytes of one [`bytes`] vertex: a position and one UV set.
const ONE_SET_VERTEX_LEN: usize = 20;

/// [`bytes`] with three UV sets: set `k` of vertex `i` is `[10k + i, -k]`.
fn three_set_bytes() -> Vec<u8> {
    let one = bytes();
    let mut b = one.get(..VERTICES_AT).expect("head").to_vec();
    *b.get_mut(UV_SETS_AT).expect("uv set byte") = 3;
    for (i, vertex) in one
        .get(VERTICES_AT..INDICES_AT)
        .expect("vertices")
        .as_chunks::<ONE_SET_VERTEX_LEN>()
        .0
        .iter()
        .enumerate()
    {
        b.extend_from_slice(vertex);
        for k in 1..3_u8 {
            #[allow(clippy::cast_precision_loss, reason = "a fixture")]
            let u = f32::from(k) * 10.0 + i as f32;
            b.extend_from_slice(&u.to_le_bytes());
            b.extend_from_slice(&(-f32::from(k)).to_le_bytes());
        }
    }
    b.extend_from_slice(one.get(INDICES_AT..).expect("tail"));
    b
}

/// **Every UV set of a vertex is kept, and a set the record lacks repeats
/// set 0** (a harbour sail decal samples set 2). Fails on: only set 0 kept (set 2 reads as set 0),
/// or the sets read past the vertex (the indices shift).
#[test]
fn every_uv_set_is_kept_and_a_missing_set_repeats_set_0() {
    let three = three_set_bytes();
    let r = record(&mut Cursor::new(&three)).expect("reads");
    assert_eq!(r.uv_sets, 3);
    assert_eq!(r.uv(2, 0), [2.0, 0.5]);
    assert_eq!(r.uv(2, 1), [12.0, -1.0]);
    assert_eq!(r.uv(1, 2), [21.0, -2.0]);
    assert_eq!(r.uv(1, 3), r.uv(1, 0));
    assert_eq!(r.uv(3, 0), [0.0; 2]);
    assert_eq!(r.indices, [0, 1, 2]);
    let one = record(&mut Cursor::new(&bytes())).expect("reads");
    assert_eq!(one.uv(2, 3), [2.0, 0.5]);
}
