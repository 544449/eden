//! The DXT dye: the DXT3/5 colour adjust and the DXT1 colour adjust, which recolour a block
//! texture by transforming each block's two colour endpoints and never
//! decoding a texel.
//!
//! The client uses the DXT3/5 colour adjust for `DXT2`–`DXT5` and the DXT1 colour
//! adjust for `DXT1`; `DXTL` takes a recompressing adjust and `DXTA` / `DXTN` have
//! no adjuster (neither is here).
//!
//! Per endpoint `e` (`B` in bits `0..5`, `G` in `5..11`, `R` in `11..16`):
//!
//! 1. Expand to 8 bits by bit replication (the client's 5→8 and 6→8
//!    tables).
//! 2. For each row `i` of the 16.16 matrix ([`FixedColorMatrix::rows`]): `v =
//!    m[i][0]·b + m[i][1]·g + m[i][2]·r + m[i][3]` in wrapping `i32`, `0` if `v
//!    < 1`, `0xffffff` if `v > 0xfffffe` — the same row arithmetic as the RGBA
//!    path, [`FixedColorMatrix::adjust_argb8888`].
//! 3. Requantise `v >> 16` through the 8→5 (rows 0 and 2)
//!    and 8→6 (row 1) tables:
//!    `e' = q5(row 2) << 11 | q6(row 1) << 5 | q5(row 0)`.
//!
//! Then the pair is put back in an order that keeps the block's mode:
//!
//! - **The DXT3/5 colour adjust** (colour half at block `+8`): the
//!   block is always 4-colour. If `e0' < e1'` the endpoints swap and the
//!   index word becomes `indices ^ 0x55555555` (0↔1, 2↔3); if
//!   `e0' == e1'` the index word becomes 0.
//! - **The DXT1 colour adjust** (colour half at `+0`): the source mode is
//!   `three = e0 <= e1`. If the new pair would change it
//!   (`three == (e1' <= e0')`), the endpoints swap; a 4-colour block then
//!   takes `indices ^ 0x55555555`, a 3-colour block swaps 0↔1 and keeps 2
//!   and 3. A 4-colour block whose new endpoints are equal gets index word
//!   0, swapped or not.
//!
//! The 8→5 / 8→6 tables are the encoder's ([`crate::texture::dxt_encode`]).

use super::copy::{BLOCK8, BLOCK16};
#[cfg(doc)]
use crate::composite::FixedColorMatrix;
use crate::texture::dxt_encode::{expand5, expand6, q5, q6};

/// The 16.16 matrix rows, `(b, g, r, 1)` → `(b, g, r)`.
pub type MatrixRows = [[i32; 4]; 3];

/// One row: the wrapping dot product, clamped to `0..=0xffffff`, then the
/// 8-bit channel `v >> 16`.
#[allow(clippy::many_single_char_names, reason = "the client's b, g, r and m")]
fn row(m: [i32; 4], b: i32, g: i32, r: i32) -> u32 {
    let v = m[0]
        .wrapping_mul(b)
        .wrapping_add(m[1].wrapping_mul(g))
        .wrapping_add(m[2].wrapping_mul(r))
        .wrapping_add(m[3]);
    let v = if v < 1 { 0 } else { v.min(0x00ff_ffff) };
    // Clamped to `0..=0xffffff` just above.
    u32::try_from(v >> 16).unwrap_or(0)
}

/// One endpoint through the matrix, requantised.
#[allow(clippy::many_single_char_names, reason = "the client's b, g, r and m")]
fn adjust_endpoint(m: &MatrixRows, e: u16) -> u16 {
    let e = u32::from(e);
    // Each channel is 0..=255 after the expansion.
    let channel = |v: u32| i32::try_from(v).unwrap_or(0);
    let b = channel(expand5(e & 0x1f));
    let g = channel(expand6((e >> 5) & 0x3f));
    let r = channel(expand5((e >> 11) & 0x1f));
    let [m0, m1, m2] = *m;
    let out = q5(row(m2, b, g, r)) << 11 | q6(row(m1, b, g, r)) << 5 | q5(row(m0, b, g, r));
    // Five plus six plus five bits.
    u16::try_from(out).unwrap_or(u16::MAX)
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let word = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(word.try_into().ok()?))
}

fn write_u32(bytes: &mut [u8], at: usize, value: u32) {
    if let Some(word) = at.checked_add(4).and_then(|end| bytes.get_mut(at..end)) {
        word.copy_from_slice(&value.to_le_bytes());
    }
}

/// Splits an endpoint word into `(e0, e1)`.
fn endpoints(word: u32) -> (u16, u16) {
    let [a, b, c, d] = word.to_le_bytes();
    (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]))
}

fn pack(e0: u16, e1: u16) -> u32 {
    u32::from(e0) | u32::from(e1) << 16
}

/// The DXT3/5 colour adjust: dyes every whole 16-byte block of `blocks`
/// (`DXT2`–`DXT5`). The alpha half is not touched; a trailing partial block
/// is left as it is.
pub fn adjust_dxt_other(blocks: &mut [u8], m: &MatrixRows) {
    for block in blocks.as_chunks_mut::<BLOCK16>().0 {
        let (Some(word), Some(indices)) = (read_u32(block, 8), read_u32(block, 12)) else {
            continue;
        };
        let (e0, e1) = endpoints(word);
        let (n0, n1) = (adjust_endpoint(m, e0), adjust_endpoint(m, e1));
        if n0 < n1 {
            write_u32(block, 8, pack(n1, n0));
            write_u32(block, 12, indices ^ 0x5555_5555);
        } else {
            write_u32(block, 8, pack(n0, n1));
            if n0 == n1 {
                write_u32(block, 12, 0);
            }
        }
    }
}

/// The DXT1 colour adjust: dyes every whole 8-byte block of `blocks`
/// (`DXT1`), keeping each block's 4-colour or 3-colour mode.
pub fn adjust_dxt1(blocks: &mut [u8], m: &MatrixRows) {
    for block in blocks.as_chunks_mut::<BLOCK8>().0 {
        let (Some(word), Some(indices)) = (read_u32(block, 0), read_u32(block, 4)) else {
            continue;
        };
        let (e0, e1) = endpoints(word);
        let three = e0 <= e1;
        let (n0, n1) = (adjust_endpoint(m, e0), adjust_endpoint(m, e1));
        let degenerate = n0 == n1 && !three;
        if three == (n1 <= n0) {
            write_u32(block, 0, pack(n1, n0));
            let swapped = if degenerate {
                0
            } else if three {
                // Per 2-bit index `hl`: `h` kept, `l := !(h ^ l)`; 0↔1, 2 and
                // 3 kept.
                ((indices >> 1 | 0xaaaa_aaaa) & indices)
                    | (!indices & !(indices >> 1) & 0x5555_5555)
            } else {
                indices ^ 0x5555_5555
            };
            write_u32(block, 4, swapped);
        } else {
            write_u32(block, 0, pack(n0, n1));
            if degenerate {
                write_u32(block, 4, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing, reason = "test fixtures")]

    use super::*;
    use crate::composite::FixedColorMatrix;

    /// Swaps red and blue: row 0 (blue out) reads red, row 2 reads blue.
    const SWAP_RB: MatrixRows = [
        [0, 0, 0x1_0000, 0],
        [0, 0x1_0000, 0, 0],
        [0x1_0000, 0, 0, 0],
    ];

    fn block16(e0: u16, e1: u16, indices: u32) -> Vec<u8> {
        let mut b = vec![0x77u8; 8];
        b.extend_from_slice(&pack(e0, e1).to_le_bytes());
        b.extend_from_slice(&indices.to_le_bytes());
        b
    }

    fn block8(e0: u16, e1: u16, indices: u32) -> Vec<u8> {
        let mut b = pack(e0, e1).to_le_bytes().to_vec();
        b.extend_from_slice(&indices.to_le_bytes());
        b
    }

    #[test]
    fn identity_keeps_every_endpoint() {
        for e in [0u16, 1, 0x1f, 0x7e0, 0xf800, 0x1234, 0xffff] {
            assert_eq!(
                adjust_endpoint(FixedColorMatrix::IDENTITY.rows(), e),
                e,
                "{e:#06x}"
            );
        }
    }

    #[test]
    fn other_swaps_and_flips_indices_when_the_order_inverts() {
        // Red over blue (4-colour order): the dye turns red into blue and
        // blue into red, so e0 < e1 until the pair swaps back.
        let mut b = block16(0xf800, 0x001f, 0x1234_5678);
        adjust_dxt_other(&mut b, &SWAP_RB);
        assert_eq!(b[..8], [0x77; 8], "alpha half untouched");
        assert_eq!(read_u32(&b, 8), Some(pack(0xf800, 0x001f)));
        assert_eq!(read_u32(&b, 12), Some(0x1234_5678 ^ 0x5555_5555));
    }

    #[test]
    fn other_zeroes_indices_when_the_endpoints_meet() {
        let mut b = block16(0x0010, 0x8000, 0xdead_beef);
        // Everything to black: both endpoints become 0.
        adjust_dxt_other(&mut b, &[[0; 4]; 3]);
        assert_eq!(read_u32(&b, 8), Some(0));
        assert_eq!(read_u32(&b, 12), Some(0));
    }

    #[test]
    fn dxt1_three_colour_block_stays_three_colour() {
        // 3-colour (e0 <= e1): blue then red becomes red then blue, so the
        // pair swaps back and indices 0/1 trade places; 2 and 3 stay.
        let indices = 0b11_10_01_00;
        let mut b = block8(0x001f, 0xf800, indices);
        adjust_dxt1(&mut b, &SWAP_RB);
        assert_eq!(read_u32(&b, 0), Some(pack(0x001f, 0xf800)));
        assert_eq!(read_u32(&b, 4), Some(0b11_10_00_01 | 0x5555_5500));
    }

    #[test]
    fn dxt1_four_colour_block_flips_like_other() {
        // Order survives the dye: untouched.
        let mut b = block8(0x001f, 0x0010, 0x0000_00e4);
        adjust_dxt1(&mut b, &SWAP_RB);
        assert_eq!(read_u32(&b, 0), Some(pack(0xf800, 0x8000)));
        assert_eq!(read_u32(&b, 4), Some(0x0000_00e4));
        // Order inverts: swapped, indices XOR 0x55555555.
        let mut c = block8(0xf800, 0x001f, 0x0000_00e4);
        adjust_dxt1(&mut c, &SWAP_RB);
        assert_eq!(read_u32(&c, 0), Some(pack(0xf800, 0x001f)));
        assert_eq!(read_u32(&c, 4), Some(0x0000_00e4 ^ 0x5555_5555));
    }
}
