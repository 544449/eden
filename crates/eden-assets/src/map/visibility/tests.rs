// Fixture builders count bytes and cast small lengths into the `u8`/`u16`/
// `u32` count fields the formats use; the payloads here are tens to
// hundreds of bytes, so neither the casts nor the arithmetic can go
// anywhere. Float comparison is *exact* on purpose: every float below is
// a value this parser copies through unchanged, so a tolerance would let
// a field permutation that is wrong by one field pass unnoticed.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::integer_division
)]

use eden_core::CursorErrorKind;

use super::{
    CELL_ENTRY_LEN, CELL_SAMPLES, EMPTY_CELL, Hull, KdNode, MAX_VIS_CELLS, OCCLUDERS_HEADER_LEN,
    OCCLUDERS_MAGIC, OCCLUDERS_MIN_PAYLOAD_LEN, OCCLUDERS_VERSION, Occluder, OccludersChunk,
    OccludersError, RETAIL_HEIGHT_BIAS, SIGHT_HEADER_LEN, SIGHT_INSTANCE_LEN, SIGHT_MAGIC,
    SIGHT_MIN_PAYLOAD_LEN, SIGHT_VERSION, SightChunk, SightError, SightInstance, SightOffsetKind,
    SightRegion, VISDATA_MAGIC, VISDATA_VERSION, VisCell, VisDataChunk, VisDataError, VisGrid,
};

fn le32(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

// ---------------- Sight fixtures ----------------

/// One sized sub-record: `u8 tag`, `u32 size`, payload.
fn sized(tag: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&le32(payload.len() as u32));
    out.extend_from_slice(payload);
    out
}

/// A whole Sight payload from its three blobs.
fn sight_payload(kd: &[u8], instances: &[u8], pool: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&le32(SIGHT_MAGIC));
    out.extend_from_slice(&le32(SIGHT_VERSION));
    out.extend(sized(0, kd));
    out.extend(sized(1, instances));
    out.extend(sized(2, pool));
    out.extend(sized(0xFF, &[]));
    out
}

/// One 56-byte instance record.
fn instance_bytes(list_offset: u32, matrix: [f32; 12], id: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&le32(list_offset));
    for m in matrix {
        out.extend_from_slice(&m.to_le_bytes());
    }
    out.extend_from_slice(&le32(id));
    assert_eq!(out.len(), SIGHT_INSTANCE_LEN);
    out
}

/// One k-d node: two child offsets, a split, and its instance indices.
fn kd_node(low: u32, high: u32, split: f32, instances: &[u32]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&le32(low));
    out.extend_from_slice(&le32(high));
    out.extend_from_slice(&split.to_le_bytes());
    out.extend_from_slice(&le32(instances.len() as u32));
    for i in instances {
        out.extend_from_slice(&le32(*i));
    }
    out
}

fn hull_list_bytes(hull_offsets: &[u32]) -> Vec<u8> {
    let mut out = le32(hull_offsets.len() as u32).to_vec();
    for o in hull_offsets {
        out.extend_from_slice(&le32(*o));
    }
    out
}

fn hull_bytes(flags: u32, planes: &[[f32; 4]]) -> Vec<u8> {
    let mut out = le32(flags).to_vec();
    out.extend_from_slice(&le32(planes.len() as u32));
    for p in planes {
        for f in p {
            out.extend_from_slice(&f.to_le_bytes());
        }
    }
    out
}

/// The identity world->local transform, as a row-major 3x4.
fn identity() -> [f32; 12] {
    [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0,
    ]
}

/// A pool holding one list at offset 0 naming one hull, with `planes`.
fn one_hull_pool(flags: u32, planes: &[[f32; 4]]) -> Vec<u8> {
    let list = hull_list_bytes(&[8]);
    assert_eq!(list.len(), 8);
    let mut out = list;
    out.extend(hull_bytes(flags, planes));
    out
}

// ---------------- Sight tests ----------------

#[test]
fn the_minimum_payload_is_a_header_three_empty_records_and_a_sized_terminator() {
    let payload = sight_payload(&[], &[], &[]);
    assert_eq!(payload.len(), SIGHT_MIN_PAYLOAD_LEN);
    assert_eq!(SIGHT_MIN_PAYLOAD_LEN, 28);
    let chunk = SightChunk::parse(&payload).unwrap();
    assert_eq!(chunk.nodes, []);
    assert_eq!(chunk.instances, []);
    assert_eq!(chunk.planes, []);
    assert!(chunk.root().is_none());
    assert_eq!(chunk.consumed_bytes, SIGHT_MIN_PAYLOAD_LEN);
}

#[test]
fn the_stage_one_stub_is_not_valid_input() {
    // `54 48 47 53 02 00 00 00 FF` -- the 9-byte stage-1 stub. Tag 0 needs a
    // 5-byte record header and one byte is left; this module reads the one tag
    // byte that is there and refuses it. The stage-1 copy is never loaded.
    let stub = [0x54, 0x48, 0x47, 0x53, 0x02, 0x00, 0x00, 0x00, 0xFF];
    let err = SightChunk::parse(&stub).unwrap_err();
    assert!(
        matches!(
            err,
            SightError::UnexpectedTag {
                expected: 0,
                found: 0xFF
            }
        ),
        "{err:?}"
    );
}

#[test]
fn a_bad_magic_is_rejected_before_anything_else_is_read() {
    let mut payload = sight_payload(&[], &[], &[]);
    payload[0] ^= 0xFF;
    assert!(matches!(
        SightChunk::parse(&payload).unwrap_err(),
        SightError::BadMagic { .. }
    ));
}

#[test]
fn the_sight_version_is_an_exact_equality_in_both_directions() {
    for version in [0_u32, 1, 3, 0xFFFF_FFFF] {
        let mut payload = sight_payload(&[], &[], &[]);
        payload[4..8].copy_from_slice(&le32(version));
        assert!(
            matches!(
                SightChunk::parse(&payload).unwrap_err(),
                SightError::UnsupportedVersion { found } if found == version
            ),
            "version {version} should be rejected"
        );
    }
}

#[test]
fn an_instance_blob_that_is_not_a_multiple_of_56_is_rejected() {
    let payload = sight_payload(&[], &[0_u8; 55], &[]);
    assert!(matches!(
        SightChunk::parse(&payload).unwrap_err(),
        SightError::InstanceBlobNotAligned { size: 55 }
    ));
}

#[test]
fn instance_fields_land_where_the_disk_says_and_the_id_sentinel_is_none() {
    let matrix = [
        2.0, 3.0, 5.0, 7.0, //
        11.0, 13.0, 17.0, 19.0, //
        23.0, 29.0, 31.0, 37.0,
    ];
    let mut blob = instance_bytes(0, matrix, 0xFFFF_FFFF);
    blob.extend(instance_bytes(0, identity(), 4711));
    let pool = one_hull_pool(Hull::FLAG_CLASS_B, &[[0.0, 0.0, 1.0, -5.0]]);
    let chunk = SightChunk::parse(&sight_payload(&[], &blob, &pool)).unwrap();

    assert_eq!(chunk.instances.len(), 2);
    assert_eq!(chunk.instances[0].world_to_local, matrix);
    assert_eq!(chunk.instances[0].raw_id, SightInstance::NO_ID);
    assert_eq!(chunk.instances[0].id(), None);
    assert_eq!(chunk.instances[1].id(), Some(4711));
    // Both instances name the same disk offset, so both resolve to the one
    // list -- sharing, which retail does.
    assert_eq!(chunk.instances[0].list, chunk.instances[1].list);
    assert_eq!(chunk.hull_lists.len(), 1);
}

#[test]
fn the_kd_tree_walks_from_offset_zero_and_children_resolve_to_indices() {
    let instances = instance_bytes(0, identity(), u32::MAX);
    let pool = one_hull_pool(Hull::FLAG_CLASS_B, &[[1.0, 0.0, 0.0, -1.0]]);
    // Root at 0 with one index; two leaves at 20 and 36.
    let mut kd = kd_node(20, 36, 1.5, &[0]);
    assert_eq!(kd.len(), 20);
    kd.extend(kd_node(0, 0, 0.0, &[]));
    kd.extend(kd_node(0, 0, 0.0, &[]));
    assert_eq!(kd.len(), 52);

    let chunk = SightChunk::parse(&sight_payload(&kd, &instances, &pool)).unwrap();
    assert_eq!(chunk.nodes.len(), 3);
    let root = *chunk.root().unwrap();
    assert_eq!(root.split, 1.5);
    assert_eq!(chunk.instances_of(&root), &[0]);
    let low = root.low_child().unwrap();
    let high = root.high_child().unwrap();
    assert_ne!(low, high);
    for child in [low, high] {
        let node = chunk.nodes[child as usize];
        assert_eq!(node.low_child(), None);
        assert_eq!(node.high_child(), None);
        assert_eq!(node.instance_count(), 0);
        assert_eq!(chunk.instances_of(&node), []);
    }
}

#[test]
fn a_kd_child_pointing_back_at_a_decoded_node_is_rejected_as_a_cycle() {
    let instances = instance_bytes(0, identity(), u32::MAX);
    let pool = one_hull_pool(0, &[]);
    // A node at 16 whose low child is itself: a cycle.
    let mut kd = kd_node(16, 0, 0.0, &[]);
    kd.extend(kd_node(16, 0, 0.0, &[]));
    let err = SightChunk::parse(&sight_payload(&kd, &instances, &pool)).unwrap_err();
    assert!(
        matches!(
            err,
            SightError::OverlappingRecord {
                region: SightRegion::KdTree,
                offset: 16,
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn a_kd_child_offset_past_the_blob_is_rejected() {
    let instances = instance_bytes(0, identity(), u32::MAX);
    let pool = one_hull_pool(0, &[]);
    let kd = kd_node(0, 4096, 0.0, &[]);
    let err = SightChunk::parse(&sight_payload(&kd, &instances, &pool)).unwrap_err();
    assert!(
        matches!(
            err,
            SightError::BadOffset {
                kind: SightOffsetKind::KdChild,
                offset: 4096,
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn a_kd_node_whose_index_array_leaves_the_blob_is_rejected() {
    let instances = instance_bytes(0, identity(), u32::MAX);
    let pool = one_hull_pool(0, &[]);
    // A 16-byte node claiming 64 indices in a 16-byte blob.
    let mut kd = kd_node(0, 0, 0.0, &[]);
    kd[12..16].copy_from_slice(&le32(64));
    let err = SightChunk::parse(&sight_payload(&kd, &instances, &pool)).unwrap_err();
    assert!(matches!(err, SightError::Cursor(_)), "{err:?}");
}

#[test]
fn a_kd_instance_index_past_the_instance_count_is_rejected() {
    let instances = instance_bytes(0, identity(), u32::MAX);
    let pool = one_hull_pool(0, &[]);
    let kd = kd_node(0, 0, 0.0, &[1]);
    let err = SightChunk::parse(&sight_payload(&kd, &instances, &pool)).unwrap_err();
    assert!(
        matches!(err, SightError::IndexOutOfRange { index: 1, count: 1 }),
        "{err:?}"
    );
}

#[test]
fn kd_bytes_no_node_reaches_are_rejected() {
    let instances = instance_bytes(0, identity(), u32::MAX);
    let pool = one_hull_pool(0, &[]);
    let mut kd = kd_node(0, 0, 0.0, &[]);
    kd.extend_from_slice(&[0_u8; 16]);
    let err = SightChunk::parse(&sight_payload(&kd, &instances, &pool)).unwrap_err();
    assert!(
        matches!(
            err,
            SightError::UncoveredBytes {
                region: SightRegion::KdTree,
                covered: 16,
                total: 32
            }
        ),
        "{err:?}"
    );
}

#[test]
fn hull_lists_and_hulls_are_shared_by_offset_and_planes_land_in_the_arena() {
    let mut instances = instance_bytes(0, identity(), u32::MAX);
    instances.extend(instance_bytes(12, identity(), u32::MAX));
    // Offset 0: a list of two hulls, both at 20. Offset 12: a list of
    // one, also at 20. One hull, three references.
    let mut pool = hull_list_bytes(&[20, 20]);
    assert_eq!(pool.len(), 12);
    pool.extend(hull_list_bytes(&[20]));
    assert_eq!(pool.len(), 20);
    pool.extend(hull_bytes(
        Hull::FLAG_CLASS_A | Hull::FLAG_CLASS_B,
        &[[0.0, 0.0, 1.0, -2.0], [0.0, 0.0, -1.0, -3.0]],
    ));

    let chunk = SightChunk::parse(&sight_payload(&[], &instances, &pool)).unwrap();
    assert_eq!(chunk.hull_lists.len(), 2);
    assert_eq!(chunk.hulls.len(), 1);
    assert_eq!(chunk.planes.len(), 2);
    let first = chunk.hull_lists[chunk.instances[0].list as usize];
    let second = chunk.hull_lists[chunk.instances[1].list as usize];
    assert_eq!(chunk.hulls_of(&first), &[0, 0]);
    assert_eq!(chunk.hulls_of(&second), &[0]);
    let hull = chunk.hulls[0];
    assert_eq!(hull.plane_count(), 2);
    assert_eq!(hull.flags, 0xC);
    let planes = chunk.planes_of(&hull);
    assert_eq!(planes[0].normal, [0.0, 0.0, 1.0]);
    assert_eq!(planes[0].distance, -2.0);
    assert_eq!(planes[1].distance, -3.0);
}

#[test]
fn a_list_offset_past_the_pool_is_rejected_where_the_client_defers_to_a_ray_cast() {
    let instances = instance_bytes(4096, identity(), u32::MAX);
    let pool = one_hull_pool(0, &[]);
    let err = SightChunk::parse(&sight_payload(&[], &instances, &pool)).unwrap_err();
    assert!(
        matches!(
            err,
            SightError::BadOffset {
                kind: SightOffsetKind::HullList,
                offset: 4096,
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn a_hull_offset_past_the_pool_is_rejected() {
    let instances = instance_bytes(0, identity(), u32::MAX);
    let pool = hull_list_bytes(&[4096]);
    let err = SightChunk::parse(&sight_payload(&[], &instances, &pool)).unwrap_err();
    assert!(
        matches!(
            err,
            SightError::BadOffset {
                kind: SightOffsetKind::Hull,
                offset: 4096,
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn overlapping_pool_records_are_rejected() {
    let instances = instance_bytes(0, identity(), u32::MAX);
    // The list at 0 spans bytes 0..8 and names a hull at 4, inside it.
    let mut pool = hull_list_bytes(&[4]);
    pool.extend_from_slice(&[0_u8; 8]);
    let err = SightChunk::parse(&sight_payload(&[], &instances, &pool)).unwrap_err();
    assert!(
        matches!(
            err,
            SightError::OverlappingRecord {
                region: SightRegion::Pool,
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn pool_bytes_no_reachable_record_covers_are_rejected() {
    let instances = instance_bytes(0, identity(), u32::MAX);
    let mut pool = one_hull_pool(0, &[]);
    pool.extend_from_slice(&[0_u8; 4]);
    let err = SightChunk::parse(&sight_payload(&[], &instances, &pool)).unwrap_err();
    assert!(
        matches!(
            err,
            SightError::UncoveredBytes {
                region: SightRegion::Pool,
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn a_missing_terminator_is_an_unexpected_tag() {
    let mut payload = sight_payload(&[], &[], &[]);
    let last = payload.len() - 5;
    payload[last] = 0xFE;
    assert!(matches!(
        SightChunk::parse(&payload).unwrap_err(),
        SightError::UnexpectedTag {
            expected: 0xFF,
            found: 0xFE
        }
    ));
}

#[test]
fn a_record_declaring_more_than_the_payload_holds_fails_at_the_cursor() {
    let mut payload = sight_payload(&[], &[], &[]);
    payload[SIGHT_HEADER_LEN + 1..SIGHT_HEADER_LEN + 5].copy_from_slice(&le32(0xFFFF));
    let err = SightChunk::parse(&payload).unwrap_err();
    assert!(
        matches!(
            err,
            SightError::Cursor(e) if matches!(e.kind, CursorErrorKind::Truncated { .. })
        ),
        "{err:?}"
    );
}

#[test]
fn the_kd_child_sentinel_is_not_the_disk_sentinel() {
    // Disk says `0` for "no child" and index 0 is the root; the runtime
    // sentinel therefore has to be a different value.
    assert_eq!(KdNode::NO_CHILD, u32::MAX);
    let node = KdNode {
        low: 0,
        high: KdNode::NO_CHILD,
        split: 0.0,
        instance_start: 0,
        instance_len: 0,
    };
    assert_eq!(node.low_child(), Some(0));
    assert_eq!(node.high_child(), None);
}

// ---------------- VisData fixtures ----------------

/// A whole `VisData` payload from a blob.
fn visdata_payload(height_bias: f32, blob: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&le32(VISDATA_MAGIC));
    out.extend_from_slice(&le32(VISDATA_VERSION));
    out.extend_from_slice(&height_bias.to_le_bytes());
    out.extend_from_slice(&le32(blob.len() as u32));
    out.extend_from_slice(blob);
    out
}

/// An RLE stream that emits `value` 256 times: the byte twice, then a
/// repeat count of 254.
fn flat_cell_stream(base: f32, scale: f32, value: u8) -> Vec<u8> {
    let mut out = base.to_le_bytes().to_vec();
    out.extend_from_slice(&scale.to_le_bytes());
    out.push(value);
    out.push(value);
    out.push(254);
    out
}

/// A one-cell blob: a single-entry table and one stream.
fn one_cell_blob(stream: &[u8]) -> Vec<u8> {
    let mut out = le32(4).to_vec();
    out.extend_from_slice(stream);
    out
}

// ---------------- VisData tests ----------------

#[test]
fn a_grid_dimension_of_zero_is_refused_and_the_cap_is_a_policy() {
    assert!(matches!(
        VisGrid::new(0, 4).unwrap_err(),
        VisDataError::GridDimZero
    ));
    assert!(matches!(
        VisGrid::new(4, 0).unwrap_err(),
        VisDataError::GridDimZero
    ));
    let grid = VisGrid::new(32, 32).unwrap();
    assert_eq!(grid.cell_count(), MAX_VIS_CELLS);
    assert!(matches!(
        VisGrid::new(33, 32).unwrap_err(),
        VisDataError::GridTooLarge { .. }
    ));
    // A `u32` product that would wrap a 32-bit multiply is rejected.
    assert!(matches!(
        VisGrid::new(0x1_0000, 0x1_0000).unwrap_err(),
        VisDataError::GridTooLarge { .. }
    ));
}

#[test]
fn max_vis_cells_is_edens_terrain_cap_expressed_in_blocks() {
    use super::super::terrain::{BLOCK_CELLS, MAX_GRID_CELLS};
    assert_eq!(MAX_VIS_CELLS, MAX_GRID_CELLS as usize / BLOCK_CELLS);
    // 3.5x the largest retail VisData grid, which is 288 cells.
    const { assert!(MAX_VIS_CELLS > 288 * 3) };
}

#[test]
fn a_blob_of_only_sentinels_parses_and_decodes_to_nothing() {
    let grid = VisGrid::new(2, 2).unwrap();
    let blob: Vec<u8> = (0..4).flat_map(|_| le32(EMPTY_CELL)).collect();
    let payload = visdata_payload(RETAIL_HEIGHT_BIAS, &blob);
    let chunk = VisDataChunk::parse(&payload, grid).unwrap();
    assert_eq!(chunk.height_bias, RETAIL_HEIGHT_BIAS);
    assert_eq!(chunk.cells_with_data(), 0);
    assert_eq!(chunk.slack(), 0);
    assert_eq!(chunk.cell(1, 1).unwrap(), None);
    assert_eq!(chunk.cell_offset(0, 0).unwrap(), None);
    // Smallest real payload in retail: 32 bytes, four sentinel cells.
    assert_eq!(payload.len(), 32);
}

#[test]
fn the_visdata_magic_and_version_are_exact_equalities() {
    let grid = VisGrid::new(1, 1).unwrap();
    let blob = one_cell_blob(&flat_cell_stream(0.0, 1.0, 1));
    let mut payload = visdata_payload(0.0, &blob);
    payload[0] ^= 0xFF;
    assert!(matches!(
        VisDataChunk::parse(&payload, grid).unwrap_err(),
        VisDataError::BadMagic { .. }
    ));
    let mut payload = visdata_payload(0.0, &blob);
    payload[4..8].copy_from_slice(&le32(1));
    assert!(matches!(
        VisDataChunk::parse(&payload, grid).unwrap_err(),
        VisDataError::UnsupportedVersion { found: 1 }
    ));
}

#[test]
fn a_blob_too_short_for_the_cell_table_is_rejected_where_the_client_reads_out_of_bounds() {
    // Nothing in the chunk says the blob holds `4*W*H`, so it is checked.
    let grid = VisGrid::new(4, 4).unwrap();
    let payload = visdata_payload(0.0, &[0_u8; 8]);
    assert!(matches!(
        VisDataChunk::parse(&payload, grid).unwrap_err(),
        VisDataError::BlobShorterThanCellTable {
            blob_size: 8,
            required: 64
        }
    ));
}

#[test]
fn a_run_decodes_to_exactly_256_samples_and_zero_means_no_value() {
    let grid = VisGrid::new(1, 1).unwrap();
    let blob = one_cell_blob(&flat_cell_stream(100.0, 0.5, 4));
    let payload = visdata_payload(0.0, &blob);
    let chunk = VisDataChunk::parse(&payload, grid).unwrap();
    assert_eq!(chunk.cells_with_data(), 1);
    assert_eq!(chunk.slack(), 0);
    let cell = chunk.cell(0, 0).unwrap().unwrap();
    assert_eq!(cell.samples.len(), CELL_SAMPLES);
    assert!(cell.samples.iter().all(|&s| s == 4));
    assert_eq!(cell.height(0), Some(102.0));
    assert_eq!(cell.height(255), Some(102.0));
    assert_eq!(cell.height(256), None);

    let zeroed = VisCell {
        base: 100.0,
        scale: 0.5,
        samples: [0; CELL_SAMPLES],
    };
    assert_eq!(zeroed.height(0), None);
}

#[test]
fn a_run_marker_needs_a_fresh_pair_and_mixed_streams_decode_in_order() {
    // 1, 2, 2, 253 -> [1, 2, 2 x 253] = 256; the pair is consumed, so the
    // 253 is a count and not a third sample.
    let grid = VisGrid::new(1, 1).unwrap();
    let mut stream = 0.0_f32.to_le_bytes().to_vec();
    stream.extend_from_slice(&1.0_f32.to_le_bytes());
    stream.extend_from_slice(&[1, 2, 2, 253]);
    let payload = visdata_payload(0.0, &one_cell_blob(&stream));
    let chunk = VisDataChunk::parse(&payload, grid).unwrap();
    let cell = chunk.cell(0, 0).unwrap().unwrap();
    assert_eq!(cell.samples[0], 1);
    assert!(cell.samples[1..].iter().all(|&s| s == 2));
}

#[test]
fn a_run_overrunning_the_256th_sample_is_rejected() {
    let grid = VisGrid::new(1, 1).unwrap();
    let mut stream = 0.0_f32.to_le_bytes().to_vec();
    stream.extend_from_slice(&1.0_f32.to_le_bytes());
    stream.extend_from_slice(&[7, 7, 255]);
    let payload = visdata_payload(0.0, &one_cell_blob(&stream));
    let err = VisDataChunk::parse(&payload, grid).unwrap_err();
    // One sample emitted, then the pair opens a 255-long run: 1 + 256 would be
    // 257.
    assert!(
        matches!(
            err,
            VisDataError::RunOverruns {
                emitted: 1,
                run: 256
            }
        ),
        "{err:?}"
    );
}

#[test]
fn an_rle_stream_running_past_the_blob_is_bounded_where_the_client_bounds_nothing() {
    let grid = VisGrid::new(1, 1).unwrap();
    let mut stream = 0.0_f32.to_le_bytes().to_vec();
    stream.extend_from_slice(&1.0_f32.to_le_bytes());
    // One sample, then the blob ends.
    stream.push(9);
    let err =
        VisDataChunk::parse(&visdata_payload(0.0, &one_cell_blob(&stream)), grid).unwrap_err();
    assert!(
        matches!(
            err,
            VisDataError::Cursor(e) if matches!(e.kind, CursorErrorKind::Truncated { .. })
        ),
        "{err:?}"
    );
}

#[test]
fn a_cell_offset_whose_base_and_scale_leave_the_blob_is_rejected() {
    // The offset is inside the blob and the 8-byte header is not.
    let grid = VisGrid::new(1, 1).unwrap();
    let mut blob = le32(4).to_vec();
    blob.extend_from_slice(&[0_u8; 4]);
    let err = VisDataChunk::parse(&visdata_payload(0.0, &blob), grid).unwrap_err();
    assert!(
        matches!(
            err,
            VisDataError::CellOffsetOutOfRange {
                offset: 4,
                blob_size: 8
            }
        ),
        "{err:?}"
    );
}

#[test]
fn a_cell_outside_the_grid_is_an_error_not_a_wrapped_index() {
    let grid = VisGrid::new(2, 1).unwrap();
    let mut blob = le32(EMPTY_CELL).to_vec();
    blob.extend_from_slice(&le32(EMPTY_CELL));
    let payload = visdata_payload(0.0, &blob);
    let chunk = VisDataChunk::parse(&payload, grid).unwrap();
    assert!(matches!(
        chunk.cell(2, 0).unwrap_err(),
        VisDataError::CellOutOfGrid { x: 2, y: 0, .. }
    ));
    assert!(matches!(
        chunk.cell(0, 1).unwrap_err(),
        VisDataError::CellOutOfGrid { y: 1, .. }
    ));
}

#[test]
fn blob_slack_is_reported_and_not_rejected() {
    let grid = VisGrid::new(1, 1).unwrap();
    let mut blob = one_cell_blob(&flat_cell_stream(0.0, 1.0, 3));
    blob.extend_from_slice(&[0xAB; 6]);
    let payload = visdata_payload(0.0, &blob);
    let chunk = VisDataChunk::parse(&payload, grid).unwrap();
    assert_eq!(chunk.slack(), 6);
    assert_eq!(chunk.blob().len(), blob.len());
    assert_eq!(chunk.grid(), grid);
}

#[test]
fn cells_are_addressed_row_major_with_x_fastest() {
    // The cell *table* order is `W*y + x`; the 16x16 order *inside* a cell is
    // assumed, and this module deliberately does not encode it.
    let grid = VisGrid::new(2, 2).unwrap();
    let table_len = 16_u32;
    let mut blob = Vec::new();
    blob.extend_from_slice(&le32(EMPTY_CELL));
    blob.extend_from_slice(&le32(EMPTY_CELL));
    blob.extend_from_slice(&le32(EMPTY_CELL));
    blob.extend_from_slice(&le32(table_len));
    blob.extend_from_slice(&flat_cell_stream(1.0, 2.0, 5));
    let payload = visdata_payload(0.0, &blob);
    let chunk = VisDataChunk::parse(&payload, grid).unwrap();
    assert_eq!(chunk.cell_offset(1, 1).unwrap(), Some(table_len));
    assert_eq!(chunk.cell_offset(0, 1).unwrap(), None);
    assert_eq!(chunk.cell(1, 1).unwrap().unwrap().base, 1.0);
    assert_eq!(chunk.grid().table_len(), CELL_ENTRY_LEN * 4);
}

// ---------------- Occluders fixtures ----------------

/// A whole Occluders payload — **bare tags, no size fields anywhere**.
fn occluders_payload(records: &[(u32, Vec<[f32; 3]>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&le32(OCCLUDERS_MAGIC));
    out.extend_from_slice(&le32(OCCLUDERS_VERSION));
    out.push(0x00);
    out.extend_from_slice(&(records.len() as u16).to_le_bytes());
    for (id, verts) in records {
        out.push(verts.len() as u8);
        out.extend_from_slice(&le32(*id));
        for v in verts {
            for c in v {
                out.extend_from_slice(&c.to_le_bytes());
            }
        }
    }
    out.push(0xFF);
    out
}

/// A vertical wall quad — the only shape retail uses.
fn wall_quad() -> Vec<[f32; 3]> {
    vec![
        [0.0, 0.0, -100.0],
        [500.0, 250.0, -100.0],
        [500.0, 250.0, 900.0],
        [0.0, 0.0, 900.0],
    ]
}

// ---------------- Occluders tests ----------------

#[test]
fn the_twelve_byte_payload_212_retail_chunks_carry_parses_to_nothing() {
    let payload = occluders_payload(&[]);
    assert_eq!(payload.len(), OCCLUDERS_MIN_PAYLOAD_LEN);
    assert_eq!(OCCLUDERS_MIN_PAYLOAD_LEN, 12);
    let chunk = OccludersChunk::parse(&payload).unwrap();
    assert_eq!(chunk.occluders, []);
    assert_eq!(chunk.vertices, <[[f32; 3]; 0]>::default());
    assert_eq!(chunk.consumed_bytes, 12);
}

#[test]
fn a_four_vertex_wall_quad_round_trips_through_the_arena() {
    let quad = wall_quad();
    let chunk = OccludersChunk::parse(&occluders_payload(&[(0, quad.clone())])).unwrap();
    assert_eq!(chunk.occluders.len(), 1);
    let occluder = chunk.occluders[0];
    assert_eq!(occluder.id, 0);
    assert_eq!(occluder.vertex_count(), 4);
    assert_eq!(chunk.vertices_of(&occluder), quad.as_slice());
    assert_eq!(chunk.consumed_bytes, 12 + 5 + 48);
}

#[test]
fn several_occluders_keep_their_own_contiguous_vertex_runs() {
    let payload = occluders_payload(&[
        (0, wall_quad()),
        (7, vec![[1.0, 2.0, 3.0]]),
        (0, wall_quad()),
    ]);
    let chunk = OccludersChunk::parse(&payload).unwrap();
    assert_eq!(chunk.vertices.len(), 9);
    assert_eq!(chunk.occluders[1].id, 7);
    assert_eq!(chunk.vertices_of(&chunk.occluders[1]), &[[1.0, 2.0, 3.0]]);
    assert_eq!(
        chunk.vertices_of(&chunk.occluders[2]),
        wall_quad().as_slice()
    );
}

#[test]
fn a_zero_vertex_occluder_is_carried_and_produces_no_nan() {
    // Eden builds no centroid, so there is nothing to divide by zero.
    let chunk = OccludersChunk::parse(&occluders_payload(&[(5, Vec::new())])).unwrap();
    assert_eq!(chunk.occluders[0].vertex_count(), 0);
    assert_eq!(chunk.occluders[0].id, 5);
    assert_eq!(
        chunk.vertices_of(&chunk.occluders[0]),
        <[[f32; 3]; 0]>::default()
    );
    assert_eq!(chunk.vertices, <[[f32; 3]; 0]>::default());
}

#[test]
fn the_occluders_magic_and_version_are_exact_equalities() {
    let mut payload = occluders_payload(&[]);
    payload[0] ^= 0xFF;
    assert!(matches!(
        OccludersChunk::parse(&payload).unwrap_err(),
        OccludersError::BadMagic { .. }
    ));
    for version in [0_u32, 2] {
        let mut payload = occluders_payload(&[]);
        payload[4..8].copy_from_slice(&le32(version));
        assert!(matches!(
            OccludersChunk::parse(&payload).unwrap_err(),
            OccludersError::UnsupportedVersion { found } if found == version
        ));
    }
}

#[test]
fn a_missing_record_tag_or_terminator_is_an_unexpected_tag() {
    let mut payload = occluders_payload(&[]);
    payload[OCCLUDERS_HEADER_LEN] = 0x03;
    assert!(matches!(
        OccludersChunk::parse(&payload).unwrap_err(),
        OccludersError::UnexpectedTag {
            expected: 0,
            found: 3
        }
    ));

    let mut payload = occluders_payload(&[(0, wall_quad())]);
    let last = payload.len() - 1;
    payload[last] = 0x00;
    assert!(matches!(
        OccludersChunk::parse(&payload).unwrap_err(),
        OccludersError::UnexpectedTag {
            expected: 0xFF,
            found: 0
        }
    ));
}

#[test]
fn a_count_larger_than_the_payload_can_hold_is_rejected_before_a_vec_is_sized() {
    let mut payload = occluders_payload(&[]);
    payload[OCCLUDERS_HEADER_LEN + 1..OCCLUDERS_HEADER_LEN + 3]
        .copy_from_slice(&u16::MAX.to_le_bytes());
    let err = OccludersChunk::parse(&payload).unwrap_err();
    assert!(
        matches!(
            err,
            OccludersError::Cursor(e)
                if matches!(e.kind, CursorErrorKind::ImplausibleCount { .. })
        ),
        "{err:?}"
    );
}

#[test]
fn a_truncated_vertex_array_is_a_cursor_error() {
    let mut payload = occluders_payload(&[(0, wall_quad())]);
    payload.truncate(payload.len() - 13);
    let err = OccludersChunk::parse(&payload).unwrap_err();
    assert!(matches!(err, OccludersError::Cursor(_)), "{err:?}");
}

#[test]
fn an_occluder_from_another_chunk_resolves_to_the_empty_slice() {
    let chunk = OccludersChunk::parse(&occluders_payload(&[(0, wall_quad())])).unwrap();
    let alien = Occluder {
        id: 0,
        start: 99,
        len: 4,
    };
    assert_eq!(chunk.vertices_of(&alien), <[[f32; 3]; 0]>::default());
}
