//! The blends into a DXT1 destination: the DXT1 blend (DXT1 ← DXT1,
//! op 1) and the DXT2/3 blend to RGBA (DXT1 ← DXT3, op 1).

//!
//! **the DXT1 blend**, per block:
//! - a 4-colour source (`c1 < c0`) is copied;
//! - a 3-colour source whose indices are all 3 (fully transparent) leaves the
//!   destination as it is;
//! - otherwise each texel is the source's palette entry (alpha 255), or the
//!   destination's ([`ColourHalf::palette_dxt1`]) where the source index is
//!   3, and the 16 texels are re-encoded as DXT1.
//!
//! **the DXT2/3 blend to RGBA**, per
//! block:
//! - an alpha half of all `0xff` copies the source's colour half;
//! - an alpha half of all `0` leaves the destination;
//! - otherwise texel `i` with source nibble `w` is
//!   `mix(dst, src, w) | (w·0x11) << 24 | dst alpha`, where the destination
//!   alpha is 255 except a 3-colour destination's index 3, and the 16 texels
//!   are re-encoded as DXT1 (so a texel is opaque when either side is).

// `w · 0x11` with `w` a 4-bit weight is the only arithmetic here.
#![allow(clippy::arithmetic_side_effects)]

use super::block::{ColourHalf, explicit_nibble, mix};
use super::copy::{BLOCK8, BLOCK16, Blocks, BlocksMut, CopyError, for_each_block};
use crate::texture::dxt_encode::{AlphaEnc, AlphaMod, BLOCK_TEXELS, EncodedBlock, compress_block};

/// Writes an encoded block over `d`.
pub(super) fn store(d: &mut [u8], block: &EncodedBlock) {
    let bytes = block.to_le_bytes();
    if let (Some(out), Some(src)) = (d.get_mut(..block.byte_len()), bytes.get(..block.byte_len())) {
        out.copy_from_slice(src);
    }
}

/// The DXT1 blend.
///
/// # Errors
///
/// [`CopyError::Short`] when either surface ends before the rect does.
pub fn blend_dxt1(
    dst: BlocksMut<'_>,
    src: Blocks<'_>,
    width: u32,
    height: u32,
) -> Result<(), CopyError> {
    for_each_block(dst, BLOCK8, src, BLOCK8, width, height, |d, s| {
        let sc = ColourHalf::read(s);
        if sc.four_colour() {
            d.copy_from_slice(s);
            return;
        }
        if sc.indices == u32::MAX {
            return;
        }
        let dc = ColourHalf::read(d);
        let sp = sc.palette_dxt1();
        let dp = dc.palette_dxt1();
        let mut texels = [0u32; BLOCK_TEXELS];
        for (i, t) in texels.iter_mut().enumerate() {
            let si = sc.index(i);
            *t = if si == 3 {
                dp.get(dc.index(i)).copied().unwrap_or(0)
            } else {
                sp.get(si).copied().unwrap_or(0)
            };
        }
        store(d, &compress_block(texels, AlphaEnc::Dxt1, AlphaMod::None));
    })
}

/// The DXT2/3 blend to RGBA.
///
/// # Errors
///
/// [`CopyError::Short`] when either surface ends before the rect does.
pub fn blend_dxt23_to_1(
    dst: BlocksMut<'_>,
    src: Blocks<'_>,
    width: u32,
    height: u32,
) -> Result<(), CopyError> {
    for_each_block(dst, BLOCK8, src, BLOCK16, width, height, |d, s| {
        let (alpha, colour) = s.split_at(8);
        if alpha.iter().all(|&b| b == 0xff) {
            d.copy_from_slice(colour);
            return;
        }
        if alpha.iter().all(|&b| b == 0) {
            return;
        }
        let sc = ColourHalf::read(colour);
        let dc = ColourHalf::read(d);
        let sp = sc.palette();
        let dp = dc.palette_dxt1();
        let mut texels = [0u32; BLOCK_TEXELS];
        for (i, t) in texels.iter_mut().enumerate() {
            let w = explicit_nibble(alpha, i);
            let dcol = dp.get(dc.index(i)).copied().unwrap_or(0);
            let scol = sp.get(sc.index(i)).copied().unwrap_or(0);
            *t = mix(dcol, scol, w) | (w * 0x11) << 24 | (dcol & 0xff00_0000);
        }
        store(d, &compress_block(texels, AlphaEnc::Dxt1, AlphaMod::None));
    })
}
