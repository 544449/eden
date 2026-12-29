//! The copy blitters: block rows, or block halves, moved without decoding a
//! texel.
//!
//! | Blitter | Key `(dst ← src, op)` | Per 4×4 block |
//! |---|---|---|
//! | the non-converting blit | DXT2–5/L/N ← same, 0 | the 16 bytes |
//! | the non-converting blit | DXT1/A ← same, 0 | the 8 bytes |
//! | the DXT3/5 destination-preserving blit | DXT3/5 ← same, 4 | bytes `0..8` (alpha half); `8..16` kept |
//! | the DXTA-to-DXT5 blit | DXT5 ← DXTA, 4 | the 8 DXTA bytes into `0..8`; `8..16` kept |
//! | the DXTA-to-DXT5 blit | DXT5 ← DXTA, 0 | as `<4u>`, and `8..16` = `FF FF FE FF 00 00 00 00` |
//! | the DXT1-to-DXT5 blit | DXT5 ← DXT1, 0 | the colour half copied; the alpha half opaque, or encoded from index 3 (below) |
//!
//! The DXT1-to-DXT5 blit is the one copy that computes: a 4-colour source (`c1 < c0`)
//! gets the alpha half `FF×8`; a 3-colour source gets the interpolated alpha
//! half that [`encode_alpha_interpolated`] makes of `A = 0` where the index
//! is 3 and `A = 255` elsewhere.
//!
//! Each walks `⌈h/4⌉` block rows of `⌈w/4⌉` blocks, stepping each side by
//! its own row pitch; the non-converting blit does it as one a memory copy when both
//! pitches equal the row, which is the same bytes.
//!
//! # Bounds
//!
//! The client trusts its rects. Here both surfaces are checked once, before
//! anything is written: the last row must end inside the slice. A short
//! surface is [`CopyError::Short`] and neither side is touched.

use thiserror::Error;

use crate::texture::dxt_encode::{BLOCK_TEXELS, encode_alpha_interpolated};

/// Bytes in a `DXT1` / `DXTA` block.
pub const BLOCK8: usize = 8;
/// Bytes in a `DXT2`–`DXT5` / `DXTL` / `DXTN` block.
pub const BLOCK16: usize = 16;

/// The colour half the DXTA-to-DXT5 blit writes: endpoints `0xffff` / `0xfffe`
/// (white, 4-colour order) and every index 0, so the block's colour is
/// white and only its alpha carries the mask. The same bytes as the upload
/// expansion `crate::texmod::hash::DXTA_COLOUR_HALF`.
pub const DXTA_WHITE_COLOUR_HALF: [u8; 8] = [0xff, 0xff, 0xfe, 0xff, 0, 0, 0, 0];

/// A surface a copy reads.
#[derive(Clone, Copy, Debug)]
pub struct Blocks<'a> {
    /// The level's bytes from the rect's first block.
    pub bytes: &'a [u8],
    /// Bytes from one block row to the next.
    pub pitch: usize,
}

/// A surface a copy writes.
#[derive(Debug)]
pub struct BlocksMut<'a> {
    /// The level's bytes from the rect's first block.
    pub bytes: &'a mut [u8],
    /// Bytes from one block row to the next.
    pub pitch: usize,
}

/// Why a copy wrote nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
pub enum CopyError {
    /// A surface ends before the rect's last block row does.
    #[error("{side} surface is {have} bytes; the rect needs {need}")]
    Short {
        /// `"source"` or `"destination"`.
        side: &'static str,
        /// Bytes the rect reaches.
        need: usize,
        /// Bytes the slice has.
        have: usize,
    },
}

/// Block rows and columns of a `width` × `height` texel rect.
fn block_dims(width: u32, height: u32) -> (usize, usize) {
    let blocks = |n: u32| usize::try_from(n.div_ceil(4)).unwrap_or(usize::MAX);
    (blocks(height), blocks(width))
}

/// Bytes a rect of `rows` block rows reaches when each row uses `row_bytes`.
fn reach(rows: usize, pitch: usize, row_bytes: usize) -> Option<usize> {
    match rows {
        0 => Some(0),
        _ => rows
            .checked_sub(1)?
            .checked_mul(pitch)?
            .checked_add(row_bytes),
    }
}

fn check(
    side: &'static str,
    have: usize,
    rows: usize,
    pitch: usize,
    row_bytes: Option<usize>,
) -> Result<(), CopyError> {
    let need = row_bytes.and_then(|row| reach(rows, pitch, row));
    match need {
        Some(need) if need <= have => Ok(()),
        _ => Err(CopyError::Short {
            side,
            need: need.unwrap_or(usize::MAX),
            have,
        }),
    }
}

/// Walks the rect: for each block, `f(dst_block, src_block)`, with the two
/// block sizes given. Checks both surfaces first.
pub(super) fn for_each_block(
    BlocksMut {
        bytes: dst,
        pitch: dst_pitch,
    }: BlocksMut<'_>,
    dst_block: usize,
    src: Blocks<'_>,
    src_block: usize,
    width: u32,
    height: u32,
    mut f: impl FnMut(&mut [u8], &[u8]),
) -> Result<(), CopyError> {
    let (rows, cols) = block_dims(width, height);
    check(
        "source",
        src.bytes.len(),
        rows,
        src.pitch,
        cols.checked_mul(src_block),
    )?;
    check(
        "destination",
        dst.len(),
        rows,
        dst_pitch,
        cols.checked_mul(dst_block),
    )?;
    for row in 0..rows {
        // In bounds by the two checks above; `get` keeps it panic-free.
        let (Some(d_row), Some(s_row)) = (
            row.checked_mul(dst_pitch).and_then(|o| dst.get_mut(o..)),
            row.checked_mul(src.pitch).and_then(|o| src.bytes.get(o..)),
        ) else {
            break;
        };
        for (d, s) in d_row
            .chunks_exact_mut(dst_block)
            .zip(s_row.chunks_exact(src_block))
            .take(cols)
        {
            f(d, s);
        }
    }
    Ok(())
}

/// The non-converting blit: copies every block of the rect.
/// `block` is [`BLOCK8`] or [`BLOCK16`].
///
/// # Errors
///
/// [`CopyError::Short`] when either surface ends before the rect does.
pub fn non_converting(
    dst: BlocksMut<'_>,
    src: Blocks<'_>,
    block: usize,
    width: u32,
    height: u32,
) -> Result<(), CopyError> {
    for_each_block(dst, block, src, block, width, height, |d, s| {
        d.copy_from_slice(s);
    })
}

/// The DXT3/5 destination-preserving blit: each 16-byte block's alpha half (bytes
/// `0..8`) from the source; the destination's colour half is kept.
///
/// # Errors
///
/// [`CopyError::Short`] when either surface ends before the rect does.
pub fn dxt35_preserve_dest_rgb(
    dst: BlocksMut<'_>,
    src: Blocks<'_>,
    width: u32,
    height: u32,
) -> Result<(), CopyError> {
    for_each_block(dst, BLOCK16, src, BLOCK16, width, height, |d, s| {
        if let (Some(d), Some(s)) = (d.get_mut(..8), s.get(..8)) {
            d.copy_from_slice(s);
        }
    })
}

/// The DXT1-to-DXT5 blit: each DXT1 block becomes a DXT5 block with the same colour
/// half and an alpha half from the block's mode and index 3.
///
/// # Errors
///
/// [`CopyError::Short`] when either surface ends before the rect does.
pub fn dxt1_to_5(
    dst: BlocksMut<'_>,
    src: Blocks<'_>,
    width: u32,
    height: u32,
) -> Result<(), CopyError> {
    for_each_block(dst, BLOCK16, src, BLOCK8, width, height, |d, s| {
        let (alpha, colour) = d.split_at_mut(8);
        colour.copy_from_slice(s);
        let word = |at: usize| {
            s.get(at..)
                .and_then(<[u8]>::first_chunk::<4>)
                .map_or(0, |w| u32::from_le_bytes(*w))
        };
        let (ends, indices) = (word(0), word(4));
        if ends >> 16 < ends & 0xffff {
            alpha.fill(0xff);
            return;
        }
        let mut texels = [0u32; BLOCK_TEXELS];
        let mut rest = indices;
        for t in &mut texels {
            if rest & 3 != 3 {
                *t = 0xff00_0000;
            }
            rest >>= 2;
        }
        let [w0, w1] = encode_alpha_interpolated(&texels);
        alpha.copy_from_slice(&(u64::from(w0) | u64::from(w1) << 32).to_le_bytes());
    })
}

/// The two DXTA-to-DXT5 blits: each 8-byte DXTA block becomes the DXT5 block's
/// alpha half. With `keep_colour` the destination's colour half stays; without
/// it, [`DXTA_WHITE_COLOUR_HALF`] is written.
///
/// # Errors
///
/// [`CopyError::Short`] when either surface ends before the rect does.
pub fn dxta_to_5(
    dst: BlocksMut<'_>,
    src: Blocks<'_>,
    width: u32,
    height: u32,
    keep_colour: bool,
) -> Result<(), CopyError> {
    for_each_block(dst, BLOCK16, src, BLOCK8, width, height, |d, s| {
        let (alpha, colour) = d.split_at_mut(8);
        alpha.copy_from_slice(s);
        if !keep_colour {
            colour.copy_from_slice(&DXTA_WHITE_COLOUR_HALF);
        }
    })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        reason = "test fixtures"
    )]

    use super::*;

    /// A surface of `n` 16-byte blocks, block `i` filled with `base + i`.
    fn blocks(n: usize, base: u8) -> Vec<u8> {
        (0..n)
            .flat_map(|i| [base.wrapping_add(i as u8); BLOCK16])
            .collect()
    }

    #[test]
    fn non_converting_copies_the_rect_rows_at_their_pitches() {
        // An 8x8 rect (2x2 blocks) out of a 3-block-wide source into a
        // 4-block-wide destination.
        let src = blocks(6, 0x10);
        let mut dst = vec![0u8; 4 * BLOCK16 * 2];
        non_converting(
            BlocksMut {
                bytes: &mut dst,
                pitch: 4 * BLOCK16,
            },
            Blocks {
                bytes: &src,
                pitch: 3 * BLOCK16,
            },
            BLOCK16,
            8,
            8,
        )
        .unwrap();
        let first = |b: usize| dst[b * BLOCK16];
        assert_eq!([first(0), first(1), first(2), first(3)], [0x10, 0x11, 0, 0]);
        assert_eq!([first(4), first(5), first(6), first(7)], [0x13, 0x14, 0, 0]);
    }

    #[test]
    fn a_partial_block_counts_as_a_whole_one() {
        let src = blocks(1, 0x20);
        let mut dst = vec![0u8; BLOCK16];
        non_converting(
            BlocksMut {
                bytes: &mut dst,
                pitch: BLOCK16,
            },
            Blocks {
                bytes: &src,
                pitch: BLOCK16,
            },
            BLOCK16,
            2,
            1,
        )
        .unwrap();
        assert_eq!(dst, src);
    }

    #[test]
    fn preserve_dest_rgb_copies_only_the_alpha_half() {
        let src = blocks(1, 0xaa);
        let mut dst = blocks(1, 0x55);
        dxt35_preserve_dest_rgb(
            BlocksMut {
                bytes: &mut dst,
                pitch: BLOCK16,
            },
            Blocks {
                bytes: &src,
                pitch: BLOCK16,
            },
            4,
            4,
        )
        .unwrap();
        assert_eq!(dst[..8], [0xaa; 8]);
        assert_eq!(dst[8..], [0x55; 8]);
    }

    #[test]
    fn dxta_to_5_fills_the_alpha_half_and_whitens_only_without_flag_4() {
        let src = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let mut kept = blocks(1, 0x55);
        dxta_to_5(
            BlocksMut {
                bytes: &mut kept,
                pitch: BLOCK16,
            },
            Blocks {
                bytes: &src,
                pitch: BLOCK8,
            },
            4,
            4,
            true,
        )
        .unwrap();
        assert_eq!(kept[..8], src);
        assert_eq!(kept[8..], [0x55; 8]);

        let mut white = blocks(1, 0x55);
        dxta_to_5(
            BlocksMut {
                bytes: &mut white,
                pitch: BLOCK16,
            },
            Blocks {
                bytes: &src,
                pitch: BLOCK8,
            },
            4,
            4,
            false,
        )
        .unwrap();
        assert_eq!(white[..8], src);
        assert_eq!(white[8..], DXTA_WHITE_COLOUR_HALF);
    }

    #[test]
    fn a_short_surface_writes_nothing() {
        let src = blocks(1, 0x20);
        let mut dst = vec![0u8; 3 * BLOCK16];
        let err = non_converting(
            BlocksMut {
                bytes: &mut dst,
                pitch: 2 * BLOCK16,
            },
            Blocks {
                bytes: &src,
                pitch: BLOCK16,
            },
            BLOCK16,
            8,
            8,
        )
        .unwrap_err();
        assert!(matches!(err, CopyError::Short { side: "source", .. }));
        assert!(dst.iter().all(|&b| b == 0));
    }
}
