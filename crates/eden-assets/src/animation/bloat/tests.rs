#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "test scaffolding builds small fixtures from literals"
)]

use super::{
    AnimationTail, BloatError, EXPANDED_HEADER, EXPANDED_SEQUENCE_LEN, FLAG_BYTE_ANIMS,
    FLAG_CLOUD_SCALE_ANIMS, FLAG_COLOR_ANIMS, FLAG_COORD4F_ANIMS, FLAG_FILE_TRIGGERS,
    FLAG_FLOAT_ANIMS, FLAG_SEQ_DEFORMERS, FLAG_SOUNDS, FLAG_TEX_ANIMS, FLAG_VIS_TRACKS,
    HeaderStamps, SECTION_ORDER, TrackKind, bloat_animation, write_key_block,
};
use super::{BB9_HEADER_LEN, Cursor, Vec3Key};
use crate::animation::AnimationError;

/// One copy-leaf section: a record count, then records of
/// `{header_len bytes whose u32 at +4 is the key count, keys}`.
///
/// **The `+4` placement is load-bearing**: for the five 8-byte leaves it is
/// also the end of the header, for `VisTracks` it is not. `SENTINEL_TAIL` below
/// guards it.
fn track_section(kind: TrackKind, records: &[u32]) -> Vec<u8> {
    let layout = kind.layout();
    let mut out = (records.len() as u32).to_le_bytes().to_vec();
    for &key_count in records {
        let before = out.len();
        out.resize(before + layout.record_header_len, 0xAA);
        // The count goes at +4 of the record. Any header bytes past +8 --
        // only `VisTracks` has them -- keep a sentinel that is a wildly
        // implausible count, so a reader that takes the last word instead
        // fails loudly rather than plausibly.
        out[before + 4..before + 8].copy_from_slice(&key_count.to_le_bytes());
        if layout.record_header_len > 8 {
            out[before + 8..before + layout.record_header_len]
                .copy_from_slice(&SENTINEL_TAIL[..layout.record_header_len - 8]);
        }
        out.resize(
            out.len() + key_count as usize * layout.key_stride,
            kind_fill(kind),
        );
    }
    out
}

/// The bytes a 12-byte record header carries past the key count: a value
/// no chunk could hold, so misreading it as the count cannot look
/// plausible.
const SENTINEL_TAIL: [u8; 4] = [0xEF, 0xBE, 0xAD, 0xDE];

const fn kind_fill(kind: TrackKind) -> u8 {
    match kind {
        TrackKind::ColorAnims => 0xC0,
        TrackKind::FloatAnims => 0xF1,
        TrackKind::ByteAnims => 0xB2,
        TrackKind::Coord4fAnims => 0xC4,
        TrackKind::VisTracks => 0x71,
        TrackKind::CloudScaleAnims => 0xC5,
    }
}

/// A file-trigger section: `u32 n`, `n * u32`, `n * u8`, `n * u8`.
fn trigger_section(ids: &[u32], a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut out = (ids.len() as u32).to_le_bytes().to_vec();
    for id in ids {
        out.extend_from_slice(&id.to_le_bytes());
    }
    out.extend_from_slice(a);
    out.extend_from_slice(b);
    out
}

/// A tex-anim section with `records` records, each carrying two key
/// streams of the given lengths. Key times are encoded as single-byte
/// VLE values, which the delta-delta predictor makes a run of equal
/// second differences -- 0x00 repeated decodes to all-zero ticks.
fn tex_section(trailing: u32, streams: &[(usize, usize)]) -> Vec<u8> {
    let mut out = (streams.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(&trailing.to_le_bytes());
    for &(n0, n1) in streams {
        out.resize(out.len() + 20, 0x5A); // the emitted record
        out.extend_from_slice(&(n0 as u16).to_le_bytes());
        out.extend_from_slice(&(n1 as u16).to_le_bytes());
        for n in [n0, n1] {
            out.resize(out.len() + n, 0x00); // n one-byte VLE ticks, all zero
            for i in 0..n {
                for axis in 0..3u32 {
                    out.extend_from_slice(&((i as f32) + (axis as f32)).to_le_bytes());
                }
            }
        }
    }
    out
}

/// **The table is the specification, so the table is what a test pins.**
///
/// Fails if any of the six rows acquires a different stride, header length,
/// stamp offset or stamp width — the exact drift that six near-identical
/// hand-written parsers invite.
///
/// Fails on the "last word of the header" reading, which is correct for five
/// leaves and wrong for `VisTracks`. The fixture writes a `0xDEADBEEF` sentinel
/// at `+8`, so the wrong reading produces an implausible count rather than a
/// plausible one.
#[test]
fn the_key_count_is_at_offset_four_even_when_the_header_is_twelve_bytes() {
    let layout = TrackKind::VisTracks.layout();
    assert_eq!(layout.record_header_len, 12, "the premise of this test");

    let bytes = track_section(TrackKind::VisTracks, &[3, 1]);
    let tail = AnimationTail::parse(&bytes, layout.flag, 0).unwrap();
    assert_eq!(tail.consumed_bytes(), bytes.len());

    let section = tail.track(TrackKind::VisTracks).unwrap();
    assert_eq!(section.records.len(), 2);
    assert_eq!(section.records[0].key_count(), 3);
    assert_eq!(section.records[1].key_count(), 1);
    assert_eq!(section.records[0].keys.len(), 3 * layout.key_stride);
    assert_eq!(section.records[1].keys.len(), layout.key_stride);
    assert_eq!(tail.stamps().vis_tracks, 2);

    // The sentinel really is at the end of the header, so the wrong
    // reading really would differ. This keeps the test honest if the
    // fixture ever changes.
    let header = section.records[0].header;
    assert_eq!(header.len(), 12);
    assert_eq!(&header[8..12], &SENTINEL_TAIL);
    assert_ne!(
        u32::from_le_bytes(SENTINEL_TAIL),
        3,
        "the sentinel must differ from the real count or this proves nothing"
    );
}

#[test]
fn the_six_copy_leaf_rows_are_pinned() {
    let rows: Vec<_> = TrackKind::ALL
        .into_iter()
        .map(|k| {
            let s = k.layout();
            (
                s.flag,
                s.record_header_len,
                s.key_stride,
                s.stamp_offset,
                s.stamp_width,
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            (FLAG_COLOR_ANIMS, 8, 8, 0x50, 2),
            (FLAG_FLOAT_ANIMS, 8, 8, 0x55, 1),
            (FLAG_BYTE_ANIMS, 8, 5, 0x56, 1),
            (FLAG_COORD4F_ANIMS, 8, 20, 0x57, 1),
            (FLAG_VIS_TRACKS, 12, 4, 0x38, 4),
            (FLAG_CLOUD_SCALE_ANIMS, 8, 8, 0x54, 1),
        ]
    );
}

/// **The stride trap, as a test.** `ByteAnims` is 5 bytes per key and
/// `Coord4fAnims` is 20.
///
/// Fails if either is read with the other's stride — which would consume the
/// wrong number of bytes and, in a real chunk, desynchronise everything after
/// it.
#[test]
fn byte_anims_and_coord4f_anims_do_not_share_a_stride() {
    assert_eq!(TrackKind::ByteAnims.layout().key_stride, 5);
    assert_eq!(TrackKind::Coord4fAnims.layout().key_stride, 20);

    for kind in [TrackKind::ByteAnims, TrackKind::Coord4fAnims] {
        let bytes = track_section(kind, &[3]);
        let tail = AnimationTail::parse(&bytes, kind.layout().flag, 0).unwrap();
        assert_eq!(
            tail.consumed_bytes(),
            bytes.len(),
            "{kind:?} must fit exactly"
        );
        let section = tail.track(kind).unwrap();
        assert_eq!(section.records.len(), 1);
        assert_eq!(section.records[0].keys.len(), 3 * kind.layout().key_stride);
    }
}

/// Sections are read in `SECTION_ORDER`, not in flag order.
///
/// Fails on a parser that iterates the flags word numerically, which reads
/// `ColorAnims` (0x40) before `TexAnims` (0x20) — correct here by luck — but
/// also `FloatAnims` (0x800) after `VisTracks` (0x80), which is wrong and
/// desynchronises. This fixture sets three flags whose numeric order and read
/// order disagree.
#[test]
fn sections_are_read_in_client_order_not_flag_order() {
    let mut bytes = track_section(TrackKind::FloatAnims, &[2]);
    bytes.extend(track_section(TrackKind::VisTracks, &[1, 3]));
    bytes.extend(track_section(TrackKind::CloudScaleAnims, &[4]));
    let flags = FLAG_FLOAT_ANIMS | FLAG_VIS_TRACKS | FLAG_CLOUD_SCALE_ANIMS;

    let tail = AnimationTail::parse(&bytes, flags, 0).unwrap();
    assert_eq!(
        tail.consumed_bytes(),
        bytes.len(),
        "an exact fit is the whole proof that the order is right"
    );
    assert_eq!(
        tail.tracks().iter().map(|s| s.kind).collect::<Vec<_>>(),
        vec![
            TrackKind::FloatAnims,
            TrackKind::VisTracks,
            TrackKind::CloudScaleAnims
        ]
    );
    assert_eq!(tail.track(TrackKind::VisTracks).unwrap().records.len(), 2);

    // Numeric flag order would put VisTracks (0x0080) before FloatAnims
    // (0x0800). Assert the two orders really do differ, so this test
    // cannot silently stop discriminating.
    let mut numeric = [FLAG_FLOAT_ANIMS, FLAG_VIS_TRACKS, FLAG_CLOUD_SCALE_ANIMS];
    numeric.sort_unstable();
    let read_order: Vec<u32> = SECTION_ORDER
        .into_iter()
        .filter(|f| flags & f != 0)
        .collect();
    assert_ne!(numeric.to_vec(), read_order);
}

/// The leading record count is consumed and **not** part of the payload that
/// is copied out.
///
/// Fails on a parser that includes it, which would make every expanded section
/// four bytes too long.
#[test]
fn the_record_count_word_is_hoisted_not_copied() {
    let bytes = track_section(TrackKind::ColorAnims, &[1, 2]);
    let tail = AnimationTail::parse(&bytes, FLAG_COLOR_ANIMS, 0).unwrap();
    let section = tail.track(TrackKind::ColorAnims).unwrap();
    assert_eq!(section.payload.len(), bytes.len() - 4);
    assert_eq!(section.payload, &bytes[4..]);
    assert_eq!(section.records[0].key_count(), 1);
    assert_eq!(section.records[1].key_count(), 2);
}

/// The deformer and sound sections are read, in that order, before the
/// colour track.
///
/// Fails on a walk that reads the two in flag order (sounds `0x0200` before
/// deformers `0x4000`), on a deformer record sized without its `+0x0C` key
/// count, and on a narrow sound record not widened to 21 bytes.
#[test]
fn deformers_and_sounds_are_read_before_the_colour_track() {
    let mut bytes = Vec::new();
    // Deformers: n = 1, {0, hash, 1, k = 2, 7, 8}.
    for w in [1u32, 0, 0x8067_030D, 1, 2, 7, 8] {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    // Sounds: narrow (bit 0x1_0000 clear), one 20-byte record, one extra.
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&1u32.to_le_bytes());
    let narrow: Vec<u8> = (1..=20).collect();
    bytes.extend_from_slice(&narrow);
    bytes.extend_from_slice(&[0xEE; 12]);
    bytes.extend(track_section(TrackKind::ColorAnims, &[1]));

    let flags = FLAG_SEQ_DEFORMERS | FLAG_SOUNDS | FLAG_COLOR_ANIMS;
    let tail = AnimationTail::parse(&bytes, flags, 0).unwrap();
    assert_eq!(tail.consumed_bytes(), bytes.len());
    let deformers = tail.deformers().unwrap();
    assert_eq!(deformers.count, 1);
    assert_eq!(deformers.records.len(), 24, "16-byte head + 2 keys");
    let sounds = tail.sounds().unwrap();
    assert_eq!(sounds.record_count(), 1);
    assert_eq!(sounds.extra_count(), 1);
    let wide: &[u8] = &sounds.records;
    assert_eq!(wide.len(), 21);
    assert_eq!(&wide[..8], &narrow[..8]);
    assert_eq!(&wide[8..10], &[9, 0], "byte +8 widened to a u16");
    assert_eq!(&wide[10..], &narrow[9..]);
    assert_eq!(tail.track(TrackKind::ColorAnims).unwrap().records.len(), 1);
}

/// A deformer section of zero records is refused.
#[test]
fn an_empty_deformer_section_is_refused() {
    let bytes = 0u32.to_le_bytes();
    let err = AnimationTail::parse(&bytes, FLAG_SEQ_DEFORMERS, 0).unwrap_err();
    assert_eq!(
        err,
        BloatError::EmptySection {
            flag: FLAG_SEQ_DEFORMERS
        }
    );
}

/// No flags set is a valid, empty tail that consumes nothing.
#[test]
fn no_tail_flags_is_an_empty_tail() {
    let bytes = [0xFFu8; 16];
    let tail = AnimationTail::parse(&bytes, 0x0014, 7).unwrap();
    assert_eq!(tail.tracks(), []);
    assert!(tail.tex_anims().is_none());
    assert!(tail.file_triggers().is_none());
    assert_eq!(
        tail.consumed_bytes(),
        7,
        "the walk starts and stops at `start`"
    );
    assert_eq!(tail.stamps(), HeaderStamps::default());
}

/// Texture animations: 24 bytes in, 20 kept, two decoded key streams.
///
/// Fails on a 20-byte source record (which would swallow the two key counts),
/// on a stream pairing that mismatches ticks to values, and on forgetting the
/// second stream.
#[test]
fn tex_anims_narrows_twenty_four_to_twenty_and_decodes_two_streams() {
    let bytes = tex_section(0, &[(2, 1), (0, 0)]);
    let tail = AnimationTail::parse(&bytes, FLAG_TEX_ANIMS, 0).unwrap();
    assert_eq!(tail.consumed_bytes(), bytes.len());

    let section = tail.tex_anims().unwrap();
    assert_eq!(section.trailing_word, 0);
    assert_eq!(section.records.len(), 2);

    let first = &section.records[0];
    assert_eq!(first.header.len(), 20, "the emitted record is 20 of 24");
    assert!(
        first.header.iter().all(|&b| b == 0x5A),
        "the two u16 key counts must not be inside the emitted record"
    );
    assert_eq!(first.first.len(), 2);
    assert_eq!(first.second.len(), 1);
    // Compared as bit patterns: these are a byte round-trip, not a
    // computation, so exact equality is the right assertion and
    // `to_bits` is how it is spelled without tripping `float_cmp`.
    assert_eq!(
        first.first[0].value.map(f32::to_bits),
        [0.0f32, 1.0, 2.0].map(f32::to_bits)
    );
    assert_eq!(
        first.first[1].value.map(f32::to_bits),
        [1.0f32, 2.0, 3.0].map(f32::to_bits)
    );

    let empty = &section.records[1];
    assert!(empty.first.is_empty() && empty.second.is_empty());
}

/// File triggers: `4 + 6n` bytes in, three parallel arrays out.
///
/// Fails on an array-of-structures reading, which would interleave the `u32`
/// and the two byte arrays.
#[test]
fn file_triggers_is_three_parallel_arrays() {
    let bytes = trigger_section(&[7, 8, 9], &[1, 2, 3], &[4, 5, 6]);
    assert_eq!(bytes.len(), 4 + 6 * 3);
    let tail = AnimationTail::parse(&bytes, FLAG_FILE_TRIGGERS, 0).unwrap();
    assert_eq!(tail.consumed_bytes(), bytes.len());

    let section = tail.file_triggers().unwrap();
    assert_eq!(section.len(), 3);
    assert!(!section.is_empty());
    assert_eq!(section.ids().collect::<Vec<_>>(), vec![7, 8, 9]);
    assert_eq!(section.first_bytes, &[1, 2, 3]);
    assert_eq!(section.second_bytes, &[4, 5, 6]);
}

/// The nine stamps land at the nine offsets, at the nine widths.
///
/// Fails on a swapped pair — `FloatAnims` at `+0x54` and `CloudScaleAnims` at
/// `+0x55` are adjacent single bytes and are exactly the pair a slip would
/// exchange.
#[test]
fn the_nine_header_stamps_land_where_the_client_puts_them() {
    let mut bytes = track_section(TrackKind::ColorAnims, &[1, 1, 1]);
    bytes.extend(tex_section(0, &[(0, 0), (0, 0)]));
    bytes.extend(track_section(TrackKind::FloatAnims, &[0]));
    bytes.extend(track_section(TrackKind::Coord4fAnims, &[0, 0, 0, 0]));
    bytes.extend(track_section(TrackKind::VisTracks, &[0; 5]));
    bytes.extend(track_section(TrackKind::CloudScaleAnims, &[0; 6]));
    let flags = FLAG_COLOR_ANIMS
        | FLAG_TEX_ANIMS
        | FLAG_FLOAT_ANIMS
        | FLAG_COORD4F_ANIMS
        | FLAG_VIS_TRACKS
        | FLAG_CLOUD_SCALE_ANIMS;

    let tail = AnimationTail::parse(&bytes, flags, 0).unwrap();
    assert_eq!(tail.consumed_bytes(), bytes.len());
    let stamps = tail.stamps();

    let mut header = [0u8; 0x58];
    stamps.write_into(&mut header);
    assert_eq!(header[0x38..0x3C], 5u32.to_le_bytes(), "VisTracks @ +0x38");
    assert_eq!(header[0x3E..0x40], 0u16.to_le_bytes(), "no triggers");
    assert_eq!(header[0x48..0x4C], 2u32.to_le_bytes(), "TexAnims @ +0x48");
    assert_eq!(header[0x4C..0x50], 0u32.to_le_bytes(), "trailing word");
    assert_eq!(header[0x50..0x52], 3u16.to_le_bytes(), "ColorAnims @ +0x50");
    assert_eq!(header[0x54], 6, "CloudScaleAnims @ +0x54");
    assert_eq!(header[0x55], 1, "FloatAnims @ +0x55");
    assert_eq!(header[0x56], 0, "ByteAnims absent");
    assert_eq!(header[0x57], 4, "the four-float track count at 0x57");

    // Nothing outside the nine fields was touched.
    for (at, byte) in header.iter().enumerate() {
        let stamped = matches!(at, 0x38..=0x3B | 0x3E | 0x3F | 0x48..=0x57);
        assert!(
            stamped || *byte == 0,
            "byte {at:#x} written outside a stamp"
        );
    }
}

/// A narrow stamp **truncates**, because the field is one byte wide.
///
/// Fails on an implementation that saturates or widens instead — which would
/// go wrong on any section of 256+ records.
#[test]
fn a_one_byte_stamp_truncates_like_the_clients() {
    let counts = vec![0u32; 257];
    let bytes = track_section(TrackKind::FloatAnims, &counts);
    let tail = AnimationTail::parse(&bytes, FLAG_FLOAT_ANIMS, 0).unwrap();
    assert_eq!(
        tail.track(TrackKind::FloatAnims).unwrap().records.len(),
        257
    );
    assert_eq!(tail.stamps().float_anims, 1, "257 & 0xFF");
}

/// Every truncation of a valid tail is refused, and none panics.
#[test]
fn every_truncation_is_refused() {
    let mut bytes = track_section(TrackKind::ColorAnims, &[2]);
    bytes.extend(tex_section(0, &[(1, 1)]));
    bytes.extend(trigger_section(&[1], &[2], &[3]));
    let flags = FLAG_COLOR_ANIMS | FLAG_TEX_ANIMS | FLAG_FILE_TRIGGERS;
    assert!(AnimationTail::parse(&bytes, flags, 0).is_ok());

    for cut in 0..bytes.len() {
        let err = AnimationTail::parse(&bytes[..cut], flags, 0).unwrap_err();
        assert!(
            matches!(err, BloatError::Animation(_)),
            "prefix of {cut} bytes gave {err:?}"
        );
    }
}

/// A hostile record count reserves nothing.
///
/// Fails on `Vec::with_capacity(count)` taken from the wire.
#[test]
fn an_implausible_record_count_is_refused_before_allocating() {
    for kind in TrackKind::ALL {
        for declared in [1000u32, u32::MAX] {
            let mut bytes = declared.to_le_bytes().to_vec();
            bytes.resize(4 + 16, 0);
            let err = AnimationTail::parse(&bytes, kind.layout().flag, 0).unwrap_err();
            assert!(
                matches!(err, BloatError::Animation(AnimationError::Cursor(_))),
                "{kind:?} declared {declared} gave {err:?}"
            );
        }
    }
}

/// A hostile key count inside a record likewise reserves nothing.
#[test]
fn an_implausible_key_count_is_refused_before_allocating() {
    let mut bytes = 1u32.to_le_bytes().to_vec(); // one record
    bytes.extend_from_slice(&0u32.to_le_bytes()); // header word
    bytes.extend_from_slice(&u32::MAX.to_le_bytes()); // key count
    let err = AnimationTail::parse(&bytes, FLAG_COLOR_ANIMS, 0).unwrap_err();
    assert!(matches!(
        err,
        BloatError::Animation(AnimationError::Cursor(_))
    ));
}

/// `parse` never panics, on any byte string and any set of sections; the bits
/// that select none are tried alone and with all the others.
#[test]
fn parse_never_panics() {
    let known = SECTION_ORDER.iter().fold(0, |all, flag| all | flag);
    let subsets = (0u32..1 << SECTION_ORDER.len()).map(|pick| {
        SECTION_ORDER
            .iter()
            .enumerate()
            .filter(|(i, _)| pick & (1 << i) != 0)
            .fold(0, |flags, (_, flag)| flags | flag)
    });
    for flags in subsets.chain([0xFFFF & !known, 0xFFFF]) {
        for len in [0usize, 1, 4, 7, 16, 33] {
            let bytes = vec![0xEFu8; len];
            let _ = AnimationTail::parse(&bytes, flags, 0);
            let _ = AnimationTail::parse(&bytes, flags, len);
            let _ = AnimationTail::parse(&bytes, flags, len + 9);
        }
    }
}

/// `from_flag` is the inverse of `layout().flag`, and names nothing else.
#[test]
fn from_flag_round_trips_and_rejects_the_rest() {
    for kind in TrackKind::ALL {
        assert_eq!(TrackKind::from_flag(kind.layout().flag), Some(kind));
    }
    for flag in [
        FLAG_SEQ_DEFORMERS,
        FLAG_SOUNDS,
        FLAG_TEX_ANIMS,
        FLAG_FILE_TRIGGERS,
        0x0002,
        0x0004,
        0x0008,
        0x0010,
        0x0100,
    ] {
        assert_eq!(TrackKind::from_flag(flag), None, "{flag:#06x}");
    }
}

// -- the 3001 -> 4001 writer --------------------------------------------

/// A minimal `0x0BB9`: 44-byte header, no flag-selected section, a
/// bounding-cylinder table and a segment table.
fn bb9_source(flags: u32, cylinders: usize, segments: usize) -> Vec<u8> {
    let mut b = vec![0u8; 0x2C];
    b[0x00..0x04].copy_from_slice(&38u32.to_le_bytes()); // version
    b[0x04..0x08].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes()); // file id
    b[0x08..0x0C].copy_from_slice(&flags.to_le_bytes());
    b[0x14..0x18].copy_from_slice(&(cylinders as u32).to_le_bytes());
    b[0x18..0x1C].copy_from_slice(&(segments as u32).to_le_bytes());
    for i in 0..cylinders {
        b.extend(std::iter::repeat_n(0xC0 | (i as u8 & 0xF), 0x10));
    }
    for i in 0..segments {
        let mut rec = vec![0u8; 0x16];
        rec[0x00..0x04].copy_from_slice(&(0x1000 + i as u32).to_le_bytes());
        rec[0x04..0x08].copy_from_slice(&(i as u32 * 100).to_le_bytes());
        rec[0x08..0x0C].copy_from_slice(&(i as u32 * 100 + 50).to_le_bytes());
        rec[0x0C] = 1;
        rec[0x0D] = 2;
        rec[0x0E..0x12].copy_from_slice(&0.5f32.to_le_bytes());
        rec[0x12..0x16].copy_from_slice(&7u32.to_le_bytes());
        b.extend(rec);
    }
    b
}

/// **The header must describe the bytes that follow it.**
///
/// Fails on a writer that copies retail's stamped header — which would claim
/// tail tables that were never written, and send `Skeleton::parse` walking off
/// the end into whatever follows. That is the single most dangerous thing this
/// writer could do, because the chunk would still parse.
#[test]
fn the_written_header_declares_no_tail_table() {
    let src = bb9_source(0, 2, 3);
    let out = bloat_animation(&src).unwrap();

    assert_eq!(&out[..BB9_HEADER_LEN], &src[..BB9_HEADER_LEN], "44 copied");
    assert!(out.len() > EXPANDED_HEADER);

    // Every tail counter the ten flag-gated sections would fill.
    for at in [
        0x38usize, 0x3C, 0x3E, 0x40, 0x44, 0x48, 0x50, 0x52, 0x54, 0x55, 0x56, 0x57,
    ] {
        assert_eq!(out[at], 0, "tail counter at {at:#04x} must be zero");
    }
    // And the three fields that DO describe what follows.
    assert_eq!(
        u32::from_le_bytes(out[0x2C..0x30].try_into().unwrap()),
        0,
        "no bones"
    );
    assert_eq!(
        u32::from_le_bytes(out[0x34..0x38].try_into().unwrap()),
        0,
        "no action points"
    );
    // The two counts that come from the copied half.
    assert_eq!(
        u32::from_le_bytes(out[0x14..0x18].try_into().unwrap()),
        2,
        "lod bands"
    );
    assert_eq!(
        u32::from_le_bytes(out[0x18..0x1C].try_into().unwrap()),
        3,
        "sequences"
    );
}

/// **The expanded sequence record TRANSPOSES the last two source fields**,
/// and this test is written so that reading them in source order fails.
///
/// Fails on a writer that emits `param` then `loop_start_offset` — source order
/// — putting an `f32` bit pattern where the consumer reads an intro length.
/// **The fixture gives the two fields values that differ and that are
/// individually recognisable**, because a record where they happen to coincide
/// passes under either order and proves nothing.
#[test]
fn a_sequence_record_transposes_its_last_two_fields() {
    use crate::animation::fa1::{FA1_SEGMENT_LEN, Fa1Segment};

    // 0.5f32 is 0x3F000000 = 1,056,964,608 as a u32, and the loop offset
    // is 7 -- neither could be mistaken for the other under any ordering.
    let src = bb9_source(0, 0, 2);
    let out = bloat_animation(&src).unwrap();

    let table = &out[EXPANDED_HEADER..];
    assert_eq!(table.len(), 2 * EXPANDED_SEQUENCE_LEN);
    assert_eq!(EXPANDED_SEQUENCE_LEN, FA1_SEGMENT_LEN);

    let mut cur = Cursor::new(table);
    for i in 0..2u32 {
        let rec = Fa1Segment::read(&mut cur).expect("a full record");
        assert_eq!(rec.segment_type, 0, "record {i}: this model's own tracks");
        assert_eq!(rec.hash, 0x1000 + i);
        assert_eq!(rec.start_tick, i * 100);
        assert_eq!(rec.end_tick, i * 100 + 50);
        assert_eq!(rec.phase_start, 1);
        assert_eq!(rec.phase_end, 2);
        // The two that were swapped. Asserted by VALUE, not by position,
        // so the test names the defect rather than the byte layout.
        assert_eq!(
            rec.loop_start_offset, 7,
            "record {i}: dest +0x0F must be the source's +0x12"
        );
        assert_eq!(
            rec.param.to_bits(),
            0.5f32.to_bits(),
            "record {i}: dest +0x13 must be the source's +0x0E"
        );
        // The failure source order causes downstream: an f32 bit pattern read
        // as a tick count. Pin it so a regression is recognisable.
        assert_ne!(
            rec.loop_start_offset,
            0.5f32.to_bits(),
            "record {i}: the param's bit pattern must not be the intro length"
        );
    }
    assert!(cur.is_empty(), "the table is exactly two records");
}

/// A key block is exactly the length `fa1::key_block_len` predicts, and
/// `fa1::read_key_block` reads back what was written.
///
/// Fails on a channel written in the wrong order (times and values are separate
/// runs, not interleaved), on a missing count word, and on writing a `u32`
/// count where the format has a `u16`.
#[test]
fn a_key_block_round_trips_through_the_fa1_reader() {
    use crate::animation::fa1::{key_block_len, read_key_block};

    let keys = super::super::BoneKeys {
        translation: vec![
            Vec3Key {
                tick: 0,
                value: [1.0, 2.0, 3.0],
            },
            Vec3Key {
                tick: 10,
                value: [4.0, 5.0, 6.0],
            },
        ],
        rotation: vec![super::super::QuatKey {
            tick: 5,
            rotation: [0.0, 0.0, 0.0, 1.0],
        }],
        scale: vec![Vec3Key {
            tick: 7,
            value: [1.0, 1.0, 1.0],
        }],
    };

    let mut buf = Vec::new();
    write_key_block(&mut buf, &keys);
    assert_eq!(buf.len(), key_block_len(2, 1, 1).unwrap());

    let mut cur = Cursor::new(&buf);
    let back = read_key_block(&mut cur, 0).unwrap();
    assert!(cur.is_empty(), "the reader must consume exactly the block");
    assert_eq!(back.translation.len(), 2);
    assert_eq!(back.rotation.len(), 1);
    assert_eq!(back.scale.len(), 1);
    assert_eq!(back.translation[1].tick, 10);
    assert_eq!(
        back.translation[1].value.map(f32::to_bits),
        [4.0f32, 5.0, 6.0].map(f32::to_bits)
    );
    assert_eq!(back.rotation[0].tick, 5);
}

/// **The visibility tracks and the events are written, in order, and
/// stamped** — `270415`'s shape (flags `0x0198`).
///
/// Fails on a writer that drops both: the model's default state then hid
/// nothing and `270415` drew 6 parts instead of 4. Fails too on events and vis
/// swapped, which the skeleton parse would read as garbage.
#[test]
fn vis_tracks_then_events_then_sequences_are_written_and_stamped() {
    let flags = 0x0100 | FLAG_VIS_TRACKS;
    let mut src = bb9_source(flags, 0, 0);
    src[0x18..0x1C].copy_from_slice(&1u32.to_le_bytes()); // one segment
    // Phase block: 2 events, times then tags.
    for w in [2u32, 1000, 2000] {
        src.extend_from_slice(&w.to_le_bytes());
    }
    src.extend_from_slice(&[6, 2]);
    // One segment naming events [0, 2).
    let mut seg = vec![0u8; 0x16];
    seg[0..4].copy_from_slice(&0x33E4_8D3Cu32.to_le_bytes());
    seg[0x0D] = 2;
    src.extend(seg);
    let vis = track_section(TrackKind::VisTracks, &[2]);
    src.extend_from_slice(&vis);

    let out = bloat_animation(&src).unwrap();
    let (_, partial) =
        crate::animation::merge::read_partial(&out).expect("the written chunk walks to its end");
    assert_eq!(out[0x38], 1, "one vis track stamped");
    assert_eq!(u16::from_le_bytes([out[0x3C], out[0x3D]]), 2, "events");
    let vis_payload = &vis[4..];
    let at = EXPANDED_HEADER;
    assert_eq!(&out[at..at + vis_payload.len()], vis_payload, "vis first");
    let at = at + vis_payload.len();
    assert_eq!(&out[at..at + 10], &[0xE8, 3, 0, 0, 0xD0, 7, 0, 0, 6, 2]);
    assert_eq!(partial.event_count, 2);
    assert_eq!(partial.sequences.len(), EXPANDED_SEQUENCE_LEN);
    assert_eq!(out.len(), at + 10 + EXPANDED_SEQUENCE_LEN, "sequences last");
}

/// A chunk too short to hold a header is refused, not panicked on.
#[test]
fn every_truncation_of_a_source_chunk_is_refused() {
    let src = bb9_source(0, 1, 1);
    assert!(bloat_animation(&src).is_ok());
    for cut in 0..src.len() {
        let err = bloat_animation(&src[..cut]);
        assert!(err.is_err(), "prefix of {cut} bytes must not write a chunk");
    }
}

/// `SECTION_ORDER` holds each of the ten flags exactly once, and the six
/// copy leaves plus the two decoded sections plus the two unread ones
/// account for all of them.
#[test]
fn section_order_is_a_partition_of_the_ten_flags() {
    let mut seen = 0u32;
    for flag in SECTION_ORDER {
        assert_eq!(flag.count_ones(), 1, "{flag:#06x} is not a single bit");
        assert_eq!(seen & flag, 0, "{flag:#06x} appears twice");
        seen |= flag;
    }
    assert_eq!(seen.count_ones(), 10);
    assert_eq!(
        seen,
        crate::animation::bb9::BB9_FLAGS_UNPARSED_TAIL,
        "this module must cover exactly the bits bb9.rs declares unparsed"
    );

    let covered = TrackKind::ALL
        .into_iter()
        .fold(0, |acc, k| acc | k.layout().flag)
        | FLAG_TEX_ANIMS
        | FLAG_FILE_TRIGGERS
        | FLAG_SEQ_DEFORMERS
        | FLAG_SOUNDS;
    assert_eq!(covered, seen);
}
