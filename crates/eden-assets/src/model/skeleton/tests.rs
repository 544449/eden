use eden_core::CursorErrorKind;

use super::{
    HierarchyByte, HierarchyEncoding, PayloadEnd, SEQUENCE_RECORD_LEN, SKELETON_FLAG_COMPOSITED,
    SKELETON_HEADER_LEN, SKELETON_VERSION, SequenceTable, Skeleton, SkeletonError,
    TRANSFORM_FLAG_ANCESTOR_ONLY, TRANSFORM_RECORD_LEN, Table, Track, Transform,
};

/// Float comparison by bit pattern: every value under test is a literal
/// round-tripped through `to_le_bytes`, so equality is exact and
/// `clippy::float_cmp` is right to want it said explicitly.
fn bits3(v: [f32; 3]) -> [u32; 3] {
    v.map(f32::to_bits)
}

pub(crate) fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..][..4].copy_from_slice(&v.to_le_bytes());
}

fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..][..2].copy_from_slice(&v.to_le_bytes());
}

/// A header with the version word, one sequence, and `transforms` bones.
/// Every other count is zero, which is the smallest legal shape.
fn header(transforms: u32) -> Vec<u8> {
    let mut h = vec![0u8; SKELETON_HEADER_LEN];
    put32(&mut h, 0x00, SKELETON_VERSION);
    put32(&mut h, 0x18, 1);
    put32(&mut h, 0x2C, transforms);
    h
}

/// One `0x10`-byte transform record.
pub(crate) fn record(rest: [f32; 3], flags: u32) -> Vec<u8> {
    let mut r = Vec::with_capacity(TRANSFORM_RECORD_LEN);
    for v in rest {
        r.extend_from_slice(&v.to_le_bytes());
    }
    r.extend_from_slice(&flags.to_le_bytes());
    r
}

/// Appends one track: `count` little-endian `i32` times, then `count`
/// values of `N` little-endian `f32`s -- structure of arrays, times
/// first, which is the layout under test.
pub(crate) fn push_track<const N: usize>(out: &mut Vec<u8>, keys: &[(i32, [f32; N])]) {
    for (t, _) in keys {
        out.extend_from_slice(&t.to_le_bytes());
    }
    for (_, v) in keys {
        for c in v {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
}

/// A keyframe blob: its 6-byte count header then `pos`, `rot`, `scale`
/// in that order.
pub(crate) fn blob(
    pos: &[(i32, [f32; 3])],
    rot: &[(i32, [f32; 4])],
    scale: &[(i32, [f32; 3])],
) -> Vec<u8> {
    let mut b = Vec::new();
    for n in [pos.len(), rot.len(), scale.len()] {
        b.extend_from_slice(&u16::try_from(n).unwrap().to_le_bytes());
    }
    push_track(&mut b, pos);
    push_track(&mut b, rot);
    push_track(&mut b, scale);
    b
}

/// An empty keyframe blob: three zero counts and no tracks.
pub(crate) fn empty_blob() -> Vec<u8> {
    blob(&[], &[], &[])
}

/// The trailing sequence record every legal skeleton carries.
fn sequence() -> Vec<u8> {
    vec![0u8; SEQUENCE_RECORD_LEN]
}

/// One `0x17`-byte sequence record with every field distinct, so a
/// transposed pair cannot pass unnoticed.
///
/// Eight arguments because the record has eight fields and the point of
/// the fixture is to set each one to a different value; collapsing them
/// into a struct would put a second layout between the test and the bytes.
#[allow(clippy::too_many_arguments)]
fn sequence_record(
    animation_file: u8,
    id: u32,
    start: i32,
    end: i32,
    first_event: u8,
    last_event: u8,
    loop_offset: u32,
    param: f32,
) -> Vec<u8> {
    let mut r = Vec::with_capacity(SEQUENCE_RECORD_LEN);
    r.push(animation_file);
    r.extend_from_slice(&id.to_le_bytes());
    r.extend_from_slice(&start.to_le_bytes());
    r.extend_from_slice(&end.to_le_bytes());
    r.push(first_event);
    r.push(last_event);
    r.extend_from_slice(&loop_offset.to_le_bytes());
    r.extend_from_slice(&param.to_le_bytes());
    assert_eq!(r.len(), SEQUENCE_RECORD_LEN);
    r
}

/// A bone-less chunk carrying exactly the sequences given.
fn chunk_with_sequences(records: &[Vec<u8>]) -> Vec<u8> {
    let mut c = header(0);
    put32(&mut c, 0x18, u32::try_from(records.len()).unwrap());
    for r in records {
        c.extend_from_slice(r);
    }
    c
}

/// Header, records, blobs and the one sequence, in payload order.
fn chunk(records: &[Vec<u8>], blobs: &[Vec<u8>]) -> Vec<u8> {
    let mut c = header(u32::try_from(records.len()).unwrap());
    for r in records {
        c.extend_from_slice(r);
    }
    for b in blobs {
        c.extend_from_slice(b);
    }
    c.extend_from_slice(&sequence());
    c
}

#[test]
fn a_minimal_skeleton_has_no_bones_and_lands_exactly() {
    let c = chunk(&[], &[]);
    let s = Skeleton::parse(&c).unwrap();
    assert_eq!(s.transforms().len(), 0);
    assert_eq!(s.sequence_count(), 1);
    assert_eq!(s.payload_end(), PayloadEnd::Exact);
    // Vacuously true, and correct: there is nothing to pose.
    assert!(s.is_bind_pose());
    assert_eq!(s.palette_len(), 0);
}

#[test]
fn a_wrong_version_word_is_refused() {
    let mut c = chunk(&[], &[]);
    put32(&mut c, 0x00, 0x25);
    assert_eq!(
        Skeleton::parse(&c).unwrap_err(),
        SkeletonError::Version {
            found: 0x25,
            expected: SKELETON_VERSION,
        }
    );
}

#[test]
fn a_skeleton_with_no_sequences_is_refused_as_the_client_refuses_it() {
    let mut c = chunk(&[], &[]);
    put32(&mut c, 0x18, 0);
    assert_eq!(Skeleton::parse(&c).unwrap_err(), SkeletonError::NoSequences);
}

#[test]
fn the_header_fields_reach_their_accessors() {
    let mut c = chunk(&[], &[]);
    put32(&mut c, 0x08, 0b101);
    put32(&mut c, 0x30, 0x0000_AB07); // only the low byte is the depth
    let s = Skeleton::parse(&c).unwrap();
    assert_eq!(s.flags(), 0b101);
    assert!(s.is_composited());
    assert_eq!(s.final_stack_depth(), 7);
    assert_eq!(s.lod_band_count(), 0);
    assert_eq!(s.action_point_count(), 0);
}

#[test]
fn the_lod_band_and_action_point_tables_sit_between_the_header_and_the_bones() {
    // Two LOD bands and one action point, then one bone. If either
    // stride were wrong the record would be read off the wrong bytes.
    let mut c = header(1);
    put32(&mut c, 0x14, 2);
    put32(&mut c, 0x34, 1);
    c.extend_from_slice(&[0xAA; 0x10 * 2]);
    c.extend_from_slice(&[0xBB; 0x18]);
    c.extend_from_slice(&record([1.0, 2.0, 3.0], 0x1234_5600));
    c.extend_from_slice(&empty_blob());
    c.extend_from_slice(&sequence());

    let s = Skeleton::parse(&c).unwrap();
    let t = s.transforms()[0];
    assert_eq!(bits3(t.rest()), bits3([1.0, 2.0, 3.0]));
    assert_eq!(t.flags(), 0x1234_5600);
    assert_eq!(s.lod_band_count(), 2);
    assert_eq!(s.action_point_count(), 1);
    assert_eq!(s.payload_end(), PayloadEnd::Exact);
}

/// **THE ACTION-POINT RECORD IS DECODED, NOT SKIPPED, AND ITS ID IS AT `+0`.**
///
/// A point is looked up by the `u32` at `+0x00`. Two records with DIFFERENT
/// ids and positions, so a stride of 0x18 read as anything else lands on the wrong
/// bytes for the second one — a single record cannot catch a stride error.
///
/// The trailing eight bytes are asserted **verbatim** because their meaning is
/// unknown; a decode that dropped or reordered them would erase the only
/// evidence of what they mean.
#[test]
fn action_point_records_decode_their_id_position_and_unknown_tail() {
    let mut c = header(0);
    put32(&mut c, 0x34, 2);
    let mut point = |id: u32, pos: [f32; 3], tail: u8| {
        c.extend_from_slice(&id.to_le_bytes());
        for v in pos {
            c.extend_from_slice(&v.to_le_bytes());
        }
        c.extend_from_slice(&[tail; 8]);
    };
    point(7, [1.0, 2.0, 3.0], 0xA1);
    point(0x4000_0001, [-4.5, 0.0, 6.25], 0xB2);
    c.extend_from_slice(&sequence());

    let s = Skeleton::parse(&c).unwrap();
    assert_eq!(s.action_point_count(), 2);
    let points = s.action_points();
    assert_eq!(points.len(), 2, "one record per count");
    assert_eq!(points[0].id, 7);
    assert_eq!(bits3(points[0].position), bits3([1.0, 2.0, 3.0]));
    assert_eq!(points[0].trailing, [0xA1; 8]);
    // The second record is what a wrong stride gets wrong.
    assert_eq!(points[1].id, 0x4000_0001);
    assert_eq!(bits3(points[1].position), bits3([-4.5, 0.0, 6.25]));
    assert_eq!(points[1].trailing, [0xB2; 8]);
}

/// A declared count with no bytes behind it still names this table.
///
/// `take_table` bounds it as `skip_table` does.
#[test]
fn a_truncated_action_point_table_names_itself() {
    let mut c = header(0);
    put32(&mut c, 0x34, 2);
    c.extend_from_slice(&sequence());
    let err = Skeleton::parse(&c).unwrap_err();
    let SkeletonError::Truncated { table, source } = err else {
        panic!("expected a truncation, got {err:?}");
    };
    assert_eq!(table, Table::ActionPoints);
    assert!(matches!(
        source.kind,
        CursorErrorKind::ImplausibleCount { .. } | CursorErrorKind::Truncated { .. }
    ));
}

#[test]
fn a_truncated_table_names_itself_and_carries_the_clients_code() {
    // Declares two LOD bands but supplies none.
    let mut c = header(0);
    put32(&mut c, 0x14, 2);
    c.extend_from_slice(&sequence());
    let err = Skeleton::parse(&c).unwrap_err();
    let SkeletonError::Truncated { table, source } = err else {
        panic!("expected a truncation, got {err:?}");
    };
    assert_eq!(table, Table::LodBands);
    assert!(matches!(
        source.kind,
        CursorErrorKind::ImplausibleCount { .. } | CursorErrorKind::Truncated { .. }
    ));
}

#[test]
fn every_prefix_of_a_valid_chunk_fails_cleanly() {
    let c = chunk(
        &[record([0.0; 3], 0)],
        &[blob(
            &[(0, [1.0, 2.0, 3.0]), (10, [4.0, 5.0, 6.0])],
            &[],
            &[],
        )],
    );
    assert!(Skeleton::parse(&c).is_ok());
    for cut in 0..c.len() {
        assert!(
            Skeleton::parse(&c[..cut]).is_err(),
            "a {cut}-byte prefix parsed"
        );
    }
}

#[test]
fn a_hostile_transform_count_is_bounded_before_anything_is_sized() {
    let mut c = header(0xFFFF_FFFF);
    c.extend_from_slice(&sequence());
    let err = Skeleton::parse(&c).unwrap_err();
    assert!(
        matches!(
            err,
            SkeletonError::Truncated {
                table: Table::Transforms,
                ..
            }
        ),
        "got {err:?}"
    );
}

#[test]
fn a_hostile_key_count_is_bounded_per_transform() {
    let mut c = header(1);
    c.extend_from_slice(&record([0.0; 3], 0));
    c.extend_from_slice(&0xFFFFu16.to_le_bytes()); // n0
    c.extend_from_slice(&0xFFFFu16.to_le_bytes()); // n1
    c.extend_from_slice(&0xFFFFu16.to_le_bytes()); // n2
    c.extend_from_slice(&sequence());
    let err = Skeleton::parse(&c).unwrap_err();
    assert!(
        matches!(
            err,
            SkeletonError::Truncated {
                table: Table::TransformTracks,
                ..
            }
        ),
        "got {err:?}"
    );
}

#[test]
fn the_track_order_is_position_rotation_scale_and_the_times_come_first() {
    let pos = [(0i32, [1.0f32, 2.0, 3.0]), (5, [4.0, 5.0, 6.0])];
    let rot = [(1i32, [0.0f32, 0.0, 0.0, 1.0]), (7, [1.0, 0.0, 0.0, 0.0])];
    let scl = [(2i32, [2.0f32, 2.0, 2.0]), (9, [3.0, 3.0, 3.0])];
    let c = chunk(&[record([0.0; 3], 0)], &[blob(&pos, &rot, &scl)]);
    let s = Skeleton::parse(&c).unwrap();
    let t = s.transforms()[0];

    assert_eq!(t.key_counts(), [2, 2, 2]);
    assert!(!t.is_keyless());
    assert!(!s.is_bind_pose());

    assert_eq!(t.position().times().collect::<Vec<_>>(), vec![0, 5]);
    assert_eq!(t.position().value(1), Some([4.0, 5.0, 6.0]));
    assert_eq!(t.rotation().times().collect::<Vec<_>>(), vec![1, 7]);
    assert_eq!(t.rotation().value(0), Some([0.0, 0.0, 0.0, 1.0]));
    assert_eq!(t.scale().times().collect::<Vec<_>>(), vec![2, 9]);
    assert_eq!(t.scale().value(1), Some([3.0, 3.0, 3.0]));
    assert_eq!(
        t.scale().values().collect::<Vec<_>>(),
        vec![[2.0, 2.0, 2.0], [3.0, 3.0, 3.0]]
    );

    // Past the end is `None`, never a read into the next track.
    assert_eq!(t.position().time(2), None);
    assert_eq!(t.scale().value(2), None);

    // The blob is exactly `n0*16 + n1*20 + n2*16` bytes after its header.
    assert_eq!(t.track_bytes().len(), 2 * 16 + 2 * 20 + 2 * 16);
    assert_eq!(s.payload_end(), PayloadEnd::Exact);
    assert!(s.check_key_times().is_ok());
}

#[test]
fn a_track_with_exactly_one_key_is_refused() {
    let c = chunk(
        &[record([0.0; 3], 0)],
        &[blob(&[], &[(0, [0.0, 0.0, 0.0, 1.0])], &[])],
    );
    assert_eq!(
        Skeleton::parse(&c).unwrap_err(),
        SkeletonError::LoneKey {
            index: 0,
            track: Track::Rotation,
        }
    );
}

#[test]
fn key_times_that_do_not_advance_are_caught_by_the_separate_check() {
    let c = chunk(
        &[record([0.0; 3], 0)],
        &[blob(&[(4, [0.0; 3]), (4, [0.0; 3])], &[], &[])],
    );
    let s = Skeleton::parse(&c).unwrap();
    assert_eq!(
        s.check_key_times().unwrap_err(),
        SkeletonError::KeyTimesNotIncreasing {
            index: 0,
            track: Track::Position,
            key: 1,
        }
    );
}

#[test]
fn bit_twenty_eight_compacts_the_palette() {
    let c = chunk(
        &[
            record([0.0; 3], 0),
            record([0.0; 3], TRANSFORM_FLAG_ANCESTOR_ONLY),
            record([0.0; 3], 0),
        ],
        &[empty_blob(), empty_blob(), empty_blob()],
    );
    let s = Skeleton::parse(&c).unwrap();
    assert_eq!(s.transforms().len(), 3);
    assert_eq!(s.ancestor_only_count(), 1);
    assert_eq!(s.palette_len(), 2);
    assert_eq!(s.palette_slot(0), Some(0));
    assert_eq!(s.palette_slot(1), None);
    assert_eq!(s.palette_slot(2), Some(1));
    assert_eq!(s.palette_slot(3), None);
}

#[test]
fn the_hierarchy_byte_offers_both_readings_and_picks_neither() {
    assert_eq!(HierarchyByte(0).as_parent(), None);
    assert_eq!(HierarchyByte(0).as_pop_count(), 0);
    assert_eq!(HierarchyByte(1).as_parent(), Some(0));
    assert_eq!(HierarchyByte(1).as_pop_count(), 1);
    assert_eq!(HierarchyByte(255).as_parent(), Some(254));
    assert_eq!(HierarchyByte(255).as_pop_count(), 255);
}

#[test]
fn a_composited_skeleton_reads_its_bytes_as_parent_ids() {
    // 0 is a root; 1's parent is 0; 2's parent is 0; 3's parent is 2.
    let mut c = chunk(
        &[
            record([0.0; 3], 0),
            record([0.0; 3], 1),
            record([0.0; 3], 1),
            record([0.0; 3], 3),
        ],
        &[empty_blob(), empty_blob(), empty_blob(), empty_blob()],
    );
    put32(&mut c, 0x08, SKELETON_FLAG_COMPOSITED);
    let s = Skeleton::parse(&c).unwrap();
    assert!(s.is_composited());
    assert_eq!(s.hierarchy_encoding(), HierarchyEncoding::ParentIds);
    assert!(s.reads_as_parent_tree());
    assert_eq!(s.parents().unwrap(), vec![None, Some(0), Some(0), Some(2)]);
}

#[test]
fn a_plain_skeleton_reads_its_bytes_as_pop_counts() {
    // pop 0 descends, pop 1 stays a sibling, pop 2 goes back up one.
    // 0 root; 1 child of 0; 2 sibling of 1; 3 child of 2; 4 sibling of 1.
    let mut c = chunk(
        &[
            record([0.0; 3], 0),
            record([0.0; 3], 0),
            record([0.0; 3], 1),
            record([0.0; 3], 0),
            record([0.0; 3], 2),
        ],
        &[
            empty_blob(),
            empty_blob(),
            empty_blob(),
            empty_blob(),
            empty_blob(),
        ],
    );
    put32(&mut c, 0x30, 2);
    let s = Skeleton::parse(&c).unwrap();
    assert!(!s.is_composited());
    assert_eq!(s.hierarchy_encoding(), HierarchyEncoding::PopCounts);
    assert!(s.reads_as_pop_counts());
    assert_eq!(
        s.parents().unwrap(),
        vec![None, Some(0), Some(0), Some(2), Some(0)]
    );
}

#[test]
fn a_byte_naming_a_later_transform_is_a_typed_error_not_a_guess() {
    // Transform 0 names transform 2 as its parent -- impossible for a
    // tree whose parents precede their children.
    let mut c = chunk(
        &[record([0.0; 3], 3), record([0.0; 3], 0)],
        &[empty_blob(), empty_blob()],
    );
    put32(&mut c, 0x08, SKELETON_FLAG_COMPOSITED);
    let s = Skeleton::parse(&c).unwrap();
    assert!(!s.reads_as_parent_tree());
    assert_eq!(
        s.parents().unwrap_err(),
        SkeletonError::NotAParentTree { index: 0, byte: 3 }
    );
}

#[test]
fn a_pop_deeper_than_the_stack_is_a_typed_error_not_a_guess() {
    let c = chunk(&[record([0.0; 3], 9)], &[empty_blob()]);
    let s = Skeleton::parse(&c).unwrap();
    assert_eq!(s.hierarchy_encoding(), HierarchyEncoding::PopCounts);
    assert_eq!(
        s.parents().unwrap_err(),
        SkeletonError::NotAPopCountWalk {
            index: 0,
            byte: 9,
            depth: 0,
        }
    );
}

#[test]
fn the_pop_count_reading_is_evaluated_as_generously_as_the_client_does() {
    // Three transforms, all pop 0, so the stack ends three deep. The rule is
    // `depth >= final`, so 3 passes and 4 fails.
    let mut c = chunk(
        &[
            record([0.0; 3], 0),
            record([0.0; 3], 0),
            record([0.0; 3], 0),
        ],
        &[empty_blob(), empty_blob(), empty_blob()],
    );
    put32(&mut c, 0x30, 3);
    assert!(Skeleton::parse(&c).unwrap().reads_as_pop_counts());
    put32(&mut c, 0x30, 4);
    assert!(!Skeleton::parse(&c).unwrap().reads_as_pop_counts());

    // A pop deeper than the stack is refuted at the first transform.
    let mut c = chunk(&[record([0.0; 3], 9)], &[empty_blob()]);
    put32(&mut c, 0x30, 0);
    assert!(!Skeleton::parse(&c).unwrap().reads_as_pop_counts());
}

#[test]
fn a_table_whose_record_size_is_unknown_stops_the_walk() {
    // A table this module does not walk: the walk names it and stops.
    let mut c = header(0);
    put32(&mut c, 0x48, 2);
    c.extend_from_slice(&sequence());
    let end = Skeleton::parse(&c).unwrap().payload_end();
    let PayloadEnd::Unsized { table: got, .. } = end else {
        panic!("0x48 should have stopped the walk, got {end:?}");
    };
    assert_eq!(got, Table::VariableRecords);
}

/// Fails on a stride of `0x0c` per record: the sequence is then read 20 bytes
/// early and the walk does not land exact; a key count read from the wrong word
/// (`+0` or `+8`); the table not kept.
#[test]
fn the_vis_track_table_is_sized_and_the_sequences_follow_it() {
    let mut c = header(0);
    put32(&mut c, 0x38, 2);
    // Track 0: gate 0, two keys, parity 1. Track 1: gate 1, three keys,
    // parity 0. Gate and parity differ from the key count so a misread
    // word changes the size.
    for (gate, keys, parity) in [(0u32, &[0i32, 100][..], 1u32), (1, &[0, 50, 90][..], 0)] {
        c.extend_from_slice(&gate.to_le_bytes());
        c.extend_from_slice(&u32::try_from(keys.len()).unwrap().to_le_bytes());
        c.extend_from_slice(&parity.to_le_bytes());
        for k in keys {
            c.extend_from_slice(&k.to_le_bytes());
        }
    }
    c.extend_from_slice(&sequence());
    let s = Skeleton::parse(&c).unwrap();
    assert_eq!(s.payload_end(), PayloadEnd::Exact);
    assert_eq!(s.vis_track_count(), 2);
    assert_eq!(s.vis_track_bytes().len(), 12 + 8 + 12 + 12);
    assert!(matches!(s.sequence_table(), SequenceTable::Decoded(q) if q.len() == 1));
}

#[test]
fn an_unexplained_remainder_is_reported_rather_than_rejected() {
    let mut c = chunk(&[], &[]);
    c.extend_from_slice(&[0xCD; 5]);
    assert_eq!(
        Skeleton::parse(&c).unwrap().payload_end(),
        PayloadEnd::Trailing { unread: 5 }
    );
}

/// The allocation bound in the module docs quotes a per-transform size.
/// Pin it, so adding a field moves this test before it moves the bound.
#[test]
fn a_transform_is_no_wider_than_its_pinned_size() {
    assert_eq!(size_of::<Transform<'_>>(), 40);
}

// ---- the sequence table ----------------------------------------------

/// Catches every transposition inside the `0x17`-byte record — the two `u32`
/// times are adjacent and the same width, and `id`/`start` and
/// `loop_offset`/`param` are likewise adjacent same-width pairs, so a fixture
/// with equal values would pass a swapped reader. Every field here is distinct
/// for that reason.
#[test]
fn the_sequence_record_fields_sit_at_their_offsets() {
    let c = chunk_with_sequences(&[sequence_record(
        3,
        0xdead_beef,
        1_000,
        9_000,
        7,
        11,
        250,
        0.5,
    )]);
    let s = Skeleton::parse(&c).unwrap();
    let SequenceTable::Decoded(seqs) = s.sequence_table() else {
        panic!("the table must be reachable with no hdr+0x38 records");
    };
    assert_eq!(seqs.len(), 1);
    let q = &seqs[0];
    assert_eq!(q.animation_file(), 3);
    assert!(!q.is_local());
    assert_eq!(q.id(), 0xdead_beef);
    assert_eq!(q.start(), 1_000);
    assert_eq!(q.end(), 9_000);
    assert_eq!(q.first_event(), 7);
    assert_eq!(q.last_event(), 11);
    assert_eq!(q.loop_offset(), 250);
    assert_eq!(q.param().to_bits(), 0.5f32.to_bits());
    assert_eq!(q.duration_ticks(), 8_000);
    assert_eq!(q.loop_point(), 1_250);
    assert!(!q.is_empty());
}

/// Catches a table read at the wrong offset when the model has an event table
/// in front of it — the events are a structure of arrays, so a reader that
/// treats them as `count * 5` contiguous records lands the sequences five bytes
/// per event too early and decodes garbage that is still structurally
/// well-formed.
#[test]
fn the_event_table_does_not_displace_the_sequences() {
    let mut c = header(0);
    put32(&mut c, 0x18, 1);
    put16(&mut c, 0x3C, 3); // three events: u32 raw[3] then u8 tag[3]
    c.extend_from_slice(&[0u8; 3 * 4]);
    c.extend_from_slice(&[0u8; 3]);
    c.extend_from_slice(&sequence_record(0, 42, 5, 15, 0, 0, 0, 0.0));
    let s = Skeleton::parse(&c).unwrap();
    let SequenceTable::Decoded(seqs) = s.sequence_table() else {
        panic!("reachable");
    };
    assert_eq!(seqs[0].id(), 42);
    assert_eq!((seqs[0].start(), seqs[0].end()), (5, 15));
    assert_eq!(s.payload_end(), PayloadEnd::Exact);
}

/// Fails on a vis-track record whose keys run past the chunk being skipped or
/// silently truncated rather than failing.
#[test]
fn a_truncated_vis_track_table_is_the_clients_error_0x11() {
    let mut c = header(0);
    put32(&mut c, 0x38, 1);
    c.extend_from_slice(&0u32.to_le_bytes()); // gate
    c.extend_from_slice(&1000u32.to_le_bytes()); // key count, far too many
    c.extend_from_slice(&0u32.to_le_bytes()); // parity
    let err = Skeleton::parse(&c).unwrap_err();
    assert!(
        matches!(
            err,
            SkeletonError::Truncated {
                table: Table::Table38,
                ..
            }
        ),
        "{err:?}"
    );
}

/// Catches `sequence()` falling back to index `0`: Eden must refuse, or a wrong
/// animation plays with no signal.
#[test]
fn an_out_of_range_sequence_index_is_none_and_not_sequence_zero() {
    let c = chunk_with_sequences(&[
        sequence_record(0, 10, 0, 100, 0, 0, 0, 0.0),
        sequence_record(0, 20, 100, 200, 0, 0, 0, 0.0),
    ]);
    let s = Skeleton::parse(&c).unwrap();
    assert_eq!(s.sequence(0).unwrap().id(), 10);
    assert_eq!(s.sequence(1).unwrap().id(), 20);
    assert!(s.sequence(2).is_none());
    assert!(s.sequence(u32::MAX).is_none());
}

/// Catches the sortedness predicate always answering `true` — it is asserted
/// over the retail archive, so a predicate that cannot say `no` would turn that
/// check into decoration.
#[test]
fn the_sortedness_predicate_can_say_no() {
    let sorted = chunk_with_sequences(&[
        sequence_record(0, 1, 0, 10, 0, 0, 0, 0.0),
        sequence_record(0, 2, 0, 10, 0, 0, 0, 0.0),
    ]);
    assert!(
        Skeleton::parse(&sorted)
            .unwrap()
            .sequences_are_sorted_by_id()
    );

    let unsorted = chunk_with_sequences(&[
        sequence_record(0, 2, 0, 10, 0, 0, 0, 0.0),
        sequence_record(0, 1, 0, 10, 0, 0, 0, 0.0),
    ]);
    assert!(
        !Skeleton::parse(&unsorted)
            .unwrap()
            .sequences_are_sorted_by_id()
    );
}

/// Catches a truncated sequence table being accepted with a short slice rather
/// than refused. The count is attacker-controlled and the records are the last
/// thing before the tables this module cannot size.
#[test]
fn a_truncated_sequence_table_is_refused() {
    let full = chunk_with_sequences(&[sequence_record(0, 1, 0, 10, 0, 0, 0, 0.0)]);
    for cut in SKELETON_HEADER_LEN..full.len() {
        let err = Skeleton::parse(&full[..cut]).unwrap_err();
        assert!(
            matches!(
                err,
                SkeletonError::Truncated {
                    table: Table::Sequences,
                    ..
                }
            ),
            "a {cut}-byte prefix gave {err:?}"
        );
    }
}

/// Catches [`super::SkeletonData`]'s view drifting from the parse it keeps: a
/// bone's blob at the wrong offset, a keyless bone's blob moved off its place
/// (`forms_census` sizes blobs by address), a table not lent back.
#[test]
fn the_kept_parse_is_the_parse() {
    let keyed = blob(
        &[(0, [1.0, 2.0, 3.0]), (10, [4.0, 5.0, 6.0])],
        &[(0, [0.0, 0.0, 0.0, 1.0]), (10, [0.0, 0.6, 0.0, 0.8])],
        &[],
    );
    let records = [
        record([0.5, 0.25, 0.125], 0),
        record([1.0, 0.0, 0.0], 1),
        record([0.0, 2.0, 0.0], 2),
    ];
    let c = chunk(&records, &[empty_blob(), keyed, empty_blob()]);
    let chunk: std::sync::Arc<[u8]> = std::sync::Arc::from(c.as_slice());
    let data = super::SkeletonData::parse(std::sync::Arc::clone(&chunk)).unwrap();
    let parsed = Skeleton::parse(&chunk).unwrap();
    let view = data.skeleton();
    assert!(
        view.transforms.built.get().is_none(),
        "built only when read"
    );
    assert_eq!(view.class_flags(), parsed.class_flags());
    assert!(
        view.transforms.built.get().is_none(),
        "a header field builds nothing"
    );
    assert_eq!(view, parsed);
    for (a, b) in view.transforms().iter().zip(parsed.transforms()) {
        assert_eq!(a.track_bytes().as_ptr(), b.track_bytes().as_ptr());
        assert_eq!(a.track_bytes().len(), b.track_bytes().len());
    }
    assert_eq!(view.transforms()[1].rotation().len(), 2);
}

/// A chunk with two sequences and the placed sounds `sounds`, each
/// `(sequence index, time, name, param, position)`, in the sound table's order.
fn chunk_with_sounds(sounds: &[(u32, i32, u32, f32, [i16; 3])]) -> Vec<u8> {
    let mut c = chunk_with_sequences(&[
        sequence_record(0, 1, 0, 1000, 0, 0, 0, 0.0),
        sequence_record(0, 2, 2000, 3000, 0, 0, 2000, 0.0),
    ]);
    put32(&mut c, 0x40, u32::try_from(sounds.len()).unwrap());
    for &(sequence, ..) in sounds {
        c.extend_from_slice(&sequence.to_le_bytes());
    }
    for &(_, time, name, param, position) in sounds {
        c.extend_from_slice(&time.to_le_bytes());
        c.extend_from_slice(&name.to_le_bytes());
        c.extend_from_slice(&param.to_le_bytes());
        for v in position {
            c.extend_from_slice(&v.to_le_bytes());
        }
    }
    c
}

/// **The placed sounds filed past the last sequence are the model's ambient
/// sounds** -- the run at the end of the sorted index whose sequence index is
/// at or past the sequence count, each with its name, radius word and position;
/// no sequence's clock reaches them. Fails on an ambient record handed to a
/// sequence, a timed record taken as ambient, or the run read from the wrong
/// end of the records.
#[test]
fn the_sounds_filed_past_the_last_sequence_are_the_ambient_ones() {
    let c = chunk_with_sounds(&[
        (0, 100, 3, 0.0, [0, 0, 0]),
        (1, 50, 4, 0.0, [0, 0, 0]),
        (2, 0, 5, 700.0, [1, -2, 150]),
        (0x1_0000, 0, 6, 0.0, [0, 0, 1800]),
    ]);
    let skeleton = Skeleton::parse(&c).unwrap();
    assert_eq!(skeleton.sequence_count(), 2);
    let ambient = skeleton.ambient_sounds();
    let got: Vec<_> = ambient
        .iter()
        .map(|s| (s.sequence, s.name, s.param.to_bits(), bits3(s.position)))
        .collect();
    assert_eq!(
        got,
        [
            (2, 5, 700.0_f32.to_bits(), bits3([1.0, -2.0, 150.0])),
            (0x1_0000, 6, 0, bits3([0.0, 0.0, 1800.0])),
        ]
    );
    assert_eq!(skeleton.placed_sounds(0, i32::MIN, i32::MAX)[0].name, 3);
    assert_eq!(skeleton.placed_sounds(1, i32::MIN, i32::MAX)[0].name, 4);
    let timed_only = chunk_with_sounds(&[(0, 100, 3, 0.0, [0, 0, 0])]);
    assert_eq!(
        Skeleton::parse(&timed_only).unwrap().ambient_sounds(),
        Vec::<super::PlacedSound>::new()
    );
}
