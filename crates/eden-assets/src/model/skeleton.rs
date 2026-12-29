//! The `0x0FA1` skeleton chunk: the bone hierarchy and the transform records
//! the palette is built from.
//!
//! A model's skeleton is one chunk of the same FFNA container
//! [`super::chunk`] already walks. Its payload is a `0x58`-byte header
//! followed by a **pure sequential walk** — like the geoset array, there is
//! no offset table anywhere, and every table is sized by a count in the
//! header. This module decodes the header, walks past the tables that
//! precede the bones, and decodes the **transform array** ([`Transform`]):
//! `0x10` bytes of rest pivot and flags per bone, each with its own
//! variable-length keyframe blob.
//!
//! # Which chunk family this is, and why that is the first question
//!
//! The archive holds model files in **two** chunk families.
//! `0x0BB9` is the source layout and
//! `0x0FA1` the runtime one, and the first is converted into the
//! second before it is used. **This module decodes `0x0FA1` only.**
//! A `0x0BB9` chunk fed to [`Skeleton::parse`] would be read against the
//! wrong header map, and it would very often parse *without failing* —
//! which is why the discrimination is the caller's chunk-id selection and
//! never a heuristic here. [`SKELETON_CHUNK_ID`] and
//! [`SOURCE_SKELETON_CHUNK_ID`] are both named so the distinction is in the
//! code rather than in a reader's memory.
//!
//! # What this module is not
//!
//! * **A skeleton evaluator.** No pose is composed, no matrix is multiplied,
//!   no quaternion is converted. A static bind-pose render needs none of
//!   it; that is
//!   `eden-math`/`eden-compat` work when a posed render is actually wanted.
//! * **The animation system.** Sequences, events, action points, deformers
//!   and sounds are decoded here, for the code that plays them; LOD bands,
//!   cloth and the `0x0FA8` additional-animation files are walked past, never
//!   decoded. The pose itself is composed elsewhere.
//! * **A resolver from a transform id to a bone.** [`super::TransformId`]
//!   stays opaque in [`super::geoset`]; [`Skeleton::palette_slot`] is the
//!   half of that mapping this chunk actually holds.
//!
//! # The three parser questions
//!
//! 1. **Minimum valid input.** `0x58` bytes — the header — plus whatever its
//!    own counts imply. The version gate needs 4 bytes and the parse then
//!    needs the full `0x58`; a header declaring `sequence_count == 0` is
//!    refused ([`SkeletonError::NoSequences`]), so the true minimum is `0x58`
//!    plus one `0x17`-byte sequence. A skeleton with **zero transforms is
//!    legal** and parses to an empty bone array.
//!
//! 2. **Maximum allocation.** **`2.5 x chunk.len()`**, and nothing else. The
//!    one `Vec` is the transform array: every element is
//!    [`TRANSFORM_RECORD_LEN`] = 16 bytes on disk and 40 bytes in memory
//!    (pinned by `a_transform_is_no_wider_than_its_pinned_size`), and the
//!    count is put through [`eden_core::Cursor::bounded_count`] against the
//!    bytes actually remaining *before* the `Vec` is sized. Every keyframe
//!    track is **borrowed**, never copied. The one non-constant size term is
//!    the per-transform blob, `6 + n0*16 + n1*20 + n2*16`, which is bounded
//!    **inside the loop, per transform** — the aggregate can overflow a 32-bit
//!    sum while each step is fine.
//!
//! 3. **Truncation, unknown version, invalid offset.**
//!    * *Truncation* is [`SkeletonError::Truncated`] and it **names the table
//!      that ran out** ([`Table`]). A failed parse is terminal: the whole model
//!      is discarded, geometry included.
//!    * *Unknown version*: the chunk's leading word must be
//!      [`SKELETON_VERSION`] (`0x26`, decimal 38) — the identical gate the
//!      geometry chunk uses. Any other value is refused, never guessed at.
//!    * *Invalid offset*: **there are none in this format.** Every position
//!      is the sum of the lengths before it, so nothing can lie
//!      positionally; the lying is done with counts, which the bounds checks
//!      catch. The cost is that a wrong size term silently mislocates
//!      everything after it, which is what [`Skeleton::payload_end`] exists
//!      to make loud — see below.
//!
//! # `payload_end`
//!
//! This module needs nothing after the transform blobs. It walks on anyway
//! and reports where it landed ([`Skeleton::payload_end`]), because that is
//! the **only** available check on the blob sizes: the size formula
//! `n1*20 + (n0+n2)*16` is blind to the track *order*, so a wrong order parses
//! without complaint and only shows up one table later.
//!
//! The walk sizes the visibility-track table at `hdr+0x38` (`12 + 4 * key_count`
//! per record, [`Table::Table38`]), the event table and the sequences, and
//! **stops** at the first other non-empty table ([`PayloadEnd::Unsized`]):
//! nothing here reads them, and none of it touches the bone parse. Their records
//! are a fixed head plus `key_count` keys (the copy leaves of
//! [`crate::animation::bloat`], the deformers of [`crate::animation::sounds`]).
//!
//! # What is assumed
//!
//! Assumed: the hierarchy byte's meaning is chosen by
//!   [`SKELETON_FLAG_COMPOSITED`] (see [`HierarchyByte`]).
//!   [`Skeleton::reads_as_parent_tree`] and [`Skeleton::reads_as_pop_counts`]
//!   are public and the sweep asserts their outcome, so an archive that breaks
//!   this fails a test.

use std::borrow::Cow;
use std::fmt;

use eden_core::{Cursor, CursorError};

mod data;
// The `hdr+0x52` sequence deformers.
mod deformers;
pub use deformers::DeformerRecord;

pub use data::SkeletonData;

/// Chunk id of the runtime skeleton — the one this module decodes.
pub const SKELETON_CHUNK_ID: u32 = 0x0000_0FA1;

/// Chunk id of the **source** skeleton, which this module does **not**
/// decode.
///
/// The source form is converted into `0x0FA1` before use. Named so a caller
/// selecting a chunk can say which family it holds instead of discovering it by
/// garbage.
pub const SOURCE_SKELETON_CHUNK_ID: u32 = 0x0000_0BB9;

/// The only skeleton chunk version accepted.
///
/// Numerically equal to the geometry chunk's gate and
/// deliberately a separate constant: they are different chunks and nothing says
/// they must move together.
pub const SKELETON_VERSION: u32 = 0x26;

/// Bytes of skeleton chunk header, before the first table.
pub const SKELETON_HEADER_LEN: usize = 0x58;

/// On-disk size of one LOD band record: `{ u32 lodIndex; f32 near; f32 far;
/// u32 value }`. Walked past, not decoded. They are the
/// bounding cylinders: see [`super::collision::bounding_cylinders`].
pub const LOD_BAND_LEN: usize = 0x10;

/// On-disk size of one action-point record. Walked
/// past, not decoded.
pub const ACTION_POINT_LEN: usize = 0x18;

/// One action-point **definition**: the model's named attachment points.
///
/// `hdr+0x34` records of [`ACTION_POINT_LEN`].
///
/// A point is looked up by the id at `+0x00`.
///
/// Assumed: the position at `+0x04`; the record reads as `{u32 id; [f32; 3] pos}`.
///
/// The meaning of [`ActionPoint::trailing`], 8 bytes, is not known;
/// `real_action_points.rs` surveys it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ActionPoint {
    /// `+0x00`. The model attach point this point answers to.
    pub id: u32,
    /// `+0x04`. The point in model space. Assumed: see the type docs.
    pub position: [f32; 3],
    /// `+0x10`. Eight bytes of **unknown** meaning, carried verbatim so nothing
    /// is lost by not knowing them.
    pub trailing: [u8; 8],
}

/// On-disk size of one transform (bone) record.
pub const TRANSFORM_RECORD_LEN: usize = 0x10;

/// Bytes of blob header before a transform's keyframe tracks: three `u16`
/// key counts, in the order position, rotation, scale.
pub const TRACK_HEADER_LEN: usize = 6;

/// On-disk size of one sequence record. Walked past,
/// not decoded.
pub const SEQUENCE_RECORD_LEN: usize = 0x17;

/// `hdr+0x08` bit 0: the file marks this skeleton as composited.
///
/// Character combining requires it. Load-bearing for the hierarchy-byte
/// question: the hierarchy-byte rewrite runs only on skeletons carrying this
/// bit.
pub const SKELETON_FLAG_COMPOSITED: u32 = 0x1;

/// Transform flags bit 26: the transform carries an attached light.
///
/// Assumed: it means an attached light.
pub const TRANSFORM_FLAG_LIGHT: u32 = 0x0400_0000;

/// Transform flags bit 28: "ancestor only" — this transform occupies **no
/// palette slot**.
///
/// It still contributes to the hierarchy but is never referenced by geometry,
/// which is what makes a palette slot different from a transform index.
///
/// **Shipped files set it**, on many skeletons: a consumer that used the
/// transform index as a palette index would be wrong on them.
pub const TRANSFORM_FLAG_ANCESTOR_ONLY: u32 = 0x1000_0000;

/// Transform flags bits 30/31: the billboard selector.
///
/// Such a transform takes a camera-facing basis. This is how a billboard
/// reaches a vertex group through [`super::TransformId`].
pub const TRANSFORM_FLAG_BILLBOARD: u32 = 0xC000_0000;

/// Transform flags bits 0..7: the hierarchy byte. See [`HierarchyByte`].
pub const TRANSFORM_HIERARCHY_MASK: u32 = 0xFF;

/// Which table of the sequential payload a walk was in when it ran out of
/// bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum Table {
    /// The `0x58`-byte header itself.
    Header,
    /// `hdr+0x14` LOD bands of [`LOD_BAND_LEN`].
    LodBands,
    /// `hdr+0x34` action points of [`ACTION_POINT_LEN`].
    ActionPoints,
    /// `hdr+0x2C` transform records of [`TRANSFORM_RECORD_LEN`].
    Transforms,
    /// One transform's variable-length keyframe blob, walked immediately
    /// after the fixed array.
    TransformTracks,
    /// The **visibility-track** table at `hdr+0x38`.
    ///
    /// **Walked.** Each record is a 12-byte head
    /// `{gate, key_count, parity}` plus `key_count` `i32` key times. Decoded by
    /// [`crate::animation::vis`]; see [`Skeleton::vis_track_bytes`].
    Table38,
    /// The `hdr+0x3C` event table: `u32 raw[n]` then `u8 tag[n]`, structure
    /// of arrays rather than records.
    Events,
    /// `hdr+0x18` sequences of [`SEQUENCE_RECORD_LEN`].
    Sequences,
    /// The deformer table at `hdr+0x52`: a 16-byte head plus its `u32` keys
    /// per record. Read on the side ([`Skeleton::deformers`]); **not walked**.
    Table52,
    /// The sound tables at `hdr+0x40` (22 bytes each) and `hdr+0x44` (12
    /// bytes each). Read on the side ([`Skeleton::placed_sounds`]); **not
    /// walked**.
    RawBlob,
    /// The texture-animation table at `hdr+0x48`: records with their own key
    /// runs. **Not walked.**
    VariableRecords,
    /// The five track tables at `hdr+0x50`, `+0x54`, `+0x55`, `+0x56` and
    /// `+0x57`: an 8-byte head plus `key_count` keys per record
    /// ([`crate::animation::bloat::TrackKind::layout`]). **Not walked.**
    Tables08,
    /// The trailing `u32 a[hdr+0x3E]` and `u64 b[hdr+0x3E]` pair of arrays.
    /// **Not walked**: never non-empty in a skeleton that reaches it.
    Pairs,
}

impl fmt::Display for Table {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Header => "the header",
            Self::LodBands => "the LOD band table",
            Self::ActionPoints => "the action-point table",
            Self::Transforms => "the transform array",
            Self::TransformTracks => "a transform's keyframe blob",
            Self::Table38 => "the table at hdr+0x38",
            Self::Events => "the event table at hdr+0x3c",
            Self::Sequences => "the sequence table",
            Self::Table52 => "the table at hdr+0x52",
            Self::RawBlob => "the raw blob at hdr+0x40/0x44",
            Self::VariableRecords => "the variable-record table at hdr+0x48",
            Self::Tables08 => "a table at hdr+0x50/0x54..0x57",
            Self::Pairs => "the trailing pair arrays at hdr+0x3e",
        };
        f.write_str(name)
    }
}

/// Which of a transform's three keyframe tracks.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Track {
    /// Translation, **additive to** [`Transform::rest`].
    Position,
    /// Rotation. A transform with no rotation keys is unrotated — rotation
    /// has no rest value.
    Rotation,
    /// Scale. Likewise has no rest value.
    Scale,
}

impl fmt::Display for Track {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Position => "position",
            Self::Rotation => "rotation",
            Self::Scale => "scale",
        })
    }
}

/// Why a skeleton chunk could not be decoded.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SkeletonError {
    /// The chunk's leading version word was not [`SKELETON_VERSION`]; the
    /// entire model is discarded.
    #[error("unsupported skeleton version {found:#x}, expected {expected:#x}")]
    Version {
        /// The word actually present.
        found: u32,
        /// The only accepted value.
        expected: u32,
    },

    /// `hdr+0x18` was zero. Nothing else is read.
    #[error("the skeleton declares no sequences; the client rejects this")]
    NoSequences,

    /// A table ran past the end of the chunk, or a count could not fit in
    /// the bytes remaining. **The table is named**, because it is the only
    /// diagnostic the format allows: there are no offsets to point at.
    #[error("{table} ran out of bytes: {source}")]
    Truncated {
        /// Which table the walk was in.
        table: Table,
        /// What the cursor refused, with the byte counts.
        #[source]
        source: CursorError,
    },

    /// A keyframe track declared exactly one key. The key search requires
    /// at least two keys, so a track holds `0` keys or at
    /// least `2` — never `1` (invariant 2).
    #[error("transform {index}: the {track} track declares 1 key; a track has 0 or >= 2")]
    LoneKey {
        /// Position in the transform array.
        index: u32,
        /// Which track.
        track: Track,
    },

    /// Keyframe times within one track were not strictly increasing.
    /// The key search requires strictly rising key times
    /// for the bracketing pair it selects; Eden can check the whole array,
    /// and [`Skeleton::check_key_times`] is where it does.
    #[error("transform {index}: {track} key {key} is not after the one before it")]
    KeyTimesNotIncreasing {
        /// Position in the transform array.
        index: u32,
        /// Which track.
        track: Track,
        /// The first key that did not advance.
        key: u16,
    },

    /// A hierarchy byte does not read as a 1-based parent index: it names a
    /// transform at or after its own position, so parents do not precede
    /// children and the "tree" would have a cycle.
    ///
    /// Raised only by [`Skeleton::parents`], never by the walk — reading the
    /// byte as a parent id is an open question, and an
    /// unsettled reading returns an error rather than a guess.
    #[error("transform {index}: hierarchy byte {byte} does not name an earlier transform")]
    NotAParentTree {
        /// Position in the transform array.
        index: u32,
        /// The byte as it appears in the file.
        byte: u8,
    },

    /// A hierarchy byte does not read as a pop count: it pops more matrix
    /// stack levels than the walk has pushed.
    ///
    /// Raised only by [`Skeleton::parents`], never by the walk.
    #[error("transform {index}: hierarchy byte {byte} pops {byte} of a {depth}-deep stack")]
    NotAPopCountWalk {
        /// Position in the transform array.
        index: u32,
        /// The byte as it appears in the file.
        byte: u8,
        /// How deep the stack was when the byte was read.
        depth: u32,
    },

    /// A size term overflowed `usize` on this target before it could be
    /// bounded. Unreachable on a 64-bit host for any real chunk; it exists so
    /// the arithmetic has no wrapping path at all.
    #[error("a size term overflowed")]
    SizeOverflow,
}

/// Maps a cursor failure onto the table it happened in.
fn in_table(table: Table) -> impl Fn(CursorError) -> SkeletonError + Copy {
    move |source| SkeletonError::Truncated { table, source }
}

/// The low byte of a transform's flags word, with both readings named.
///
/// This one byte has two encodings:
///
/// * **`popCount`** — a depth-first walk of a matrix stack.
/// * **`parentId`, 1-based, `0` = root** — `byte - 1` is an index.
///
/// # It is both
///
/// Retail files use **both**, and [`SKELETON_FLAG_COMPOSITED`] — `hdr+0x08`
/// bit 0 — is the discriminator: composited skeletons hold `parentId` (and
/// their `hdr+0x30`, the final stack depth, is `0`); every other skeleton
/// holds `popCount`, with the walk's depth ending on `hdr+0x30`.
///
/// Assumed from the data. The falsifiable predicates stay public
/// ([`Skeleton::reads_as_parent_tree`], [`Skeleton::reads_as_pop_counts`]) and
/// the sweep keeps running both, so an archive that breaks the partition fails a
/// test.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct HierarchyByte(pub u8);

impl HierarchyByte {
    /// The byte exactly as it appears in the file.
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Read as a **1-based parent index**: `None` is a root, `Some(i)` is a
    /// zero-based index into the transform array.
    ///
    /// The subtraction is `byte - 1`. This method makes no claim
    /// beyond arithmetic.
    #[must_use]
    pub fn as_parent(self) -> Option<u32> {
        match self.0 {
            0 => None,
            n => Some(u32::from(n.saturating_sub(1))),
        }
    }

    /// Read as a **pop count**: how many matrix-stack levels are popped before
    /// pushing a copy.
    #[must_use]
    pub fn as_pop_count(self) -> u32 {
        u32::from(self.0)
    }
}

/// Which reading a skeleton's hierarchy bytes carry.
///
/// Chosen by [`SKELETON_FLAG_COMPOSITED`]; see [`HierarchyByte`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum HierarchyEncoding {
    /// 1-based parent indices, `0` = root. Composited skeletons.
    ParentIds,
    /// Matrix-stack pop counts, a depth-first walk. Every other skeleton.
    PopCounts,
}

/// One keyframe track, borrowed: `count` little-endian `i32` times, then
/// `count` values of `N` little-endian `f32`s.
///
/// **Structure of arrays, times first, not records**: the times are 4 bytes
/// apart, and the values then follow as a plain array, as the remaining byte
/// count forces.
///
/// Borrowed rather than decoded, for the same reason
/// [`super::Geoset::vertex_bytes`] is: this is the large part of the chunk
/// and a parser that copies it has no answer to the maximum-allocation
/// question.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyTrack<'a, const N: usize> {
    count: u16,
    bytes: &'a [u8],
}

impl<const N: usize> KeyTrack<'_, N> {
    /// How many keys this track holds. `0`, or at least `2` — never `1`.
    #[must_use]
    pub const fn len(&self) -> u16 {
        self.count
    }

    /// Whether the track holds no keys at all, which is the common case and
    /// the one that makes a transform contribute the identity.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Key `index`'s time, in the file's own units.
    #[must_use]
    pub fn time(&self, index: u16) -> Option<i32> {
        if index >= self.count {
            return None;
        }
        let at = usize::from(index).checked_mul(4)?;
        let raw = self.bytes.get(at..at.checked_add(4)?)?;
        Some(i32::from_le_bytes(
            <[u8; 4]>::try_from(raw).unwrap_or([0; 4]),
        ))
    }

    /// Key `index`'s value: `N` floats, in file order.
    ///
    /// For a rotation track (`N == 4`) the storage order is taken to be
    /// `(x, y, z, w)` — an open question. No conversion
    /// is applied here, so a later correction changes the consumer and not
    /// this parser.
    #[must_use]
    pub fn value(&self, index: u16) -> Option<[f32; N]> {
        if index >= self.count {
            return None;
        }
        let width = N.checked_mul(4)?;
        let at = usize::from(self.count)
            .checked_mul(4)?
            .checked_add(usize::from(index).checked_mul(width)?)?;
        let raw = self.bytes.get(at..at.checked_add(width)?)?;
        let mut out = [0.0f32; N];
        for (slot, word) in out.iter_mut().zip(raw.as_chunks::<4>().0.iter()) {
            *slot = f32::from_le_bytes(*word);
        }
        Some(out)
    }

    /// Every key time, in file order.
    pub fn times(&self) -> impl Iterator<Item = i32> + '_ {
        let end = usize::from(self.count).saturating_mul(4);
        self.bytes
            .get(..end)
            .unwrap_or(&[])
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| i32::from_le_bytes(*word))
    }

    /// Every key value, in file order.
    pub fn values(&self) -> impl Iterator<Item = [f32; N]> + '_ {
        (0..self.count).filter_map(|i| self.value(i))
    }

    /// The first key whose time did not advance on the one before it, or
    /// `None` when the track is strictly increasing (or empty).
    ///
    /// The key search requires `times[i] < times[i+1]` for the bracketing pair
    /// it selects.
    #[must_use]
    pub fn first_non_increasing_key(&self) -> Option<u16> {
        let mut previous: Option<i32> = None;
        for (i, t) in self.times().enumerate() {
            if previous.is_some_and(|p| t <= p) {
                return u16::try_from(i).ok();
            }
            previous = Some(t);
        }
        None
    }
}

/// One transform — a bone.
///
/// `0x10` bytes on disk: a [`Transform::rest`] pivot and a
/// [`Transform::flags`] word, with the keyframe blob that follows the whole
/// fixed array borrowed rather than copied.
///
/// **`rest` is a pivot, not a bone-length offset**: the local rotation is applied
/// between `+rest` and `-rest` — the classic rotate-about-a-point sandwich.
/// That is precisely why **no inverse-bind matrix exists anywhere in this
/// format**: the mesh is already stored in the pose the pivots are defined
/// in.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Transform<'a> {
    rest: [f32; 3],
    flags: u32,
    counts: [u16; 3],
    tracks: &'a [u8],
}

/// A skeleton's transform records: the parse's, or a [`SkeletonData`]'s
/// table resolved on first use, so a caller that reads only the header
/// fields (a sequence, the class flags) builds no list.
#[derive(Clone, Debug)]
struct TransformList<'a> {
    source: (&'a [data::TransformAt], &'a [u8]),
    built: std::sync::OnceLock<Vec<Transform<'a>>>,
}

impl<'a> TransformList<'a> {
    fn parsed(list: Vec<Transform<'a>>) -> Self {
        Self {
            source: (&[], &[]),
            built: std::sync::OnceLock::from(list),
        }
    }

    fn lazy(table: &'a [data::TransformAt], chunk: &'a [u8]) -> Self {
        Self {
            source: (table, chunk),
            built: std::sync::OnceLock::new(),
        }
    }
}

impl<'a> std::ops::Deref for TransformList<'a> {
    type Target = [Transform<'a>];

    fn deref(&self) -> &Self::Target {
        let (table, chunk) = self.source;
        self.built.get_or_init(|| data::resolve(table, chunk))
    }
}

impl PartialEq for TransformList<'_> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<'a> Transform<'a> {
    /// Record `+0x00..+0x0C`: the rotation pivot, in model space.
    ///
    /// Only translation has a rest value and only translation is additive;
    /// rotation and scale have none, so a transform with no rotation keys is
    /// unrotated, full stop.
    #[must_use]
    pub fn rest(&self) -> [f32; 3] {
        self.rest
    }

    /// Record `+0x0C`: the flags word, undecoded.
    ///
    /// A bitfield; the individual bits are the named constants in this module,
    /// and the low byte is [`HierarchyByte`].
    #[must_use]
    pub fn flags(&self) -> u32 {
        self.flags
    }

    /// The low byte of [`Transform::flags`], with both readings available
    /// and neither applied.
    #[must_use]
    pub fn hierarchy_byte(&self) -> HierarchyByte {
        HierarchyByte(u8::try_from(self.flags & TRANSFORM_HIERARCHY_MASK).unwrap_or(0))
    }

    /// Bit 28: this transform occupies no palette slot and exists only to be
    /// somebody's ancestor.
    #[must_use]
    pub fn is_ancestor_only(&self) -> bool {
        self.flags & TRANSFORM_FLAG_ANCESTOR_ONLY != 0
    }

    /// Bits 30/31: the transform is billboarded.
    #[must_use]
    pub fn is_billboard(&self) -> bool {
        self.flags & TRANSFORM_FLAG_BILLBOARD != 0
    }

    /// Bit 26: the transform carries an attached light.
    #[must_use]
    pub fn has_light(&self) -> bool {
        self.flags & TRANSFORM_FLAG_LIGHT != 0
    }

    /// The three declared key counts, in the order position, rotation,
    /// scale.
    #[must_use]
    pub fn key_counts(&self) -> [u16; 3] {
        self.counts
    }

    /// Whether this transform carries no keyframes at all.
    ///
    /// **This is the load-bearing predicate**: with
    /// `n0 = n1 = n2 = 0` the composed local transform is
    /// `T(rest) · I · I · T(-rest)` — the identity — so the transform's world
    /// matrix is its parent's, and the tree shape stops mattering.
    #[must_use]
    pub fn is_keyless(&self) -> bool {
        self.counts == [0, 0, 0]
    }

    /// The position track: `i32` times then three-float values, **additive to
    /// [`Transform::rest`]**.
    #[must_use]
    pub fn position(&self) -> KeyTrack<'a, 3> {
        KeyTrack {
            count: self.counts[0],
            bytes: self.tracks.get(..self.position_len()).unwrap_or(&[]),
        }
    }

    /// The rotation track: `i32` times then four-float values.
    #[must_use]
    pub fn rotation(&self) -> KeyTrack<'a, 4> {
        let start = self.position_len();
        let end = start.saturating_add(self.rotation_len());
        KeyTrack {
            count: self.counts[1],
            bytes: self.tracks.get(start..end).unwrap_or(&[]),
        }
    }

    /// The scale track: `i32` times then three-float values.
    #[must_use]
    pub fn scale(&self) -> KeyTrack<'a, 3> {
        let start = self.position_len().saturating_add(self.rotation_len());
        KeyTrack {
            count: self.counts[2],
            bytes: self.tracks.get(start..).unwrap_or(&[]),
        }
    }

    /// The whole keyframe blob after its 6-byte header, undecoded.
    #[must_use]
    pub fn track_bytes(&self) -> &'a [u8] {
        self.tracks
    }

    /// `n0 * 16` — the position track's byte length.
    fn position_len(&self) -> usize {
        usize::from(self.counts[0]).saturating_mul(16)
    }

    /// `n1 * 20` — the rotation track's byte length.
    fn rotation_len(&self) -> usize {
        usize::from(self.counts[1]).saturating_mul(20)
    }
}

/// One sequence: a named `[start, end)` window into the model's **single**
/// key timeline, with an optional play-once intro.
///
/// A model has one set of keyframe tracks and one clock; a sequence does not
/// carry keys of its own, it *selects* a span of that clock. So playing "the
/// walk cycle" is choosing a sequence, taking its window, and evaluating the
/// same tracks at a time inside it — which is why
/// [`super::pose::SequencePlayback`] produces a tick and hands it to
/// [`super::pose::Pose::at_tick`] unchanged.
///
/// # The record
///
/// `0x17` bytes on disk ([`SEQUENCE_RECORD_LEN`]).
///
/// | disk | meaning |
/// |---|---|
/// | `+0x00` | [`Sequence::animation_file`] |
/// | `+0x01` | [`Sequence::id`] |
/// | `+0x05` | [`Sequence::start`] |
/// | `+0x09` | [`Sequence::end`] |
/// | `+0x0D` | [`Sequence::first_event`] |
/// | `+0x0E` | [`Sequence::last_event`] |
/// | `+0x0F` | [`Sequence::loop_offset`] |
/// | `+0x13` | [`Sequence::param`], never interpreted |
///
/// # The same record has a second name in this crate
///
/// [`crate::animation::fa1::Fa1Segment`] reads these same 23 bytes from the
/// other side — it is the *writer*'s view, from the `0x0BB9 → 0x0FA1`
/// expansion. The correspondence: `segment_type` is
/// [`Sequence::animation_file`], `hash` is [`Sequence::id`],
/// `phase_start`/`phase_end` are the **event** indices that bound a slice of the
/// `hdr+0x3C` table, and `loop_start_offset` is [`Sequence::loop_offset`].
///
/// **They also differ in signedness, deliberately.** `Fa1Segment` holds the
/// times as `u32` because the writer's time expansion validates them unsigned;
/// this type holds them as `i32` because every consumer compares them signed.
/// The bits are the same.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sequence {
    animation_file: u8,
    id: u32,
    start: i32,
    end: i32,
    first_event: u8,
    last_event: u8,
    loop_offset: u32,
    param: f32,
}

impl Sequence {
    /// `+0x00` — which animation file holds this sequence's keys. **1-based;
    /// `0` means this model's own.**
    ///
    /// A non-zero value indexes the additional animation models loaded from the
    /// `0x0FA8` path table, and this model's own tracks are **not** the ones to
    /// evaluate.
    ///
    /// `crate::animation::fa1::Fa1Segment::segment_type` carries the same
    /// byte.
    ///
    /// **Eden decodes no additional animation files**, so a caller that
    /// evaluates a sequence with a non-zero value here against *this*
    /// skeleton's tracks gets the wrong animation. [`Sequence::is_local`] is
    /// the guard, and `real_model_sequences.rs` counts how often it matters.
    #[must_use]
    pub fn animation_file(&self) -> u8 {
        self.animation_file
    }

    /// Whether this sequence's keys live in this model's own tracks.
    #[must_use]
    pub fn is_local(&self) -> bool {
        self.animation_file == 0
    }

    /// `+0x01` — the sequence's identity, and the key the table is **sorted
    /// by**.
    ///
    /// Sequences are looked up by binary search on this field, with a table of
    /// replacements on a miss. A binary search is only correct on a sorted
    /// array, so **sortedness is a format invariant** rather than an accident —
    /// [`Skeleton::sequences_are_sorted_by_id`] is the falsifiable form and the
    /// retail sweep checks it.
    ///
    /// This is **not** the 0-based position in this array, which is the other
    /// way to name a sequence.
    #[must_use]
    pub fn id(&self) -> u32 {
        self.id
    }

    /// `+0x05` — the first tick of the window, in units of 1/100000 s.
    #[must_use]
    pub fn start(&self) -> i32 {
        self.start
    }

    /// `+0x09` — one past the last tick of the window.
    #[must_use]
    pub fn end(&self) -> i32 {
        self.end
    }

    /// `end - start`, in ticks, saturating rather than wrapping.
    ///
    /// Converts to seconds with `1e-5`.
    #[must_use]
    pub fn duration_ticks(&self) -> i32 {
        self.end.saturating_sub(self.start)
    }

    /// `+0x0F` — how far into the window the repeating part begins.
    ///
    /// **An INTRO rather than a loop start offset** — two readings with the same
    /// two numbers and different behaviour. With `loopPoint = start +
    /// loop_offset` and `span = end - loopPoint`, time wraps as
    /// `t = loopPoint + (t - loopPoint) % span`. **The modulo is relative to
    /// `loopPoint`, not to `start`**, so once time has passed `loopPoint` it can
    /// never fall back below it: `[start, loopPoint)` plays exactly once and
    /// `[loopPoint, end)` repeats forever.
    ///
    /// A loop-start *offset* would have wrapped relative to `start` and
    /// replayed the head every cycle. It does not.
    #[must_use]
    pub fn loop_offset(&self) -> u32 {
        self.loop_offset
    }

    /// `start + loop_offset` — the first tick of the repeating part, saturating.
    #[must_use]
    pub fn loop_point(&self) -> i32 {
        self.start
            .saturating_add(i32::try_from(self.loop_offset).unwrap_or(i32::MAX))
    }

    /// `+0x0D` — index of this sequence's first event in the `hdr+0x3C`
    /// table.
    ///
    /// An index into the `hdr+0x3C` structure-of-arrays table: a sequence owns
    /// the half-open event slice `[first, last)`. `Fa1Segment` calls these
    /// `phase_start`/`phase_end`.
    #[must_use]
    pub fn first_event(&self) -> u8 {
        self.first_event
    }

    /// `+0x0E` — one past this sequence's last event index.
    #[must_use]
    pub fn last_event(&self) -> u8 {
        self.last_event
    }

    /// `+0x13` — Eden does not interpret it.
    ///
    /// Read as an `f32` because the bloat reads its source (`+0x0E` of the
    /// compressed record) as one; the bytes are carried so a later reading can
    /// name them, and nothing here acts on the value.
    #[must_use]
    pub fn param(&self) -> f32 {
        self.param
    }

    /// Whether the window selects no keys at all.
    ///
    /// `end == start` must be tested before a loop span is computed, or a
    /// zero-length window divides by zero.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.end == self.start
    }
}

/// Whether a skeleton's sequence table could be located, and what stopped the
/// walk when it could not.
///
/// **This is a real distinction and not a convenience.** The count is always
/// known — it is a header field ([`Skeleton::sequence_count`]) — while the
/// records are only reachable when the walk got past every table in front of
/// them. Returning an empty slice for "not located" would have conflated a
/// model with no sequences, which is refused.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SequenceTable<'a> {
    /// Located and decoded, one entry per [`Skeleton::sequence_count`].
    Decoded(&'a [Sequence]),
    /// The walk stopped at a table in front of the sequences whose on-disk
    /// record size this module does not know, so their position is unknown.
    ///
    /// No table in front of the sequences is unsized, so this is kept for the
    /// API and for a future table, not because any retail skeleton reaches it.
    Unreachable {
        /// The table the walk stopped at.
        blocked_by: Table,
    },
}

/// Where the payload walk ended up.
///
/// The transform array is everything this module needs, but the walk
/// continues past it because the transform blob's size formula is blind to
/// the track *order* and would parse a wrong order silently. Landing exactly on
/// the end of the chunk is the check, made against retail bytes by
/// `tests/real_model_skeleton.rs`.
///
/// **The walk stops at the first table this module does not walk** — see
/// [`PayloadEnd::Unsized`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PayloadEnd {
    /// Every table was walked and the cursor landed exactly on the end of
    /// the chunk. The strongest structural evidence the format map is right.
    Exact,
    /// Every table was walked and `unread` bytes were left over. Not an
    /// error — an unexplained remainder is a finding rather than a failure.
    /// **No retail chunk does this.**
    Trailing {
        /// Bytes between where the walk ended and the end of the chunk.
        unread: usize,
    },
    /// The walk stopped at the first non-empty table after the sequences,
    /// which this module does not walk: each of their records is a fixed head
    /// plus `key_count` keys ([`Table::Tables08`], [`Table::Table52`]), walked by
    /// the animation merge. None of this touches the bone parse.
    Unsized {
        /// The first table the walk could not size.
        table: Table,
        /// Bytes left in the chunk at that point.
        remaining: usize,
    },
}

/// The `0x58`-byte header, decoded. Private: twelve of these fields have known
/// sizes and unknown meanings, and exposing them under invented names is how a
/// guess becomes an API.
#[derive(Clone, Copy, Debug)]
struct Header {
    flags: u32,
    lod_bands: u32,
    sequences: u32,
    transforms: u32,
    final_stack_depth: u8,
    action_points: u32,
    table_at_38: u32,
    events: u16,
    pairs: u16,
    raw_wide: u32,
    raw_narrow: u32,
    variable: u32,
    table_at_52: u16,
    /// `+0x1C`: the skeleton class flags.
    class_flags: u32,
    /// `+0x24`: the preferred link point.
    link_point: u32,
    /// `+0x28`: the preferred link scale.
    link_scale: f32,
    records_08: [u32; 5],
}

impl Header {
    /// Reads the fixed `0x58` bytes. Every field is read in file order so the
    /// offsets can be checked by eye.
    fn read(chunk: &[u8]) -> Result<Self, SkeletonError> {
        let e = in_table(Table::Header);
        let mut c = Cursor::new(chunk);

        let version = c.u32_le().map_err(e)?; // +0x00
        if version != SKELETON_VERSION {
            return Err(SkeletonError::Version {
                found: version,
                expected: SKELETON_VERSION,
            });
        }
        c.skip(4).map_err(e)?; // +0x04, read by nothing
        let flags = c.u32_le().map_err(e)?; // +0x08
        c.skip(8).map_err(e)?; // +0x0C, +0x10
        let lod_bands = c.u32_le().map_err(e)?; // +0x14
        let sequences = c.u32_le().map_err(e)?; // +0x18
        let class_flags = c.u32_le().map_err(e)?; // +0x1C
        c.skip(4).map_err(e)?; // +0x20 f32
        let link_point = c.u32_le().map_err(e)?; // +0x24
        let link_scale = c.f32_le().map_err(e)?; // +0x28
        let transforms = c.u32_le().map_err(e)?; // +0x2C
        let stack = c.u32_le().map_err(e)?; // +0x30, low byte
        let action_points = c.u32_le().map_err(e)?; // +0x34
        let table_at_38 = c.u32_le().map_err(e)?; // +0x38
        let events = c.u16_le().map_err(e)?; // +0x3C
        let pairs = c.u16_le().map_err(e)?; // +0x3E
        let raw_wide = c.u32_le().map_err(e)?; // +0x40
        let raw_narrow = c.u32_le().map_err(e)?; // +0x44
        let variable = c.u32_le().map_err(e)?; // +0x48
        c.skip(4).map_err(e)?; // +0x4C, read by nothing
        let records_08_50 = c.u16_le().map_err(e)?; // +0x50
        let table_at_52 = c.u16_le().map_err(e)?; // +0x52
        let at_54 = c.u8().map_err(e)?; // +0x54
        let at_55 = c.u8().map_err(e)?; // +0x55
        let at_56 = c.u8().map_err(e)?; // +0x56
        let at_57 = c.u8().map_err(e)?; // +0x57

        debug_assert_eq!(c.position(), SKELETON_HEADER_LEN);

        if sequences == 0 {
            return Err(SkeletonError::NoSequences);
        }

        Ok(Self {
            flags,
            lod_bands,
            sequences,
            transforms,
            final_stack_depth: u8::try_from(stack & 0xFF).unwrap_or(0),
            action_points,
            table_at_38,
            events,
            pairs,
            raw_wide,
            raw_narrow,
            variable,
            table_at_52,
            class_flags,
            link_point,
            link_scale,
            records_08: [
                u32::from(records_08_50),
                u32::from(at_54),
                u32::from(at_55),
                u32::from(at_56),
                u32::from(at_57),
            ],
        })
    }
}

/// One model's skeleton: the bone array, and the header fields a consumer of
/// it needs.
///
/// Borrows the chunk it was parsed from — the keyframe tracks are `&[u8]`
/// views into the caller's buffer and only the fixed transform records are
/// decoded and owned, the same split [`super::Geoset`] uses and for the same
/// reason.
///
/// A [`SkeletonData`] holds one parse owned; its [`SkeletonData::skeleton`]
/// is this type again, borrowing the decoded tables instead of reading again
/// them.
#[derive(Clone, PartialEq, Debug)]
pub struct Skeleton<'a> {
    flags: u32,
    sequence_count: u32,
    action_point_count: u32,
    action_points: Cow<'a, [ActionPoint]>,
    lod_band_count: u32,
    event_count: u16,
    final_stack_depth: u8,
    transforms: TransformList<'a>,
    sequences: Option<Cow<'a, [Sequence]>>,
    payload_end: PayloadEnd,
    vis_track_count: u32,
    vis_track_bytes: &'a [u8],
    /// The `hdr+0x3C` event table's two arrays: `u32 raw[n]`, `u8 tag[n]`.
    event_raw: &'a [u8],
    event_tags: &'a [u8],
    /// The second sound table: `hdr+0x44` records of
    /// [`SOUND_EXTRA_LEN`](crate::animation::sounds::SOUND_EXTRA_LEN) bytes
    /// ([`Skeleton::sound_extras`]); empty when the walk cannot reach it.
    sound_extras: &'a [u8],
    /// The first sound table: `hdr+0x40` `u32` sequence indices, then
    /// as many [`PLACED_SOUND_RECORD_LEN`]-byte records
    /// ([`Skeleton::placed_sounds`]); empty when the walk cannot reach it.
    placed_sounds: &'a [u8],
    /// The `hdr+0x52` table, the sequence deformers
    /// ([`Skeleton::deformers`]); empty when the walk cannot reach it.
    deformers: &'a [u8],
    /// Header `+0x1C` ([`Skeleton::class_flags`]).
    class_flags: u32,
    /// Header `+0x24` ([`Skeleton::preferred_link_point`]).
    preferred_link_point: u32,
    /// Header `+0x28` ([`Skeleton::preferred_link_scale`]).
    preferred_link_scale: f32,
    /// [`Skeleton::parents`] decoded once at parse
    /// (`None` when the decode fails: [`Skeleton::parents`] then decodes
    /// again and returns its error), so a pose reads it without a walk.
    parent_table: Option<Cow<'a, [Option<u32>]>>,
}

/// One placed-sound record after the index run: `u32 time`,
/// `u32 name index`, `u32 word`, `i16 × 3` position.
pub const PLACED_SOUND_RECORD_LEN: usize = 0x12;

/// One placed sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedSound {
    /// The sequence index it plays in.
    pub sequence: u32,
    /// Ticks after the sequence window's start.
    pub time: i32,
    /// Its name's index into the `0x0FA6` string table.
    pub name: u32,
    /// `+8`: a `float` passed on when the sound is played.
    pub param: f32,
    /// `+0xC`: the model-space position, `(f32)(i16)` each.
    pub position: [f32; 3],
}

/// Placed-sound record `k` of `records`, filed under `sequence`; `None` when
/// the bytes end before it does.
fn placed_sound_record(records: &[u8], k: usize, sequence: u32) -> Option<PlacedSound> {
    let at = k.checked_mul(PLACED_SOUND_RECORD_LEN)?;
    let r = records.get(at..at.checked_add(PLACED_SOUND_RECORD_LEN)?)?;
    let word = |at: usize| -> Option<[u8; 4]> { r.get(at..at.checked_add(4)?)?.try_into().ok() };
    let half = |at: usize| -> Option<f32> {
        Some(f32::from(i16::from_le_bytes(
            r.get(at..at.checked_add(2)?)?.try_into().ok()?,
        )))
    };
    Some(PlacedSound {
        sequence,
        time: i32::from_le_bytes(word(0)?),
        name: u32::from_le_bytes(word(4)?),
        param: f32::from_le_bytes(word(8)?),
        position: [half(0xc)?, half(0xe)?, half(0x10)?],
    })
}

/// An event value's unit: `raw * 1e-5` seconds.
const EVENT_SECONDS_PER_UNIT: f32 = 1e-5;

impl<'a> Skeleton<'a> {
    /// Decodes chunk [`SKELETON_CHUNK_ID`]'s payload, starting at its version
    /// word.
    ///
    /// `chunk` must be a `0x0FA1` chunk. A [`SOURCE_SKELETON_CHUNK_ID`] chunk
    /// is a **different format** and will often parse here without failing —
    /// the discrimination is the caller's chunk-id selection, and this
    /// function cannot make it.
    ///
    /// # Errors
    ///
    /// [`SkeletonError::Version`] for any leading word but
    /// [`SKELETON_VERSION`], [`SkeletonError::NoSequences`] for a zero sequence
    /// count, [`SkeletonError::LoneKey`] for a track declaring exactly
    /// one key, and [`SkeletonError::Truncated`] naming the table that ran
    /// out. Key *times* are not checked here; see
    /// [`Skeleton::check_key_times`].
    pub fn parse(chunk: &'a [u8]) -> Result<Self, SkeletonError> {
        let header = Header::read(chunk)?;
        let mut cur = Cursor::new(chunk);
        cur.skip(SKELETON_HEADER_LEN)
            .map_err(in_table(Table::Header))?;

        // The payload order, one cursor, no offsets anywhere.
        skip_table(&mut cur, header.lod_bands, LOD_BAND_LEN, Table::LodBands)?;
        let action_point_bytes = take_table(
            &mut cur,
            header.action_points,
            ACTION_POINT_LEN,
            Table::ActionPoints,
        )?;
        let action_points = action_point_bytes
            .as_chunks::<ACTION_POINT_LEN>()
            .0
            .iter()
            .map(|record| read_action_point(record))
            .collect::<Vec<_>>();

        // Two passes: the whole fixed array first,
        // then one variable blob per transform in transform order.
        let fixed = take_table(
            &mut cur,
            header.transforms,
            TRANSFORM_RECORD_LEN,
            Table::Transforms,
        )?;
        let count = usize::try_from(header.transforms).map_err(|_| SkeletonError::SizeOverflow)?;
        let mut transforms = Vec::with_capacity(count);
        for (index, record) in fixed
            .as_chunks::<TRANSFORM_RECORD_LEN>()
            .0
            .iter()
            .enumerate()
        {
            let index = u32::try_from(index).map_err(|_| SkeletonError::SizeOverflow)?;
            transforms.push(read_transform(record, &mut cur, index)?);
        }

        let mut sequences = None;
        let mut vis_track_bytes: &'a [u8] = &[];
        let mut events: (&'a [u8], &'a [u8]) = (&[], &[]);
        let mut sounds: (&'a [u8], &'a [u8]) = (&[], &[]);
        let mut deformers: &'a [u8] = &[];
        let payload_end = walk_tail(
            &mut cur,
            &header,
            &mut sequences,
            (&mut vis_track_bytes, &mut events),
            (&mut sounds, &mut deformers),
        )?;
        let (placed_sounds, sound_extras) = sounds;

        let mut skeleton = Self {
            flags: header.flags,
            sequence_count: header.sequences,
            action_point_count: header.action_points,
            action_points: Cow::Owned(action_points),
            lod_band_count: header.lod_bands,
            event_count: header.events,
            final_stack_depth: header.final_stack_depth,
            transforms: TransformList::parsed(transforms),
            sequences: sequences.map(Cow::Owned),
            payload_end,
            vis_track_count: header.table_at_38,
            vis_track_bytes,
            event_raw: events.0,
            event_tags: events.1,
            sound_extras,
            placed_sounds,
            deformers,
            class_flags: header.class_flags,
            preferred_link_point: header.link_point,
            preferred_link_scale: header.link_scale,
            parent_table: None,
        };
        skeleton.parent_table = skeleton.decode_parents().ok().map(Cow::Owned);
        Ok(skeleton)
    }

    /// The `hdr+0x44` records of 12 bytes after the deformers and the
    /// `hdr+0x40` placed sounds (22 bytes each):
    /// `{u32 name index into the 0x0FA6 table, u32, u32 token}`, searched by
    /// token. Empty when the walk cannot reach it.
    #[must_use]
    pub const fn sound_extras(&self) -> &'a [u8] {
        self.sound_extras
    }

    /// The model's class flags: header `+0x1C`. A linked child's `0x40` / `0x80` choose its
    /// placement.
    #[must_use]
    pub const fn class_flags(&self) -> u32 {
        self.class_flags
    }

    /// The model's preferred link point: header `+0x24` — the model attach point an effect model
    /// asks to be linked at; `0` for none.
    #[must_use]
    pub const fn preferred_link_point(&self) -> u32 {
        self.preferred_link_point
    }

    /// The model's preferred link scale before its `0.0 -> 1.0`: header `+0x28`
    /// as `f32` — the scale of a model linked to this one.
    #[must_use]
    pub const fn preferred_link_scale(&self) -> f32 {
        self.preferred_link_scale
    }

    /// The placed sounds of `sequence` (the index run is sorted by sequence then
    /// signed time) whose time is in `[from, to)`. Empty without the table.
    #[must_use]
    pub fn placed_sounds(&self, sequence: u32, from: i32, to: i32) -> Vec<PlacedSound> {
        let (indices, records) = self.placed_sound_table();
        let first = indices.partition_point(|&s| s < sequence);
        let mut out = Vec::new();
        for (k, &s) in indices.iter().enumerate().skip(first) {
            if s != sequence {
                break;
            }
            let Some(sound) = placed_sound_record(records, k, sequence) else {
                break;
            };
            // The records run in time order: the first at or past `to` ends
            // the scan.
            if sound.time >= to {
                break;
            }
            if sound.time >= from {
                out.push(sound);
            }
        }
        out
    }

    /// The model's ambient sounds: the placed-sound records whose sequence
    /// index is past the last sequence (the run at the end of the sorted
    /// index, walked back while an index is `>=` [`Self::sequence_count`]).
    /// Each starts, looping, when the model instance is created, at the
    /// record's position under the instance; no sequence clock plays them.
    /// Empty without the table.
    #[must_use]
    pub fn ambient_sounds(&self) -> Vec<PlacedSound> {
        let (indices, records) = self.placed_sound_table();
        let count = self.sequence_count();
        let run = indices.iter().rev().take_while(|&&s| s >= count).count();
        let first = indices.len().saturating_sub(run);
        indices
            .iter()
            .enumerate()
            .skip(first)
            .map_while(|(k, &s)| placed_sound_record(records, k, s))
            .collect()
    }

    /// The first sound table split: its `u32` sequence indices and the
    /// record bytes after them. Both empty without the table.
    fn placed_sound_table(&self) -> (Vec<u32>, &'a [u8]) {
        use crate::animation::sounds::PLACED_SOUND_LEN;
        let count = self
            .placed_sounds
            .len()
            .checked_div(PLACED_SOUND_LEN)
            .unwrap_or(0);
        let index_len = count.saturating_mul(size_of::<u32>());
        let (Some(index), Some(records)) = (
            self.placed_sounds.get(..index_len),
            self.placed_sounds.get(index_len..),
        ) else {
            return (Vec::new(), &[]);
        };
        let indices = index
            .as_chunks::<{ size_of::<u32>() }>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .collect();
        (indices, records)
    }

    /// The first event tagged `trigger` in sequence `index`'s slice
    /// `[first_event, last_event)`, as seconds after the sequence is installed
    /// (`raw * 1e-5`); `None` when there is none. Tags 2 and 6 are the
    /// footsteps.
    ///
    /// The value is relative to the install, not a window tick, and can lie
    /// below the window's start.
    #[must_use]
    pub fn sequence_trigger(&self, index: u32, trigger: u8) -> Option<f32> {
        let sequence = self.sequence(index)?;
        let (first, last) = (
            usize::from(sequence.first_event()),
            usize::from(sequence.last_event()),
        );
        (first..last)
            .find(|&k| self.event_tags.get(k) == Some(&trigger))
            .and_then(|k| {
                let at = k.checked_mul(4)?;
                let raw = self.event_raw.get(at..at.checked_add(4)?)?;
                let raw = i32::from_le_bytes(raw.try_into().ok()?);
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "the client's own (f32)(i32) cast"
                )]
                let seconds = raw as f32 * EVENT_SECONDS_PER_UNIT;
                Some(seconds)
            })
    }

    /// `hdr+0x38`: how many visibility tracks this skeleton authors.
    #[must_use]
    pub fn vis_track_count(&self) -> u32 {
        self.vis_track_count
    }

    /// The whole `hdr+0x38` visibility-track table, **borrowed and
    /// undecoded**: [`Skeleton::vis_track_count`] records of
    /// `{u32 gate, u32 key_count, u32 parity, i32 keys[key_count]}`. Its
    /// length was proved by the walk. Decode it with
    /// [`crate::animation::vis::VisTracks::parse`].
    #[must_use]
    pub fn vis_track_bytes(&self) -> &'a [u8] {
        self.vis_track_bytes
    }

    /// `hdr+0x08`, undecoded. Bit 0 is [`SKELETON_FLAG_COMPOSITED`].
    #[must_use]
    pub fn flags(&self) -> u32 {
        self.flags
    }

    /// Whether the **file** marks this skeleton composited.
    ///
    /// Load-bearing for the hierarchy-byte question: the combiner that rewrites
    /// the hierarchy byte runs only on skeletons carrying this bit, so a
    /// skeleton without it reaches the pose evaluator with the byte exactly
    /// as the file stores it.
    #[must_use]
    pub fn is_composited(&self) -> bool {
        self.flags & SKELETON_FLAG_COMPOSITED != 0
    }

    /// `hdr+0x18`. Always `>= 1` — a zero is [`SkeletonError::NoSequences`].
    #[must_use]
    pub fn sequence_count(&self) -> u32 {
        self.sequence_count
    }

    /// `hdr+0x34`. The records are decoded: [`Self::action_points`].
    #[must_use]
    pub fn action_point_count(&self) -> u32 {
        self.action_point_count
    }

    /// The decoded action-point definitions, in file order.
    ///
    /// **File order is the index**: element `i` here is point `i`.
    #[must_use]
    pub fn action_points(&self) -> &[ActionPoint] {
        &self.action_points
    }

    /// `hdr+0x3C`. How many entries the event table holds; its contents are
    /// read by [`Self::sequence_trigger`].
    ///
    /// It is the **bound on [`Sequence::first_event`] and
    /// [`Sequence::last_event`]**, which makes the reading of those two bytes
    /// checkable: `first <= last <= event_count` must hold on every retail
    /// sequence, and `real_model_sequences.rs` checks it. A `u8` bounds the
    /// table at 255 entries per model.
    #[must_use]
    pub fn event_count(&self) -> u16 {
        self.event_count
    }

    /// `hdr+0x14`. The bands are walked past, never decoded.
    #[must_use]
    pub fn lod_band_count(&self) -> u32 {
        self.lod_band_count
    }

    /// The low byte of `hdr+0x30`: the matrix-stack depth popped once, after the
    /// whole transform loop.
    ///
    /// Consumed straight from the file. It is the tail constraint on the
    /// pop-count reading of [`HierarchyByte`], which is what makes
    /// [`Skeleton::reads_as_pop_counts`] a real test rather than a formality.
    #[must_use]
    pub fn final_stack_depth(&self) -> u8 {
        self.final_stack_depth
    }

    /// The bones, in file order.
    #[must_use]
    pub fn transforms(&self) -> &[Transform<'a>] {
        &self.transforms
    }

    /// Where the payload walk ended. See [`PayloadEnd`].
    #[must_use]
    pub fn payload_end(&self) -> PayloadEnd {
        self.payload_end
    }

    /// The sequence table, or what stopped the walk short of it.
    ///
    /// One [`Sequence`] per [`Skeleton::sequence_count`] when decoded. The
    /// index a caller holds is a plain 0-based position in this slice, not a
    /// [`Sequence::id`]. Conflating the two silently plays the wrong animation.
    #[must_use]
    pub fn sequence_table(&self) -> SequenceTable<'_> {
        match (&self.sequences, self.payload_end) {
            (Some(s), _) => SequenceTable::Decoded(s),
            (None, PayloadEnd::Unsized { table, .. }) => {
                SequenceTable::Unreachable { blocked_by: table }
            }
            // `walk_tail` sets the sequences on every path that does not
            // return `Unsized`, so this is unreachable; naming the table it
            // stopped at is still the honest answer if that changes.
            (None, _) => SequenceTable::Unreachable {
                blocked_by: Table::Sequences,
            },
        }
    }

    /// The sequence at a 0-based index, or `None` when the index is out of
    /// range or the table could not be located.
    ///
    /// An out-of-range index returns `None` and lets the caller decide;
    /// substituting sequence `0` silently is how a wrong animation ships.
    #[must_use]
    pub fn sequence(&self, index: u32) -> Option<&Sequence> {
        let index = usize::try_from(index).ok()?;
        match self.sequence_table() {
            SequenceTable::Decoded(s) => s.get(index),
            SequenceTable::Unreachable { .. } => None,
        }
    }

    /// Whether the sequence table is sorted by [`Sequence::id`], as the lookup
    /// by id requires.
    ///
    /// `true` for a table that
    /// could not be located, which is vacuous and stated because a silent
    /// `false` there would read as a refutation.
    #[must_use]
    pub fn sequences_are_sorted_by_id(&self) -> bool {
        match self.sequence_table() {
            SequenceTable::Decoded(s) => s.windows(2).all(|w| match w {
                [a, b] => a.id <= b.id,
                _ => true,
            }),
            SequenceTable::Unreachable { .. } => true,
        }
    }

    /// Whether **no** transform carries a keyframe.
    ///
    /// Every local transform is then `T(rest) · T(-rest)` = identity, so every
    /// palette slot is the model's own world matrix and the geoset's vertices
    /// are already in bind space. A static render of such a model needs no
    /// skeleton evaluation at all — and needs nothing from this module beyond
    /// this predicate.
    ///
    /// True for a skeleton with zero transforms, which is the vacuous case
    /// and is also correct: there is nothing to pose.
    #[must_use]
    pub fn is_bind_pose(&self) -> bool {
        self.transforms.iter().all(Transform::is_keyless)
    }

    /// How many transforms carry [`TRANSFORM_FLAG_ANCESTOR_ONLY`].
    #[must_use]
    pub fn ancestor_only_count(&self) -> u32 {
        u32::try_from(
            self.transforms
                .iter()
                .filter(|t| t.is_ancestor_only())
                .count(),
        )
        .unwrap_or(u32::MAX)
    }

    /// How many palette slots the skeleton produces: transforms with bit 28
    /// clear.
    ///
    /// **This, not the transform count, is the space
    /// [`super::TransformId`] indexes**.
    #[must_use]
    pub fn palette_len(&self) -> u32 {
        u32::try_from(
            self.transforms
                .iter()
                .filter(|t| !t.is_ancestor_only())
                .count(),
        )
        .unwrap_or(u32::MAX)
    }

    /// The palette slot transform `index` occupies, or `None` when it is
    /// ancestor-only or out of range.
    ///
    /// The slot is the running count of transforms whose bit 28 is clear, not
    /// the transform index.
    #[must_use]
    pub fn palette_slot(&self, index: u32) -> Option<u32> {
        let index = usize::try_from(index).ok()?;
        let before = self.transforms.get(..index)?;
        if self.transforms.get(index)?.is_ancestor_only() {
            return None;
        }
        u32::try_from(before.iter().filter(|t| !t.is_ancestor_only()).count()).ok()
    }

    /// Whether every hierarchy byte reads as a valid 1-based parent index.
    ///
    /// The hierarchy byte's first falsifiable predicate: `byte[0] == 0` and
    /// `byte[i] - 1 < i` for every `i`. Both fall out of requiring the
    /// parent to precede the child, which also makes cycles impossible and
    /// lets `world[i] = world[parent[i]] · local[i]` be a single forward
    /// pass with no matrix stack.
    #[must_use]
    pub fn reads_as_parent_tree(&self) -> bool {
        self.first_bad_parent().is_none()
    }

    /// Whether the hierarchy bytes read as a valid pop-count depth-first
    /// walk.
    ///
    /// The hierarchy byte's second falsifiable predicate, as generous to the
    /// pop-count reading as can be: at every transform `popCount <= depth`, and
    /// after the loop `depth >= final_stack_depth`. Nothing stronger is
    /// demanded, so a `false` here is a refutation rather than a tightness
    /// artefact.
    #[must_use]
    pub fn reads_as_pop_counts(&self) -> bool {
        let mut depth: u32 = 0;
        for t in self.transforms.iter() {
            let pop = t.hierarchy_byte().as_pop_count();
            if pop > depth {
                return false;
            }
            depth = depth.saturating_sub(pop).saturating_add(1);
        }
        depth >= u32::from(self.final_stack_depth)
    }

    /// Which reading this skeleton's hierarchy bytes carry.
    ///
    /// Assumed: [`SKELETON_FLAG_COMPOSITED`] is the discriminator (see
    /// [`HierarchyByte`]). Nothing else in this module
    /// depends on it; [`Skeleton::parents`] is the one consumer.
    #[must_use]
    pub fn hierarchy_encoding(&self) -> HierarchyEncoding {
        if self.is_composited() {
            HierarchyEncoding::ParentIds
        } else {
            HierarchyEncoding::PopCounts
        }
    }

    /// The parent of every transform. `None` is a root.
    ///
    /// Decodes the hierarchy bytes under [`Skeleton::hierarchy_encoding`].
    /// A pop-count skeleton is resolved by replaying the matrix stack: pop
    /// `byte` ancestors, take the new
    /// top as the parent, push this transform. Both encodings produce the
    /// same shape — a parent index that always **precedes** its child — so a
    /// consumer never has to know which one the file used, and
    /// `world[i] = world[parent[i]] · local[i]` is a single forward pass with
    /// no stack.
    ///
    /// # Errors
    ///
    /// [`SkeletonError::NotAParentTree`] or
    /// [`SkeletonError::NotAPopCountWalk`], naming the first byte that
    /// contradicts the encoding. That is the honest outcome for a byte whose
    /// meaning is assumed — a file that contradicts the reading gets an error
    /// and never a fabricated tree. No retail skeleton takes either path.
    pub fn parents(&self) -> Result<Vec<Option<u32>>, SkeletonError> {
        self.parents_ref().map(Cow::into_owned)
    }

    /// [`Skeleton::parents`] without a copy: the table decoded at parse,
    /// lent (a pose read it every frame).
    ///
    /// # Errors
    ///
    /// As [`Skeleton::parents`].
    pub fn parents_ref(&self) -> Result<Cow<'_, [Option<u32>]>, SkeletonError> {
        match self.parent_table.as_deref() {
            Some(table) => Ok(Cow::Borrowed(table)),
            None => self.decode_parents().map(Cow::Owned),
        }
    }

    /// The hierarchy decode behind [`Skeleton::parents`].
    fn decode_parents(&self) -> Result<Vec<Option<u32>>, SkeletonError> {
        match self.hierarchy_encoding() {
            HierarchyEncoding::ParentIds => {
                if let Some((index, byte)) = self.first_bad_parent() {
                    return Err(SkeletonError::NotAParentTree { index, byte });
                }
                Ok(self
                    .transforms
                    .iter()
                    .map(|t| t.hierarchy_byte().as_parent())
                    .collect())
            }
            HierarchyEncoding::PopCounts => {
                let mut stack: Vec<u32> = Vec::with_capacity(self.transforms.len());
                let mut out = Vec::with_capacity(self.transforms.len());
                for (index, t) in self.transforms.iter().enumerate() {
                    let index = u32::try_from(index).map_err(|_| SkeletonError::SizeOverflow)?;
                    let byte = t.hierarchy_byte();
                    let depth = u32::try_from(stack.len()).unwrap_or(u32::MAX);
                    if byte.as_pop_count() > depth {
                        return Err(SkeletonError::NotAPopCountWalk {
                            index,
                            byte: byte.raw(),
                            depth,
                        });
                    }
                    stack.truncate(stack.len().saturating_sub(byte.as_pop_count() as usize));
                    out.push(stack.last().copied());
                    stack.push(index);
                }
                Ok(out)
            }
        }
    }

    /// Checks every keyframe track's times are strictly increasing.
    ///
    /// Not run at parse time, because it is `O(keys)` over the borrowed
    /// blobs this parser exists to avoid touching — the same split
    /// [`super::Geoset::check_group_indices`] makes.
    ///
    /// **This is a diagnostic, not a gate, and the retail archive is why.**
    /// Retail tracks do repeat a time (none goes backwards), so what actually
    /// holds on disk is *non-decreasing*, and rejecting a skeleton on this would
    /// discard shipped models. Eden reports it and parses the model.
    ///
    /// # Errors
    ///
    /// [`SkeletonError::KeyTimesNotIncreasing`], naming the transform, the
    /// track and the first key that did not advance.
    pub fn check_key_times(&self) -> Result<(), SkeletonError> {
        for (index, t) in self.transforms.iter().enumerate() {
            let index = u32::try_from(index).map_err(|_| SkeletonError::SizeOverflow)?;
            let bad = t
                .position()
                .first_non_increasing_key()
                .map(|k| (Track::Position, k))
                .or_else(|| {
                    t.rotation()
                        .first_non_increasing_key()
                        .map(|k| (Track::Rotation, k))
                })
                .or_else(|| {
                    t.scale()
                        .first_non_increasing_key()
                        .map(|k| (Track::Scale, k))
                });
            if let Some((track, key)) = bad {
                return Err(SkeletonError::KeyTimesNotIncreasing { index, track, key });
            }
        }
        Ok(())
    }

    /// The first transform whose hierarchy byte cannot be a parent index,
    /// with the byte.
    fn first_bad_parent(&self) -> Option<(u32, u8)> {
        for (index, t) in self.transforms.iter().enumerate() {
            let byte = t.hierarchy_byte();
            if let Some(parent) = byte.as_parent() {
                let index = u32::try_from(index).unwrap_or(u32::MAX);
                if parent >= index {
                    return Some((index, byte.raw()));
                }
            }
        }
        None
    }
}

/// Reads one `0x10`-byte record and the keyframe blob that belongs to it.
///
/// The record is a fixed-size slice out of the already-bounded fixed array,
/// so its four reads cannot fail; the blob comes from `cur`, which is where
/// the bounds actually bite.
fn read_transform<'a>(
    record: &[u8],
    cur: &mut Cursor<'a>,
    index: u32,
) -> Result<Transform<'a>, SkeletonError> {
    let e = in_table(Table::Transforms);
    let mut r = Cursor::new(record);
    let rest = [
        r.f32_le().map_err(e)?,
        r.f32_le().map_err(e)?,
        r.f32_le().map_err(e)?,
    ];
    let flags = r.u32_le().map_err(e)?;

    // The 6-byte blob header, then the three tracks. Bounded per transform --
    // the aggregate over a whole skeleton can
    // overflow a 32-bit sum while every individual step is fine.
    let t = in_table(Table::TransformTracks);
    let n0 = cur.u16_le().map_err(t)?;
    let n1 = cur.u16_le().map_err(t)?;
    let n2 = cur.u16_le().map_err(t)?;

    for (count, track) in [
        (n0, Track::Position),
        (n1, Track::Rotation),
        (n2, Track::Scale),
    ] {
        if count == 1 {
            return Err(SkeletonError::LoneKey { index, track });
        }
    }

    // `n1 * 20 + (n0 + n2) * 16`, in `u64` so three `u16` counts cannot wrap
    // before they are bounded against the buffer.
    let bytes = u64::from(n0)
        .checked_mul(16)
        .and_then(|a| a.checked_add(u64::from(n1).checked_mul(20)?))
        .and_then(|a| a.checked_add(u64::from(n2).checked_mul(16)?))
        .ok_or(SkeletonError::SizeOverflow)?;
    let bytes = usize::try_from(bytes).map_err(|_| SkeletonError::SizeOverflow)?;
    cur.bounded_count(bytes, 1).map_err(t)?;
    let tracks = cur.take(bytes).map_err(t)?;

    Ok(Transform {
        rest,
        flags,
        counts: [n0, n1, n2],
        tracks,
    })
}

/// Walks every table after the transform blobs whose record size is known,
/// reporting where it landed.
///
/// Nothing in this module reads these tables. They are walked because the
/// transform blob's size formula is order-blind and a
/// walk that lands exactly on the end of the chunk is the only structural
/// check on it the format allows.
///
/// The visibility tracks, the event table and the sequences are walked; the
/// deformers and sounds are read on a copy; the walk stops at the first
/// other non-empty table, which nothing here reads. See
/// [`PayloadEnd::Unsized`].
fn walk_tail<'a>(
    cur: &mut Cursor<'a>,
    header: &Header,
    sequences: &mut Option<Vec<Sequence>>,
    (vis_tracks, events): (&mut &'a [u8], &mut (&'a [u8], &'a [u8])),
    (sounds, deformers): (&mut (&'a [u8], &'a [u8]), &mut &'a [u8]),
) -> Result<PayloadEnd, SkeletonError> {
    // `hdr+0x38` comes first in payload order: the visibility tracks, a
    // 12-byte head plus `key_count` `i32` keys each (`Table::Table38`).
    *vis_tracks = take_vis_tracks(cur, header.table_at_38)?;

    // The event table is a structure of arrays -- `u32 raw[n]` immediately
    // followed by `u8 tag[n]` -- and a naive stride-5 record reader produces
    // garbage values *and* garbage tags without failing.
    let raw = take_table(cur, u32::from(header.events), 4, Table::Events)?;
    let tags = take_table(cur, u32::from(header.events), 1, Table::Events)?;
    *events = (raw, tags);

    // Decoded rather than skipped: this is the table a `sequence_index` names.
    let records = take_table(cur, header.sequences, SEQUENCE_RECORD_LEN, Table::Sequences)?;
    // `records.len()` is `count * SEQUENCE_RECORD_LEN` by construction, so the
    // division is exact and the stride is a non-zero constant.
    #[allow(clippy::integer_division)]
    let mut decoded = Vec::with_capacity(records.len() / SEQUENCE_RECORD_LEN);
    for record in records.as_chunks::<SEQUENCE_RECORD_LEN>().0 {
        decoded.push(read_sequence(record)?);
    }
    *sequences = Some(decoded);
    // Read on a copy: the walk below still stops at the first table it
    // cannot size, as before.
    *sounds = sounds_at(cur.clone(), header).unwrap_or_default();
    *deformers = deformer_table(&mut cur.clone(), header.table_at_52).unwrap_or_default();

    for (count, table) in [
        (u32::from(header.table_at_52), Table::Table52),
        (header.raw_wide, Table::RawBlob),
        (header.raw_narrow, Table::RawBlob),
        (header.variable, Table::VariableRecords),
        (header.records_08[0], Table::Tables08),
        (header.records_08[1], Table::Tables08),
        (header.records_08[2], Table::Tables08),
        (header.records_08[3], Table::Tables08),
        (header.records_08[4], Table::Tables08),
        (u32::from(header.pairs), Table::Pairs),
    ] {
        if count != 0 {
            return Ok(PayloadEnd::Unsized {
                table,
                remaining: cur.remaining(),
            });
        }
    }

    Ok(if cur.is_empty() {
        PayloadEnd::Exact
    } else {
        PayloadEnd::Trailing {
            unread: cur.remaining(),
        }
    })
}

/// The sound tables after the sequences, past the deformers (`hdr+0x52`
/// records, each a 16-byte head and its `u32` keys):
/// the placed sounds (`hdr+0x40` × 22) and the `hdr+0x44` × 12 bytes. `None`
/// when any of it runs off the chunk.
fn sounds_at<'a>(mut cur: Cursor<'a>, header: &Header) -> Option<(&'a [u8], &'a [u8])> {
    use crate::animation::sounds::{PLACED_SOUND_LEN, SOUND_EXTRA_LEN};
    deformer_table(&mut cur, header.table_at_52)?;
    let placed = cur
        .bounded_count(usize::try_from(header.raw_wide).ok()?, PLACED_SOUND_LEN)
        .ok()?;
    let placed = cur.take(placed.checked_mul(PLACED_SOUND_LEN)?).ok()?;
    let extras = cur
        .bounded_count(usize::try_from(header.raw_narrow).ok()?, SOUND_EXTRA_LEN)
        .ok()?;
    Some((placed, cur.take(extras.checked_mul(SOUND_EXTRA_LEN)?).ok()?))
}

/// The `hdr+0x52` deformer table at `cur`, `count` records of a 16-byte
/// head (`DEFORMER_HEAD_LEN`) and its `u32` keys (the count at `+0x0C`),
/// taken whole; `None` when a record runs off the chunk.
fn deformer_table<'a>(cur: &mut Cursor<'a>, count: u16) -> Option<&'a [u8]> {
    use crate::animation::sounds::{DEFORMER_HEAD_LEN, DEFORMER_KEY_COUNT_AT, DEFORMER_KEY_LEN};
    let mut start = cur.clone();
    let before = cur.remaining();
    for _ in 0..count {
        let head = cur.take(DEFORMER_HEAD_LEN).ok()?;
        let keys = head
            .get(DEFORMER_KEY_COUNT_AT..DEFORMER_KEY_COUNT_AT.checked_add(4)?)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)?;
        let keys = cur
            .bounded_count(usize::try_from(keys).ok()?, DEFORMER_KEY_LEN)
            .ok()?;
        cur.skip(keys.checked_mul(DEFORMER_KEY_LEN)?).ok()?;
    }
    let len = before.checked_sub(cur.remaining())?;
    start.take(len).ok()
}

/// Bytes of a visibility-track record's fixed head: `gate`, `key_count`,
/// `parity`, each `u32`.
pub const VIS_TRACK_HEAD_LEN: usize = 0x0c;

/// Walks the `hdr+0x38` table and returns it whole, borrowed.
///
/// Each record is [`VIS_TRACK_HEAD_LEN`] bytes then `key_count * 4`; the count
/// at `+4` is bounded against the bytes left before it sizes anything, per
/// record.
fn take_vis_tracks<'a>(cur: &mut Cursor<'a>, count: u32) -> Result<&'a [u8], SkeletonError> {
    let e = in_table(Table::Table38);
    let start = cur.position();
    let n = usize::try_from(count).map_err(|_| SkeletonError::SizeOverflow)?;
    let _ = cur.bounded_count(n, VIS_TRACK_HEAD_LEN).map_err(e)?;
    for _ in 0..n {
        let head = cur.take(VIS_TRACK_HEAD_LEN).map_err(e)?;
        let key_count = head
            .get(4..8)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
            .ok_or(SkeletonError::SizeOverflow)?;
        let keys = usize::try_from(key_count)
            .ok()
            .and_then(|k| k.checked_mul(4))
            .ok_or(SkeletonError::SizeOverflow)?;
        cur.skip(keys).map_err(e)?;
    }
    let len = cur.position().saturating_sub(start);
    let mut table = cur.window(start, len).map_err(e)?;
    table.take(len).map_err(e)
}

/// Reads one `0x17`-byte sequence record.
///
/// The slice is a fixed-size chunk out of an already-bounded table, so none of
/// the eight reads can fail; the `Result` is kept so a future field with its
/// own validation has somewhere to fail.
fn read_sequence(record: &[u8]) -> Result<Sequence, SkeletonError> {
    let e = in_table(Table::Sequences);
    let mut r = Cursor::new(record);
    Ok(Sequence {
        animation_file: r.u8().map_err(e)?,
        id: r.u32_le().map_err(e)?,
        // Signed, because every consumer compares them signed. See
        // `Sequence`'s docs on why this deliberately differs from
        // `Fa1Segment`'s `u32`.
        start: r.u32_le().map_err(e)?.cast_signed(),
        end: r.u32_le().map_err(e)?.cast_signed(),
        first_event: r.u8().map_err(e)?,
        last_event: r.u8().map_err(e)?,
        loop_offset: r.u32_le().map_err(e)?,
        param: r.f32_le().map_err(e)?,
    })
}

/// Bounds `count * stride` against the bytes remaining, then advances past
/// them. The bound comes first, always: a wire-supplied count never sizes
/// anything before [`eden_core::Cursor::bounded_count`] has seen it.
fn skip_table(
    cur: &mut Cursor<'_>,
    count: u32,
    stride: usize,
    table: Table,
) -> Result<(), SkeletonError> {
    let bytes = bound(cur, count, stride, table)?;
    cur.skip(bytes).map_err(in_table(table))
}

/// As [`skip_table`], but borrows the bytes instead of discarding them.
fn take_table<'a>(
    cur: &mut Cursor<'a>,
    count: u32,
    stride: usize,
    table: Table,
) -> Result<&'a [u8], SkeletonError> {
    let bytes = bound(cur, count, stride, table)?;
    cur.take(bytes).map_err(in_table(table))
}

/// One [`ACTION_POINT_LEN`] record. Infallible: the slice is exactly one stride,
/// which `chunks_exact` guarantees, and every byte of it is accounted for.
fn read_action_point(record: &[u8]) -> ActionPoint {
    let u32_at = |at: usize| {
        let mut word = [0_u8; 4];
        if let Some(src) = at.checked_add(4).and_then(|end| record.get(at..end)) {
            word.copy_from_slice(src);
        }
        u32::from_le_bytes(word)
    };
    let f32_at = |at: usize| f32::from_bits(u32_at(at));
    let mut trailing = [0_u8; 8];
    if let Some(src) = record.get(0x10..0x18) {
        trailing.copy_from_slice(src);
    }
    ActionPoint {
        id: u32_at(0),
        position: [f32_at(4), f32_at(8), f32_at(0xc)],
        trailing,
    }
}

/// `count * stride`, once the cursor has agreed it fits.
fn bound(
    cur: &Cursor<'_>,
    count: u32,
    stride: usize,
    table: Table,
) -> Result<usize, SkeletonError> {
    let count = usize::try_from(count).map_err(|_| SkeletonError::SizeOverflow)?;
    let count = cur.bounded_count(count, stride).map_err(in_table(table))?;
    count.checked_mul(stride).ok_or(SkeletonError::SizeOverflow)
}

#[cfg(test)]
pub(crate) mod tests;
