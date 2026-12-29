//! Executing a [`TextureBlit`] in the client's block domain: the plan's
//! blits run on DXT textures through the client's own blitters
//! ([`super::blt`]), so the atlas comes out as the bytes the client uploads.

//!
//! [`execute`](super::exec::execute) (RGBA) stays the renderer's path; this
//! is the path a gMod hash of a composite atlas needs.
//!
//! # The control flow (the texture blit)
//!
//! ```text
//! work = mask ? { t = create(DXT5, {max(w,h), h});
//!                 blt(t, {0,0}, src,  0);     // the texture blt, whole image
//!                 blt(t, {0,0}, mask, 4); }
//!             : duplicate(src);
//! colour->Adjust(work);                       // the DXT colour adjust, every level
//! for step: blt(atlas, step.dest, step.source, step.src_rect, step.op);
//! ```
//!
//! # One blit (the texture blit → the texture's blit → the image blit)
//!
//! [`blt`] follows the blit:
//! - the destination position is clamped to the destination's extent;
//! - the source rect's right/bottom edges are clamped to the source's extent
//!   and to the room left in the destination;
//! - an empty rect blits nothing;
//! - the blitter is [`find_blitters`]'s route: direct, or the two passes
//!   through an `ARGB 8888` temporary;
//! - **the whole-texture case** (same extent, whole source, at the origin):
//!   every level both have is blitted whole, sub-block levels included, and
//!   the mip generator makes the destination's remaining levels;
//! - **the rect case** (the blit with rects): each level is
//!   blitted with the position and rect halved, while the rect stays on the
//!   block grid of both textures and the source has the level. From the
//!   first level where it does not, every remaining destination level has
//!   its bounding block rect (halved per level, rounded outward) rebuilt
//!   from the level above by the subrect regeneration, which is
//!   one mip generator step on that subrect ([`super::blt::shrink`]).
//!
//! A simplification of the rect case: the client blits a partially aligned
//! level's aligned **interior** and regenerates only the border strips around
//! it (the image blit's per-level phase tests); Eden regenerates the whole
//! bounding rect from the first unaligned level on, except level 0, which has
//! no level above it: there only the aligned interior is blitted. The two agree
//! whenever a rect is on the grid until it leaves it entirely, which every
//! composite rect (multiples of 64, or 32 at half resolution) is.
//!
//! Assumed: the work texture has as many levels as the colour image.
//!
//! # Untrusted input
//!
//! Textures are built by [`BlockTexture::new`] or checked by
//! [`BlockTexture::from_levels`] (every level's length against its extent);
//! extents are capped by [`crate::texture::DEFAULT_DIMENSION_CAP`]. Every
//! kernel bounds-checks its two surfaces before writing ([`CopyError`]).

use thiserror::Error;

use super::blt::adjust::{adjust_dxt_other, adjust_dxt1};
use super::blt::copy::{BLOCK8, BLOCK16, Blocks, BlocksMut, CopyError};
use super::blt::shrink::{Axis, ShrinkFormat, shrink};
use super::blt::{
    BltFormat, Kernel, Registration, Route, blend_dxt1, blend_dxt45, blend_to_dxt, copy,
    find_blitters, op,
};
use super::layout::Rect;
use super::plan::{BlitSource, TextureBlit};
use crate::texture::{DEFAULT_DIMENSION_CAP, TextureFormat};

/// Why a block-domain blit failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
pub enum ExecBlocksError {
    /// No blitter routes `(dst, src, op)`; the client stops here.
    #[error("no blitter for {dst:?} <- {src:?}, op {op}")]
    Unrouted {
        /// Destination format.
        dst: BltFormat,
        /// Source format.
        src: BltFormat,
        /// Op.
        op: u8,
    },
    /// The route needs a blitter Eden does not implement yet.
    #[error("the blitter for {dst:?} <- {src:?}, op {op} is not implemented")]
    Unimplemented {
        /// Destination format.
        dst: BltFormat,
        /// Source format.
        src: BltFormat,
        /// Op.
        op: u8,
    },
    /// The destination's format has no mip shrinker Eden implements yet.
    #[error("no mip shrinker for {0:?} is implemented")]
    NoShrinker(BltFormat),
    /// A level's bytes disagree with its extent, or the extent is too large.
    #[error("texture level {level} is {have} bytes; its extent needs {need}")]
    Layout {
        /// The level.
        level: usize,
        /// Bytes the extent needs.
        need: usize,
        /// Bytes given.
        have: usize,
    },
    /// A dyed plan with no mask image supplied.
    #[error("the plan has a work texture but no mask image was given")]
    MissingMask,
    /// A dye on a format with no adjuster (`DXTL`, `DXTA`, `DXTN`,
    /// `ARGB`).
    #[error("no adjuster for {0:?}")]
    NoAdjuster(BltFormat),
    /// A kernel refused its surfaces.
    #[error(transparent)]
    Copy(#[from] CopyError),
}

/// A texture in the blit domain: a format, an extent and its mip chain,
/// each level's rows tightly packed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockTexture {
    format: BltFormat,
    width: u32,
    height: u32,
    levels: Vec<Vec<u8>>,
}

/// Bytes per block (or per `ARGB` texel) and the block side.
const fn unit(format: BltFormat) -> (usize, u32) {
    match format {
        BltFormat::Argb8888 => (4, 1),
        BltFormat::Block(TextureFormat::Dxt1 | TextureFormat::Dxta) => (BLOCK8, 4),
        BltFormat::Block(_) => (BLOCK16, 4),
    }
}

/// `(width, height)` of `level`: halved per level, at least 1.
fn level_dims(width: u32, height: u32, level: usize) -> (u32, u32) {
    let shift = u32::try_from(level).unwrap_or(u32::MAX);
    (
        width.checked_shr(shift).unwrap_or(0).max(1),
        height.checked_shr(shift).unwrap_or(0).max(1),
    )
}

/// Row pitch and total bytes of a `width × height` level.
fn level_layout(format: BltFormat, width: u32, height: u32) -> Option<(usize, usize)> {
    let (bytes, side) = unit(format);
    let cols = usize::try_from(width.div_ceil(side)).ok()?;
    let rows = usize::try_from(height.div_ceil(side)).ok()?;
    let pitch = cols.checked_mul(bytes)?;
    Some((pitch, pitch.checked_mul(rows)?))
}

impl BlockTexture {
    /// A zeroed texture of `level_count` levels (at least 1). The client leaves
    /// the contents undefined; zero is Eden's choice, as in [`super::exec`].
    ///
    /// # Errors
    ///
    /// [`ExecBlocksError::Layout`] when an extent exceeds
    /// [`DEFAULT_DIMENSION_CAP`].
    pub fn new(
        format: BltFormat,
        width: u32,
        height: u32,
        level_count: usize,
    ) -> Result<Self, ExecBlocksError> {
        let mut levels = Vec::new();
        for level in 0..level_count.max(1) {
            let (w, h) = level_dims(width, height, level);
            let size = Self::checked_size(format, w, h, level)?;
            levels.push(vec![0u8; size]);
        }
        Ok(Self {
            format,
            width,
            height,
            levels,
        })
    }

    /// A texture over existing levels, each checked against its extent.
    ///
    /// # Errors
    ///
    /// [`ExecBlocksError::Layout`] for a level of the wrong length, an
    /// extent above [`DEFAULT_DIMENSION_CAP`], or no levels.
    pub fn from_levels(
        format: BltFormat,
        width: u32,
        height: u32,
        levels: Vec<Vec<u8>>,
    ) -> Result<Self, ExecBlocksError> {
        if levels.is_empty() {
            return Err(ExecBlocksError::Layout {
                level: 0,
                need: 1,
                have: 0,
            });
        }
        for (level, bytes) in levels.iter().enumerate() {
            let (w, h) = level_dims(width, height, level);
            let need = Self::checked_size(format, w, h, level)?;
            if bytes.len() != need {
                return Err(ExecBlocksError::Layout {
                    level,
                    need,
                    have: bytes.len(),
                });
            }
        }
        Ok(Self {
            format,
            width,
            height,
            levels,
        })
    }

    fn checked_size(
        format: BltFormat,
        w: u32,
        h: u32,
        level: usize,
    ) -> Result<usize, ExecBlocksError> {
        let too_big = ExecBlocksError::Layout {
            level,
            need: usize::MAX,
            have: 0,
        };
        let cap = u32::from(DEFAULT_DIMENSION_CAP);
        if w > cap || h > cap {
            return Err(too_big);
        }
        level_layout(format, w, h)
            .map(|(_, size)| size)
            .ok_or(too_big)
    }

    /// The format.
    pub fn format(&self) -> BltFormat {
        self.format
    }

    /// Level 0's extent.
    pub fn dims(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The levels' bytes, level 0 first.
    pub fn levels(&self) -> &[Vec<u8>] {
        &self.levels
    }
}

/// What one [`blt`] wrote.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Blitted {
    /// Levels blitted directly, from level 0; 0 means the clamped rect was
    /// empty.
    pub levels: usize,
    /// The levels after those, rebuilt from the level above by the
    /// shrinker (the subrect regeneration / the mip generator).
    pub regenerated: usize,
}

/// A surface view of `tex`'s `level` from texel `(x, y)`.
fn view_at(
    format: BltFormat,
    width: u32,
    height: u32,
    level: usize,
    x: u32,
    y: u32,
) -> Option<(usize, usize)> {
    let (w, h) = level_dims(width, height, level);
    let (pitch, _) = level_layout(format, w, h)?;
    let (bytes, side) = unit(format);
    let row = usize::try_from(y.checked_div(side)?)
        .ok()?
        .checked_mul(pitch)?;
    let col = usize::try_from(x.checked_div(side)?)
        .ok()?
        .checked_mul(bytes)?;
    Some((row.checked_add(col)?, pitch))
}

/// Runs one registered blitter.
fn run(
    reg: Registration,
    dst: BlocksMut<'_>,
    src: Blocks<'_>,
    w: u32,
    h: u32,
) -> Result<(), ExecBlocksError> {
    let Some(kernel) = reg.kernel else {
        return Err(ExecBlocksError::Unimplemented {
            dst: reg.dst,
            src: reg.src,
            op: reg.op,
        });
    };
    let result = match kernel {
        Kernel::Copy16 => copy::non_converting(dst, src, BLOCK16, w, h),
        Kernel::Copy8 => copy::non_converting(dst, src, BLOCK8, w, h),
        Kernel::Dxt35PreserveDestRgb => copy::dxt35_preserve_dest_rgb(dst, src, w, h),
        Kernel::DxtaTo5PreserveDestRgb => copy::dxta_to_5(dst, src, w, h, true),
        Kernel::DxtaTo5 => copy::dxta_to_5(dst, src, w, h, false),
        Kernel::Dxt1To5 => copy::dxt1_to_5(dst, src, w, h),
        Kernel::BlendDxt1 => blend_dxt1::blend_dxt1(dst, src, w, h),
        Kernel::BlendDxt3To1 => blend_dxt1::blend_dxt23_to_1(dst, src, w, h),
        Kernel::BlendDxt5 => blend_dxt45::blend_dxt45(dst, src, w, h),
        Kernel::BlendDxt5To1 => blend_dxt45::blend_dxt45_to_1(dst, src, w, h),
        Kernel::FromDxt3 => blend_to_dxt::from_dxt3(dst, src, w, h),
        Kernel::ToDxt5 => blend_to_dxt::to_dxt5(dst, src, w, h, false),
        Kernel::ToDxt5PreserveDestRgb => blend_to_dxt::to_dxt5(dst, src, w, h, true),
    };
    result.map_err(ExecBlocksError::from)
}

/// Whether a rect at a level stays on block boundaries for `format`.
fn aligned(format: BltFormat, x: u32, y: u32, w: u32, h: u32) -> bool {
    let (_, side) = unit(format);
    let ok = |v: u32| v.is_multiple_of(side);
    w > 0 && h > 0 && ok(x) && ok(y) && ok(w) && ok(h)
}

/// The texture blit: see the module docs.
///
/// # Errors
///
/// [`ExecBlocksError::Unrouted`] / [`ExecBlocksError::Unimplemented`] when the
/// pair has no (implemented) blitter; [`ExecBlocksError::Copy`] if a kernel
/// refuses its surfaces.
pub fn blt(
    dst: &mut BlockTexture,
    pos: (u32, u32),
    src: &BlockTexture,
    rect: Rect,
    op: u8,
) -> Result<Blitted, ExecBlocksError> {
    let route = find_blitters(dst.format, src.format, op).ok_or(ExecBlocksError::Unrouted {
        dst: dst.format,
        src: src.format,
        op,
    })?;
    // the blit's clamps.
    let px = pos.0.min(dst.width);
    let py = pos.1.min(dst.height);
    let x1 = rect
        .x1
        .min(src.width)
        .min(dst.width.saturating_sub(px).saturating_add(rect.x0));
    let y1 = rect
        .y1
        .min(src.height)
        .min(dst.height.saturating_sub(py).saturating_add(rect.y0));
    if x1 <= rect.x0 || y1 <= rect.y0 {
        return Ok(Blitted::default());
    }
    let (w0, h0) = (x1.saturating_sub(rect.x0), y1.saturating_sub(rect.y0));
    // the blit's whole-texture case: same extent, the whole source, at the
    // origin. Every shared level is blitted whole (a partial block is still
    // a block), and the mip generate makes the destination's remaining levels.
    let whole = (px, py) == (0, 0)
        && (rect.x0, rect.y0) == (0, 0)
        && (w0, h0) == (src.width, src.height)
        && (dst.width, dst.height) == (src.width, src.height);
    // The destination's bounding rect in blocks: the blit halves it per level,
    // rounding outward, and regenerates it once direct blitting stops.
    let side = unit(dst.format).1;
    let mut bounds = (
        px.checked_div(side).unwrap_or(0),
        py.checked_div(side).unwrap_or(0),
        px.saturating_add(w0).div_ceil(side),
        py.saturating_add(h0).div_ceil(side),
    );
    let mut done = Blitted::default();
    let mut direct = true;
    for level in 0..dst.levels.len() {
        if level > 0 {
            bounds = (
                bounds.0 >> 1,
                bounds.1 >> 1,
                bounds.2.div_ceil(2),
                bounds.3.div_ceil(2),
            );
        }
        let shift = u32::try_from(level).unwrap_or(u32::MAX);
        let half = |v: u32| v.checked_shr(shift).unwrap_or(0).max(1);
        let at = |v: u32| v.checked_shr(shift).unwrap_or(0);
        let (dx, dy, sx, sy) = (at(px), at(py), at(rect.x0), at(rect.y0));
        let (w, h) = (half(w0), half(h0));
        direct = direct
            && level < src.levels.len()
            && (whole || (aligned(dst.format, dx, dy, w, h) && aligned(src.format, sx, sy, w, h)));
        if direct {
            blt_level(dst, (dx, dy), src, (sx, sy), (w, h), level, route)?;
            done.levels = done.levels.saturating_add(1);
        } else if level == 0 {
            // Level 0 has no level above it to regenerate from: blit its
            // block-aligned interior, as the client's per-level phase test does.
            let side = unit(dst.format).1.max(unit(src.format).1);
            let trim = |v: u32| v.saturating_sub(v.checked_rem(side).unwrap_or(0));
            let (aw, ah) = (trim(w), trim(h));
            if aligned(dst.format, dx, dy, aw, ah) && aligned(src.format, sx, sy, aw, ah) {
                blt_level(dst, (dx, dy), src, (sx, sy), (aw, ah), level, route)?;
                done.levels = done.levels.saturating_add(1);
            }
        } else {
            regenerate(dst, level, bounds)?;
            done.regenerated = done.regenerated.saturating_add(1);
        }
    }
    Ok(done)
}

/// The subrect regeneration: rebuilds the blocks
/// `bounds = (x0, y0, x1, y1)` of `level` from the destination's own
/// `level − 1` with the format's shrinker, as the mip generator does for one
/// level. The source extent is `8·(x1 − x0)` × `8·(y1 − y0)` texels, clamped
/// to the previous level's extent.
fn regenerate(
    dst: &mut BlockTexture,
    level: usize,
    bounds: (u32, u32, u32, u32),
) -> Result<(), ExecBlocksError> {
    let format = match dst.format {
        BltFormat::Block(TextureFormat::Dxt1) => ShrinkFormat::Dxt1,
        BltFormat::Block(TextureFormat::Dxt5) => ShrinkFormat::Dxt5,
        other => return Err(ExecBlocksError::NoShrinker(other)),
    };
    let Some(prev_level) = level.checked_sub(1) else {
        return Ok(());
    };
    let (pw, ph) = level_dims(dst.width, dst.height, prev_level);
    let (x0, y0, x1, y1) = bounds;
    let size = (
        x1.saturating_sub(x0).saturating_mul(8).min(pw),
        y1.saturating_sub(y0).saturating_mul(8).min(ph),
    );
    let next = ((size.0 >> 1).max(1), (size.1 >> 1).max(1));
    let Some(axis) = Axis::between(size, next) else {
        return Ok(());
    };
    let short = |side: &'static str| {
        ExecBlocksError::Copy(CopyError::Short {
            side,
            need: usize::MAX,
            have: 0,
        })
    };
    let (s_at, s_pitch) = view_at(
        dst.format,
        dst.width,
        dst.height,
        prev_level,
        x0.saturating_mul(8),
        y0.saturating_mul(8),
    )
    .ok_or_else(|| short("source"))?;
    let (d_at, d_pitch) = view_at(
        dst.format,
        dst.width,
        dst.height,
        level,
        x0.saturating_mul(4),
        y0.saturating_mul(4),
    )
    .ok_or_else(|| short("destination"))?;
    // The two levels are distinct vectors; split the borrow.
    let (head, tail) = dst.levels.split_at_mut(level);
    let s_bytes = head
        .get(prev_level)
        .and_then(|l| l.get(s_at..))
        .ok_or_else(|| short("source"))?;
    let d_bytes = tail
        .first_mut()
        .and_then(|l| l.get_mut(d_at..))
        .ok_or_else(|| short("destination"))?;
    shrink(
        format,
        axis,
        BlocksMut {
            bytes: d_bytes,
            pitch: d_pitch,
        },
        Blocks {
            bytes: s_bytes,
            pitch: s_pitch,
        },
        next.0,
        next.1,
    )?;
    Ok(())
}

/// One level of one blit.
fn blt_level(
    dst: &mut BlockTexture,
    (dx, dy): (u32, u32),
    src: &BlockTexture,
    (sx, sy): (u32, u32),
    (w, h): (u32, u32),
    level: usize,
    route: Route,
) -> Result<(), ExecBlocksError> {
    let short = |side: &'static str| {
        ExecBlocksError::Copy(CopyError::Short {
            side,
            need: usize::MAX,
            have: 0,
        })
    };
    let (s_at, s_pitch) =
        view_at(src.format, src.width, src.height, level, sx, sy).ok_or_else(|| short("source"))?;
    let (d_at, d_pitch) = view_at(dst.format, dst.width, dst.height, level, dx, dy)
        .ok_or_else(|| short("destination"))?;
    let s_bytes = src
        .levels
        .get(level)
        .and_then(|l| l.get(s_at..))
        .ok_or_else(|| short("source"))?;
    let d_bytes = dst
        .levels
        .get_mut(level)
        .and_then(|l| l.get_mut(d_at..))
        .ok_or_else(|| short("destination"))?;
    let src_view = Blocks {
        bytes: s_bytes,
        pitch: s_pitch,
    };
    match route {
        Route::Direct(reg) => run(
            *reg,
            BlocksMut {
                bytes: d_bytes,
                pitch: d_pitch,
            },
            src_view,
            w,
            h,
        ),
        Route::TwoPass { decode, encode } => {
            let mut temp = BlockTexture::new(BltFormat::Argb8888, w, h, 1)?;
            let (t_pitch, _) =
                level_layout(BltFormat::Argb8888, w, h).ok_or_else(|| short("temporary"))?;
            let t_bytes = temp.levels.get_mut(0).ok_or_else(|| short("temporary"))?;
            run(
                *decode,
                BlocksMut {
                    bytes: t_bytes,
                    pitch: t_pitch,
                },
                src_view,
                w,
                h,
            )?;
            run(
                *encode,
                BlocksMut {
                    bytes: d_bytes,
                    pitch: d_pitch,
                },
                Blocks {
                    bytes: t_bytes,
                    pitch: t_pitch,
                },
                w,
                h,
            )
        }
    }
}

/// The block dye on every level.
///
/// # Errors
///
/// [`ExecBlocksError::NoAdjuster`] for a format without an adjuster.
pub fn adjust(tex: &mut BlockTexture, rows: &[[i32; 4]; 3]) -> Result<(), ExecBlocksError> {
    let dye: fn(&mut [u8], &[[i32; 4]; 3]) = match tex.format {
        BltFormat::Block(TextureFormat::Dxt1) => adjust_dxt1,
        BltFormat::Block(
            TextureFormat::Dxt2 | TextureFormat::Dxt3 | TextureFormat::Dxt4 | TextureFormat::Dxt5,
        ) => adjust_dxt_other,
        other => return Err(ExecBlocksError::NoAdjuster(other)),
    };
    for level in &mut tex.levels {
        dye(level, rows);
    }
    Ok(())
}

/// Runs a [`TextureBlit`] into `atlas` in the block domain: the work
/// texture, the dye, then the steps in issue order. Returns, per step, what
/// [`blt`] wrote.
///
/// # Errors
///
/// [`ExecBlocksError::MissingMask`] for a dyed plan without its mask; any
/// error of [`blt`] or [`adjust`].
pub fn execute_blocks(
    atlas: &mut BlockTexture,
    blit: &TextureBlit,
    colour: &BlockTexture,
    mask: Option<&BlockTexture>,
) -> Result<Vec<Blitted>, ExecBlocksError> {
    let rows = blit.colour.map(|shift| *shift.matrix().to_fixed().rows());
    let work = match (blit.work, rows) {
        (Some(spec), _) => {
            let mask = mask.ok_or(ExecBlocksError::MissingMask)?;
            let mut work = BlockTexture::new(
                BltFormat::Block(TextureFormat::Dxt5),
                spec.width,
                spec.height,
                colour.levels.len(),
            )?;
            blt(&mut work, (0, 0), colour, whole(colour), op::COPY)?;
            blt(&mut work, (0, 0), mask, whole(mask), op::PRESERVE_DEST_RGB)?;
            if let Some(rows) = &rows {
                adjust(&mut work, rows)?;
            }
            Some(work)
        }
        (None, Some(rows)) => {
            let mut work = colour.clone();
            adjust(&mut work, &rows)?;
            Some(work)
        }
        (None, None) => None,
    };
    let mut out = Vec::with_capacity(blit.steps.len());
    for step in &blit.steps {
        let source = match (step.source, work.as_ref()) {
            (BlitSource::Work, Some(work)) => work,
            _ => colour,
        };
        let placed = step.placed;
        out.push(blt(
            atlas,
            (placed.dest_x, placed.dest_y),
            source,
            placed.src,
            step.op.raw(),
        )?);
    }
    Ok(out)
}

/// The whole of `tex` as a source rect.
fn whole(tex: &BlockTexture) -> Rect {
    Rect {
        x0: 0,
        y0: 0,
        x1: tex.width,
        y1: tex.height,
    }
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
    use crate::texture::dxt_encode::{AlphaEnc, AlphaMod, compress_block};

    const DXT5: BltFormat = BltFormat::Block(TextureFormat::Dxt5);
    const DXT3: BltFormat = BltFormat::Block(TextureFormat::Dxt3);
    const DXTL: BltFormat = BltFormat::Block(TextureFormat::Dxtl);

    /// A texture whose level-0 block `i` is filled with `base + i`.
    fn numbered(format: BltFormat, w: u32, h: u32, levels: usize, base: u8) -> BlockTexture {
        let mut t = BlockTexture::new(format, w, h, levels).unwrap();
        let (bytes, _) = unit(format);
        for (i, block) in t.levels[0].chunks_mut(bytes).enumerate() {
            block.fill(base.wrapping_add(i as u8));
        }
        t
    }

    fn rect(x0: u32, y0: u32, x1: u32, y1: u32) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    #[test]
    fn a_copy_lands_at_its_block_position_on_every_aligned_level() {
        let mut atlas = BlockTexture::new(DXT5, 16, 16, 2).unwrap();
        let src = numbered(DXT5, 8, 8, 2, 0x10);
        let done = blt(&mut atlas, (8, 8), &src, rect(0, 0, 8, 8), op::COPY).unwrap();
        // Level 1 is 4x4 at (4, 4): still one aligned block.
        assert_eq!(done.levels, 2);
        // Level 0: blocks (2,2) (3,2) (2,3) (3,3) of a 4-block-wide atlas.
        let first = |i: usize| atlas.levels[0][i * 16];
        assert_eq!(
            [first(10), first(11), first(14), first(15)],
            [0x10, 0x11, 0x12, 0x13]
        );
        assert_eq!(first(0), 0);
    }

    /// `shrink` of `src`'s level `from` (its top-left `w × h` source
    /// texels) into a fresh block of `format`.
    fn shrunk(tex: &BlockTexture, from: usize, size: (u32, u32), at: usize) -> Vec<u8> {
        let (w, h) = level_dims(tex.width, tex.height, from);
        let (pitch, _) = level_layout(tex.format, w, h).unwrap();
        let mut out = vec![0u8; 16];
        let next = ((size.0 >> 1).max(1), (size.1 >> 1).max(1));
        shrink(
            ShrinkFormat::Dxt5,
            Axis::between(size, next).unwrap(),
            BlocksMut {
                bytes: &mut out,
                pitch: 16,
            },
            Blocks {
                bytes: &tex.levels[from][at..],
                pitch,
            },
            next.0,
            next.1,
        )
        .unwrap();
        out
    }

    #[test]
    fn levels_off_the_block_grid_are_regenerated_from_the_level_above() {
        let mut atlas = numbered(DXT5, 16, 16, 3, 0x80);
        let src = numbered(DXT5, 4, 4, 3, 0x20);
        // Level 1 would be a 2x2 rect at (2, 2): off the grid, so the
        // client's subrect regeneration rebuilds the bounding block (0, 0) of
        // level 1 from level 0's top-left 8x8, and level 2 from level 1.
        let done = blt(&mut atlas, (4, 4), &src, rect(0, 0, 4, 4), op::COPY).unwrap();
        assert_eq!(
            done,
            Blitted {
                levels: 1,
                regenerated: 2
            }
        );
        assert_eq!(
            atlas.levels[0][5 * 16],
            0x20,
            "level 0 blitted at block (1, 1)"
        );
        assert_eq!(atlas.levels[1][..16], shrunk(&atlas, 0, (8, 8), 0));
        assert_eq!(atlas.levels[2][..16], shrunk(&atlas, 1, (8, 8), 0));
    }

    /// Fails if an unaligned level-0 rect goes to the regeneration, which
    /// has no level above level 0 and writes nothing.
    #[test]
    fn an_unaligned_level_0_rect_blits_its_aligned_interior() {
        let mut work = BlockTexture::new(DXT5, 16, 16, 2).unwrap();
        // 10 texels wide: three block columns, the last one partial.
        let src = numbered(DXT5, 10, 8, 1, 0x10);
        let done = blt(&mut work, (0, 0), &src, rect(0, 0, 10, 8), op::COPY).unwrap();
        assert_eq!(
            done,
            Blitted {
                levels: 1,
                regenerated: 1
            }
        );
        // Blocks (0,0) (1,0) (0,1) (1,1) of a 4-block-wide texture.
        let first = |i: usize| work.levels[0][i * 16];
        assert_eq!(
            [first(0), first(1), first(4), first(5)],
            [0x10, 0x11, 0x13, 0x14]
        );
        assert_eq!(first(2), 0, "the partial column is not blitted");
    }

    #[test]
    fn a_whole_texture_blit_copies_even_the_sub_block_levels() {
        // the blit's whole path blits each shared level whole, so the 2x2
        // and 1x1 levels are copied, not regenerated.
        let mut work = BlockTexture::new(DXT5, 8, 8, 4).unwrap();
        let mut src = numbered(DXT5, 8, 8, 4, 0x40);
        for (level, fill) in [(2usize, 0x61u8), (3, 0x62)] {
            src.levels[level].fill(fill);
        }
        let done = blt(&mut work, (0, 0), &src, rect(0, 0, 8, 8), op::COPY).unwrap();
        assert_eq!(
            done,
            Blitted {
                levels: 4,
                regenerated: 0
            }
        );
        assert_eq!(work.levels[2], src.levels[2]);
        assert_eq!(work.levels[3], src.levels[3]);
    }

    #[test]
    fn a_whole_texture_blit_generates_the_levels_the_source_lacks() {
        let mut work = BlockTexture::new(DXT5, 8, 8, 4).unwrap();
        let src = numbered(DXT5, 8, 8, 1, 0x40);
        let done = blt(&mut work, (0, 0), &src, rect(0, 0, 8, 8), op::COPY).unwrap();
        assert_eq!(
            done,
            Blitted {
                levels: 1,
                regenerated: 3
            }
        );
        assert_eq!(work.levels[1][..16], shrunk(&work, 0, (8, 8), 0));
        // 4x4 -> 2x2 -> 1x1: the whole (partial) blocks, from each level.
        assert_eq!(work.levels[2][..16], shrunk(&work, 1, (4, 4), 0));
        assert_eq!(work.levels[3][..16], shrunk(&work, 2, (2, 2), 0));
    }

    #[test]
    fn a_rect_past_the_destination_is_clamped() {
        let mut atlas = BlockTexture::new(DXT5, 8, 8, 1).unwrap();
        let src = numbered(DXT5, 8, 8, 1, 0x30);
        // Only 4 texels of room at x = 4: one block column.
        blt(&mut atlas, (4, 0), &src, rect(0, 0, 8, 4), op::COPY).unwrap();
        assert_eq!(atlas.levels[0][16], 0x30);
        assert_eq!(atlas.levels[0][0], 0);
        let empty = blt(&mut atlas, (8, 8), &src, rect(0, 0, 8, 8), op::COPY).unwrap();
        assert_eq!(empty.levels, 0);
    }

    #[test]
    fn a_missing_direct_blitter_takes_the_two_passes() {
        // DXT5 <- DXT3, op 0: FromDxt3 into ARGB, then ToDxt into DXT5.
        let mut src = BlockTexture::new(DXT3, 4, 4, 1).unwrap();
        src.levels[0] = vec![
            0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00, 0xf8, 0x00, 0xf8, 0, 0, 0, 0,
        ];
        let mut dst = BlockTexture::new(DXT5, 4, 4, 1).unwrap();
        blt(&mut dst, (0, 0), &src, rect(0, 0, 4, 4), op::COPY).unwrap();
        // Every texel decodes to opaque red, and the encoder's block of that
        // is what lands.
        let want = compress_block([0xffff_0000; 16], AlphaEnc::Interpolated, AlphaMod::None);
        assert_eq!(dst.levels[0], want.to_le_bytes());
    }

    #[test]
    fn an_unimplemented_blitter_is_an_error_not_a_guess() {
        let mut dst = BlockTexture::new(DXTL, 4, 4, 1).unwrap();
        let src = BlockTexture::new(DXTL, 4, 4, 1).unwrap();
        assert_eq!(
            blt(&mut dst, (0, 0), &src, rect(0, 0, 4, 4), op::BLEND),
            Err(ExecBlocksError::Unimplemented {
                dst: DXTL,
                src: DXTL,
                op: op::BLEND
            })
        );
    }

    fn dyed_plan(work: bool) -> TextureBlit {
        use super::super::ColorShift;
        use super::super::layout::{Component, SlotFormat, TexBlitId};
        use super::super::plan::{BlitOp, BlitStep, PlacedRect, WorkTexture};
        let placed = PlacedRect {
            dest_x: 8,
            dest_y: 0,
            src: rect(0, 0, 8, 8),
        };
        TextureBlit {
            slot: TexBlitId::Armour,
            component: Component::new(0).unwrap(),
            colour_file_id: 1,
            mask_file_id: Some(2),
            colour: Some(ColorShift::IDENTITY),
            bbox: rect(0, 0, 8, 8),
            work: work.then_some(WorkTexture {
                width: 8,
                height: 8,
                format: SlotFormat::Dxt5,
            }),
            steps: vec![
                BlitStep {
                    source: BlitSource::Source,
                    placed,
                    op: BlitOp::COPY,
                },
                BlitStep {
                    source: BlitSource::Work,
                    placed,
                    op: BlitOp::BLEND_RGB_KEEP_DEST_ALPHA,
                },
            ],
        }
    }

    #[test]
    fn a_dyed_plan_runs_work_mask_dye_then_both_steps() {
        // 4-colour colour blocks (e0 > e1) survive the identity dye unchanged;
        // an opaque DXTA mask makes the op-3 step copy the work's colour half
        // over the op-0 copy, so the atlas region ends up as the colour image
        // with the colour image's own alpha.
        let mut colour = BlockTexture::new(DXT5, 8, 8, 1).unwrap();
        for (i, block) in colour.levels[0].chunks_mut(16).enumerate() {
            block.copy_from_slice(&[
                0x40 + i as u8,
                0x10,
                1,
                2,
                3,
                4,
                5,
                6,
                0x1f,
                0xf8,
                0x00,
                0x08,
                0xe4,
                0xe4,
                0xe4,
                0xe4,
            ]);
        }
        let mut mask = BlockTexture::new(BltFormat::Block(TextureFormat::Dxta), 8, 8, 1).unwrap();
        for block in mask.levels[0].chunks_mut(8) {
            block.copy_from_slice(&[0xff, 0, 0, 0, 0, 0, 0, 0]);
        }
        let mut atlas = BlockTexture::new(DXT5, 16, 8, 1).unwrap();
        let wrote = execute_blocks(&mut atlas, &dyed_plan(true), &colour, Some(&mask)).unwrap();
        let one = Blitted {
            levels: 1,
            regenerated: 0,
        };
        assert_eq!(wrote, [one, one]);
        for row in 0..2 {
            let at = row * 64 + 32;
            assert_eq!(
                atlas.levels[0][at..at + 32],
                colour.levels[0][row * 32..row * 32 + 32]
            );
        }
        assert!(atlas.levels[0][..32].iter().all(|&b| b == 0));
    }

    #[test]
    fn a_work_texture_needs_its_mask() {
        let colour = BlockTexture::new(DXT5, 8, 8, 1).unwrap();
        let mut atlas = BlockTexture::new(DXT5, 16, 8, 1).unwrap();
        assert_eq!(
            execute_blocks(&mut atlas, &dyed_plan(true), &colour, None),
            Err(ExecBlocksError::MissingMask)
        );
    }

    #[test]
    fn levels_are_checked_against_their_extent() {
        let err =
            BlockTexture::from_levels(DXT5, 8, 8, vec![vec![0; 64], vec![0; 15]]).unwrap_err();
        assert_eq!(
            err,
            ExecBlocksError::Layout {
                level: 1,
                need: 16,
                have: 15
            }
        );
    }
}
