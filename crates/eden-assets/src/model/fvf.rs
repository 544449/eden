//! The vertex format word: `dat_fvf` → `gr_fvf`, the stride tables, and the
//! byte offset of every attribute inside a vertex.
//!
//! A geoset record carries one `u32` at `+0x14` describing its vertex layout.
//! It is **not** used as stored: it is converted to `gr_fvf`, which sizes a
//! vertex, and the vertex block on disk is already in that layout — there is no
//! separate packed disk form to unpack.
//!
//! # Field order
//!
//! * `Position` is required.
//! * [`dat_fvf_to_gr_fvf`] is the conversion.
//! * The order of the fields inside a vertex is `Position → Group → Normal → Tangent →
//!   Bitangent → TexCoord`.
//!
//!   In the retail archive the tangent and the bitangent always appear together,
//!   no layout sets [`GR_FVF_DIFFUSE`], and none has more than six texcoord
//!   sets.
//!
//!   Each attribute sits at the stride of `fvf & (bit - 1)`:
//!   `Group` at `stride(fvf & 1)`, `Normal` at `stride(fvf & 3)`, `Tangent`
//!   at `stride(fvf & 0xf)` (so `Diffuse`, bit 3, sits **before** the tangent
//!   pair), `Bitangent` at `stride(fvf & 0x1f)`, and texcoord set `i` at
//!   `stride(fvf & 0xff) + 8 i` over contiguous sets, which places
//!   `TexCoord(6)`/`TexCoord(7)` too. `TangentFrame` cannot come off disk
//!   ([`dat_fvf_to_gr_fvf`]).
//! * What `gr_fvf` bit 7 means is not known. It contributes nothing to the
//!   stride, and [`VertexLayout::raw_gr_fvf`] is where a caller counts
//!   sightings of it.

use std::num::NonZeroU16;

/// `gr_fvf` bit 0: a 3 × `f32` position. Always present; it is required.
pub const GR_FVF_POSITION: u32 = 0x0001;
/// `gr_fvf` bit 1: a single `u32` vertex-group index.
///
/// **Four bytes, one index.** It is not four bone indices and not four
/// normalised floats.
///
/// The group number is one `u32` per vertex at the stride of `fvf & 1`.
pub const GR_FVF_GROUP: u32 = 0x0002;
/// `gr_fvf` bit 2: a 3 × `f32` normal.
pub const GR_FVF_NORMAL: u32 = 0x0004;
/// `gr_fvf` bit 3: one `D3DCOLOR`, BGRA byte order. Character geometry
/// requires this bit to be *absent*.
pub const GR_FVF_DIFFUSE: u32 = 0x0008;
/// `gr_fvf` bit 4: a 3 × `f32` tangent.
pub const GR_FVF_TANGENT: u32 = 0x0010;
/// `gr_fvf` bit 5: a 3 × `f32` bitangent.
pub const GR_FVF_BITANGENT: u32 = 0x0020;
/// `gr_fvf` bit 6: three packed dwords, exclusive with bits 2/4/5.
///
/// **Not reachable from a `dat_fvf`** — see [`dat_fvf_to_gr_fvf`] — so the
/// exclusivity is moot for file data and is not enforced here.
pub const GR_FVF_TANGENT_FRAME: u32 = 0x0040;
/// `gr_fvf` bit 7: Meaning unknown. Contributes nothing to the stride and is
/// not reachable from a `dat_fvf`; carried in [`VertexLayout::raw_gr_fvf`] so
/// sightings can be counted.
pub const GR_FVF_UNKNOWN_BIT7: u32 = 0x0080;
/// `gr_fvf` bit 8: texcoord set 0, 2 × `f32`. Sets 1..=7 are bits 9..=15.
pub const GR_FVF_TEXCOORD0: u32 = 0x0100;

/// The most texcoord sets a vertex can carry: `gr_fvf` bits 8..=15.
pub const MAX_TEXCOORD_SETS: u8 = 8;

/// The largest stride any `gr_fvf` can produce: every bit set.
///
/// `12 + 4 + 12 + 4` (low) `+ 12 * 3` (mid) `+ 8 * 8` (two texcoord nibbles)
/// = 132. Pinned by `the_widest_vertex_is_one_hundred_and_thirty_two_bytes`.
pub const MAX_VERTEX_STRIDE: u16 = 132;

/// `tbl_low` — the stride contribution of `gr_fvf` bits 0..=3: the sum of the
/// set bits' sizes, `Position` 12, `Group` 4, `Normal` 12, `Diffuse` 4 bytes.
/// Stored `u16` because the largest entry is 32;
/// `stride_tables_match_their_bit_formulas` checks every entry against the
/// weights.
const STRIDE_LOW: [u16; 16] = bit_sums(&[12, 4, 12, 4]);

/// `tbl_mid` — the contribution of `gr_fvf` bits 4..=6 (`Tangent`,
/// `Bitangent`, `TangentFrame`), 12 bytes each.
///
/// Indexed by `(gr_fvf >> 4) & 7`, which is why bit 7 contributes nothing.
const STRIDE_MID: [u16; 8] = bit_sums(&[12, 12, 12]);

/// `tbl_tex` — the contribution of one texcoord nibble, 8 bytes per set.
/// Consulted **twice**, for bits 8..=11 and 12..=15.
const STRIDE_TEX: [u16; 16] = bit_sums(&[8, 8, 8, 8]);

/// For each index `i` below `N`, the sum of `weights[b]` over the bits `b`
/// set in `i`: a stride table from the byte size of each attribute bit.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "a const build over at most 16 entries of at most 4 small weights"
)]
const fn bit_sums<const N: usize>(weights: &[u16]) -> [u16; N] {
    let mut out = [0; N];
    let mut i = 0;
    while i < N {
        let mut b = 0;
        while b < weights.len() {
            if (i >> b) & 1 != 0 {
                out[i] += weights[b];
            }
            b += 1;
        }
        i += 1;
    }
    out
}

/// Converts the on-disk `dat_fvf` at geoset record `+0x14` into the `gr_fvf`
/// the stride tables are indexed by.
///
/// ```text
/// gr_fvf = ((dat_fvf & 0xff0) << 4) | ((dat_fvf >> 8) & 0x30) | (dat_fvf & 0xf)
/// ```
///
/// The geoset walk reads `rec[0x14]` through it.
///
/// **And it carries a behavioural consequence for the network path.** The
/// `0x0BB8` (download) form of a model carries **no format word at all** —
/// `dat_fvf` is *computed* by the FVF select from the submesh flags, the UV
/// set count, the group count and `class_flags & 1`. Bit 3 is never set on
/// that path, so **`GR_FVF_DIFFUSE` is unreachable and no model built from the
/// download form has vertex colour.** A model read from a local archive can;
/// one expanded from the network cannot.
///
/// Two consequences fall out of the bit ranges and are worth stating,
/// because they close two open questions for on-disk data:
/// the result's bits are exactly `{0..=3} ∪ {4,5} ∪ {8..=15}`, so
/// [`GR_FVF_TANGENT_FRAME`] and [`GR_FVF_UNKNOWN_BIT7`] **cannot be produced
/// by any `dat_fvf`**. `no_dat_fvf_can_set_bit_six_or_seven` pins both.
#[must_use]
pub const fn dat_fvf_to_gr_fvf(dat_fvf: u32) -> u32 {
    ((dat_fvf & 0x0000_0ff0) << 4) | ((dat_fvf >> 8) & 0x0000_0030) | (dat_fvf & 0x0000_000f)
}

/// One attribute a vertex can carry.
///
/// `#[non_exhaustive]`: `gr_fvf` bit 7 has no meaning yet, so a variant may still be added.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum VertexSemantic {
    /// 3 × `f32`, in **the game's own space** — world up is `−Z`. No axis
    /// conversion is applied here and none may be: a parser that converts has
    /// made itself renderer-specific.
    ///
    /// The game's up vector is `(0, 0, −1)`.
    ///
    /// **`det = +1` is necessary and NOT sufficient**, which is the trap worth
    /// leaving here: `(x, z, −y)` is also a rotation with determinant `+1`, and
    /// it renders upside down. A basis change must be checked by **sign**, not
    /// only by handedness.
    Position,
    /// One `u32` vertex-group index. See [`GR_FVF_GROUP`].
    Group,
    /// 3 × `f32`.
    Normal,
    /// One `D3DCOLOR`, **BGRA** byte order (assumed). It sits after `Normal`
    /// and before `Tangent`.
    Diffuse,
    /// 3 × `f32`.
    Tangent,
    /// 3 × `f32`.
    Bitangent,
    /// Three packed dwords. Unreachable from disk — see
    /// [`dat_fvf_to_gr_fvf`].
    TangentFrame,
    /// 2 × `f32`. The payload is the set number, `0..=7`.
    TexCoord(u8),
}

/// One attribute's byte offset within a vertex, and how wide it is.
///
/// Deliberately **not** a GPU format: `eden-render` maps [`VertexAttr::semantic`]
/// onto a `vulkano::format::Format`, and this crate must not know that type
/// exists.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct VertexAttr {
    /// What this attribute is.
    pub semantic: VertexSemantic,
    /// Byte offset from the start of the vertex.
    ///
    /// Each attribute sits at the stride of `fvf & (bit - 1)`,
    /// texcoord set `i` at `stride(fvf & 0xff) + 8 i`.
    /// [`VertexSemantic::TangentFrame`] is unreachable from a `dat_fvf` — see
    /// [`dat_fvf_to_gr_fvf`].
    pub offset: u16,
    /// Width in bytes, from the stride tables.
    pub size: u16,
}

/// The decoded FVF: the attribute set, their offsets, and the stride.
///
/// Built by [`VertexLayout::from_dat_fvf`]. `stride` is a [`NonZeroU16`]
/// because a zero stride would make a geoset's `vertex_count` unbounded —
/// the one allocation hazard this format has.
///
/// **The attributes tile the stride exactly**, for every one of the 65,536
/// `gr_fvf` values — `attribute_sizes_sum_to_the_stride` proves it. So there
/// is no residual, and no room for an attribute this table does not name.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VertexLayout {
    raw_gr_fvf: u32,
    stride: NonZeroU16,
    attrs: Vec<VertexAttr>,
}

impl VertexLayout {
    /// Decodes the `dat_fvf` stored at a geoset record's `+0x14`.
    ///
    /// # Errors
    ///
    /// [`FvfError::ZeroStride`] or [`FvfError::MissingPosition`]. See each
    /// variant for which finding it enforces.
    pub fn from_dat_fvf(dat_fvf: u32) -> Result<Self, FvfError> {
        Self::from_gr_fvf(dat_fvf_to_gr_fvf(dat_fvf))
    }

    /// Decodes an already-converted `gr_fvf`.
    ///
    /// Private because nothing on the disk path holds one: a `gr_fvf` is only
    /// ever derived from a record's `+0x14`. It stays here as the primitive the
    /// tables are actually indexed by, and as what the stride invariants are
    /// stated over.
    fn from_gr_fvf(gr_fvf: u32) -> Result<Self, FvfError> {
        let stride = gr_fvf_stride(gr_fvf);
        let Some(stride) = NonZeroU16::new(stride) else {
            return Err(FvfError::ZeroStride { gr_fvf });
        };
        if gr_fvf & GR_FVF_POSITION == 0 {
            return Err(FvfError::MissingPosition { gr_fvf });
        }

        // Bit order: each attribute at the stride of `fvf & (bit - 1)`.
        let mut attrs = Vec::new();
        let mut offset = 0u16;
        let mut push = |bit: u32, semantic: VertexSemantic, size: u16| {
            if gr_fvf & bit != 0 {
                attrs.push(VertexAttr {
                    semantic,
                    offset,
                    size,
                });
                // Bounded by MAX_VERTEX_STRIDE; saturation is unreachable and
                // is here so the sum cannot wrap rather than as a code path.
                offset = offset.saturating_add(size);
            }
        };
        push(GR_FVF_POSITION, VertexSemantic::Position, 12);
        push(GR_FVF_GROUP, VertexSemantic::Group, 4);
        push(GR_FVF_NORMAL, VertexSemantic::Normal, 12);
        push(GR_FVF_DIFFUSE, VertexSemantic::Diffuse, 4);
        push(GR_FVF_TANGENT, VertexSemantic::Tangent, 12);
        push(GR_FVF_BITANGENT, VertexSemantic::Bitangent, 12);
        push(GR_FVF_TANGENT_FRAME, VertexSemantic::TangentFrame, 12);
        for set in 0..MAX_TEXCOORD_SETS {
            push(GR_FVF_TEXCOORD0 << set, VertexSemantic::TexCoord(set), 8);
        }

        Ok(Self {
            raw_gr_fvf: gr_fvf,
            stride,
            attrs,
        })
    }

    /// Bytes per vertex. Never zero.
    #[must_use]
    pub fn stride(&self) -> NonZeroU16 {
        self.stride
    }

    /// The converted format word this layout was built from.
    ///
    /// Carried so a caller can count sightings of [`GR_FVF_UNKNOWN_BIT7`]
    /// without this module inventing a meaning for it.
    #[must_use]
    pub fn raw_gr_fvf(&self) -> u32 {
        self.raw_gr_fvf
    }

    /// Every attribute present, in the order they appear inside a vertex.
    #[must_use]
    pub fn attrs(&self) -> &[VertexAttr] {
        &self.attrs
    }

    /// The attribute for `semantic`, or `None` when the vertex has none.
    #[must_use]
    pub fn attr(&self, semantic: VertexSemantic) -> Option<VertexAttr> {
        self.attrs.iter().copied().find(|a| a.semantic == semantic)
    }

    /// Whether this vertex carries `semantic`.
    #[must_use]
    pub fn has(&self, semantic: VertexSemantic) -> bool {
        self.attr(semantic).is_some()
    }
}

/// The stride: four table lookups, summed.
fn gr_fvf_stride(gr_fvf: u32) -> u16 {
    let low = lookup(&STRIDE_LOW, gr_fvf, 0, 0xf);
    let mid = lookup(&STRIDE_MID, gr_fvf, 4, 0x7);
    let tex0 = lookup(&STRIDE_TEX, gr_fvf, 8, 0xf);
    let tex1 = lookup(&STRIDE_TEX, gr_fvf, 12, 0xf);
    // Four entries of at most 36 each: the sum cannot exceed
    // MAX_VERTEX_STRIDE, so saturation is unreachable and is written for the
    // structural guarantee rather than as a case.
    low.saturating_add(mid)
        .saturating_add(tex0)
        .saturating_add(tex1)
}

/// `table[(word >> shift) & mask]`, total.
///
/// `mask` is never wider than the table, so `get` always hits and
/// `unwrap_or(0)` is unreachable; it is how this stays panic-free without an
/// `#[allow(clippy::indexing_slicing)]` that a later edit could outlive.
fn lookup(table: &[u16], word: u32, shift: u32, mask: u32) -> u16 {
    let index = u8::try_from((word >> shift) & mask).unwrap_or(0);
    table.get(usize::from(index)).copied().unwrap_or(0)
}

/// Why a vertex format word could not be decoded.
///
/// Every variant carries the `gr_fvf` as a **named field**, so a diagnostic
/// reads the number without parsing a message.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FvfError {
    /// The word carries no size-bearing bit, so a vertex would be zero bytes
    /// wide and the geoset's `vertex_count` would be unbounded.
    /// Rejected before anything is sized.
    #[error("fvf {gr_fvf:#x} yields a zero vertex stride")]
    ZeroStride {
        /// The converted word.
        gr_fvf: u32,
    },

    /// No [`GR_FVF_POSITION`] bit, which is required.
    #[error("fvf {gr_fvf:#x} has no position attribute")]
    MissingPosition {
        /// The converted word.
        gr_fvf: u32,
    },
}

#[cfg(test)]
mod tests {
    // Test scaffolding only: the arithmetic below re-derives the stride
    // tables from their bit formulas over values under 256, where an overflow
    // would be a bug in the test rather than a parse hazard.
    #![allow(clippy::arithmetic_side_effects)]

    use super::{
        FvfError, GR_FVF_BITANGENT, GR_FVF_DIFFUSE, GR_FVF_GROUP, GR_FVF_NORMAL, GR_FVF_POSITION,
        GR_FVF_TANGENT, GR_FVF_TANGENT_FRAME, GR_FVF_TEXCOORD0, GR_FVF_UNKNOWN_BIT7,
        MAX_VERTEX_STRIDE, STRIDE_LOW, STRIDE_MID, STRIDE_TEX, VertexAttr, VertexLayout,
        VertexSemantic, dat_fvf_to_gr_fvf, gr_fvf_stride,
    };

    /// The stride tables against their bit formulas: an error in any entry
    /// breaks one of these.
    #[test]
    fn stride_tables_match_their_bit_formulas() {
        for (i, entry) in STRIDE_LOW.iter().enumerate() {
            let i = u16::try_from(i).unwrap();
            let expect =
                12 * (i & 1) + 4 * ((i >> 1) & 1) + 12 * ((i >> 2) & 1) + 4 * ((i >> 3) & 1);
            assert_eq!(*entry, expect, "tbl_low[{i}]");
        }
        for (i, entry) in STRIDE_MID.iter().enumerate() {
            assert_eq!(
                *entry,
                12 * u16::try_from(i.count_ones()).unwrap(),
                "tbl_mid[{i}]"
            );
        }
        for (i, entry) in STRIDE_TEX.iter().enumerate() {
            assert_eq!(
                *entry,
                8 * u16::try_from(i.count_ones()).unwrap(),
                "tbl_tex[{i}]"
            );
        }
    }

    /// Two known strides, stated over `gr_fvf`.
    #[test]
    fn the_two_strides_come_out() {
        assert_eq!(gr_fvf_stride(0x105), 32);
        assert_eq!(gr_fvf_stride(0x107), 36);
    }

    /// Every attribute's width comes from the tables, so the offsets can only
    /// be self-consistent if they tile the stride exactly. This holds over
    /// **every** `gr_fvf`, and it is what a dropped or duplicated `push`
    /// would break.
    #[test]
    fn attribute_sizes_sum_to_the_stride() {
        for gr_fvf in 0u32..0x1_0000 {
            let Ok(layout) = VertexLayout::from_gr_fvf(gr_fvf) else {
                continue;
            };
            let mut offset = 0u16;
            for attr in layout.attrs() {
                assert_eq!(attr.offset, offset, "gr_fvf {gr_fvf:#x}");
                offset += attr.size;
            }
            assert_eq!(offset, layout.stride().get(), "gr_fvf {gr_fvf:#x}");
        }
    }

    #[test]
    fn the_widest_vertex_is_one_hundred_and_thirty_two_bytes() {
        let mut widest = 0;
        for gr_fvf in 0u32..0x1_0000 {
            widest = widest.max(gr_fvf_stride(gr_fvf));
        }
        assert_eq!(widest, MAX_VERTEX_STRIDE);
    }

    /// The group index sits at `+12`, **before** the normal. Anything assuming
    /// "normal at +12" is four bytes out on every grouped mesh.
    #[test]
    fn the_group_index_sits_before_the_normal() {
        let layout =
            VertexLayout::from_gr_fvf(GR_FVF_POSITION | GR_FVF_GROUP | GR_FVF_NORMAL).unwrap();
        assert_eq!(
            layout.attr(VertexSemantic::Group),
            Some(VertexAttr {
                semantic: VertexSemantic::Group,
                offset: 12,
                size: 4,
            })
        );
        assert_eq!(
            layout.attr(VertexSemantic::Normal).map(|a| a.offset),
            Some(16)
        );
        assert_eq!(layout.stride().get(), 28);

        // Without the group bit the normal *is* at +12, which is exactly why
        // the offset must be computed and never assumed.
        let ungrouped = VertexLayout::from_gr_fvf(GR_FVF_POSITION | GR_FVF_NORMAL).unwrap();
        assert_eq!(
            ungrouped.attr(VertexSemantic::Normal).map(|a| a.offset),
            Some(12)
        );
    }

    /// Bit ranges of the conversion: `{0..=3}`, `{4,5}`, `{8..=15}`. So a
    /// tangent frame and the unknown bit 7 cannot come off disk, which moots
    /// bit 7's meaning for file data.
    #[test]
    fn no_dat_fvf_can_set_bit_six_or_seven() {
        let forbidden = GR_FVF_TANGENT_FRAME | GR_FVF_UNKNOWN_BIT7;
        for dat_fvf in 0u32..0x1_0000 {
            assert_eq!(
                dat_fvf_to_gr_fvf(dat_fvf) & forbidden,
                0,
                "dat_fvf {dat_fvf:#x}"
            );
        }
        // The high half of a `dat_fvf` is discarded entirely, so widening the
        // sweep proves nothing more -- state that rather than sweep 2^32.
        assert_eq!(dat_fvf_to_gr_fvf(0xffff_0000), 0);
    }

    /// The permutation itself, on the one worked case: `dat_fvf` bits 4..=11
    /// become the texcoord nibbles, bits 12..=13 the tangent pair, bits
    /// 0..=3 pass through.
    #[test]
    fn the_conversion_moves_the_three_bit_ranges() {
        assert_eq!(dat_fvf_to_gr_fvf(0x000f), 0x000f);
        assert_eq!(dat_fvf_to_gr_fvf(0x0ff0), 0xff00);
        assert_eq!(dat_fvf_to_gr_fvf(0x3000), 0x0030);
        assert_eq!(dat_fvf_to_gr_fvf(0x0015), 0x0105);
    }

    #[test]
    fn a_format_with_no_size_bearing_bit_is_a_zero_stride() {
        assert_eq!(
            VertexLayout::from_gr_fvf(0),
            Err(FvfError::ZeroStride { gr_fvf: 0 })
        );
        assert_eq!(
            VertexLayout::from_dat_fvf(0),
            Err(FvfError::ZeroStride { gr_fvf: 0 })
        );
        // Bit 7 alone is size-free, which is what makes ZeroStride reachable
        // for a non-zero word.
        assert_eq!(
            VertexLayout::from_gr_fvf(GR_FVF_UNKNOWN_BIT7),
            Err(FvfError::ZeroStride {
                gr_fvf: GR_FVF_UNKNOWN_BIT7
            })
        );
    }

    #[test]
    fn a_format_without_a_position_is_refused() {
        assert_eq!(
            VertexLayout::from_gr_fvf(GR_FVF_TEXCOORD0),
            Err(FvfError::MissingPosition {
                gr_fvf: GR_FVF_TEXCOORD0
            })
        );
    }

    /// `Tangent` sits at the stride of `fvf & 0xf`, which
    /// counts `Diffuse`: a diffuse beside the tangent pair sits before it.
    #[test]
    fn diffuse_sits_before_the_tangent_pair() {
        let fvf =
            GR_FVF_POSITION | GR_FVF_NORMAL | GR_FVF_DIFFUSE | GR_FVF_TANGENT | GR_FVF_BITANGENT;
        let layout = VertexLayout::from_gr_fvf(fvf).unwrap();
        let offset = |s| layout.attr(s).map(|a| a.offset);
        assert_eq!(offset(VertexSemantic::Diffuse), Some(24));
        assert_eq!(offset(VertexSemantic::Tangent), Some(28));
        assert_eq!(offset(VertexSemantic::Bitangent), Some(40));
        assert_eq!(layout.stride().get(), 52);
        assert_eq!(
            offset(VertexSemantic::Tangent),
            Some(gr_fvf_stride(fvf & 0xf))
        );
        assert_eq!(
            offset(VertexSemantic::Bitangent),
            Some(gr_fvf_stride(fvf & 0x1f))
        );
    }

    /// The particle/cloud format, by value: stride 24
    /// and a diffuse. It does not come through a geoset record, but the layout
    /// must reproduce it.
    #[test]
    fn the_cloud_format_is_twenty_four_bytes() {
        let layout = VertexLayout::from_gr_fvf(0x109).unwrap();
        assert_eq!(layout.stride().get(), 24);
        assert!(layout.has(VertexSemantic::Diffuse));
        assert!(layout.has(VertexSemantic::TexCoord(0)));
        assert!(!layout.has(VertexSemantic::TexCoord(1)));
    }

    /// All eight texcoord sets, at the right offsets, from the top nibble as
    /// well as the bottom one -- the second `tbl_tex` lookup is easy to drop.
    #[test]
    fn all_eight_texcoord_sets_decode() {
        let fvf = GR_FVF_POSITION | 0xff00;
        let layout = VertexLayout::from_gr_fvf(fvf).unwrap();
        assert_eq!(layout.stride().get(), 12 + 8 * 8);
        for set in 0..8u8 {
            assert_eq!(
                layout.attr(VertexSemantic::TexCoord(set)).map(|a| a.offset),
                Some(12 + 8 * u16::from(set)),
                "set {set}"
            );
        }
    }
}
