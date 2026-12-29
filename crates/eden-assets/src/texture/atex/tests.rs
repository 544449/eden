#![allow(
    clippy::arithmetic_side_effects,
    reason = "test fixtures build small buffers with literal sizes"
)]

use super::{
    ATEX_MAGIC, ATTX_MAGIC, AtexError, AtexImage, AtexMagic, DEFAULT_DIMENSION_CAP, MAX_LEVELS,
    MIN_INPUT_LEN, MIN_LEVEL_SIZE,
};
use crate::texture::format::{TextureDesc, TextureFormat, full_level_count};

/// Builds a container: magic, subformat, dimensions, then the given level
/// records as `(flags, payload)`.
fn build(
    magic: [u8; 4],
    subformat: [u8; 4],
    width: u16,
    height: u16,
    records: &[(u32, &[u8])],
) -> Vec<u8> {
    let mut buf = magic.to_vec();
    buf.extend_from_slice(&subformat);
    buf.extend_from_slice(&width.to_le_bytes());
    buf.extend_from_slice(&height.to_le_bytes());
    for (flags, payload) in records {
        let size = u32::try_from(payload.len() + 8).unwrap();
        buf.extend_from_slice(&size.to_le_bytes());
        buf.extend_from_slice(&flags.to_le_bytes());
        buf.extend_from_slice(payload);
    }
    buf
}

/// A full, well-formed chain for `width x height`, every level literal and
/// every level's payload the exact decoded size.
fn full_chain(format: TextureFormat, width: u16, height: u16) -> Vec<u8> {
    let levels = full_level_count(width, height);
    let desc = crate::texture::TextureDesc {
        width,
        height,
        format,
        levels,
    };
    let payloads: Vec<Vec<u8>> = (0..levels)
        .map(|l| vec![0xAB; usize::try_from(desc.level_bytes(l)).unwrap()])
        .collect();
    let records: Vec<(u32, &[u8])> = payloads.iter().map(|p| (0u32, p.as_slice())).collect();
    build(ATEX_MAGIC, format.fourcc(), width, height, &records)
}

#[test]
fn minimum_valid_input_is_twenty_bytes() {
    // 1x1 needs exactly one level; its payload is one byte, so the file is
    // 12 + 8 + 1 = 21. A 20-byte file is the client's floor but cannot
    // actually carry a record, so the smallest *valid* file is 21.
    let buf = build(ATEX_MAGIC, *b"DXT1", 1, 1, &[(0, &[0x00])]);
    assert_eq!(buf.len(), 21);
    let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();
    assert_eq!(img.levels().len(), 1);

    // One byte shorter than the client's own guard.
    let short = vec![0u8; MIN_INPUT_LEN - 1];
    assert!(matches!(
        AtexImage::parse(&short, DEFAULT_DIMENSION_CAP),
        Err(AtexError::TooShort { len }) if len == MIN_INPUT_LEN - 1
    ));
}

#[test]
fn both_magics_are_accepted_and_distinguished() {
    for (magic, expected) in [(ATEX_MAGIC, AtexMagic::Atex), (ATTX_MAGIC, AtexMagic::Attx)] {
        let buf = build(magic, *b"DXT1", 1, 1, &[(0, &[0x00])]);
        let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();
        assert_eq!(img.magic(), expected);
    }
}

#[test]
fn a_foreign_leading_word_is_refused() {
    let buf = build(*b"DDS ", *b"DXT1", 1, 1, &[(0, &[0x00])]);
    assert!(matches!(
        AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP),
        Err(AtexError::BadMagic { magic }) if magic == *b"DDS "
    ));
}

/// The ninth format is a corrupt file, not a forward-compatibility case.
/// `DXTB` is chosen because the reference decoder's `(word & 0xFFFFFF) ==
/// 'TXD'` shortcut accepts it and switches on `'B'`.
#[test]
fn a_ninth_subformat_is_refused_rather_than_carried_forward() {
    let buf = build(ATEX_MAGIC, *b"DXTB", 1, 1, &[(0, &[0x00])]);
    assert!(matches!(
        AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP),
        Err(AtexError::UnknownSubformat { subformat }) if subformat == *b"DXTB"
    ));
}

#[test]
fn zero_dimensions_are_refused_where_retail_accepts_them() {
    for (w, h) in [(0, 0), (0, 64), (64, 0)] {
        let buf = build(ATEX_MAGIC, *b"DXT1", w, h, &[(0, &[0x00])]);
        assert!(
            matches!(
                AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP),
                Err(AtexError::DegenerateDimensions { .. })
            ),
            "{w}x{h}"
        );
    }
}

#[test]
fn dimensions_past_the_cap_are_refused_before_any_buffer_exists() {
    let buf = build(ATEX_MAGIC, *b"DXT5", 16384, 16384, &[(0, &[0x00])]);
    assert!(matches!(
        AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP),
        Err(AtexError::DimensionsTooLarge { cap, .. }) if cap == DEFAULT_DIMENSION_CAP
    ));
    // The same file with the cap raised parses, so the refusal is the
    // cap's doing and not an unrelated defect in the fixture.
    assert!(AtexImage::parse(&buf, u16::MAX).is_ok());
}

#[test]
fn a_level_declaring_size_below_nine_is_refused() {
    let mut buf = build(ATEX_MAGIC, *b"DXT1", 4, 4, &[(0, &[0x00; 8])]);
    buf[12..16].copy_from_slice(&(MIN_LEVEL_SIZE - 1).to_le_bytes());
    assert!(matches!(
        AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP),
        Err(AtexError::LevelSizeTooSmall { level: 0, size: 8 })
    ));
}

#[test]
fn a_level_declaring_flags_above_the_mask_is_refused() {
    let buf = build(ATEX_MAGIC, *b"DXT1", 1, 1, &[(0x20, &[0x00])]);
    assert!(matches!(
        AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP),
        Err(AtexError::LevelFlagsOutOfRange {
            level: 0,
            flags: 0x20
        })
    ));
}

#[test]
fn a_level_declaring_more_bytes_than_the_file_holds_is_refused() {
    let mut buf = build(ATEX_MAGIC, *b"DXT1", 4, 4, &[(0, &[0x00; 8])]);
    buf[12..16].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    assert!(matches!(
        AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP),
        Err(AtexError::Cursor(_))
    ));
}

#[test]
fn a_chain_truncated_mid_prologue_is_refused() {
    let mut buf = full_chain(TextureFormat::Dxt1, 16, 16);
    buf.truncate(buf.len() - 3);
    assert!(matches!(
        AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP),
        Err(AtexError::Cursor(_))
    ));
}

/// Retail's second exit: a record chain that lands exactly on the end of
/// the buffer succeeds even though the dimensions imply more levels.
#[test]
fn a_short_chain_ending_exactly_at_the_buffer_end_is_accepted() {
    let payload = vec![0x00u8; 32768];
    let buf = build(ATEX_MAGIC, *b"DXT1", 256, 256, &[(0, &payload)]);
    let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();
    assert_eq!(full_level_count(256, 256), 9);
    assert_eq!(img.levels().len(), 1);
    assert_eq!(img.desc().levels, 1);
}

#[test]
fn a_full_chain_has_the_level_count_the_dimensions_imply() {
    for (w, h, expected) in [(512u16, 512u16, 10u8), (256, 256, 9), (640, 480, 10)] {
        let buf = full_chain(TextureFormat::Dxt1, w, h);
        let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();
        assert_eq!(img.levels().len(), usize::from(expected), "{w}x{h}");
    }
}

/// The parse's only allocation is the level index, and the format bounds
/// it at 16 entries no matter how long the input is. A file that tries to
/// carry more simply stops being walked.
#[test]
fn the_level_index_is_bounded_at_sixteen_however_long_the_input() {
    let payload = vec![0u8; 4];
    let records: Vec<(u32, &[u8])> = (0..64).map(|_| (0u32, payload.as_slice())).collect();
    let buf = build(ATEX_MAGIC, *b"DXT1", u16::MAX, u16::MAX, &records);
    let img = AtexImage::parse(&buf, u16::MAX).unwrap();
    assert_eq!(img.levels().len(), MAX_LEVELS);
    assert_eq!(full_level_count(u16::MAX, u16::MAX), 16);
}

/// A 21-byte file can name a 64 MiB decode. The expansion is not a
/// function of the input length at all — it is a function of the declared
/// dimensions, which is exactly why they are capped at parse.
#[test]
fn the_decoded_size_is_unbounded_by_the_input_size() {
    let buf = build(ATEX_MAGIC, *b"DXT5", 8192, 8192, &[(0, &[0x00])]);
    let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();
    assert_eq!(buf.len(), 21);
    assert_eq!(img.desc().level_bytes(0), 64 * 1024 * 1024);
    // Over three million to one, from a file smaller than this comment.
    let ratio = 3_000_000u64;
    assert!(img.desc().level_bytes(0) > ratio.saturating_mul(buf.len() as u64));
}

#[test]
fn a_literal_dxt1_level_decodes_planar() {
    // 8x4 texels is 2 blocks. DXT1 has only the trailing half, so the
    // stream is two planar passes: both blocks' first words, then both
    // blocks' second words.
    let mut payload = Vec::new();
    payload.extend_from_slice(&0x1111_1111u32.to_le_bytes()); // block 0, word 0
    payload.extend_from_slice(&0x2222_2222u32.to_le_bytes()); // block 1, word 0
    payload.extend_from_slice(&0x3333_3333u32.to_le_bytes()); // block 0, word 1
    payload.extend_from_slice(&0x4444_4444u32.to_le_bytes()); // block 1, word 1
    let buf = build(ATEX_MAGIC, *b"DXT1", 8, 4, &[(0, &payload)]);
    let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();

    let mut dst = vec![0u8; 16];
    img.decode_level_into(0, &mut dst).unwrap();
    let mut expected = Vec::new();
    expected.extend_from_slice(&0x1111_1111u32.to_le_bytes());
    expected.extend_from_slice(&0x3333_3333u32.to_le_bytes());
    expected.extend_from_slice(&0x2222_2222u32.to_le_bytes());
    expected.extend_from_slice(&0x4444_4444u32.to_le_bytes());
    assert_eq!(dst, expected);
}

#[test]
fn a_literal_dxt5_level_decodes_leading_interleaved_and_trailing_planar() {
    // 8x4 texels is 2 blocks of 16 bytes: an interleaved leading half,
    // then two planar passes over the trailing half.
    let words: [u32; 8] = [
        0xA000_0000, // block 0 leading word 0
        0xA000_0001, // block 0 leading word 1
        0xA000_0002, // block 1 leading word 0
        0xA000_0003, // block 1 leading word 1
        0xC000_0000, // pass 1: block 0 trailing word 0
        0xC000_0001, // pass 1: block 1 trailing word 0
        0xC000_0002, // pass 2: block 0 trailing word 1
        0xC000_0003, // pass 2: block 1 trailing word 1
    ];
    let mut payload = Vec::new();
    for w in words {
        payload.extend_from_slice(&w.to_le_bytes());
    }
    let buf = build(ATEX_MAGIC, *b"DXT5", 8, 4, &[(0, &payload)]);
    let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();

    let mut dst = vec![0u8; 32];
    img.decode_level_into(0, &mut dst).unwrap();
    let expect: [u32; 8] = [
        0xA000_0000,
        0xA000_0001,
        0xC000_0000,
        0xC000_0002, // block 0
        0xA000_0002,
        0xA000_0003,
        0xC000_0001,
        0xC000_0003, // block 1
    ];
    let mut expected = Vec::new();
    for w in expect {
        expected.extend_from_slice(&w.to_le_bytes());
    }
    assert_eq!(dst, expected);
}

/// Retail substitutes zero when the literal stream runs dry rather than
/// failing, and drops a trailing 1..3 bytes that cannot form a word.
#[test]
fn a_short_literal_stream_zero_fills_rather_than_failing() {
    // 2 blocks of DXT1 need 4 words; supply one word plus a 3-byte tail.
    let mut payload = 0x1111_1111u32.to_le_bytes().to_vec();
    payload.extend_from_slice(&[0xFF, 0xFF, 0xFF]);
    let buf = build(ATEX_MAGIC, *b"DXT1", 8, 4, &[(0, &payload)]);
    let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();

    let mut dst = vec![0xEE; 16];
    img.decode_level_into(0, &mut dst).unwrap();
    let mut expected = vec![0u8; 16];
    expected[0..4].copy_from_slice(&0x1111_1111u32.to_le_bytes());
    assert_eq!(dst, expected);
}

/// Fails if the terrain gate is widened — a `0x10` level that retail decodes
///     normally would then be refused. Every `flags` value here has bit `0x10`
///     clear, or a format or a dimension that closes retail's own gate, so
///     retail runs no terrain pass on any of them and a correct decode must
///     succeed.
#[test]
fn every_sub_code_outside_the_terrain_gate_decodes() {
    for flags in 0..=0x1Fu32 {
        // 4x4 DXT1: bit 0x10 needs DXT2/DXT3 at 256x256, so its gate is
        // closed here however `flags` is spelled.
        let buf = build(ATEX_MAGIC, *b"DXT1", 4, 4, &[(flags, &[0x00; 8])]);
        let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();
        let mut dst = vec![0u8; 8];
        assert!(
            img.decode_level_into(0, &mut dst).is_ok(),
            "flags {flags:#x}"
        );
    }
}

/// Fails if the terrain stage stops running on the levels retail runs it on — a
///     refusal, or a quiet decode as if the bit were absent, which would leave
///     every terrain-atlas block unmirrored. The border blocks are the tell:
///     they carry no payload word, so a decode that skips the stage leaves them
///     at whatever the literal fill ran out into. What the stage produces from
///     a given interior is `subcode`'s business and is tested there against the
///     mirror symmetry; this asserts only that it ran.
#[test]
fn a_live_terrain_stage_runs_rather_than_being_refused() {
    for subformat in [*b"DXT2", *b"DXT3"] {
        let format = TextureFormat::from_fourcc(subformat).unwrap();
        let level0 = usize::try_from(
            TextureDesc {
                width: 256,
                height: 256,
                format,
                levels: 1,
            }
            .level_bytes(0),
        )
        .unwrap();
        // Two literal words and nothing else. Rows 0 and 1 of the block
        // grid are entirely border, so the first block the literal fill
        // reaches is (row 2, column 2) — block 130 — and these two words
        // land in its alpha half. Every other block stays zero.
        let payload = [0x78, 0x56, 0x34, 0x12, 0xF0, 0xDE, 0xBC, 0x9A];
        let buf = build(ATEX_MAGIC, subformat, 256, 256, &[(0x10, &payload)]);
        let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();
        let mut dst = vec![0u8; level0];
        assert!(
            img.decode_level_into(0, &mut dst).is_ok(),
            "{subformat:02x?}"
        );

        // Block 65 is (row 1, column 1) and mirrors on both axes; block
        // 66 is (row 1, column 2) and mirrors on the row only. Both
        // source block 130, so both are non-zero if and only if the stage
        // ran. Nothing else can have written them — they take no payload
        // word, which is the whole point of the stage.
        for block in [65usize, 66] {
            let at = block * 16;
            assert_ne!(
                dst[at..at + 8],
                [0u8; 8],
                "{subformat:02x?} block {block} was not mirrored"
            );
        }
    }
}

#[test]
fn a_wrongly_sized_destination_is_refused() {
    let buf = full_chain(TextureFormat::Dxt5, 16, 16);
    let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();
    for len in [0usize, 1, 255, 257] {
        let mut dst = vec![0u8; len];
        assert!(matches!(
            img.decode_level_into(0, &mut dst),
            Err(AtexError::DestinationSize { expected: 256, .. })
        ));
    }
}

#[test]
fn decoding_past_the_chain_is_refused() {
    // 1x1 is the only size whose chain is a single level.
    let buf = full_chain(TextureFormat::Dxt1, 1, 1);
    let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();
    assert_eq!(img.levels().len(), 1);
    let mut dst = vec![0u8; 8];
    assert!(matches!(
        img.decode_level_into(1, &mut dst),
        Err(AtexError::NoSuchLevel {
            level: 1,
            levels: 1
        })
    ));
}

/// Every level of a full chain, for every format, decodes into a
/// destination sized from the descriptor. This is the round trip that
/// would catch a block-size or level-count disagreement between
/// `TextureDesc` and the walk.
#[test]
fn every_level_of_every_format_decodes_at_the_size_the_descriptor_states() {
    for format in TextureFormat::ALL {
        let buf = full_chain(format, 64, 32);
        let img = AtexImage::parse(&buf, DEFAULT_DIMENSION_CAP).unwrap();
        assert_eq!(img.format(), format, "{format:?}");
        let desc = img.desc();
        assert_eq!(desc.levels, full_level_count(64, 32), "{format:?}");
        for level in 0..desc.levels {
            let len = usize::try_from(desc.level_bytes(level)).unwrap();
            let mut dst = vec![0u8; len];
            img.decode_level_into(level, &mut dst)
                .unwrap_or_else(|e| panic!("{format:?} level {level}: {e}"));
        }
    }
}

/// Arbitrary bytes must never panic — the property the fuzz target
/// checks, pinned here as a deterministic regression so it runs in CI.
#[test]
fn arbitrary_prefixes_of_a_valid_file_never_panic() {
    let buf = full_chain(TextureFormat::Dxt5, 64, 64);
    for len in 0..buf.len() {
        let _ = AtexImage::parse(&buf[..len], DEFAULT_DIMENSION_CAP);
    }
    // And single-byte corruptions of the header region.
    for at in 0..24 {
        let mut corrupt = buf.clone();
        corrupt[at] ^= 0xFF;
        let _ = AtexImage::parse(&corrupt, DEFAULT_DIMENSION_CAP);
    }
}
