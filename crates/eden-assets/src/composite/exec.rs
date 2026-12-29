//! Executing a [`TextureBlit`]: the plan's blits, run on straight `R8G8B8A8`.
//!
//! [`plan`](super::plan) describes what the client would do;
//! this module does it. The split is deliberate and survives: a caller with no
//! texture decoder still gets the plan.
//!
//! # Why this lives in `eden-assets` and takes bytes as parameters
//!
//! This crate's edge set has **no `eden-store`**, so nothing here can fetch a
//! `.dat` record. Every image arrives as a caller-supplied slice, which is the
//! same shape
//! [`AtexImage::decode_level_into`](crate::texture::AtexImage::decode_level_into)
//! already uses and for the same reason: a function that never allocates from
//! untrusted input has that as a *structural* property rather than a promise.
//!
//! **It also does not cross the renderer seam, and does not need to.**
//! [`TextureFormat`](crate::texture::TextureFormat) is the eight ATEX `FourCC`s and is deliberately
//! closed with **no RGBA variant**; `eden-render`'s texture upload takes `(width, height, &[u8])`,
//! so the atlas reaches the GPU as three scalars and a slice.
//!
//! # The blit ops
//!
//! In the RGBA domain the whole of an op is its three documented flag bits, and
//! [`BlitOp`] already carries them: `0x1` alpha-blend source over destination,
//! `0x2` preserve destination alpha, `0x4` preserve destination RGB.
//!
//! [`apply`] derives all five ops from those three bits **uniformly**, with no
//! per-op special case. `plan`'s own module docs state the dyed pair's net
//! effect:
//!
//! ```text
//! dest.rgb = lerp(src.rgb, adjust(src.rgb), mask.a),  dest.a = src.a
//! ```
//!
//! Run the plan's two steps through [`apply`] — `Source` with op `0`, then
//! `Work` with op `3` — and that identity falls out;
//! `the_dyed_pair_reproduces_the_documented_net_effect` is the test that keeps
//! it.
//!
//! **What the destination holds before the first blit:** the client leaves a
//! new texture undefined and Eden zeroes it — transparent black, so an
//! unwritten rect is legible as unwritten rather than as a colour. Every rect a
//! component owns is written by its own steps, so this is only observable
//! outside the union of the layout rects.
//!
//! # Untrusted input
//!
//! * **Minimum valid input:** a [`TextureBlit`] with no steps and a
//!   zero-sized source. That is reachable from retail: a component with no
//!   rects in a layout yields a blit with no steps.
//! * **Maximum induced allocation:** [`Atlas::new`] allocates
//!   `4 * width * height` from [`slot_desc`], which is a **compiled-in
//!   constant table**, so the bound is `4 * 512 * 512 = 1 MiB` and no file
//!   byte reaches it. [`execute`] allocates the work image, bounded the same
//!   way: [`WorkTexture`](super::plan::WorkTexture)'s dimensions are powers of two derived from a
//!   layout-table bounding box, never from a file, so it is at most
//!   `4 * 512 * 512`. **Nothing here is sized by the archive.**
//! * **Truncation** of a source image is not an error — it is clipped, and
//!   counted in [`Coverage::clipped`], so a caller can tell a short source
//!   from a complete one without inspecting pixels. There is no version word
//!   and no offset table in this path; both are answered upstream by the ATEX
//!   walk.
//!
//! The ops and the step order are [`plan`](super::plan)'s; the colour transform is
//! [`super::color`]'s.

use super::color::ColorShift;
use super::layout::{CompositeRes, Rect, TexBlitId, slot_desc};
use super::plan::{BlitOp, BlitSource, BlitStep, TextureBlit};
use crate::texture::rgba::RGBA8_TEXEL_BYTES;

/// Why executing a blit failed.
///
/// Every variant carries **structural fields**, not formatted strings.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ExecError {
    /// The blit names a different atlas than the one supplied.
    #[error("blit targets {wanted:?} but the atlas is {given:?}")]
    WrongSlot {
        /// [`TextureBlit::slot`].
        wanted: TexBlitId,
        /// [`Atlas::slot`].
        given: TexBlitId,
    },
    /// An image's `pixels` length disagrees with its `width * height`.
    #[error("{what} is {given} bytes, expected {expected} for {width}x{height}")]
    ImageSize {
        /// Which image: `"colour"`, `"mask"` or `"work"`.
        what: &'static str,
        /// The declared width.
        width: u32,
        /// The declared height.
        height: u32,
        /// `4 * width * height`.
        expected: usize,
        /// What the caller supplied.
        given: usize,
    },
    /// The blit's steps read the work image but the plan supplied no mask
    /// image to build it from.
    #[error("a dyed blit needs a mask image and none was supplied")]
    MissingMask,
    /// A blit op outside the five the composite path passes.
    #[error("blit op {op} is not one the composite path issues")]
    IllegalOp {
        /// The raw op value.
        op: u8,
    },
}

/// A straight `R8G8B8A8` image the executor reads, borrowed for one call.
///
/// Row-major, top row first, four bytes per texel — what
/// [`rgba::expand_into`](crate::texture::rgba::expand_into) writes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Image<'a> {
    /// Texels across.
    pub width: u32,
    /// Texels down.
    pub height: u32,
    /// `4 * width * height` bytes.
    pub pixels: &'a [u8],
}

impl Image<'_> {
    /// Checks the length against the extent.
    fn check(&self, what: &'static str) -> Result<(), ExecError> {
        let expected = expected_len(self.width, self.height);
        if self.pixels.len() == expected {
            Ok(())
        } else {
            Err(ExecError::ImageSize {
                what,
                width: self.width,
                height: self.height,
                expected,
                given: self.pixels.len(),
            })
        }
    }

    /// One texel, or `None` outside the image.
    fn texel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = texel_offset(self.width, x, y)?;
        let slice = self.pixels.get(at..at.checked_add(RGBA8_TEXEL_BYTES)?)?;
        <[u8; 4]>::try_from(slice).ok()
    }
}

/// One composite slot's destination texels, at a chosen resolution.
///
/// Allocated from [`slot_desc`] — a compiled-in table — so its size is a
/// constant of the build and not of any file. Starts transparent black; see
/// the module docs for why that is a choice and not a fact.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Atlas {
    slot: TexBlitId,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Atlas {
    /// The atlas for one slot at one resolution, or `None` for a slot the
    /// compositor never writes.
    ///
    /// `None` is exactly slots **3, 4 and 5**, whose dimensions are
    /// `(0, 0)` and which carry no format. This returns an `Option` rather than
    /// an empty atlas: an empty atlas would blit successfully and silently.
    #[must_use]
    pub fn new(slot: TexBlitId, res: CompositeRes) -> Option<Self> {
        let desc = slot_desc(slot);
        desc.format?;
        let scale = res.scale();
        let width = desc.width.checked_div(scale)?;
        let height = desc.height.checked_div(scale)?;
        Some(Self {
            slot,
            width,
            height,
            pixels: vec![0u8; expected_len(width, height)],
        })
    }

    /// Which slot this is.
    #[must_use]
    pub const fn slot(&self) -> TexBlitId {
        self.slot
    }

    /// Texels across.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Texels down.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The finished texels, ready for an `R8G8B8A8` upload.
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Blends one texel in, under `op`.
    fn put(&mut self, x: u32, y: u32, src: [u8; 4], op: BlitOp) {
        if x >= self.width || y >= self.height {
            return;
        }
        let Some(at) = texel_offset(self.width, x, y) else {
            return;
        };
        let Some(end) = at.checked_add(RGBA8_TEXEL_BYTES) else {
            return;
        };
        if let Some(slot) = self.pixels.get_mut(at..end)
            && let Ok(dst) = <[u8; 4]>::try_from(&*slot)
        {
            slot.copy_from_slice(&apply(op, src, dst));
        }
    }
}

/// How much of a blit landed.
///
/// The composite format has no checksum, so this is the integrity signal the
/// same way [`PayloadUse`](crate::texture::PayloadUse) is the ATEX one: every
/// texel a step's rect names is either written or clipped, and a source image
/// of the size the plan expects clips **nothing**. A non-zero
/// [`Coverage::clipped`] on a retail record means the source image is not the
/// size the bounding box says it is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Coverage {
    /// Texels written into the atlas.
    pub written: u64,
    /// Texels a step named that fell outside the source image or outside the
    /// atlas.
    pub clipped: u64,
}

impl Coverage {
    /// Every texel the steps named landed.
    #[must_use]
    pub const fn is_complete(self) -> bool {
        self.clipped == 0
    }

    fn add(&mut self, other: Self) {
        self.written = self.written.saturating_add(other.written);
        self.clipped = self.clipped.saturating_add(other.clipped);
    }
}

/// Runs one [`TextureBlit`] into `atlas`.
///
/// `colour` is the blit's [`colour_file_id`](TextureBlit::colour_file_id)
/// record, decoded and expanded; `mask` is
/// [`mask_file_id`](TextureBlit::mask_file_id)'s, and is required exactly when
/// the plan set one.
///
/// The order is the client's: build the working texture, recolour it, then run
/// the steps in issue order. A blit with no steps writes nothing and succeeds,
/// which is what a component with no rects in this layout produces.
///
/// # Errors
///
/// [`ExecError::WrongSlot`] if the blit does not target this atlas;
/// [`ExecError::ImageSize`] for an image whose length disagrees with its
/// extent; [`ExecError::MissingMask`] for a dyed blit with no mask supplied;
/// [`ExecError::IllegalOp`] for an op outside the five the client passes.
pub fn execute(
    atlas: &mut Atlas,
    blit: &TextureBlit,
    colour: Image<'_>,
    mask: Option<Image<'_>>,
) -> Result<Coverage, ExecError> {
    if blit.slot != atlas.slot {
        return Err(ExecError::WrongSlot {
            wanted: blit.slot,
            given: atlas.slot,
        });
    }
    colour.check("colour")?;
    if let Some(mask) = mask {
        mask.check("mask")?;
    }
    for step in &blit.steps {
        if !step.op.is_legal() {
            return Err(ExecError::IllegalOp { op: step.op.raw() });
        }
    }

    let work = build_work(blit, colour, mask)?;
    let mut coverage = Coverage::default();

    for step in &blit.steps {
        let source = match step.source {
            BlitSource::Source => colour,
            BlitSource::Work => match work.as_ref() {
                Some(w) => Image {
                    width: w.width,
                    height: w.height,
                    pixels: &w.pixels,
                },
                // The plan's no-mask, no-colour form: the client's
                // The texture duplicate with no adjust, which is the
                // source image itself.
                None => colour,
            },
        };
        coverage.add(blit_rect(atlas, source, step));
    }
    Ok(coverage)
}

/// An owned `R8G8B8A8` image, allocated only for the dyed path.
struct Work {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

/// The client's working texture, or `None` when the plan's `Work` source is
/// just the colour image.
///
/// ```text
/// work = mask ? { t = create(DXT5, {max(w,h), h});
///                 blt(t, {0,0}, src,  op=0);   // RGB and A from the colour image
///                 blt(t, {0,0}, mask, op=4); } // overwrite A from the mask
///             : duplicate(src);
/// colour->Adjust(work);
/// ```
///
/// The `DXT5` creation format is the client's block domain and has no meaning
/// here; the extent is what matters, and it comes from
/// [`WorkTexture`](super::plan::WorkTexture) verbatim.
fn build_work(
    blit: &TextureBlit,
    colour: Image<'_>,
    mask: Option<Image<'_>>,
) -> Result<Option<Work>, ExecError> {
    let Some(spec) = blit.work else {
        // No work texture: the client's texture duplicate. The adjust
        // runs on the duplicate when the plan kept a colour (a mask bit with
        // no mask image dyes the whole piece); with none, the duplicate is
        // the source.
        return Ok(blit.colour.map(|shift| adjusted_copy(colour, shift)));
    };
    let Some(mask) = mask else {
        return Err(ExecError::MissingMask);
    };

    let mut work = Work {
        width: spec.width,
        height: spec.height,
        pixels: vec![0u8; expected_len(spec.width, spec.height)],
    };
    // Both blits land at the working texture's origin and cover whatever the
    // source images cover; the client passes no rect.
    blit_whole(&mut work, colour, BlitOp::COPY);
    blit_whole(&mut work, mask, BlitOp::COPY_ALPHA);
    if let Some(shift) = blit.colour {
        adjust_in_place(&mut work.pixels, shift);
    }
    Ok(Some(work))
}

/// A recoloured duplicate of `src`.
fn adjusted_copy(src: Image<'_>, shift: ColorShift) -> Work {
    let mut pixels = src.pixels.to_vec();
    adjust_in_place(&mut pixels, shift);
    Work {
        width: src.width,
        height: src.height,
        pixels,
    }
}

/// The texture colour adjust over an `R8G8B8A8` buffer.
///
/// [`FixedColorMatrix::adjust_argb8888`](super::color::FixedColorMatrix::adjust_argb8888)
/// is the client's own arithmetic and takes `0xAARRGGBB`, so this repacks
/// each texel rather than reimplementing the transform in another byte order
/// — which is exactly the mistake `composite`'s module docs record as
/// load-bearing (the matrix multiplies `(blue, green, red)`).
///
/// The client adjusts a block's end colours and clamps them before they are
/// mixed (`super::blt::adjust`); here each texel, without that loss.
fn adjust_in_place(pixels: &mut [u8], shift: ColorShift) {
    let matrix = shift.matrix().to_fixed();
    for texel in pixels.as_chunks_mut::<RGBA8_TEXEL_BYTES>().0 {
        let [r, g, b, a] = *texel;
        let [a, r, g, b] = matrix
            .adjust_argb8888(u32::from_be_bytes([a, r, g, b]))
            .to_be_bytes();
        texel.copy_from_slice(&[r, g, b, a]);
    }
}

/// Blits `src` into `work` at the origin, clipped to `work`.
fn blit_whole(work: &mut Work, src: Image<'_>, op: BlitOp) {
    for y in 0..src.height.min(work.height) {
        for x in 0..src.width.min(work.width) {
            let Some(texel) = src.texel(x, y) else {
                continue;
            };
            let Some(at) = texel_offset(work.width, x, y) else {
                continue;
            };
            let Some(end) = at.checked_add(RGBA8_TEXEL_BYTES) else {
                continue;
            };
            if let Some(slot) = work.pixels.get_mut(at..end)
                && let Ok(dst) = <[u8; 4]>::try_from(&*slot)
            {
                slot.copy_from_slice(&apply(op, texel, dst));
            }
        }
    }
}

/// One [`BlitStep`]: a bounding-box-relative source rect to an atlas position.
fn blit_rect(atlas: &mut Atlas, source: Image<'_>, step: &BlitStep) -> Coverage {
    let Rect { x0, y0, x1, y1 } = step.placed.src;
    let mut coverage = Coverage::default();

    for row in 0..y1.saturating_sub(y0) {
        for col in 0..x1.saturating_sub(x0) {
            let sx = x0.saturating_add(col);
            let sy = y0.saturating_add(row);
            let dx = step.placed.dest_x.saturating_add(col);
            let dy = step.placed.dest_y.saturating_add(row);

            let Some(texel) = source.texel(sx, sy) else {
                coverage.clipped = coverage.clipped.saturating_add(1);
                continue;
            };
            if dx >= atlas.width || dy >= atlas.height {
                coverage.clipped = coverage.clipped.saturating_add(1);
                continue;
            }
            atlas.put(dx, dy, texel, step.op);
            coverage.written = coverage.written.saturating_add(1);
        }
    }
    coverage
}

/// One texel under one op, derived from the op's **three flag bits** and
/// nothing else.
///
/// The blend flags are: `0x1` alpha-blend source over destination, `0x2` preserve
/// destination alpha, `0x4` preserve destination RGB. There is no per-op branch
/// below — the five ops the composite path passes are the five reachable
/// combinations, and `0x2 | 0x4` is asserted illegal because it would be a blit
/// that writes nothing.
#[must_use]
pub fn apply(op: BlitOp, src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let alpha = src[3];
    let mut out = dst;
    if !op.preserves_dest_rgb() {
        for (slot, (s, d)) in out
            .iter_mut()
            .zip(src.iter().zip(dst.iter()))
            .take(RGBA8_TEXEL_BYTES - 1)
        {
            *slot = if op.blends() { over(*s, *d, alpha) } else { *s };
        }
    }
    if !op.preserves_dest_alpha() {
        out[3] = if op.blends() {
            // Source-over on the alpha channel: `a + d * (1 - a)`.
            alpha.saturating_add(scale(dst[3], 255_u8.saturating_sub(alpha)))
        } else {
            alpha
        };
    }
    out
}

/// `s * a + d * (1 - a)` in eighths of a percent, rounded to nearest.
fn over(s: u8, d: u8, a: u8) -> u8 {
    let sum = u32::from(s)
        .saturating_mul(u32::from(a))
        .saturating_add(u32::from(d).saturating_mul(u32::from(255_u8.saturating_sub(a))));
    div255(sum)
}

/// `v * a / 255`, rounded to nearest.
fn scale(v: u8, a: u8) -> u8 {
    div255(u32::from(v).saturating_mul(u32::from(a)))
}

/// `n / 255` rounded to nearest, for `n <= 255 * 255`.
#[allow(
    clippy::integer_division,
    reason = "255 is a non-zero constant and the rounding term is explicit"
)]
fn div255(n: u32) -> u8 {
    u8::try_from(n.saturating_add(127) / 255).unwrap_or(255)
}

/// `4 * width * height`, saturating.
fn expected_len(width: u32, height: u32) -> usize {
    usize::try_from(width)
        .ok()
        .and_then(|w| w.checked_mul(usize::try_from(height).ok()?))
        .and_then(|texels| texels.checked_mul(RGBA8_TEXEL_BYTES))
        .unwrap_or(usize::MAX)
}

/// Byte offset of texel `(x, y)` in a `width`-wide `R8G8B8A8` image.
fn texel_offset(width: u32, x: u32, y: u32) -> Option<usize> {
    usize::try_from(y)
        .ok()?
        .checked_mul(usize::try_from(width).ok()?)?
        .checked_add(usize::try_from(x).ok()?)?
        .checked_mul(RGBA8_TEXEL_BYTES)
}

#[cfg(test)]
mod tests;
