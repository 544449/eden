//! "Bloat": the stream-0 → stream-2 model expansion.
//!
//! The `3000 → 4000` geometry transform reproduces retail stream-2 bytes in full.
//!
//! # Why this exists
//!
//! **The publisher's file service never sends the renderable form of a model, to
//! anyone.** It serves the file's MFT **stream 0**, whose chunks are the
//! `0x0BB8` (3000) family; Eden's model reader consumes the `0x0FA0` (4000)
//! family, which lives in **stream 2**. Stream 2 is built locally from
//! stream 0, and a missing stream 2 is a normal, handled state.
//!
//! So this module is what lets Eden render an asset fetched from the network.
//! Without it the network path returns a well-formed container with no
//! geometry in it.
//!
//! # The nine blocks
//!
//! The model expansion is nine blocks. Eight are implemented here; one is not:
//!
//! | source | dest | riff | what it is | here? |
//! |---|---|---|---|---|
//! | 3000 | 4000 | 2 | **geometry** — the expensive one | **yes**, [`expand_geometry`] |
//! | 3001 | 4001 | 2 | **animation** | yes, [`bloat_animation`]; alone in [`bloat_skeleton`] |
//! | 3003 | 4005 | 2 | texture table, version-stripped | yes |
//! | 3004 | 4006 | 2 | string table, version-stripped | yes |
//! | 3008 | 4013 | 2 | string table, version-stripped | yes |
//! | 3009 | 4014 | 2 | version-stripped | yes |
//! | 3006 | 4009 | 2 | gated copy | yes |
//! | 3002 | 4004 | 11 | gated copy | not built — see below |
//! | 3007 | 4011 | 11 | gated copy | not built — see below |
//!
//! **The second riff is not built at all.** Stream 11 holds only
//! `{4012, 4004, 4007, 4011}` and the geometry load reads none of them, so
//! producing it would be work with no consumer. If something later needs it,
//! the two blocks are one line each and the reason they are absent is this
//! sentence, not an oversight.
//!
//! **`4003` and `4010` are present in stream 0 and are deliberately dropped.**
//! Neither id occurs in any stream 2 or 11 in the retail archive.
//!
//! # What the geometry transform is
//!
//! The `0x0BB8` and `0x0FA0` forms of a model differ in exactly **three**
//! places; everything else is a verbatim
//! byte copy:
//!
//! 1. The `0x30`-byte header is carried across unchanged and **grows by
//!    `0x24` zero bytes**, which the twelve section blocks then fill in field
//!    by field. Every one of those fields is a count that precedes its block's
//!    data in the source and has nowhere else to live.
//! 2. The **cloth** block (`class_flags & 0x20`) is expanded by
//!    [`super::cloth`], in the no-reduction form; 11 % of models set the bit.
//!    What that form costs is the cloth's own LOD, and [`super::cloth`]'s
//!    module docs say why that is not a fudge.
//! 3. The **geosets** are decompressed: quantised normals to three floats,
//!    run-length-encoded UVs to two, `u8` group tables widened to `u32`,
//!    and a format word ([`super::fvf`]'s `dat_fvf`) **computed**, because the
//!    `0x0BB8` form does not store one anywhere.
//!
//! # The LOD calculation
//!
//! A geoset record's `+0x08` and `+0x0C` are two reduced index counts, and
//! the LOD calculation ([`super::reduce::calculate_lod`], a quadric edge
//! collapse) produces them together with two optional index buffers, from the
//! header's two LOD scales unless the geoset's flags `0x02` / `0x04` turn one
//! off. With both scales zero (or a malformed mesh) the record keeps
//! `n1 = n2 = n0` and no extra buffers.
//!
//! `Geoset::read` stores `stored_1 = (n1 == n0) ? 0 : n1` and
//! `stored_2 = (n2 == n1) ? 0 : n2`; the writer appends the LOD1 block iff
//! `n0 != n1` and the LOD2 block iff `n1 != n2`. Same predicate, opposite
//! direction — so `n1 = n2 = n0` reads back as "no extra buffers stored", which
//! is exactly what was written.
//! `the_lod_free_form_round_trips_through_edens_own_reader` pins it.
//!
//! # What a writer must get right that Eden's own reader will not catch
//!
//! All four of these are invisible to [`crate::map::MapChunks::parse`], which
//! is why they are enforced here rather than left to the round trip:
//!
//! 1. **The type byte is `2`**, not the source's byte carried across. The
//!    reader passes it through uninterpreted; `>= 9` is rejected.
//! 2. **No zero-size chunk is emitted.** Eden's reader accepts one happily; the
//!    game discards them.
//! 3. **Emission order is the BLOCK order, not the source order** —
//!    [`STREAM2_ORDER`]. Every retail stream-2 container is a subsequence of
//!    it.
//! 4. **Each id at most once.**
//!
//! # The parser questions
//!
//! Answered for the container framing and for [`expand_geometry`], the parser
//! here that reads attacker-controlled counts.
//!
//! - **Minimum valid input.** For [`bloat_model`], a five-byte FFNA container
//!   with no chunks; it produces [`BloatError::NoGeometry`], because a model
//!   without `3000` cannot become one Eden can read. For [`bloat_skeleton`],
//!   a container holding one `3001` of 44 header bytes and nothing else;
//!   its allocation is [`bloat_animation`]'s, bounded by the input. For
//!   [`expand_geometry`], `0x30` bytes — the header alone, with a `class_flags`
//!   gating no section on. **Under five bytes produces an empty expansion**,
//!   which rule 2 above then drops, so the container comes back without a
//!   `4000` chunk rather than with an empty one.
//! - **Maximum allocation.** Bounded by the input, by a constant factor. Every
//!   count in a `0x0BB8` chunk is multiplied by a **non-zero** stride and
//!   checked against the chunk end before anything is sized, so nothing here
//!   can be induced to allocate from a count alone. The largest single
//!   expansion is a geoset's vertex block: one vertex costs `12` bytes of
//!   input (its position) and at most
//!   [`super::fvf::MAX_VERTEX_STRIDE`]` = 132` of output, so an `N`-byte
//!   `0x0BB8` chunk yields at most about `8.25 N`. The framing blocks
//!   allocate nothing: every emitted payload is a subslice of a source chunk.
//! - **Truncation / unknown version / invalid offset.** There are no offsets
//!   in this format — every position is the sum of the lengths before it — so
//!   a wrong length silently mislocates everything after it rather than
//!   failing. The defence: **the section walk must land exactly on the chunk's
//!   last byte**, or the whole chunk is refused with
//!   [`GeometryError::TrailingBytes`]. Truncation inside a section is a
//!   [`GeometryError::Cursor`] naming the offset. The version word at `+0x00`
//!   is *not* checked here: it is carried across verbatim, and the geometry
//!   load checks `== 0x26` on the output. For the framing blocks, a payload
//!   shorter than its version word, or carrying the wrong version, means **that
//!   block emits nothing** and the rest proceed. Only a missing `3000` fails
//!   the whole call.
//!
//! # Where Eden is stricter, and why that is correct
//!
//! There are eight places where the format leaves the input unchecked. Seven are
//! enforced here — see [`GeometryError`]'s variants — and the precedent is
//! [`crate::map::container`], which already documents refusing what the game
//! tolerates. The input is attacker-controlled the moment Eden builds a model
//! from the network. The normal is the eighth and the one exception: Eden clamps
//! it, counts it and carries on, because refusing a whole model over one bad
//! vertex is worse than drawing it.
//!
//! # The collision stride, and what is untested
//!
//! The `class_flags & 0x10` section's per-record payload is `(a + 6b) × 2`,
//! **not `× 8`** — see `Walk::section_collision`.
//!
//! **Two sections are untested**: no retail model sets `0x200` or `0x400`, so
//! `Walk::section_200` and the `0x400` half of `Walk::section_collision` are
//! unvalidated, exactly as `4014` is among the framing blocks.

use eden_core::{Cursor, CursorError};

#[cfg(doc)]
use crate::animation::bloat::bloat_animation;
use crate::animation::bloat::{
    BloatError as AnimationBloatError, ExpandedAnimation, expand_animation,
};
use crate::animation::merge::{ADDITIONAL_FILES_CHUNK_ID, ADDITIONAL_NAMES_CHUNK_ID};
use crate::material::GEOMETRY_CHUNK_ID;
use crate::model::{SKELETON_CHUNK_ID, SOURCE_SKELETON_CHUNK_ID};

mod resolver;
mod skeleton_only;
use resolver::Resolver;
pub use skeleton_only::{
    ExpandedAdditional, bloat_skeleton, bloat_skeleton_keeping, bloat_skeleton_with,
};

/// The download form of the geometry, `0x0BB8` (3000): the source of
/// [`GEOMETRY_CHUNK_ID`] (block 1 of the expansion).
pub const SOURCE_GEOMETRY_CHUNK_ID: u32 = 0x0000_0BB8;

use super::cloth::{ClothError, expand_cloth};
use super::fvf::{FvfError, VertexLayout, VertexSemantic};
use super::geoset::{GEOSET_COUNT_MAX, MAX_TRANSFORMS_PER_GROUP};
use crate::map::{ChunkId, MapChunkError, MapChunks, write_container};

/// The FFNA container type byte for a model.
///
/// All retail stream-2 and stream-11 containers carry `2`; `>= 9` is rejected.
pub const MODEL_RIFF_TYPE: u8 = 2;

/// Stream 2's chunk ids in the order Eden emits them.
///
/// Every stream-2 container in a retail archive lists its chunks as a
/// **subsequence** of this list, which fixes the order of every pair that
/// appears together (`tests/stream2_order_retail.rs` walks them). Eden's
/// reader tolerates any order, so nothing but this constant keeps the
/// output faithful. `4008` is last on the strength of one container, a
/// skeleton file's `[4006, 4001, 4008]`.
pub const STREAM2_ORDER: [u32; 8] = [4000, 4005, 4006, 4013, 4014, 4009, 4001, 4008];

/// Bytes of `0x0BB8` header, carried into the `0x0FA0` output verbatim.
///
/// `4000[0..0x30] == 3000[0..0x30]` on retail models.
const SOURCE_HEADER_LEN: usize = 0x30;

/// Bytes the output header gains over the input's: zero-filled at the start of
/// the walk, then written field by field by the section blocks.
///
/// `0x30 + 0x24 = 0x54`, which is `crate::material::GeometryHeader`'s length.
const HEADER_GROWTH: usize = 0x24;

/// Everything that can stop a model being expanded.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BloatError {
    /// The input is not a well-formed FFNA container.
    #[error(transparent)]
    Container(#[from] MapChunkError),

    /// The input carries no `0x0BB8` (3000) chunk.
    ///
    /// **Not the same as "the transform failed".** A container with no geometry
    /// source cannot produce a model Eden can read, and the caller needs to
    /// tell that apart from a model whose geometry will not expand, which is
    /// [`BloatError::Geometry`].
    #[error("no 0x0BB8 chunk: this container carries no model geometry to expand")]
    NoGeometry,

    /// The model's geometry chunk is malformed, or asks for something this
    /// transform refuses.
    #[error("the 0x0BB8 geometry chunk could not be expanded")]
    Geometry(#[from] GeometryError),

    /// [`bloat_skeleton`] was handed a container carrying `0x0BB8` (3000).
    ///
    /// That is a model, and [`bloat_model`] is its expansion: this function
    /// has no geometry block, so running it would silently drop the mesh.
    #[error("a 0x0BB8 chunk is present: this is a model, which bloat_model expands")]
    HasGeometry,

    /// [`bloat_skeleton`] was handed a container with no `0x0BB9` (3001).
    #[error("no 0x0BB9 chunk: this container carries no skeleton to expand")]
    NoAnimation,

    /// A skeleton-only file's `0x0BB9` would not expand.
    ///
    /// An error here and a best-effort [`AnimationOutcome::Failed`] in
    /// [`bloat_model_reporting`]: a model still has geometry worth drawing
    /// without its animation, and a skeleton-only file has nothing else.
    #[error("the 0x0BB9 animation chunk of a skeleton-only file could not be expanded")]
    Animation(#[source] AnimationBloatError),
}

/// What happened to a model's animation while its geometry was being built.
///
/// **Animation is best-effort and geometry is not**, which is the whole reason
/// this type exists rather than a third [`BloatError`] variant. A model whose
/// `0x0BB9` will not decode still has geometry worth drawing, and refusing the
/// model outright would lose it. The caller is told which happened instead of
/// having to infer it from a chunk list.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AnimationOutcome {
    /// The container carried no `0x0BB9`, so there is no animation to build.
    /// **Common**: a static prop has no skeleton and wants none.
    #[error("no 0x0BB9 chunk: this model carries no animation")]
    Absent,

    /// A `0x0FA1` chunk was built and is in the output.
    #[error("animation expanded")]
    Expanded,

    /// A `0x0BB9` was present and would not decode. The geometry was still
    /// emitted; the model draws in bind pose and does not animate.
    #[error("the 0x0BB9 animation chunk could not be expanded")]
    Failed(#[source] AnimationBloatError),
}

/// Expands a model's stream-0 container into the stream-2 form Eden reads.
///
/// # Errors
///
/// [`BloatError::Container`] if `src` is not an FFNA container,
/// [`BloatError::NoGeometry`] if it holds no `3000` chunk, and
/// [`BloatError::Geometry`] if the geometry chunk is malformed — including its
/// cloth section, which is expanded rather than refused.
pub fn bloat_model(src: &[u8]) -> Result<Vec<u8>, BloatError> {
    Ok(bloat_model_reporting(src)?.0)
}

/// As [`bloat_model`], and additionally says what became of the animation.
///
/// Use this when the caller needs to distinguish *"this model has no
/// skeleton"* from *"this model has one and Eden could not build it"* — a
/// diagnostic difference [`bloat_model`] deliberately drops, because a caller
/// that only wants bytes should not have to match on an outcome.
///
/// # Errors
///
/// The same three as [`bloat_model`]. **An animation failure is never one of
/// them**: it is reported in the second element and the geometry is still
/// built.
pub fn bloat_model_reporting(src: &[u8]) -> Result<(Vec<u8>, AnimationOutcome), BloatError> {
    bloat_model_with(src, &mut |_| None)
}

/// Serves a `.dat` file's bytes by file id — the download form a container
/// or the file service holds, or the runtime form a local archive head
/// stream holds — for the additional animation files a `0x0BBD` names.
/// `None` is "not available", and that file is skipped.
pub type FetchFile<'a> = dyn FnMut(u32) -> Option<Vec<u8>> + 'a;

/// As [`bloat_model_reporting`], with `fetch` serving the additional
/// animation files the model's `0x0BBD` names (
/// [`crate::animation::merge`]).
///
/// # Errors
///
/// The same three as [`bloat_model`].
pub fn bloat_model_with(
    src: &[u8],
    fetch: &mut FetchFile<'_>,
) -> Result<(Vec<u8>, AnimationOutcome), BloatError> {
    let parsed = MapChunks::parse(src)?;
    let Some(source) = find(&parsed, SOURCE_GEOMETRY_CHUNK_ID) else {
        return Err(BloatError::NoGeometry);
    };

    // No special case for cloth: a model whose cloth block will not expand is
    // stored without its geometry rather than refused, and the other blocks
    // are still built (file 0x2064 has a zero record count).
    let geometry = match expand_geometry(source) {
        Err(GeometryError::Cloth(err)) => {
            tracing::warn!(
                error = %err,
                source_bytes = source.len(),
                "model bloat: cloth decode failed; emitting the model without 0x0FA0, as the client does"
            );
            Vec::new()
        }
        other => other?,
    };
    let framing = framing_blocks(&parsed);

    // `3001 -> 4001`. Best-effort by design -- see `AnimationOutcome`. The
    // writer walks the whole tail, so a tail that will not walk fails the
    // animation (and only the animation).
    let names = find(&parsed, ADDITIONAL_NAMES_CHUNK_ID);
    let (animation, outcome) = match find(&parsed, SOURCE_SKELETON_CHUNK_ID) {
        None => (ExpandedAnimation::default(), AnimationOutcome::Absent),
        Some(bytes) => match expand_animation(bytes, names, &mut Resolver::new(fetch)) {
            Ok(expanded) => (expanded, AnimationOutcome::Expanded),
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    source_bytes = bytes.len(),
                    "model bloat: 0x0BB9 would not expand; emitting geometry without animation"
                );
                (ExpandedAnimation::default(), AnimationOutcome::Failed(err))
            }
        },
    };
    let (animation, additional) = (animation.skeleton, animation.additional_files);

    // `4000` is `STREAM2_ORDER`'s first entry and `framing_blocks` is already
    // in that order, so prepending is the whole of rule 3 for this list. Said
    // here rather than left to the reader to re-derive from the constant.
    let mut chunks: Vec<(ChunkId, &[u8])> = Vec::with_capacity(framing.len().saturating_add(1));
    // Rule 2: an empty expansion -- the sub-five-byte input -- emits no chunk
    // rather than a zero-size one.
    if !geometry.is_empty() {
        chunks.push((ChunkId::from_raw(GEOMETRY_CHUNK_ID), geometry.as_slice()));
    }
    chunks.extend(framing);
    // `4001` is `STREAM2_ORDER`'s LAST entry and `framing_blocks` never emits
    // it, so appending after the framing list is the whole of rule 3 for this
    // chunk -- the same argument as `4000` being prepended. Rule 2 again: an
    // absent or failed animation emits nothing, not an empty chunk.
    if !animation.is_empty() {
        chunks.push((ChunkId::from_raw(SKELETON_CHUNK_ID), animation.as_slice()));
    }
    // `4008` last, and only when a file was accepted.
    if !additional.is_empty() {
        chunks.push((
            ChunkId::from_raw(ADDITIONAL_FILES_CHUNK_ID),
            additional.as_slice(),
        ));
    }

    tracing::debug!(
        chunks = chunks.len(),
        ids = ?chunks.iter().map(|(id, _)| id.raw()).collect::<Vec<_>>(),
        geometry_bytes = geometry.len(),
        animation_bytes = animation.len(),
        animation = %outcome,
        "model bloat: emitting stream 2"
    );
    Ok((write_container(MODEL_RIFF_TYPE, &chunks)?, outcome))
}

/// Every implemented framing block, in [`STREAM2_ORDER`], as `(dest id,
/// payload)`.
///
/// Excludes `4000`, which [`expand_geometry`] builds, `4001`, which
/// [`expand_animation`] builds, and `4008`, the names it accepted — real
/// transforms rather than framing, which [`bloat_model`] splices in at their
/// [`STREAM2_ORDER`] positions.
/// Total: there is no failure
/// mode — a block whose source is absent, too short, or carrying the wrong
/// version word is **skipped**, and the rest of the model still builds.
pub(crate) fn framing_blocks<'a>(src: &'a MapChunks<'a>) -> Vec<(ChunkId, &'a [u8])> {
    let mut out: Vec<(ChunkId, &[u8])> = Vec::with_capacity(STREAM2_ORDER.len());
    for dest in STREAM2_ORDER {
        // `4000 | 4001 | 4008` shares a body with `_`, and clippy is right that
        // it is redundant *today*. Keeping it is the point: it says those are
        // built elsewhere, where `_` says "not a block at all".
        #[allow(
            clippy::match_same_arms,
            reason = "the two real transforms are declared absent here, not unrecognised"
        )]
        let payload = match dest {
            // Built by `expand_geometry` and `bloat_animation` respectively.
            4000 | 4001 | 4008 => None,
            // Version-stripping copies: drop a leading `u32` that must be 1.
            // `dest == src[4..]` byte for byte on 32,987/32,987 for
            // 3003, 5,580/5,580 for 3004 and 8,038/8,038 for 3008.
            4005 => find(src, 3003).and_then(|b| strip_version(b, 1)),
            4006 => find(src, 3004).and_then(|b| strip_version(b, 1)),
            4013 => find(src, 3008).and_then(|b| strip_version(b, 1)),
            // **`3009` occurs ZERO times archive-wide**, so this row
            // has no sample behind it. Said out
            // loud rather than quietly grouped with its validated neighbours.
            4014 => find(src, 3009).and_then(|b| strip_version(b, 1)),
            // A gated copy: carried whole, but only after the version check --
            // a silent copy of a bad chunk is worse than a refusal.
            4009 => find(src, 3006).filter(|b| version_is(b, 1)),
            _ => None,
        };
        // Rule 2: never emit a zero-size chunk.
        if let Some(bytes) = payload.filter(|b| !b.is_empty()) {
            out.push((ChunkId::from_raw(dest), bytes));
        }
    }
    out
}

/// The first chunk with this raw id, or `None`.
///
/// First rather than last: a well-formed container never holds two records with
/// one id, so a duplicate is already anomalous and taking the first does not
/// depend on which one the anomaly put last.
fn find<'a>(src: &'a MapChunks<'a>, raw: u32) -> Option<&'a [u8]> {
    src.iter().find(|c| c.id.raw() == raw).map(|c| c.bytes)
}

/// The leading little-endian `u32`, if the payload has one.
fn version(bytes: &[u8]) -> Option<u32> {
    let head: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
    Some(u32::from_le_bytes(head))
}

/// Whether the payload's version word is `want`.
fn version_is(bytes: &[u8], want: u32) -> bool {
    version(bytes) == Some(want)
}

/// Drops the leading version word, if it is `want`.
///
/// `None` is not a panic: the block is skipped and the rest of the model still
/// builds.
fn strip_version(bytes: &[u8], want: u32) -> Option<&[u8]> {
    if version(bytes) == Some(want) {
        bytes.get(4..)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// 3000 -> 4000
// ---------------------------------------------------------------------------

/// Why a `0x0BB8` geometry chunk could not be expanded.
///
/// Every variant below is a **hard reject**. Eden checks structure and also the
/// table-summing invariants that reading the output relies on.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GeometryError {
    /// A read ran off the end of the chunk. Carries the offset.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// A range-checked header field is out of range.
    ///
    /// `shader_count != 0xFF`, `texture_group_count != 0xFF`,
    /// `material_base_count < 0x80`, `weight_set_count < 8`, `texture_count <
    /// 0x100`, `material_count < 0x100`. Eden checks all six while parsing
    /// the header.
    #[error("header field {field} is {value}, which the client rejects")]
    HeaderField {
        /// Which field.
        field: &'static str,
        /// What it held.
        value: u32,
    },

    /// A section's count exceeds the maximum.
    #[error("section {section}: count {value} exceeds the maximum {max}")]
    CountTooLarge {
        /// Which section, by its `class_flags` gate.
        section: &'static str,
        /// What the chunk asked for.
        value: u32,
        /// The limit.
        max: u32,
    },

    /// A section count that must be non-zero is zero.
    #[error("section {section}: {field} is zero, which the client rejects")]
    ZeroCount {
        /// Which section, by its `class_flags` gate.
        section: &'static str,
        /// Which count.
        field: &'static str,
    },

    /// One of the header's ANSI texture names has no NUL before the chunk end.
    #[error("texture name {index} is not NUL-terminated inside the chunk")]
    UnterminatedString {
        /// Which of `texture_count` names.
        index: u32,
    },

    /// The section walk did not land exactly on the chunk's last byte.
    ///
    /// **The single highest-value check this format offers.** The format has no
    /// offsets, so one wrong size term mislocates everything after it and *only*
    /// this notices.
    #[error("the section walk consumed {consumed} of {len} bytes; it must land exactly on the end")]
    TrailingBytes {
        /// Where the walk stopped.
        consumed: usize,
        /// How long the chunk is.
        len: usize,
    },

    /// A geoset could not be decompressed.
    #[error("geoset {index}: {source}")]
    Geoset {
        /// Its position in the geoset array.
        index: u32,
        /// What went wrong.
        #[source]
        source: GeosetError,
    },

    /// The cloth section (`class_flags & 0x20`) would not expand.
    ///
    /// **A malformed block, not a missing feature.** Every retail cloth model
    /// expands; this variant is what a *wrong* one produces.
    #[error("the cloth section (class_flags & 0x20) could not be expanded: {0}")]
    Cloth(#[from] ClothError),

    /// A length computation overflowed `usize`.
    ///
    /// Unreachable on a 64-bit target — every product is at most `u32 × u32` —
    /// and present so the arithmetic is checked rather than argued about.
    #[error("a size computation overflowed")]
    SizeOverflow,
}

/// Why one geoset could not be decompressed.
///
/// Split from [`GeometryError`] so a geoset failure carries its array index
/// once, at the boundary, rather than in every variant.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GeosetError {
    /// A read ran off the end of the chunk.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// A count that must be non-zero is zero.
    ///
    /// `group_count` and `transform_id_count` are **Eden's** additions:
    /// `Geoset::read` refuses the output if they are zero, so a `0x0BB8` chunk
    /// could otherwise be crafted whose `0x0FA0` form Eden's own reader rejects
    /// with a worse message.
    ///
    /// **`seam_count` is NOT in this list**: many retail geosets have
    /// `seam_count == 0`, and `super::geoset`'s own zero-check list omits it
    /// too. Requiring it would refuse most of the archive.
    #[error("{field} is zero")]
    ZeroCount {
        /// Which count.
        field: &'static str,
    },

    /// The computed `dat_fvf` does not describe a usable vertex.
    ///
    /// Structurally unreachable: the FVF select always sets bit `0`
    /// (`POSITION`), never sets bit `3` (`DIFFUSE`), and the stride of any
    /// value it can produce is non-zero. Kept as a guard.
    #[error("the computed dat_fvf {dat_fvf:#x} is not a usable vertex format: {source}")]
    Fvf {
        /// What was computed.
        dat_fvf: u32,
        /// Which invariant it broke.
        #[source]
        source: FvfError,
    },

    /// A UV run-length table does not account for exactly the UVs present.
    ///
    /// **Eden's check.** A table summing short would read past the end of the
    /// integer-base array.
    #[error("the {axis} run table sums to {sum}, but there are {expected} UVs")]
    UvRunSum {
        /// `"U"` or `"V"`.
        axis: &'static str,
        /// What the run lengths add up to.
        sum: u64,
        /// `uv_set_count * vertex_count`.
        expected: u64,
    },

    /// The per-group vertex counts do not sum to `vertex_count`.
    ///
    /// **Eden's check.** A short table leaves the tail of the vertices with no
    /// group; a long one runs off the array.
    #[error("the per-group vertex counts sum to {sum}, but there are {expected} vertices")]
    GroupVertexSum {
        /// What the table adds up to.
        sum: u64,
        /// `vertex_count`.
        expected: u64,
    },

    /// A group names more or fewer than `1..=4` transforms.
    ///
    /// **Eden's check.**
    #[error("group {group} names {count} transforms, which is outside 1..={max}")]
    TransformCount {
        /// Which group.
        group: u32,
        /// What it asked for.
        count: u32,
        /// [`MAX_TRANSFORMS_PER_GROUP`].
        max: u32,
    },

    /// The per-group transform counts do not sum to `transform_id_count`.
    ///
    /// **Eden's check.** Eden's own reader does check it, so this is the same
    /// rejection with a better message, at the point the bad bytes are read.
    #[error("the per-group transform counts sum to {sum}, but there are {expected} transform ids")]
    TransformIdSum {
        /// What the table adds up to.
        sum: u64,
        /// `transform_id_count`.
        expected: u64,
    },

    /// An index names a vertex the geoset does not have.
    ///
    /// **Eden's check.**
    #[error("index {at} is {value}, but the geoset has {vertex_count} vertices")]
    IndexOutOfRange {
        /// Position in the index list.
        at: u32,
        /// The index read.
        value: u16,
        /// How many vertices there are.
        vertex_count: u32,
    },

    /// The vertex layout asks for an attribute this writer cannot produce.
    ///
    /// Structurally unreachable — the FVF select can only set `POSITION`,
    /// `GROUP`, `NORMAL`, `TANGENT`, `BITANGENT` and the texcoord bits — and
    /// present so that a future change to `dat_fvf` fails loudly here instead
    /// of silently zero-filling a field nobody notices is zero.
    #[error("the vertex layout asks for {semantic:?}, which this writer cannot produce")]
    UnsupportedAttribute {
        /// The attribute in question.
        semantic: VertexSemantic,
    },

    /// A length computation overflowed `usize`.
    #[error("a size computation overflowed")]
    SizeOverflow,
}

/// A `0x0FA0` geometry chunk, with the one offset its consumer cannot derive.
///
/// **`geoset_array_offset` is why this type exists rather than a bare
/// `Vec<u8>`.** [`super`]'s module docs record that locating the geoset array
/// inside a `0x0FA0` chunk needs two sections Eden does not parse
/// (`section_flags` bits `0x20` and `0x80`), so `Geosets::new` takes the array
/// bytes from its caller rather than finding them. A chunk this module *wrote*
/// has no such problem: the writer knows where it put the array. So for a
/// network-built model the array is located, exactly, without parsing anything.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BloatedGeometry {
    /// The chunk payload — what belongs in a `4000` record.
    pub bytes: Vec<u8>,
    /// Byte offset of the first geoset record within [`Self::bytes`].
    ///
    /// **Zero when the model has no geoset section at all** (`class_flags &
    /// 0x08` clear), in which case [`Self::geoset_count`] is zero too — not
    /// `bytes.len()`: `0` makes a differential comparison of *"everything
    /// after the array"* cover the whole chunk rather than an empty slice
    /// (43 cloth models have no geoset section).
    pub geoset_array_offset: usize,
    /// How many geoset records were written, the chunk header's `+0x44`.
    pub geoset_count: u32,
    /// Where the cloth block landed in [`Self::bytes`], and how long it came
    /// out — `None` when the model has no cloth section.
    ///
    /// **Only a differential test needs this**, and it needs it because Eden
    /// emits the no-reduction cloth form: the block's *length* differs from
    /// retail's whenever retail decimated, which shifts every byte after it.
    /// Given this, a comparison can locate retail's own geoset array (everything
    /// before the cloth block is a verbatim copy, and the block's first word is
    /// its back-patched length) and go on comparing the geometry instead of
    /// stopping at the first shifted byte.
    pub cloth_block: Option<(usize, usize)>,
    /// How many normals, tangents or binormals failed the magnitude limit
    /// (squared length within `0.14` of one) and were clamped.
    ///
    /// Non-zero means the source bytes are not something the game would load,
    /// which is worth knowing and is not worth refusing a model over.
    pub normals_clamped: u32,
}

/// Expands a `0x0BB8` geometry chunk into the `0x0FA0` form Eden's model
/// reader consumes.
///
/// The cloth section and the LOD calculation are in [`super::cloth`] and
/// [`super::reduce`].
///
/// Returns an **empty** vector for an input under five bytes.
///
/// # Errors
///
/// [`GeometryError`], one variant per rejected condition. See that type.
pub fn expand_geometry(chunk: &[u8]) -> Result<Vec<u8>, GeometryError> {
    Ok(expand_geometry_located(chunk)?.bytes)
}

/// [`expand_geometry`], keeping the geoset array's offset and the clamp count.
///
/// # Errors
///
/// [`GeometryError`], one variant per rejected condition.
pub fn expand_geometry_located(chunk: &[u8]) -> Result<BloatedGeometry, GeometryError> {
    // Five bytes is the FFNA container header's own length, and a chunk shorter
    // than that is treated as "nothing to do", not as an error.
    if chunk.len() < 5 {
        return Ok(BloatedGeometry {
            bytes: Vec::new(),
            geoset_array_offset: 0,
            cloth_block: None,
            geoset_count: 0,
            normals_clamped: 0,
        });
    }
    let mut walk = Walk::start(chunk)?;
    walk.sections()?;
    walk.finish()
}

/// The `0x30`-byte `0x0BB8` header, decoded.
///
/// Only the fields the walk reads are named. `+0x00` (version), `+0x04`,
/// `+0x0C`, `+0x10`, `+0x14` and `+0x24` are carried across in the verbatim
/// copy and never read by this transform — `+0x24` feeds chunk `0x0FAC`, which
/// lives in the stream-11 riff this module does not build.
#[derive(Clone, Copy, Debug)]
struct SourceHeader {
    /// `+0x08`. Gates eleven of the twelve section blocks; bit `0x01` is not a
    /// gate at all and is passed to every geoset's FVF select.
    class_flags: u32,
    /// `+0x18`, `× 8` bytes in section 3.
    shader_count: u8,
    /// `+0x19`, `× 9` bytes in section 4.
    texture_group_count: u8,
    /// `+0x1A`, `× 8` bytes plus that many ANSI strings in section 4.
    texture_count: u16,
    /// `+0x1C`, `× 9` bytes in section 3, plus `× 1` more when
    /// [`Self::weight_set_count`] is non-zero.
    material_base_count: u8,
    /// `+0x1D`, `× 3` bytes in section 4, or `× 4` when
    /// [`Self::weight_set_count`] is non-zero.
    bone_index_count: u8,
    /// `+0x1E`, `× 8` bytes in section 4.
    material_count: u16,
    /// `+0x20`. Read only as `!= 0`, to widen two strides.
    weight_set_count: u32,
    /// `+0x28`, `+0x2C`: the maximum collapse error of the two reduced
    /// index lists ([`super::reduce::calculate_lod`]); `0` builds none.
    lod_scales: [f32; 2],
}

impl SourceHeader {
    /// Decodes and range-checks the header, leaving `cur` past it.
    fn read(cur: &mut Cursor<'_>) -> Result<Self, GeometryError> {
        cur.skip(0x08)?; // version, reserved
        let class_flags = cur.u32_le()?;
        cur.skip(0x0C)?; // +0x0C, +0x10, +0x14: never read by this transform
        let header = Self {
            class_flags,
            shader_count: cur.u8()?,
            texture_group_count: cur.u8()?,
            texture_count: cur.u16_le()?,
            material_base_count: cur.u8()?,
            bone_index_count: cur.u8()?,
            material_count: cur.u16_le()?,
            weight_set_count: cur.u32_le()?,
            lod_scales: [0.0; 2],
        };
        cur.skip(0x04)?; // +0x24 output flags
        let header = Self {
            lod_scales: [cur.f32_le()?, cur.f32_le()?],
            ..header
        };
        header.check()
    }

    /// The six unconditional header bounds.
    fn check(self) -> Result<Self, GeometryError> {
        let bad = |field, value| Err(GeometryError::HeaderField { field, value });
        if self.shader_count == 0xFF {
            return bad("shader_count", u32::from(self.shader_count));
        }
        if self.texture_group_count == 0xFF {
            return bad("texture_group_count", u32::from(self.texture_group_count));
        }
        if self.material_base_count >= 0x80 {
            return bad("material_base_count", u32::from(self.material_base_count));
        }
        if self.weight_set_count >= 8 {
            return bad("weight_set_count", self.weight_set_count);
        }
        if self.texture_count >= 0x100 {
            return bad("texture_count", u32::from(self.texture_count));
        }
        if self.material_count >= 0x100 {
            return bad("material_count", u32::from(self.material_count));
        }
        Ok(self)
    }

    /// `1` when [`Self::weight_set_count`] widens a stride, `0` otherwise.
    fn wide(self) -> u32 {
        u32::from(self.weight_set_count != 0)
    }
}

/// The state of one `3000 → 4000` expansion.
struct Walk<'a> {
    /// The whole source chunk, for the span copies.
    chunk: &'a [u8],
    /// Read head into [`Self::chunk`].
    cur: Cursor<'a>,
    /// The decoded source header.
    hdr: SourceHeader,
    /// The output being assembled.
    out: Vec<u8>,
    /// Where the geoset array starts in [`Self::out`].
    geoset_array_offset: usize,
    /// Where the cloth block landed in [`Self::out`], and its output length.
    cloth_block: Option<(usize, usize)>,
    /// How many geoset records were written.
    geoset_count: u32,
    /// How many decoded normals failed the magnitude limit.
    normals_clamped: u32,
}

impl<'a> Walk<'a> {
    /// Reads the header and emits the `0x54`-byte output prologue.
    fn start(chunk: &'a [u8]) -> Result<Self, GeometryError> {
        let mut cur = Cursor::new(chunk);
        let hdr = SourceHeader::read(&mut cur)?;
        let source_header = chunk
            .get(..SOURCE_HEADER_LEN)
            .ok_or(GeometryError::SizeOverflow)?;
        let mut out = Vec::with_capacity(chunk.len().saturating_mul(2));
        out.extend_from_slice(source_header);
        out.resize(SOURCE_HEADER_LEN.saturating_add(HEADER_GROWTH), 0);
        Ok(Self {
            chunk,
            cur,
            hdr,
            out,
            geoset_array_offset: 0,
            cloth_block: None,
            geoset_count: 0,
            normals_clamped: 0,
        })
    }

    /// The twelve section blocks, **in file order**.
    ///
    /// The order is load-bearing and is not the `class_flags` bit order: a
    /// walk that ran them by increasing bit would consume the same bytes in
    /// the wrong places and still land plausibly.
    fn sections(&mut self) -> Result<(), GeometryError> {
        let cf = self.hdr.class_flags;
        if cf & 0x02 != 0 {
            self.section_02()?;
        }
        if cf & 0x40 != 0 {
            self.section_40()?;
        }
        if self.hdr.shader_count != 0 {
            self.section_shaders()?;
        }
        if self.hdr.texture_group_count != 0 {
            self.section_binary_materials()?;
        }
        if cf & 0x20 != 0 {
            self.section_cloth()?;
        }
        if cf & 0x80 != 0 {
            self.section_80()?;
        }
        if cf & 0x08 != 0 {
            self.section_geosets()?;
        }
        if cf & 0x10 != 0 {
            self.section_collision(2, 0x4C, "collision geosets v1 (0x10)")?;
        }
        if cf & 0x400 != 0 {
            self.section_collision(3, 0x4E, "collision geosets v2 (0x400)")?;
        }
        if cf & 0x200 != 0 {
            self.section_200()?;
        }
        if cf & 0x100 != 0 {
            self.section_100()?;
        }
        if cf & 0x04 != 0 {
            self.section_04()?;
        }
        Ok(())
    }

    /// Checks the walk landed exactly on the chunk end and yields the output.
    fn finish(self) -> Result<BloatedGeometry, GeometryError> {
        if !self.cur.is_empty() {
            return Err(GeometryError::TrailingBytes {
                consumed: self.cur.position(),
                len: self.chunk.len(),
            });
        }
        if self.normals_clamped != 0 {
            tracing::debug!(
                clamped = self.normals_clamped,
                "geometry bloat: normals outside the client's magnitude limit were clamped"
            );
        }
        Ok(BloatedGeometry {
            bytes: self.out,
            geoset_array_offset: self.geoset_array_offset,
            cloth_block: self.cloth_block,
            geoset_count: self.geoset_count,
            normals_clamped: self.normals_clamped,
        })
    }

    // -- primitives ---------------------------------------------------------

    /// Copies the next `count × stride` bytes to the output verbatim.
    fn copy_records(&mut self, count: u32, stride: usize) -> Result<(), GeometryError> {
        let count = usize::try_from(count).map_err(|_| GeometryError::SizeOverflow)?;
        let count = self.cur.bounded_count(count, stride.max(1))?;
        let bytes = count
            .checked_mul(stride)
            .ok_or(GeometryError::SizeOverflow)?;
        let span = self.cur.take(bytes)?;
        self.out.extend_from_slice(span);
        Ok(())
    }

    /// Copies `chunk[from .. cursor]` to the output verbatim.
    ///
    /// For the sections whose length is only known once their own records have
    /// been walked.
    fn copy_span_from(&mut self, from: usize) -> Result<(), GeometryError> {
        let span = self
            .chunk
            .get(from..self.cur.position())
            .ok_or(GeometryError::SizeOverflow)?;
        self.out.extend_from_slice(span);
        Ok(())
    }

    // -- the twelve sections ------------------------------------------------

    /// `class_flags & 0x02`: `u32 k <= 4`, then `k × 0x1C` bytes. Writes
    /// `u8 @ +0x30`.
    ///
    /// Named by its gate: what the records *mean* is not known.
    /// [`crate::map::container`] reads the same numbers: "`hdr[0x30] × 0x1C`".
    fn section_02(&mut self) -> Result<(), GeometryError> {
        let k = self.cur.u32_le()?;
        if k > 4 {
            return Err(GeometryError::CountTooLarge {
                section: "class_flags 0x02",
                value: k,
                max: 4,
            });
        }
        self.copy_records(k, 0x1C)?;
        put_u8(&mut self.out, 0x30, low_u8(k));
        Ok(())
    }

    /// `class_flags & 0x40`: `u32 n`, then `n ×` { a `0x18`-byte record `r`,
    /// then `r[2]*7 + (r[3]+r[4]+r[5])*8` bytes }. Writes `u16 @ +0x50`.
    /// **The rarest gated section in the format.**
    ///
    /// [`crate::material`] reads this as the variable-length table the header's
    /// `+0x50` counts.
    fn section_40(&mut self) -> Result<(), GeometryError> {
        let count = self.cur.u32_le()?;
        let start = self.cur.position();
        for _ in 0..count {
            // The record's first two words are not read; the last four are
            // the size rule. Destructured rather than indexed so the shape
            // lives in the pattern instead of in four `get`s that can drift.
            let [_, _, w2, w3, w4, w5] = read_u32_array::<6>(&mut self.cur)?;
            let payload = u64::from(w2)
                .checked_mul(7)
                .and_then(|n| {
                    let sum = u64::from(w3)
                        .checked_add(u64::from(w4))?
                        .checked_add(u64::from(w5))?;
                    n.checked_add(sum.checked_mul(8)?)
                })
                .and_then(|n| usize::try_from(n).ok())
                .ok_or(GeometryError::SizeOverflow)?;
            self.cur.skip(payload)?;
        }
        self.copy_span_from(start)?;
        put_u16(&mut self.out, 0x50, low_u16(count));
        Ok(())
    }

    /// `shader_count != 0`: `shader_count*8 + material_base_count*9`, plus
    /// `material_base_count` more when `weight_set_count != 0`. Verbatim.
    fn section_shaders(&mut self) -> Result<(), GeometryError> {
        let base = u32::from(self.hdr.material_base_count);
        let bytes = u64::from(self.hdr.shader_count)
            .checked_mul(8)
            .and_then(|n| n.checked_add(u64::from(base).checked_mul(9)?))
            .and_then(|n| n.checked_add(u64::from(base).checked_mul(u64::from(self.hdr.wide()))?))
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(GeometryError::SizeOverflow)?;
        let span = self.cur.take(bytes)?;
        self.out.extend_from_slice(span);
        Ok(())
    }

    /// **The binary-material section**, gated on
    /// `texture_group_count != 0`: its whole span, verbatim.
    ///
    /// `texture_group_count*9`, then `(weight_set_count ? 4 : 3) *
    /// bone_index_count`, then `texture_count*8`, then **`texture_count`
    /// NUL-terminated ANSI strings**, then `material_count*8`.
    ///
    /// Gated on a header **byte**, not on a `class_flags` bit — so this is not
    /// one of the eleven flag-gated blocks, however much its position in the
    /// walk makes it look like one.
    fn section_binary_materials(&mut self) -> Result<(), GeometryError> {
        let start = self.cur.position();
        let fixed = u64::from(self.hdr.texture_group_count)
            .checked_mul(9)
            .and_then(|n| {
                let per_bone = self.hdr.wide().checked_add(3)?;
                n.checked_add(
                    u64::from(per_bone).checked_mul(u64::from(self.hdr.bone_index_count))?,
                )
            })
            .and_then(|n| n.checked_add(u64::from(self.hdr.texture_count).checked_mul(8)?))
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(GeometryError::SizeOverflow)?;
        self.cur.skip(fixed)?;
        for index in 0..u32::from(self.hdr.texture_count) {
            self.skip_ansi_string(index)?;
        }
        let trailing = u64::from(self.hdr.material_count)
            .checked_mul(8)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(GeometryError::SizeOverflow)?;
        self.cur.skip(trailing)?;
        self.copy_span_from(start)
    }

    /// Advances past one NUL-terminated ANSI string, or fails.
    ///
    /// Byte at a time through the cursor rather than a memchr over a raw
    /// slice: the terminator must be found **inside the chunk**, and the
    /// cursor is what makes running past the end impossible rather than
    /// merely checked for afterwards.
    fn skip_ansi_string(&mut self, index: u32) -> Result<(), GeometryError> {
        loop {
            match self.cur.u8() {
                Ok(0) => return Ok(()),
                Ok(_) => {}
                Err(_) => return Err(GeometryError::UnterminatedString { index }),
            }
        }
    }

    /// **The cloth section** (`class_flags & 0x20`): the 8-byte prologue with
    /// its first word back-patched, then the expanded records. Stamps nothing
    /// into the header; the expansion carries its own length.
    ///
    /// **The whole remaining chunk is handed over, and only what the block
    /// consumes is advanced past.** Each record is sized from its own fields,
    /// so the block's declared `byteSize` is the only thing tying it to the
    /// chunk. [`expand_cloth`] requires the record walk to land exactly on it,
    /// which is Eden's bound, and returns what the cursor should advance by.
    fn section_cloth(&mut self) -> Result<(), GeometryError> {
        // Peeked rather than taken: the block's length is not known until it
        // has been walked, and `Cursor` does not rewind.
        //
        // **`at` takes an ABSOLUTE offset**, like `window`, so the cursor's own
        // position is what it must be given. Passing `0` here reads from the
        // start of the chunk and finds the header where the prologue should be
        // — which yields `count == 0` on every cloth model in the archive.
        let remaining = self.cur.remaining();
        let mut view = self.cur.at(self.cur.position())?;
        let span = view.take(remaining)?;
        let at = self.out.len();
        let consumed = expand_cloth(span, &mut self.out)?;
        self.cloth_block = Some((at, self.out.len().saturating_sub(at)));
        self.cur.skip(consumed)?;
        Ok(())
    }

    /// **The lightning section** (`class_flags & 0x80`): `u32 a, b, c`, all
    /// non-zero, then `a*0x30 + b*0x18 + c*0x10` bytes. Writes `u16 @ +0x52`.
    fn section_80(&mut self) -> Result<(), GeometryError> {
        let [a, b, c] = read_u32_array::<3>(&mut self.cur)?;
        for (value, field) in [(a, "a"), (b, "b"), (c, "c")] {
            if value == 0 {
                return Err(GeometryError::ZeroCount {
                    section: "lightning (0x80)",
                    field,
                });
            }
        }
        let bytes = u64::from(a)
            .checked_mul(2)
            .and_then(|two_a| two_a.checked_add(u64::from(b)))
            .and_then(|n| n.checked_mul(0x18))
            .and_then(|n| n.checked_add(u64::from(c).checked_mul(0x10)?))
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(GeometryError::SizeOverflow)?;
        let span = self.cur.take(bytes)?;
        self.out.extend_from_slice(span);
        put_u16(&mut self.out, 0x52, low_u16(a));
        Ok(())
    }

    /// **The geosets** (`class_flags & 0x08`): `u32 g <= 0xFE`, then `g` geoset
    /// decodes. Writes `u32 @ +0x44`.
    fn section_geosets(&mut self) -> Result<(), GeometryError> {
        let count = self.cur.u32_le()?;
        if count > GEOSET_COUNT_MAX {
            return Err(GeometryError::CountTooLarge {
                section: "geosets (0x08)",
                value: count,
                max: GEOSET_COUNT_MAX,
            });
        }
        self.geoset_array_offset = self.out.len();
        self.geoset_count = count;
        let class_flag_1 = self.hdr.class_flags & 0x01 != 0;
        let scales = self.hdr.lod_scales;
        for index in 0..count {
            let clamped = decompress_geoset(&mut self.cur, &mut self.out, class_flag_1, scales)
                .map_err(|source| GeometryError::Geoset { index, source })?;
            self.normals_clamped = self.normals_clamped.saturating_add(clamped);
        }
        put_u32(&mut self.out, 0x44, count);
        Ok(())
    }

    /// **The V1 collision geosets** (`class_flags & 0x10`, `words = 2`)
    /// and **the V2 collision geosets** (`& 0x400`,
    /// `words = 3`): `u32 n`, then `n ×` { `words` `u32`s, of
    /// which the last two are `a` and `b` and both must be non-zero, then
    /// **`a*2 + b*0xC`** bytes }. Verbatim.
    ///
    /// One body for two leaves because they **are** one record shape, the
    /// `V2` form carrying an extra leading `u32` — a version bump.
    ///
    /// The stride is `a*2 + b*0xC`, that is `(a + 6b) * 2` and not
    /// `(a + 6b) * 8`.
    ///
    /// **`V2` is untested**: no retail model sets `0x400`.
    fn section_collision(
        &mut self,
        words: usize,
        field_offset: usize,
        section: &'static str,
    ) -> Result<(), GeometryError> {
        let count = self.cur.u32_le()?;
        let start = self.cur.position();
        for _ in 0..count {
            let mut a = 0u32;
            let mut b = 0u32;
            for i in 0..words {
                let word = self.cur.u32_le()?;
                // The pair is always the LAST two words, so `0x400`'s extra
                // leading word is skipped by construction rather than by an
                // index that has to be kept in step with `words`.
                if i.saturating_add(2) == words {
                    a = word;
                } else if i.saturating_add(1) == words {
                    b = word;
                }
            }
            for (value, field) in [(a, "a"), (b, "b")] {
                if value == 0 {
                    return Err(GeometryError::ZeroCount { section, field });
                }
            }
            // `a*2 + b*0xC` -- NOT `(a + 6b)*8`, which asks for four times the
            // chunk.
            let bytes = u64::from(a)
                .checked_mul(2)
                .and_then(|n| n.checked_add(u64::from(b).checked_mul(0xC)?))
                .and_then(|n| usize::try_from(n).ok())
                .ok_or(GeometryError::SizeOverflow)?;
            self.cur.skip(bytes)?;
        }
        self.copy_span_from(start)?;
        put_u16(&mut self.out, field_offset, low_u16(count));
        Ok(())
    }

    /// **The streaks**: `u32 a, b` with `1 <= a <= 0x20` and `1 <= b <= 0xFF`,
    /// then `a*0x10 + b*0x54` bytes. Writes `u8 @ +0x31` and `u8 @ +0x32`.
    ///
    /// **Untested**: no retail model sets this bit.
    ///
    /// **Not vis objects**; that is `Walk::section_100`.
    fn section_200(&mut self) -> Result<(), GeometryError> {
        let [a, b] = read_u32_array::<2>(&mut self.cur)?;
        for (value, field, max) in [(a, "a", 0x20), (b, "b", 0xFF)] {
            if value == 0 {
                return Err(GeometryError::ZeroCount {
                    section: "streaks (0x200)",
                    field,
                });
            }
            if value > max {
                return Err(GeometryError::CountTooLarge {
                    section: "streaks (0x200)",
                    value,
                    max,
                });
            }
        }
        let bytes = u64::from(a)
            .checked_mul(0x10)
            .and_then(|n| n.checked_add(u64::from(b).checked_mul(0x54)?))
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(GeometryError::SizeOverflow)?;
        let span = self.cur.take(bytes)?;
        self.out.extend_from_slice(span);
        put_u8(&mut self.out, 0x31, low_u8(a));
        put_u8(&mut self.out, 0x32, low_u8(b));
        Ok(())
    }

    /// **The visibility objects**: `u32 n`, then `n ×` { `u32 m`, then `m*8`
    /// bytes }. Verbatim. Writes `u32 @ +0x48`.
    ///
    /// **Not particle clouds**; that is `Walk::section_04`.
    fn section_100(&mut self) -> Result<(), GeometryError> {
        let count = self.cur.u32_le()?;
        let start = self.cur.position();
        for _ in 0..count {
            let m = self.cur.u32_le()?;
            let bytes = u64::from(m)
                .checked_mul(8)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or(GeometryError::SizeOverflow)?;
            self.cur.skip(bytes)?;
        }
        self.copy_span_from(start)?;
        put_u32(&mut self.out, 0x48, count);
        Ok(())
    }

    /// **The particle clouds**: `u32 size, a, b, c` with `a` and `b` non-zero,
    /// then `size` bytes. **Only the `size` bytes are copied**; the four words
    /// go to `u32 @ +0x34 .. +0x40`.
    ///
    /// **Not a bounding box.**
    fn section_04(&mut self) -> Result<(), GeometryError> {
        let [size, a, b, c] = read_u32_array::<4>(&mut self.cur)?;
        for (value, field) in [(a, "a"), (b, "b")] {
            if value == 0 {
                return Err(GeometryError::ZeroCount {
                    section: "particle clouds (0x04)",
                    field,
                });
            }
        }
        self.copy_records(size, 1)?;
        for (at, word) in [(0x34, size), (0x38, a), (0x3C, b), (0x40, c)] {
            put_u32(&mut self.out, at, word);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// The geoset decode
// ---------------------------------------------------------------------------

/// One geoset's `0x20`-byte input header.
#[derive(Clone, Copy, Debug)]
struct GeosetHeader {
    /// `+0x00`. Bits `0x02` and `0x04` zero the two LOD scales, `0x08` adds
    /// tangents, `0x10` binormals, and `0x20` becomes the output record's
    /// `exporter_flag`.
    flags: u32,
    /// `+0x04`, truncated to `u16` for the output record.
    material: u32,
    /// `+0x08`. Non-zero.
    index_count: u32,
    /// `+0x0C`. Non-zero.
    vertex_count: u32,
    /// `+0x10`.
    uv_set_count: u32,
    /// `+0x14`. Non-zero (Eden's check).
    group_count: u32,
    /// `+0x18`. Non-zero (Eden's check).
    transform_id_count: u32,
    /// `+0x1C`. **May be zero**, as in many retail geosets.
    seam_count: u32,
}

/// The borrowed source arrays of one geoset, in file order.
struct GeosetInput<'a> {
    /// `index_count × u16`.
    indices: &'a [u8],
    /// `vertex_count × 12`, plain floats, **not quantised**.
    positions: &'a [u8],
    /// `vertex_count × 4`, packed.
    normals: &'a [u8],
    /// `vertex_count × 4`, packed, iff `flags & 0x08`.
    tangents: Option<&'a [u8]>,
    /// `vertex_count × 4`, packed, iff `flags & 0x10`.
    binormals: Option<&'a [u8]>,
    /// `A × u16` U run lengths.
    run_u: &'a [u8],
    /// `B × u16` V run lengths.
    run_v: &'a [u8],
    /// `A × i16` U integer bases.
    base_u: &'a [u8],
    /// `B × i16` V integer bases.
    base_v: &'a [u8],
    /// `uv_set_count * vertex_count × 4`, a `(u16, u16)` fraction pair each.
    uvs: &'a [u8],
    /// `group_count × u16`, vertices per group.
    group_vertex_counts: &'a [u8],
    /// `group_count × u8`, transforms per group.
    group_transform_counts: &'a [u8],
    /// `transform_id_count × u8`. **`u8` on disk — the `0x0BB8` form cannot
    /// name a bone above 255.**
    transform_ids: &'a [u8],
    /// `seam_count × 12`, opaque.
    seams: &'a [u8],
}

/// Decompresses one geoset, appending its `0x0FA0` form to `out`.
///
/// Returns how many decoded normals failed the magnitude limit.
fn decompress_geoset(
    cur: &mut Cursor<'_>,
    out: &mut Vec<u8>,
    class_flag_1: bool,
    lod_scales: [f32; 2],
) -> Result<u32, GeosetError> {
    let hdr = read_geoset_header(cur)?;
    let input = read_geoset_input(cur, &hdr)?;
    validate_geoset(&hdr, &input)?;

    let dat_fvf = select_dat_fvf(&hdr, class_flag_1);
    let layout = VertexLayout::from_dat_fvf(dat_fvf)
        .map_err(|source| GeosetError::Fvf { dat_fvf, source })?;

    let record = out.len();
    write_geoset_record(out, &hdr, dat_fvf);
    let mut vertices = Vec::new();
    let clamped = write_vertices(&mut vertices, &hdr, &input, &layout)?;
    out.extend_from_slice(input.indices);
    if let Some(lods) = geoset_lods(&hdr, &input, &layout, &vertices, lod_scales) {
        put_u32(out, record.saturating_add(0x08), lods.n1);
        put_u32(out, record.saturating_add(0x0C), lods.n2);
        if lods.n1 != hdr.index_count {
            lods.lod1
                .iter()
                .for_each(|i| out.extend_from_slice(&i.to_le_bytes()));
        }
        if lods.n2 != lods.n1 {
            lods.lod2
                .iter()
                .for_each(|i| out.extend_from_slice(&i.to_le_bytes()));
        }
    }
    out.extend_from_slice(&vertices);
    // The two group tables, widened from `u8` to `u32`.
    for byte in input
        .group_transform_counts
        .iter()
        .chain(input.transform_ids)
    {
        out.extend_from_slice(&u32::from(*byte).to_le_bytes());
    }
    out.extend_from_slice(input.seams);
    Ok(clamped)
}

/// Geoset flag that turns off LOD 1's reduction.
const GEOSET_FLAG_NO_LOD1: u32 = 0x02;
/// Geoset flag that turns off LOD 2's reduction.
const GEOSET_FLAG_NO_LOD2: u32 = 0x04;
/// `gr_fvf` bit for the first texture-coordinate set.
const GR_FVF_TEX1: u32 = 0x100;

/// The LOD calculation over the packed `vertices`: positions at the
/// layout's position offset, texture coordinates (set 0) at theirs, the seam
/// records' leading `u32`s as `u16` seam vertices, and the model's two LOD
/// scales unless the geoset's flags turn one off.
fn geoset_lods(
    hdr: &GeosetHeader,
    input: &GeosetInput<'_>,
    layout: &VertexLayout,
    vertices: &[u8],
    scales: [f32; 2],
) -> Option<super::reduce::GeosetLods> {
    let scales = [
        if hdr.flags & GEOSET_FLAG_NO_LOD1 != 0 {
            0.0
        } else {
            scales[0]
        },
        if hdr.flags & GEOSET_FLAG_NO_LOD2 != 0 {
            0.0
        } else {
            scales[1]
        },
    ];
    let offset_of = |semantic| {
        layout
            .attrs()
            .iter()
            .find(|a| a.semantic == semantic)
            .map(|a| usize::from(a.offset))
    };
    let has_uv = layout.raw_gr_fvf() & GR_FVF_TEX1 != 0;
    let pos_at = offset_of(VertexSemantic::Position)?;
    let uv_at = offset_of(VertexSemantic::TexCoord(0));
    let f32_at = |v: &[u8], at: usize, k: usize| {
        let at = at.checked_add(k)?;
        let bytes: [u8; 4] = v.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(f32::from_le_bytes(bytes))
    };
    let points: Vec<_> = vertices
        .chunks_exact(usize::from(layout.stride().get()))
        .map(|v| {
            let pos = [0, 4, 8].map(|k| f32_at(v, pos_at, k).unwrap_or(0.0));
            let uv = uv_at.map_or([0.0; 2], |at| {
                [0, 4].map(|k| f32_at(v, at, k).unwrap_or(0.0))
            });
            super::reduce::ReduceVertex { pos, uv }
        })
        .collect();
    let indices: Vec<u16> = input
        .indices
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect();
    let seams: Vec<u16> = input
        .seams
        .as_chunks::<12>()
        .0
        .iter()
        .map(|r| u16::from_le_bytes([r[0], r[1]]))
        .collect();
    super::reduce::calculate_lod(scales, &points, has_uv, &indices, &seams)
}

/// The `0x20`-byte input header, with its four non-zero checks.
fn read_geoset_header(cur: &mut Cursor<'_>) -> Result<GeosetHeader, GeosetError> {
    let hdr = GeosetHeader {
        flags: cur.u32_le()?,
        material: cur.u32_le()?,
        index_count: cur.u32_le()?,
        vertex_count: cur.u32_le()?,
        uv_set_count: cur.u32_le()?,
        group_count: cur.u32_le()?,
        transform_id_count: cur.u32_le()?,
        seam_count: cur.u32_le()?,
    };
    for (value, field) in [
        (hdr.index_count, "index_count"),
        (hdr.vertex_count, "vertex_count"),
        (hdr.group_count, "group_count"),
        (hdr.transform_id_count, "transform_id_count"),
    ] {
        if value == 0 {
            return Err(GeosetError::ZeroCount { field });
        }
    }
    Ok(hdr)
}

/// Borrows every source array, in file order, leaving `cur` past the geoset.
///
/// **No offsets anywhere**: each array starts where the previous one ended, so
/// this order is the format.
fn read_geoset_input<'a>(
    cur: &mut Cursor<'a>,
    hdr: &GeosetHeader,
) -> Result<GeosetInput<'a>, GeosetError> {
    let indices = take(cur, hdr.index_count, 2)?;
    let positions = take(cur, hdr.vertex_count, 12)?;
    let normals = take(cur, hdr.vertex_count, 4)?;
    let tangents = match hdr.flags & 0x08 {
        0 => None,
        _ => Some(take(cur, hdr.vertex_count, 4)?),
    };
    let binormals = match hdr.flags & 0x10 {
        0 => None,
        _ => Some(take(cur, hdr.vertex_count, 4)?),
    };
    let run_count_u = u32::from(cur.u16_le()?);
    let run_count_v = u32::from(cur.u16_le()?);
    let run_u = take(cur, run_count_u, 2)?;
    let run_v = take(cur, run_count_v, 2)?;
    let base_u = take(cur, run_count_u, 2)?;
    let base_v = take(cur, run_count_v, 2)?;
    let uv_count = hdr
        .uv_set_count
        .checked_mul(hdr.vertex_count)
        .ok_or(GeosetError::SizeOverflow)?;
    Ok(GeosetInput {
        indices,
        positions,
        normals,
        tangents,
        binormals,
        run_u,
        run_v,
        base_u,
        base_v,
        uvs: take(cur, uv_count, 4)?,
        group_vertex_counts: take(cur, hdr.group_count, 2)?,
        group_transform_counts: take(cur, hdr.group_count, 1)?,
        transform_ids: take(cur, hdr.transform_id_count, 1)?,
        seams: take(cur, hdr.seam_count, 12)?,
    })
}

/// The five invariants of one geoset.
///
/// Each one guards a real out-of-bounds read or a chunk Eden's own reader would
/// refuse; no retail geoset sampled breaks one.
fn validate_geoset(hdr: &GeosetHeader, input: &GeosetInput<'_>) -> Result<(), GeosetError> {
    let uv_count = u64::from(hdr.uv_set_count).saturating_mul(u64::from(hdr.vertex_count));
    for (axis, runs) in [("U", input.run_u), ("V", input.run_v)] {
        let sum: u64 = runs
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u64::from(u16::from_le_bytes(as_2(pair))))
            .sum();
        if sum != uv_count {
            return Err(GeosetError::UvRunSum {
                axis,
                sum,
                expected: uv_count,
            });
        }
    }

    let group_vertices: u64 = input
        .group_vertex_counts
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u64::from(u16::from_le_bytes(as_2(pair))))
        .sum();
    if group_vertices != u64::from(hdr.vertex_count) {
        return Err(GeosetError::GroupVertexSum {
            sum: group_vertices,
            expected: u64::from(hdr.vertex_count),
        });
    }

    let mut transforms = 0u64;
    for (group, count) in input.group_transform_counts.iter().enumerate() {
        let count = u32::from(*count);
        if count == 0 || count > MAX_TRANSFORMS_PER_GROUP {
            return Err(GeosetError::TransformCount {
                group: u32::try_from(group).unwrap_or(u32::MAX),
                count,
                max: MAX_TRANSFORMS_PER_GROUP,
            });
        }
        transforms = transforms.saturating_add(u64::from(count));
    }
    if transforms != u64::from(hdr.transform_id_count) {
        return Err(GeosetError::TransformIdSum {
            sum: transforms,
            expected: u64::from(hdr.transform_id_count),
        });
    }

    for (at, pair) in input.indices.as_chunks::<2>().0.iter().enumerate() {
        let value = u16::from_le_bytes(as_2(pair));
        if u32::from(value) >= hdr.vertex_count {
            return Err(GeosetError::IndexOutOfRange {
                at: u32::try_from(at).unwrap_or(u32::MAX),
                value,
                vertex_count: hdr.vertex_count,
            });
        }
    }
    Ok(())
}

/// The FVF select.
///
/// **The `0x0BB8` form stores no format word anywhere**; this is where the
/// geoset record's `+0x14` comes from. Two consequences, which [`super::fvf`]
/// also states: bit `3` (`DIFFUSE`) is never set, so there is no vertex colour
/// on this path; and the only reachable `gr_fvf` bits are position, group,
/// normal, tangent, bitangent and the texcoords.
///
/// **`Tangent` and `Bitangent` are reachable**: retail geosets carry both.
///
/// The retail archive yields seventeen vertex layouts:
///
/// ```text
/// 0x0105 0x0107 0x0135 0x0305 0x0307 0x0335 0x0337 0x0705 0x0707
/// 0x0735 0x0737 0x0f05 0x0f07 0x0f35 0x0f37 0x3f05 0x3f07
/// ```
///
/// So **up to six texcoord sets** occur (`0x3f00`), not one, and tangent and
/// bitangent always appear **together** (`0x30`), never singly — which follows
/// from `flags & 0x08` and `& 0x10` co-occurring in every real model.
fn select_dat_fvf(hdr: &GeosetHeader, class_flag_1: bool) -> u32 {
    // `d` starts at POSITION|NORMAL rather than POSITION alone.
    let mut d = 5u32;
    // One bit per UV set, bits 4..=11. `uv_set_count` is attacker-controlled,
    // so this is the checked form of `(1 << n) - 1`.
    let uv_mask = 1u32
        .checked_shl(hdr.uv_set_count)
        .map_or(u32::MAX, |bit| bit.wrapping_sub(1));
    d |= uv_mask.wrapping_shl(4);
    if hdr.flags & 0x08 != 0 {
        d |= 0x1000;
    }
    if hdr.flags & 0x10 != 0 {
        d |= 0x2000;
    }
    if hdr.group_count >= 2 || class_flag_1 {
        d |= 2;
    }
    d
}

/// The `0x24`-byte output record — exactly what
/// [`super::geoset::Geoset::read`] reads back.
fn write_geoset_record(out: &mut Vec<u8>, hdr: &GeosetHeader, dat_fvf: u32) {
    out.extend_from_slice(&low_u16(hdr.material).to_le_bytes()); // +0x00
    out.extend_from_slice(&u16::from(hdr.flags & 0x20 != 0).to_le_bytes()); // +0x02
    // +0x04, +0x08, +0x0C: n0, and the two LOD counts, `n1 = n2 = n0` until
    // the LOD calculation patches them; that form is read back as "no extra
    // index buffers stored".
    for _ in 0..3 {
        out.extend_from_slice(&hdr.index_count.to_le_bytes());
    }
    for word in [
        hdr.vertex_count,       // +0x10
        dat_fvf,                // +0x14
        hdr.group_count,        // +0x18
        hdr.transform_id_count, // +0x1C
        hdr.seam_count,         // +0x20
    ] {
        out.extend_from_slice(&word.to_le_bytes());
    }
}

/// Packs `vertex_count` vertices in `layout`'s order, returning the clamp
/// count.
///
/// [`VertexLayout`] is the FVF's canonical order.
fn write_vertices(
    out: &mut Vec<u8>,
    hdr: &GeosetHeader,
    input: &GeosetInput<'_>,
    layout: &VertexLayout,
) -> Result<u32, GeosetError> {
    let uvs = decode_uvs(hdr, input)?;
    let groups = group_index_per_vertex(hdr, input);
    let src = PackSource {
        hdr,
        input,
        uvs: &uvs,
        groups: &groups,
    };
    let stride = usize::from(layout.stride().get());
    let base = out.len();
    let total = usize::try_from(hdr.vertex_count)
        .ok()
        .and_then(|n| n.checked_mul(stride))
        .and_then(|n| n.checked_add(base))
        .ok_or(GeosetError::SizeOverflow)?;
    out.resize(total, 0);

    let mut clamped = 0u32;
    for vertex in 0..hdr.vertex_count {
        let at = usize::try_from(vertex)
            .ok()
            .and_then(|v| v.checked_mul(stride))
            .and_then(|v| v.checked_add(base))
            .ok_or(GeosetError::SizeOverflow)?;
        for attr in layout.attrs() {
            let at = at
                .checked_add(usize::from(attr.offset))
                .ok_or(GeosetError::SizeOverflow)?;
            clamped = clamped.saturating_add(write_attr(out, at, attr.semantic, vertex, &src)?);
        }
    }
    Ok(clamped)
}

/// Everything one vertex's attributes are packed from: the borrowed source
/// arrays, and the two per-vertex tables decoded once for the whole geoset.
struct PackSource<'a> {
    /// The geoset's counts.
    hdr: &'a GeosetHeader,
    /// The borrowed source arrays.
    input: &'a GeosetInput<'a>,
    /// Every decoded UV, set-major.
    uvs: &'a [[f32; 2]],
    /// Each vertex's group index.
    groups: &'a [u32],
}

/// Writes one attribute of one vertex, returning `1` if a normal was clamped.
fn write_attr(
    out: &mut [u8],
    at: usize,
    semantic: VertexSemantic,
    vertex: u32,
    src: &PackSource<'_>,
) -> Result<u32, GeosetError> {
    let PackSource {
        hdr,
        input,
        uvs,
        groups,
    } = src;
    let i = usize::try_from(vertex).map_err(|_| GeosetError::SizeOverflow)?;
    let packed = |src: Option<&[u8]>| -> Result<([f32; 3], bool), GeosetError> {
        let src = src.ok_or(GeosetError::UnsupportedAttribute { semantic })?;
        let word = record::<4>(src, i).ok_or(GeosetError::SizeOverflow)?;
        Ok(decode_normal(
            u16::from_le_bytes([word[0], word[1]]),
            u16::from_le_bytes([word[2], word[3]]),
        ))
    };
    match semantic {
        VertexSemantic::Position => {
            let src = record::<12>(input.positions, i).ok_or(GeosetError::SizeOverflow)?;
            put(out, at, &src)?;
        }
        VertexSemantic::Group => {
            let group = groups.get(i).copied().unwrap_or(0);
            put(out, at, &group.to_le_bytes())?;
        }
        VertexSemantic::Normal | VertexSemantic::Tangent | VertexSemantic::Bitangent => {
            let src = match semantic {
                VertexSemantic::Normal => Some(input.normals),
                VertexSemantic::Tangent => input.tangents,
                _ => input.binormals,
            };
            let (vector, over) = packed(src)?;
            put(out, at, &floats(vector))?;
            return Ok(u32::from(over));
        }
        VertexSemantic::TexCoord(set) => {
            let index = usize::from(set)
                .checked_mul(usize::try_from(hdr.vertex_count).unwrap_or(usize::MAX))
                .and_then(|base| base.checked_add(i))
                .ok_or(GeosetError::SizeOverflow)?;
            let uv = uvs.get(index).copied().unwrap_or([0.0, 0.0]);
            let mut bytes = [0u8; 8];
            put(&mut bytes, 0, &uv[0].to_le_bytes())?;
            put(&mut bytes, 4, &uv[1].to_le_bytes())?;
            put(out, at, &bytes)?;
        }
        // `Diffuse`, `TangentFrame` and any variant added later. Unreachable
        // because `select_dat_fvf` cannot set the bits that produce them --
        // and refused rather than zero-filled, so a change to `select_dat_fvf`
        // fails here instead of shipping a silently blank field.
        other => return Err(GeosetError::UnsupportedAttribute { semantic: other }),
    }
    Ok(0)
}

/// Decodes every UV, walking the two independent run-length tables.
///
/// The fraction is a `u16` in `[0, 1)`; the integer part is a **signed `i16`,
/// run-length encoded independently per axis**, which stores UVs that tile many
/// times over one mesh without losing precision.
fn decode_uvs(hdr: &GeosetHeader, input: &GeosetInput<'_>) -> Result<Vec<[f32; 2]>, GeosetError> {
    let count = usize::try_from(hdr.uv_set_count)
        .ok()
        .and_then(|sets| sets.checked_mul(usize::try_from(hdr.vertex_count).ok()?))
        .ok_or(GeosetError::SizeOverflow)?;
    let mut out = Vec::with_capacity(count);
    // (run index, how many of that run have been consumed), per axis.
    let mut u_at = (0usize, 0u32);
    let mut v_at = (0usize, 0u32);
    for i in 0..count {
        let word = record::<4>(input.uvs, i).ok_or(GeosetError::SizeOverflow)?;
        let base_u = i16_at(input.base_u, u_at.0).unwrap_or(0);
        let base_v = i16_at(input.base_v, v_at.0).unwrap_or(0);
        out.push([
            decode_uv(u16::from_le_bytes([word[0], word[1]]), base_u),
            decode_uv(u16::from_le_bytes([word[2], word[3]]), base_v),
        ]);
        advance_run(&mut u_at, input.run_u);
        advance_run(&mut v_at, input.run_v);
    }
    Ok(out)
}

/// Steps one axis's run cursor.
///
/// A **zero** run length freezes the cursor rather than advancing past it,
/// because the counter starts at one and can never equal zero. That is safe; a
/// run table that is too *short* is what is not, and [`validate_geoset`] has
/// already refused those.
fn advance_run(at: &mut (usize, u32), runs: &[u8]) {
    at.1 = at.1.saturating_add(1);
    if Some(at.1) == u16_at(runs, at.0).map(u32::from) {
        at.1 = 0;
        at.0 = at.0.saturating_add(1);
    }
}

/// Each vertex's group index, from the `group_count × u16` "vertices per
/// group" table.
///
/// The `u32` written at the vertex's `Group` offset is the **run index**.
/// [`validate_geoset`] has already required the runs to sum to
/// `vertex_count`, so the result is `vertex_count` long and non-decreasing —
/// which is exactly what [`super::geoset::Geoset::check_group_indices`]
/// verifies on the way back in.
fn group_index_per_vertex(hdr: &GeosetHeader, input: &GeosetInput<'_>) -> Vec<u32> {
    let mut out = Vec::with_capacity(usize::try_from(hdr.vertex_count).unwrap_or(0));
    for (group, pair) in input
        .group_vertex_counts
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
    {
        let run = u16::from_le_bytes(as_2(pair));
        let group = u32::try_from(group).unwrap_or(u32::MAX);
        for _ in 0..run {
            out.push(group);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The element decoders, and the three roundings they turn on
// ---------------------------------------------------------------------------

/// `2.0f / 65535.0f` — exactly `65537 × 2⁻³¹`. The normal's X scale.
const NORMAL_X_SCALE: f32 = 2.0 / 65535.0;

/// `2.0f / 32767.0f` — exactly `32769 × 2⁻²⁹`. The normal's Y scale, over the
/// low fifteen bits; bit 15 is the sign of Z.
const NORMAL_Y_SCALE: f32 = 2.0 / 32767.0;

/// `1.0f / 65535.0f`. The UV fraction's scale.
const UV_SCALE: f32 = 1.0 / 65535.0;

/// The magnitude a decoded normal must stay within: its squared length within
/// `0.14` of one.
const NORMAL_MAG_SQ_LIMIT: f32 = 1.14;

/// Rounds a wider intermediate to `f32`.
///
/// **Where this is applied decides the exact bits of a decoded normal.** The
/// intermediates are computed in `f64`, where each is exact.
/// `the_three_roundings_are_pinned` holds a discriminating input for each.
#[allow(
    clippy::cast_possible_truncation,
    reason = "narrowing to f32 IS the operation: this is the client's store to a float"
)]
fn round_f32(value: f64) -> f32 {
    value as f32
}

/// Decodes one packed normal, tangent or binormal — 4 bytes to 12.
///
/// Returns the vector and whether it failed the magnitude limit.
///
/// ```text
/// x = s0            * (2/65535) - 1        ONE rounding: no f32 store in between
/// y = (s1 & 0x7fff) * (2/32767) - 1        likewise
/// t = x*x + y*y                            rounded to f32 here
/// z = sqrt(1 - min(t, 1))                  argument rounded to f32 too
/// if (i16)s1 < 0: z = -z
/// ```
fn decode_normal(s0: u16, s1: u16) -> ([f32; 3], bool) {
    // Rounding 1: `s * C - 1` reaches an f32 ONCE. Computing `f32(s * C) - 1`
    // instead makes catastrophic cancellation near `s = 32767` snap the result
    // to a multiple of 2^-24, and the retail bytes are not multiples of that.
    let x = round_f32(f64::from(s0) * f64::from(NORMAL_X_SCALE) - 1.0);
    let y = round_f32(f64::from(s1 & 0x7fff) * f64::from(NORMAL_Y_SCALE) - 1.0);
    // Rounding 2: the sum of squares is stored to an f32 before the clamp.
    let t = round_f32(f64::from(x) * f64::from(x) + f64::from(y) * f64::from(y));
    let over = t >= NORMAL_MAG_SQ_LIMIT;
    let clamped = if t > 1.0 { 1.0f32 } else { t };
    // Rounding 3: and so is `1 - t`, before `sqrtf` sees it.
    let argument = round_f32(1.0 - f64::from(clamped));
    let mut z = round_f32(f64::from(argument).sqrt());
    if s1 & 0x8000 != 0 {
        // Negating a zero gives `-0.0`, which is the bit pattern retail holds
        // for a normal on the XY unit circle with the sign bit set.
        z = -z;
    }
    ([x, y, z], over)
}

/// Decodes one UV component: a `u16` fraction plus a run-length-encoded `i16`
/// integer base, with **one** rounding, like the normals.
fn decode_uv(fraction: u16, base: i16) -> f32 {
    round_f32(f64::from(fraction) * f64::from(UV_SCALE) + f64::from(base))
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

/// `N` little-endian `u32`s.
fn read_u32_array<const N: usize>(cur: &mut Cursor<'_>) -> Result<[u32; N], GeometryError> {
    let mut out = [0u32; N];
    for slot in &mut out {
        *slot = cur.u32_le()?;
    }
    Ok(out)
}

/// `count` records of `stride` bytes, bounded against the buffer first.
///
/// The same shape as [`super::geoset`]'s `take_records`, and for the same
/// reason: every attacker-controlled count in this format goes through one
/// place before anything is sized.
fn take<'a>(cur: &mut Cursor<'a>, count: u32, stride: usize) -> Result<&'a [u8], GeosetError> {
    let count = usize::try_from(count).map_err(|_| GeosetError::SizeOverflow)?;
    let count = cur.bounded_count(count, stride)?;
    let bytes = count.checked_mul(stride).ok_or(GeosetError::SizeOverflow)?;
    Ok(cur.take(bytes)?)
}

/// Record `i` of a `[N]`-strided array, or `None` past the end.
fn record<const N: usize>(buf: &[u8], i: usize) -> Option<[u8; N]> {
    let at = i.checked_mul(N)?;
    buf.get(at..at.checked_add(N)?)?.try_into().ok()
}

/// The `i`th little-endian `u16` of `buf`.
fn u16_at(buf: &[u8], i: usize) -> Option<u16> {
    record::<2>(buf, i).map(u16::from_le_bytes)
}

/// The `i`th little-endian `i16` of `buf`.
fn i16_at(buf: &[u8], i: usize) -> Option<i16> {
    record::<2>(buf, i).map(i16::from_le_bytes)
}

/// A two-byte slice as an array. `chunks_exact(2)` guarantees the length, so
/// the fallback is unreachable and exists to keep this total.
fn as_2(pair: &[u8]) -> [u8; 2] {
    <[u8; 2]>::try_from(pair).unwrap_or([0, 0])
}

/// Three `f32`s, little-endian.
fn floats(v: [f32; 3]) -> [u8; 12] {
    let mut out = [0u8; 12];
    for (slot, value) in out.as_chunks_mut::<4>().0.iter_mut().zip(v) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
    out
}

/// Writes `src` at `at`, or fails rather than panicking.
///
/// The destination is always long enough — [`write_vertices`] sizes it from
/// the same stride the offsets come from, and [`VertexLayout`]'s attributes
/// tile that stride exactly — so the error is structural, not a code path.
fn put(dst: &mut [u8], at: usize, src: &[u8]) -> Result<(), GeosetError> {
    let end = at.checked_add(src.len()).ok_or(GeosetError::SizeOverflow)?;
    dst.get_mut(at..end)
        .ok_or(GeosetError::SizeOverflow)?
        .copy_from_slice(src);
    Ok(())
}

/// Writes a `u8` into the output header. Out-of-range offsets cannot occur —
/// the prologue is `0x54` bytes and every offset here is below it.
fn put_u8(out: &mut [u8], at: usize, value: u8) {
    if let Some(slot) = out.get_mut(at) {
        *slot = value;
    }
}

/// Writes a little-endian `u16` into the output header.
fn put_u16(out: &mut [u8], at: usize, value: u16) {
    if let Some(slot) = out.get_mut(at..at.saturating_add(2)) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
}

/// Writes a little-endian `u32` into the output header.
fn put_u32(out: &mut [u8], at: usize, value: u32) {
    if let Some(slot) = out.get_mut(at..at.saturating_add(4)) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
}

/// `value & 0xff`, without a cast.
fn low_u8(value: u32) -> u8 {
    u8::try_from(value & 0xff).unwrap_or(0)
}

/// `value & 0xffff`, without a cast.
fn low_u16(value: u32) -> u16 {
    u16::try_from(value & 0xffff).unwrap_or(0)
}

#[cfg(test)]
mod tests;
