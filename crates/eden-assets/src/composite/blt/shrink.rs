//! The client's DXT mip shrinkers: one level from the level above, in the
//! block domain.
//!
//! The mip generator looks up a shrinker by format and calls one of its three
//! methods per level: [`Axis::Both`] when width and height both halve,
//! [`Axis::Horz`] when only the width does, [`Axis::Vert`] when only the height
//! does. The two composite atlas formats are here:
//!
//! | Downsampler | `Both` / `Horz` / `Vert` |
//! |---|---|
//! | BGR + 1-bit alpha (DXT1) | both, horizontal, vertical |
//! | BGRA32 (DXT5) | both, horizontal, vertical |
//!
//! # Per destination block
//!
//! The 2×2 (or 2×1, 1×2) source blocks are decoded: DXT5 through its two
//! halves; DXT1 with alpha 255 except a 3-colour block's index 3. A source
//! block whose first destination texel would lie outside the destination
//! extent is **not read**, and its texels repeat the last block read for
//! this destination block (the client keeps the previous palette and index
//! words). Each destination texel is then one box of source texels:
//!
//! - **four taps (`Both`), DXT5:** all alphas equal: `(Σc + 2) >> 2` per
//!   channel, that alpha. Otherwise alpha-weighted: `Σ(c·a) / Σa` per
//!   channel, alpha `Σa >> 2`.
//! - **four taps, DXT1:** all alphas equal: as DXT5. Otherwise the opaque
//!   texels' mean `Σc / n`, alpha 255 when `n` is 2 or 3, 0 when 1.
//! - **two taps (`Horz` / `Vert`), DXT5:** equal alphas: `(a + b + 1) >> 1`;
//!   otherwise `Σ(c·a) / Σa`, alpha `Σa >> 1`.
//! - **two taps, DXT1:** equal alphas: `(a + b + 1) >> 1`; otherwise the
//!   opaque one.
//!
//! The 16 texels are re-encoded with [`compress_block`].

// Channels are 0..=255 and tap counts at most 4, so every sum and product is
// far below 2^32; indices into the 16-texel blocks are loop counters below 8
// split by `/ 4` and `% 4`. Byte offsets into the surfaces stay checked.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::indexing_slicing
)]

use super::blend_dxt1::store;
use super::block::{AlphaHalf, ColourHalf};
use super::copy::{BLOCK8, BLOCK16, Blocks, BlocksMut, CopyError};
use crate::texture::dxt_encode::{AlphaEnc, AlphaMod, BLOCK_TEXELS, compress_block};

/// Which way a level shrinks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Axis {
    /// Both dimensions halve: four taps.
    Both,
    /// Only the width halves: two taps side by side.
    Horz,
    /// Only the height halves: two taps one above the other.
    Vert,
}

impl Axis {
    /// The mip generator's choice from the previous level's extent, or `None`
    /// when neither dimension can shrink (a 1×1 level).
    pub fn between(prev: (u32, u32), next: (u32, u32)) -> Option<Self> {
        match (next.0 < prev.0, next.1 < prev.1) {
            (true, true) => Some(Self::Both),
            (true, false) => Some(Self::Horz),
            (false, true) => Some(Self::Vert),
            (false, false) => None,
        }
    }
}

/// The two formats with a shrinker here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShrinkFormat {
    /// The DXT1 shrink.
    Dxt1,
    /// The DXT4/5 shrink.
    Dxt5,
}

impl ShrinkFormat {
    fn block(self) -> usize {
        match self {
            Self::Dxt1 => BLOCK8,
            Self::Dxt5 => BLOCK16,
        }
    }

    fn decode(self, block: &[u8]) -> [u32; BLOCK_TEXELS] {
        let mut texels = [0u32; BLOCK_TEXELS];
        match self {
            Self::Dxt1 => {
                let c = ColourHalf::read(block);
                let p = c.palette_dxt1();
                for (i, t) in texels.iter_mut().enumerate() {
                    *t = p[c.index(i)];
                }
            }
            Self::Dxt5 => {
                let (alpha, colour) = block.split_at(block.len().min(8));
                let (a, c) = (AlphaHalf::read(alpha), ColourHalf::read(colour));
                let p = c.palette();
                for (i, t) in texels.iter_mut().enumerate() {
                    *t = p[c.index(i)] | a.alpha(i) << 24;
                }
            }
        }
        texels
    }

    fn reduce(self, taps: &[u32]) -> u32 {
        let channel = |t: u32, s: u32| (t >> s) & 0xff;
        let first = taps.first().copied().unwrap_or(0);
        let n = u32::try_from(taps.len()).unwrap_or(1).max(1);
        let round = n / 2;
        if taps.iter().all(|t| t >> 24 == first >> 24) {
            let mean =
                |s: u32| ((taps.iter().map(|&t| channel(t, s)).sum::<u32>() + round) / n) << s;
            return mean(16) | mean(8) | mean(0) | (first & 0xff00_0000);
        }
        match self {
            Self::Dxt5 => {
                let sum_a: u32 = taps.iter().map(|t| t >> 24).sum();
                let mean = |s: u32| {
                    (taps.iter().map(|&t| channel(t, s) * (t >> 24)).sum::<u32>() / sum_a) << s
                };
                mean(16) | mean(8) | mean(0) | (sum_a / n) << 24
            }
            Self::Dxt1 if n == 2 => taps.iter().copied().find(|t| t >> 24 != 0).unwrap_or(first),
            Self::Dxt1 => {
                let opaque = || taps.iter().copied().filter(|t| t >> 24 != 0);
                let k = u32::try_from(opaque().count()).unwrap_or(1);
                let mean = |s: u32| (opaque().map(|t| channel(t, s)).sum::<u32>() / k.max(1)) << s;
                let alpha = if k & 2 != 0 { 0xff00_0000 } else { 0 };
                mean(16) | mean(8) | mean(0) | alpha
            }
        }
    }

    fn encoder(self) -> AlphaEnc {
        match self {
            Self::Dxt1 => AlphaEnc::Dxt1,
            Self::Dxt5 => AlphaEnc::Interpolated,
        }
    }
}

fn need(rows: usize, pitch: usize, row_bytes: usize) -> Option<usize> {
    match rows {
        0 => Some(0),
        _ => rows
            .checked_sub(1)?
            .checked_mul(pitch)?
            .checked_add(row_bytes),
    }
}

/// One shrinker call: writes the destination blocks of a `width × height`
/// (destination texels) level from the source level, `axis` deciding which
/// dimensions halve.
///
/// # Errors
///
/// [`CopyError::Short`] when either surface ends before the blocks the call
/// reads or writes; nothing is written then.
pub fn shrink(
    format: ShrinkFormat,
    axis: Axis,
    dst: BlocksMut<'_>,
    src: Blocks<'_>,
    width: u32,
    height: u32,
) -> Result<(), CopyError> {
    let BlocksMut {
        bytes: dst_bytes,
        pitch: dst_pitch,
    } = dst;
    let bs = format.block();
    let (w, h) = (width as usize, height as usize);
    let (rows, cols) = (h.div_ceil(4), w.div_ceil(4));
    // Source blocks actually read: index k of a destination block's pair is
    // read iff its first destination texel lies inside the extent.
    let (src_cols, src_rows) = match axis {
        Axis::Both => (w.div_ceil(2), h.div_ceil(2)),
        Axis::Horz => (w.div_ceil(2), rows),
        Axis::Vert => (cols, h.div_ceil(2)),
    };
    let short = |side: &'static str, need: Option<usize>, have: usize| CopyError::Short {
        side,
        need: need.unwrap_or(usize::MAX),
        have,
    };
    let src_need = src_cols
        .checked_mul(bs)
        .and_then(|r| need(src_rows, src.pitch, r));
    if src_need.is_none_or(|n| n > src.bytes.len()) {
        return Err(short("source", src_need, src.bytes.len()));
    }
    let dst_need = cols.checked_mul(bs).and_then(|r| need(rows, dst_pitch, r));
    if dst_need.is_none_or(|n| n > dst_bytes.len()) {
        return Err(short("destination", dst_need, dst_bytes.len()));
    }
    let (sx, sy) = match axis {
        Axis::Both => (2, 2),
        Axis::Horz => (2, 1),
        Axis::Vert => (1, 2),
    };
    for by in 0..rows {
        for bx in 0..cols {
            // The source blocks feeding this destination block, `last` read
            // repeated for the ones outside the extent.
            let mut decoded = [[0u32; BLOCK_TEXELS]; 4];
            let mut last = [0u32; BLOCK_TEXELS];
            for j in 0..sy {
                for i in 0..sx {
                    let first_x = bx * 4 + if sx == 2 { 2 * i } else { 0 };
                    let first_y = by * 4 + if sy == 2 { 2 * j } else { 0 };
                    if first_x < w && first_y < h {
                        let at = (by * sy + j) * src.pitch + (bx * sx + i) * bs;
                        if let Some(block) = src.bytes.get(at..at + bs) {
                            last = format.decode(block);
                        }
                    }
                    decoded[j * 2 + i] = last;
                }
            }
            let texel = |x: usize, y: usize| decoded[(y / 4) * 2 + x / 4][(y % 4) * 4 + x % 4];
            let mut out = [0u32; BLOCK_TEXELS];
            for (k, t) in out.iter_mut().enumerate() {
                let (ox, oy) = (k % 4, k / 4);
                *t = match axis {
                    Axis::Both => format.reduce(&[
                        texel(2 * ox, 2 * oy),
                        texel(2 * ox + 1, 2 * oy),
                        texel(2 * ox, 2 * oy + 1),
                        texel(2 * ox + 1, 2 * oy + 1),
                    ]),
                    Axis::Horz => format.reduce(&[texel(2 * ox, oy), texel(2 * ox + 1, oy)]),
                    Axis::Vert => format.reduce(&[texel(ox, 2 * oy), texel(ox, 2 * oy + 1)]),
                };
            }
            let at = by * dst_pitch + bx * bs;
            if let Some(d) = dst_bytes.get_mut(at..at + bs) {
                store(d, &compress_block(out, format.encoder(), AlphaMod::None));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod fixtures;

#[cfg(test)]
mod tests {
    use super::fixtures::{SHRINKS, Shrink};
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(s.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0))
            .collect()
    }

    /// Shrinks `c`'s source into one destination block: the block after and
    /// the shrinker's result.
    fn run(c: &Shrink) -> (Vec<u8>, Result<(), CopyError>) {
        let src = unhex(c.src);
        let mut dst = vec![0xcd; c.format.block()];
        let run = shrink(
            c.format,
            c.axis,
            BlocksMut {
                bytes: &mut dst,
                pitch: c.format.block(),
            },
            Blocks {
                bytes: &src,
                pitch: c.src_pitch,
            },
            c.width,
            c.height,
        );
        (dst, run)
    }

    /// Every expected shrink of `format` × `axis`, one destination block.
    fn check(format: ShrinkFormat, axis: Axis) {
        let mut seen = 0;
        let bad: Vec<String> = SHRINKS
            .iter()
            .filter(|c| c.format == format && c.axis == axis)
            .filter_map(|c| {
                seen += 1;
                let (dst, run) = run(c);
                (run.is_err() || dst != unhex(c.out))
                    .then(|| format!("{}: got {dst:02x?} {run:?}", c.name))
            })
            .collect();
        assert!(seen > 0);
        assert!(
            bad.is_empty(),
            "{format:?} {axis:?} mismatches:\n{}",
            bad.join("\n")
        );
    }

    /// With `EDEN_BLESS` set, rewrites `shrink/fixtures.rs` with
    /// Eden's own output for every case's inputs; otherwise does nothing.
    #[test]
    fn bless_shrink_fixtures() {
        use std::fmt::Write as _;
        if std::env::var_os("EDEN_BLESS").is_none() {
            return;
        }
        let mut text = String::from(FIXTURES_HEAD);
        for c in SHRINKS {
            let (dst, run) = run(c);
            assert!(run.is_ok(), "{}: {run:?}", c.name);
            let out = dst.iter().fold(String::new(), |mut s, b| {
                let _ = write!(s, "{b:02x}");
                s
            });
            let _ = write!(
                text,
                "    Shrink {{ format: ShrinkFormat::{:?}, axis: Axis::{:?}, name: \"{}\", \
                 width: {}, height: {}, src_pitch: {},\n        src: \"{}\",\n        \
                 out: \"{out}\" }},\n",
                c.format, c.axis, c.name, c.width, c.height, c.src_pitch, c.src
            );
        }
        text.push_str("];\n");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/composite/blt/shrink/fixtures.rs"
        );
        let wrote = std::fs::write(path, text);
        assert!(wrote.is_ok(), "{path}: {wrote:?}");
    }

    /// Everything in `shrink/fixtures.rs` above the first case.
    const FIXTURES_HEAD: &str = "\
//! Eden's own regression vectors for the shrinkers, one destination block
//! each: DXT5 and DXT1 × `Both` / `Horz` / `Vert` × random, opaque or
//! mode-specific, mixed-alpha, and 2×2 / 1×1 extents (where source blocks
//! are skipped). Rewrite them from Eden's output with `EDEN_BLESS=1`
//! and the `bless_shrink_fixtures` test.

use super::{Axis, ShrinkFormat};

/// One expected shrink.
pub(super) struct Shrink {
    pub(super) format: ShrinkFormat,
    pub(super) axis: Axis,
    pub(super) name: &'static str,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) src_pitch: usize,
    pub(super) src: &'static str,
    pub(super) out: &'static str,
}

#[rustfmt::skip]
pub(super) const SHRINKS: &[Shrink] = &[
";

    #[test]
    fn dxt5_shrinks_keep_their_expected_blocks() {
        check(ShrinkFormat::Dxt5, Axis::Both);
        check(ShrinkFormat::Dxt5, Axis::Horz);
        check(ShrinkFormat::Dxt5, Axis::Vert);
    }

    #[test]
    fn dxt1_shrinks_keep_their_expected_blocks() {
        check(ShrinkFormat::Dxt1, Axis::Both);
        check(ShrinkFormat::Dxt1, Axis::Horz);
        check(ShrinkFormat::Dxt1, Axis::Vert);
    }

    #[test]
    fn the_axis_follows_which_dimensions_halve() {
        assert_eq!(Axis::between((8, 8), (4, 4)), Some(Axis::Both));
        assert_eq!(Axis::between((2, 1), (1, 1)), Some(Axis::Horz));
        assert_eq!(Axis::between((1, 4), (1, 2)), Some(Axis::Vert));
        assert_eq!(Axis::between((1, 1), (1, 1)), None);
    }

    #[test]
    fn a_wide_level_is_its_blocks_shrunk_one_by_one() {
        // Two destination blocks side by side equal two separate one-block
        // shrinks of their own 2x2 source blocks.
        let src: Vec<u8> = (0..4 * 2 * 16u32)
            .map(|i| u8::try_from(i * 37 % 251).unwrap())
            .collect();
        let mut wide = vec![0u8; 32];
        shrink(
            ShrinkFormat::Dxt5,
            Axis::Both,
            BlocksMut {
                bytes: &mut wide,
                pitch: 32,
            },
            Blocks {
                bytes: &src,
                pitch: 64,
            },
            8,
            4,
        )
        .unwrap();
        for half in 0..2 {
            let part: Vec<u8> = (0..2)
                .flat_map(|row| src[row * 64 + half * 32..row * 64 + half * 32 + 32].to_vec())
                .collect();
            let mut one = vec![0u8; 16];
            shrink(
                ShrinkFormat::Dxt5,
                Axis::Both,
                BlocksMut {
                    bytes: &mut one,
                    pitch: 16,
                },
                Blocks {
                    bytes: &part,
                    pitch: 32,
                },
                4,
                4,
            )
            .unwrap();
            assert_eq!(wide[half * 16..half * 16 + 16], one, "block {half}");
        }
    }

    #[test]
    fn a_short_source_writes_nothing() {
        let src = vec![0u8; 16];
        let mut dst = vec![0xcd; 16];
        let err = shrink(
            ShrinkFormat::Dxt5,
            Axis::Both,
            BlocksMut {
                bytes: &mut dst,
                pitch: 16,
            },
            Blocks {
                bytes: &src,
                pitch: 32,
            },
            4,
            4,
        );
        assert!(matches!(err, Err(CopyError::Short { side: "source", .. })));
        assert!(dst.iter().all(|&b| b == 0xcd));
    }
}
