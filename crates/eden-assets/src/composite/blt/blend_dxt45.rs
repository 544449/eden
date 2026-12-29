//! The blends from a DXT5 source: the DXT4/5 blend
//! (DXT5 ← DXT5, op 3, the slot-1 dye step) and
//! The DXT4/5 blend to RGBA (DXT1 ← DXT5, op 3, the slot-0 dye step).

//!
//! Both classify the source's alpha half first ([`AlphaHalf::opaque`],
//! [`AlphaHalf::clear`]), then blend per texel with the source alpha as the
//! weight, `w = (a·15 + 0x80) / 255`, and keep the destination's alpha.
//!
//! **The DXT4/5 blend**, per block:
//! - opaque source: the source's colour half replaces the destination's;
//!   the destination's alpha half stays;
//! - transparent source: the destination stays;
//! - otherwise texel `i` is `mix(dst, src, w) | dst alpha`, re-encoded as
//!   DXT5.
//!
//! **the DXT4/5 blend to RGBA**,
//! per block:
//! - opaque source **and** a 4-colour destination: the source's colour half
//!   is copied;
//! - transparent source: the destination stays;
//! - otherwise texel `i` is `mix(dst, src, w) | dst alpha` (255, or 0 at a
//!   3-colour destination's index 3), re-encoded as DXT1.

use super::blend_dxt1::store;
use super::block::{AlphaHalf, ColourHalf, alpha_weight, mix};
use super::copy::{BLOCK8, BLOCK16, Blocks, BlocksMut, CopyError, for_each_block};
use crate::texture::dxt_encode::{AlphaEnc, AlphaMod, BLOCK_TEXELS, compress_block};

/// The DXT4/5 blend.
///
/// # Errors
///
/// [`CopyError::Short`] when either surface ends before the rect does.
pub fn blend_dxt45(
    dst: BlocksMut<'_>,
    src: Blocks<'_>,
    width: u32,
    height: u32,
) -> Result<(), CopyError> {
    for_each_block(dst, BLOCK16, src, BLOCK16, width, height, |d, s| {
        let (s_alpha, s_colour) = s.split_at(8);
        let sa = AlphaHalf::read(s_alpha);
        if sa.opaque() {
            if let Some(colour) = d.get_mut(8..) {
                colour.copy_from_slice(s_colour);
            }
            return;
        }
        if sa.clear() {
            return;
        }
        let (d_alpha, d_colour) = d.split_at(8);
        let da = AlphaHalf::read(d_alpha);
        let (sc, dc) = (ColourHalf::read(s_colour), ColourHalf::read(d_colour));
        let (sp, dp) = (sc.palette(), dc.palette());
        let mut texels = [0u32; BLOCK_TEXELS];
        for (i, t) in texels.iter_mut().enumerate() {
            let w = alpha_weight(sa.alpha(i));
            let d_a = da.alpha(i) << 24;
            let dcol = dp.get(dc.index(i)).copied().unwrap_or(0);
            let scol = sp.get(sc.index(i)).copied().unwrap_or(0);
            *t = mix(dcol, scol, w) | d_a;
        }
        store(
            d,
            &compress_block(texels, AlphaEnc::Interpolated, AlphaMod::None),
        );
    })
}

/// The DXT4/5 blend to RGBA.
///
/// # Errors
///
/// [`CopyError::Short`] when either surface ends before the rect does.
pub fn blend_dxt45_to_1(
    dst: BlocksMut<'_>,
    src: Blocks<'_>,
    width: u32,
    height: u32,
) -> Result<(), CopyError> {
    for_each_block(dst, BLOCK8, src, BLOCK16, width, height, |d, s| {
        let (s_alpha, s_colour) = s.split_at(8);
        let sa = AlphaHalf::read(s_alpha);
        let dc = ColourHalf::read(d);
        if sa.opaque() && dc.four_colour() {
            d.copy_from_slice(s_colour);
            return;
        }
        if sa.clear() {
            return;
        }
        let sc = ColourHalf::read(s_colour);
        let (sp, dp) = (sc.palette(), dc.palette_dxt1());
        let mut texels = [0u32; BLOCK_TEXELS];
        for (i, t) in texels.iter_mut().enumerate() {
            let w = alpha_weight(sa.alpha(i));
            let dcol = dp.get(dc.index(i)).copied().unwrap_or(0);
            let scol = sp.get(sc.index(i)).copied().unwrap_or(0);
            *t = mix(dcol, scol, w) | (dcol & 0xff00_0000);
        }
        store(d, &compress_block(texels, AlphaEnc::Dxt1, AlphaMod::None));
    })
}
