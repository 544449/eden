//! The two passes through `ARGB 8888` that a composite step takes when no
//! direct blitter exists: the
//! pair-B colour or mask in DXT3 into the DXT5 work texture,
//! `(DXT5 ← DXT3, 0)` and `(DXT5 ← DXT3, 4)`.
//!
//! - **Pass one, the DXT3 expand**: each DXT3 texel becomes `palette[index] |
//!   nibble·0x11
//!   << 24` ([`palette`]: a 3-colour block's index 3 is the mean, not black).
//!   Texels outside `width × height` are not written.
//! - **Pass two, the DXT encode**: each 4×4 block of the `ARGB` surface is
//!   gathered and encoded as DXT5. Op 0 writes the whole block; op 4 (preserve
//!   destination RGB) writes the alpha half only.
//!
//! **The gather**: texels are read row by row;
//! a texel outside `width × height` repeats the last texel read, and the
//! first texel of a block starts from 0, so a 3×2 rect's block is its six
//! texels followed by the sixth ten times.
//!
//! The pair the blend-to-DXT blit (an `ARGB` temporary blended into a block
//! destination) is not here: with the direct DXT2/3 and DXT4/5 blends to RGBA,
//! no composite step reaches it.

// Texel coordinates come from loop counters bounded by the checked rect
// (`by < ⌈h/4⌉`, `i < 16`), shifts and masks by constants, `nibble · 0x11 ≤
// 255`. Byte offsets into the surfaces stay checked and go through `get`.
#![allow(clippy::arithmetic_side_effects, clippy::integer_division)]

use super::copy::{BLOCK16, Blocks, BlocksMut, CopyError};
use crate::texture::dxt_encode::{AlphaEnc, AlphaMod, BLOCK_TEXELS, compress_block, palette};

/// Bytes per `ARGB 8888` texel.
const TEXEL: usize = 4;

fn usize_of(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

/// Bytes a surface of `rows` rows reaches when each uses `row_bytes`.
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
    match row_bytes.and_then(|row| reach(rows, pitch, row)) {
        Some(need) if need <= have => Ok(()),
        need => Err(CopyError::Short {
            side,
            need: need.unwrap_or(usize::MAX),
            have,
        }),
    }
}

fn read_u32(bytes: &[u8], at: Option<usize>) -> Option<u32> {
    let w = bytes.get(at?..)?.first_chunk::<4>()?;
    Some(u32::from_le_bytes(*w))
}

/// The DXT3 decoder: decodes a DXT3 rect into `ARGB 8888`.
///
/// # Errors
///
/// [`CopyError::Short`] when either surface ends before the rect does.
pub fn from_dxt3(
    dst: BlocksMut<'_>,
    src: Blocks<'_>,
    width: u32,
    height: u32,
) -> Result<(), CopyError> {
    let BlocksMut {
        bytes: dst_bytes,
        pitch: dst_pitch,
    } = dst;
    let (w, h) = (usize_of(width), usize_of(height));
    let (rows, cols) = (h.div_ceil(4), w.div_ceil(4));
    check(
        "source",
        src.bytes.len(),
        rows,
        src.pitch,
        cols.checked_mul(BLOCK16),
    )?;
    check(
        "destination",
        dst_bytes.len(),
        h,
        dst_pitch,
        w.checked_mul(TEXEL),
    )?;
    for by in 0..rows {
        for bx in 0..cols {
            let at = by
                .checked_mul(src.pitch)
                .and_then(|o| o.checked_add(bx.checked_mul(BLOCK16)?));
            let Some(block) = at
                .and_then(|o| src.bytes.get(o..))
                .and_then(<[u8]>::first_chunk::<16>)
            else {
                continue;
            };
            let alpha = u64::from_le_bytes(block.first_chunk::<8>().copied().unwrap_or([0; 8]));
            let colour = block.last_chunk::<8>().copied().unwrap_or([0; 8]);
            let e0 = u32::from(u16::from_le_bytes([colour[0], colour[1]]));
            let e1 = u32::from(u16::from_le_bytes([colour[2], colour[3]]));
            let indices = u32::from_le_bytes([colour[4], colour[5], colour[6], colour[7]]);
            let pal = palette(e0, e1);
            for i in 0..BLOCK_TEXELS {
                let (Some(y), Some(x)) = (
                    by.checked_mul(4).map(|y| y + i / 4),
                    bx.checked_mul(4).map(|x| x + i % 4),
                ) else {
                    continue;
                };
                if y >= h || x >= w {
                    continue;
                }
                let index = (indices >> (2 * i)) & 3;
                let nibble = (alpha >> (4 * i)) & 0xf;
                let texel = pal.get(index as usize).copied().unwrap_or(0)
                    | u32::try_from(nibble * 0x11).unwrap_or(0) << 24;
                let at = y
                    .checked_mul(dst_pitch)
                    .and_then(|o| o.checked_add(x.checked_mul(TEXEL)?));
                if let Some(out) = at
                    .and_then(|o| dst_bytes.get_mut(o..))
                    .and_then(<[u8]>::first_chunk_mut::<4>)
                {
                    *out = texel.to_le_bytes();
                }
            }
        }
    }
    Ok(())
}

/// The DXT encoder blit (`keep_colour == false`) and
/// The DXT encoder blit (`keep_colour`): encodes an `ARGB 8888`
/// rect into DXT5 blocks.
///
/// # Errors
///
/// [`CopyError::Short`] when either surface ends before the rect does.
pub fn to_dxt5(
    dst: BlocksMut<'_>,
    src: Blocks<'_>,
    width: u32,
    height: u32,
    keep_colour: bool,
) -> Result<(), CopyError> {
    let BlocksMut {
        bytes: dst_bytes,
        pitch: dst_pitch,
    } = dst;
    let (w, h) = (usize_of(width), usize_of(height));
    let (rows, cols) = (h.div_ceil(4), w.div_ceil(4));
    check(
        "source",
        src.bytes.len(),
        h,
        src.pitch,
        w.checked_mul(TEXEL),
    )?;
    check(
        "destination",
        dst_bytes.len(),
        rows,
        dst_pitch,
        cols.checked_mul(BLOCK16),
    )?;
    for by in 0..rows {
        for bx in 0..cols {
            let mut texels = [0u32; BLOCK_TEXELS];
            let mut last = 0u32;
            for (i, t) in texels.iter_mut().enumerate() {
                let y = by * 4 + i / 4;
                let x = bx * 4 + i % 4;
                if y < h && x < w {
                    let at = y
                        .checked_mul(src.pitch)
                        .and_then(|o| o.checked_add(x.checked_mul(TEXEL)?));
                    last = read_u32(src.bytes, at).unwrap_or(last);
                }
                *t = last;
            }
            let block =
                compress_block(texels, AlphaEnc::Interpolated, AlphaMod::None).to_le_bytes();
            let at = by
                .checked_mul(dst_pitch)
                .and_then(|o| o.checked_add(bx.checked_mul(BLOCK16)?));
            let len = if keep_colour { 8 } else { BLOCK16 };
            if let (Some(out), Some(bytes)) = (
                at.and_then(|o| dst_bytes.get_mut(o..))
                    .and_then(|d| d.get_mut(..len)),
                block.get(..len),
            ) {
                out.copy_from_slice(bytes);
            }
        }
    }
    Ok(())
}
