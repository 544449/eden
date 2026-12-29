//! The ATEX sub-code stages: the per-block predictor codec the ATEX decode
//! runs *before* the literal fill.
//!
//! A level record's `flags` word selects up to five stages. **Four of them**
//! decode a run-length-coded stream that writes **one constant block half**
//! into a run of blocks and marks them in a per-block bitmap; whatever no
//! stage claimed is then copied from the literal tail of the same payload.
//! Those four share one bit stream, one run-length prefix code, and one pair
//! of bitmaps, and they run in a fixed order.
//!
//! **The fifth, `0x10`, is a different shape** and reads no bits at all: it
//! claims a mirrored border before the others run and reconstructs it after
//! the literal fill. See "The terrain border stage".
//!
//! # The stages
//!
//! Each bit of `flags` is gated on the **format** as well as being selected by
//! `flags`; a bit whose format gate is closed consumes no bits and is simply
//! not run, which is why `flags` alone does not determine the bit stream.
//!
//! | bit | runs when the format is | reads first | writes | marks |
//! |---|---|---|---|---|
//! | `0x01` | `DXT1` | nothing | `[0xFFFF_FFFE, 0xFFFF_FFFF]` — a 3-colour block whose every index is 3, i.e. transparent black | both maps |
//! | `0x02` | `DXT2`, `DXT3` | 4 bits, `a` | `[a * 0x1111_1111; 2]` — an explicit-alpha half, every texel `a` | leading |
//! | `0x04` | `DXT4`, `DXT5`, `DXTA`, `DXTL` | 8 bits, `a` | `[a * 0x0101, 0]` — an interpolated-alpha half, both endpoints `a` and every index 0 | leading |
//! | `0x08` | anything with a trailing half (all but `DXTA`) | 24 bits, `RGB` | [`encode_solid_color`]`(0xFF00_0000 \| rgb, format == DXT1)` | trailing |
//! | `0x10` | `DXT2`/`DXT3` at exactly 256x256 | nothing | the mirrored border, from the interior | both maps, before every stage |
//!
//! A `0x10` bit on a level whose format or dimensions close the gate is ignored,
//! as the client ignores it. See [`terrain_gate_is_live`].
//!
//! # The terrain border stage
//!
//! `0x10` is not a run-length stage. It reads no bits, writes no constant and
//! does not share the symbol code; it is a **pair of passes around everything
//! else**, and it is the only stage whose two halves straddle the literal
//! fill.
//!
//! The gate admits only a 256x256 level, i.e. 64x64 blocks, and the border
//! positions along each axis are `{0, 1, 30, 31}` modulo 32 — so `{0, 1, 30,
//! 31, 32, 33, 62, 63}` over the 64-block axis. That is the outer two blocks of
//! the atlas and the two either side of its midline: a **2-block (8-texel)
//! mirrored gutter** around each of four 128x128 quadrants.
//!
//! Assumed: the four quadrants are four texture variations, and the gutter
//! exists so that bilinear filtering and the mip chain never bleed one
//! variation into its neighbour.
//!
//! Because the border is derivable, **the file does not store it**:
//!
//! 1. `mark_terrain_borders` claims all 960 border blocks in *both* maps
//!    before stage `0x01`. Every stage iterates `ITERATION_MAP` and
//!    `fill_literal` tests both maps, so nothing writes them and nothing
//!    spends a payload word on them. Eight of the 64 positions on each axis
//!    are border, so `64 * 64 - 56 * 56 == 960`.
//! 2. The four run-length stages and the literal fill run as usual, over the
//!    3,136 interior blocks.
//! 3. `fill_terrain_borders` reconstructs each border block from the
//!    interior block at `pos ^ 3` on each mirrored axis, mirroring the block's
//!    contents as it goes.
//!
//! The payload budget checks step 1: a border set that claims too few blocks
//! needs more literal words than the level has, and
//! [`AtexImage::decode_level_into`](super::AtexImage::decode_level_into)
//! reports the residue. It is one-sided: claiming too many blocks reads past
//! the payload, the literal reader substitutes zeros, and the residue is zero.
//!
//! The budget says nothing about step 3, which writes no payload word. The test
//! for that is geometric: the decoded image is symmetric about each gutter
//! boundary, so texel `x` equals texel `15 - x` in the left band and
//! correspondingly in the other three.
//!
//! The alpha half is not fully symmetric: the client's second-alpha-word defect
//! (see `fill_terrain_borders`) shows in the game's own terrain atlases, and
//! Eden reproduces it.
//!
//! # The shared machinery
//!
//! **The bit reader** (`BitReader`) is a 32-bit register machine, and the
//! wraparound is the specification rather than an accident. `v` always holds
//! the next 32 unconsumed bits, MSB-first; `next` holds `avail` more; the rest
//! is still in the payload. `read(n)` returns `v >> (32 - n)` and shifts `n`
//! fresh bits in from the bottom, loading one payload word only when
//! `avail < n`. `v` is **pre-loaded** with the payload's first word before the
//! first stage runs.
//!
//! **The run-length code**, decoded from `RUN_TABLE` and indexed by the top
//! six bits of `v`:
//!
//! | code | run |
//! |---|---|
//! | `1` | 1 |
//! | `01` | 18 |
//! | `00xxxx` | `17 - xxxx`, i.e. 2..=17 |
//!
//! After the run length comes the payload: one bit for stages `0x01`/`0x08`
//! (`0` skip, `1` write the constant), and a two-level code for stages
//! `0x02`/`0x04` (`0` skip, `10` write zeros, `11` write the constant).
//!
//! **The two bitmaps.** One marks blocks whose *leading* half is written, one
//! whose *trailing* half is written. Every stage iterates over blocks the
//! **trailing** map has not claimed, which is why stages `0x02` and `0x04`,
//! which mark only the leading map, iterate over every block. The literal fill
//! then writes each unmarked half.
//!
//! **Where the literal stream starts** is the one genuinely surprising part:
//! retail steps the payload cursor **back one word** after the last stage. It
//! is correct, not a bug — the reader always holds 32 unconsumed bits in `v`
//! plus `avail` in `next`, so it has loaded exactly one word more than the
//! bit stream needed, and the encoder pads the bit stream to a word boundary.
//! See `BitReader::literal_start`.
//!
//! # Allocation
//!
//! A level whose `flags` are zero allocates **nothing**: the bitmaps are
//! empty and every half is literal.
//!
//! A level with sub-codes allocates the two bitmaps as one
//! `Vec<u32>` of `2 * blocks.div_ceil(32)` words, i.e. at most
//! **`dst.len() / 32 + 8` bytes** — `blocks == dst.len() / block_bytes` and
//! `block_bytes >= 8`, so `8 * (blocks / 32 + 1) <= dst.len() / 32 + 8`. It is
//! bounded by the destination the *caller* already sized and already holds,
//! never by anything the file declares independently. At the parser's default
//! 8192px cap that is at most 2 MiB against a 64 MiB level.
//!
//! No loop here is bounded by a file-declared count: every run-length stage
//! advances its block index by at least one per symbol and stops at `blocks`,
//! so a stage runs at most `blocks` iterations however the bit stream is
//! corrupted, and a payload that runs out yields zero bits forever rather than
//! blocking. The two `0x10` passes are plain `0..blocks` walks that read no
//! stream at all, and both go through the same bounds-checked word accessors,
//! so a `blocks` that is not the 4,096 the gate implies mislocates blocks but
//! cannot leave the buffer.

// This module is bit-exact 32-bit arithmetic: `v << n`, `a * 0x1111_1111` and
// `12 - f` are the specification, and rewriting them as checked operations
// would change the decoded bytes rather than protect anything. Silenced once
// here with the reason, matching the precedent set in `eden-compat`'s
// `client_random.rs`.
//
// The exemption is deliberately NOT extended to buffer offsets: every index
// into `dst` or into a payload goes through `saturating_mul`/`saturating_add`
// and then through `get`/`get_mut`, so a wrapped offset cannot become an
// out-of-bounds access. `clippy::indexing_slicing` stays on to enforce that.
#![allow(clippy::arithmetic_side_effects)]

use super::format::{BlockLayout, TextureFormat, WORD_BYTES};

/// Blocks one bitmap word tracks.
const MAP_WORD_BITS: usize = 32;

/// Sub-code bit `0x01`: runs of transparent black, `DXT1` only.
pub const SUBCODE_TRANSPARENT: u32 = 0x01;

/// Sub-code bit `0x02`: runs of one constant 4-bit alpha, `DXT2`/`DXT3` only.
pub const SUBCODE_ALPHA4: u32 = 0x02;

/// Sub-code bit `0x04`: runs of one constant 8-bit alpha, `DXT4`/`DXT5`/
/// `DXTA`/`DXTL` only.
pub const SUBCODE_ALPHA8: u32 = 0x04;

/// Sub-code bit `0x08`: runs of one solid colour, every format with a
/// trailing (colour) half.
pub const SUBCODE_SOLID_COLOR: u32 = 0x08;

/// Sub-code bit `0x10`: the terrain atlas's mirrored-border pass, gated on
/// `DXT2`/`DXT3` at exactly 256x256.
///
/// Unlike the other four this is not a run-length stage and reads no bits. It
/// is a pair of passes around the rest of the decode: `mark_terrain_borders`
/// claims the border blocks before any stage runs, and
/// `fill_terrain_borders` reconstructs them from the interior after the
/// literal fill. See the module docs' "The terrain border stage" and
/// [`terrain_gate_is_live`].
pub const SUBCODE_TERRAIN: u32 = 0x10;

/// The one texel dimension stage [`SUBCODE_TERRAIN`] is gated on, both axes.
const TERRAIN_DIM: u32 = 256;

/// Which positions along a block axis [`SUBCODE_TERRAIN`] mirrors, as a bit
/// per position modulo 32: `{0, 1, 30, 31}`.
const TERRAIN_BORDERS: u32 = 0xC000_0003;

/// Blocks along each axis of the atlas [`SUBCODE_TERRAIN`] mirrors.
///
/// The gate admits only a 256x256 level, and `256 / 4 == 64`, so the grid is
/// fixed.
const TERRAIN_BLOCKS_PER_AXIS: usize = 64;

/// `log2(`[`TERRAIN_BLOCKS_PER_AXIS`]`)`: block index to block row.
const TERRAIN_ROW_SHIFT: u32 = 6;

/// Bytes in a block [`SUBCODE_TERRAIN`] mirrors.
///
/// The gate admits only `DXT2` and `DXT3`, both 16-byte blocks laid out as
/// two explicit-alpha words, then endpoints, then indices. It is a constant
/// here rather than the level's stride so the block **step** and the word
/// **offsets within** a block cannot disagree — they are the same number.
/// `the_terrain_block_size_is_the_gated_formats_block_size` ties it back to the
/// format table.
const TERRAIN_BLOCK_BYTES: usize = 16;

/// Whether a block row or column sits in the mirrored border.
///
/// The test is on `pos` **modulo 32** and the border set over the 64-block axis
/// is `{0, 1, 30, 31, 32, 33, 62, 63}` — the outer two blocks of the atlas and
/// the two either side of its midline. That is a 2-block, i.e. 8-texel, gutter
/// around each of the four 128x128 quadrants.
pub(super) const fn in_terrain_border(pos: usize) -> bool {
    (1u32 << (pos & 31)) & TERRAIN_BORDERS != 0
}

/// Reverses the four 4-bit texels within each 16-bit row of one `DXT2`/`DXT3`
/// explicit-alpha word: the horizontal mirror of two alpha rows.
const fn mirror_alpha_rows(v: u32) -> u32 {
    ((v >> 12) & 0x000f_000f)
        | ((v & 0x00f0_00f0) << 4)
        | ((v & 0x000f_000f) << 12)
        | ((v >> 4) & 0x00f0_00f0)
}

/// Reverses the four 2-bit indices within each byte of a block's index word:
/// the horizontal mirror of all four index rows at once.
///
/// One byte is one row of four texels, so a per-byte reversal is a per-row
/// reversal.
const fn mirror_index_rows(v: u32) -> u32 {
    ((v & 0x0303_0303) << 6)
        | ((v & 0x0c0c_0c0c) << 2)
        | ((v >> 2) & 0x0c0c_0c0c)
        | ((v >> 6) & 0x0303_0303)
}

/// The run-length prefix code (`1`, `01`, `00xxxx`; module docs) as a lookup.
///
/// 64 entries of two bytes, indexed by the **top six bits** of the bit
/// reader's accumulator: byte 0 is how many bits the code occupies, byte 1 is
/// the run length minus one. A window `i` of 32 or more starts with `1` (1 bit,
/// run 1); 16..=31 starts with `01` (2 bits, run 18); below 16 it is `00xxxx`
/// (6 bits, run `17 - i`). The decoder never consults more than the six bits
/// it indexes with, so this is a complete-prefix lookup, not a search.
const RUN_TABLE: [u8; 128] = run_table();

/// Builds [`RUN_TABLE`] from the prefix code.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "a const build of 64 entries; every value is below 18"
)]
const fn run_table() -> [u8; 128] {
    /// A window starting `1`, and one starting `01`.
    const ONE: usize = 32;
    const ZERO_ONE: usize = 16;
    /// The run of `01`, and the run `00xxxx` counts down from.
    const ZERO_ONE_RUN: u8 = 18;
    const LONGEST_SHORT_RUN: usize = 17;
    let mut out = [0; 128];
    let mut i = 0;
    while 2 * i < out.len() {
        let (bits, run) = if i >= ONE {
            (1, 1)
        } else if i >= ZERO_ONE {
            (2, ZERO_ONE_RUN)
        } else {
            (6, (LONGEST_SHORT_RUN - i) as u8)
        };
        out[2 * i] = bits;
        out[2 * i + 1] = run - 1;
        i += 1;
    }
    out
}

/// Whether a level would actually run [`SUBCODE_TERRAIN`], i.e. whether
/// retail's own gate on that bit is open.
///
/// The test is `(flags & 0x10) != 0 && width == 256 && height == 256 && (format
/// == DXT2 || format == DXT3)`. The dimensions are the **level's**, not the
/// file's, so level 1 of a 256x256 `DXT3` never runs it.
///
/// A `0x10` bit whose gate is closed is ignored, as the client ignores it.
#[must_use]
pub fn terrain_gate_is_live(format: TextureFormat, flags: u32, width: u32, height: u32) -> bool {
    flags & SUBCODE_TERRAIN != 0
        && width == TERRAIN_DIM
        && height == TERRAIN_DIM
        && matches!(format, TextureFormat::Dxt2 | TextureFormat::Dxt3)
}

/// Reads one 32-bit little-endian word at `offset`, or zero past the end.
///
/// Zero-on-exhaustion is retail's behaviour, not a convenience.
fn word_le(bytes: &[u8], offset: usize) -> u32 {
    let end = offset.saturating_add(WORD_BYTES);
    bytes
        .get(offset..end)
        .and_then(|b| <[u8; WORD_BYTES]>::try_from(b).ok())
        .map_or(0, u32::from_le_bytes)
}

/// Writes one 32-bit little-endian word at `offset`, dropping a write that
/// would not fit.
///
/// It cannot not fit: every offset is derived from a block index below
/// `blocks` and a stride that `blocks * stride == dst.len()` by construction.
/// The fallible form is used anyway so the invariant is enforced by the type
/// rather than argued for in a comment.
fn put_word_le(dst: &mut [u8], offset: usize, value: u32) {
    let end = offset.saturating_add(WORD_BYTES);
    if let Some(slot) = dst.get_mut(offset..end) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
}

/// The bit reader the four sub-code stages share.
///
/// All four stages share one stream.
struct BitReader<'a> {
    /// The level payload the stream is read from.
    payload: &'a [u8],
    /// Byte offset of the next word to load. Always a multiple of
    /// [`WORD_BYTES`].
    pos: usize,
    /// One past the last loadable word: the payload length rounded **down** to
    /// a whole word.
    end: usize,
    /// The next 32 unconsumed bits, MSB-first.
    v: u32,
    /// `avail` further unconsumed bits, left-aligned.
    next: u32,
    /// How many bits of [`Self::next`] are valid, `0..=31`.
    avail: u32,
}

impl<'a> BitReader<'a> {
    /// Opens the stream over a level payload.
    ///
    /// The first payload word is pre-loaded into `v`, which is why `avail`
    /// starts at zero and the reader is nevertheless immediately readable.
    /// A payload with no whole word leaves `v` zero and the stream already
    /// exhausted, as retail does.
    fn new(payload: &'a [u8]) -> Self {
        let end = payload.len() & !(WORD_BYTES - 1);
        let (v, pos) = if end == 0 {
            (0, 0)
        } else {
            (word_le(payload, 0), WORD_BYTES)
        };
        Self {
            payload,
            pos,
            end,
            v,
            next: 0,
            avail: 0,
        }
    }

    /// Consumes `n` bits and returns them, MSB-first, in the low `n` bits.
    ///
    /// `n` is `1..=31` in every real call (the code lengths are 1, 2 and 6;
    /// the constants are 4, 8 and 24). `n == 0` is a no-op and `n > 31`
    /// returns zero without consuming.
    fn read(&mut self, n: u32) -> u32 {
        if n == 0 || n > 31 {
            return 0;
        }
        let out = self.v >> (32 - n);
        // The bits already in `next` above `avail` are zero, so folding all
        // of `next >> (32 - n)` in is correct whether or not a word follows.
        let shifted = (self.v << n) | (self.next >> (32 - n));
        if self.avail < n {
            if self.pos < self.end {
                let word = word_le(self.payload, self.pos);
                self.pos = self.pos.saturating_add(WORD_BYTES);
                self.v = shifted | (word >> (self.avail + 32 - n));
                self.next = word << (n - self.avail);
                self.avail = self.avail + 32 - n;
            } else {
                self.v = shifted;
                self.next = 0;
                self.avail = 0;
            }
        } else {
            self.v = shifted;
            self.next <<= n;
            self.avail -= n;
        }
        out
    }

    /// The run-length symbol at the head of the stream: its run length, and
    /// whether the run is written or skipped.
    ///
    /// `two_level` picks the payload code: stages `0x01` and `0x08` read one
    /// bit (`0` skip, `1` write), stages `0x02` and `0x04` read a two-level
    /// code (`0` skip, `10` write value 1, `11` write value 2).
    fn run_symbol(&mut self, two_level: bool) -> (u32, usize) {
        let index = usize::try_from(self.v >> 26).unwrap_or(0);
        let bits = u32::from(RUN_TABLE.get(index * 2).copied().unwrap_or(1));
        let run = u32::from(RUN_TABLE.get(index * 2 + 1).copied().unwrap_or(0)) + 1;
        let _ = self.read(bits);
        let bit = |reader: &mut Self| usize::try_from(reader.read(1)).unwrap_or(0);
        let value = if two_level {
            if bit(self) == 0 { 0 } else { 1 + bit(self) }
        } else {
            bit(self)
        };
        (run, value)
    }

    /// Byte offset into the payload where the literal stream begins: one word
    /// back from the reader's position.
    ///
    /// Stepping back one word is **correct**, not an off-by-one. The reader's
    /// invariant is that `v` holds 32 unconsumed bits and `next` holds `avail`
    /// more, so after consuming `C` bits it has loaded `(C + 32 + avail) / 32`
    /// words — exactly one more than the `ceil(C / 32)` the bit stream
    /// occupies. The encoder pads the bit stream to a word boundary, so
    /// `pos - 4` lands on the first literal word for every `avail`.
    fn literal_start(&self) -> usize {
        self.pos.saturating_sub(WORD_BYTES)
    }
}

/// Which of a block's two halves a bitmap tracks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Half {
    /// The leading 8 bytes: the alpha half for `DXT2`..`DXT5` and `DXTA`.
    Leading,
    /// The trailing 8 bytes: the colour half.
    Trailing,
}

/// The two per-block "this half has been written" bitmaps.
///
/// One `Vec<u32>` holding both, split at [`Self::words`]. Empty means nothing is
/// claimed, which is what a literal level wants and costs no allocation.
struct BlockMaps {
    /// Words per map.
    words: usize,
    /// `2 * words` words: the leading map, then the trailing map.
    bits: Vec<u32>,
}

impl BlockMaps {
    /// The empty map: nothing claimed, nothing allocated.
    const fn empty() -> Self {
        Self {
            words: 0,
            bits: Vec::new(),
        }
    }

    /// Two zeroed maps covering `blocks` blocks.
    fn new(blocks: usize) -> Self {
        let words = blocks.div_ceil(MAP_WORD_BITS);
        Self {
            words,
            bits: vec![0; words.saturating_mul(2)],
        }
    }

    /// Index of the word holding block `index` of `half`, if it exists.
    fn slot(&self, half: Half, index: usize) -> Option<usize> {
        let base = match half {
            Half::Leading => 0,
            Half::Trailing => self.words,
        };
        base.checked_add(index >> 5)
    }

    /// Whether block `index`'s `half` has been written by a stage.
    fn get(&self, half: Half, index: usize) -> bool {
        let mask = 1u32 << (index & 31);
        self.slot(half, index)
            .and_then(|w| self.bits.get(w))
            .is_some_and(|word| word & mask != 0)
    }

    /// Marks block `index`'s `half` as written.
    fn set(&mut self, half: Half, index: usize) {
        let mask = 1u32 << (index & 31);
        if let Some(word) = self.slot(half, index).and_then(|w| self.bits.get_mut(w)) {
            *word |= mask;
        }
    }
}

/// The map every stage iterates over, whichever map it marks.
///
/// The block index advances over blocks the **trailing** map has not claimed,
/// even in the two stages that write and mark the *leading* half. It is not a
/// per-stage choice.
///
/// The consequence is worth having in mind: with no `0x01` and no `0x10` stage
/// having run, the trailing map is empty when stages `0x02` and `0x04` start,
/// so those two walk every block in order.
const ITERATION_MAP: Half = Half::Trailing;

/// Everything one stage needs beyond the shared reader and maps.
struct Stage {
    /// Byte offset of the half this stage writes, within a block.
    half_offset: usize,
    /// Whether the stage marks the leading map.
    marks_leading: bool,
    /// Whether the stage marks the trailing map.
    marks_trailing: bool,
    /// The block halves symbol values 1 and 2 write. Index 0 is the skip
    /// symbol and is never read.
    values: [[u32; 2]; 3],
    /// Whether the symbol payload is the two-level code.
    two_level: bool,
}

/// Runs one stage's run-length loop over `dst`.
///
/// This is the shape all four stages share: read a symbol, walk forward over
/// blocks [`ITERATION_MAP`] has not claimed, and either write the constant into
/// `run` of them or step over `run` of them; then skip any already-claimed
/// blocks so the next symbol starts on an unclaimed one.
fn run_stage(
    bits: &mut BitReader<'_>,
    maps: &mut BlockMaps,
    dst: &mut [u8],
    stride: usize,
    blocks: usize,
    stage: &Stage,
) {
    if blocks == 0 {
        return;
    }
    let mut index = 0usize;
    loop {
        let (mut run, value) = bits.run_symbol(stage.two_level);
        // The run body. The test is at the bottom, and `run` is decremented
        // only for unclaimed blocks.
        loop {
            if index == blocks {
                return;
            }
            if !maps.get(ITERATION_MAP, index) {
                if value != 0
                    && let Some(pair) = stage.values.get(value)
                {
                    let at = stage
                        .half_offset
                        .saturating_add(index.saturating_mul(stride));
                    put_word_le(dst, at, pair[0]);
                    put_word_le(dst, at.saturating_add(WORD_BYTES), pair[1]);
                    if stage.marks_leading {
                        maps.set(Half::Leading, index);
                    }
                    if stage.marks_trailing {
                        maps.set(Half::Trailing, index);
                    }
                }
                run -= 1;
            }
            index += 1;
            if run == 0 {
                break;
            }
        }
        // Advance to the next unclaimed block, or finish.
        loop {
            if index == blocks {
                return;
            }
            if !maps.get(ITERATION_MAP, index) {
                break;
            }
            index += 1;
        }
    }
}

/// Claims every block of the mirrored border in **both** maps, before any
/// stage runs.
///
/// Marking *both* maps is what makes the border blocks disappear from the
/// rest of the decode: [`ITERATION_MAP`] is the trailing map, so every stage
/// steps over them, and [`fill_literal`] tests both maps, so neither half
/// takes a literal word. The border therefore costs the file nothing and is
/// reconstructed entirely by [`fill_terrain_borders`].
fn mark_terrain_borders(maps: &mut BlockMaps, blocks: usize) {
    for index in 0..blocks {
        if in_terrain_border(index) || in_terrain_border(index >> TERRAIN_ROW_SHIFT) {
            maps.set(Half::Leading, index);
            maps.set(Half::Trailing, index);
        }
    }
}

/// Fills every half no stage claimed from the literal tail of the payload.
///
/// The two halves are filled in **different orders**, which is the non-obvious
/// part and the reason this is not a `memcpy`:
///
/// - the **leading** half is *interleaved* — both of a block's words, then the
///   next block's;
/// - the **trailing** half is *planar* — one pass writing every block's first
///   word, then a second pass writing every block's second word.
///
/// The leading half's words come first in the stream. A stream that runs out
/// yields zeros rather than failing, which is what retail does.
fn fill_literal(
    dst: &mut [u8],
    payload: &[u8],
    start: usize,
    layout: BlockLayout,
    stride: usize,
    blocks: usize,
    maps: &BlockMaps,
) -> usize {
    let end = payload.len() & !(WORD_BYTES - 1);
    let mut cursor = start.min(end);
    let take = |cursor: &mut usize| -> u32 {
        if *cursor >= end {
            return 0;
        }
        let word = word_le(payload, *cursor);
        *cursor = cursor.saturating_add(WORD_BYTES);
        word
    };

    if layout.leading {
        for index in 0..blocks {
            if maps.get(Half::Leading, index) {
                continue;
            }
            let at = index.saturating_mul(stride);
            let first = take(&mut cursor);
            put_word_le(dst, at, first);
            let second = take(&mut cursor);
            put_word_le(dst, at.saturating_add(WORD_BYTES), second);
        }
    }
    if layout.trailing {
        let base = layout.trailing_offset();
        for word in 0..2usize {
            let bump = base.saturating_add(word.saturating_mul(WORD_BYTES));
            for index in 0..blocks {
                if maps.get(Half::Trailing, index) {
                    continue;
                }
                let value = take(&mut cursor);
                put_word_le(
                    dst,
                    bump.saturating_add(index.saturating_mul(stride)),
                    value,
                );
            }
        }
    }
    cursor
}

/// Reconstructs every border block from the interior block it mirrors, in
/// place, after the literal fill.
///
/// A block is a border block if its column *or* its row is in
/// [`in_terrain_border`]; a block that is neither is left exactly as decoded.
/// The source is `pos ^ 3` on each mirrored axis, which reflects across the
/// gutter boundary: columns `{0, 1}` come from `{3, 2}` and `{30, 31}` from
/// `{29, 28}`. The source is itself outside the border, which makes the
/// in-place walk sound: a source block is never one this pass writes.
///
/// The content transform is the mirror itself, not a copy:
///
/// - horizontally, the alpha rows reverse ([`mirror_alpha_rows`]) and the
///   colour indices reverse within each row ([`mirror_index_rows`]);
/// - vertically, the two alpha words swap and each reverses its own two rows
///   (`rotate_right(16)`), and the index word's four rows reverse
///   (`swap_bytes`);
/// - the colour endpoints are position-independent and pass through untouched
///   under both.
///
/// # The second alpha word under a horizontal mirror
///
/// It is set to the **unmirrored first** alpha word, so alpha rows 2 and 3 of
/// a horizontally mirrored border block are rows 0 and 1 without the mirror.
/// Eden does this to draw what the game draws; the colour half is a correct
/// mirror, so only alpha is affected.
fn fill_terrain_borders(dst: &mut [u8], blocks: usize) {
    for index in 0..blocks {
        let column = index & (TERRAIN_BLOCKS_PER_AXIS - 1);
        let row = index >> TERRAIN_ROW_SHIFT;
        let mirror_x = in_terrain_border(column);
        let mirror_y = in_terrain_border(row);
        if !mirror_x && !mirror_y {
            continue;
        }

        let source_row = if mirror_y { row ^ 3 } else { row };
        let source_column = if mirror_x { column ^ 3 } else { column };
        let source = source_row
            .saturating_mul(TERRAIN_BLOCKS_PER_AXIS)
            .saturating_add(source_column)
            .saturating_mul(TERRAIN_BLOCK_BYTES);

        let mut alpha0 = word_le(dst, source);
        let mut alpha1 = word_le(dst, source.saturating_add(WORD_BYTES));
        let colour = word_le(dst, source.saturating_add(2 * WORD_BYTES));
        let mut indices = word_le(dst, source.saturating_add(3 * WORD_BYTES));

        if mirror_x {
            // DELIBERATE: do not repair it. The second alpha word becomes the
            // UNMIRRORED first one, as the game draws it. The assignment order is
            // load-bearing.
            alpha1 = alpha0;
            alpha0 = mirror_alpha_rows(alpha0);
            indices = mirror_index_rows(indices);
        }
        if mirror_y {
            // Rows 0,1 and rows 2,3 swap words, and each word reverses its
            // own two rows; the index word's four rows are four bytes.
            (alpha0, alpha1) = (alpha1.rotate_right(16), alpha0.rotate_right(16));
            indices = indices.swap_bytes();
        }

        let at = index.saturating_mul(TERRAIN_BLOCK_BYTES);
        put_word_le(dst, at, alpha0);
        put_word_le(dst, at.saturating_add(WORD_BYTES), alpha1);
        put_word_le(dst, at.saturating_add(2 * WORD_BYTES), colour);
        put_word_le(dst, at.saturating_add(3 * WORD_BYTES), indices);
    }
}

/// Decodes one level's payload into `dst`, returning `(where the literal
/// stream began, one past the last word the decode read)` as byte offsets into
/// `payload`.
///
/// `dst` must be exactly `blocks * format.block_bytes()` long; the caller
/// checks that. `width` and `height` are the **level's**, not the file's:
/// [`terrain_gate_is_live`] needs them, and they cannot be inferred from
/// `blocks`, since a 256x256 `DXT3` level is 4,096 blocks and so is a 512x128
/// one — the gate admits the first and refuses the second.
///
/// Runs the format-gated stages in retail's order, then the literal fill.
///
/// The returned offset is what makes a desynchronised decode *detectable*.
/// The format carries no checksum and no per-block length, so a wrong code
/// length or a wrong format gate produces plausible blocks rather than an
/// error — but the encoder sizes each payload to exactly the literal words the
/// stages leave unclaimed, so a decode that claims too few blocks runs out of
/// payload and finishes short.
///
/// **The signal is one-sided.** A decode that claims too *many* blocks reads
/// past the payload, and the literal reader substitutes zeros rather than
/// advancing, so it finishes at exactly the right offset with wrong pixels.
/// The budget check passes such a decode. See
/// [`AtexImage::decode_level_into`](super::AtexImage::decode_level_into).
pub(super) fn decode_level_into(
    format: TextureFormat,
    flags: u32,
    payload: &[u8],
    blocks: usize,
    width: u32,
    height: u32,
    dst: &mut [u8],
) -> (usize, usize) {
    let terrain = terrain_gate_is_live(format, flags, width, height);
    decode(format, flags, payload, blocks, terrain, dst)
}

/// The decode itself. `terrain` is the already-evaluated
/// [`terrain_gate_is_live`].
fn decode(
    format: TextureFormat,
    flags: u32,
    payload: &[u8],
    blocks: usize,
    terrain: bool,
    dst: &mut [u8],
) -> (usize, usize) {
    let layout = format.block_layout();
    let stride = layout.block_bytes();
    let trailing = layout.trailing_offset();

    if flags == 0 {
        return (
            0,
            fill_literal(dst, payload, 0, layout, stride, blocks, &BlockMaps::empty()),
        );
    }

    let mut bits = BitReader::new(payload);
    let mut maps = BlockMaps::new(blocks);

    // `0x10`, first half. Claiming the border before anything else runs is
    // what keeps it out of the bit stream and out of the literal fill.
    if terrain {
        mark_terrain_borders(&mut maps, blocks);
    }

    // `0x01`. `DXT1` only: the class test is "has a trailing half, has no
    // leading half, and is not DXTL", and `DXT1` is the only format that
    // passes it. The constant is a 3-colour block (`c0 == 0xfffe < c1 ==
    // 0xffff`) whose sixteen indices are all 3, i.e. transparent black.
    if flags & SUBCODE_TRANSPARENT != 0 && format == TextureFormat::Dxt1 {
        run_stage(
            &mut bits,
            &mut maps,
            dst,
            stride,
            blocks,
            &Stage {
                half_offset: trailing,
                marks_leading: true,
                marks_trailing: true,
                values: [[0, 0], [0xFFFF_FFFE, 0xFFFF_FFFF], [0, 0]],
                two_level: false,
            },
        );
    }

    // `0x02`. Four bits of alpha, splatted across an explicit-alpha half.
    if flags & SUBCODE_ALPHA4 != 0 && matches!(format, TextureFormat::Dxt2 | TextureFormat::Dxt3) {
        let alpha = bits.read(4) * 0x1111_1111;
        run_stage(
            &mut bits,
            &mut maps,
            dst,
            stride,
            blocks,
            &Stage {
                half_offset: 0,
                marks_leading: true,
                marks_trailing: false,
                values: [[0, 0], [0, 0], [alpha, alpha]],
                two_level: true,
            },
        );
    }

    // `0x04`. Eight bits of alpha as both endpoints of an interpolated-alpha
    // half, with every index 0.
    if flags & SUBCODE_ALPHA8 != 0
        && matches!(
            format,
            TextureFormat::Dxt4 | TextureFormat::Dxt5 | TextureFormat::Dxta | TextureFormat::Dxtl
        )
    {
        let alpha = bits.read(8) * 0x0101;
        run_stage(
            &mut bits,
            &mut maps,
            dst,
            stride,
            blocks,
            &Stage {
                half_offset: 0,
                marks_leading: true,
                marks_trailing: false,
                values: [[0, 0], [0, 0], [alpha, 0]],
                two_level: true,
            },
        );
    }

    // `0x08`. Every format whose class has a trailing half, i.e. all but
    // `DXTA`. Twenty-four bits of RGB, encoded as a block by the client's own
    // solid-colour encoder.
    if flags & SUBCODE_SOLID_COLOR != 0 && layout.trailing {
        let rgb = bits.read(24);
        let block = encode_solid_color(0xFF00_0000 | rgb, format == TextureFormat::Dxt1);
        run_stage(
            &mut bits,
            &mut maps,
            dst,
            stride,
            blocks,
            &Stage {
                half_offset: trailing,
                marks_leading: false,
                marks_trailing: true,
                values: [[0, 0], block, [0, 0]],
                two_level: false,
            },
        );
    }

    let literal_start = bits.literal_start();
    let read = fill_literal(dst, payload, literal_start, layout, stride, blocks, &maps);

    // `0x10`, second half. After the literal fill, and reading blocks the
    // literal fill has just written — which is why it cannot be folded into
    // the pre-pass.
    if terrain {
        fill_terrain_borders(dst, blocks);
    }

    (literal_start, read)
}

/// Quantises one channel of a solid colour down to the `RGB565` endpoint at
/// or below it.
///
/// Returns that endpoint and the residual, measured in **twelfths of the gap**
/// to the next endpoint up. `bits` is 5 for red and blue, 6 for green.
///
/// `biased = v - (v >> bits)`, `low = biased >> (8 - bits)`, and the endpoint
/// expands back to eight bits as `(biased >> bits) + (low << (8 - bits))`, which
/// is the usual `(low << (8 - bits)) | (low >> (2 * bits - 8))`.
///
/// The gap is never zero (it is 8 for a 5-bit channel and 4 for a 6-bit one,
/// give or take the expansion's low bits) and the residual never exceeds 12.
/// Both are proved by exhaustion in `solid_color_arithmetic_never_wraps`;
/// [`u32::checked_div`] is used anyway so a future edit cannot turn a wrong
/// derivation into a panic.
#[allow(
    clippy::integer_division,
    reason = "the twelfths are integer by construction; this is a bit-exact port"
)]
fn quantise(value: u32, bits: u32) -> (u32, u32) {
    let drop = 8 - bits;
    let biased = value - (value >> bits);
    let low = biased >> drop;
    let expanded = (biased >> bits) + (low << drop);
    let gap = ((low + 1) >> (bits - drop)) + ((low + 1) << drop) - expanded;
    let residual = value
        .saturating_sub(expanded)
        .saturating_mul(12)
        .checked_div(gap)
        .unwrap_or(0);
    (low, residual)
}

/// Picks one channel's two block endpoints from its residual: whether each of
/// the two sits at the low quantum or the one above it.
///
/// The four cases are `0..=1`, `2..=5`, `6..=9` and `10..=12`, and the asymmetry
/// between the middle two — `(low, low + 1)` against `(low + 1, low)` — is what lets
/// the block's single shared index run in either direction.
const fn endpoints(frac: u32, low: u32) -> (u32, u32) {
    match frac {
        0..=1 => (low, low),
        2..=5 => (low, low.saturating_add(1)),
        6..=9 => (low.saturating_add(1), low),
        _ => (low.saturating_add(1), low.saturating_add(1)),
    }
}

/// Encodes one solid `0xAARRGGBB` colour as a `DXT1`-shaped colour block:
/// two `RGB565` endpoints and a `u32` of sixteen identical 2-bit indices.
///
/// The solid-colour block encoder, used only by stage `0x08`. Alpha is
/// ignored — the caller passes `0xFF00_0000 | rgb`.
///
/// The algorithm, per channel: quantise down to the enclosing `RGB565`
/// endpoint, measure the residual as a twelfth `f` of the gap to the next
/// endpoint, and pick whether each of the two block endpoints sits at the low
/// or the high quantum. The block's single index is then the average `f` over
/// the channels that actually straddle, mapped to `{0, 1/3, 2/3, 1}`.
///
/// `dxt1` selects the 3-colour mode: when the colour lands near the midpoint —
/// or when it is exactly representable — a `c0 <= c1` block with index 2 gives
/// the exact half-way interpolant, which is closer than either third. For a
/// format with its own alpha half the 3-colour mode is unavailable (index 3
/// would be transparent), so an exactly-representable colour is instead nudged
/// to two distinct endpoints.
///
/// Every division here is integer by construction and every subtraction is
/// proved non-wrapping by exhaustion over all 256 values per channel —
/// `solid_color_arithmetic_never_wraps` sweeps the whole domain.
#[must_use]
pub fn encode_solid_color(argb: u32, dxt1: bool) -> [u32; 2] {
    let (low_b, frac_b) = quantise(argb & 0xFF, 5);
    let (low_g, frac_g) = quantise((argb >> 8) & 0xFF, 6);
    let (low_r, frac_r) = quantise((argb >> 16) & 0xFF, 5);

    let (a_b, b_b) = endpoints(frac_b, low_b);
    let (a_g, b_g) = endpoints(frac_g, low_g);
    let (a_r, b_r) = endpoints(frac_r, low_r);

    let mut colour_a = ((a_r << 6 | a_g) << 5) | a_b;
    let mut colour_b = ((b_r << 6 | b_g) << 5) | b_b;

    // Average the residual over the channels whose endpoints actually differ,
    // measured from endpoint A toward endpoint B.
    let mut straddling = 0u32;
    let mut sum = 0u32;
    for (a, b, low, frac) in [
        (a_b, b_b, low_b, frac_b),
        (a_g, b_g, low_g, frac_g),
        (a_r, b_r, low_r, frac_r),
    ] {
        if a != b {
            sum += if a == low { frac } else { 12 - frac };
            straddling += 1;
        }
    }
    if straddling != 0 {
        sum = (sum + (straddling >> 1))
            .checked_div(straddling)
            .unwrap_or(0);
    }

    let three_colour = dxt1 && (sum == 5 || sum == 6 || straddling == 0);
    if straddling == 0 && !three_colour {
        // Exactly representable, but a 4-colour block needs `c0 > c1`, so the
        // endpoints must differ. Nudge one and move the index to match.
        if colour_b == 0xFFFF {
            sum = 12;
            colour_a -= 1;
        } else {
            sum = 0;
            colour_b += 1;
        }
    }

    // The block's mode decides the endpoint order: 3-colour needs
    // `c0 <= c1`, 4-colour needs `c0 > c1`. Swapping them reverses the
    // direction the shared index runs in, hence `12 - sum`.
    let (c0, c1) = if three_colour == (colour_a <= colour_b) {
        (colour_a, colour_b)
    } else {
        sum = 12 - sum;
        (colour_b, colour_a)
    };

    let index: u32 = if three_colour {
        2
    } else {
        match sum {
            0..=1 => 0,
            2..=5 => 2,
            6..=9 => 3,
            _ => 1,
        }
    };
    let mut pattern = (index * 4) | index;
    pattern = (pattern << 4) | pattern;
    pattern = (pattern << 8) | pattern;
    [(c1 << 16) | c0, (pattern << 16) | pattern]
}

#[cfg(test)]
mod tests;
