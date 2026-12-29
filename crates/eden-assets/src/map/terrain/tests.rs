#![allow(
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "test arithmetic over small, known grid sizes"
)]

use eden_core::CursorErrorKind;

use super::{
    BLOCK_CELLS, BLOCK_MIN_LEN, BLOCK_SHADOW_LEN, BLOCK_VARIATION_LEN, EXTRA_RECORD_LEN, GridDim,
    HEADER_LEN, MAX_GRID_CELLS, MIN_PAYLOAD_LEN, PARAMS_RECORD_LEN, SUBRECORD_HEADER_LEN,
    TERRAIN_MAGIC, TERRAIN_VERSION, TerrainChunk, TerrainError, TileFlags,
};

/// Bit-exact float comparison. Heights are stored as `f32` and used
/// directly, with no scale or bias, so a decode is either the authored value
/// or a bug — a tolerance would hide a byte-order or offset error that moved
/// a value only slightly.
#[track_caller]
fn eq_bits(actual: f32, expected: f32, what: &str) {
    assert_eq!(
        actual.to_bits(),
        expected.to_bits(),
        "{what}: {actual} != {expected}"
    );
}

/// One sub-record in the stage-2 framing: `u8 tag`, `u32 size`, body.
fn record(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&u32::try_from(body.len()).unwrap().to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// A per-tile-type table body: the `u8` count, then the entries.
fn table(entries: &[u8]) -> Vec<u8> {
    let mut out = vec![u8::try_from(entries.len()).unwrap()];
    out.extend_from_slice(entries);
    out
}

/// The `(x, y)` a tiled element index refers to — the inverse of
/// `TerrainChunk::cell_index`, written independently here so a test
/// cannot pass by sharing the parser's arithmetic.
fn tiled_xy(index: usize, dim_x: u32) -> (u32, u32) {
    let blocks_x = usize::try_from(dim_x).unwrap() / 32;
    let (block, within) = (index / BLOCK_CELLS, index % BLOCK_CELLS);
    let (bx, by) = (block % blocks_x, block / blocks_x);
    let x = bx * 32 + within % 32;
    let y = by * 32 + within / 32;
    (u32::try_from(x).unwrap(), u32::try_from(y).unwrap())
}

/// A payload builder. Every field starts valid for a `dim_x * dim_y` map
/// so a test can corrupt exactly one thing.
struct MapBuilder {
    magic: u32,
    version: u32,
    dim_x: u32,
    dim_y: u32,
    scale: f32,
    slope: f32,
    u16_10: u16,
    f32_12: f32,
    f32_16: f32,
    params_len: usize,
    heights: Vec<u8>,
    tile_types: Vec<u8>,
    priorities: Vec<u8>,
    flags: Vec<u8>,
    variation: Vec<u8>,
    intensity: Vec<u8>,
    blocks: Vec<u8>,
    extra: Option<Vec<u8>>,
}

impl MapBuilder {
    fn new(dim_x: u32, dim_y: u32) -> Self {
        let cells = usize::try_from(dim_x).unwrap() * usize::try_from(dim_y).unwrap();
        let block_count =
            (usize::try_from(dim_x).unwrap() / 32) * (usize::try_from(dim_y).unwrap() / 32);
        let mut blocks = Vec::new();
        for _ in 0..block_count {
            blocks.extend_from_slice(&0u32.to_le_bytes());
            blocks.extend_from_slice(&[0u8; BLOCK_SHADOW_LEN]);
        }
        Self {
            magic: TERRAIN_MAGIC,
            version: TERRAIN_VERSION,
            dim_x,
            dim_y,
            scale: 24576.0,
            slope: 1.0,
            u16_10: 0,
            f32_12: 1.0,
            f32_16: 1.0,
            params_len: PARAMS_RECORD_LEN,
            heights: vec![0u8; cells * 4],
            tile_types: vec![0u8; cells],
            priorities: vec![0],
            flags: vec![0x01],
            variation: vec![0u8; cells / 4],
            intensity: vec![0u8; cells],
            blocks,
            extra: None,
        }
    }

    fn params(&self) -> Vec<u8> {
        let mut p = Vec::new();
        p.extend_from_slice(&self.dim_x.to_le_bytes());
        p.extend_from_slice(&self.dim_y.to_le_bytes());
        p.extend_from_slice(&self.scale.to_le_bytes());
        p.extend_from_slice(&self.slope.to_le_bytes());
        p.extend_from_slice(&self.u16_10.to_le_bytes());
        p.extend_from_slice(&self.f32_12.to_le_bytes());
        p.extend_from_slice(&self.f32_16.to_le_bytes());
        assert_eq!(p.len(), PARAMS_RECORD_LEN);
        p.resize(self.params_len, 0);
        p
    }

    fn build(&self) -> Vec<u8> {
        let mut buf = self.magic.to_le_bytes().to_vec();
        buf.extend_from_slice(&self.version.to_le_bytes());
        buf.extend(record(0, &self.params()));
        buf.extend(record(1, &self.heights));
        buf.extend(record(2, &self.tile_types));
        buf.extend(record(4, &table(&self.priorities)));
        buf.extend(record(5, &table(&self.flags)));
        buf.extend(record(3, &self.variation));
        buf.extend(record(9, &self.intensity));
        buf.extend(record(7, &self.blocks));
        if let Some(extra) = &self.extra {
            buf.extend(record(3, extra));
        }
        buf.extend(record(0xFF, &[]));
        buf
    }
}

/// The smallest payload the format admits: 32x32, no tile types.
fn minimal() -> Vec<u8> {
    let mut b = MapBuilder::new(32, 32);
    b.priorities.clear();
    b.flags.clear();
    b.build()
}

#[test]
fn minimum_valid_input_is_exactly_the_documented_length() {
    let buf = minimal();
    assert_eq!(
        buf.len(),
        MIN_PAYLOAD_LEN,
        "MIN_PAYLOAD_LEN must equal the smallest payload the format admits"
    );
    // Pinned as a literal too, so a framing regression cannot quietly
    // move the floor and the constant together.
    assert_eq!(MIN_PAYLOAD_LEN, 6613);
    let t = TerrainChunk::parse(&buf).unwrap();
    assert_eq!(t.dim_x.get(), 32);
    assert_eq!(t.dim_y.get(), 32);
    assert_eq!(t.tile_type_count(), 0);
    assert_eq!(t.block_count(), 1);
    assert_eq!(t.blocks.len(), 1);
    assert!(t.extra.is_none());
    assert_eq!(
        t.consumed_bytes,
        buf.len(),
        "the walk consumes the payload exactly"
    );
}

/// The header alone is structurally well-formed and must still be
/// rejected: without tag 0 there are no dimensions, so no other record can
/// be sized.
#[test]
fn magic_and_version_alone_are_rejected() {
    let mut buf = TERRAIN_MAGIC.to_le_bytes().to_vec();
    buf.extend_from_slice(&TERRAIN_VERSION.to_le_bytes());
    assert_eq!(buf.len(), HEADER_LEN);
    assert!(matches!(
        TerrainChunk::parse(&buf).unwrap_err(),
        TerrainError::Cursor(_)
    ));
}

/// Every tag-0 field from its own bytes, including the two **unaligned**
/// `f32`s at `+0x12` and `+0x16` that a struct overlay would misread.
#[test]
fn parameter_record_decodes_each_field_from_its_own_byte() {
    let mut b = MapBuilder::new(64, 32);
    b.scale = 55296.0;
    b.slope = 1.546_059_4;
    b.u16_10 = 0x2811;
    // Both of these are exactly k/255 in real files; 51/255 = 0.2 is not
    // representable, so an exact comparison also pins the byte order.
    b.f32_12 = 51.0 / 255.0;
    b.f32_16 = 200.0 / 255.0;
    let buf = b.build();
    let t = TerrainChunk::parse(&buf).unwrap();
    assert_eq!(t.dim_x.get(), 64);
    assert_eq!(t.dim_y.get(), 32);
    eq_bits(t.unknown_f32_08, 55296.0, "unknown_f32_08");
    eq_bits(t.max_slope_angle, 1.546_059_4, "max_slope_angle");
    assert_eq!(t.unknown_u16_10, 0x2811);
    eq_bits(t.unknown_f32_12, 51.0 / 255.0, "unknown_f32_12");
    eq_bits(t.unknown_f32_16, 200.0 / 255.0, "unknown_f32_16");
    // The last two are floored at 0.01 at use. This is the authored value,
    // unclamped.
    assert!(t.unknown_f32_12 < 1.0);
}

/// The heightmap is 32x32 block-tiled, not row-major. A row-major reader
/// has exactly the right byte count and a scrambled surface, so this test
/// also asserts the two orders actually differ — otherwise it would pass
/// against a parser that never resolved the tiling at all.
#[test]
fn heightmap_is_block_tiled_not_row_major() {
    let mut b = MapBuilder::new(64, 96);
    let cells = 64 * 96;
    for index in 0..cells {
        let (x, y) = tiled_xy(index, 64);
        let value = f32::from(u16::try_from(x * 1000 + y).unwrap());
        let at = index * 4;
        b.heights[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let buf = b.build();
    let t = TerrainChunk::parse(&buf).unwrap();
    for y in 0..96u32 {
        for x in 0..64u32 {
            eq_bits(
                t.height(x, y).unwrap(),
                f32::from(u16::try_from(x * 1000 + y).unwrap()),
                "height",
            );
        }
    }
    // The first cell of the second block column is at row-major index 32
    // and tiled index 1024 -- different values, so the tiling is load
    // bearing here and a naive reader would fail.
    let row_major_at_32 = f32::from_le_bytes(b.heights[32 * 4..32 * 4 + 4].try_into().unwrap());
    assert_ne!(
        row_major_at_32.to_bits(),
        t.height(32, 0).unwrap().to_bits(),
        "a row-major read must NOT agree with the tiled read"
    );
    assert!(t.height(64, 0).is_none(), "outside the grid");
    assert!(t.height(0, 96).is_none(), "outside the grid");
}

/// Tags 2 and 9 are tiled like the heightmap.
#[test]
fn tile_type_and_intensity_share_the_heightmap_tiling() {
    let mut b = MapBuilder::new(64, 64);
    for index in 0..64 * 64usize {
        let (x, y) = tiled_xy(index, 64);
        b.tile_types[index] = u8::try_from((x + y) % 3).unwrap();
        b.intensity[index] = u8::try_from(x % 256).unwrap();
    }
    b.priorities = vec![0, 1, 2];
    b.flags = vec![0x01, 0x03, 0x41];
    let buf = b.build();
    let t = TerrainChunk::parse(&buf).unwrap();
    for y in [0u32, 31, 32, 63] {
        for x in [0u32, 1, 31, 32, 63] {
            assert_eq!(t.tile_type(x, y), Some(u8::try_from((x + y) % 3).unwrap()));
            assert_eq!(t.intensity(x, y), Some(u8::try_from(x).unwrap()));
        }
    }
    assert!(t.tile_type(64, 0).is_none());
    assert!(t.intensity(0, 64).is_none());
}

/// The border ring is a clamp-to-edge duplication the file does not carry.
/// Reading it as a clamped index is what lets `parse` allocate no grid.
#[test]
fn border_ring_is_clamp_to_edge_replication() {
    let mut b = MapBuilder::new(32, 32);
    for index in 0..32 * 32usize {
        let (x, y) = tiled_xy(index, 32);
        let value = f32::from(u16::try_from(x * 100 + y).unwrap());
        b.heights[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        b.tile_types[index] = u8::try_from(x).unwrap();
        b.intensity[index] = u8::try_from(y).unwrap();
    }
    let buf = b.build();
    let t = TerrainChunk::parse(&buf).unwrap();
    for y in 0..32u32 {
        // The border column replicates column 31.
        eq_bits(
            t.height_bordered(32, y).unwrap(),
            t.height(31, y).unwrap(),
            "right border",
        );
        assert_eq!(t.tile_type_bordered(32, y), t.tile_type(31, y));
        assert_eq!(t.intensity_bordered(32, y), t.intensity(31, y));
        // The border row replicates row 31.
        eq_bits(
            t.height_bordered(y, 32).unwrap(),
            t.height(y, 31).unwrap(),
            "bottom border",
        );
    }
    // The corner comes from (31, 31), and one past the border is nothing.
    eq_bits(
        t.height_bordered(32, 32).unwrap(),
        t.height(31, 31).unwrap(),
        "corner",
    );
    assert!(t.height_bordered(33, 0).is_none());
    assert!(t.height_bordered(0, 33).is_none());
    // Inside the grid the bordered accessor is the plain one.
    eq_bits(
        t.height_bordered(5, 7).unwrap(),
        t.height(5, 7).unwrap(),
        "interior",
    );
}

/// The variation map is two bits per cell, low bits first, block-tiled on
/// disk, with no border ring.
#[test]
fn variation_map_is_two_bits_per_cell_low_bits_first() {
    let mut b = MapBuilder::new(32, 32);
    // Cells 0..=3 of tiled row 0 get codes 0, 1, 2, 3 -- one byte,
    // 0b11_10_01_00 = 0xE4 if the low bits hold the lowest x.
    b.variation[0] = 0xE4;
    // The last byte of the record covers the last four cells of the block.
    let last = b.variation.len() - 1;
    b.variation[last] = 0b00_00_00_10;
    let buf = b.build();
    let t = TerrainChunk::parse(&buf).unwrap();
    assert_eq!(t.variation(0, 0), Some(0));
    assert_eq!(t.variation(1, 0), Some(1));
    assert_eq!(t.variation(2, 0), Some(2));
    assert_eq!(t.variation(3, 0), Some(3));
    assert_eq!(t.variation(4, 0), Some(0));
    assert_eq!(t.variation(28, 31), Some(2));
    assert_eq!(t.variation(29, 31), Some(0));
    assert!(t.variation(32, 0).is_none(), "no border ring on tag 3");
    assert!(t.variation(0, 32).is_none(), "no border ring on tag 3");
    // 2 bits per cell: a quarter of a byte-per-cell array.
    assert_eq!(b.variation.len(), BLOCK_VARIATION_LEN);
}

/// The variation map's tiling: on a multi-block map, cell (32, 0) is the
/// first cell of block 1, which is byte 256 of the record.
#[test]
fn variation_map_is_block_tiled_on_disk() {
    let mut b = MapBuilder::new(64, 32);
    b.variation[BLOCK_VARIATION_LEN] = 0b11;
    let buf = b.build();
    let t = TerrainChunk::parse(&buf).unwrap();
    assert_eq!(t.variation(32, 0), Some(3));
    assert_eq!(t.variation(0, 0), Some(0));
}

/// ⚠ The trap: tag 3 appears twice with unrelated payloads, and only its
/// position in the stage sequence tells them apart. Both must decode, and
/// the 17-byte record must not be mistaken for a variation map.
#[test]
fn tag_three_occurs_twice_and_both_decode() {
    let mut b = MapBuilder::new(32, 32);
    b.variation[0] = 0xE4;
    let mut extra = vec![1u8];
    for v in [0.05f32, 3030.8, 743.6, 0.32] {
        extra.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(extra.len(), EXTRA_RECORD_LEN);
    b.extra = Some(extra);
    let buf = b.build();
    let t = TerrainChunk::parse(&buf).unwrap();

    // The FIRST tag 3 is still the variation map, undisturbed.
    assert_eq!(t.variation(1, 0), Some(1));
    assert_eq!(t.variation(3, 0), Some(3));
    // The SECOND tag 3 is the 17-byte record.
    let extra = t.extra.unwrap();
    assert_eq!(extra.lead, 1);
    eq_bits(extra.a, 0.05, "a");
    eq_bits(extra.b, 3030.8, "b");
    eq_bits(extra.c, 743.6, "c");
    eq_bits(extra.d, 0.32, "d");
    assert_eq!(t.consumed_bytes, buf.len());
    // And the same map without it parses identically apart from `extra`.
    b.extra = None;
    let without_buf = b.build();
    let without = TerrainChunk::parse(&without_buf).unwrap();
    assert!(without.extra.is_none(), "the record is optional");
    assert_eq!(without.variation(3, 0), Some(3));
}

/// The optional record's absence is normal, but a present-and-malformed one
/// is a hard error rather than a silent rewind into the terminator.
#[test]
fn optional_record_of_the_wrong_length_is_an_error() {
    let mut b = MapBuilder::new(32, 32);
    b.extra = Some(vec![1u8; EXTRA_RECORD_LEN - 1]);
    assert_eq!(
        TerrainChunk::parse(&b.build()).unwrap_err(),
        TerrainError::BadExtraLen { found: 16 }
    );
}

#[test]
fn terminator_is_required() {
    let full = minimal();
    // Drop the 5-byte terminator record.
    let truncated = full.get(..full.len() - SUBRECORD_HEADER_LEN).unwrap();
    assert!(matches!(
        TerrainChunk::parse(truncated).unwrap_err(),
        TerrainError::Cursor(_)
    ));
    // Present but with the wrong tag.
    let mut wrong = full.clone();
    let at = wrong.len() - SUBRECORD_HEADER_LEN;
    wrong[at] = 0xFE;
    assert_eq!(
        TerrainChunk::parse(&wrong).unwrap_err(),
        TerrainError::UnexpectedTag {
            expected: 0xFF,
            found: 0xFE
        }
    );
}

/// The per-block record is `{u32 len; u8 data[len]; u8 shadow[128]}` per
/// block, over the **unbordered** block count, and the walk must land
/// exactly on the record end.
#[test]
fn block_records_walk_to_the_record_end_exactly() {
    let mut b = MapBuilder::new(64, 64);
    let mut blocks = Vec::new();
    for i in 0..4u32 {
        let body = vec![u8::try_from(i).unwrap(); usize::try_from(i).unwrap() + 1];
        blocks.extend_from_slice(&u32::try_from(body.len()).unwrap().to_le_bytes());
        blocks.extend_from_slice(&body);
        blocks.extend_from_slice(&[u8::try_from(i).unwrap(); BLOCK_SHADOW_LEN]);
    }
    b.blocks = blocks;
    let buf = b.build();
    let t = TerrainChunk::parse(&buf).unwrap();
    // 2x2 blocks -- the UNBORDERED count. The bordered 3x3 would overrun.
    assert_eq!(t.block_count(), 4);
    assert_eq!(t.blocks.len(), 4);
    for (i, block) in t.blocks.iter().enumerate() {
        assert_eq!(block.data.len(), i + 1);
        assert_eq!(block.shadow.len(), BLOCK_SHADOW_LEN);
        assert!(block.data.iter().all(|&v| usize::from(v) == i));
    }
}

#[test]
fn block_record_with_trailing_bytes_is_rejected() {
    let mut b = MapBuilder::new(32, 32);
    b.blocks.push(0);
    assert_eq!(
        TerrainChunk::parse(&b.build()).unwrap_err(),
        TerrainError::BlockDataTrailing {
            declared: BLOCK_MIN_LEN + 1,
            consumed: BLOCK_MIN_LEN,
        }
    );
}

/// The one free `u32` in the format. A hostile block length must fail
/// against the record it lives in, not read past it.
#[test]
fn absurd_block_length_fails_inside_its_own_record() {
    let mut b = MapBuilder::new(32, 32);
    b.blocks = Vec::new();
    b.blocks.extend_from_slice(&u32::MAX.to_le_bytes());
    b.blocks.extend_from_slice(&[0u8; BLOCK_SHADOW_LEN]);
    let err = TerrainChunk::parse(&b.build()).unwrap_err();
    let TerrainError::Cursor(err) = err else {
        panic!("expected a cursor error, got {err:?}");
    };
    assert!(matches!(err.kind, CursorErrorKind::Truncated { .. }));
}

/// A tag-7 record too short to hold its derived block count is rejected
/// before the descriptor `Vec` is sized.
#[test]
fn block_count_is_bounded_before_the_vec_is_sized() {
    let mut b = MapBuilder::new(64, 64); // 4 blocks
    b.blocks.truncate(BLOCK_MIN_LEN); // room for one
    let err = TerrainChunk::parse(&b.build()).unwrap_err();
    let TerrainError::Cursor(err) = err else {
        panic!("expected a cursor error, got {err:?}");
    };
    assert_eq!(
        err.kind,
        CursorErrorKind::ImplausibleCount {
            count: 4,
            stride: 132,
            available: 132
        }
    );
}

#[test]
fn bad_magic_and_version_are_rejected() {
    let mut b = MapBuilder::new(32, 32);
    b.magic = 0xDEAD_BEEF;
    assert_eq!(
        TerrainChunk::parse(&b.build()).unwrap_err(),
        TerrainError::BadMagic { found: 0xDEAD_BEEF }
    );
    let mut b = MapBuilder::new(32, 32);
    // The version is compared for equality, so even the neighbouring one fails.
    b.version = 0x12;
    assert_eq!(
        TerrainChunk::parse(&b.build()).unwrap_err(),
        TerrainError::UnsupportedVersion { found: 0x12 }
    );
    b.version = 0x10;
    assert_eq!(
        TerrainChunk::parse(&b.build()).unwrap_err(),
        TerrainError::UnsupportedVersion { found: 0x10 }
    );
}

#[test]
fn parameter_record_of_the_wrong_length_is_rejected() {
    let mut b = MapBuilder::new(32, 32);
    b.params_len = PARAMS_RECORD_LEN + 1;
    assert_eq!(
        TerrainChunk::parse(&b.build()).unwrap_err(),
        TerrainError::BadParamsLen { found: 27 }
    );
}

#[test]
fn out_of_sequence_tag_is_rejected() {
    let mut buf = minimal();
    // The first sub-record must be tag 0.
    buf[HEADER_LEN] = 6;
    assert_eq!(
        TerrainChunk::parse(&buf).unwrap_err(),
        TerrainError::UnexpectedTag {
            expected: 0,
            found: 6
        }
    );
}

/// The dimension gates, including `dim == 0` and a cell product that wraps a
/// 32-bit multiply.
#[test]
fn dimension_gates_reject_what_the_client_lets_through() {
    let mut b = MapBuilder::new(32, 32);
    b.dim_x = 0;
    assert_eq!(
        TerrainChunk::parse(&b.build()).unwrap_err(),
        TerrainError::DimZero
    );
    b.dim_x = 48;
    assert_eq!(
        TerrainChunk::parse(&b.build()).unwrap_err(),
        TerrainError::DimNotBlockAligned { dim: 48 }
    );
    // 0x10000 is a legal multiple of 32 and 0x10000 * 0x10000 truncates to 0
    // in 32 bits, so a 32-bit product guard would pass it -- and the bordered
    // heightmap would then be about 16 GiB.
    b.dim_x = 0x1_0000;
    b.dim_y = 0x1_0000;
    assert_eq!(0x1_0000u32.wrapping_mul(0x1_0000), 0, "the client's wrap");
    assert_eq!(
        TerrainChunk::parse(&b.build()).unwrap_err(),
        TerrainError::DimTooLarge {
            dim: 0x1_0000,
            max: GridDim::MAX
        }
    );
    // A pair that clears the per-dimension cap but not the cell cap.
    b.dim_x = GridDim::MAX;
    b.dim_y = 64;
    assert_eq!(
        TerrainChunk::parse(&b.build()).unwrap_err(),
        TerrainError::GridTooLarge {
            cells: 2_097_152,
            max: MAX_GRID_CELLS
        }
    );
}

/// The dimensions are validated from a **26-byte** record, before any
/// array is touched. This is the whole point of the ordering: a hostile
/// header must not reach an allocation-shaped decision.
#[test]
fn absurd_dimensions_are_rejected_from_a_26_byte_header() {
    let mut b = MapBuilder::new(32, 32);
    b.dim_x = 0x1_0000;
    b.dim_y = 0x1_0000;
    // Header, tag 0, and nothing else at all: no heightmap to read.
    let mut buf = TERRAIN_MAGIC.to_le_bytes().to_vec();
    buf.extend_from_slice(&TERRAIN_VERSION.to_le_bytes());
    buf.extend(record(0, &b.params()));
    assert_eq!(buf.len(), HEADER_LEN + SUBRECORD_HEADER_LEN + 26);
    assert_eq!(
        TerrainChunk::parse(&buf).unwrap_err(),
        TerrainError::DimTooLarge {
            dim: 0x1_0000,
            max: GridDim::MAX
        }
    );
}

/// Every dimension-derived record's declared size must equal the formula
/// its dimensions imply, checked before its bytes are used.
#[test]
fn record_sizes_must_match_the_dimension_formula() {
    type Corrupt = fn(&mut MapBuilder);
    let cases: [(u8, Corrupt); 4] = [
        (1, |b| b.heights.truncate(b.heights.len() - 4)),
        (2, |b| b.tile_types.push(0)),
        (3, |b| b.variation.truncate(BLOCK_VARIATION_LEN - 1)),
        (9, |b| b.intensity.truncate(1)),
    ];
    for (tag, corrupt) in cases {
        let mut b = MapBuilder::new(32, 32);
        corrupt(&mut b);
        let err = TerrainChunk::parse(&b.build()).unwrap_err();
        assert!(
            matches!(err, TerrainError::RecordSizeMismatch { tag: t, .. } if t == tag),
            "tag {tag}: {err:?}"
        );
    }
}

/// The two per-tile-type tables are parallel, and each declares its own
/// count.
#[test]
fn tile_tables_must_agree_with_themselves_and_each_other() {
    let mut b = MapBuilder::new(32, 32);
    b.priorities = vec![0, 1, 2];
    b.flags = vec![0x01, 0x03];
    assert_eq!(
        TerrainChunk::parse(&b.build()).unwrap_err(),
        TerrainError::TableCountMismatch {
            priorities: 3,
            flags: 2
        }
    );
    // A count byte that does not account for the declared size, in both
    // directions. The tag-4 record of a one-tile-type map is
    // `04 02 00 00 00 | 01 00`: header, then the count byte and one entry.
    let mut b = MapBuilder::new(32, 32);
    b.priorities = vec![0];
    b.flags = vec![0x01];
    let template = b.build();
    let at = template
        .windows(SUBRECORD_HEADER_LEN)
        .position(|w| w == [4, 2, 0, 0, 0])
        .unwrap()
        + SUBRECORD_HEADER_LEN;
    for (count, what) in [(5u8, "overruns"), (0, "underruns")] {
        let mut buf = template.clone();
        buf[at] = count;
        assert_eq!(
            TerrainChunk::parse(&buf).unwrap_err(),
            TerrainError::BadTableLen {
                tag: 4,
                count,
                found: 2
            },
            "a count that {what} its record must be reported as such"
        );
    }
}

#[test]
fn scale_and_slope_are_validated_as_the_client_validates_them() {
    for bad in [-1.0f32, f32::NAN] {
        let mut b = MapBuilder::new(32, 32);
        b.scale = bad;
        assert!(matches!(
            TerrainChunk::parse(&b.build()).unwrap_err(),
            TerrainError::BadUnknown08 { .. }
        ));
    }
    for bad in [-0.001f32, 1.6, f32::NAN, f32::INFINITY] {
        let mut b = MapBuilder::new(32, 32);
        b.slope = bad;
        assert!(matches!(
            TerrainChunk::parse(&b.build()).unwrap_err(),
            TerrainError::BadSlopeAngle { .. }
        ));
    }
    // The endpoints are legal.
    for good in [0.0f32, std::f32::consts::FRAC_PI_2] {
        let mut b = MapBuilder::new(32, 32);
        b.slope = good;
        assert!(TerrainChunk::parse(&b.build()).is_ok());
    }
}

/// The tag-2 byte is an attacker-controlled index into the tile tables.
/// It must be range-checked at every use, against the tag-4 count.
#[test]
fn out_of_range_tile_index_returns_none_rather_than_indexing() {
    let mut b = MapBuilder::new(32, 32);
    b.priorities = vec![7, 8];
    b.flags = vec![0x03, 0x0d];
    b.tile_types[0] = 1; // in range
    b.tile_types[1] = 200; // not
    let buf = b.build();
    let t = TerrainChunk::parse(&buf).unwrap();
    assert_eq!(t.tile_type_count(), 2);
    assert_eq!(t.tile_type(0, 0), Some(1));
    assert_eq!(t.blend_priority(1), Some(8));
    // Cell (0, 0) names tile type 1, so it takes tile type 1's flags
    // (0x0d: not water, land type 3) and not tile type 0's.
    assert_eq!(t.tile_flags_at(0, 0), t.tile_flags(1));
    assert_ne!(t.tile_flags_at(0, 0), t.tile_flags(0));
    assert!(!t.tile_flags_at(0, 0).unwrap().is_water());
    assert_eq!(t.tile_flags_at(0, 0).unwrap().land_type(), 3);
    // Cell (1, 0) names tile type 200, which does not exist.
    assert_eq!(t.tile_type(1, 0), Some(200));
    assert_eq!(t.blend_priority(200), None);
    assert_eq!(t.tile_flags(200), None);
    assert_eq!(t.tile_flags_at(1, 0), None);
}

#[test]
fn tile_flags_are_masked_and_widened_as_the_loader_does() {
    let mut b = MapBuilder::new(32, 32);
    // Bit 0x80 is never set in a real file, and it is masked off.
    b.priorities = vec![0, 1];
    b.flags = vec![0xFF, 0b0100_1101];
    let buf = b.build();
    let t = TerrainChunk::parse(&buf).unwrap();
    let a = t.tile_flags(0).unwrap();
    assert_eq!(a.bits(), 0x7F, "the loader's & 0x7f");
    assert!(a.is_water());
    assert_eq!(a.land_type(), 0x0F);
    assert!(a.is_place_class_2());
    let b = t.tile_flags(1).unwrap();
    assert!(!b.is_water(), "bit 0x02 clear");
    assert_eq!(b.land_type(), 3, "bits 2..=5 are an enum value");
    assert!(b.is_place_class_2());
    assert_eq!(b.bits() & TileFlags::LAND_TYPE_MASK, 0b1100);
}

/// Truncating the payload anywhere must fail cleanly, never panic and never
/// yield a partial terrain: the whole thing is discarded on any failure.
#[test]
fn truncation_at_every_length_fails_cleanly() {
    let full = minimal();
    for n in 0..full.len() {
        assert!(
            TerrainChunk::parse(full.get(..n).unwrap()).is_err(),
            "a payload truncated to {n} bytes must not parse"
        );
    }
    assert!(TerrainChunk::parse(&full).is_ok());
}

/// ⚠ The bound this module exists to get right. Materialising the bordered
/// grid amplifies the file by up to 4x, so `parse` materialises nothing, and
/// the only heap it takes is a descriptor per block, bounded by the cell cap.
#[test]
fn max_allocation_is_a_bounded_constant_not_the_bordered_grid() {
    let small = minimal();
    let t = TerrainChunk::parse(&small).unwrap();
    // The one allocation, and its ceiling: the block count can never
    // exceed MAX_GRID_CELLS / BLOCK_CELLS regardless of what the header
    // claims, because the dimensions are capped before it is derived.
    let max_blocks = usize::try_from(MAX_GRID_CELLS).unwrap() / BLOCK_CELLS;
    assert_eq!(max_blocks, 1024);
    assert!(t.blocks.len() <= max_blocks);
    assert!(
        max_blocks * size_of::<super::TerrainBlock<'_>>() <= 64 * 1024,
        "the descriptor Vec must stay a small constant, not scale with the grid"
    );
    // And the grid arrays are borrowed: no copy of the heightmap exists.
    let buf = minimal();
    let t = TerrainChunk::parse(&buf).unwrap();
    let heights_start = t.heights.as_ptr() as usize;
    let buf_start = buf.as_ptr() as usize;
    assert!(
        heights_start > buf_start && heights_start < buf_start + buf.len(),
        "the heightmap must be borrowed from the payload, not copied"
    );
}

/// Where the 4x in the module docs comes from, and why the border ring is
/// a clamped index rather than memory.
#[test]
fn bordered_grid_amplification_is_why_nothing_is_materialised() {
    // A 32x32 map is one block on disk and 2x2 blocks at runtime.
    let dim = GridDim::new(32).unwrap();
    assert_eq!(dim.blocks(), 1);
    assert_eq!(dim.bordered_blocks(), 2);
    let file = u64::from(dim.blocks()) * u64::from(dim.blocks());
    let runtime = u64::from(dim.bordered_blocks()) * u64::from(dim.bordered_blocks());
    assert_eq!(runtime, file * 4, "4x at the smallest legal grid");
    // The amplification decays with size but never reaches 1.
    let big = GridDim::new(768).unwrap();
    assert_eq!(big.blocks(), 24);
    assert_eq!(big.bordered_blocks(), 25);
    // The cell cap is what actually bounds it: 1 Mi cells is 3.5x the
    // largest retail map (768 * 384 = 294,912 cells).
    assert_eq!(MAX_GRID_CELLS, 1_048_576);
    const {
        assert!(MAX_GRID_CELLS > 294_912 * 3);
    }
    // And the per-dimension cap is exactly the cell cap paired with the
    // smallest legal other dimension.
    assert_eq!(u64::from(GridDim::MAX) * 32, MAX_GRID_CELLS);
}

/// The same amplification in **bytes**, computed rather than quoted.
///
/// The 4× above is a ratio of cells at the smallest legal grid. What a
/// caller sizing a buffer sees is bytes of bordered grid against bytes of
/// file, and that is lower, because the header, tag 0, the two tile-type
/// tables, tag 7 and the nine record headers do not amplify. Computing it
/// here is what makes the figure in the module docs falsifiable: a change
/// to the framing moves the payload, a change to the per-cell arrays
/// moves the grid, and either one breaks this.
#[test]
fn the_byte_amplification_is_computed_from_the_payload() {
    // The four per-cell arrays in quarter-bytes, so the 2-bit variation
    // map divides exactly: an `f32` height, a tile-type byte, an
    // intensity byte and two variation bits -- 6.25 bytes a cell. This is the
    // definition of *both* sides of the ratio, and it is the part a bare
    // decimal in a doc leaves unrecorded.
    const QUARTER_BYTES_PER_CELL: usize = 4 * 4 + 4 + 4 + 1;

    let payload = minimal();
    let t = TerrainChunk::parse(&payload).unwrap();
    let cells = usize::try_from(t.dim_x.get()).unwrap() * usize::try_from(t.dim_y.get()).unwrap();
    let bordered = usize::try_from(t.dim_x.bordered_blocks()).unwrap()
        * usize::try_from(t.dim_y.bordered_blocks()).unwrap()
        * BLOCK_CELLS;
    assert_eq!(cells, 1024);
    assert_eq!(bordered, cells * 4, "4x in cells, as above");

    // The grid arrays this payload carries, and the grid they stand for.
    let file_grid = cells * QUARTER_BYTES_PER_CELL / 4;
    let bordered_grid = bordered * QUARTER_BYTES_PER_CELL / 4;
    assert_eq!(file_grid, 6_400);
    assert_eq!(bordered_grid, 25_600);
    assert_eq!(payload.len(), MIN_PAYLOAD_LEN);
    assert!(
        file_grid < payload.len(),
        "the payload is the grid arrays plus records that do not amplify, \
         which is the whole reason the byte ratio is under 4x"
    );

    // 3.871x, as a product so no division rounds it away. This is the
    // number the module docs quote, and this is where it comes from.
    assert!(bordered_grid * 1000 > payload.len() * 3871);
    assert!(bordered_grid * 1000 < payload.len() * 3872);

    // The numerator is fixed by the dimensions and the denominator only
    // grows -- tile types, block data -- so the format's *minimum*
    // payload is what maximises the byte ratio for a 32x32 map. A payload
    // carrying one tile type is already below it, and no 32x32 payload
    // can reach 3.880x.
    assert!(bordered_grid < payload.len() * 4);
    let with_tile_types = MapBuilder::new(32, 32).build();
    assert!(with_tile_types.len() > payload.len());
    assert!(bordered_grid * 1000 < with_tile_types.len() * 3871);

    // The docs' worst case under the same definition: the largest grid a
    // 26-byte tag-0 record can demand while passing a 32-bit (wrapping)
    // dimension check.
    let (dim_x, dim_y) = (32u64, 524_288u64);
    assert!(
        dim_x * dim_y <= 0x100_0000,
        "the client rejects a product >= 0x1000001"
    );
    let file_bytes = dim_x * dim_y * 25 / 4;
    let bordered_bytes = ((dim_x / 32 + 1) * 32) * ((dim_y / 32 + 1) * 32) * 25 / 4;
    assert_eq!(file_bytes, 104_857_600, "100 MiB of file bytes");
    assert_eq!(bordered_bytes, 209_728_000, "~200 MiB of bordered grid");
}

#[test]
fn grid_dim_rejects_what_the_type_promises_it_rejects() {
    assert_eq!(GridDim::new(0), Err(TerrainError::DimZero));
    assert_eq!(
        GridDim::new(33),
        Err(TerrainError::DimNotBlockAligned { dim: 33 })
    );
    assert_eq!(
        GridDim::new(GridDim::MAX + 32),
        Err(TerrainError::DimTooLarge {
            dim: GridDim::MAX + 32,
            max: GridDim::MAX
        })
    );
    let d = GridDim::new(768).unwrap();
    assert_eq!(d.get(), 768);
    assert_eq!(d.blocks(), 24);
    assert_eq!(d.bordered_blocks(), 25);
}

mod properties {
    use super::{MapBuilder, TERRAIN_MAGIC, TERRAIN_VERSION, TerrainChunk, minimal};

    quickcheck::quickcheck! {
        /// No byte sequence makes `parse` panic.
        fn qc_parse_never_panics(bytes: Vec<u8>) -> bool {
            let _ = TerrainChunk::parse(&bytes);
            true
        }

        /// A valid header followed by arbitrary bytes reaches much deeper
        /// into the stage walk than random input does, and still never
        /// panics.
        fn qc_parse_never_panics_with_valid_header(tail: Vec<u8>) -> bool {
            let mut buf = TERRAIN_MAGIC.to_le_bytes().to_vec();
            buf.extend_from_slice(&TERRAIN_VERSION.to_le_bytes());
            buf.extend(tail);
            let _ = TerrainChunk::parse(&buf).is_ok();
            true
        }

        /// A valid header and a valid tag 0 -- so the dimensions are real
        /// and every later record is size-checked against them -- followed
        /// by arbitrary bytes.
        fn qc_valid_dimensions_then_garbage_never_panics(tail: Vec<u8>) -> bool {
            let b = MapBuilder::new(64, 32);
            let mut buf = TERRAIN_MAGIC.to_le_bytes().to_vec();
            buf.extend_from_slice(&TERRAIN_VERSION.to_le_bytes());
            buf.extend(super::record(0, &b.params()));
            buf.extend(tail);
            let _ = TerrainChunk::parse(&buf).is_ok();
            true
        }

        /// Corrupting any single byte of a valid payload must either parse
        /// or fail cleanly -- never panic, and never report more blocks
        /// than the payload could hold.
        fn qc_single_byte_corruption_is_safe(at: usize, value: u8) -> bool {
            let mut buf = minimal();
            // A bitmask rather than a modulo: the divisor would be a
            // non-literal, which the workspace's arithmetic lint rejects.
            let at = at & 0x1FFF;
            if let Some(slot) = buf.get_mut(at) {
                *slot = value;
            }
            let len = buf.len();
            match TerrainChunk::parse(&buf) {
                Ok(t) => t.blocks.len() <= len && t.tile_type_count() <= len,
                Err(_) => true,
            }
        }
    }
}
