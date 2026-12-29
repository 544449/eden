#![allow(
    clippy::integer_division,
    reason = "the reference BC1 decoder below divides by 2 and 3 by definition"
)]

use super::{
    BitReader, BlockMaps, Half, RUN_TABLE, SUBCODE_ALPHA4, SUBCODE_ALPHA8, SUBCODE_SOLID_COLOR,
    SUBCODE_TERRAIN, SUBCODE_TRANSPARENT, TERRAIN_BLOCKS_PER_AXIS, decode_level_into,
    encode_solid_color, in_terrain_border, mark_terrain_borders, mirror_alpha_rows,
    mirror_index_rows, quantise, terrain_gate_is_live,
};
use crate::texture::format::TextureFormat;

/// A decode of a level whose terrain gate cannot be open.
///
/// `0x0` dimensions are not a real level; they are the shortest way to
/// say "not 256x256". Every fixture that uses this is a handful of blocks
/// in a format the gate does not admit anyway, so the dimensions carry no
/// information for it and spelling them at each call site would only
/// obscure what the fixture is testing. The terrain tests call
/// `decode_level_into` directly with real dimensions.
fn decode_into(
    format: TextureFormat,
    flags: u32,
    payload: &[u8],
    blocks: usize,
    dst: &mut [u8],
) -> (usize, usize) {
    assert!(!terrain_gate_is_live(format, flags, 0, 0));
    decode_level_into(format, flags, payload, blocks, 0, 0, dst)
}

/// Packs a run of bits, MSB-first, into a payload the reader can open.
#[derive(Default)]
struct BitWriter {
    bits: Vec<bool>,
}

impl BitWriter {
    fn push(&mut self, value: u32, count: u32) {
        for shift in (0..count).rev() {
            self.bits.push(value >> shift & 1 == 1);
        }
    }

    /// The run-length code: `1` -> 1, `01` -> 18, `00xxxx` -> `17 - xxxx`.
    fn run(&mut self, run: u32) {
        match run {
            1 => self.push(1, 1),
            18 => self.push(0b01, 2),
            _ => {
                self.push(0, 2);
                self.push(17 - run, 4);
            }
        }
    }

    /// The bit stream padded to a whole word, followed by `literal`.
    fn finish(mut self, literal: &[u32]) -> Vec<u8> {
        while !self.bits.len().is_multiple_of(32) {
            self.bits.push(false);
        }
        let mut out = Vec::new();
        for word in self.bits.chunks(32) {
            let mut value = 0u32;
            for (i, bit) in word.iter().enumerate() {
                if *bit {
                    value |= 1 << (31 - i);
                }
            }
            out.extend_from_slice(&value.to_le_bytes());
        }
        for word in literal {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out
    }
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

#[test]
fn the_run_table_is_the_three_codes_it_decodes_to() {
    // Fails if the quoted 128 bytes are edited or mistyped.
    for index in 0..64usize {
        let (bits, run) = (RUN_TABLE[index * 2], RUN_TABLE[index * 2 + 1] + 1);
        match index {
            0..=15 => {
                assert_eq!(bits, 6, "index {index}");
                let want = 17 - u32::try_from(index).unwrap_or(0);
                assert_eq!(u32::from(run), want, "index {index}");
            }
            16..=31 => {
                assert_eq!((bits, run), (2, 18), "index {index}");
            }
            _ => assert_eq!((bits, run), (1, 1), "index {index}"),
        }
    }
}

#[test]
fn the_bit_reader_returns_bits_msb_first_across_a_word_boundary() {
    // Fails if the accumulator is filled LSB-first, if `next` is not folded in,
    // or if the refill shift is off by one.
    let payload: Vec<u8> = [0x1234_5678u32, 0x9ABC_DEF0]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let mut bits = BitReader::new(&payload);
    assert_eq!(bits.read(4), 0x1);
    assert_eq!(bits.read(4), 0x2);
    assert_eq!(bits.read(8), 0x34);
    assert_eq!(bits.read(16), 0x5678);
    // The second word, which the reader has to pull in mid-stream.
    assert_eq!(bits.read(8), 0x9A);
    assert_eq!(bits.read(24), 0xBC_DEF0);
}

#[test]
fn an_exhausted_bit_stream_yields_zeros_forever() {
    // Fails if exhaustion panics, wraps the cursor, or re-reads the last word.
    let mut bits = BitReader::new(&[0xFF; 4]);
    assert_eq!(bits.read(24), 0xFF_FFFF);
    assert_eq!(bits.read(8), 0xFF);
    for _ in 0..64 {
        assert_eq!(bits.read(8), 0);
    }
}

#[test]
fn the_literal_stream_starts_one_word_back_from_the_reader() {
    // Fails if `literal_start` forgets the one-word step-back, which would
    // shift every literal block by four bytes.
    for consumed in 1..=40u32 {
        let payload = vec![0xAAu8; 32];
        let mut bits = BitReader::new(&payload);
        let mut left = consumed;
        while left > 0 {
            let take = left.min(8);
            let _ = bits.read(take);
            left -= take;
        }
        let expected = usize::try_from(consumed.div_ceil(32)).unwrap() * 4;
        assert_eq!(bits.literal_start(), expected, "after {consumed} bits");
    }
}

#[test]
fn empty_block_maps_claim_nothing_and_allocate_nothing() {
    // Fails if `get` on the empty map reports a claim, which would silently
    // drop literal blocks on every zero-flags level.
    let maps = BlockMaps::empty();
    for index in [0usize, 1, 31, 32, 10_000] {
        assert!(!maps.get(Half::Leading, index));
        assert!(!maps.get(Half::Trailing, index));
    }
}

#[test]
fn the_two_block_maps_do_not_alias() {
    // Fails if both halves index the same words, which would make stage 0x02's
    // leading marks hide blocks from stage 0x08.
    let mut maps = BlockMaps::new(64);
    maps.set(Half::Leading, 5);
    assert!(maps.get(Half::Leading, 5));
    assert!(!maps.get(Half::Trailing, 5));
    maps.set(Half::Trailing, 40);
    assert!(maps.get(Half::Trailing, 40));
    assert!(!maps.get(Half::Leading, 40));
}

#[test]
fn a_zero_flags_level_is_a_pure_literal_fill() {
    // Fails if the literal path starts at the wrong offset or fills the halves
    // in the wrong order.
    let mut dst = vec![0u8; 32]; // two DXT5 blocks
    let payload: Vec<u8> = (1u32..=8).flat_map(u32::to_le_bytes).collect();
    decode_into(TextureFormat::Dxt5, 0, &payload, 2, &mut dst);
    assert_eq!(words(&dst), vec![1, 2, 5, 7, 3, 4, 6, 8]);
}

#[test]
fn stage_two_writes_constant_alpha_runs_and_leaves_colour_literal() {
    // Fails if the 4-bit constant is not splatted to all sixteen nibbles, if
    // the two-level symbol code is misread, or if the stage writes the trailing
    // half.
    let mut w = BitWriter::default();
    w.push(0xC, 4); // the alpha constant
    w.run(1);
    w.push(0b11, 2); // value 2 -> the constant
    w.run(1);
    w.push(0b10, 2); // value 1 -> zeros
    w.run(1);
    w.push(0b0, 1); // value 0 -> skip, so block 2 stays literal
    // Literal words: block 2's alpha half, then three blocks of colour.
    let payload = w.finish(&[0xA1, 0xA2, 0xC0, 0xC1, 0xC2, 0xD0, 0xD1, 0xD2]);

    let mut dst = vec![0u8; 48]; // three DXT3 blocks
    decode_into(TextureFormat::Dxt3, SUBCODE_ALPHA4, &payload, 3, &mut dst);
    assert_eq!(
        words(&dst),
        vec![
            0xCCCC_CCCC,
            0xCCCC_CCCC,
            0xC0,
            0xD0, // block 0
            0,
            0,
            0xC1,
            0xD1, // block 1
            0xA1,
            0xA2,
            0xC2,
            0xD2, // block 2
        ]
    );
}

#[test]
fn stage_four_writes_constant_alpha_endpoints() {
    // Fails if the 8-bit constant is not placed in both endpoint bytes, or if
    // the second word is not zeroed (index 0 selects endpoint 0).
    let mut w = BitWriter::default();
    w.push(0x7F, 8);
    w.run(2);
    w.push(0b11, 2);
    let payload = w.finish(&[0xC0, 0xC1]);

    let mut dst = vec![0u8; 32];
    decode_into(TextureFormat::Dxt5, SUBCODE_ALPHA8, &payload, 2, &mut dst);
    // The colour half is planar and the stream holds only its first pass,
    // so each block's second colour word zero-fills.
    assert_eq!(words(&dst), vec![0x7F7F, 0, 0xC0, 0, 0x7F7F, 0, 0xC1, 0]);
}

#[test]
fn stage_one_writes_transparent_black_runs() {
    // Fails if the constant, the single-bit symbol code, or the both-maps
    // marking is wrong — the last would let the literal fill overwrite the run.
    let mut w = BitWriter::default();
    w.run(2);
    w.push(1, 1);
    let payload = w.finish(&[]);

    let mut dst = vec![0xAA; 16]; // two DXT1 blocks
    decode_into(
        TextureFormat::Dxt1,
        SUBCODE_TRANSPARENT,
        &payload,
        2,
        &mut dst,
    );
    assert_eq!(
        words(&dst),
        vec![0xFFFF_FFFE, 0xFFFF_FFFF, 0xFFFF_FFFE, 0xFFFF_FFFF]
    );
}

#[test]
fn stage_eight_writes_solid_colour_runs() {
    // Fails if the 24 bits are read in the wrong channel order, if the alpha
    // byte is not forced, or if the stage writes the leading half.
    let mut w = BitWriter::default();
    w.push(0x20_4060, 24); // R=0x20 G=0x40 B=0x60
    w.run(2);
    w.push(1, 1);
    let payload = w.finish(&[]);

    let mut dst = vec![0u8; 16];
    decode_into(
        TextureFormat::Dxt1,
        SUBCODE_SOLID_COLOR,
        &payload,
        2,
        &mut dst,
    );
    let block = encode_solid_color(0xFF20_4060, true);
    assert_eq!(words(&dst), vec![block[0], block[1], block[0], block[1]]);
}

#[test]
fn two_stages_share_one_bit_stream() {
    // Fails if the second stage restarts the reader, or if the literal start is
    // computed from the first stage's position — the classic way to get "the
    // first block is right and the rest is noise".
    let mut w = BitWriter::default();
    w.push(0xFF, 8); // stage 0x04's alpha
    w.run(1);
    w.push(0b11, 2); // block 0 gets constant alpha
    w.run(1);
    w.push(0b0, 1); // block 1's alpha stays literal
    w.push(0x11_2233, 24); // stage 0x08's colour
    w.run(1);
    w.push(1, 1); // block 0 gets the solid colour
    w.run(1);
    w.push(0, 1); // block 1's colour stays literal
    let payload = w.finish(&[0xA0, 0xA1, 0xC0, 0xC1]);

    let mut dst = vec![0u8; 32];
    decode_into(
        TextureFormat::Dxt5,
        SUBCODE_ALPHA8 | SUBCODE_SOLID_COLOR,
        &payload,
        2,
        &mut dst,
    );
    let colour = encode_solid_color(0xFF11_2233, false);
    assert_eq!(
        words(&dst),
        vec![0xFFFF, 0, colour[0], colour[1], 0xA0, 0xA1, 0xC0, 0xC1]
    );
}

#[test]
fn a_stage_whose_format_gate_is_closed_consumes_nothing() {
    // Fails if the gates are dropped and `flags` alone drives the stages — the
    // bit stream would then desynchronise for every DXTA record.
    let mut w = BitWriter::default();
    w.push(0x40, 8); // stage 0x04's alpha
    w.run(2);
    w.push(0b11, 2);
    let payload = w.finish(&[]);

    let mut dst = vec![0u8; 16]; // two DXTA blocks, leading half only
    decode_into(
        TextureFormat::Dxta,
        SUBCODE_ALPHA8 | SUBCODE_SOLID_COLOR,
        &payload,
        2,
        &mut dst,
    );
    assert_eq!(words(&dst), vec![0x4040, 0, 0x4040, 0]);
}

#[test]
fn a_run_of_eighteen_is_one_symbol() {
    // Fails if the `01` code is decoded as run 17 or 19, or if the run loop's
    // do-while is turned into a while: either would shift the boundary between
    // the run and the two literal blocks.
    let mut w = BitWriter::default();
    w.push(0xFF, 8);
    w.run(18);
    w.push(0b11, 2); // blocks 0..=17 take the constant
    w.run(2);
    w.push(0b0, 1); // blocks 18 and 19 are skipped, so they stay literal
    let payload = w.finish(&[0xE0, 0xE1, 0xE2, 0xE3]);

    // DXTA: a leading half only, so the literal tail is exactly the two
    // skipped blocks and the assertion does not drown in colour words.
    let mut dst = vec![0u8; 20 * 8];
    decode_into(TextureFormat::Dxta, SUBCODE_ALPHA8, &payload, 20, &mut dst);
    let out = words(&dst);
    for block in 0..18 {
        assert_eq!(out[block * 2], 0xFFFF, "block {block}");
        assert_eq!(out[block * 2 + 1], 0, "block {block}");
    }
    assert_eq!(&out[36..], &[0xE0, 0xE1, 0xE2, 0xE3]);
}

#[test]
fn a_corrupt_stream_still_terminates_and_stays_in_bounds() {
    // Fails if a stage can loop without advancing its block index, or if a run
    // longer than the level walks off the end of `dst`.
    for byte in [0x00u8, 0x55, 0xAA, 0xFF] {
        for flags in 1..=0x0Fu32 {
            for format in TextureFormat::ALL {
                let payload = vec![byte; 37];
                let blocks = 9usize;
                let stride = usize::try_from(format.block_bytes()).unwrap();
                let mut dst = vec![0u8; blocks * stride];
                decode_into(format, flags, &payload, blocks, &mut dst);
                assert_eq!(dst.len(), blocks * stride);
            }
        }
    }
}

#[test]
fn the_terrain_gate_matches_retails_four_way_test() {
    // Fails if any of the four conjuncts is dropped, which would either refuse
    // levels retail decodes or decode levels retail mirrors.
    assert!(terrain_gate_is_live(TextureFormat::Dxt3, 0x10, 256, 256));
    assert!(terrain_gate_is_live(TextureFormat::Dxt2, 0x1F, 256, 256));
    assert!(!terrain_gate_is_live(TextureFormat::Dxt3, 0x0F, 256, 256));
    assert!(!terrain_gate_is_live(TextureFormat::Dxt3, 0x10, 128, 256));
    assert!(!terrain_gate_is_live(TextureFormat::Dxt3, 0x10, 256, 128));
    assert!(!terrain_gate_is_live(TextureFormat::Dxt5, 0x10, 256, 256));
    assert!(!terrain_gate_is_live(TextureFormat::Dxt1, 0x10, 256, 256));
}

#[test]
fn solid_color_arithmetic_never_wraps() {
    // Fails if a quantised endpoint can exceed its channel value, if a gap can
    // be zero, or if a residual can exceed 12 — each of which would wrap a
    // subtraction into a huge unsigned value or divide by zero. It calls the
    // shipping `quantise` rather than restating it, so the proof cannot drift
    // away from the code.
    for value in 0u32..=255 {
        for bits in [5u32, 6] {
            let (low, residual) = quantise(value, bits);
            assert!(low < (1 << bits), "{value} at {bits} bits gave {low}");
            assert!(residual <= 12, "{value} at {bits} bits gave {residual}");
            // The saturating forms would hide a wrapped subtraction, so
            // check the endpoint really does sit at or below the value.
            let drop = 8 - bits;
            let expanded = (low << drop) | (low >> (bits - drop));
            assert!(expanded <= value, "{value} at {bits} bits gave {expanded}");
            // A zero residual and a zero gap are indistinguishable in the
            // output, so pin the gap separately.
            let gap = (((low + 1) << drop) | ((low + 1) >> (bits - drop))).saturating_sub(expanded);
            assert!(gap > 0, "{value} at {bits} bits");
        }
    }
}

#[test]
fn solid_color_reproduces_the_colour_it_encodes() {
    // Fails if the endpoint packing, the index pattern, or the `c0`/`c1`
    // ordering is wrong: a wrong index or a wrong mode decodes to a different
    // colour.
    for r in (0u32..=255).step_by(17) {
        for g in (0u32..=255).step_by(17) {
            for b in (0u32..=255).step_by(17) {
                for dxt1 in [false, true] {
                    let argb = 0xFF00_0000 | r << 16 | g << 8 | b;
                    let block = encode_solid_color(argb, dxt1);
                    let (got_r, got_g, got_b) = decode_bc1_texel(block, dxt1);
                    for (want, got, name) in [(r, got_r, "r"), (g, got_g, "g"), (b, got_b, "b")] {
                        let delta = want.abs_diff(got);
                        assert!(
                            delta <= 9,
                            "{name}: {argb:#08x} dxt1={dxt1} wanted {want} got {got}"
                        );
                    }
                }
            }
        }
    }
}

// ---- the terrain border stage ------------------------------------------

/// Blocks in one 256x256 `DXT3` level.
const TERRAIN_BLOCKS: usize = TERRAIN_BLOCKS_PER_AXIS * TERRAIN_BLOCKS_PER_AXIS;

/// Interior blocks along one axis: 64 positions less the 8 border ones.
const TERRAIN_INTERIOR_PER_AXIS: usize = 56;

/// The texel column (or row) a border texel mirrors from, or `None` if the
/// texel is interior.
///
/// Stated in **texel** space and derived from the geometry alone — four
/// 128x128 variations, each with an 8-texel mirrored gutter, so each band
/// reflects about its own gutter boundary. It shares no arithmetic with
/// the decoder: no `^ 3`, no mask, no word layout. That is the point.
fn mirror_texel(pos: usize) -> Option<usize> {
    match pos {
        0..=7 => Some(15 - pos),
        120..=127 => Some(239 - pos),
        128..=135 => Some(271 - pos),
        248..=255 => Some(495 - pos),
        _ => None,
    }
}

/// A deterministic, position-dependent block word. Distinct per block and
/// per slot, so a block copied from the wrong place cannot match by luck.
fn splat(row: usize, column: usize, salt: u32) -> u32 {
    let mut v = u32::try_from(row).unwrap_or(0).wrapping_mul(0x9E37_79B9)
        ^ u32::try_from(column).unwrap_or(0).wrapping_mul(0x85EB_CA6B)
        ^ salt;
    v ^= v >> 15;
    v = v.wrapping_mul(0x2545_F491);
    v ^ (v >> 13)
}

/// Whether a block index is in the mirrored border.
fn terrain_border_block(index: usize) -> bool {
    in_terrain_border(index % TERRAIN_BLOCKS_PER_AXIS)
        || in_terrain_border(index / TERRAIN_BLOCKS_PER_AXIS)
}

/// The interior blocks of a synthetic terrain atlas, and the literal
/// payload that encodes exactly them — border blocks are not stored, which
/// is the whole reason the stage exists.
fn terrain_fixture() -> (Vec<[u32; 4]>, Vec<u8>) {
    let mut interior = vec![[0u32; 4]; TERRAIN_BLOCKS];
    for (index, block) in interior.iter_mut().enumerate() {
        if terrain_border_block(index) {
            continue;
        }
        let (row, column) = (
            index / TERRAIN_BLOCKS_PER_AXIS,
            index % TERRAIN_BLOCKS_PER_AXIS,
        );
        *block = [
            splat(row, column, 1),
            splat(row, column, 2),
            splat(row, column, 3),
            splat(row, column, 4),
        ];
    }

    // The literal order the client fills in: the leading (alpha) half
    // interleaved, then the trailing (colour) half planar.
    let mut payload = Vec::new();
    for (index, block) in interior.iter().enumerate() {
        if !terrain_border_block(index) {
            payload.extend_from_slice(&block[0].to_le_bytes());
            payload.extend_from_slice(&block[1].to_le_bytes());
        }
    }
    for word in [2usize, 3] {
        for (index, block) in interior.iter().enumerate() {
            if !terrain_border_block(index) {
                payload.extend_from_slice(&block[word].to_le_bytes());
            }
        }
    }
    (interior, payload)
}

/// Decodes the fixture: `(the interior it was built from, the decoded
/// blocks, where the literal stream began, how far the decode read)`.
fn decoded_terrain() -> (Vec<[u32; 4]>, Vec<[u32; 4]>, usize, usize) {
    let (interior, payload) = terrain_fixture();
    let mut dst = vec![0u8; TERRAIN_BLOCKS * 16];
    let (start, read) = decode_level_into(
        TextureFormat::Dxt3,
        SUBCODE_TERRAIN,
        &payload,
        TERRAIN_BLOCKS,
        256,
        256,
        &mut dst,
    );
    let blocks = words(&dst)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| [c[0], c[1], c[2], c[3]])
        .collect();
    (interior, blocks, start, read)
}

/// The colour a texel resolves to, as `(endpoints, index)`. Two texels
/// with equal pairs decode to the identical colour by definition, so this
/// is the whole of the colour half without needing an RGB decoder.
fn colour_texel(blocks: &[[u32; 4]], x: usize, y: usize) -> (u32, u32) {
    let block = blocks[(y / 4) * TERRAIN_BLOCKS_PER_AXIS + (x / 4)];
    (block[2], (block[3] >> ((y % 4) * 8 + (x % 4) * 2)) & 3)
}

/// A texel's explicit 4-bit alpha.
fn alpha_texel(blocks: &[[u32; 4]], x: usize, y: usize) -> u32 {
    let block = blocks[(y / 4) * TERRAIN_BLOCKS_PER_AXIS + (x / 4)];
    (block[(y % 4) / 2] >> ((y % 2) * 16 + (x % 4) * 4)) & 0xF
}

#[test]
fn the_terrain_border_is_the_two_block_gutter_of_four_quadrants() {
    // Fails if the mask, the modulo-32 test or the axis split is wrong, which
    // would move the gutter and desynchronise the whole literal stream.
    let border: Vec<usize> = (0..TERRAIN_BLOCKS_PER_AXIS)
        .filter(|p| in_terrain_border(*p))
        .collect();
    assert_eq!(border, vec![0, 1, 30, 31, 32, 33, 62, 63]);

    let mut maps = BlockMaps::new(TERRAIN_BLOCKS);
    mark_terrain_borders(&mut maps, TERRAIN_BLOCKS);
    let claimed = (0..TERRAIN_BLOCKS)
        .filter(|i| maps.get(Half::Trailing, *i))
        .count();
    assert_eq!(
        claimed,
        TERRAIN_BLOCKS - TERRAIN_INTERIOR_PER_AXIS * TERRAIN_INTERIOR_PER_AXIS
    );
    assert_eq!(claimed, 960);
    // Both maps, not just the one the stages iterate: the literal fill
    // tests them separately and would otherwise spend words on the border.
    for index in 0..TERRAIN_BLOCKS {
        assert_eq!(
            maps.get(Half::Leading, index),
            maps.get(Half::Trailing, index),
            "block {index}"
        );
    }
}

#[test]
fn the_terrain_block_size_is_the_gated_formats_block_size() {
    // Fails if `TextureFormat::block_bytes` ever disagrees with the 16 the
    // terrain pass hard-codes, which would make the pass step by one number and
    // address words within a block by another.
    for format in [TextureFormat::Dxt2, TextureFormat::Dxt3] {
        assert!(terrain_gate_is_live(format, SUBCODE_TERRAIN, 256, 256));
        assert_eq!(usize::try_from(format.block_bytes()).unwrap_or(0), 16);
        assert_eq!(format.block_layout().block_bytes(), 16);
        assert_eq!(format.block_layout().trailing_offset(), 8);
    }
}

#[test]
fn the_terrain_pre_pass_spends_no_payload_word_on_the_border() {
    // Fails if the border set is wrong by even one block: the literal fill then
    // consumes a different number of words and the decode stops at the wrong
    // offset. This is the payload-budget check the module docs call the
    // format's only integrity signal, applied to the one stage that changes the
    // budget.
    let (_, payload) = terrain_fixture();
    assert_eq!(
        payload.len(),
        TERRAIN_INTERIOR_PER_AXIS * TERRAIN_INTERIOR_PER_AXIS * 16
    );
    let (_, _, start, read) = decoded_terrain();
    assert_eq!(start, 0, "no stage reads bits, so the literal starts at 0");
    assert_eq!(read, payload.len(), "residue must be zero");
}

#[test]
fn the_terrain_post_pass_leaves_every_interior_block_alone() {
    // Fails if the post-pass writes a block that is neither in a border row nor
    // a border column — which would also break the in-place walk, since
    // interior blocks are what it reads from.
    let (interior, blocks, _, _) = decoded_terrain();
    for index in 0..TERRAIN_BLOCKS {
        if terrain_border_block(index) {
            continue;
        }
        assert_eq!(blocks[index], interior[index], "block {index}");
    }
}

#[test]
fn terrain_border_is_a_mirror_of_the_interior() {
    // Fails on a wrong source block (`^ 3` on the wrong axis, or a clamp instead
    // of a reflection), on a missing within-block reversal, on a reversal applied
    // to the wrong word, and on a horizontal transform used where a vertical one
    // belongs. All of those still produce block-shaped output with a zero
    // residue, so nothing else here can see them.
    let (_, blocks, _, _) = decoded_terrain();
    let mut checked = 0usize;
    for y in 0..256usize {
        for x in 0..256usize {
            let (mx, my) = (mirror_texel(x), mirror_texel(y));
            if mx.is_none() && my.is_none() {
                continue;
            }
            let (sx, sy) = (mx.unwrap_or(x), my.unwrap_or(y));
            assert_eq!(
                colour_texel(&blocks, x, y),
                colour_texel(&blocks, sx, sy),
                "texel ({x}, {y}) should mirror ({sx}, {sy})"
            );
            checked += 1;
        }
    }
    // 960 border blocks of 16 texels: the assertion ran over all of them
    // rather than over an empty set.
    assert_eq!(checked, 960 * 16);
}

#[test]
fn terrain_alpha_reproduces_the_clients_second_word_defect() {
    // Fails if the horizontal mirror is "tidied up" to take the second alpha
    // word from the source's second alpha word. That would be a better mirror
    // and the wrong client. It also fails if the vertical mirror is wrong,
    // which the colour test above cannot distinguish for the alpha half.
    let (_, blocks, _, _) = decoded_terrain();
    for y in 0..256usize {
        for x in 0..256usize {
            let (mx, my) = (mirror_texel(x), mirror_texel(y));
            let here = alpha_texel(&blocks, x, y);
            let row = y % 4;
            match (mx, my) {
                (None, None) => {}
                // Vertical only: a correct mirror in both words.
                (None, Some(sy)) => {
                    assert_eq!(here, alpha_texel(&blocks, x, sy), "({x}, {y})");
                }
                // Horizontal only. Rows 0 and 1 mirror correctly. Rows 2
                // and 3 hold the SOURCE's rows 0 and 1 with no horizontal
                // reversal, i.e. the texel at the same offset within the
                // source block, two rows up.
                (Some(sx), None) => {
                    let expect = if row < 2 {
                        alpha_texel(&blocks, sx, y)
                    } else {
                        alpha_texel(&blocks, (sx / 4) * 4 + x % 4, y - 2)
                    };
                    assert_eq!(here, expect, "({x}, {y})");
                }
                // Both. Rows 2 and 3 are the correct doubly-mirrored
                // texels; rows 0 and 1 carry the source's rows 1 and 0
                // without the horizontal reversal.
                (Some(sx), Some(sy)) => {
                    let expect = if row < 2 {
                        alpha_texel(&blocks, (sx / 4) * 4 + x % 4, (sy / 4) * 4 + 1 - row)
                    } else {
                        alpha_texel(&blocks, sx, sy)
                    };
                    assert_eq!(here, expect, "({x}, {y})");
                }
            }
        }
    }
}

#[test]
fn the_two_mirror_words_are_involutions_and_reverse_what_they_claim() {
    // Fails if a mask or a shift in either mirror is wrong.
    for salt in 0..64usize {
        let v = splat(salt, 7, 9);
        assert_eq!(mirror_alpha_rows(mirror_alpha_rows(v)), v, "salt {salt}");
        assert_eq!(mirror_index_rows(mirror_index_rows(v)), v, "salt {salt}");
    }
    // Nibbles `3210` and `7654` become `0123` and `4567`, per 16-bit row.
    assert_eq!(mirror_alpha_rows(0x7654_3210), 0x4567_0123);
    // Each byte's four 2-bit indices reverse: `00_01_10_11` -> `11_10_01_00`.
    assert_eq!(mirror_index_rows(0x1B1B_1B1B), 0xE4E4_E4E4);
}

#[test]
fn a_closed_terrain_gate_decodes_as_if_the_bit_were_absent() {
    // Fails if the stage is driven off `blocks` or off `flags` alone rather
    // than off the level's dimensions. 512x128 is also 4,096 blocks, and retail
    // does not mirror it. It also fails on a half-run — a pre-pass without a
    // post-pass would claim the border and leave it unwritten.
    let (_, payload) = terrain_fixture();
    let decode = |flags: u32, width: u32, height: u32| {
        let mut dst = vec![0u8; TERRAIN_BLOCKS * 16];
        decode_level_into(
            TextureFormat::Dxt3,
            flags,
            &payload,
            TERRAIN_BLOCKS,
            width,
            height,
            &mut dst,
        );
        dst
    };
    let plain = decode(0, 512, 128);
    assert_eq!(decode(SUBCODE_TERRAIN, 512, 128), plain, "wrong dimensions");
    assert_eq!(decode(SUBCODE_TERRAIN, 256, 128), plain, "wrong height");
    assert_ne!(decode(SUBCODE_TERRAIN, 256, 256), plain, "the gated case");
}

/// Decodes texel 0 of a BC1-shaped block by the published rules, so the
/// encoder can be checked against something that is not itself.
fn decode_bc1_texel(block: [u32; 2], allow_three_colour: bool) -> (u32, u32, u32) {
    let c0 = block[0] & 0xFFFF;
    let c1 = block[0] >> 16;
    let index = block[1] & 3;
    let unpack = |c: u32| {
        let r = (c >> 11) & 0x1F;
        let g = (c >> 5) & 0x3F;
        let b = c & 0x1F;
        (
            (r << 3) | (r >> 2),
            (g << 2) | (g >> 4),
            (b << 3) | (b >> 2),
        )
    };
    let a = unpack(c0);
    let b = unpack(c1);
    let mix = |x: u32, y: u32, num: u32, den: u32| (x * (den - num) + y * num) / den;
    let three = allow_three_colour && c0 <= c1;
    match (index, three) {
        (0, _) => a,
        (1, _) => b,
        (2, false) => (
            mix(a.0, b.0, 1, 3),
            mix(a.1, b.1, 1, 3),
            mix(a.2, b.2, 1, 3),
        ),
        (2, true) => (
            mix(a.0, b.0, 1, 2),
            mix(a.1, b.1, 1, 2),
            mix(a.2, b.2, 1, 2),
        ),
        _ => (
            mix(a.0, b.0, 2, 3),
            mix(a.1, b.1, 2, 3),
            mix(a.2, b.2, 2, 3),
        ),
    }
}
