// Test scaffolding only: the arithmetic below sizes synthetic payloads
// from literal counts, where an overflow or a truncating division would
// be a bug in the test rather than a parse hazard. The parser itself uses
// `checked_*` and `bounded_count` throughout, which is what these tests
// exist to exercise.
#![allow(clippy::arithmetic_side_effects, clippy::integer_division)]

use eden_core::CursorErrorKind;

use super::super::fvf::{FvfError, GR_FVF_GROUP, GR_FVF_NORMAL, GR_FVF_POSITION, VertexSemantic};
use super::{
    GEOSET_COUNT_MAX, GEOSET_RECORD_LEN, Geoset, GeosetError, Geosets, GroupIndex, Lod,
    MIN_GEOSET_LEN, MaterialIndex, SEAM_RECORD_LEN, TransformId,
};

/// The `dat_fvf` whose conversion is `Position` alone: 12-byte vertices.
const DAT_POSITION: u32 = GR_FVF_POSITION;
/// `Position | Group`: 16-byte vertices, the grouped minimum.
const DAT_POSITION_GROUP: u32 = GR_FVF_POSITION | GR_FVF_GROUP;

/// Builds one `0x24`-byte record header. Every argument lands in a
/// different field, so a transposed layout cannot pass any test using it.
#[allow(clippy::too_many_arguments)]
fn header(
    material: u16,
    exporter_flag: u16,
    n0: u32,
    n1: u32,
    n2: u32,
    vertex_count: u32,
    dat_fvf: u32,
    group_count: u32,
    transform_id_count: u32,
    seam_count: u32,
) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&material.to_le_bytes());
    b.extend_from_slice(&exporter_flag.to_le_bytes());
    for v in [
        n0,
        n1,
        n2,
        vertex_count,
        dat_fvf,
        group_count,
        transform_id_count,
        seam_count,
    ] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(b.len(), GEOSET_RECORD_LEN);
    b
}

/// A whole geoset: header plus payload, in the geoset skip's order.
#[allow(clippy::too_many_arguments)]
fn geoset(
    material: u16,
    lods: [u32; 3],
    dat_fvf: u32,
    vertex_stride: usize,
    vertices: &[u8],
    group_transform_counts: &[u32],
    transform_ids: &[u32],
    seam_count: u32,
) -> Vec<u8> {
    assert_eq!(vertices.len() % vertex_stride, 0);
    let vertex_count = u32::try_from(vertices.len() / vertex_stride).unwrap();
    let [n0, n1, n2] = lods;
    let stored_1 = if n1 == n0 { 0 } else { n1 };
    let stored_2 = if n2 == n1 { 0 } else { n2 };
    let total_indices = n0 + stored_1 + stored_2;

    let mut b = header(
        material,
        0,
        n0,
        n1,
        n2,
        vertex_count,
        dat_fvf,
        u32::try_from(group_transform_counts.len()).unwrap(),
        u32::try_from(transform_ids.len()).unwrap(),
        seam_count,
    );
    for i in 0..total_indices {
        b.extend_from_slice(&u16::try_from(i % 0x1_0000).unwrap().to_le_bytes());
    }
    b.extend_from_slice(vertices);
    for c in group_transform_counts {
        b.extend_from_slice(&c.to_le_bytes());
    }
    for id in transform_ids {
        b.extend_from_slice(&id.to_le_bytes());
    }
    b.extend(std::iter::repeat_n(
        0xAAu8,
        usize::try_from(seam_count).unwrap() * SEAM_RECORD_LEN,
    ));
    b
}

/// The smallest legal geoset: one index, one position-only vertex, one
/// group, one transform id, no seams.
fn minimal_geoset() -> Vec<u8> {
    geoset(0, [1, 1, 1], DAT_POSITION, 12, &[0; 12], &[1], &[7], 0)
}

fn walk(bytes: &[u8], count: u32) -> Result<Vec<Geoset<'_>>, GeosetError> {
    Geosets::new(bytes, count)?.collect()
}

#[test]
fn the_smallest_legal_geoset_is_fifty_eight_bytes() {
    let bytes = minimal_geoset();
    assert_eq!(bytes.len(), MIN_GEOSET_LEN);
    assert_eq!(MIN_GEOSET_LEN, 58);

    let mut walker = Geosets::new(&bytes, 1).unwrap();
    let g = walker.next().unwrap().unwrap();
    assert_eq!(g.vertex_count(), 1);
    assert_eq!(g.layout().stride().get(), 12);
    assert_eq!(g.indices().count(), 1);
    assert_eq!(g.groups().group_count(), 1);
    assert_eq!(
        g.groups().transforms_of(GroupIndex(0)),
        Some(&[TransformId(7)][..])
    );
    assert!(walker.next().is_none());
    assert_eq!(walker.remaining(), 0, "the walk must land on the end");
}

/// Every header field decoded from its own offset. Distinct values, so a
/// field read one slot early or late cannot pass.
#[test]
fn each_header_field_decodes_from_its_own_offset() {
    let bytes = geoset(
        0x1234,
        [3, 6, 6],
        DAT_POSITION_GROUP,
        16,
        &[0; 16 * 2],
        &[2, 3],
        &[10, 11, 12, 13, 14],
        2,
    );
    let g = &walk(&bytes, 1).unwrap()[0];
    assert_eq!(g.material(), MaterialIndex(0x1234));
    assert_eq!(g.exporter_flag(), 0);
    assert_eq!(g.lod_index_counts(), [3, 6, 6]);
    assert_eq!(g.vertex_count(), 2);
    assert_eq!(g.groups().group_count(), 2);
    assert_eq!(g.groups().transform_counts(), &[2, 3]);
    assert_eq!(
        g.groups().transforms_of(GroupIndex(0)),
        Some(&[TransformId(10), TransformId(11)][..])
    );
    assert_eq!(
        g.groups().transforms_of(GroupIndex(1)),
        Some(&[TransformId(12), TransformId(13), TransformId(14)][..])
    );
    assert_eq!(g.groups().transforms_of(GroupIndex(2)), None);
    assert_eq!(g.seam_bytes().len(), 2 * SEAM_RECORD_LEN);
    assert_eq!(g.index_bytes().len(), (3 + 6) * 2);
}

/// The `+0x00` / `+0x02` split, which the client settles against one
/// `u32`. A `u32` read would
/// swallow the exporter flag and report material `0x0001_1234`.
#[test]
fn the_material_index_is_sixteen_bits_and_the_flag_is_separate() {
    let mut bytes = minimal_geoset();
    bytes[0] = 0x34;
    bytes[1] = 0x12;
    bytes[2] = 0x01;
    bytes[3] = 0x00;
    let g = &walk(&bytes, 1).unwrap()[0];
    assert_eq!(g.material(), MaterialIndex(0x1234));
    assert_eq!(g.exporter_flag(), 1);
}

/// The LOD dedup rule, all four shapes. Getting it
/// wrong lands every later geoset at the wrong offset.
#[test]
fn the_lod_dedup_rule_decides_how_many_indices_are_stored() {
    // n1 == n0 and n2 == n1: only LOD0 is stored, and all three ranges
    // are the same range.
    let bytes = geoset(0, [4, 4, 4], DAT_POSITION, 12, &[0; 12], &[1], &[0], 0);
    let g = &walk(&bytes, 1).unwrap()[0];
    assert_eq!(g.indices().count(), 4);
    assert_eq!(g.lod_range(Lod::L0), 0..4);
    assert_eq!(g.lod_range(Lod::L1), 0..4);
    assert_eq!(g.lod_range(Lod::L2), 0..4);

    // n1 != n0, n2 == n1: LOD0 then LOD1; LOD2 shares LOD1.
    let bytes = geoset(0, [4, 2, 2], DAT_POSITION, 12, &[0; 12], &[1], &[0], 0);
    let g = &walk(&bytes, 1).unwrap()[0];
    assert_eq!(g.indices().count(), 6);
    assert_eq!(g.lod_range(Lod::L0), 0..4);
    assert_eq!(g.lod_range(Lod::L1), 4..6);
    assert_eq!(g.lod_range(Lod::L2), 4..6);

    // All three distinct.
    let bytes = geoset(0, [4, 2, 1], DAT_POSITION, 12, &[0; 12], &[1], &[0], 0);
    let g = &walk(&bytes, 1).unwrap()[0];
    assert_eq!(g.indices().count(), 7);
    assert_eq!(g.lod_range(Lod::L0), 0..4);
    assert_eq!(g.lod_range(Lod::L1), 4..6);
    assert_eq!(g.lod_range(Lod::L2), 6..7);

    // The chain trap: L2 is compared against **L1**, not L0. Here
    // n2 == n0 but n2 != n1, so LOD2 *is* stored again.
    let bytes = geoset(0, [4, 2, 4], DAT_POSITION, 12, &[0; 12], &[1], &[0], 0);
    let g = &walk(&bytes, 1).unwrap()[0];
    assert_eq!(g.indices().count(), 10, "L2 is compared against L1, not L0");
    assert_eq!(g.lod_range(Lod::L2), 6..10);
}

/// Two geosets back to back. The second can only land correctly if every
/// size term of the first is right, which is the whole of the format's
/// integrity: there are no offsets to resynchronise on.
#[test]
fn geosets_are_read_back_to_back_with_no_offset_table() {
    let mut bytes = geoset(
        1,
        [3, 3, 3],
        DAT_POSITION,
        12,
        &[0x11; 12 * 2],
        &[1],
        &[5],
        1,
    );
    bytes.extend(geoset(
        2,
        [2, 1, 1],
        DAT_POSITION_GROUP,
        16,
        &[0x22; 16],
        &[4],
        &[1, 2, 3, 4],
        0,
    ));

    let walker = Geosets::new(&bytes, 2).unwrap();
    let geosets: Vec<_> = walker.collect::<Result<_, _>>().unwrap();
    assert_eq!(geosets[0].material(), MaterialIndex(1));
    assert_eq!(geosets[0].vertex_bytes(), &[0x11; 24][..]);
    assert_eq!(geosets[0].seam_bytes(), &[0xAA; 12][..]);
    assert_eq!(geosets[1].material(), MaterialIndex(2));
    assert_eq!(geosets[1].vertex_bytes(), &[0x22; 16][..]);
    assert_eq!(geosets[1].groups().transform_counts(), &[4]);

    let mut walker = Geosets::new(&bytes, 2).unwrap();
    while walker.next().is_some() {}
    assert_eq!(walker.remaining(), 0);
    assert_eq!(walker.consumed_bytes(), bytes.len());
}

/// The walk is driven by the declared count, not by exhaustion. A caller
/// asking for fewer records leaves the rest unread.
#[test]
fn the_walk_is_count_driven_and_stops_early() {
    let mut bytes = minimal_geoset();
    bytes.extend(minimal_geoset());

    let mut walker = Geosets::new(&bytes, 1).unwrap();
    assert!(walker.next().is_some());
    assert!(walker.next().is_none());
    assert_eq!(walker.remaining(), MIN_GEOSET_LEN);

    assert_eq!(walk(&bytes, 0).unwrap().len(), 0);
    assert_eq!(walk(&bytes, 2).unwrap().len(), 2);
}

#[test]
fn a_count_past_the_clients_cap_is_refused_before_anything_is_read() {
    assert_eq!(
        Geosets::new(&[], GEOSET_COUNT_MAX + 1).unwrap_err(),
        GeosetError::CountTooLarge {
            count: GEOSET_COUNT_MAX + 1
        }
    );
    assert!(Geosets::new(&[], GEOSET_COUNT_MAX).is_ok());
    assert!(Geosets::new(&[], u32::MAX).is_err());
}

/// The geoset skip's guard: each of the four fields, individually zeroed.
#[test]
fn each_of_the_four_guarded_counts_is_rejected_when_zero() {
    for (offset, field) in [
        (0x04, "index_count_lod0"),
        (0x10, "vertex_count"),
        (0x18, "group_count"),
        (0x1C, "transform_id_count"),
    ] {
        let mut bytes = minimal_geoset();
        bytes[offset..offset + 4].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(
            walk(&bytes, 1).unwrap_err(),
            GeosetError::ZeroCount { index: 0, field },
            "offset {offset:#x}"
        );
    }
}

#[test]
fn a_zero_stride_format_is_refused_before_the_vertex_block_is_sized() {
    let mut bytes = minimal_geoset();
    bytes[0x14..0x18].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(
        walk(&bytes, 1).unwrap_err(),
        GeosetError::Fvf {
            index: 0,
            source: FvfError::ZeroStride { gr_fvf: 0 },
        }
    );
}

/// The client's rule (more than one group needs the group FVF bit),
/// inverted into a rejection.
#[test]
fn more_than_one_group_without_a_group_attribute_is_refused() {
    let bytes = geoset(
        0,
        [1, 1, 1],
        DAT_POSITION,
        12,
        &[0; 12],
        &[1, 1],
        &[0, 1],
        0,
    );
    assert_eq!(
        walk(&bytes, 1).unwrap_err(),
        GeosetError::GroupsWithoutGroupAttribute {
            index: 0,
            group_count: 2,
        }
    );
}

#[test]
fn a_group_naming_more_than_four_transforms_is_refused() {
    let bytes = geoset(
        0,
        [1, 1, 1],
        DAT_POSITION,
        12,
        &[0; 12],
        &[5],
        &[0, 1, 2, 3, 4],
        0,
    );
    assert_eq!(
        walk(&bytes, 1).unwrap_err(),
        GeosetError::GroupTransformCount {
            index: 0,
            group: 0,
            count: 5,
        }
    );
}

#[test]
fn a_group_naming_no_transform_is_refused() {
    let mut bytes = minimal_geoset();
    // group_transform_count[0] sits after the header, one index and one
    // 12-byte vertex.
    let at = GEOSET_RECORD_LEN + 2 + 12;
    bytes[at..at + 4].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(
        walk(&bytes, 1).unwrap_err(),
        GeosetError::GroupTransformCount {
            index: 0,
            group: 0,
            count: 0,
        }
    );
}

#[test]
fn per_group_counts_that_disagree_with_the_declared_total_are_refused() {
    let mut bytes = header(0, 0, 1, 1, 1, 1, DAT_POSITION, 1, 2, 0);
    bytes.extend_from_slice(&0u16.to_le_bytes()); // one index
    bytes.extend_from_slice(&[0; 12]); // one vertex
    bytes.extend_from_slice(&1u32.to_le_bytes()); // group 0 names 1
    bytes.extend_from_slice(&0u32.to_le_bytes()); // but 2 are declared
    bytes.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(
        walk(&bytes, 1).unwrap_err(),
        GeosetError::TransformIdCountMismatch {
            index: 0,
            sum: 1,
            declared: 2,
        }
    );
}

/// A count no buffer could satisfy must be refused against the bytes
/// remaining, not against a magic ceiling, and must reserve nothing.
#[test]
fn an_adversarial_count_is_bounded_against_the_window() {
    for offset in [0x04, 0x10, 0x1C, 0x20] {
        let mut bytes = minimal_geoset();
        bytes[offset..offset + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        let err = walk(&bytes, 1).unwrap_err();
        match err {
            GeosetError::Cursor(c) => assert!(
                matches!(c.kind, CursorErrorKind::ImplausibleCount { .. }),
                "offset {offset:#x}: {c:?}"
            ),
            GeosetError::TransformIdCountMismatch { .. } => {}
            other => panic!("offset {offset:#x}: {other:?}"),
        }
    }
}

/// Truncation anywhere in the payload is an error, never a partial
/// geoset. Every prefix of a valid geoset must fail.
#[test]
fn every_truncation_of_a_valid_geoset_is_refused() {
    let full = geoset(
        7,
        [2, 1, 1],
        DAT_POSITION_GROUP,
        16,
        &[0; 16 * 2],
        &[2],
        &[3, 4],
        1,
    );
    for cut in 0..full.len() {
        let err = walk(&full[..cut], 1).unwrap_err();
        assert!(
            matches!(err, GeosetError::Cursor(_)),
            "prefix of {cut} bytes gave {err:?}"
        );
    }
    assert!(walk(&full, 1).is_ok());
}

/// A failed walk is terminal: the format has no offsets, so there is
/// nothing to resynchronise on and the iterator must not keep yielding.
#[test]
fn a_failure_ends_the_walk() {
    let mut bytes = minimal_geoset();
    bytes.extend(minimal_geoset());
    bytes[0x04..0x08].copy_from_slice(&0u32.to_le_bytes());

    let mut walker = Geosets::new(&bytes, 2).unwrap();
    assert!(walker.next().unwrap().is_err());
    assert!(walker.next().is_none());
}

/// The group index lives at `+12`, before the normal. This test builds
/// vertices with a distinct group per vertex and reads them back; a
/// parser that put the normal at `+12` would read normal bytes here.
#[test]
fn the_per_vertex_group_index_is_read_from_offset_twelve() {
    let fvf = GR_FVF_POSITION | GR_FVF_GROUP | GR_FVF_NORMAL;
    let stride = 28;
    let mut vertices = Vec::new();
    for group in 0..3u32 {
        vertices.extend_from_slice(&[0x01; 12]); // position
        vertices.extend_from_slice(&group.to_le_bytes()); // group at +12
        vertices.extend_from_slice(&[0x02; 12]); // normal at +16
    }
    let bytes = geoset(
        0,
        [1, 1, 1],
        fvf,
        stride,
        &vertices,
        &[1, 1, 1],
        &[9, 8, 7],
        0,
    );
    let g = &walk(&bytes, 1).unwrap()[0];

    assert_eq!(g.layout().stride().get(), 28);
    assert_eq!(
        g.layout().attr(VertexSemantic::Normal).map(|a| a.offset),
        Some(16)
    );
    for i in 0..3u32 {
        assert_eq!(g.group_of_vertex(i), Some(GroupIndex(i)));
    }
    assert_eq!(g.group_of_vertex(3), None, "out of range");
    assert!(g.check_group_indices().is_ok());
}

/// No group attribute means exactly one group, and the absence is
/// reported rather than defaulted to zero.
#[test]
fn a_geoset_without_a_group_attribute_reports_none_per_vertex() {
    let bytes = minimal_geoset();
    let g = &walk(&bytes, 1).unwrap()[0];
    assert_eq!(g.group_of_vertex(0), None);
    assert_eq!(g.groups().group_count(), 1);
    assert!(g.check_group_indices().is_ok());
}

#[test]
fn an_out_of_range_group_index_is_caught_by_the_check_and_not_by_the_walk() {
    let mut vertices = Vec::new();
    vertices.extend_from_slice(&[0; 12]);
    vertices.extend_from_slice(&5u32.to_le_bytes()); // group 5 of 2
    vertices.extend_from_slice(&[0; 12]);
    vertices.extend_from_slice(&5u32.to_le_bytes());
    let bytes = geoset(
        0,
        [1, 1, 1],
        DAT_POSITION_GROUP,
        16,
        &vertices,
        &[1, 1],
        &[0, 1],
        0,
    );
    let g = &walk(&bytes, 1).unwrap()[0];
    assert_eq!(g.group_of_vertex(0), Some(GroupIndex(5)));
    assert_eq!(
        g.check_group_indices().unwrap_err(),
        GeosetError::GroupIndexOutOfRange {
            index: 0,
            vertex: 0,
            group: 5,
            group_count: 2,
        }
    );
}

/// The free integrity check: vertices are stored contiguously
/// in group order, so a backwards run is rejected. This is the check that
/// catches a wrong stride.
#[test]
fn group_indices_that_go_backwards_are_caught() {
    let mut vertices = Vec::new();
    for group in [0u32, 1, 0] {
        vertices.extend_from_slice(&[0; 12]);
        vertices.extend_from_slice(&group.to_le_bytes());
    }
    let bytes = geoset(
        0,
        [1, 1, 1],
        DAT_POSITION_GROUP,
        16,
        &vertices,
        &[1, 1],
        &[0, 1],
        0,
    );
    let g = &walk(&bytes, 1).unwrap()[0];
    assert_eq!(
        g.check_group_indices().unwrap_err(),
        GeosetError::GroupOrderNotContiguous {
            index: 0,
            vertex: 2,
            group: 0,
            previous: 1,
        }
    );
}

/// The error's geoset index must name the record that failed, not the
/// first one -- diagnostics over a 254-record array are useless
/// otherwise.
#[test]
fn errors_name_the_record_that_failed() {
    let mut bytes = minimal_geoset();
    let mut bad = minimal_geoset();
    bad[0x10..0x14].copy_from_slice(&0u32.to_le_bytes());
    bytes.extend(bad);

    let mut walker = Geosets::new(&bytes, 2).unwrap();
    assert!(walker.next().unwrap().is_ok());
    assert_eq!(
        walker.next().unwrap().unwrap_err(),
        GeosetError::ZeroCount {
            index: 1,
            field: "vertex_count",
        }
    );
}

/// The allocation bound: the two owned tables are proportional to the
/// window, never to a declared count.
#[test]
fn owned_tables_stay_proportional_to_the_window() {
    let mut bytes = Vec::new();
    for _ in 0..4 {
        bytes.extend(minimal_geoset());
    }
    let geosets = walk(&bytes, 4).unwrap();
    let owned: usize = geosets
        .iter()
        .map(|g| g.groups().transform_counts().len() + g.groups().transform_ids().len() * 4)
        .sum();
    assert!(
        owned * 4 <= bytes.len() * 5,
        "owned {owned} against {} input bytes",
        bytes.len()
    );
}

/// Arbitrary bytes must never panic and never over-claim. The fuzz
/// target says the same thing with a generator; this keeps a cheap
/// version in the unit suite.
#[test]
fn arbitrary_bytes_never_panic() {
    for seed in 0..512u32 {
        let mut bytes = Vec::new();
        let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
        for _ in 0..(MIN_GEOSET_LEN * 2) {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            bytes.push(u8::try_from(state >> 24).unwrap_or(0));
        }
        for count in [0u32, 1, 2, GEOSET_COUNT_MAX] {
            let Ok(walker) = Geosets::new(&bytes, count) else {
                continue;
            };
            for geoset in walker {
                let Ok(g) = geoset else { break };
                assert!(g.vertex_bytes().len() <= bytes.len());
                assert_eq!(
                    g.vertex_bytes().len(),
                    usize::try_from(g.vertex_count()).unwrap()
                        * usize::from(g.layout().stride().get())
                );
                let _ = g.indices().count();
                let _ = g.check_group_indices();
                for lod in [Lod::L0, Lod::L1, Lod::L2] {
                    let _ = g.lod_range(lod);
                }
            }
        }
    }
}
