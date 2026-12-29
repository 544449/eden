//! The per-block pieces every blend shares: reading a block's halves, the
//! colour and alpha palettes, and the weighted channel mix.

//!
//! # The weight table
//!
//! The blends mix per channel through a 16 × 256 table of `u32`:
//! `out = T[15 − w][dst] + T[w][src]`, `w` a 4-bit weight. All 4096 entries
//! equal
//!
//! ```text
//! T[w][c] = (c·w + (w < 8 ? 8 : 6)) / 15
//! ```
//!
//! which makes `T[w][c] + T[15 − w][c] = c` hold exactly (a weight and its
//! complement never lose or invent a level). A unit test pins the formula with
//! the CRC-32 of the 4096 entries.

// Channels are 0..=255, weights 0..=15 and table sums below 2^24; indices are
// masked to 2 or 3 bits before indexing a 4- or 8-entry palette, and only
// masked values are narrowed. Nothing indexes by an offset read from input.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation
)]

use crate::texture::dxt_encode::{alpha_palette, palette};

/// `T[w][c]`: channel `c` (`0..=255`) at weight `w` (`0..=15`).
pub const fn weight(w: u32, c: u32) -> u32 {
    (c * w + if w < 8 { 8 } else { 6 }) / 15
}

/// `T[w]` on each of a texel's three colour channels (`0x00RRGGBB` out; the
/// top byte of `rgb` is ignored).
fn weigh(w: u32, rgb: u32) -> u32 {
    weight(w, (rgb >> 16) & 0xff) << 16 | weight(w, (rgb >> 8) & 0xff) << 8 | weight(w, rgb & 0xff)
}

/// The blend of one texel: `T[15 − w]` of the destination colour plus
/// `T[w]` of the source colour, each channel clamped to 255 by a carry trick.
/// Alpha is 0; the caller ORs its own in.
pub fn mix(dst: u32, src: u32, w: u32) -> u32 {
    let d = weigh(15 - w, dst);
    let s = weigh(w, src);
    let sum = d.wrapping_add(s);
    let carries = (sum ^ d ^ s) & 0x0101_0100;
    let full = carries.wrapping_sub(carries >> 8);
    ((full | sum).wrapping_sub(carries)) | full
}

/// A colour half: `(e0, e1, indices)`, little-endian.
#[derive(Clone, Copy, Debug)]
pub struct ColourHalf {
    /// The first endpoint.
    pub e0: u32,
    /// The second endpoint.
    pub e1: u32,
    /// Sixteen 2-bit indices, texel 0 lowest.
    pub indices: u32,
}

impl ColourHalf {
    /// Reads the 8 bytes at the front of `half`.
    pub fn read(half: &[u8]) -> Self {
        let b = half.first_chunk::<8>().copied().unwrap_or([0; 8]);
        Self {
            e0: u32::from(u16::from_le_bytes([b[0], b[1]])),
            e1: u32::from(u16::from_le_bytes([b[2], b[3]])),
            indices: u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
        }
    }

    /// 4-colour mode: `e1 < e0`.
    pub fn four_colour(self) -> bool {
        self.e1 < self.e0
    }

    /// The palette, alpha 0 ([`palette`]).
    pub fn palette(self) -> [u32; 4] {
        palette(self.e0, self.e1)
    }

    /// The palette as a DXT1 destination reads it: alpha 255, except entry
    /// 3 of a 3-colour block, which keeps alpha 0.
    pub fn palette_dxt1(self) -> [u32; 4] {
        let mut p = self.palette().map(|c| c | 0xff00_0000);
        if !self.four_colour() {
            p[3] &= 0x00ff_ffff;
        }
        p
    }

    /// Texel `i`'s index.
    pub fn index(self, i: usize) -> usize {
        ((self.indices >> (2 * i)) & 3) as usize
    }
}

/// An interpolated alpha half: endpoints and the 48 bits of codes.
#[derive(Clone, Copy, Debug)]
pub struct AlphaHalf {
    a0: u32,
    a1: u32,
    codes: u64,
}

impl AlphaHalf {
    /// Reads the 8 bytes at the front of `half`.
    pub fn read(half: &[u8]) -> Self {
        let b = half.first_chunk::<8>().copied().unwrap_or([0; 8]);
        let all = u64::from_le_bytes(b);
        Self {
            a0: u32::from(b[0]),
            a1: u32::from(b[1]),
            codes: all >> 16,
        }
    }

    /// The blends' opaque test: `a0 == 255` with every code 0, or the
    /// 6-value mode with every code 7 (literal 255).
    pub fn opaque(self) -> bool {
        (self.a0 == 0xff && self.codes == 0)
            || (self.a0 <= self.a1 && self.codes == 0xffff_ffff_ffff)
    }

    /// The blends' transparent test: `a1 == 0` with every code 1, or
    /// `a0 == 0` with every code 0.
    pub fn clear(self) -> bool {
        (self.a1 == 0 && self.codes == 0x2492_4924_9249) || (self.a0 == 0 && self.codes == 0)
    }

    /// Texel `i`'s alpha (`0..=255`).
    pub fn alpha(self, i: usize) -> u32 {
        alpha_palette(self.a0, self.a1)[((self.codes >> (3 * i)) & 7) as usize]
    }
}

/// The source weight a DXT4/5 alpha becomes: `(a·15 + 0x80) / 255`.
pub fn alpha_weight(a: u32) -> u32 {
    (a * 15 + 0x80) / 0xff
}

/// An explicit alpha half's 4-bit value for texel `i` (`DXT2`/`DXT3`).
pub fn explicit_nibble(half: &[u8], i: usize) -> u32 {
    let b = half.first_chunk::<8>().copied().unwrap_or([0; 8]);
    let all = u64::from_le_bytes(b);
    ((all >> (4 * i)) & 0xf) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weight_table_is_fixed() {
        // CRC-32 of the 4096 entries (as bytes, row-major).
        let bytes: Vec<u8> = (0..16)
            .flat_map(|w| (0..256).map(move |c| u8::try_from(weight(w, c)).unwrap_or(0)))
            .collect();
        assert_eq!(crc32fast::hash(&bytes), 0x15f9_0c15);
    }

    #[test]
    fn a_weight_and_its_complement_partition_each_channel() {
        for w in 0..16 {
            for c in 0..256 {
                assert_eq!(weight(w, c) + weight(15 - w, c), c, "w {w} c {c}");
            }
        }
    }

    #[test]
    fn mix_at_the_ends_is_one_side() {
        assert_eq!(mix(0x0012_3456, 0x00ab_cdef, 0), 0x0012_3456);
        assert_eq!(mix(0x0012_3456, 0x00ab_cdef, 15), 0x00ab_cdef);
    }
}
