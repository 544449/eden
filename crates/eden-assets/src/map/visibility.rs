//! The three visibility map chunks: `Sight` (17), `VisData` (20) and
//! `Occluders` (21).
//!
//! They share a module, but are **not** one system. They share no magic
//! convention, no version, no coordinate packing, and not even the same
//! sub-record framing. Two of the three names are actively misleading:
//!
//! | Chunk | What it actually is | Bound to |
//! |---|---|---|
//! | [`SightChunk`] (17) | an **instanced convex-hull ray-cast structure** with its own 2-D k-d tree — line of sight, **not** a PVS and not an occlusion set | Props (most instances sit on a Props position) |
//! | [`VisDataChunk`] (20) | a **quantised, run-length-encoded height field** | Terrain (its grid **is** the 32x32-block grid) |
//! | [`OccludersChunk`] (21) | a flat list of polygons; every retail record is a **vertical wall quad** | nothing |
//!
//! In retail data only the stage-2 copy of a map carries content: every map has
//! Sight there (the stage-1 twins hold an identical 9-byte empty stub), many
//! have `VisData`, and only a few maps carry an occluder at all.
//!
//! Chunk 20 is not a PVS.
//!
//! # Framing: the sub-record header differs per chunk
//!
//! There are two framings: `u8 tag` + `u32 size`, or a **bare `u8` tag with no
//! size field at all**.
//!
//! | Chunk | Sub-record framing |
//! |---|---|
//! | 17 Sight | `u8 tag` + `u32 size` + payload — `sight_record` |
//! | 21 Occluders | `u8 tag` only — `bare_tag` |
//! | 20 `VisData` | none; a flat 16-byte header |
//!
//! ⚠ A generic reader that assumes the sized form **mis-parses Occluders from
//! byte 9 onwards, silently**, because `00 53 00 04` reads as a perfectly
//! plausible `tag 0, size 0x00040053`. The framing is never inferred here: it
//! is written into two different helper functions so the two cannot be
//! confused at a call site.
//!
//! # The three parser questions — Sight (17)
//!
//! 1. **Minimum valid input:** [`SIGHT_MIN_PAYLOAD_LEN`] = **28 bytes** — 8
//!    of magic and version, three empty sized records at 5 bytes each, and
//!    the `0xFF` record, which *is* sized in this chunk's framing and
//!    therefore costs 5 bytes, not 1. **The 9-byte stage-1 stub is not valid
//!    input and does not parse** — the header of tag 0 needs 5 bytes and only
//!    1 is left — and it is `the_stage_one_stub_is_not_valid_input` here.
//! 2. **Maximum allocation:** **≤ 2x the payload, retained**, and it is a
//!    flat-arena decode that gets it there rather than a bound on any count.
//!    The three blobs are size-framed, so each is already bounded by the
//!    payload before a byte of it is interpreted; what varies is what the
//!    decoded form costs per disk byte:
//!
//!    | Decoded form | Ratio | Worst case |
//!    |---|---|---|
//!    | [`KdNode`] + [`SightChunk::kd_instances`] arena | **1.25x** | 16-byte childless leaves become 20-byte nodes |
//!    | [`SightInstance`] | **1.0x** | 56 on disk, 56 in memory |
//!    | [`HullList`] + [`SightChunk::list_hulls`] arena | **2.0x** | a 4-byte empty list becomes 8 bytes |
//!    | [`Hull`] + [`SightChunk::planes`] arena | **1.5x** | an 8-byte plane-less hull becomes 12 bytes |
//!
//!    ⚠ **The arena is the whole point.** The obvious alternative — hulls and
//!    k-d nodes holding owned `Vec`s — costs **≈ 4x the pool** and **≈ 2.5x
//!    the k-d blob**, because the worst case is `n2 / 8` hulls with *zero*
//!    planes, where 8 disk bytes become a `u32` plus a 24-byte `Vec` header.
//!    Ranges into one flat arena remove that, and remove every file offset
//!    from the runtime representation at the same time.
//!
//!    On top of the retained bound this module takes **validation scratch**:
//!    one `Vec<bool>` per blob (1x that blob) and two `HashMap<u32, u32>`
//!    de-duplication maps over the pool, which together peak at roughly **4x
//!    the payload** during `parse` and are dropped before it returns. That is
//!    the price of question 5 below, and it is stated rather than hidden.
//! 3. **Truncation:** a hard [`SightError::Cursor`]. There is no partial
//!    load, and a failed chunk rejects the **whole map**, so a caller must
//!    propagate this rather than skip.
//! 4. **Unknown version:** [`SIGHT_VERSION`] is compared for **exact
//!    equality**. `3` is rejected exactly as hard as `0`.
//! 5. **Invalid offset:** instance `listOffset`, k-d child offsets, k-d
//!    instance indices and hull offsets are all checked here, at parse — see
//!    the choices below.
//!
//! # The three parser questions — `VisData` (20)
//!
//! 1. **Minimum valid input:** [`VISDATA_HEADER_LEN`] = **16 bytes**, the
//!    header with `blob_size == 0`. That is only reachable with a zero-cell
//!    grid, which [`VisGrid`] refuses (see the choices below); against the
//!    smallest grid Eden accepts the minimum is 20 bytes.
//! 2. **Maximum allocation: none.** [`VisDataChunk`] **borrows** its blob —
//!    the blob is on-disk bytes at their on-disk stride, — and decodes one cell
//!    at a time into a caller-owned [`VisCell`] on the stack. `parse` allocates
//!    nothing.
//!
//!    That is deliberate, because **this is the format that expands, by up to
//!    64x**, and the on-disk maximum is emphatically not the bound:
//!
//!    | Decode strategy | Bound |
//!    |---|---|
//!    | keep the blob, decode on demand (**this module**) | `blob_size` |
//!    | eager, `W*H` from the terrain chunk | `W*H * 256` samples; terrain's own ceiling puts `W*H` at 16,384, so **4 MiB as `u8`, 16 MiB as `f32`** |
//!    | ⚠ eager, `W*H` inferred from the blob as `min offset / 4` | **64x `blob_size`** as `u8`, **256x** as `f32` |
//!
//!    Quoting the largest retail chunk as the allocation bound would
//!    understate the eager-decode worst case by orders of magnitude.
//! 3. **Truncation:** a hard [`VisDataError::Cursor`], `16 + blob_size`
//!    beyond the payload included.
//! 4. **Unknown version:** [`VISDATA_VERSION`] is `0`, compared for exact
//!    equality.
//! 5. **Invalid offset:** the cell table and every cell stream are
//!    bounds-checked — see the choices below.
//!
//! # The three parser questions — Occluders (21)
//!
//! 1. **Minimum valid input:** [`OCCLUDERS_MIN_PAYLOAD_LEN`] = **12 bytes** —
//!    8 of magic and version, a bare `0x00`, a `u16` count of zero, and a
//!    bare `0xFF`. That is what most retail Occluder chunks carry.
//! 2. **Maximum allocation: ≈ 2.4x the payload.** `count` is a `u16` and each
//!    record costs at least 5 disk bytes, so a payload of `S` bytes yields at
//!    most `(S - 12) / 5` records; each becomes a **12-byte** [`Occluder`]
//!    plus its vertices at 12 bytes on disk and 12 in the
//!    [`OccludersChunk::vertices`] arena, 1:1. The worst case is `S` bytes of
//!    zero-vertex records: `12 * (S - 12) / 5 ≈ 2.4 S`.
//! 3. **Truncation:** a hard [`OccludersError::Cursor`]. Every advance is
//!    bounds-checked before the bytes are used.
//! 4. **Unknown version:** [`OCCLUDERS_VERSION`] is `1`, exact equality.
//! 5. **Invalid offset:** **there are no offsets in this format.** The only
//!    structural hazard is a missing `0xFF`, which is caught.
//!
//! # Deliberate choices
//!
//! Eden requires a bounds-checked cursor, and states its choices here.
//!
//! - **Every Sight offset and index is validated at parse.** Concretely: a k-d
//!   child offset and a node's own `16 + 4 * count` extent against the k-d
//!   blob; every k-d instance index against the instance count; every
//!   `listOffset`, every `4 + 4 * n` list extent, every hull offset and every
//!   `8 + 16 * plane_count` hull extent against the pool.
//! - **A revisited k-d offset is rejected.** Rejecting a byte range that is
//!   already claimed makes cycles, sharing and overlap one rule; retail trees
//!   are strictly binary and acyclic.
//! - **Both blobs must be covered exactly, with no unused bytes.** Retail has
//!   none, which makes coverage a *complete* validation for one extra pass and
//!   a bitmap. The residual risk — a map with padding — is
//!   [`SightError::UncoveredBytes`], stated rather than hidden.
//! - **`VisData` reads are bounded.** `W` and `H` come from the *map bounds*,
//!   not from this chunk, so [`VisDataChunk::parse`] requires
//!   `blob_size >= 4*W*H`. Every byte of a cell's RLE stream is read through a
//!   [`Cursor`] over the blob, so it cannot leave it, and a cell offset must
//!   satisfy `offset + 8 <= blob_size`, which covers the `base`/`scale` header.
//! - **Every `VisData` cell is decoded once at parse.** A corrupt cell rejects
//!   the chunk, and validating up front is what lets [`VisDataChunk::cell`] be
//!   a pure lookup afterwards.
//! - **A zero-dimension [`VisGrid`] is refused**, matching `terrain.rs`'s
//!   `GridDim`, and [`MAX_VIS_CELLS`] caps the grid at 1,024 cells. That cap is
//!   a **policy**, not a format fact: it is Eden's own terrain cell cap divided
//!   by the cells in a block, 3.5x the largest retail map, and
//!   `max_vis_cells_is_edens_terrain_cap_expressed_in_blocks` pins it to
//!   terrain's constants so it cannot drift.
//! - **Trailing bytes are reported, not rejected.** [`VisDataChunk::slack`]
//!   and [`SightChunk::consumed_bytes`] / [`OccludersChunk::consumed_bytes`]
//!   expose what the walk did not consume.
//! - **A zero-vertex occluder is accepted.** Eden computes no centroid — that
//!   is runtime construction, not parsing — so there is nothing to reject.
//!
//! # Carried uninterpreted, and one documented uncertainty
//!
//! Three semantic fields are `UNKNOWN` and are carried raw rather
//! than guessed at, exactly as Terrain's `f32` is carried at
//! `+0x08`: [`SightInstance::raw_id`] (set in few instances),
//! [`Occluder::id`] (`0` in retail data) and [`VisDataChunk::height_bias`]
//! (`240.0` in retail data).
//!
//! ⚠ **The 16x16 sample ordering within a `VisData` cell is assumed** to be row-major with
//! X fastest. Nothing in the chunk states it, and it matters only when the samples are
//! projected back onto terrain sub-blocks. **This module therefore exposes
//! [`VisCell::samples`] in stream order and offers no `(row, column)` accessor**, so no
//! consumer can inherit the assumption without writing it down itself.

use std::collections::HashMap;
use std::fmt;

use eden_core::{Cursor, CursorError};

use super::terrain::TerrainChunk;

/// Saturating `u32` -> `usize` for a count, size or offset read from the file.
///
/// Infallible on every target Eden builds for; written as a `try_from` so a
/// 16-bit target saturates into a bounds failure rather than truncating into
/// a plausible small value.
fn usize_of(v: u32) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

/// Saturating `usize` -> `u32` for the counters carried in the error types.
///
/// Saturation is unreachable: every value passed here was itself read from
/// the file as a `u32`, or is bounded by a payload far under 4 GiB.
fn u32_of(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// `a / b` without tripping `clippy::integer_division`, with `b == 0`
/// answering `0`.
///
/// Every caller passes a non-zero stride constant, so the fallback is
/// unreachable; it exists so the division cannot be the operation that
/// panics.
fn div_floor(a: usize, b: usize) -> usize {
    a.checked_div(b).unwrap_or(0)
}

/// Which byte range of a payload a coverage failure is about.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum SightRegion {
    /// The tag-0 k-d tree blob.
    KdTree,
    /// The tag-2 geometry pool.
    Pool,
}

impl fmt::Display for SightRegion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::KdTree => "k-d tree",
            Self::Pool => "geometry pool",
        })
    }
}

/// Which of Sight's four byte offsets a [`SightError::BadOffset`] is about.
///
/// One variant per offset in the format, because **the offsets are the entire
/// attack surface**.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum SightOffsetKind {
    /// A k-d node's low- or high-side child, byte-addressed into the tag-0
    /// blob. `0` means "no child", so this fires only on a non-zero offset
    /// whose 16-byte node header, or whose `16 + 4 * count` extent, leaves
    /// the blob.
    KdChild,
    /// The k-d root, which is at offset `0` by definition — so this fires
    /// only when the blob is too short to hold a node at all.
    KdRoot,
    /// An instance's `listOffset`, byte-addressed into the tag-2 pool.
    HullList,
    /// A hull's offset, from inside a hull list.
    Hull,
}

impl fmt::Display for SightOffsetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::KdChild => "k-d child",
            Self::KdRoot => "k-d root",
            Self::HullList => "hull list",
            Self::Hull => "hull",
        })
    }
}

// ---------------------------------------------------------------------------
// Sight -- baseId 17
// ---------------------------------------------------------------------------

/// The payload's 4-byte magic, read as a little-endian `u32`.
///
/// Disk bytes `54 48 47 53`; the `u32` spells `SGHT`.
pub const SIGHT_MAGIC: u32 = 0x5347_4854;

/// The only version accepted, compared for **exact equality**.
pub const SIGHT_VERSION: u32 = 2;

/// The payload header: magic and version.
pub const SIGHT_HEADER_LEN: usize = 8;

/// Bytes of sub-record header before every Sight record: a `u8` tag and a
/// `u32` size.
///
/// See the module docs, and `bare_tag` for the other form, which Occluders
/// uses.
pub const SIGHT_RECORD_HEADER_LEN: usize = 5;

/// On-disk size of one tag-1 instance record: `0x38`.
///
/// Retail blobs are always a whole number of these.
pub const SIGHT_INSTANCE_LEN: usize = 56;

/// The fixed part of a k-d node: two child offsets, a split coordinate and a
/// count. The record's full extent is `16 + 4 * count`.
pub const KD_NODE_HEADER_LEN: usize = 16;

/// The fixed part of a hull list: a `u32` count. Full extent `4 + 4 * n`.
pub const HULL_LIST_HEADER_LEN: usize = 4;

/// The fixed part of a hull: `u32 flags` and `u32 plane_count`. Full extent
/// `8 + 16 * plane_count`.
pub const HULL_HEADER_LEN: usize = 8;

/// On-disk size of one hull plane: four `f32`s, `nx ny nz d`.
pub const HULL_PLANE_LEN: usize = 16;

/// The smallest payload [`SightChunk::parse`] accepts: the 8-byte header,
/// three empty sized records, and the `0xFF` record — which **is** sized in
/// this chunk's framing and therefore costs 5 bytes, not 1.
///
/// Derived from the constants above so a framing change moves it
/// automatically; it comes to **28**. The constant is documentation and a
/// test anchor: `parse` never gates on it and rejects a short payload through
/// the cursor instead.
pub const SIGHT_MIN_PAYLOAD_LEN: usize = SIGHT_HEADER_LEN + SIGHT_RECORD_HEADER_LEN * 4;

/// The default class mask a ray-cast substitutes for a caller-supplied `0`.
///
/// A hull whose [`Hull::flags`] carries only [`Hull::FLAG_CLASS_A`] is
/// therefore invisible to the default query. This is carried as a constant
/// because it is a *query* parameter, not a parse rule; nothing in this module
/// applies it.
pub const DEFAULT_CLASS_MASK: u32 = Hull::FLAG_CLASS_B;

// Sight's four record tags, in file order.
const TAG_KD_TREE: u8 = 0;
const TAG_INSTANCES: u8 = 1;
const TAG_POOL: u8 = 2;
const TAG_END: u8 = 0xFF;

/// One node of the 2-D k-d tree over the instances (tag 0).
///
/// The tree is byte-offset-addressed on disk with its **root at offset 0**
/// and no header; this module resolves every offset into an index into
/// [`SightChunk::nodes`], so a `KdNode` reaching a consumer names only nodes
/// that exist.
///
/// The split axis **alternates with depth and only ever uses X and Y** —
/// never Z — starting with X at the root. Depth is therefore the axis, which
/// is why no axis is stored. This is the same 2-D-with-height-ignored posture
/// as `Path`.
///
/// The children are raw `u32`s with a [`KdNode::NO_CHILD`] sentinel rather
/// than `Option<u32>`s: this is the format's largest array after the planes,
/// and two `Option<u32>`s would take the node from 20 bytes to 28. Prefer
/// [`KdNode::low_child`] and [`KdNode::high_child`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct KdNode {
    /// The low-side child, as an index into [`SightChunk::nodes`], or
    /// [`KdNode::NO_CHILD`].
    pub low: u32,
    /// The high-side child, as an index into [`SightChunk::nodes`], or
    /// [`KdNode::NO_CHILD`].
    pub high: u32,
    /// The split coordinate, on X or Y as depth selects.
    pub split: f32,
    /// Where this node's instance indices start in
    /// [`SightChunk::kd_instances`].
    instance_start: u32,
    /// How many of them there are. In retail data every instance is named by
    /// at least one node, and an instance straddling a split appears in
    /// several.
    instance_len: u32,
}

impl KdNode {
    /// The value [`KdNode::low`] and [`KdNode::high`] hold for "no child".
    ///
    /// **Not the disk sentinel**, which is `0` — an offset that cannot name a
    /// child because offset `0` is the root. The runtime sentinel has to
    /// differ because index `0` *is* a real node.
    pub const NO_CHILD: u32 = u32::MAX;

    /// The low-side child, as an index into [`SightChunk::nodes`].
    #[must_use]
    pub const fn low_child(&self) -> Option<u32> {
        child(self.low)
    }

    /// The high-side child, as an index into [`SightChunk::nodes`].
    #[must_use]
    pub const fn high_child(&self) -> Option<u32> {
        child(self.high)
    }

    /// How many instances this node names.
    #[must_use]
    pub const fn instance_count(&self) -> u32 {
        self.instance_len
    }
}

/// Maps [`KdNode::NO_CHILD`] to `None`.
const fn child(raw: u32) -> Option<u32> {
    if raw == KdNode::NO_CHILD {
        None
    } else {
        Some(raw)
    }
}

/// One instanced placement of a hull list: 56 bytes on disk, 56 in memory.
///
/// There are fewer sight nodes than props, consistent with "only models that
/// carry sight geometry get an instance", and most have an origin that lands
/// exactly on a Props instance position in the same map, rounded to one world
/// unit; the rest is `UNKNOWN`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SightInstance {
    /// The hull list this instance places, as an index into
    /// [`SightChunk::hull_lists`].
    ///
    /// On disk this is a byte offset into the tag-2 pool. It is resolved and
    /// range-checked here. **Lists are shared per model**, so several instances
    /// legitimately carry the same index.
    pub list: u32,
    /// The **world -> local** 3x4 affine, row-major:
    /// `out.x = p.x*m[0] + p.y*m[1] + p.z*m[2] + m[3]`, and likewise for rows
    /// 1 and 2. A ray's endpoints are transformed by it and clipped in hull
    /// space.
    /// ⚠ **It is not orthonormal, so transposing it to invert it is wrong**
    /// and will silently misplace every scaled instance. In retail data the
    /// three rows are mostly orthogonal but their lengths vary — the row length
    /// is `1 / scale`, matching the Props maximum and minimum scale. Orthogonal
    /// rows make `A^-1 = A^T * diag(1/|row_i|^2)` exact and cheap; the plain
    /// transpose is not. No inverse is computed here — that is query-time work.
    pub world_to_local: [f32; 12],
    /// The `u32` at `+0x34`, carried **raw and uninterpreted**, with
    /// [`SightInstance::NO_ID`] for "none".
    ///
    /// Few instances set it. Its namespace and meaning are `UNKNOWN`; the
    /// values are small and rarely equal a Props filename index. Prefer
    /// [`SightInstance::id`].
    pub raw_id: u32,
}

impl SightInstance {
    /// The value [`SightInstance::raw_id`] holds for "no id".
    pub const NO_ID: u32 = u32::MAX;

    /// The instance's id, or `None` where the file held the sentinel.
    #[must_use]
    pub const fn id(&self) -> Option<u32> {
        if self.raw_id == Self::NO_ID {
            None
        } else {
            Some(self.raw_id)
        }
    }
}

/// A run of [`SightChunk::list_hulls`]: the hulls one model contributes.
///
/// On disk this is `u32 n; u32 hullOffset[n]` at a byte offset in the pool.
/// Hulls are shared across lists as well as lists across instances, so two
/// lists may name the same hull index.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct HullList {
    /// Where the run starts in [`SightChunk::list_hulls`].
    start: u32,
    /// How many hulls it covers.
    len: u32,
}

impl HullList {
    /// How many hulls this list names.
    #[must_use]
    pub const fn hull_count(&self) -> u32 {
        self.len
    }
}

/// One convex hull: the intersection of its planes' half-spaces.
///
/// The solid is `n.p + d <= 0` and the **normals point outward**. The first
/// plane's normal is unit in retail data.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Hull {
    /// The hull's flag word. Retail data uses **exactly four bits** — see the
    /// `FLAG_*` constants.
    pub flags: u32,
    /// Where this hull's planes start in [`SightChunk::planes`].
    plane_start: u32,
    /// How many planes it has. Retail is mostly 6 (a box), at most 125. That is
    /// an observation, not a bound this parser applies — the format puts none
    /// on it, and the count is instead bounded by the pool the hull must fit
    /// inside.
    plane_len: u32,
}

impl Hull {
    /// The hull is live only while the instance's runtime state word is `1`.
    ///
    /// The state word starts at zero and nothing in the load sets it, so this
    /// is a runtime gate — assumed to be doors and other state-switched
    /// geometry.
    pub const FLAG_STATE_1: u32 = 0x1;

    /// The hull is live only while the instance's runtime state word is `2`.
    pub const FLAG_STATE_2: u32 = 0x2;

    /// Occlusion class A.
    pub const FLAG_CLASS_A: u32 = 0x4;

    /// Occlusion class B — the class [`DEFAULT_CLASS_MASK`] selects.
    pub const FLAG_CLASS_B: u32 = 0x8;

    /// How many planes bound this hull.
    #[must_use]
    pub const fn plane_count(&self) -> u32 {
        self.plane_len
    }
}

/// One bounding plane of a [`Hull`], with an **outward** normal: the solid is
/// `normal . p + distance <= 0`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HullPlane {
    /// `nx, ny, nz`. Unit for the first plane of every retail hull.
    pub normal: [f32; 3],
    /// `d`.
    pub distance: f32,
}

/// A parsed `Sight` chunk payload: **line-of-sight geometry**, not a PVS and
/// not movement collision.
///
/// The three on-disk blobs — a k-d tree, an instance array and an
/// offset-addressed geometry pool — are decoded into **flat arenas with
/// `(start, len)` ranges**, which is what holds the expansion at 2x and
/// removes every file offset from the runtime representation. See the module
/// docs' Sight question 2 for what the alternative costs.
///
/// Every offset is validated at parse.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct SightChunk {
    /// The k-d tree (tag 0), in discovery order from the root. Empty when the
    /// blob is empty, which turns ray-casts off: they report no hit.
    pub nodes: Vec<KdNode>,
    /// The arena [`KdNode`]s name runs of: instance indices into
    /// [`SightChunk::instances`], each range-checked at parse.
    pub kd_instances: Vec<u32>,
    /// The instances (tag 1).
    pub instances: Vec<SightInstance>,
    /// The hull lists reachable from [`SightInstance::list`], in the order
    /// they were first reached.
    pub hull_lists: Vec<HullList>,
    /// The arena [`HullList`]s name runs of: hull indices into
    /// [`SightChunk::hulls`].
    pub list_hulls: Vec<u32>,
    /// The hulls reachable from the lists, in the order they were first
    /// reached.
    pub hulls: Vec<Hull>,
    /// The flat plane arena [`Hull`]s name runs of.
    pub planes: Vec<HullPlane>,
    /// How many bytes of the payload the walk consumed, ending after the
    /// `0xFF` record's 5-byte header.
    ///
    /// Exposed rather than enforced — see the module docs' choices.
    pub consumed_bytes: usize,
}

impl SightChunk {
    /// Parses a `Sight` chunk payload.
    ///
    /// The payload is the raw bytes of the map container's
    /// [`ChunkTag::Sight`](super::ChunkTag::Sight) chunk **at stage 2**. The
    /// stage-1 twin in retail is a 9-byte stub
    /// `54 48 47 53 02 00 00 00 FF`, which is rejected here because tag 0's
    /// 5-byte record header does not fit in the one byte left.
    ///
    /// # Errors
    ///
    /// [`SightError::BadMagic`], [`SightError::UnsupportedVersion`],
    /// [`SightError::UnexpectedTag`], [`SightError::DeclaredSizeOverruns`],
    /// [`SightError::InstanceBlobNotAligned`], [`SightError::BadOffset`],
    /// [`SightError::OverlappingRecord`], [`SightError::UncoveredBytes`],
    /// [`SightError::IndexOutOfRange`], or [`SightError::Cursor`] for any
    /// truncation.
    pub fn parse(bytes: &[u8]) -> Result<Self, SightError> {
        let mut cur = Cursor::new(bytes);

        let magic = cur.u32_le()?;
        if magic != SIGHT_MAGIC {
            return Err(SightError::BadMagic { found: magic });
        }
        let version = cur.u32_le()?;
        if version != SIGHT_VERSION {
            return Err(SightError::UnsupportedVersion { found: version });
        }

        // The three blobs, in file order. Each is size-framed, so `take` has
        // already bounded it against the real buffer before a byte of it is
        // interpreted -- which is what lets every decode below be sized from
        // a blob length rather than from a count on disk.
        let kd_bytes = sight_record(&mut cur, TAG_KD_TREE)?;
        let instance_bytes = sight_record(&mut cur, TAG_INSTANCES)?;
        let pool_bytes = sight_record(&mut cur, TAG_POOL)?;
        sight_terminator(&mut cur)?;

        let mut instances = read_instances(instance_bytes)?;
        let pool = Pool::decode(pool_bytes, &mut instances)?;
        let (nodes, kd_instances) = decode_kd_tree(kd_bytes, instances.len())?;

        Ok(Self {
            nodes,
            kd_instances,
            instances,
            hull_lists: pool.hull_lists,
            list_hulls: pool.list_hulls,
            hulls: pool.hulls,
            planes: pool.planes,
            consumed_bytes: cur.position(),
        })
    }

    /// The tree's root, which is the first node reached from disk offset `0`.
    #[must_use]
    pub fn root(&self) -> Option<&KdNode> {
        self.nodes.first()
    }

    /// The instances a k-d node names, as indices into
    /// [`SightChunk::instances`].
    ///
    /// The range was validated at parse, so this never returns `None`; the
    /// empty slice stands in for a node from another chunk.
    #[must_use]
    pub fn instances_of(&self, node: &KdNode) -> &[u32] {
        slice_of(&self.kd_instances, node.instance_start, node.instance_len)
    }

    /// The hulls a list names, as indices into [`SightChunk::hulls`].
    #[must_use]
    pub fn hulls_of(&self, list: &HullList) -> &[u32] {
        slice_of(&self.list_hulls, list.start, list.len)
    }

    /// The planes bounding a hull, with outward normals.
    #[must_use]
    pub fn planes_of(&self, hull: &Hull) -> &[HullPlane] {
        slice_of(&self.planes, hull.plane_start, hull.plane_len)
    }
}

/// Resolves one `(start, len)` arena range, answering the empty slice for a
/// range that does not belong to this arena.
fn slice_of<T>(arena: &[T], start: u32, len: u32) -> &[T] {
    let start = usize_of(start);
    let Some(end) = start.checked_add(usize_of(len)) else {
        return &[];
    };
    arena.get(start..end).unwrap_or(&[])
}

/// Reads one Sight sub-record header — `u8 tag`, `u32 size` — and borrows the
/// `size` bytes that follow.
///
/// The size is data, not a promise: it is spent through [`Cursor::take`], which
/// bounds it against the buffer with checked arithmetic.
fn sight_record<'a>(cur: &mut Cursor<'a>, expect: u8) -> Result<&'a [u8], SightError> {
    let tag = cur.u8()?;
    if tag != expect {
        return Err(SightError::UnexpectedTag {
            expected: expect,
            found: tag,
        });
    }
    let size = cur.u32_le()?;
    Ok(cur.take(usize_of(size))?)
}

/// Reads the `0xFF` record, whose size word is **discarded**.
///
/// The terminator does carry a size on disk in this chunk's framing, and no
/// payload follows it. The size is still validated against what remains.
fn sight_terminator(cur: &mut Cursor<'_>) -> Result<(), SightError> {
    let tag = cur.u8()?;
    if tag != TAG_END {
        return Err(SightError::UnexpectedTag {
            expected: TAG_END,
            found: tag,
        });
    }
    let declared = cur.u32_le()?;
    let available = cur.remaining();
    if usize_of(declared) > available {
        return Err(SightError::DeclaredSizeOverruns {
            tag: TAG_END,
            declared,
            available: u32_of(available),
        });
    }
    Ok(())
}

/// Tag 1: the instance array, with [`SightInstance::list`] left holding the
/// **raw pool offset** for [`Pool::decode`] to resolve in place.
///
/// Resolving in place rather than through a second vector is what keeps the
/// instance array at exactly 1x its disk size; the field is documented as an
/// index and is one for the whole time a `SightChunk` is observable.
fn read_instances(bytes: &[u8]) -> Result<Vec<SightInstance>, SightError> {
    if !bytes.len().is_multiple_of(SIGHT_INSTANCE_LEN) {
        return Err(SightError::InstanceBlobNotAligned {
            size: u32_of(bytes.len()),
        });
    }
    let count = div_floor(bytes.len(), SIGHT_INSTANCE_LEN);
    let mut cur = Cursor::new(bytes);
    // `count * 56` is exactly `bytes.len()`, so this capacity is the blob's
    // own size and cannot be inflated by anything on disk.
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let list = cur.u32_le()?;
        let mut world_to_local = [0.0_f32; 12];
        for slot in &mut world_to_local {
            *slot = cur.f32_le()?;
        }
        let raw_id = cur.u32_le()?;
        out.push(SightInstance {
            list,
            world_to_local,
            raw_id,
        });
    }
    Ok(out)
}

/// Byte-range bookkeeping over one offset-addressed blob.
///
/// Claiming a range proves
/// three things at once and in one pass: the record lies inside the blob, it
/// does not overlap a record already decoded — which is what makes a k-d
/// cycle impossible, since a cycle must revisit a claimed byte — and, once
/// the walk is done, that the blob is covered exactly.
///
/// A `Vec<bool>` rather than a bitset on purpose: it costs 1x the blob for
/// the duration of `parse` against the de-duplication maps' several x, so the
/// eighth of a byte a bitset would save is not where this budget goes.
#[derive(Debug)]
struct Coverage {
    marked: Vec<bool>,
    covered: usize,
}

impl Coverage {
    fn new(len: usize) -> Self {
        Self {
            marked: vec![false; len],
            covered: 0,
        }
    }

    /// Marks `[start, start + len)`, answering `false` if the range leaves
    /// the blob or touches a byte already marked.
    fn claim(&mut self, start: usize, len: usize) -> bool {
        let Some(end) = start.checked_add(len) else {
            return false;
        };
        let Some(range) = self.marked.get_mut(start..end) else {
            return false;
        };
        if range.iter().any(|&marked| marked) {
            return false;
        }
        range.fill(true);
        self.covered = self.covered.saturating_add(len);
        true
    }

    fn is_complete(&self) -> bool {
        self.covered == self.marked.len()
    }

    fn covered(&self) -> u32 {
        u32_of(self.covered)
    }

    fn total(&self) -> u32 {
        u32_of(self.marked.len())
    }
}

/// Tag 2 decoded: hull lists and hulls, de-duplicated by their disk offset.
///
/// De-duplication is **required, not an optimisation**. Retail shares one
/// list across up to 24 instances and one hull across many lists, so a walk
/// that decoded a record per reference would claim the same bytes twice and
/// fail its own coverage check.
#[derive(Debug)]
struct Pool<'a> {
    bytes: &'a [u8],
    coverage: Coverage,
    list_index: HashMap<u32, u32>,
    hull_index: HashMap<u32, u32>,
    hull_lists: Vec<HullList>,
    list_hulls: Vec<u32>,
    hulls: Vec<Hull>,
    planes: Vec<HullPlane>,
}

impl<'a> Pool<'a> {
    /// Decodes every list and hull reachable from `instances`, rewriting each
    /// [`SightInstance::list`] from a disk offset to an index as it goes.
    fn decode(bytes: &'a [u8], instances: &mut [SightInstance]) -> Result<Self, SightError> {
        let mut pool = Self {
            bytes,
            coverage: Coverage::new(bytes.len()),
            list_index: HashMap::new(),
            hull_index: HashMap::new(),
            hull_lists: Vec::new(),
            list_hulls: Vec::new(),
            hulls: Vec::new(),
            planes: Vec::new(),
        };
        for instance in instances.iter_mut() {
            instance.list = pool.resolve_list(instance.list)?;
        }
        if !pool.coverage.is_complete() {
            return Err(SightError::UncoveredBytes {
                region: SightRegion::Pool,
                covered: pool.coverage.covered(),
                total: pool.coverage.total(),
            });
        }
        Ok(pool)
    }

    /// Resolves one `listOffset` into an index into
    /// [`SightChunk::hull_lists`], decoding the list the first time it is
    /// seen.
    fn resolve_list(&mut self, offset: u32) -> Result<u32, SightError> {
        if let Some(&index) = self.list_index.get(&offset) {
            return Ok(index);
        }
        let start = usize_of(offset);
        let mut cur = self.at(SightOffsetKind::HullList, start, HULL_LIST_HEADER_LEN)?;
        let declared = usize_of(cur.u32_le()?);
        let count = cur.bounded_count(declared, 4)?;
        let extent = extent(HULL_LIST_HEADER_LEN, count, 4);
        self.claim(SightOffsetKind::HullList, SightRegion::Pool, start, extent)?;

        // Reserved before the hulls are resolved so the run stays
        // contiguous: resolving a hull appends to `hulls` and `planes`, never
        // to `list_hulls`.
        let run_start = u32_of(self.list_hulls.len());
        for _ in 0..count {
            let hull_offset = cur.u32_le()?;
            let hull = self.resolve_hull(hull_offset)?;
            self.list_hulls.push(hull);
        }

        let index = u32_of(self.hull_lists.len());
        self.hull_lists.push(HullList {
            start: run_start,
            len: u32_of(count),
        });
        self.list_index.insert(offset, index);
        Ok(index)
    }

    /// Resolves one hull offset into an index into [`SightChunk::hulls`].
    ///
    /// Hulls reference nothing, so this recursion is one level deep and no
    /// cycle is expressible in the pool at all — unlike the k-d tree, where
    /// one is.
    fn resolve_hull(&mut self, offset: u32) -> Result<u32, SightError> {
        if let Some(&index) = self.hull_index.get(&offset) {
            return Ok(index);
        }
        let start = usize_of(offset);
        let mut cur = self.at(SightOffsetKind::Hull, start, HULL_HEADER_LEN)?;
        let flags = cur.u32_le()?;
        let declared = usize_of(cur.u32_le()?);
        let count = cur.bounded_count(declared, HULL_PLANE_LEN)?;
        let extent = extent(HULL_HEADER_LEN, count, HULL_PLANE_LEN);
        self.claim(SightOffsetKind::Hull, SightRegion::Pool, start, extent)?;

        let plane_start = u32_of(self.planes.len());
        for _ in 0..count {
            let normal = [cur.f32_le()?, cur.f32_le()?, cur.f32_le()?];
            let distance = cur.f32_le()?;
            self.planes.push(HullPlane { normal, distance });
        }

        let index = u32_of(self.hulls.len());
        self.hulls.push(Hull {
            flags,
            plane_start,
            plane_len: u32_of(count),
        });
        self.hull_index.insert(offset, index);
        Ok(index)
    }

    /// A cursor at `start`, having first proved that at least `header` bytes
    /// of record fit there.
    fn at(
        &self,
        kind: SightOffsetKind,
        start: usize,
        header: usize,
    ) -> Result<Cursor<'a>, SightError> {
        check_extent(kind, self.bytes.len(), start, header)?;
        Ok(Cursor::new(self.bytes).at(start)?)
    }

    fn claim(
        &mut self,
        kind: SightOffsetKind,
        region: SightRegion,
        start: usize,
        extent: usize,
    ) -> Result<(), SightError> {
        check_extent(kind, self.bytes.len(), start, extent)?;
        if self.coverage.claim(start, extent) {
            Ok(())
        } else {
            Err(SightError::OverlappingRecord {
                region,
                offset: u32_of(start),
                len: u32_of(extent),
            })
        }
    }
}

/// `header + count * stride`, saturating.
///
/// Every caller has already passed `count` through
/// [`Cursor::bounded_count`] against the same blob, so the product fits and
/// the saturation is unreachable; it is here so this multiply cannot be the
/// one that wraps.
fn extent(header: usize, count: usize, stride: usize) -> usize {
    header.saturating_add(count.saturating_mul(stride))
}

/// Requires `start + extent <= limit`.
fn check_extent(
    kind: SightOffsetKind,
    limit: usize,
    start: usize,
    extent: usize,
) -> Result<(), SightError> {
    let fits = start.checked_add(extent).is_some_and(|end| end <= limit);
    if fits {
        Ok(())
    } else {
        Err(SightError::BadOffset {
            kind,
            offset: u32_of(start),
            len: u32_of(extent),
            limit: u32_of(limit),
        })
    }
}

/// Tag 0: the k-d tree, walked from disk offset `0` into index space.
///
/// Iterative rather than recursive on purpose. Retail depth is 0 to 19, but a
/// hostile blob of `n` bytes can express a chain `n / 16` deep, and a
/// recursive walk would meet the stack rather than an error. The explicit
/// worklist also makes the parent patch-up trivial: a child is pushed with
/// the slot it has to be written back into.
fn decode_kd_tree(
    bytes: &[u8],
    instance_count: usize,
) -> Result<(Vec<KdNode>, Vec<u32>), SightError> {
    if bytes.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut coverage = Coverage::new(bytes.len());
    // The blob bounds the node count at `len / 16`, so this capacity is the
    // stated 1.25x and not a count read from disk.
    let mut nodes: Vec<KdNode> = Vec::with_capacity(div_floor(bytes.len(), KD_NODE_HEADER_LEN));
    let mut arena: Vec<u32> = Vec::new();
    // `(disk offset, the parent slot to patch)`. The root has no parent.
    let mut work: Vec<(usize, Option<(usize, bool)>)> = vec![(0, None)];

    while let Some((start, parent)) = work.pop() {
        let kind = if parent.is_some() {
            SightOffsetKind::KdChild
        } else {
            SightOffsetKind::KdRoot
        };
        check_extent(kind, bytes.len(), start, KD_NODE_HEADER_LEN)?;
        let mut cur = Cursor::new(bytes).at(start)?;
        let low = cur.u32_le()?;
        let high = cur.u32_le()?;
        let split = cur.f32_le()?;
        let declared = usize_of(cur.u32_le()?);
        let count = cur.bounded_count(declared, 4)?;
        let extent = extent(KD_NODE_HEADER_LEN, count, 4);
        check_extent(kind, bytes.len(), start, extent)?;
        if !coverage.claim(start, extent) {
            // A claimed byte means this node has been decoded before, which
            // is either a cycle or a shared subtree; both are rejected.
            return Err(SightError::OverlappingRecord {
                region: SightRegion::KdTree,
                offset: u32_of(start),
                len: u32_of(extent),
            });
        }

        let instance_start = u32_of(arena.len());
        for _ in 0..count {
            let index = cur.u32_le()?;
            if usize_of(index) >= instance_count {
                return Err(SightError::IndexOutOfRange {
                    index,
                    count: u32_of(instance_count),
                });
            }
            arena.push(index);
        }

        let node = nodes.len();
        nodes.push(KdNode {
            low: KdNode::NO_CHILD,
            high: KdNode::NO_CHILD,
            split,
            instance_start,
            instance_len: u32_of(count),
        });
        if let Some((slot, high_side)) = parent
            && let Some(parent) = nodes.get_mut(slot)
        {
            if high_side {
                parent.high = u32_of(node);
            } else {
                parent.low = u32_of(node);
            }
        }

        // Disk offset `0` is "no child" -- it cannot name one, because
        // offset 0 is the root and the tree is acyclic.
        if low != 0 {
            work.push((usize_of(low), Some((node, false))));
        }
        if high != 0 {
            work.push((usize_of(high), Some((node, true))));
        }
    }

    if !coverage.is_complete() {
        return Err(SightError::UncoveredBytes {
            region: SightRegion::KdTree,
            covered: coverage.covered(),
            total: coverage.total(),
        });
    }
    Ok((nodes, arena))
}

/// Why [`SightChunk::parse`] failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SightError {
    /// A read ran past the end of the payload, or a count could not
    /// plausibly be satisfied by the bytes remaining.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`SIGHT_MAGIC`].
    #[error("bad sight magic: expected {SIGHT_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version word is not [`SIGHT_VERSION`].
    #[error("unsupported sight version {found}: the client accepts exactly {SIGHT_VERSION}")]
    UnsupportedVersion {
        /// The version actually present.
        found: u32,
    },
    /// A record header carries a tag the fixed import order does not expect.
    #[error("expected sight record tag {expected}, found tag {found}")]
    UnexpectedTag {
        /// The tag the import order requires here.
        expected: u8,
        /// The tag actually present.
        found: u8,
    },
    /// A record's declared size runs past the end of the payload.
    #[error("sight record {tag}: declared size {declared} overruns the {available} bytes left")]
    DeclaredSizeOverruns {
        /// The record's tag.
        tag: u8,
        /// The size it declared.
        declared: u32,
        /// Bytes actually left after its header.
        available: u32,
    },
    /// The tag-1 blob is not a whole number of 56-byte instance records.
    #[error("instance blob is {size} bytes, not a multiple of {SIGHT_INSTANCE_LEN}")]
    InstanceBlobNotAligned {
        /// The blob's size.
        size: u32,
    },
    /// An offset, or the record it addresses, leaves its blob.
    #[error("{kind} offset {offset} + {len} bytes leaves its {limit}-byte blob")]
    BadOffset {
        /// Which offset.
        kind: SightOffsetKind,
        /// The offset read from the file.
        offset: u32,
        /// The record's computed extent from that offset.
        len: u32,
        /// The blob's size.
        limit: u32,
    },
    /// A record overlaps one already decoded. In the k-d tree this is also
    /// how a cycle is caught.
    #[error("{region}: the record at {offset} + {len} bytes overlaps one already decoded")]
    OverlappingRecord {
        /// Which blob.
        region: SightRegion,
        /// The record's offset.
        offset: u32,
        /// Its extent.
        len: u32,
    },
    /// A blob has bytes no reachable record covers.
    #[error("{region}: {covered} of {total} bytes are covered by reachable records")]
    UncoveredBytes {
        /// Which blob.
        region: SightRegion,
        /// Bytes the walk covered.
        covered: u32,
        /// Bytes the blob holds.
        total: u32,
    },
    /// A k-d node names an instance that does not exist.
    #[error("k-d instance index {index} is out of range: {count} instances")]
    IndexOutOfRange {
        /// The index read from the file.
        index: u32,
        /// How many instances the chunk holds.
        count: u32,
    },
}

// ---------------------------------------------------------------------------
// VisData -- baseId 20
// ---------------------------------------------------------------------------

/// The payload's 4-byte magic, read as a little-endian `u32`.
///
/// Disk bytes `56 49 53 44` — `VISD`, read directly rather than reversed,
/// unlike [`SIGHT_MAGIC`].
pub const VISDATA_MAGIC: u32 = 0x4453_4956;

/// The only version accepted, compared for **exact equality**.
pub const VISDATA_VERSION: u32 = 0;

/// The flat header: magic, version, height bias and blob size. There are no
/// sub-records and no terminator.
pub const VISDATA_HEADER_LEN: usize = 16;

/// On-disk size of one cell-table entry: a `u32` byte offset from the blob
/// start, or [`EMPTY_CELL`].
pub const CELL_ENTRY_LEN: usize = 4;

/// The `base` and `scale` floats each non-empty cell's stream begins with.
pub const CELL_HEADER_LEN: usize = 8;

/// Samples one cell decodes to: **exactly** 256.
pub const CELL_SAMPLES: usize = 256;

/// The cell-table entry meaning "no data for this cell".
pub const EMPTY_CELL: u32 = 0xFFFF_FFFF;

/// The `heightBias` retail chunks carry.
///
/// Not a check — the field is carried raw — but the value is worth having
/// where the field is read. It is a clearance in world units; **what it means
/// physically is `UNKNOWN`**.
pub const RETAIL_HEIGHT_BIAS: f32 = 240.0;

/// The most grid cells [`VisGrid`] accepts.
///
/// ⚠ **A policy, not a format fact.** The grid follows from the map bounding
/// rect (`ceil(extent / 3072)`, and `3072 = 32 * 96` is one terrain block at
/// the 96-unit tile size), so the only ceiling is terrain's own. This is Eden's
/// terrain cell cap expressed in blocks — `MAX_GRID_CELLS / BLOCK_CELLS` —
/// which is **3.5x the largest retail map**, and
/// `max_vis_cells_is_edens_terrain_cap_expressed_in_blocks` pins it to those
/// constants so it cannot drift.
pub const MAX_VIS_CELLS: usize = 1024;

/// The grid a [`VisDataChunk`]'s cell table is indexed by.
///
/// **It is the terrain block grid**: `W * H` equals
/// `(dim_x >> 5) * (dim_y >> 5)`.
///
/// It is a parameter rather than a field because **it is not in the chunk**. It
/// follows from the map bounding rect, so a parser handed only these bytes
/// cannot know it, and inferring it from the blob is exactly the path that
/// makes an eager decode cost 64x (see the module docs).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct VisGrid {
    width: u32,
    height: u32,
}

impl VisGrid {
    /// Validates a grid.
    ///
    /// # Errors
    ///
    /// [`VisDataError::GridDimZero`] for a zero dimension — which
    /// `terrain.rs` likewise refuses — and
    /// [`VisDataError::GridTooLarge`] above [`MAX_VIS_CELLS`].
    pub const fn new(width: u32, height: u32) -> Result<Self, VisDataError> {
        if width == 0 || height == 0 {
            return Err(VisDataError::GridDimZero);
        }
        // Two `u32`s in a `u64`: this product cannot wrap.
        let cells = (width as u64).saturating_mul(height as u64);
        if cells > MAX_VIS_CELLS as u64 {
            return Err(VisDataError::GridTooLarge {
                cells,
                max: MAX_VIS_CELLS as u64,
            });
        }
        Ok(Self { width, height })
    }

    /// The grid a parsed terrain chunk implies.
    ///
    /// # Errors
    ///
    /// As [`VisGrid::new`]. A terrain grid larger than [`MAX_VIS_CELLS`]
    /// blocks is rejected here rather than silently truncated.
    pub const fn from_terrain(terrain: &TerrainChunk<'_>) -> Result<Self, VisDataError> {
        Self::new(terrain.dim_x.blocks(), terrain.dim_y.blocks())
    }

    /// Cells across.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Cells down.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// `width * height`, bounded by [`MAX_VIS_CELLS`] by construction.
    #[must_use]
    pub fn cell_count(&self) -> usize {
        usize_of(self.width).saturating_mul(usize_of(self.height))
    }

    /// Bytes the cell table occupies at the start of the blob.
    #[must_use]
    pub fn table_len(&self) -> usize {
        self.cell_count().saturating_mul(CELL_ENTRY_LEN)
    }
}

/// One decoded cell: a quantised 16x16 height tile over one terrain block.
///
/// `height(i) = base + sample[i] * scale`, and **a sample of `0` means "no
/// value here"**, so [`VisCell::height`] answers `None`.
///
/// ⚠ [`VisCell::samples`] is in **stream order**. The 16x16 arrangement is
/// assumed, and nothing in the chunk states it, so this type deliberately
/// offers no `(row, column)` accessor — see the module docs' documented
/// uncertainty.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct VisCell {
    /// The tile's height origin.
    pub base: f32,
    /// World units per sample step.
    pub scale: f32,
    /// The 256 quantised samples, in stream order, `0` meaning "no value".
    pub samples: [u8; CELL_SAMPLES],
}

impl VisCell {
    /// The height of one sample, or `None` where the tile has no value.
    #[must_use]
    pub fn height(&self, index: usize) -> Option<f32> {
        match self.samples.get(index) {
            None | Some(0) => None,
            Some(&sample) => Some(self.base + f32::from(sample) * self.scale),
        }
    }
}

/// A parsed `VisData` chunk: a **quantised RLE height field**, not a
/// potentially-visible set.
///
/// The blob is **borrowed** — it is the on-disk bytes at their on-disk
/// stride — and cells are decoded on demand, the only way whose allocation is
/// `blob_size` rather than 64x it. `parse` allocates nothing; it does walk
/// every cell once to validate it, as the module docs state.
///
/// In use, this chunk **lowers** a terrain sub-block's minimum height to
/// `base + sample * scale` where a sample exists. It never raises a minimum and
/// never touches a maximum — an override layer that pushes the terrain's
/// conservative minimum down where something walkable or visible sits below
/// the terrain surface.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct VisDataChunk<'a> {
    /// The header's `f32`, carried **raw and uninterpreted**: a clearance in
    /// world units, [`RETAIL_HEIGHT_BIAS`] in retail data, physical meaning
    /// `UNKNOWN`.
    pub height_bias: f32,
    grid: VisGrid,
    blob: &'a [u8],
    cells_with_data: u32,
    slack: usize,
}

impl<'a> VisDataChunk<'a> {
    /// Parses a `VisData` chunk payload against the grid the map's terrain
    /// implies.
    ///
    /// `grid` is not in the chunk — see [`VisGrid`]. Every cell is decoded
    /// once here and discarded, which is what lets [`VisDataChunk::cell`] be
    /// a lookup afterwards.
    ///
    /// # Errors
    ///
    /// [`VisDataError::BadMagic`], [`VisDataError::UnsupportedVersion`],
    /// [`VisDataError::BlobShorterThanCellTable`],
    /// [`VisDataError::CellOffsetOutOfRange`], [`VisDataError::RunOverruns`],
    /// or [`VisDataError::Cursor`] for any truncation — including an RLE
    /// stream that runs off the end of the blob.
    pub fn parse(bytes: &'a [u8], grid: VisGrid) -> Result<Self, VisDataError> {
        let mut cur = Cursor::new(bytes);

        let magic = cur.u32_le()?;
        if magic != VISDATA_MAGIC {
            return Err(VisDataError::BadMagic { found: magic });
        }
        let version = cur.u32_le()?;
        if version != VISDATA_VERSION {
            return Err(VisDataError::UnsupportedVersion { found: version });
        }
        let height_bias = cur.f32_le()?;
        let blob_size = cur.u32_le()?;
        // `take` is the `16 + blob_size <= chunk_size` check.
        let blob = cur.take(usize_of(blob_size))?;

        // `W` and `H` come from the map bounds rather than from this chunk, so
        // the cell table is checked to fit in the blob.
        let table_len = grid.table_len();
        if blob.len() < table_len {
            return Err(VisDataError::BlobShorterThanCellTable {
                blob_size: u32_of(blob.len()),
                required: u32_of(table_len),
            });
        }

        let mut chunk = Self {
            height_bias,
            grid,
            blob,
            cells_with_data: 0,
            slack: 0,
        };

        // One validating pass: every cell must decode to exactly 256 samples.
        // The slack after the last stream is only reported.
        let mut end = table_len;
        let mut with_data = 0_u32;
        for index in 0..grid.cell_count() {
            let Some(offset) = chunk.offset_at(index)? else {
                continue;
            };
            let (_, cell_end) = chunk.decode_at(offset)?;
            end = end.max(cell_end);
            with_data = with_data.saturating_add(1);
        }
        chunk.cells_with_data = with_data;
        chunk.slack = blob.len().saturating_sub(end);
        Ok(chunk)
    }

    /// The grid this chunk was parsed against.
    #[must_use]
    pub const fn grid(&self) -> VisGrid {
        self.grid
    }

    /// The blob, borrowed: the cell table followed by the cell streams.
    #[must_use]
    pub const fn blob(&self) -> &'a [u8] {
        self.blob
    }

    /// How many of the grid's cells carry a height tile. The rest are
    /// [`EMPTY_CELL`].
    #[must_use]
    pub const fn cells_with_data(&self) -> u32 {
        self.cells_with_data
    }

    /// Bytes of the blob past the end of the last cell's stream.
    ///
    /// Reported rather than required — see the module docs' choices.
    #[must_use]
    pub const fn slack(&self) -> usize {
        self.slack
    }

    /// The cell table's entry for `(x, y)`, or `None` where it is
    /// [`EMPTY_CELL`].
    ///
    /// # Errors
    ///
    /// [`VisDataError::CellOutOfGrid`] if `(x, y)` is not on the grid.
    pub fn cell_offset(&self, x: u32, y: u32) -> Result<Option<u32>, VisDataError> {
        if x >= self.grid.width || y >= self.grid.height {
            return Err(VisDataError::CellOutOfGrid {
                x,
                y,
                width: self.grid.width,
                height: self.grid.height,
            });
        }
        // `y * width + x` with `y < height` and `x < width`, and
        // `width * height <= MAX_VIS_CELLS`: the saturation is unreachable.
        let index = usize_of(y)
            .saturating_mul(usize_of(self.grid.width))
            .saturating_add(usize_of(x));
        self.offset_at(index)
    }

    /// The height tile at `(x, y)`, or `None` where the cell is empty.
    ///
    /// # Errors
    ///
    /// [`VisDataError::CellOutOfGrid`] off the grid. The decode itself cannot
    /// fail on a chunk `parse` accepted — every cell was decoded there — but
    /// the same errors are surfaced rather than hidden behind a panic.
    pub fn cell(&self, x: u32, y: u32) -> Result<Option<VisCell>, VisDataError> {
        let Some(offset) = self.cell_offset(x, y)? else {
            return Ok(None);
        };
        let (cell, _) = self.decode_at(offset)?;
        Ok(Some(cell))
    }

    /// Reads cell-table entry `index`, which `parse` has already proved is
    /// inside the blob.
    fn offset_at(&self, index: usize) -> Result<Option<u32>, VisDataError> {
        let at = index.saturating_mul(CELL_ENTRY_LEN);
        let offset = Cursor::new(self.blob).at(at)?.u32_le()?;
        if offset == EMPTY_CELL {
            Ok(None)
        } else {
            Ok(Some(offset))
        }
    }

    /// Decodes one cell, answering it and the blob offset its stream ended
    /// at.
    fn decode_at(&self, offset: u32) -> Result<(VisCell, usize), VisDataError> {
        let start = usize_of(offset);
        // The `base`/`scale` pair must fit too: `offset + 8 <= blobSize`.
        let fits = start
            .checked_add(CELL_HEADER_LEN)
            .is_some_and(|end| end <= self.blob.len());
        if !fits {
            return Err(VisDataError::CellOffsetOutOfRange {
                offset,
                blob_size: u32_of(self.blob.len()),
            });
        }
        let mut cur = Cursor::new(self.blob).at(start)?;
        let base = cur.f32_le()?;
        let scale = cur.f32_le()?;
        let samples = decode_rle(&mut cur)?;
        // The cursor was opened at `start`, so its position is relative to
        // it; both terms are inside the blob, so this cannot saturate.
        let end = start.saturating_add(cur.position());
        Ok((
            VisCell {
                base,
                scale,
                samples,
            },
            end,
        ))
    }
}

/// The run-length decoder.
///
/// **Two equal bytes are the run marker**: emit each byte as it is read, and
/// when a byte equals the previous one, the byte after it is a repeat count
/// for that same value; a fresh pair is then needed before another run can
/// start. Decoding stops at 256 emitted samples.
///
/// The cursor is over the blob, so running past it is a
/// [`VisDataError::Cursor`].
fn decode_rle(cur: &mut Cursor<'_>) -> Result<[u8; CELL_SAMPLES], VisDataError> {
    let mut samples = [0_u8; CELL_SAMPLES];
    let mut emitted = 0_usize;
    let mut previous: Option<u8> = None;

    while emitted < CELL_SAMPLES {
        let byte = cur.u8()?;
        let mut run = 1_usize;
        if previous == Some(byte) {
            run = run.saturating_add(usize::from(cur.u8()?));
            // A run consumes the pair, so the next byte cannot extend it.
            previous = None;
        } else {
            previous = Some(byte);
        }
        let end = emitted.saturating_add(run);
        let Some(slice) = samples.get_mut(emitted..end) else {
            return Err(VisDataError::RunOverruns {
                emitted: u32_of(emitted),
                run: u32_of(run),
            });
        };
        slice.fill(byte);
        emitted = end;
    }
    Ok(samples)
}

/// Why [`VisDataChunk::parse`] or one of its accessors failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum VisDataError {
    /// A read ran past the end of the payload or the blob. **This is the
    /// error an RLE stream running off the end of the blob produces.**
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`VISDATA_MAGIC`].
    #[error("bad visdata magic: expected {VISDATA_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version word is not [`VISDATA_VERSION`].
    #[error("unsupported visdata version {found}: the client accepts exactly {VISDATA_VERSION}")]
    UnsupportedVersion {
        /// The version actually present.
        found: u32,
    },
    /// A grid dimension is zero. `terrain.rs` refuses the same thing for the
    /// same reason.
    #[error("visdata grid dimensions must both be non-zero")]
    GridDimZero,
    /// The grid exceeds [`MAX_VIS_CELLS`] — Eden's policy cap.
    #[error("visdata grid of {cells} cells exceeds the {max}-cell cap")]
    GridTooLarge {
        /// The grid's cell count.
        cells: u64,
        /// [`MAX_VIS_CELLS`].
        max: u64,
    },
    /// The blob cannot hold the `4 * W * H` cell table the grid requires.
    #[error("visdata blob is {blob_size} bytes, but its cell table needs {required}")]
    BlobShorterThanCellTable {
        /// The blob's size.
        blob_size: u32,
        /// `4 * W * H`.
        required: u32,
    },
    /// A cell offset, plus the 8-byte `base`/`scale` header that follows it,
    /// leaves the blob.
    #[error("visdata cell offset {offset} + 8 bytes leaves the {blob_size}-byte blob")]
    CellOffsetOutOfRange {
        /// The offset from the cell table.
        offset: u32,
        /// The blob's size.
        blob_size: u32,
    },
    /// An RLE run would emit past the 256th sample.
    #[error("visdata run of {run} at sample {emitted} overruns the {CELL_SAMPLES}-sample cell")]
    RunOverruns {
        /// Samples emitted before the run.
        emitted: u32,
        /// The run's length, including the byte that opened it.
        run: u32,
    },
    /// A cell was asked for that is not on the grid.
    #[error("visdata cell ({x}, {y}) is outside the {width}x{height} grid")]
    CellOutOfGrid {
        /// The x asked for.
        x: u32,
        /// The y asked for.
        y: u32,
        /// The grid's width.
        width: u32,
        /// The grid's height.
        height: u32,
    },
}

// ---------------------------------------------------------------------------
// Occluders -- baseId 21
// ---------------------------------------------------------------------------

/// The payload's 4-byte magic, read as a little-endian `u32`.
///
/// Disk bytes `42 43 55 46`. It reads as neither `BCUF` nor its reverse in
/// any sensible expansion, so — unlike `VISD` and `SGHT` — it is recorded as
/// a **constant, not a name**.
pub const OCCLUDERS_MAGIC: u32 = 0x4655_4342;

/// The only version accepted, compared for **exact equality**.
pub const OCCLUDERS_VERSION: u32 = 1;

/// The payload header: magic and version.
pub const OCCLUDERS_HEADER_LEN: usize = 8;

/// The fixed part of one occluder record: `u8 vertex_count`, `u32 id`. Full
/// stride `5 + 12 * vertex_count`.
///
/// ⚠ **The `u8` and the `u32` are in that order.** `u32 count; u8 flags` has
/// the same stride and is not the layout.
pub const OCCLUDER_HEADER_LEN: usize = 5;

/// On-disk size of one occluder vertex: three `f32`s.
pub const OCCLUDER_VERTEX_LEN: usize = 12;

/// The smallest payload [`OccludersChunk::parse`] accepts: 8 of magic and
/// version, a **bare** `0x00` tag, a zero `u16` count, and a **bare** `0xFF`.
///
/// It comes to **12**, and most retail Occluder chunks carry exactly that. The
/// two tags cost one byte each, not five — see the module docs on framing.
pub const OCCLUDERS_MIN_PAYLOAD_LEN: usize = OCCLUDERS_HEADER_LEN + 1 + 2 + 1;

const OCCLUDER_TAG_RECORDS: u8 = 0;
const OCCLUDER_TAG_END: u8 = 0xFF;

/// One occluder: a flat polygon, given as a closed vertex loop.
///
/// **Every retail record is a vertical wall quad** — four vertices, two
/// distinct heights, two horizontal positions each appearing twice. That is
/// what the *data* is; the *format* restricts neither the vertex count nor the
/// polygon, and this parser restricts neither either.
///
/// The horizontal plane is components **0 and 1**; component 2 is the height.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Occluder {
    /// The record's `u32`, carried **raw and uninterpreted**. It is `0` in
    /// retail data and its meaning is `UNKNOWN`.
    pub id: u32,
    /// Where this occluder's vertices start in
    /// [`OccludersChunk::vertices`].
    start: u32,
    /// How many it has. `4` in retail data.
    len: u32,
}

impl Occluder {
    /// How many vertices this occluder has.
    #[must_use]
    pub const fn vertex_count(&self) -> u32 {
        self.len
    }
}

/// A parsed `Occluders` chunk: a flat polygon list, and **near-empty in
/// retail**.
///
/// Few maps carry an occluder at all, and many that carry the chunk declare
/// `count == 0`. Vertices live in one flat arena, which holds Eden's expansion
/// to ≈2.4x.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct OccludersChunk {
    /// The occluders, in file order.
    pub occluders: Vec<Occluder>,
    /// The vertex arena [`Occluder`]s name runs of, `(c0, c1, c2)` with the
    /// horizontal plane in `c0`/`c1`.
    pub vertices: Vec<[f32; 3]>,
    /// How many bytes of the payload the walk consumed, ending after the
    /// bare `0xFF`. Reported, not required.
    pub consumed_bytes: usize,
}

impl OccludersChunk {
    /// Parses an `Occluders` chunk payload.
    ///
    /// ⚠ **This chunk uses the bare-tag framing**, so there is **no size field
    /// anywhere in it**. See the module docs.
    ///
    /// No region filter is applied: every occluder is accepted verbatim with no
    /// translation.
    ///
    /// # Errors
    ///
    /// [`OccludersError::BadMagic`], [`OccludersError::UnsupportedVersion`],
    /// [`OccludersError::UnexpectedTag`], or [`OccludersError::Cursor`] for
    /// any truncation or implausible count.
    pub fn parse(bytes: &[u8]) -> Result<Self, OccludersError> {
        let mut cur = Cursor::new(bytes);

        let magic = cur.u32_le()?;
        if magic != OCCLUDERS_MAGIC {
            return Err(OccludersError::BadMagic { found: magic });
        }
        let version = cur.u32_le()?;
        if version != OCCLUDERS_VERSION {
            return Err(OccludersError::UnsupportedVersion { found: version });
        }

        bare_tag(&mut cur, OCCLUDER_TAG_RECORDS)?;
        let declared = cur.u16_le()?;
        // The `u16` ceiling is 65,535 records, which needs a 327,687-byte
        // chunk to reach; bounding it against the 5 bytes an empty record
        // costs rejects the rest before a `Vec` is sized.
        let count = cur.bounded_count(usize::from(declared), OCCLUDER_HEADER_LEN)?;
        let mut occluders = Vec::with_capacity(count);
        let mut vertices: Vec<[f32; 3]> = Vec::new();

        for _ in 0..count {
            let vertex_count = cur.u8()?;
            let id = cur.u32_le()?;
            // A zero-vertex record is accepted: Eden builds no centroid. See
            // the module docs' choices.
            let vertex_count = cur.bounded_count(usize::from(vertex_count), OCCLUDER_VERTEX_LEN)?;
            let start = u32_of(vertices.len());
            for _ in 0..vertex_count {
                vertices.push([cur.f32_le()?, cur.f32_le()?, cur.f32_le()?]);
            }
            occluders.push(Occluder {
                id,
                start,
                len: u32_of(vertex_count),
            });
        }

        bare_tag(&mut cur, OCCLUDER_TAG_END)?;

        Ok(Self {
            occluders,
            vertices,
            consumed_bytes: cur.position(),
        })
    }

    /// One occluder's vertices.
    ///
    /// The range was validated at parse, so this never returns the empty
    /// slice for an occluder of this chunk that has vertices.
    #[must_use]
    pub fn vertices_of(&self, occluder: &Occluder) -> &[[f32; 3]] {
        slice_of(&self.vertices, occluder.start, occluder.len)
    }
}

/// Reads one **bare** sub-record tag: a single byte, with no size field.
///
/// The other framing, a tag with no size. It is a separate function from
/// [`sight_record`] precisely so the two framings cannot be confused at a call
/// site.
fn bare_tag(cur: &mut Cursor<'_>, expect: u8) -> Result<(), OccludersError> {
    let tag = cur.u8()?;
    if tag == expect {
        Ok(())
    } else {
        Err(OccludersError::UnexpectedTag {
            expected: expect,
            found: tag,
        })
    }
}

/// Why [`OccludersChunk::parse`] failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum OccludersError {
    /// A read ran past the end of the payload, or a count could not
    /// plausibly be satisfied by the bytes remaining.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`OCCLUDERS_MAGIC`].
    #[error("bad occluders magic: expected {OCCLUDERS_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version word is not [`OCCLUDERS_VERSION`].
    #[error(
        "unsupported occluders version {found}: the client accepts exactly {OCCLUDERS_VERSION}"
    )]
    UnsupportedVersion {
        /// The version actually present.
        found: u32,
    },
    /// A bare tag byte is not the one the walk expects. A missing `0xFF` is
    /// the only structural hazard this format has, there being no offsets in
    /// it.
    #[error("expected occluders tag {expected}, found tag {found}")]
    UnexpectedTag {
        /// The tag the walk requires here.
        expected: u8,
        /// The tag actually present.
        found: u8,
    },
}

#[cfg(test)]
mod tests;
