//! [`MeshDesc`]: the renderer-neutral shape of one LOD of one geoset, and the
//! only geometry type `eden-render` may name.
//!
//! # Why this type exists at all
//!
//! [`Geoset`] is **nearly the seam already**. It exposes
//! [`vertex_bytes`](Geoset::vertex_bytes), [`index_bytes`](Geoset::index_bytes)
//! and a [`VertexLayout`](super::VertexLayout), it names no graphics type and
//! no axis convention, and the shortest path to a first frame is for the
//! renderer to take a `Geoset` and read those three. **`MeshDesc` exists
//! precisely so that it does not**, and the two reasons are properties of
//! `Geoset` rather than preferences about it:
//!
//! * `Geoset` is **borrowed from the archive buffer** (`Geoset<'a>`, whose
//!   vertex, index and seam views are `&'a [u8]` into the caller's
//!   decompressed chunk). A renderer holding one ties frame lifetime to
//!   asset-buffer lifetime.
//! * `Geoset` is a **parser type**. Every field the model format gains as
//!   decoding improves becomes reachable from the renderer for free, without
//!   anyone deciding it should be — the seam widens by accident rather than by
//!   decision.
//!
//! That is the difference between a seam and a coincidence, and it is
//! the parser / renderer hard boundary stated positively. The seam set
//! is `TextureDesc`,
//! `TextureFormat`, `MeshDesc`, and nothing else. **A parser output type is
//! never admissible**, which is why [`VertexLayout`](super::VertexLayout) does
//! not cross: it owns a `Vec<VertexAttr>`, so it is neither `Copy` nor
//! lifetime-free, and the vertex input state is built from [`MeshDesc`]'s
//! scalars instead.
//!
//! # The precedent, and what it actually is
//!
//! [`TextureDesc`](crate::texture::TextureDesc) is
//! `{ width, height, format, levels }` — **scalars, and not one byte of image
//! data**. It is `Copy` and lifetime-free *because it carries no payload at
//! all*, and the payload crosses by a separate mechanism:
//! [`AtexImage::decode_level_into`](crate::texture::AtexImage::decode_level_into),
//! a caller-supplied slice. `MeshDesc` copies that **shape**, not merely that
//! crate: the shape crosses by value, the bytes cross as `&[u8]` parameters of
//! the call that consumes them, borrowed for that call and copied before it
//! returns.
//!
//! The *field set* is a projection of [`super::geoset`] and [`super::fvf`], both of which carry
//! `Source:` notes.

use std::num::NonZeroU16;

use super::fvf::VertexSemantic;
use super::geoset::{Geoset, Lod};

/// One LOD of one geoset, as the renderer consumes it: **no bytes, no
/// lifetime, no graphics-API type.**
///
/// Every field is a scalar, so this type forces nothing into the seam set:
/// it adds no closure member at all. It is `Copy` on
/// purpose — a renderer can hold it, compare it, or put it in a pipeline cache
/// key without borrowing anything this crate owns.
///
/// # Which space the positions are in
///
/// **The game's own world space, exactly as stored: `x` east-west, `y` north-south,
/// and world up is `−Z`.** No axis conversion, no re-basing and no unit
/// scaling is applied anywhere on the path that produces this descriptor, and
/// none may be — `VertexSemantic::Position`'s docs carry the same rule as a
/// parser obligation, and it is fixed as Eden's world space rather
/// than as one crate's habit.
///
/// This sentence is the *contract*, not a field. Eden has
/// **exactly one** conversion exists in Eden — game world space → Vulkan clip
/// space, realised in the projection matrix, living in `eden-render` because
/// that is the crate that owns the target. An axis field here would be a field
/// with one value that invites a second conversion site, and a wrong picture
/// would then have two places to look instead of one.
///
/// The **winding order** is not known and is not settled here.
///
/// # What it does not carry
///
/// The vertex and index bytes, and the full [`VertexLayout`](super::VertexLayout).
/// The bytes cross as separate `&[u8]` arguments of the upload call; the
/// layout does not cross at all.
///
/// # Construction
///
/// [`Geoset::mesh_desc`] and nowhere else, mirroring
/// [`AtexImage::desc`](crate::texture::AtexImage::desc). That is not tidiness:
/// a `MeshDesc` a *caller* assembled out of `vertex_bytes()`, `index_bytes()`
/// and `layout()` would leave the temptation the boundary exists to remove
/// exactly where it was, and move it one crate over. **It is a convention
/// rather than a mechanism** — the fields are `pub`, following `TextureDesc`,
/// so nothing stops a `MeshDesc { .. }` literal in another crate of this
/// workspace.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MeshDesc {
    /// Geoset record `+0x10`. Never zero — the walk refuses a record whose
    /// vertex count is zero.
    pub vertex_count: u32,
    /// The FVF stride, `1..=`[`MAX_VERTEX_STRIDE`](super::fvf::MAX_VERTEX_STRIDE).
    ///
    /// [`NonZeroU16`] for the reason
    /// [`VertexLayout`](super::VertexLayout) already gives: a zero stride
    /// makes [`vertex_count`](MeshDesc::vertex_count) unbounded, which is the
    /// one allocation hazard this format has.
    pub stride: NonZeroU16,
    /// Byte offset of the position attribute within a vertex, three `f32`
    /// wide.
    ///
    /// `0` for every layout the format can express —
    /// [`VertexLayout`](super::VertexLayout) pushes `Position` first, and a
    /// layout without it is refused as
    /// [`FvfError::MissingPosition`](super::FvfError::MissingPosition). Carried
    /// as a field rather than assumed because a renderer deriving it from
    /// silence is how a later change becomes a two-place edit.
    pub position_offset: u16,
    /// Byte offset of the **vertex group index**, one `u32` wide, or `None`
    /// when the vertex carries none.
    ///
    /// The group is the unit of rigid transform: each group names `1..=4`
    /// skeleton transform ids which collapse into one matrix by
    /// unweighted mean ([`super::combine`] is that collapse), and a vertex
    /// selects its matrix with this one index. There are **no weights and no
    /// per-vertex bone list anywhere in this format**, so
    /// this single `u32` is the whole of what a skinned draw needs from a
    /// vertex.
    ///
    /// Present for every **character** geoset — a character combine needs
    /// `POSITION | GROUP | NORMAL` on every geoset entering it — and
    /// `gr_fvf 0x0107` puts it at **12**, immediately after the position.
    ///
    /// # `None` is a claim about the geoset, not a gap
    ///
    /// **no group attribute implies exactly one group.** So `None` here says *this geoset has a
    /// single group* rather than *this offset is unknown*, and a consumer may treat every vertex as
    /// group 0 — which is why the renderer needs no second pipeline variant for it.
    ///
    /// # Why the niche is exact, for the third time in this struct
    ///
    /// [`VertexLayout`](super::VertexLayout) pushes `Position` first at 12
    /// bytes and refuses a layout without it
    /// ([`FvfError::MissingPosition`](super::FvfError::MissingPosition)), and
    /// [`VertexSemantic::Group`](super::VertexSemantic) is pushed immediately
    /// after it — so a present group index sits at offset **≥ 12 in every
    /// layout the format can express** and offset `0` is unrepresentable. That
    /// is the same argument [`normal_offset`](MeshDesc::normal_offset) and
    /// [`texcoord0_offset`](MeshDesc::texcoord0_offset) already make, and it
    /// is what lets [`NonZeroU16`]'s niche carry `None` for free.
    ///
    /// The seam set does not grow: `Option<NonZeroU16>` is already two other
    /// fields' type here, so **nothing new crosses the boundary**.
    pub group_offset: Option<NonZeroU16>,
    /// Byte offset of the normal attribute, three `f32` wide, or `None` when
    /// the vertex carries none.
    ///
    /// Present for every **character** geoset — a character combine needs
    /// `POSITION | GROUP | NORMAL` set and `DIFFUSE` clear on every geoset
    /// entering it — and `gr_fvf 0x0107` puts it at **16**.
    /// It is still an `Option` because
    /// [`GR_FVF_NORMAL`](super::fvf::GR_FVF_NORMAL) is bit `0x0004` and the
    /// **format** does not require it: characters need it, not the file format,
    /// so `None` is reachable for anything else and the
    /// renderer needs a path for it.
    ///
    /// # Why the niche is exact rather than lucky
    ///
    /// [`VertexLayout`](super::VertexLayout) pushes `Position` **first** at 12
    /// bytes and refuses a layout without it
    /// ([`FvfError::MissingPosition`](super::FvfError::MissingPosition)), so a
    /// present normal sits at offset **≥ 12 in every layout the format can
    /// express**. Offset `0` is unrepresentable, which is what makes
    /// [`NonZeroU16`]'s niche carry `None` for free:
    /// `size_of::<Option<NonZeroU16>>()` is 2.
    ///
    /// The contract is enforced: `_mesh_desc_is_plain_copy_data` makes a
    /// borrowed or non-`Copy` field a **compile error**.
    pub normal_offset: Option<NonZeroU16>,
    /// Byte offset of **texcoord set 0**, two `f32` wide, or `None` when the
    /// vertex carries none.
    ///
    /// **Named `texcoord0_offset`, not `texcoord_offset`, and the `0` is
    /// load-bearing.** [`VertexSemantic::TexCoord`](super::VertexSemantic)
    /// carries a set number `0..=7`, and retail geosets reach **six** texcoord
    /// sets. One scalar is all it claims to be; the unnumbered name would have
    /// to be widened later by a rename rather than by an addition, and a
    /// renamed field is the one kind of change a caller cannot ignore.
    ///
    /// The character FVF is `gr_fvf 0x0107` — Position@0, Group@12, Normal@16,
    /// **TexCoord0@28**, stride 36 — and it is the archive's most common layout
    /// at 33,132 geosets.
    ///
    /// # Why the niche is exact, again
    ///
    /// [`VertexLayout`](super::VertexLayout) pushes `Position` first at 12
    /// bytes and refuses a layout without it, so a present texcoord sits at
    /// offset **>= 12 in every layout the format can express** and offset `0`
    /// is unrepresentable — the same argument
    /// [`normal_offset`](MeshDesc::normal_offset) makes, for the same reason.
    pub texcoord0_offset: Option<NonZeroU16>,
    /// Byte offset of **texcoord set 1**, or `None` when the vertex carries
    /// none.
    ///
    /// # Why THREE channels, and why three rather than N
    ///
    /// **The bound is the game's, not a budget.** The game's terrain blends a
    /// cell from up to **three** tile layers, written **into a vertex** — so a
    /// descriptor that carries one texcoord cannot express the format, and one
    /// that carries three expresses it exactly.
    ///
    /// Not a general `[Option<NonZeroU16>; 8]` even though
    /// [`VertexSemantic::TexCoord`](super::VertexSemantic) allows sets `0..=7`
    /// and the retail sweep reaches six: an array would be a claim about model
    /// geosets that nothing here has shown, and the three that exist are
    /// the three the terrain bake fills. A fourth is an addition, not a
    /// rename — the same argument `texcoord0_offset`'s `0` makes.
    ///
    /// The seam set stays at **three types**: `Option<NonZeroU16>` is already
    /// `normal_offset`'s and `texcoord0_offset`'s type, so nothing new crosses
    /// the boundary.
    pub texcoord1_offset: Option<NonZeroU16>,
    /// Byte offset of **texcoord set 2**, or `None` when the vertex carries
    /// none. The third and last of the terrain blend's layers — see
    /// [`texcoord1_offset`](MeshDesc::texcoord1_offset) for why three.
    pub texcoord2_offset: Option<NonZeroU16>,
    /// Byte offset of **texcoord set 3**, or `None`. Model materials sample
    /// sets 1-3 through their texture stages (`texArray`); the terrain bake
    /// fills only 1 and 2.
    pub texcoord3_offset: Option<NonZeroU16>,
    /// Byte offset of **texcoord set 4**, or `None`: the retail sweep reaches
    /// six sets, and an authored vertex program declares them
    /// (`dcl_texcoord4`, the DX9S vertex translator).
    pub texcoord4_offset: Option<NonZeroU16>,
    /// Byte offset of **texcoord set 5**, or `None` ([`MeshDesc::texcoord4_offset`]).
    pub texcoord5_offset: Option<NonZeroU16>,
    /// Byte offset of the **tangent**, three `f32` wide, or `None` when the
    /// vertex carries none.
    ///
    /// The tangent frame is AUTHORED per vertex (`GR_FVF_TANGENT` /
    /// `GR_FVF_BITANGENT`, always together in retail, [`super::fvf`]); a
    /// material pass whose stage key names tangent space reads both.
    /// Nothing derives one from the UVs.
    ///
    /// The niche is exact for the reason
    /// [`normal_offset`](MeshDesc::normal_offset) gives: `Position` is pushed
    /// first, so a present tangent sits at offset `>= 12`. Same type as the
    /// fields above: the seam set does not grow.
    pub tangent_offset: Option<NonZeroU16>,
    /// Byte offset of the **bitangent**, three `f32` wide, or `None` — the
    /// other half of [`tangent_offset`](MeshDesc::tangent_offset)'s frame.
    pub bitangent_offset: Option<NonZeroU16>,
    /// Indices in the range about to be drawn — **one LOD, after
    /// [`Geoset::lod_range`] has applied the dedup rule**.
    ///
    /// Not the sum of [`Geoset::lod_index_counts`], and that difference is the
    /// dedup rule's whole point: an LOD whose index count equals the previous
    /// LOD's is not stored again and shares that LOD's range.
    ///
    /// The bytes this counts are
    /// `index_bytes()[2 * lod_range.start .. 2 * lod_range.end]`, which is
    /// what the caller passes as the upload call's `indices` slice.
    pub index_count: u32,
    /// Bytes per index. `2` for every geoset in the format.
    ///
    /// A field because the renderer must bind an index type, and deriving it
    /// from silence is how a `u32` path later becomes a two-place change.
    pub index_width: u8,
}

impl MeshDesc {
    /// Positions alone at the vertex's start, 16-bit indices: what a
    /// hand-written mesh names its further attributes on top of.
    pub const fn bare(vertex_count: u32, stride: NonZeroU16, index_count: u32) -> Self {
        Self {
            vertex_count,
            stride,
            position_offset: 0,
            group_offset: None,
            normal_offset: None,
            texcoord0_offset: None,
            texcoord1_offset: None,
            texcoord2_offset: None,
            texcoord3_offset: None,
            texcoord4_offset: None,
            texcoord5_offset: None,
            tangent_offset: None,
            bitangent_offset: None,
            index_count,
            index_width: 2,
        }
    }
}

impl Geoset<'_> {
    /// The renderer-neutral shape of one LOD of this geoset.
    ///
    /// Total: every field is already checked by the walk that produced
    /// this geoset, so there is nothing left to fail. `position_offset` falls
    /// back to `0` for a layout with no position attribute, which
    /// [`VertexLayout::from_dat_fvf`](super::VertexLayout::from_dat_fvf)
    /// makes unreachable by refusing such a layout before a `Geoset` exists.
    #[must_use]
    pub fn mesh_desc(&self, lod: Lod) -> MeshDesc {
        let range = self.lod_range(lod);
        MeshDesc {
            vertex_count: self.vertex_count(),
            stride: self.layout().stride(),
            position_offset: self
                .layout()
                .attr(VertexSemantic::Position)
                .map_or(0, |attr| attr.offset),
            // Same `and_then` as the three offsets below, and the same
            // reason: a hypothetical zero offset degrades to `None`, which
            // for this field is not even a degradation -- `None` means "one
            // group", which is what a geoset with no group attribute has.
            group_offset: self
                .layout()
                .attr(VertexSemantic::Group)
                .and_then(|attr| NonZeroU16::new(attr.offset)),
            // `and_then` rather than `map` + `expect`: a hypothetical zero
            // offset degrades to `None` — draw with the fallback — rather
            // than panicking on retail input, which is the rule every parser
            // in this crate follows.
            normal_offset: self
                .layout()
                .attr(VertexSemantic::Normal)
                .and_then(|attr| NonZeroU16::new(attr.offset)),
            // Set 0 specifically: `attr` matches on the payload too, so a
            // model whose only texcoord is set 1 reports `None` here rather
            // than silently binding the wrong set's offset.
            texcoord0_offset: self
                .layout()
                .attr(VertexSemantic::TexCoord(0))
                .and_then(|attr| NonZeroU16::new(attr.offset)),
            // Sets 1-3: a material stage samples them (`texArray`).
            texcoord1_offset: self
                .layout()
                .attr(VertexSemantic::TexCoord(1))
                .and_then(|attr| NonZeroU16::new(attr.offset)),
            texcoord2_offset: self
                .layout()
                .attr(VertexSemantic::TexCoord(2))
                .and_then(|attr| NonZeroU16::new(attr.offset)),
            texcoord3_offset: self
                .layout()
                .attr(VertexSemantic::TexCoord(3))
                .and_then(|attr| NonZeroU16::new(attr.offset)),
            // Sets 4-5: an authored vertex program's `dcl_texcoord4/5`.
            texcoord4_offset: self
                .layout()
                .attr(VertexSemantic::TexCoord(4))
                .and_then(|attr| NonZeroU16::new(attr.offset)),
            texcoord5_offset: self
                .layout()
                .attr(VertexSemantic::TexCoord(5))
                .and_then(|attr| NonZeroU16::new(attr.offset)),
            // The authored tangent frame, for a tangent-space stage key.
            tangent_offset: self
                .layout()
                .attr(VertexSemantic::Tangent)
                .and_then(|attr| NonZeroU16::new(attr.offset)),
            bitangent_offset: self
                .layout()
                .attr(VertexSemantic::Bitangent)
                .and_then(|attr| NonZeroU16::new(attr.offset)),
            index_count: range.end.saturating_sub(range.start),
            index_width: 2,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::arithmetic_side_effects,
        clippy::unwrap_used,
        reason = "test scaffolding sizes synthetic payloads from literal counts"
    )]

    use std::num::NonZeroU16;

    use super::MeshDesc;
    use crate::model::fvf::{GR_FVF_POSITION, MAX_VERTEX_STRIDE};
    use crate::model::geoset::{GEOSET_RECORD_LEN, Geosets, Lod};

    /// The `dat_fvf` whose conversion is `gr_fvf 0x0107` — `Position | Group |
    /// Normal | TexCoord0`, stride 36, the real character layout
    /// (`model_checkpoints.rs` pins the conversion).
    const DAT_FVF_CHARACTER: u32 = 0x0017;

    /// A one-geoset array: three LOD0 indices, two vertices in the layout
    /// `dat_fvf` describes, one group, one transform id, no seams.
    fn array_at(lods: [u32; 3], dat_fvf: u32, stride: usize) -> Vec<u8> {
        let [n0, n1, n2] = lods;
        let stored_1 = if n1 == n0 { 0 } else { n1 };
        let stored_2 = if n2 == n1 { 0 } else { n2 };
        let total = n0 + stored_1 + stored_2;

        let mut b = Vec::new();
        b.extend_from_slice(&0u16.to_le_bytes()); // material
        b.extend_from_slice(&0u16.to_le_bytes()); // exporter flag
        for v in [n0, n1, n2, 2, dat_fvf, 1, 1, 0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(b.len(), GEOSET_RECORD_LEN);
        for i in 0..total {
            b.extend_from_slice(&u16::try_from(i).unwrap().to_le_bytes());
        }
        b.extend(std::iter::repeat_n(0u8, 2 * stride)); // two vertices
        b.extend_from_slice(&1u32.to_le_bytes()); // group 0 names one transform
        b.extend_from_slice(&7u32.to_le_bytes()); // transform id
        b
    }

    fn desc(lods: [u32; 3], lod: Lod) -> MeshDesc {
        desc_at(lods, lod, GR_FVF_POSITION, 12)
    }

    fn desc_at(lods: [u32; 3], lod: Lod, dat_fvf: u32, stride: usize) -> MeshDesc {
        let bytes = array_at(lods, dat_fvf, stride);
        let mut walker = Geosets::new(&bytes, 1).unwrap();
        let geoset = walker.next().unwrap().unwrap();
        assert_eq!(walker.remaining(), 0);
        geoset.mesh_desc(lod)
    }

    /// **The character layout** (`gr_fvf 0x0107`) is Position@0, **Group@12**,
    /// Normal@16, TexCoord0@28, stride 36, and the descriptor says so rather
    /// than leaving the renderer to add it up.
    ///
    /// Read the group index at the wrong offset and every vertex selects a
    /// matrix from a float's bit pattern, which is a character exploded across
    /// the map; read the texcoord at the normal's offset and the model samples
    /// the atlas with its own normals as UVs.
    ///
    /// Fails on a `mesh_desc` that does not read the layout's `Group`, `Normal`
    /// or `TexCoord(0)` attribute, on a canonical order that moves one, and on
    /// an offset synthesised as `position_offset` or a sentinel `0`.
    #[test]
    fn the_character_layout_reports_its_group_normal_and_texcoord0_offsets() {
        let d = desc_at([3, 3, 3], Lod::L0, DAT_FVF_CHARACTER, 36);
        assert_eq!(d.stride.get(), 36);
        assert_eq!(d.position_offset, 0);
        assert_eq!(d.group_offset, NonZeroU16::new(12));
        assert_eq!(d.normal_offset, NonZeroU16::new(16));
        assert_eq!(d.texcoord0_offset, NonZeroU16::new(28));
    }

    /// **A model geoset reports texcoord sets 1-3**, which its material
    /// stages sample. Dat `0xF7` = the character layout plus sets 1-3:
    /// TexCoord0@28, 1@36, 2@44, 3@52, stride 60.
    ///
    /// Fails on sets 1-3 left `None` or read at a neighbour's offset.
    #[test]
    fn a_model_layout_reports_texcoord_sets_1_to_3() {
        let d = desc_at([3, 3, 3], Lod::L0, 0xF7, 60);
        assert_eq!(d.texcoord0_offset, NonZeroU16::new(28));
        assert_eq!(d.texcoord1_offset, NonZeroU16::new(36));
        assert_eq!(d.texcoord2_offset, NonZeroU16::new(44));
        assert_eq!(d.texcoord3_offset, NonZeroU16::new(52));
        let plain = desc_at([3, 3, 3], Lod::L0, DAT_FVF_CHARACTER, 36);
        assert_eq!(
            (plain.texcoord1_offset, plain.texcoord3_offset),
            (None, None)
        );
    }

    /// **A layout with the authored tangent frame reports both offsets.** Dat
    /// `0x3017` = the character layout plus `0x1000` tangent and `0x2000`
    /// bitangent (the FVF select): Position@0, Group@12, Normal@16,
    /// Tangent@28, Bitangent@40, TexCoord0@52, stride 60.
    ///
    /// Fails on the frame left `None`, tangent and bitangent swapped, or the
    /// texcoord read at the tangent's offset.
    #[test]
    fn a_tangent_layout_reports_its_frame() {
        let d = desc_at([3, 3, 3], Lod::L0, 0x3017, 60);
        assert_eq!(d.stride.get(), 60);
        assert_eq!(d.tangent_offset, NonZeroU16::new(28));
        assert_eq!(d.bitangent_offset, NonZeroU16::new(40));
        assert_eq!(d.texcoord0_offset, NonZeroU16::new(52));
        let plain = desc_at([3, 3, 3], Lod::L0, DAT_FVF_CHARACTER, 36);
        assert_eq!((plain.tangent_offset, plain.bitangent_offset), (None, None));
    }

    /// Each field from its own source. The group, normal and texcoord bits
    /// are **optional**, so a position-only layout reports `None` for each
    /// rather than a sentinel `0` the renderer would bind. A geoset without the
    /// group bit has exactly one group, and every vertex is group 0.
    ///
    /// Fails on an offset synthesised from silence, such as `12 + 4` computed
    /// unconditionally.
    #[test]
    fn every_field_comes_from_its_own_source() {
        let d = desc([3, 3, 3], Lod::L0);
        assert_eq!(d.vertex_count, 2);
        assert_eq!(d.stride.get(), 12, "the fixture layout is position-only");
        assert_eq!(d.position_offset, 0);
        assert_eq!(d.group_offset, None);
        assert_eq!(d.normal_offset, None);
        assert_eq!(d.texcoord0_offset, None);
        assert_eq!(d.index_count, 3);
        assert_eq!(d.index_width, 2);
        assert!(d.stride.get() <= MAX_VERTEX_STRIDE);
    }

    /// `index_count` is the LOD's own count **after** the dedup rule, not the
    /// sum of the three declared counts. A descriptor built from
    /// `lod_index_counts` directly would report 9 here.
    #[test]
    fn the_index_count_is_one_lod_after_the_dedup_rule() {
        assert_eq!(desc([3, 3, 3], Lod::L0).index_count, 3);
        assert_eq!(desc([3, 3, 3], Lod::L1).index_count, 3);
        assert_eq!(desc([3, 3, 3], Lod::L2).index_count, 3);
        assert_eq!(desc([6, 3, 3], Lod::L0).index_count, 6);
        assert_eq!(desc([6, 3, 3], Lod::L1).index_count, 3);
    }

    /// The seam type's contract, as a **compile error rather than a size
    /// proxy**: `MeshDesc` is `Copy` and owns everything it carries.
    ///
    /// **There is no size bound**: `size_of::<MeshDesc>() <= 16` neither
    /// implies the contract nor is implied by it. A `&[u8]` field is exactly
    /// 16 bytes on a 64-bit target and would pass, while the specified escape
    /// hatch (`[Option<NonZeroU16>; 8]` plus a mask, 32 bytes) would
    /// fail.
    ///
    /// **Known gap, stated rather than implied:** `Copy + 'static` still
    /// admits `*const u8` and `&'static [u8]`, so this is not full coverage
    /// of the seam's *"plain `Copy` data, no lifetime, no
    /// vulkano"*. It covers the case that actually arrives — a field borrowed
    /// from the archive buffer.
    ///
    /// **Controls, run rather than argued** (`rustc 1.97.1`):
    /// the positive case below compiles; a `MeshDesc<'a>` carrying an
    /// `&'a [u8]` fails with *"lifetime may not live long enough"*; a
    /// `Vec<u16>` field fails with `E0277: MeshDesc: Copy` is not satisfied.
    /// **The obvious `const _: fn() = || { fn f<T: Copy + 'static>() {} f::<MeshDesc>(); };`
    /// form is REFUSED**: it *passes* the
    /// borrowed case, because the turbofish elides `MeshDesc<'_>`'s lifetime
    /// to `'static` and the check silently succeeds on exactly the type it
    /// exists to reject.
    fn _mesh_desc_is_plain_copy_data(descriptor: MeshDesc) -> impl Copy + 'static {
        descriptor
    }
}
