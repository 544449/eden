//! The ATEX **writer**: already-encoded DXT levels packed into an ATEX file,
//! the inverse of [`super::subcode`]'s stages.

//!
//! Lossless: pixels never depend on it, only byte identity with the archive
//! does. Per level the four run-length stages run in the client's order,
//! each only when it saves words, then the bit stream is flushed and the
//! unclaimed halves follow as literals.
//!
//! # Untrusted input
//!
//! The levels are Eden's own encoder output (or a decoded file); a level
//! shorter than its dimensions imply is padded with zero blocks, never read
//! past. Allocation is bounded by the levels given: the output never exceeds
//! `12 + Σ (8 + level bytes)`.

// Block, word and bit counts below are bounded by a level's block count
// (at most (8192 / 4)² at the parser's cap) and by 32-bit register shifts
// whose amounts are kept below 32; the arithmetic is the client's 32-bit
// integer arithmetic. Indexing goes through `get` except into the fixed tables,
// whose indices are bounded by the run length (1..=18) and the class (0..=2).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "the client's 32-bit arithmetic and bounded block counts, see the comment above; the palette's integer thirds and fifths"
)]

use super::format::TextureFormat;
use super::subcode::{
    SUBCODE_ALPHA4, SUBCODE_ALPHA8, SUBCODE_SOLID_COLOR, SUBCODE_TERRAIN, SUBCODE_TRANSPARENT,
    encode_solid_color,
};

/// The longest run a symbol carries.
const MAX_RUN: usize = 18;
/// The client's run-code table: per run length `1..=18`, the code's `(bits, code)`.
const RUN_CODES: [(u32, u32); MAX_RUN] = [
    (1, 1),
    (6, 15),
    (6, 14),
    (6, 13),
    (6, 12),
    (6, 11),
    (6, 10),
    (6, 9),
    (6, 8),
    (6, 7),
    (6, 6),
    (6, 5),
    (6, 4),
    (6, 3),
    (6, 2),
    (6, 1),
    (6, 0),
    (2, 1),
];
/// The client's two payload tables: the two-level payload per class
/// (`0` skip, `10` zeros, `11` the constant).
const TWO_LEVEL: [(u32, u32); 3] = [(1, 0), (2, 2), (2, 3)];
/// The eight index words of an interpolated-alpha half whose sixteen 3-bit
/// indices are all equal.
const UNIFORM_ALPHA_INDICES: [u32; 8] = [
    0,
    0x2492_4924,
    0x4924_9249,
    0x6db6_db6d,
    0x9249_2492,
    0xb6db_6db6,
    0xdb6d_b6db,
    0xffff_ffff,
];
/// The four colour index words with all sixteen indices equal.
const UNIFORM_COLOUR_INDICES: [u32; 4] = [0, 0x5555_5555, 0xaaaa_aaaa, 0xffff_ffff];

/// `MSB`-first into `u32` words; a full word is written on the next write.
struct BitWriter {
    words: Vec<u32>,
    acc: u32,
    avail: u32,
}

impl BitWriter {
    const fn new() -> Self {
        Self {
            words: Vec::new(),
            acc: 0,
            avail: 32,
        }
    }

    /// Appends the low `n` (`1..=24`) bits of `v`.
    fn write(&mut self, n: u32, v: u32) {
        if self.avail < n {
            self.words.push(self.acc | v >> (n - self.avail));
            self.avail = self.avail + 32 - n;
            self.acc = v << self.avail;
        } else {
            self.avail -= n;
            self.acc |= v.checked_shl(self.avail).unwrap_or(0);
        }
    }

    /// Pads to a word boundary.
    fn flush(&mut self) {
        if self.avail != 32 {
            self.words.push(self.acc);
            self.acc = 0;
            self.avail = 32;
        }
    }
}

/// Which half a stage's classes are written with.
#[derive(Clone, Copy)]
enum Payload {
    /// `0` skip, `1` take (`0x01`, `0x08`).
    OneBit,
    /// [`TWO_LEVEL`] (`0x02`, `0x04`).
    TwoLevel,
}

/// The block classes of one stage over the blocks it iterates, in order.
/// Returns `(bits, words saved)`: the cost of coding them after a
/// `constant`-bit header, and two words per non-skip block.
fn cost(classes: &[u8], constant: u32, payload: Payload) -> (u32, u32) {
    let mut bits = constant;
    for (len, class) in runs(classes) {
        let code = RUN_CODES.get(len - 1).map_or(0, |c| c.0);
        bits += code
            + match payload {
                Payload::OneBit => 1,
                Payload::TwoLevel => u32::from(class != 0) + 1,
            };
    }
    let taken = classes.iter().filter(|&&c| c != 0).count();
    (
        bits,
        u32::try_from(taken).unwrap_or(u32::MAX).saturating_mul(2),
    )
}

/// Consecutive equal classes, at most [`MAX_RUN`] each: `(length, class)`.
fn runs(classes: &[u8]) -> Vec<(usize, u8)> {
    let mut out: Vec<(usize, u8)> = Vec::new();
    for &class in classes {
        match out.last_mut() {
            Some((len, c)) if *c == class && *len < MAX_RUN => *len += 1,
            _ => out.push((1, class)),
        }
    }
    out
}

/// Writes the runs.
fn emit(bits: &mut BitWriter, classes: &[u8], payload: Payload) {
    for (len, class) in runs(classes) {
        if let Some(&(n, code)) = RUN_CODES.get(len - 1) {
            bits.write(n, code);
        }
        match payload {
            Payload::OneBit => bits.write(1, u32::from(class)),
            Payload::TwoLevel => {
                if let Some(&(n, code)) = TWO_LEVEL.get(usize::from(class)) {
                    bits.write(n, code);
                }
            }
        }
    }
}

/// The two claim maps, one flag per block.
struct Maps {
    leading: Vec<bool>,
    trailing: Vec<bool>,
}

/// One level's blocks and how to reach a block's words.
struct Level<'a> {
    blocks: &'a [u8],
    count: usize,
    stride: usize,
    /// Byte offset of the colour half.
    colour: usize,
}

impl Level<'_> {
    fn word(&self, block: usize, offset: usize) -> u32 {
        let at = block * self.stride + offset;
        self.blocks
            .get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map_or(0, u32::from_le_bytes)
    }
}

/// A stage: classify the blocks `test` leaves unclaimed, keep it when it
/// saves words, then mark the taken blocks.
fn stage(
    bits: &mut BitWriter,
    unclaimed: &[bool],
    constant: (u32, u32),
    payload: Payload,
    classify: &dyn Fn(usize) -> u8,
) -> Option<Vec<usize>> {
    let iterated: Vec<usize> = (0..unclaimed.len())
        .filter(|&i| !unclaimed.get(i).copied().unwrap_or(true))
        .collect();
    let classes: Vec<u8> = iterated.iter().map(|&i| classify(i)).collect();
    let (cost, saved) = cost(&classes, constant.0, payload);
    if cost >= saved.saturating_mul(32) {
        return None;
    }
    if constant.0 != 0 {
        bits.write(constant.0, constant.1);
    }
    emit(bits, &classes, payload);
    Some(
        iterated
            .into_iter()
            .zip(classes)
            .filter(|&(_, c)| c != 0)
            .map(|(i, _)| i)
            .collect(),
    )
}

/// The solid-colour extract: the `0xAARRGGBB` of the
/// palette entry texel 0 of a colour half uses; a 3-colour block's index 3
/// has alpha 0.
pub fn extract_solid_color(endpoints: u32, indices: u32) -> u32 {
    let five = |v: u32| (v << 3) | (v >> 2);
    let six = |v: u32| (v << 2) | (v >> 4);
    let rgb = |c: u32| [five(c & 0x1f), six((c >> 5) & 0x3f), five((c >> 11) & 0x1f)];
    let (c0, c1) = (endpoints & 0xffff, endpoints >> 16);
    let (a, b) = (rgb(c0), rgb(c1));
    let pack = |p: [u32; 3], alpha: u32| p[0] | p[1] << 8 | p[2] << 16 | alpha << 24;
    let mix = |wa: u32, wb: u32, div: u32, add: u32| {
        [0, 1, 2].map(|i| {
            (wa * a.get(i).copied().unwrap_or(0) + wb * b.get(i).copied().unwrap_or(0) + add)
                .checked_div(div)
                .unwrap_or(0)
        })
    };
    match indices & 3 {
        0 => pack(a, 0xff),
        1 => pack(b, 0xff),
        2 if c1 < c0 => pack(mix(2, 1, 3, 1), 0xff),
        3 if c1 < c0 => pack(mix(1, 2, 3, 1), 0xff),
        2 => pack(mix(1, 1, 2, 1), 0xff),
        _ => pack(mix(1, 1, 2, 1), 0),
    }
}

/// How many times the solid-colour stage re-encodes its mode looking for a
/// fixed point. `extract ∘ encode` maps a finite set into itself, so an
/// unbounded walk could cycle forever on a served texture; every colour
/// reaches its fixed point well inside this bound.
const SOLID_COLOR_STEPS: usize = 8;

/// `mode`'s fixed point through the solid-colour encoder, walked at most
/// [`SOLID_COLOR_STEPS`] times.
fn solid_color_fixed_point(mode: u32, dxt1: bool) -> u32 {
    let mut fixed = mode;
    for _ in 0..SOLID_COLOR_STEPS {
        let [e, ix] = encode_solid_color(fixed, dxt1);
        let next = extract_solid_color(e, ix);
        if next == fixed {
            break;
        }
        fixed = next;
    }
    fixed
}

/// The value an interpolated-alpha half with all sixteen indices equal
/// decodes to, or `None` when the indices differ. Code 6 of the 6-value
/// mode (zero) reads as 0.
fn uniform_alpha(word0: u32, word1: u32) -> Option<u32> {
    if !UNIFORM_ALPHA_INDICES.contains(&word1) || (word0 >> 16) != ((word1 >> 8) & 0xffff) {
        return None;
    }
    let (a0, a1, k) = (word0 & 0xff, (word0 >> 8) & 0xff, (word0 >> 16) & 7);
    Some(match k {
        0 => a0,
        1 => a1,
        _ if a1 < a0 => ((8 - k) * a0 + (k - 1) * a1 + 3) / 7,
        6 => 0,
        7 => 0xff,
        _ => ((6 - k) * a0 + (k - 1) * a1 + 2) / 5,
    })
}

/// Encodes one level: `(flags, payload words)`.
#[allow(
    clippy::too_many_lines,
    reason = "one level: the four stages in order, then the literals"
)]
fn encode_level(format: TextureFormat, level: &Level<'_>, terrain: bool) -> (u32, Vec<u32>) {
    let layout = format.block_layout();
    let mut maps = Maps {
        leading: vec![false; level.count],
        trailing: vec![false; level.count],
    };
    let mut bits = BitWriter::new();
    let mut flags = 0;

    // `0x10`: the terrain borders, both halves
    // claimed for the decoder to mirror back; no bits.
    if terrain {
        flags |= SUBCODE_TERRAIN;
        for i in 0..level.count {
            if super::subcode::in_terrain_border(i & 63)
                || super::subcode::in_terrain_border(i >> 6)
            {
                mark(&mut maps.leading, i);
                mark(&mut maps.trailing, i);
            }
        }
    }

    // `0x01`: a colour half, no leading half, not DXTL — DXT1.
    if format == TextureFormat::Dxt1 {
        let classify = |i: usize| {
            let e = level.word(i, level.colour);
            u8::from(level.word(i, level.colour + 4) == u32::MAX && (e & 0xffff) <= (e >> 16))
        };
        if let Some(taken) = stage(
            &mut bits,
            &maps.trailing,
            (0, 0),
            Payload::OneBit,
            &classify,
        ) {
            flags |= SUBCODE_TRANSPARENT;
            for i in taken {
                mark(&mut maps.leading, i);
                mark(&mut maps.trailing, i);
            }
        }
    }
    // `0x02`: DXT2/DXT3, the bytes of the explicit-alpha half all equal.
    if matches!(format, TextureFormat::Dxt2 | TextureFormat::Dxt3) {
        let constant = |i: usize| {
            let (w0, w1) = (level.word(i, 0), level.word(i, 4));
            (w0 == w1 && w0 >> 16 == w0 & 0xffff && (w0 >> 8) & 0xff == w0 & 0xff)
                .then_some(w0 & 0xf)
        };
        let mode = mode_of(
            (0..level.count)
                .filter(|&i| !maps.leading.get(i).copied().unwrap_or(true))
                .filter_map(constant)
                .filter(|&a| a != 0),
            16,
        );
        let classify = |i: usize| match constant(i) {
            Some(0) => 1,
            Some(a) if a == mode => 2,
            _ => 0,
        };
        if let Some(taken) = stage(
            &mut bits,
            &maps.leading,
            (4, mode),
            Payload::TwoLevel,
            &classify,
        ) {
            flags |= SUBCODE_ALPHA4;
            for i in taken {
                mark(&mut maps.leading, i);
            }
        }
    }
    // `0x04`: DXT4/DXT5/DXTA/DXTL, an interpolated-alpha half of one value.
    if matches!(
        format,
        TextureFormat::Dxt4 | TextureFormat::Dxt5 | TextureFormat::Dxta | TextureFormat::Dxtl
    ) {
        let value = |i: usize| uniform_alpha(level.word(i, 0), level.word(i, 4));
        let mode = mode_of(
            (0..level.count)
                .filter(|&i| !maps.leading.get(i).copied().unwrap_or(true))
                .filter_map(value)
                .filter(|&a| a != 0),
            256,
        );
        let classify = |i: usize| match value(i) {
            Some(0) => 1,
            Some(a) if a == mode => 2,
            _ => 0,
        };
        if let Some(taken) = stage(
            &mut bits,
            &maps.leading,
            (8, mode),
            Payload::TwoLevel,
            &classify,
        ) {
            flags |= SUBCODE_ALPHA8;
            for i in taken {
                mark(&mut maps.leading, i);
            }
        }
    }
    // `0x08`: every format with a colour half, a colour half of one colour.
    if layout.trailing {
        let colour = |i: usize| {
            let indices = level.word(i, level.colour + 4);
            if !UNIFORM_COLOUR_INDICES.contains(&indices) {
                return None;
            }
            let c = extract_solid_color(level.word(i, level.colour), indices);
            (c >> 24 != 0).then_some(c)
        };
        let mut candidates: Vec<u32> = (0..level.count)
            .filter(|&i| !maps.trailing.get(i).copied().unwrap_or(true))
            .filter_map(colour)
            .collect();
        candidates.sort_unstable();
        let mode = sorted_mode(&candidates);
        let classify = |i: usize| u8::from(colour(i) == Some(mode));
        let dxt1 = format == TextureFormat::Dxt1;
        // The constant is the mode's fixed point through the solid-colour
        // encoder; the blocks taken are those of the mode itself.
        let fixed = solid_color_fixed_point(mode, dxt1);
        if let Some(taken) = stage(
            &mut bits,
            &maps.trailing,
            (24, fixed & 0x00ff_ffff),
            Payload::OneBit,
            &classify,
        ) {
            flags |= SUBCODE_SOLID_COLOR;
            for i in taken {
                mark(&mut maps.trailing, i);
            }
        }
    }
    if flags != 0 {
        bits.flush();
    }
    let mut words = bits.words;
    if layout.leading {
        for i in 0..level.count {
            if !maps.leading.get(i).copied().unwrap_or(false) {
                words.push(level.word(i, 0));
                words.push(level.word(i, 4));
            }
        }
    }
    if layout.trailing {
        for half in [0, 4] {
            for i in 0..level.count {
                if !maps.trailing.get(i).copied().unwrap_or(false) {
                    words.push(level.word(i, level.colour + half));
                }
            }
        }
    }
    (flags, words)
}

fn mark(map: &mut [bool], i: usize) {
    if let Some(m) = map.get_mut(i) {
        *m = true;
    }
}

/// The histogram mode: the first value, in block order, whose count passes
/// the running maximum (strict); 0 when there is none.
fn mode_of(values: impl Iterator<Item = u32>, size: usize) -> u32 {
    let mut counts = vec![0u32; size];
    let (mut best, mut mode) = (0, 0);
    for v in values {
        if let Some(c) = counts.get_mut(usize::try_from(v).unwrap_or(usize::MAX)) {
            *c += 1;
            if best < *c {
                best = *c;
                mode = v;
            }
        }
    }
    mode
}

/// The smallest value among the most frequent of a sorted list (strict
/// `>` over runs); 0 when empty.
fn sorted_mode(sorted: &[u32]) -> u32 {
    let (mut best, mut mode) = (0usize, 0u32);
    let mut i = 0;
    while let Some(&v) = sorted.get(i) {
        let run = sorted
            .get(i..)
            .map_or(0, |s| s.iter().take_while(|&&w| w == v).count());
        if best < run {
            best = run;
            mode = v;
        }
        i += run.max(1);
    }
    mode
}

/// Encodes `ATEX`: the 12-byte header, then per level `u32 bytes`, `u32 flags`,
/// the bit stream and the literals. `levels` are the client's in-memory blocks
/// per level, level 0 first, as
/// [`AtexImage::decode_level_into`](super::AtexImage::decode_level_into)
/// produces them.
#[must_use]
pub fn encode_atex(format: TextureFormat, width: u16, height: u16, levels: &[&[u8]]) -> Vec<u8> {
    encode(super::ATEX_MAGIC, format, width, height, levels)
}

/// Encodes `ATTX`: as [`encode_atex`] under the `ATTX` magic, plus the `0x10`
/// terrain stage on level 0 of a 256×256 `DXT2`/`DXT3` image.
#[must_use]
pub fn encode_attx(format: TextureFormat, width: u16, height: u16, levels: &[&[u8]]) -> Vec<u8> {
    encode(super::ATTX_MAGIC, format, width, height, levels)
}

fn encode(
    magic: [u8; 4],
    format: TextureFormat,
    width: u16,
    height: u16,
    levels: &[&[u8]],
) -> Vec<u8> {
    let terrain_gate = magic == super::ATTX_MAGIC
        && width == 256
        && height == 256
        && matches!(format, TextureFormat::Dxt2 | TextureFormat::Dxt3);
    let mut out = Vec::new();
    out.extend_from_slice(&magic);
    out.extend_from_slice(&format.fourcc());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    let layout = format.block_layout();
    let (mut w, mut h) = (u32::from(width), u32::from(height));
    for (n, blocks) in levels.iter().enumerate() {
        let count = usize::try_from(w.div_ceil(4) * h.div_ceil(4)).unwrap_or(0);
        let level = Level {
            blocks,
            count,
            stride: layout.block_bytes(),
            colour: layout.trailing_offset(),
        };
        let (flags, words) = encode_level(format, &level, terrain_gate && n == 0);
        let bytes = 8 + words.len() * 4;
        out.extend_from_slice(&u32::try_from(bytes).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        for word in words {
            out.extend_from_slice(&word.to_le_bytes());
        }
        w = (w >> 1).max(1);
        h = (h >> 1).max(1);
    }
    out
}

#[cfg(test)]
mod tests;
