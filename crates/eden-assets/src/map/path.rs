//! The `Path` map chunk (`baseId` 8): the game's real collision geometry.
//!
//! The chunk *named* `Collision` ([`ChunkTag::Collision`](super::ChunkTag::Collision),
//! `baseId` 14) is empty in every retail map — nine bytes, both its counts
//! zero. A parser written against that tag reads nothing, correctly. What the
//! game collides and paths against lives here, in
//! [`ChunkTag::Path`](super::ChunkTag::Path).
//!
//! What the payload holds, per plane, is a **trapezoidal decomposition of
//! walkable 2-D space** — y-monotone quadrilaterals with two horizontal
//! edges, four direct neighbour links each — plus a Seidel **point-location
//! DAG** over it ([`XNode`], [`YNode`], [`SinkNode`]), and **portals**
//! stitching planes together. Plane 0 is the ground navmesh; every later
//! plane belongs to a placed prop ([`PlaneBinding`]). A separate layer of
//! static circular [`Obstacle`]s with its own spatial grid closes the chunk.
//!
//! It is not a triangle navmesh, not convex volumes, not a heightfield, and
//! there is **no z coordinate anywhere in this chunk**. Height is applied
//! much later and by a different subsystem; the simulation never queries
//! terrain height, so this parser deliberately acquires no terrain
//! dependency and needs no other chunk to parse — only the Props chunk to
//! *interpret* [`PlaneBinding::prop`].
//!
//! # Geometry is static; traversability is not
//!
//! This chunk **is** a statically baked structure, and this module hands out
//! an immutable parsed copy of it. That is not a licence to treat the result
//! as ready to query. Portal and layer blocking is **server-updated
//! runtime state**, and the on-disk `flags` byte is `0` in every retail portal
//! — nothing on disk encodes blocking at all. [`Portal::flags`] is carried
//! through raw for exactly that reason, and there is deliberately no
//! "traversable" field anywhere in this module: a query layer above it must
//! take this geometry *plus* live state, and must not bake the two together
//! at load.
//!
//! # Format
//!
//! GWToolbox++ and `OpenTyria` differ from this in the places noted below.
//! The pieces:
//!
//! - the record framing (`u8 tag`, `u32 size` at stage 2);
//! - the version header;
//! - the planes, tag 8;
//! - the plane header, tag 0;
//! - the trapezoids, tag 2;
//! - the X-nodes, tag 4;
//! - the Y-nodes, tag 5;
//! - the portals, tag 9;
//! - the prop indices, tag 12;
//! - the obstacles, tag 13.
//!
//! # The declared size is a bound, never a skip distance
//!
//! At stage 2 each record starts with `u8 tag` and `u32 size`. The size is
//! checked against what remains and is not used to advance: `record_header`
//! returns it *without* consuming it, and every array advances by
//! `count * stride`.
//!
//! **Tag 11 is not a special case.** It is merely the only record where the
//! two numbers differ: it declares `poly_count * 16` and holds
//! `poly_count * 8` bytes. A parser that skips by the declared size passes on
//! nine records and desynchronises on the tenth. The equality
//! `declared == count * stride` is *additionally* asserted on the records
//! where it holds, because that equality is what lets every allocation be
//! sized from an already-bounded record length.
//!
//! The one record whose declared size **is** a skip distance is tag 7: its tag
//! byte and contents carry nothing this module uses.
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input.** [`MIN_PAYLOAD_LEN`] = **59 bytes**: the
//!    12-byte header, then an empty tag-7 preamble, a tag-8 record declaring
//!    `plane_count = 0`, an empty tag-12 prop-index table, an empty tag-13
//!    obstacle grid, the fixed 5-byte tag-14 checksum, and the empty tag-0xFF
//!    terminator. All six records are mandatory, in that order, and a chunk
//!    holding
//!    only the 12-byte header is structurally well formed but not loadable. The
//!    constant is documentation and a test anchor: [`PathChunk::parse`] never
//!    gates on it and rejects a short payload through the cursor instead.
//! 2. **Maximum allocation.** This is the biggest
//!    allocation risk in the map format, and the shape of the risk is real:
//!    three multiplicative layers, all attacker-controlled. `plane_count` is
//!    a `u32` with **no bound in the format**; each plane's tag-0 header is
//!    eight more unbounded `u32` counts; and the strides run to 44 bytes.
//!    A 12-byte header plus a 32-byte plane header can *ask* for ~190 GB per
//!    plane, times 4 G planes.
//!
//!    **The heap this module allocates is bounded by `3 * input.len()`, and
//!    nothing is ever sized from a raw count.** Two structural facts get it
//!    there, and `maximum_allocation_is_bounded_by_three_times_the_input`
//!    pins both so a new field cannot move the bound silently:
//!
//!    - **Every array is bounded by its own record length.** For tags 1, 2,
//!      4, 5, 6, 9 and 10 `declared == count * stride`, and `record_header`
//!      has already validated `declared <= remaining`. Each count is
//!      additionally passed
//!      through [`eden_core::Cursor::bounded_count`], which does the
//!      `checked_mul` and rejects an implausible count *before* a `Vec` is
//!      sized. Tag 11 is bounded the same way against its consumed length.
//!      The widest expansion from disk to memory is **2x** ([`XNode`]:
//!      16 bytes to 32; [`YNode`]: 12 to 24); [`Trapezoid`] — by far the
//!      largest array — is **1x**, 44 bytes on disk and 44 in memory, which
//!      is why its sentinels are raw fields with accessors rather than
//!      `Option`s that would make it 64.
//!    - **`plane_count` is bounded by [`MIN_PLANE_LEN`]**, the 83 bytes a
//!      plane costs even when all seven of its arrays are empty. So
//!      `Vec<Plane>` holds at most `input.len() / 83` entries of
//!      `size_of::<Plane>()` bytes each, a ratio under 2.4.
//!
//!    The tag-1 vector pool contributes **zero**: it is borrowed from the
//!    input, never copied, and never retained — see the choices below.
//! 3. **Truncation.** Any short read is a hard [`PathError::Cursor`]. There
//!    is no partial success and no recovery. A truncation that lands on a tag
//!    byte surfaces as [`PathError::UnexpectedTag`] instead — the same
//!    all-or-nothing outcome.
//! 4. **Unknown version.** The version word must equal [`PATH_VERSION`]
//!    exactly; an unknown version would change strides silently, which is
//!    worse than refusing. The sequence word must not be the `0xFFFF_FFFF`
//!    sentinel ([`PathError::FastSaveSequence`]).
//! 5. **Invalid offset.** **There are no file-relative offsets in this
//!    chunk** — only counts and lengths relative to the cursor. Nothing here
//!    calls [`eden_core::Cursor::window`] or [`eden_core::Cursor::at`] with a
//!    value taken from the input except the vector-pool lookup, whose index
//!    is range-checked first. The *indices* are the whole attack surface, and
//!    every one of them is checked: see the choices below.
//!
//! # Deliberate choices
//!
//! - **Every index is range-checked**, including [`SinkNode::trapezoid`] and
//!   the tag-10 portal-trapezoid table. Both are [`PathError::IndexOutOfRange`]
//!   here. (`OpenTyria` checks the table one and not the sink one;
//!   GWToolbox++ checks neither.)
//! - **A root selector naming an empty array is rejected.** Tag 3 sets the
//!   plane's root to *element 0* of the array its byte selects, never an
//!   index. No retail plane has an empty root array, but the format does not
//!   rule one out, so this rejection is a residual risk stated rather than
//!   hidden. The alternative is a dangling root.
//! - **The tag-1 `Vec2f` pool is not retained.** It is per-plane, not
//!   map-wide: node positions are resolved into the node records and the pool
//!   is discarded. This module resolves [`XNode::pos`], [`XNode::dir`] and
//!   [`YNode::pos`] from a **borrowed** slice of the input and keeps nothing.
//! - **Trapezoid ids are not reconstructed.** A running id across every plane
//!   in the map is not on disk. A trapezoid's identity here is
//!   `(plane index, array index)`, which is what the file itself uses.
//! - **Portals are not paired.** Partners match on
//!   `(neighbour_plane, shared_id)`. That is a cross-plane fixup, not part of
//!   reading the on-disk format, so [`Portal`] carries the two fields and a
//!   consumer that wants pairs builds them. `shared_id` is an **opaque key**:
//!   it is *not* 1-indexed on disk and there is no `0xFFFF` null case, both
//!   of which GWToolbox++ asserts.
//!
//! # Corrections this module carries
//!
//! Three readings that look authoritative elsewhere are wrong, and following
//! any of them produces a parser that runs and is subtly incorrect:
//!
//! - **Sink child indices are `raw & 0x7FFF_FFFF`, not `raw & 0x3FFF_FFFF`.**
//!   Sinks are tagged by **bit 31 alone**; X and Y by bits 30–31. The masks
//!   agree for X and Y and diverge for any sink index `>= 0x4000_0000`. See
//!   `resolve_child`, which states the tag rule rather than a mask.
//! - **The four neighbour slots are `above[0], above[1], below[0], below[1]`
//!   in disk order**, and every link is reciprocated. This corrects
//!   `OpenTyria`'s `top_left`/`top_right` naming: the grouping is right, the
//!   names are not. Whether `above[0]` is the *left* of two split neighbours
//!   is unknown and this module does not claim it.
//! - **A plane's layer is a run-local counter over prop instances**, not
//!   `i - 1`. Those agree only when no prop contributes two consecutive
//!   planes, and many maps contain such runs. See `read_prop_indices`.
//!
//! **Do not port point location from GWToolbox++** if a query layer is built
//! on this: its trapezoid find descends one child per node, where both
//! children must be followed on an exact split. That descent is not in this
//! module — the on-disk format contains no descent — but the trap is one
//! function away from it.

use std::fmt;

use eden_core::{Cursor, CursorError};

/// The payload's own 4-byte magic, read as a little-endian `u32`.
///
/// Every retail stage-2 chunk starts with it.
pub const PATH_MAGIC: u32 = 0xEEFE_704C;

/// The only version accepted, compared for **exact equality**.
///
/// Every retail chunk holds `12`. Not a minimum: an unknown version would
/// change strides silently.
pub const PATH_VERSION: u32 = 12;

/// The sequence value that is refused — `OpenTyria` names it
/// `PATH_SEQUENCE_FAST_SAVE`.
///
/// A chunk carrying it is rejected here rather than loaded.
pub const FAST_SAVE_SEQUENCE: u32 = 0xFFFF_FFFF;

/// The payload header: magic, version, sequence.
pub const HEADER_LEN: usize = 12;

/// Bytes of sub-record header before every record in this chunk: a `u8` tag
/// and a `u32` size.
///
/// This is the width **at stage 2**, which is the only stage accepted here.
/// At stage 1 a record header is a bare tag byte with no size — that
/// is a different chunk's problem, and a second consumer must carry its own
/// stage rather than inherit this constant.
pub const RECORD_HEADER_LEN: usize = 5;

/// The tag-0 plane header: eight `u32` counts.
pub const PLANE_HEADER_LEN: usize = 32;

/// Bytes of a poly record that are **consumed** (tag 11).
///
/// The record *declares* [`POLY_DECLARED_LEN`] per poly — exactly twice this.
/// See the module docs on framing.
pub const POLY_DISK_LEN: usize = 8;

/// Bytes of a poly record the tag-11 header **declares**, per poly: `16`,
/// twice what is consumed.
pub const POLY_DECLARED_LEN: usize = 16;

/// On-disk size of one entry in the per-plane `Vec2f` pool (tag 1).
pub const VECTOR_DISK_LEN: usize = 8;

/// On-disk size of a trapezoid record (tag 2). A load-time id is not on disk.
pub const TRAPEZOID_DISK_LEN: usize = 44;

/// On-disk size of the tag-3 root selector record: one byte.
pub const ROOT_RECORD_LEN: usize = 1;

/// On-disk size of an X-node record (tag 4).
pub const X_NODE_DISK_LEN: usize = 16;

/// On-disk size of a Y-node record (tag 5).
pub const Y_NODE_DISK_LEN: usize = 12;

/// On-disk size of a sink-node record (tag 6): one `u32` trapezoid index.
pub const SINK_NODE_DISK_LEN: usize = 4;

/// On-disk size of a portal record (tag 9).
pub const PORTAL_DISK_LEN: usize = 9;

/// On-disk size of one entry in a plane's portal-trapezoid table (tag 10).
pub const PORTAL_TRAPEZOID_DISK_LEN: usize = 4;

/// The tag-12 prop-index record's header: a `u16` count.
pub const PROP_INDEX_HEADER_LEN: usize = 2;

/// The tag-13 obstacle record's header: `u16` grid width, height and
/// obstacle count.
pub const OBSTACLE_HEADER_LEN: usize = 6;

/// On-disk size of one obstacle grid cell: `u8 count`, `u16 first_index`.
pub const OBSTACLE_CELL_DISK_LEN: usize = 3;

/// On-disk size of one static obstacle: three `f32`s.
pub const OBSTACLE_DISK_LEN: usize = 12;

/// The tag-14 checksum record: a `u32` checksum and a `u8` flag, `5` bytes.
pub const CHECKSUM_RECORD_LEN: usize = 5;

/// The bytes one plane costs even when every array in it is empty: the
/// tag-0 header, the nine remaining record headers, and the one byte of
/// tag 3.
///
/// This is the stride `plane_count` is bounded against before `Vec<Plane>` is
/// sized — the format itself puts **no** bound on that `u32`, and it is the
/// outermost of the three multiplicative layers the module docs' point 2
/// describes. Derived rather than written down so it cannot drift from the
/// strides above; it comes to **83**.
pub const MIN_PLANE_LEN: usize = (RECORD_HEADER_LEN + PLANE_HEADER_LEN)
    + (RECORD_HEADER_LEN + ROOT_RECORD_LEN)
    + RECORD_HEADER_LEN * 8;

/// The smallest payload [`PathChunk::parse`] can accept: the 12-byte header
/// and the six mandatory records, all empty.
///
/// Derived from the constants above so a framing change moves it automatically;
/// it comes to **59**. A chunk of just the 12-byte header is structurally well
/// formed at that point but is not loadable — a preamble record is required.
pub const MIN_PAYLOAD_LEN: usize = HEADER_LEN
    + RECORD_HEADER_LEN
    + (RECORD_HEADER_LEN + 4)
    + (RECORD_HEADER_LEN + PROP_INDEX_HEADER_LEN)
    + (RECORD_HEADER_LEN + OBSTACLE_HEADER_LEN)
    + (RECORD_HEADER_LEN + CHECKSUM_RECORD_LEN)
    + RECORD_HEADER_LEN;

// Top-level record tags, in file order. Tag 7 is skipped by its size; this
// module still checks its tag byte, which costs nothing and catches a
// desynchronised walk one record earlier.
const TAG_PREAMBLE: u8 = 7;
const TAG_PLANES: u8 = 8;
const TAG_PROP_INDICES: u8 = 12;
const TAG_OBSTACLES: u8 = 13;
const TAG_CHECKSUM: u8 = 14;
const TAG_END: u8 = 0xFF;

// Per-plane record tags, in file order: 0, 11, 1, 2, 3, 4, 5, 6, 10, 9. That
// is not the numeric order, and a parser that walks them numerically
// desynchronises at once.
const TAG_PLANE_HEADER: u8 = 0;
const TAG_POLYS: u8 = 11;
const TAG_VECTORS: u8 = 1;
const TAG_TRAPEZOIDS: u8 = 2;
const TAG_ROOT: u8 = 3;
const TAG_X_NODES: u8 = 4;
const TAG_Y_NODES: u8 = 5;
const TAG_SINK_NODES: u8 = 6;
const TAG_PORTAL_TRAPEZOIDS: u8 = 10;
const TAG_PORTALS: u8 = 9;

/// The first raw child value that names a [`YNode`].
const FIRST_Y_NODE: u32 = 0x4000_0000;

/// The first raw child value that names a [`SinkNode`].
///
/// Sinks are tagged by **bit 31 alone**, so this is also the mask boundary
/// GWToolbox++ gets wrong — see the module docs' corrections.
const FIRST_SINK_NODE: u32 = 0x8000_0000;

/// The raw child value meaning "no child".
const NO_CHILD: u32 = 0xFFFF_FFFF;

/// Saturating `u32` -> `usize` for a count or index read from the file.
///
/// Infallible on every target Eden builds for; written as a `try_from` so a
/// 16-bit target saturates into a rejection by
/// [`eden_core::Cursor::bounded_count`] rather than truncating into a
/// plausible small count.
fn usize_of(v: u32) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

/// Saturating `usize` -> `u32` for the counters carried in [`PathError`].
///
/// Saturation is unreachable: every value passed here was itself read from
/// the file as a `u32`, or is bounded by a payload far under 4 GiB.
fn u32_of(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Which index a [`PathError::IndexOutOfRange`] is about.
///
/// One variant per index in the format, because they are the entire attack
/// surface: the chunk contains no file-relative offsets, so an index is the
/// only thing a hostile file can lie about.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum IndexKind {
    /// A trapezoid's neighbour (tag 2), against the plane's trapezoid count.
    Neighbour,
    /// A trapezoid's left or right portal (tag 2), against the plane's
    /// portal count.
    Portal,
    /// A vector-pool index named by an X- or Y-node (tags 4, 5).
    Vector,
    /// A point-location child, after its type tag is stripped (tags 4, 5),
    /// against the count of the array its tag selected.
    Child,
    /// The root node (tag 3), which is always element **0** of the array its
    /// selector byte chose — so this fires only when that array is empty.
    Root,
    /// A sink node's trapezoid (tag 6).
    SinkTrapezoid,
    /// An entry in a plane's portal-trapezoid table (tag 10).
    PortalTrapezoid,
    /// A portal's run `start + count` into that table (tag 9).
    PortalRun,
    /// A portal's destination plane (tag 9), against the chunk's plane count.
    /// **Not raised by the parser** (it is not bounded, `read_portal`); kept
    /// so the variant's meaning stays stable.
    NeighbourPlane,
    /// An obstacle grid cell's run `first + count` (tag 13).
    ObstacleRun,
}

impl fmt::Display for IndexKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Neighbour => "trapezoid neighbour",
            Self::Portal => "trapezoid portal",
            Self::Vector => "vector pool",
            Self::Child => "point-location child",
            Self::Root => "plane root",
            Self::SinkTrapezoid => "sink node trapezoid",
            Self::PortalTrapezoid => "portal trapezoid table",
            Self::PortalRun => "portal trapezoid run",
            Self::NeighbourPlane => "portal neighbour plane",
            Self::ObstacleRun => "obstacle grid run",
        };
        f.write_str(name)
    }
}

/// A reference to one node of a plane's point-location DAG.
///
/// The file stores these as **type-tagged `u32`s**: bit 31 alone marks a
/// sink, bits 30–31 mark an X- or Y-node, and `0xFFFF_FFFF` is null (modelled
/// as `Option<NodeRef>`). The index is resolved and range-checked here, so a
/// `NodeRef` reaching a consumer always names an element that exists.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NodeRef {
    /// An index into [`Plane::x_nodes`]: a cut along a trapezoid edge.
    X(u32),
    /// An index into [`Plane::y_nodes`]: a horizontal slab split.
    Y(u32),
    /// An index into [`Plane::sink_nodes`]: the containing cell.
    Sink(u32),
}

/// One cell of a plane's trapezoidal decomposition: a **y-monotone
/// quadrilateral** with two horizontal edges.
///
/// The disk order is `YT, YB, XTL, XTR, XBL, XBR` at +0x14…+0x28; the order
/// of the fields here is `XTL, XTR, YT, XBL, XBR, YB`.
///
/// In retail data `y_top >= y_bottom`, `x_top_left <= x_top_right` and
/// `x_bottom_left <= x_bottom_right`, so `+Y` is up and `+X` is right. Those
/// are **not** invariants this parser enforces: a degenerate quad is
/// geometry, not a framing error.
///
/// The sentinels are kept as raw fields with accessors rather than
/// `Option`s. This is the format's largest array by an order of magnitude,
/// and `[Option<u32>; 4]` alone would take the record from 44 bytes to 64 —
/// see the module docs' point 2.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Trapezoid {
    /// The four neighbour links, **in disk order**:
    /// `[above[0], above[1], below[0], below[1]]`, with
    /// [`Trapezoid::NO_NEIGHBOUR`] where the file held none.
    ///
    /// A neighbour in an *above* slot shares this cell's top edge, one in a
    /// *below* slot its bottom edge, and every link is reciprocated into the
    /// opposite half. The second slot of each pair is used only where an edge
    /// is shared by two cells, which is why a cell needs two "above" links at
    /// all. Prefer [`Trapezoid::above`] and [`Trapezoid::below`] to indexing
    /// this.
    pub neighbours: [u32; 4],
    /// `[left, right]` portal indices into [`Plane::portals`], with
    /// [`Trapezoid::NO_PORTAL`] where the file held none.
    pub portals: [u16; 2],
    /// `XTL` — the top edge's left x.
    pub x_top_left: f32,
    /// `XTR` — the top edge's right x.
    pub x_top_right: f32,
    /// `YT` — the y of the top edge. The greater of the two.
    pub y_top: f32,
    /// `XBL` — the bottom edge's left x.
    pub x_bottom_left: f32,
    /// `XBR` — the bottom edge's right x.
    pub x_bottom_right: f32,
    /// `YB` — the y of the bottom edge.
    pub y_bottom: f32,
}

impl Trapezoid {
    /// The value [`Trapezoid::neighbours`] holds for "no neighbour".
    pub const NO_NEIGHBOUR: u32 = 0xFFFF_FFFF;

    /// The value [`Trapezoid::portals`] holds for "no portal".
    pub const NO_PORTAL: u16 = 0xFFFF;

    /// The two cells sharing this one's **top** edge, as indices into
    /// [`Plane::trapezoids`].
    ///
    /// The second is `None` except where the edge is split between two
    /// cells.
    #[must_use]
    pub const fn above(&self) -> [Option<u32>; 2] {
        [neighbour(self.neighbours[0]), neighbour(self.neighbours[1])]
    }

    /// The two cells sharing this one's **bottom** edge, as indices into
    /// [`Plane::trapezoids`].
    #[must_use]
    pub const fn below(&self) -> [Option<u32>; 2] {
        [neighbour(self.neighbours[2]), neighbour(self.neighbours[3])]
    }

    /// The portal on this cell's left edge, as an index into
    /// [`Plane::portals`].
    #[must_use]
    pub const fn left_portal(&self) -> Option<u16> {
        portal(self.portals[0])
    }

    /// The portal on this cell's right edge, as an index into
    /// [`Plane::portals`].
    #[must_use]
    pub const fn right_portal(&self) -> Option<u16> {
        portal(self.portals[1])
    }
}

/// Maps [`Trapezoid::NO_NEIGHBOUR`] to `None`.
const fn neighbour(raw: u32) -> Option<u32> {
    if raw == Trapezoid::NO_NEIGHBOUR {
        None
    } else {
        Some(raw)
    }
}

/// Maps [`Trapezoid::NO_PORTAL`] to `None`.
const fn portal(raw: u16) -> Option<u16> {
    if raw == Trapezoid::NO_PORTAL {
        None
    } else {
        Some(raw)
    }
}

/// A point-location node that cuts a slab along a general direction.
///
/// The side test is `d = (y - pos.y) * dir.x - (x - pos.x) * dir.y`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct XNode {
    /// The node's position, resolved from the tag-1 pool.
    pub pos: [f32; 2],
    /// The cut's direction — **`endpoint - pos`, a subtraction**.
    ///
    /// The file stores an absolute endpoint, as a second pool index.
    /// Copying it through unchanged gives a tree that still *runs* (the side
    /// test is well defined for any vector) but partitions space wrongly.
    /// It is never the zero vector in retail data.
    pub dir: [f32; 2],
    /// The child taken when the side test is negative.
    pub left: Option<NodeRef>,
    /// The child taken when it is not.
    pub right: Option<NodeRef>,
}

/// A point-location node that cuts the plane into horizontal slabs at
/// `pos[1]`.
///
/// A Y-node carries **no direction** — that is what distinguishes it from an
/// [`XNode`] and what makes the whole structure the standard Seidel
/// point-location DAG.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct YNode {
    /// The node's position, resolved from the tag-1 pool. Only `pos[1]` is
    /// used by the split.
    pub pos: [f32; 2],
    /// The child above the split.
    pub above: Option<NodeRef>,
    /// The child below it.
    pub below: Option<NodeRef>,
}

/// A leaf of the point-location DAG: the trapezoid containing the query
/// point.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SinkNode {
    /// An index into [`Plane::trapezoids`].
    ///
    /// This module range-checks it.
    pub trapezoid: u32,
}

/// A one-way link from a run of this plane's trapezoids into another plane.
///
/// Portals pair on `(plane, shared_id)`; this module does not pair them — see
/// the module docs.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Portal {
    /// Where this portal's run starts in [`Plane::portal_trapezoids`].
    pub trapezoid_start: u16,
    /// How many entries of that table the run covers.
    ///
    /// `trapezoid_start + trapezoid_count <= portal_trapezoid_count` holds in
    /// every retail portal, and it is checked here.
    pub trapezoid_count: u16,
    /// The plane this portal leads to. **Not bounded by the plane count**
    /// (`read_portal`): an index past the planes is a portal with no partner,
    /// never an index to dereference.
    pub neighbour_plane: u16,
    /// The pairing key, used **only** for equality against the matching
    /// portal in `neighbour_plane`.
    ///
    /// Not 1-indexed, and `0xFFFF` is not a null sentinel. `0xFFFF` and `0`
    /// never occur in retail portals.
    pub shared_id: u16,
    /// Carried raw and uninterpreted.
    ///
    /// `0` in every retail portal — nothing on disk encodes blocking, because
    /// blocking is live server state. A pathing reference documents
    /// `flags & 0x04` as "skip during neighbour traversal"; whatever sets
    /// that bit, it is not this file.
    pub flags: u8,
}

/// Which prop instance a plane belongs to, and where in that prop's stack of
/// planes it sits.
///
/// Plane 0 is the ground navmesh over the terrain and has **no** binding.
/// Every other plane belongs to a placed prop: a multi-storey building
/// contributes several consecutive planes, numbered 0, 1, 2… within its own
/// run.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PlaneBinding {
    /// An index into the **Props chunk** (`baseId` 4) instance array.
    ///
    /// This module cannot check it against the prop count — it is handed the
    /// Path chunk's bytes and nothing else — so the index is carried raw and a
    /// consumer that owns the Props chunk must range-check it there.
    pub prop: u16,
    /// This plane's position within its prop's run of planes.
    ///
    /// A **run-local counter**, reset whenever the prop index changes — not
    /// `plane_index - 1`. The two agree only when no prop contributes two
    /// consecutive planes, and many maps contain such runs.
    pub layer: u32,
}

/// One plane: an independent trapezoidal decomposition with its own
/// point-location DAG.
///
/// Retail maps carry 1 to 189 of these.
#[derive(Clone, PartialEq, Debug)]
pub struct Plane {
    /// The prop instance this plane belongs to, or `None` for the ground
    /// plane — and for any plane the tag-12 table does not reach, which is
    /// possible in the format (`count <= plane_count`) though retail always
    /// has `count == plane_count` where any prop-borne plane exists.
    pub binding: Option<PlaneBinding>,
    /// The root of this plane's point-location DAG.
    ///
    /// Always element **0** of the array the tag-3 selector byte chose — the
    /// selector is a type, never an index. Retail always selects `1` (a
    /// [`YNode`]); `0` and `2` are allowed by the format.
    pub root: NodeRef,
    /// Tag 11, retained raw: contents unknown.
    ///
    /// GWCA records only *"elements of this array are 8 bytes"* and
    /// `OpenTyria` skips them.
    pub polys: Vec<[u8; POLY_DISK_LEN]>,
    /// Tag 2: the cells of the decomposition.
    pub trapezoids: Vec<Trapezoid>,
    /// Tag 4.
    pub x_nodes: Vec<XNode>,
    /// Tag 5.
    pub y_nodes: Vec<YNode>,
    /// Tag 6.
    pub sink_nodes: Vec<SinkNode>,
    /// Tag 10: the flat table [`Portal`] runs index into. Each entry is an
    /// index into [`Plane::trapezoids`].
    pub portal_trapezoids: Vec<u32>,
    /// Tag 9.
    pub portals: Vec<Portal>,
}

impl Plane {
    /// The trapezoids one portal covers, as indices into
    /// [`Plane::trapezoids`].
    ///
    /// Returns `None` only if `portal` does not belong to this plane; the run
    /// itself was range-checked at parse time.
    #[must_use]
    pub fn portal_trapezoids(&self, portal: &Portal) -> Option<&[u32]> {
        let start = usize::from(portal.trapezoid_start);
        let end = start.checked_add(usize::from(portal.trapezoid_count))?;
        self.portal_trapezoids.get(start..end)
    }
}

/// One static circular obstacle.
///
/// These are baked into the archive. The path search and the directional walk
/// never read them; movement simulation and the walkable test do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Obstacle {
    /// World x, the same space as the trapezoid coordinates.
    pub x: f32,
    /// World y.
    pub y: f32,
    /// Radius. Positive in retail data, up to about 526 — not a check this
    /// parser makes.
    pub radius: f32,
}

/// One cell of the obstacle grid: a run of [`ObstacleGrid::obstacles`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ObstacleCell {
    /// Index of the run's first obstacle.
    pub first: u16,
    /// How many obstacles the run holds. Checked here against the obstacle
    /// count.
    pub count: u8,
}

/// Tag 13: the static obstacles and the spatial grid over them.
///
/// It is mandatory.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct ObstacleGrid {
    /// Grid width in cells.
    pub width: u16,
    /// Grid height in cells.
    pub height: u16,
    /// `width * height` cells, in row-major file order.
    pub cells: Vec<ObstacleCell>,
    /// The obstacles the cells name runs of. Some retail maps carry none.
    pub obstacles: Vec<Obstacle>,
}

/// A parsed `Path` chunk payload: **static geometry only**.
///
/// See the module docs on why nothing here says whether a cell or a portal
/// can be traversed.
#[derive(Clone, PartialEq, Debug)]
pub struct PathChunk {
    /// The header's third word, carried raw. Never [`FAST_SAVE_SEQUENCE`].
    pub sequence: u32,
    /// The planes, in file order. Plane 0 is the ground navmesh.
    pub planes: Vec<Plane>,
    /// Tag 13.
    pub obstacles: ObstacleGrid,
    /// Tag 14's `u32`. It is not used at load, and this module does not verify
    /// anything with it. Non-zero in every retail chunk.
    pub checksum: u32,
    /// Tag 14's trailing byte. Its meaning is unknown.
    pub checksum_flag: bool,
    /// How many bytes of the payload the walk consumed.
    ///
    /// The walk ends at the tag-0xFF terminator. Trailing bytes after it are
    /// reported, not rejected.
    pub consumed_bytes: usize,
}

impl PathChunk {
    /// Parses a `Path` chunk payload.
    ///
    /// The payload is the raw bytes of the map container's
    /// [`ChunkTag::Path`](super::ChunkTag::Path) chunk at **stage 2** — see
    /// [`super::MapChunks`]. Retail ships each map twice, at stage 2 and
    /// stage 1; the stage-1 copy carries **no geometry** (a four-field header
    /// and nothing else).
    /// A stage-1 payload fails here at its first record header, which is one
    /// byte wide at that stage rather than five.
    ///
    /// # Errors
    ///
    /// [`PathError::BadMagic`], [`PathError::UnsupportedVersion`],
    /// [`PathError::FastSaveSequence`], [`PathError::UnexpectedTag`],
    /// [`PathError::DeclaredSizeOverruns`], [`PathError::SizeMismatch`],
    /// [`PathError::IndexOutOfRange`], [`PathError::BadRootSelector`],
    /// [`PathError::PropIndexCountExceedsPlanes`], or [`PathError::Cursor`]
    /// for any truncation or implausible count. See the module docs' five
    /// parser questions.
    pub fn parse(bytes: &[u8]) -> Result<Self, PathError> {
        let mut cur = Cursor::new(bytes);

        let magic = cur.u32_le()?;
        if magic != PATH_MAGIC {
            return Err(PathError::BadMagic { found: magic });
        }
        let version = cur.u32_le()?;
        if version != PATH_VERSION {
            return Err(PathError::UnsupportedVersion { found: version });
        }
        let sequence = cur.u32_le()?;
        if sequence == FAST_SAVE_SEQUENCE {
            return Err(PathError::FastSaveSequence);
        }

        // Tag 7, the preamble: the one record whose declared size *is* the
        // skip distance. Its contents are not used.
        let preamble = record_header(&mut cur, TAG_PREAMBLE)?;
        cur.skip(preamble)?;

        // Tag 8's declared size is validated as a bound by `record_header`
        // and then deliberately unused: it is not known to equal the computed
        // length here, and asserting it could reject a real map.
        let _planes_declared = record_header(&mut cur, TAG_PLANES)?;
        let plane_count = usize_of(cur.u32_le()?);
        // The outermost of the three multiplicative layers: `plane_count` has
        // no bound in the format at all. Bounding it against the 83 bytes an
        // empty plane costs is what keeps `Vec<Plane>` proportional to the
        // input rather than to a hostile `u32`.
        let plane_count = cur.bounded_count(plane_count, MIN_PLANE_LEN)?;
        let mut planes = Vec::with_capacity(plane_count);
        for _ in 0..plane_count {
            planes.push(parse_plane(&mut cur)?);
        }

        read_prop_indices(&mut cur, &mut planes)?;
        let obstacles = read_obstacles(&mut cur)?;

        let declared = record_header(&mut cur, TAG_CHECKSUM)?;
        expect_declared(TAG_CHECKSUM, declared, CHECKSUM_RECORD_LEN)?;
        let checksum = cur.u32_le()?;
        let checksum_flag = cur.u8()? != 0;

        let declared = record_header(&mut cur, TAG_END)?;
        expect_declared(TAG_END, declared, 0)?;

        Ok(Self {
            sequence,
            planes,
            obstacles,
            checksum,
            checksum_flag,
            consumed_bytes: cur.position(),
        })
    }
}

/// The eight `u32`s of a tag-0 plane header.
///
/// Held as `usize` because every one of them is immediately used as a count
/// or a bound. Not public: seven of the eight are recoverable from the
/// `Vec` lengths on [`Plane`], and the eighth — the vector-pool size — names
/// a pool that does not survive the plane it belongs to.
struct Counts {
    poly: usize,
    vector: usize,
    trapezoid: usize,
    x_node: usize,
    y_node: usize,
    sink_node: usize,
    portal: usize,
    portal_trapezoid: usize,
}

/// Reads one sub-record header — `u8 tag`, `u32 size` — and returns the
/// declared size **without consuming it**.
///
/// It validates that the declared payload fits in what remains and leaves the
/// cursor at the payload start. The declared size is a **bound**, and the
/// caller advances by a length it computes from the counts. See the module
/// docs.
fn record_header(cur: &mut Cursor<'_>, expect: u8) -> Result<usize, PathError> {
    let tag = cur.u8()?;
    if tag != expect {
        return Err(PathError::UnexpectedTag {
            expected: expect,
            found: tag,
        });
    }
    let declared = cur.u32_le()?;
    let available = cur.remaining();
    if usize_of(declared) > available {
        return Err(PathError::DeclaredSizeOverruns {
            tag,
            declared,
            available: u32_of(available),
        });
    }
    Ok(usize_of(declared))
}

/// Asserts a record's declared size equals the length its counts compute.
///
/// Holds for the nine per-plane records other than tag 11 and for tags 12,
/// 13, 14 and 0xFF. It is not framing — nothing advances by the declared size
/// — but it is what lets every allocation below be sized from a record length
/// the container walk has already bounded against the real buffer.
fn expect_declared(tag: u8, declared: usize, computed: usize) -> Result<(), PathError> {
    if declared == computed {
        Ok(())
    } else {
        Err(PathError::SizeMismatch {
            tag,
            declared: u32_of(declared),
            computed: u32_of(computed),
        })
    }
}

/// Range-checks one index, returning it unchanged.
fn check_index(kind: IndexKind, index: u32, count: usize) -> Result<u32, PathError> {
    if usize_of(index) < count {
        Ok(index)
    } else {
        Err(index_error(kind, index, count))
    }
}

/// Builds a [`PathError::IndexOutOfRange`].
fn index_error(kind: IndexKind, index: u32, count: usize) -> PathError {
    PathError::IndexOutOfRange {
        kind,
        index,
        count: u32_of(count),
    }
}

/// Reads one counted record array: its header, the `declared == count *
/// stride` check, then `count` records.
///
/// The order matters. [`eden_core::Cursor::bounded_count`] runs **before**
/// `Vec::with_capacity`, so an implausible count is rejected against the
/// bytes actually remaining rather than trusted; only then is the equality
/// checked and the allocation made.
fn read_records<T, F>(
    cur: &mut Cursor<'_>,
    tag: u8,
    count: usize,
    stride: usize,
    mut read: F,
) -> Result<Vec<T>, PathError>
where
    F: FnMut(&mut Cursor<'_>) -> Result<T, PathError>,
{
    let declared = record_header(cur, tag)?;
    let count = cur.bounded_count(count, stride)?;
    // `bounded_count` has already proved `count * stride` neither overflows
    // nor exceeds what remains, so the saturation is unreachable; it is here
    // only so this multiply cannot be the one that wraps.
    expect_declared(tag, declared, count.saturating_mul(stride))?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(read(cur)?);
    }
    Ok(out)
}

/// Parses one plane's ten records, in file order.
fn parse_plane(cur: &mut Cursor<'_>) -> Result<Plane, PathError> {
    let counts = read_plane_header(cur)?;
    let polys = read_polys(cur, counts.poly)?;
    let pool = read_vector_pool(cur, counts.vector)?;
    let trapezoids = read_records(
        cur,
        TAG_TRAPEZOIDS,
        counts.trapezoid,
        TRAPEZOID_DISK_LEN,
        |c| read_trapezoid(c, &counts),
    )?;
    let root = read_root(cur, &counts)?;
    let x_nodes = read_records(cur, TAG_X_NODES, counts.x_node, X_NODE_DISK_LEN, |c| {
        read_x_node(c, pool, &counts)
    })?;
    let y_nodes = read_records(cur, TAG_Y_NODES, counts.y_node, Y_NODE_DISK_LEN, |c| {
        read_y_node(c, pool, &counts)
    })?;
    let sink_nodes = read_records(
        cur,
        TAG_SINK_NODES,
        counts.sink_node,
        SINK_NODE_DISK_LEN,
        |c| {
            // Range-checked: the index is hostile input.
            let raw = c.u32_le()?;
            check_index(IndexKind::SinkTrapezoid, raw, counts.trapezoid)?;
            Ok(SinkNode { trapezoid: raw })
        },
    )?;
    let portal_trapezoids = read_records(
        cur,
        TAG_PORTAL_TRAPEZOIDS,
        counts.portal_trapezoid,
        PORTAL_TRAPEZOID_DISK_LEN,
        |c| {
            // Range-checked: the index is hostile input.
            let raw = c.u32_le()?;
            check_index(IndexKind::PortalTrapezoid, raw, counts.trapezoid)
        },
    )?;
    let portals = read_records(cur, TAG_PORTALS, counts.portal, PORTAL_DISK_LEN, |c| {
        read_portal(c, &counts)
    })?;

    Ok(Plane {
        binding: None,
        root,
        polys,
        trapezoids,
        x_nodes,
        y_nodes,
        sink_nodes,
        portal_trapezoids,
        portals,
    })
}

/// Tag 0: the eight counts every array in the plane is sized from.
fn read_plane_header(cur: &mut Cursor<'_>) -> Result<Counts, PathError> {
    let declared = record_header(cur, TAG_PLANE_HEADER)?;
    expect_declared(TAG_PLANE_HEADER, declared, PLANE_HEADER_LEN)?;
    let poly = usize_of(cur.u32_le()?);
    let vector = usize_of(cur.u32_le()?);
    let trapezoid = usize_of(cur.u32_le()?);
    let x_node = usize_of(cur.u32_le()?);
    let y_node = usize_of(cur.u32_le()?);
    let sink_node = usize_of(cur.u32_le()?);
    let portal = usize_of(cur.u32_le()?);
    let portal_trapezoid = usize_of(cur.u32_le()?);
    Ok(Counts {
        poly,
        vector,
        trapezoid,
        x_node,
        y_node,
        sink_node,
        portal,
        portal_trapezoid,
    })
}

/// Tag 11: the record where the declared size and the consumed length differ.
///
/// It declares `poly_count * 16` bytes and holds `poly_count * 8`. Both
/// numbers are checkable before allocating, and both are checked: the count
/// is bounded against the **consumed** stride, and the declared size against
/// twice it.
fn read_polys(cur: &mut Cursor<'_>, count: usize) -> Result<Vec<[u8; POLY_DISK_LEN]>, PathError> {
    let declared = record_header(cur, TAG_POLYS)?;
    let count = cur.bounded_count(count, POLY_DISK_LEN)?;
    // Unreachable saturation, as in `read_records`: `bounded_count` has
    // proved `count * 8` fits in what remains, so `count * 16` is at most
    // twice a value that fits in the buffer.
    expect_declared(TAG_POLYS, declared, count.saturating_mul(POLY_DECLARED_LEN))?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(cur.array::<POLY_DISK_LEN>()?);
    }
    Ok(out)
}

/// Tag 1: the plane's `Vec2f` pool, **borrowed, not copied**.
///
/// The pool exists only to turn the stored node indices into coordinates.
/// Returning a slice of the input rather than a `Vec` is what keeps it out of
/// the allocation bound entirely.
fn read_vector_pool<'a>(cur: &mut Cursor<'a>, count: usize) -> Result<&'a [u8], PathError> {
    let declared = record_header(cur, TAG_VECTORS)?;
    let count = cur.bounded_count(count, VECTOR_DISK_LEN)?;
    let bytes = count.saturating_mul(VECTOR_DISK_LEN);
    expect_declared(TAG_VECTORS, declared, bytes)?;
    Ok(cur.take(bytes)?)
}

/// Resolves one pool index into the coordinates it names.
///
/// `count` is the pool's element count from the tag-0 header, which the
/// tag-1 record's declared size has already been checked against — so it and
/// `pool.len() / 8` are the same number.
fn pool_vec(pool: &[u8], count: usize, index: u32) -> Result<[f32; 2], PathError> {
    if usize_of(index) >= count {
        return Err(index_error(IndexKind::Vector, index, count));
    }
    // `index < count` and the pool is exactly `count * 8` bytes, so this
    // offset is inside it; the saturation is unreachable and `Cursor::at`
    // bounds-checks the result regardless.
    let offset = usize_of(index).saturating_mul(VECTOR_DISK_LEN);
    let mut at = Cursor::new(pool).at(offset)?;
    let x = at.f32_le()?;
    let y = at.f32_le()?;
    Ok([x, y])
}

/// Resolves one type-tagged child index.
///
/// **The tag rule, not a mask**: `0xFFFF_FFFF` is null; bit 31 alone marks a
/// sink; below `0x4000_0000` is an X-node; the rest are Y-nodes. GWToolbox++
/// records the index as `raw & 0x3FFF_FFFF`, which agrees for X and Y and is
/// wrong for any sink index `>= 0x4000_0000`. No retail sink index reaches
/// that, so the mask is benign on retail data and wrong on the format.
fn resolve_child(raw: u32, counts: &Counts) -> Result<Option<NodeRef>, PathError> {
    if raw == NO_CHILD {
        return Ok(None);
    }
    // Each `wrapping_sub` is guarded by the branch it sits in, so neither can
    // wrap; they are written as subtractions rather than as masks so the tag
    // boundaries stay visible.
    let node = if raw >= FIRST_SINK_NODE {
        let index = raw.wrapping_sub(FIRST_SINK_NODE);
        NodeRef::Sink(check_index(IndexKind::Child, index, counts.sink_node)?)
    } else if raw < FIRST_Y_NODE {
        NodeRef::X(check_index(IndexKind::Child, raw, counts.x_node)?)
    } else {
        let index = raw.wrapping_sub(FIRST_Y_NODE);
        NodeRef::Y(check_index(IndexKind::Child, index, counts.y_node)?)
    };
    Ok(Some(node))
}

/// Tag 2: one 44-byte trapezoid, permuted into runtime field order.
fn read_trapezoid(cur: &mut Cursor<'_>, counts: &Counts) -> Result<Trapezoid, PathError> {
    let mut neighbours = [Trapezoid::NO_NEIGHBOUR; 4];
    for slot in &mut neighbours {
        let raw = cur.u32_le()?;
        if raw != Trapezoid::NO_NEIGHBOUR {
            check_index(IndexKind::Neighbour, raw, counts.trapezoid)?;
        }
        *slot = raw;
    }
    let mut portals = [Trapezoid::NO_PORTAL; 2];
    for slot in &mut portals {
        let raw = cur.u16_le()?;
        if raw != Trapezoid::NO_PORTAL {
            // Assumed: the index is plane-local like every other index in this
            // record.
            check_index(IndexKind::Portal, u32::from(raw), counts.portal)?;
        }
        *slot = raw;
    }
    // Disk order is YT, YB, XTL, XTR, XBL, XBR. The struct's order differs; the
    // reads are written out by name so it cannot be misread as a straight copy.
    let y_top = cur.f32_le()?;
    let y_bottom = cur.f32_le()?;
    let x_top_left = cur.f32_le()?;
    let x_top_right = cur.f32_le()?;
    let x_bottom_left = cur.f32_le()?;
    let x_bottom_right = cur.f32_le()?;
    Ok(Trapezoid {
        neighbours,
        portals,
        x_top_left,
        x_top_right,
        y_top,
        x_bottom_left,
        x_bottom_right,
        y_bottom,
    })
}

/// Tag 3: the root selector, which names a **type**, never an index.
fn read_root(cur: &mut Cursor<'_>, counts: &Counts) -> Result<NodeRef, PathError> {
    let declared = record_header(cur, TAG_ROOT)?;
    expect_declared(TAG_ROOT, declared, ROOT_RECORD_LEN)?;
    let selector = cur.u8()?;
    let (root, count) = match selector {
        0 => (NodeRef::X(0), counts.x_node),
        1 => (NodeRef::Y(0), counts.y_node),
        2 => (NodeRef::Sink(0), counts.sink_node),
        found => return Err(PathError::BadRootSelector { found }),
    };
    if count == 0 {
        return Err(index_error(IndexKind::Root, 0, 0));
    }
    Ok(root)
}

/// Tag 4: an X-node, with `dir` resolved by **subtraction**.
fn read_x_node(cur: &mut Cursor<'_>, pool: &[u8], counts: &Counts) -> Result<XNode, PathError> {
    let pos_index = cur.u32_le()?;
    let endpoint_index = cur.u32_le()?;
    let left = cur.u32_le()?;
    let right = cur.u32_le()?;
    let [pos_x, pos_y] = pool_vec(pool, counts.vector, pos_index)?;
    let [end_x, end_y] = pool_vec(pool, counts.vector, endpoint_index)?;
    Ok(XNode {
        pos: [pos_x, pos_y],
        dir: [end_x - pos_x, end_y - pos_y],
        left: resolve_child(left, counts)?,
        right: resolve_child(right, counts)?,
    })
}

/// Tag 5: a Y-node — a horizontal split, with no direction.
fn read_y_node(cur: &mut Cursor<'_>, pool: &[u8], counts: &Counts) -> Result<YNode, PathError> {
    let pos_index = cur.u32_le()?;
    let above = cur.u32_le()?;
    let below = cur.u32_le()?;
    Ok(YNode {
        pos: pool_vec(pool, counts.vector, pos_index)?,
        above: resolve_child(above, counts)?,
        below: resolve_child(below, counts)?,
    })
}

/// Tag 9: one portal, with its run into the tag-10 table range-checked.
///
/// The neighbour plane is NOT checked against the plane count: it is only
/// part of the `(neighbour_plane, shared_id)` pairing key, so an index past
/// the planes simply finds no partner. The bloat writes such an index when a
/// model's portal material exceeds its points' own materials
/// (`map::bloat::props`), so rejecting it refused maps the client loads.
fn read_portal(cur: &mut Cursor<'_>, counts: &Counts) -> Result<Portal, PathError> {
    let trapezoid_count = cur.u16_le()?;
    let trapezoid_start = cur.u16_le()?;
    let neighbour_plane = cur.u16_le()?;
    let shared_id = cur.u16_le()?;
    let flags = cur.u8()?;

    // Two `u16`s in a `u32`: the saturation is unreachable.
    let end = u32::from(trapezoid_start).saturating_add(u32::from(trapezoid_count));
    if usize_of(end) > counts.portal_trapezoid {
        return Err(index_error(
            IndexKind::PortalRun,
            end,
            counts.portal_trapezoid,
        ));
    }
    Ok(Portal {
        trapezoid_start,
        trapezoid_count,
        neighbour_plane,
        shared_id,
        flags,
    })
}

/// Tag 12: binds every plane after the first to a prop instance and a
/// **run-local** layer number.
///
/// The loop's entry `[0]` is read and discarded: plane 0 never has a prop.
/// `count == 0` occurs only in maps that have a single plane.
fn read_prop_indices(cur: &mut Cursor<'_>, planes: &mut [Plane]) -> Result<(), PathError> {
    let declared = record_header(cur, TAG_PROP_INDICES)?;
    let count = usize::from(cur.u16_le()?);
    // A `u16` count of `u16`s: neither multiply can overflow.
    let computed = PROP_INDEX_HEADER_LEN.saturating_add(count.saturating_mul(2));
    expect_declared(TAG_PROP_INDICES, declared, computed)?;
    // The table cannot name more planes than the chunk has.
    if count > planes.len() {
        return Err(PathError::PropIndexCountExceedsPlanes {
            count: u32_of(count),
            plane_count: u32_of(planes.len()),
        });
    }

    let mut layer = 0_u32;
    let mut previous: Option<u16> = None;
    for i in 0..count {
        let prop = cur.u16_le()?;
        if i == 0 {
            continue;
        }
        if previous != Some(prop) {
            layer = 0;
        }
        if let Some(plane) = planes.get_mut(i) {
            plane.binding = Some(PlaneBinding { prop, layer });
        }
        // `layer < count <= planes.len()`, so this cannot saturate.
        layer = layer.saturating_add(1);
        previous = Some(prop);
    }
    Ok(())
}

/// Tag 13: the static obstacles and their spatial grid.
fn read_obstacles(cur: &mut Cursor<'_>) -> Result<ObstacleGrid, PathError> {
    let declared = record_header(cur, TAG_OBSTACLES)?;
    let width = cur.u16_le()?;
    let height = cur.u16_le()?;
    let obstacle_count = cur.u16_le()?;

    // Two `u16`s multiply to at most `u32::MAX`, so this cannot overflow on
    // any target with a 32-bit `usize` or wider.
    let cell_count = usize::from(width).saturating_mul(usize::from(height));
    let cell_count = cur.bounded_count(cell_count, OBSTACLE_CELL_DISK_LEN)?;
    let cell_bytes = cell_count.saturating_mul(OBSTACLE_CELL_DISK_LEN);
    let obstacle_bytes = usize::from(obstacle_count).saturating_mul(OBSTACLE_DISK_LEN);
    expect_declared(
        TAG_OBSTACLES,
        declared,
        OBSTACLE_HEADER_LEN
            .saturating_add(cell_bytes)
            .saturating_add(obstacle_bytes),
    )?;

    let mut cells = Vec::with_capacity(cell_count);
    for _ in 0..cell_count {
        let count = cur.u8()?;
        let first = cur.u16_le()?;
        // A `u16` plus a `u8` in a `u32`: unreachable saturation.
        let end = u32::from(first).saturating_add(u32::from(count));
        if end > u32::from(obstacle_count) {
            return Err(index_error(
                IndexKind::ObstacleRun,
                end,
                usize::from(obstacle_count),
            ));
        }
        cells.push(ObstacleCell { first, count });
    }

    let obstacle_count = cur.bounded_count(usize::from(obstacle_count), OBSTACLE_DISK_LEN)?;
    let mut obstacles = Vec::with_capacity(obstacle_count);
    for _ in 0..obstacle_count {
        let x = cur.f32_le()?;
        let y = cur.f32_le()?;
        let radius = cur.f32_le()?;
        obstacles.push(Obstacle { x, y, radius });
    }

    Ok(ObstacleGrid {
        width,
        height,
        cells,
        obstacles,
    })
}

/// Why [`PathChunk::parse`] failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PathError {
    /// A read ran past the end of the payload, or a count could not
    /// plausibly be satisfied by the bytes remaining.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`PATH_MAGIC`].
    #[error("bad path magic: expected {PATH_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version word is not [`PATH_VERSION`].
    #[error("unsupported path version {found}: the client accepts exactly {PATH_VERSION}")]
    UnsupportedVersion {
        /// The version actually present.
        found: u32,
    },
    /// The sequence word is the refused sentinel.
    #[error("path sequence is the fast-save sentinel {FAST_SAVE_SEQUENCE:#010x}")]
    FastSaveSequence,
    /// A record header carries a tag the fixed import order does not expect.
    #[error("expected record tag {expected}, found tag {found}")]
    UnexpectedTag {
        /// The tag the import order requires here.
        expected: u8,
        /// The tag actually present.
        found: u8,
    },
    /// A record's declared size runs past the end of the payload.
    #[error("record {tag}: declared size {declared} overruns the {available} bytes left")]
    DeclaredSizeOverruns {
        /// The record's tag.
        tag: u8,
        /// The size it declared.
        declared: u32,
        /// Bytes actually left after its header.
        available: u32,
    },
    /// A record's declared size disagrees with the length its counts
    /// compute. **Not** a framing failure — see `expect_declared`.
    #[error("record {tag}: declared size {declared}, but its counts compute {computed}")]
    SizeMismatch {
        /// The record's tag.
        tag: u8,
        /// The size it declared.
        declared: u32,
        /// The length its counts compute. For tag 11 this is
        /// `poly_count * 16`, twice what the record consumes.
        computed: u32,
    },
    /// An index names an element that does not exist.
    #[error("{kind} index {index} is out of range: {count} available")]
    IndexOutOfRange {
        /// Which index.
        kind: IndexKind,
        /// The value read, or for a run, its exclusive end.
        index: u32,
        /// How many elements the array it names actually holds.
        count: u32,
    },
    /// The tag-3 root selector is not `0` (X), `1` (Y) or `2` (sink).
    #[error("root selector {found} is not 0 (x-node), 1 (y-node) or 2 (sink)")]
    BadRootSelector {
        /// The byte actually present.
        found: u8,
    },
    /// The tag-12 prop-index table names more planes than the chunk has.
    #[error("prop-index table names {count} planes, but the chunk has {plane_count}")]
    PropIndexCountExceedsPlanes {
        /// The table's count.
        count: u32,
        /// The chunk's plane count.
        plane_count: u32,
    },
}

#[cfg(test)]
mod tests;
