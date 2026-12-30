//! The composite plan: the ordered blits one component contributes, with every
//! source resolved to a `.dat` file id.
//!
//! This is the component's blit
//! and the rect arithmetic of the texture blit,
//! written as a description rather than as an execution. A caller that has a
//! texture decoder and a blitter can run a [`TextureBlit`] verbatim; a caller
//! that has neither can still ask "which `.dat` records does this character
//! need, and where do their pixels land".
//!
//! # The two pairs
//!
//! Each component carries **two** colour/mask pairs and they go to different
//! atlases, with different blend ops, in a fixed order:
//!
//! ```text
//! if (colour_b) texture_blit(model, colour_b, prof, sex, blitId=0, component, res, op=1, [colour, mask_b]);
//! if (colour_a) texture_blit(model, colour_a, prof, sex, blitId=1, component, res, op=0, [colour, mask_a]);
//! ```
//!
//! Pair **B** goes to the skin atlas with an alpha blend; pair **A** to the
//! armour atlas with a straight copy. The form with a colour and a mask is
//! taken only when the pair's mask bit is set *and* a colour has been assigned;
//! otherwise the form with neither runs.
//!
//! Which setter writes which colour: the item-colour set (armour dye) writes
//! **both**. [`plan_item`] is that rule as a function. Assumed: the hair-colour
//! set writes pair A's only and the skin-colour set writes pair B's only.
//!
//! # Inside one texture blit
//!
//! 1. The layout rects for (profession, sex, blit slot, component), and their
//!    union divided by the scale as the bounding box.
//! 2. The working copy: with a mask, a DXT5 texture of the box's power-of-two
//!    size (width the larger side) gets the colour image (op 0, RGB and A),
//!    then the mask (op 4, A only); without one, a copy of the source.
//! 3. The colour shift is applied to the working copy.
//! 4. Each rect, divided by the scale, lands at its own origin and reads
//!    from the box-relative source rect. With a mask, the source is blitted
//!    with the piece's op (RGB and A), then the working copy with op 3 (dyed
//!    RGB blended in, A kept); without one, the working copy with the op.
//!
//! The consequences worth stating separately, because they are what a
//! reimplementation gets wrong:
//!
//! * **Source rects are bounding-box relative, for both the undyed source and
//!   the dyed working copy.** Source pixel `(0, 0)` maps to destination
//!   `bbox.min`, which is why the shipped source images are far smaller than
//!   512 x 512.
//! * **The mask is an alpha mask selecting where the dye applies**, not where
//!   the piece is drawn: the undyed source lays down RGB *and* A, then the
//!   dyed copy is blended over RGB only, gated by the mask's alpha. Net
//!   effect, `dest.rgb = lerp(src.rgb, adjust(src.rgb), mask.a)` with
//!   `dest.a = src.a`.
//! * **Half resolution is an integer divide of the layout rects by two.**
//!   There is no second table, and every shipped coordinate is a multiple of
//!   64, so nothing is lost.
//!
//! # What this module does not do
//!
//! It does not blend pixels, and the bit meanings on [`BlitOp`] are assumed.
//! The colour transform *is* implemented — see [`super::color`].

use super::color::ColorShift;
use super::dye::PieceDye;
use super::item::{CompositeItem, Quality};
use super::layout::{
    Component, CompositeRes, Profession, Rect, Sex, SlotFormat, TexBlitId, blt_rects, bounding_box,
};

/// A the texture blit op value.
///
/// The low three bits of the op are blend flags. Assumed meanings: `0x1`
/// alpha-blend source over destination, `0x2` preserve destination alpha, `0x4`
/// preserve destination RGB. `0x2 | 0x4` is illegal, which is why no op above `5`
/// appears.
///
/// Only the five values the composite path actually passes are named.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct BlitOp(u8);

impl BlitOp {
    /// `0` — straight copy: overwrite destination RGB **and** alpha.
    pub const COPY: Self = Self(0);
    /// `1` — alpha-blend the source over the destination. What pair B uses
    /// into the skin atlas.
    pub const ALPHA_BLEND: Self = Self(1);
    /// `3` — blend source colour into destination RGB by source alpha, with
    /// destination alpha untouched. The second pass of every dyed blit.
    pub const BLEND_RGB_KEEP_DEST_ALPHA: Self = Self(3);
    /// `4` — copy source alpha into destination alpha, destination RGB
    /// untouched. How a mask image is folded into the working texture.
    pub const COPY_ALPHA: Self = Self(4);
    /// `5` — the larger of the source and destination alpha, destination RGB
    /// untouched.
    pub const BLEND_ALPHA: Self = Self(5);

    /// The raw op value passed to the texture blit.
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Bit `0x1` (meaning assumed).
    #[must_use]
    pub const fn blends(self) -> bool {
        self.0 & 1 != 0
    }

    /// Bit `0x2`, preserve destination alpha (meaning assumed).
    #[must_use]
    pub const fn preserves_dest_alpha(self) -> bool {
        self.0 & 2 != 0
    }

    /// Bit `0x4`, preserve destination RGB (meaning assumed).
    #[must_use]
    pub const fn preserves_dest_rgb(self) -> bool {
        self.0 & 4 != 0
    }

    /// Whether the client would accept this op: preserving both RGB and alpha
    /// is illegal, being a no-op.
    #[must_use]
    pub const fn is_legal(self) -> bool {
        self.0 & 6 != 6
    }
}

/// Which image a step reads from.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum BlitSource {
    /// The item's colour image as loaded, undyed.
    Source,
    /// The working texture: the colour image with the mask's alpha folded in
    /// (or a plain duplicate when there is no mask), recoloured by the
    /// component's [`ColorShift`].
    Work,
}

/// One rect's placement: where it lands in the destination slot, and which
/// part of the (bounding-box-local) source it reads.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PlacedRect {
    /// Destination x, in texels of the slot **at the planned resolution**.
    pub dest_x: u32,
    /// Destination y, likewise.
    pub dest_y: u32,
    /// Source rectangle, relative to the component's bounding-box origin.
    pub src: Rect,
}

/// One the texture blit the client would issue.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct BlitStep {
    /// Which image to read.
    pub source: BlitSource,
    /// Where it goes and what it reads.
    pub placed: PlacedRect,
    /// The blend op.
    pub op: BlitOp,
}

/// The scratch texture a dyed blit builds before recolouring.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct WorkTexture {
    /// `max(ceil_pow2(bbox.width), ceil_pow2(bbox.height))`.
    pub width: u32,
    /// `ceil_pow2(bbox.height)`.
    pub height: u32,
    /// Always DXT5: the texture is created with pixel format `0x13`.
    pub format: SlotFormat,
}

/// One texture blit call, fully resolved.
#[derive(Clone, PartialEq, Debug)]
pub struct TextureBlit {
    /// Which atlas this writes into.
    pub slot: TexBlitId,
    /// Which body region.
    pub component: Component,
    /// The `.dat` file id of the colour image, already resolved through
    /// [`Quality::source_file_id`] — i.e. this is the record to load, not the
    /// id in the item record.
    pub colour_file_id: u32,
    /// The `.dat` file id of the dye mask, resolved the same way, or `None`
    /// when this blit takes the client's form with no mask and no colour or
    /// when the item names no mask image.
    pub mask_file_id: Option<u32>,
    /// The recolouring applied to the working texture, or `None` when the form
    /// without them runs.
    pub colour: Option<ColorShift>,
    /// The component's bounding box at the planned resolution: the origin
    /// every [`PlacedRect::src`] is relative to.
    pub bbox: Rect,
    /// The scratch texture the client allocates, present exactly when a mask
    /// image is used.
    pub work: Option<WorkTexture>,
    /// The blits, in issue order.
    pub steps: Vec<BlitStep>,
}

/// The blits one component of one item contributes, in the client's order:
/// pair B into the skin atlas first, then pair A into the armour atlas.
///
/// `sex` does double duty, exactly as in the client: it selects which of the
/// record's two five-word file-id sets to read (the component's set's
/// `resOff = (sex == 0) ? 0 : 5`) **and** which layout table the rects come
/// from (the texture blit, which takes sex 0 or 1 only). `res` is the
/// separate composite resolution argument and carries the resolution alone: the
/// destination scale and the load quality.
///
/// The record's two field sets are **the two sexes**, not two resolutions, so
/// one `sex` picks both the layout and the images: separate parameters could
/// disagree and fill one sex's rects with the other sex's images.
///
/// `colour_a` and `colour_b` are the component's two assigned recolourings,
/// as the client's two colour slots. A pair is dyed only when
/// its mask bit is set **and** its colour is present; otherwise that pair's
/// blit is the plain form.
///
/// A pair whose colour image id is `0` contributes nothing, and a component
/// with no rects in this layout yields a [`TextureBlit`] with no steps rather
/// than being dropped — the caller can tell "this piece is not worn here" from
/// "this piece has no pixels here", and the client's own loop simply runs zero
/// times.
#[must_use]
#[allow(
    clippy::too_many_arguments,
    reason = "one per parameter of the client's own component set + texture blit pair"
)]
pub fn plan_component(
    item: &CompositeItem,
    res: CompositeRes,
    profession: Profession,
    sex: Sex,
    component: Component,
    colour_a: Option<ColorShift>,
    colour_b: Option<ColorShift>,
) -> Vec<TextureBlit> {
    // The component's set: quality 1 at half resolution, 2 at full.
    let quality = Quality::new(match res {
        CompositeRes::Full => 2,
        CompositeRes::Half => 1,
    });
    let files = item.files(sex);
    let mut out = Vec::new();

    // Pair B first, as the client does.
    if files.colour_b != 0 {
        let dyed = item.mask_b_enabled(sex) && colour_b.is_some();
        out.push(one_blit(
            TexBlitId::Skin,
            BlitOp::ALPHA_BLEND,
            files.colour_b,
            if dyed { files.mask_b } else { 0 },
            if dyed { colour_b } else { None },
            quality,
            res,
            profession,
            sex,
            component,
        ));
    }
    if files.colour_a != 0 {
        let dyed = item.mask_a_enabled(sex) && colour_a.is_some();
        out.push(one_blit(
            TexBlitId::Armour,
            BlitOp::COPY,
            files.colour_a,
            if dyed { files.mask_a } else { 0 },
            if dyed { colour_a } else { None },
            quality,
            res,
            profession,
            sex,
            component,
        ));
    }
    out
}

/// [`plan_component`] for a **worn, dyed** piece: the dye decides both
/// colours, because the client's setter does.
///
/// The component's item-colour set writes its one argument to both pair A's
/// colour and pair B's. So an armour dye is never one pair's colour: it is
/// both, and a caller that passed it to `colour_a` alone would leave the
/// skin-atlas pair undyed and get a character whose armour and its shadowed
/// underlayer disagree.
///
/// This function is where that rule lives so no caller has to remember it.
///
/// `dye` of `None`, and a dye whose colour is the encoding's identity
/// ([`super::dye::is_identity`]), both give the undyed plan — which is a
/// *different* plan, not a neutral one: no working texture, and one blit per
/// rect instead of two.
#[must_use]
pub fn plan_item(
    item: &CompositeItem,
    res: CompositeRes,
    profession: Profession,
    sex: Sex,
    component: Component,
    dye: Option<PieceDye>,
) -> Vec<TextureBlit> {
    let colour = dye.and_then(PieceDye::shift);
    plan_component(item, res, profession, sex, component, colour, colour)
}

#[allow(
    clippy::too_many_arguments,
    reason = "one per parameter of the composite texture blit, which this is"
)]
fn one_blit(
    slot: TexBlitId,
    op: BlitOp,
    colour_file: u32,
    mask_file: u32,
    colour: Option<ColorShift>,
    quality: Quality,
    res: CompositeRes,
    profession: Profession,
    sex: Sex,
    component: Component,
) -> TextureBlit {
    let rects = blt_rects(profession, sex, slot, component);
    let scaled: Vec<Rect> = rects.iter().map(|r| r.scaled(res)).collect();
    let bbox = bounding_box(&scaled).unwrap_or(Rect {
        x0: 0,
        y0: 0,
        x1: 0,
        y1: 0,
    });
    let has_mask = mask_file != 0 && colour.is_some();
    let work = has_mask.then(|| {
        let w = ceil_pow2(bbox.width());
        let h = ceil_pow2(bbox.height());
        WorkTexture {
            width: w.max(h),
            height: h,
            format: SlotFormat::Dxt5,
        }
    });

    let mut steps = Vec::with_capacity(scaled.len().saturating_mul(if has_mask { 2 } else { 1 }));
    for r in &scaled {
        // Source rects are bounding-box relative; `bbox` is the union of the
        // same scaled rects, so neither subtraction can go negative.
        let placed = PlacedRect {
            dest_x: r.x0,
            dest_y: r.y0,
            src: Rect {
                x0: r.x0.saturating_sub(bbox.x0),
                y0: r.y0.saturating_sub(bbox.y0),
                x1: r.x1.saturating_sub(bbox.x0),
                y1: r.y1.saturating_sub(bbox.y0),
            },
        };
        if has_mask {
            steps.push(BlitStep {
                source: BlitSource::Source,
                placed,
                op,
            });
            steps.push(BlitStep {
                source: BlitSource::Work,
                placed,
                op: BlitOp::BLEND_RGB_KEEP_DEST_ALPHA,
            });
        } else {
            steps.push(BlitStep {
                source: BlitSource::Work,
                placed,
                op,
            });
        }
    }

    TextureBlit {
        slot,
        component,
        colour_file_id: quality.source_file_id(colour_file),
        mask_file_id: has_mask.then(|| quality.source_file_id(mask_file)),
        // Kept without a mask: the client then dyes a plain duplicate of the
        // source, so the whole piece is recoloured. A pair's mask bit is set
        // without a mask image for every type below 14 and for flag `0x800`
        // (the component's set).
        colour,
        bbox,
        work,
        steps,
    }
}

/// `v` rounded up to a power of two, as the texture blit does it:
/// `v` unchanged when it already is one (`v & (v - 1)` clear), else
/// `1 << ((h + 1) & 0x1f)`, `h` the index of `v`'s highest set bit.
///
/// The `& 0x1f` is the client's own shift mask and is reproduced, so a value
/// with bit 31 set wraps to `1` exactly as it would there. Real bounding
/// boxes are at most 512 wide, so that path is unreachable from the shipped
/// tables.
const fn ceil_pow2(v: u32) -> u32 {
    if v & v.wrapping_sub(1) == 0 {
        return v;
    }
    let high_bit = 31u32.wrapping_sub(v.leading_zeros());
    1u32 << (high_bit.wrapping_add(1) & 0x1f)
}

#[cfg(test)]
mod tests;
