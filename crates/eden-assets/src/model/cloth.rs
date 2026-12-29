//! The cloth section of the `0x0BB8 → 0x0FA0` expansion.
//!
//! The file service never serves the renderable `0x0FA0` form of a model; it is
//! built from `0x0BB8`, and most of that walk is byte copies. Cloth is not.
//!
//! [`expand_cloth`] takes the block starting at its 8-byte prologue and appends
//! the expanded form to `out`, returning the bytes it consumed so a one-pass
//! walk can advance its cursor. The output is the `0x2E`-stride table
//! [`super::chunk`] already knows how to skip —
//! [`super::chunk::TABLE_2E_STRIDE`] is this module's
//! [`CLOTH_RECORD_OUT_LEN`].
//!
//! # The no-reduction form
//!
//! **This module always emits the *no-reduction* form, and for most models that
//! is not what retail contains:**
//!
//! * Retail usually holds a decimated mesh, a second constraint set and a
//!   barycentric LOD table alongside the full one.
//! * The decimator is not reimplemented — see "What is not here" — so this
//!   module sets [`FLAG_NO_REDUCTION`] in the emitted record and leaves the four
//!   reduction-derived counts at zero.
//! * **What is lost is the cloth's own LOD**, nothing else. The rendered
//!   geometry of a model lives in its geosets, not here. Retail holds records in
//!   this form too, so it is not one invented here.
//! * The emitted record therefore **differs from retail bytes** for a record
//!   retail decimated, and **is byte-identical** for one it did not. Both are
//!   valid `0x2E` records by construction: `d`, `constraint1_count`,
//!   `reduced_vertex_count` and `reduced_index_count` are zero on both sides
//!   of the size rule.
//!
//! A reducible record is **not** an error. Returning one would refuse about
//! 11 % of all models over a level-of-detail table.
//!
//! # The rounding model — do not "simplify" it
//!
//! Not every intermediate is rounded alike:
//!
//! 1. **Each vector delta rounds to `f32` individually.**
//! 2. **A sum of squares does not.** The three products and their two sums
//!    round **once**, as `(dx*dx + dy*dy) + dz*dz`.
//!
//! Only `rest_length` is affected here: rounding the squares individually, or
//! leaving the deltas unrounded, gives other rest lengths than retail's.
//!
//! # What is not here
//!
//! * **The decimator.** It is derived geometry rather than a decode: a
//!   locked-set edge-collapse progressive mesh whose *collapse order* would have
//!   to match exactly, since one reordered collapse diverges every array
//!   downstream of it.
//! * Consequently the vertex compaction and the barycentric LOD builder are
//!   absent too: both take the decimator's output as input.
//! * The meaning of the three `u32` arrays, of record `+0x08`/`+0x0D`/`+0x11`,
//!   and of cloth obstacle type. All are copied, none is interpreted.
//!
//! # Untrusted input
//!
//! 1. **Minimum valid input.** Eight prologue bytes with a non-zero record
//!    count, then at least one `0x1F`-byte record whose seven arrays are all
//!    empty — 39 bytes. A zero record count is [`ClothError::ZeroRecordCount`],
//!    and [`super::bloat`] then stores the model without `0x0FA0`.
//! 2. **Maximum allocation.** `O(byte_size)`. Every array length is a count
//!    multiplied by a non-zero stride and validated against the record window,
//!    and the only array this module *creates* is the constraint set, bounded
//!    at six edges per triangle — `2 × index_count` springs of 8 bytes against
//!    `2 × index_count` input bytes. The no-reduction form emitted here omits
//!    the four reduction arrays.
//! 3. **Truncation.** Every read goes through [`Cursor`], so a short block is
//!    [`ClothError::Cursor`] and `out` is truncated back to the length it had
//!    on entry. A partially written block never escapes.
//! 4. **Unknown version.** The cloth block carries no version word. The
//!    enclosing chunk's `0x26` is checked by [`super::geoset_count`]; nothing
//!    is version-gated here.
//! 5. **Invalid offset.** There are none. The record header is followed by
//!    seven arrays laid end to end with no offset table anywhere, exactly as
//!    the geoset array is.
//!
//! # Bounds on the input
//!
//! Each record is sized from its own fields, so [`expand_cloth`] requires the
//! walk to land **exactly** on `byte_size`
//! ([`ClothError::RecordWalkLength`]). A record whose counts overstate its size
//! would otherwise read straight past the chunk. This is the most important
//! line in the file.
//!
//! Four more that Eden rejects:
//!
//! | Bound | Why |
//! |---|---|
//! | `uv_set_count <= `[`MAX_UV_SETS`] | A `u8` used as `1 << n`; above 24 `gr_fvf` overflows |
//! | `lock_count <= vertex_count` | Else the soft-lock count underflows |
//! | `index_count % 3 == 0`, both counts non-zero | The adjacency calculation needs it |
//! | indices `< vertex_count`, soft locks in `lock_count..vertex_count` | They index arrays |
//!
//! And one that could have been clamped instead: a constraint length must be
//! above `1e-3` and finite. Refusing the record is strictly better; the minimum
//! rest length across the retail sample is `0.0886`, three orders of magnitude
//! clear of the bound.
//!
//! # Edge order
//!
//! The edge table is emitted in insertion order.
//!
//! A *second*, position-welded edge table (`eps = 0.1f`) is not built. Assumed:
//! it is for the decimator.

use std::collections::{HashMap, HashSet};

use eden_core::{Cursor, CursorError};

/// Bytes of prologue before the record array: `u32 byte_size`, `u32 count`.
///
/// `byte_size` is the input array's length; the **output holds** the
/// expansion's length there and `count` unchanged. Eden's
/// [`super::chunk::walk_table_2e`](super::chunk) reads the count at `+0x04`
/// and ignores `+0x00`, which is correct for both forms.
pub const CLOTH_PROLOGUE_LEN: usize = 8;

/// Fixed part of one input record, before its seven arrays.
pub const CLOTH_RECORD_IN_LEN: usize = 0x1F;

/// Fixed part of one output record, before its arrays.
///
/// Equal to [`super::chunk::TABLE_2E_STRIDE`], which comes from the
/// consumer side.
pub const CLOTH_RECORD_OUT_LEN: usize = 0x2E;

/// Record `flags` bit that suppresses the decimated mesh and its LOD table.
///
/// This module always sets it. See the module docs.
pub const FLAG_NO_REDUCTION: u8 = 0x02;

/// Record `flags` bit selecting `vertex_count`, rather than `lock_count`, as
/// the length of the third `u32` array.
pub const FLAG_BLOCK_C_PER_VERTEX: u8 = 0x40;

/// Largest `uv_set_count` accepted.
///
/// `GR_FVF` has eight texcoord bits and the FVF select builds the same
/// `((1 << n) - 1) << 8 | 1` expression from this field.
pub const MAX_UV_SETS: u8 = 8;

/// Bytes a vertex carries before its UV sets: three floats.
const VERTEX_POSITION_LEN: usize = 12;

/// Bytes each UV set adds to the vertex stride.
const UV_SET_LEN: usize = 8;

/// Bytes of one obstacle record.
const OBSTACLE_LEN: usize = 0x24;

/// Bytes of one soft-lock entry: `u16 vertex_index`, `u8 weight`.
const SOFT_LOCK_LEN: usize = 3;

/// Shortest rest length tolerated: a distance must be above `1e-3` and finite.
const MIN_REST_LENGTH: f32 = 1e-3;

/// Why a cloth block could not be expanded.
///
/// Every variant carries **structural fields**, not formatted strings, so a
/// diagnostic can read the numbers without first knowing the variant.
///
/// `Eq` is deliberately absent: [`ClothError::DegenerateConstraint`] carries
/// the offending `f32`, and reporting the number that failed the bound is worth
/// more than a total equality this crate has no caller for.
#[derive(Clone, Copy, PartialEq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ClothError {
    /// A read ran past the end of the block or of one record's window.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// The prologue declared no records.
    #[error("the cloth block declares no records")]
    ZeroRecordCount,

    /// The record walk did not land exactly on the prologue's `byte_size`.
    ///
    /// See the module docs.
    #[error("cloth records consumed {consumed} bytes, the prologue declares {byte_size}")]
    RecordWalkLength {
        /// The prologue's `+0x00`.
        byte_size: u32,
        /// What walking `count` records actually consumed.
        consumed: u32,
    },

    /// `uv_set_count` exceeds [`MAX_UV_SETS`].
    #[error("cloth record {record}: {uv_set_count} UV sets, max {MAX_UV_SETS}")]
    TooManyUvSets {
        /// Position in the record array.
        record: u32,
        /// Record `+0x13`.
        uv_set_count: u8,
    },

    /// `lock_count > vertex_count`, which would underflow the soft-lock count.
    #[error("cloth record {record}: {lock_count} locked vertices of {vertex_count}")]
    LockCountExceedsVertices {
        /// Position in the record array.
        record: u32,
        /// Record `+0x1A`.
        lock_count: u16,
        /// Record `+0x14`.
        vertex_count: u16,
    },

    /// `vertex_count` or `index_count` was zero.
    #[error("cloth record {record}: required count `{field}` is zero")]
    ZeroCount {
        /// Position in the record array.
        record: u32,
        /// Either `vertex_count` or `index_count`.
        field: &'static str,
    },

    /// `index_count` is not a whole number of triangles.
    /// The adjacency calculation needs whole triangles.
    #[error("cloth record {record}: index count {index_count} is not a multiple of three")]
    IndexCountNotTriples {
        /// Position in the record array.
        record: u32,
        /// Record `+0x16`.
        index_count: u32,
    },

    /// An index names a vertex the record does not have.
    #[error("cloth record {record}: index {index} but only {vertex_count} vertices")]
    IndexOutOfRange {
        /// Position in the record array.
        record: u32,
        /// The offending index.
        index: u16,
        /// Record `+0x14`.
        vertex_count: u16,
    },

    /// A soft-lock entry names a vertex outside `lock_count..vertex_count`.
    /// The expanded array is indexed by `vertex_index - lock_count`.
    #[error(
        "cloth record {record}: soft lock on vertex {index}, outside {lock_count}..{vertex_count}"
    )]
    SoftLockOutOfRange {
        /// Position in the record array.
        record: u32,
        /// The offending vertex index.
        index: u16,
        /// Record `+0x1A`.
        lock_count: u16,
        /// Record `+0x14`.
        vertex_count: u16,
    },

    /// Two vertices joined by a constraint are coincident, or their distance
    /// is not finite.
    #[error("cloth record {record}: constraint ({v0}, {v1}) has degenerate length {length}")]
    DegenerateConstraint {
        /// Position in the record array.
        record: u32,
        /// Lower vertex index of the edge.
        v0: u16,
        /// Higher vertex index of the edge.
        v1: u16,
        /// The rest length that failed the bound.
        length: f32,
    },

    /// More constraints than the output record's `u16` count can hold.
    #[error("cloth record {record}: {count} constraints, max {max}", max = u16::MAX)]
    TooManyConstraints {
        /// Position in the record array.
        record: u32,
        /// Constraints the edge builder produced.
        count: usize,
    },

    /// A size computation overflowed `usize`.
    #[error("cloth record {record}: size computation overflowed")]
    SizeOverflow {
        /// Position in the record array, or `u32::MAX` for the block itself.
        record: u32,
    },
}

/// One parsed input record: its header fields and borrowed array slices.
///
/// Where a field has no name it is named for its offset, as [`super::chunk`]
/// names the sections it skips — a stride is not a semantic.
#[derive(Clone, Copy, Debug)]
struct RecordIn<'a> {
    /// `+0x00`, length of [`RecordIn::block_a`] in `u32`s.
    count_a: u32,
    /// `+0x04`, length of [`RecordIn::block_b`] in `u32`s.
    count_b: u32,
    /// `+0x08`, opaque; copied.
    material_index: u32,
    /// `+0x0C`.
    flags: u8,
    /// `+0x0D`, opaque; copied. Unaligned in both forms.
    at_0d: u32,
    /// `+0x11`, opaque; copied.
    at_11: u8,
    /// `+0x12`. Non-zero makes the constraint builder emit bend springs too.
    bend: u8,
    /// `+0x13`.
    uv_set_count: u8,
    /// `+0x14`.
    vertex_count: u16,
    /// `+0x16`. Unaligned in both forms.
    index_count: u32,
    /// `+0x1A`, the pinned-vertex prefix. Widened to `u32` on output.
    lock_count: u16,
    /// `+0x1C`. Widened to `u32` on output.
    obstacle_count: u8,
    /// `+0x1D`. Does **not** survive into the output record; `+0x22` carries
    /// the expanded array's own length instead.
    soft_lock_count: u16,
    /// Bytes per vertex: [`VERTEX_POSITION_LEN`] plus [`UV_SET_LEN`] per set.
    stride: usize,
    /// First array: `count_a` `u32`s.
    block_a: &'a [u8],
    /// Second array: `count_b` `u32`s.
    block_b: &'a [u8],
    /// Third array: `vertex_count` or `lock_count` `u32`s, per
    /// [`FLAG_BLOCK_C_PER_VERTEX`].
    block_c: &'a [u8],
    /// `vertex_count × stride` bytes; each begins with three floats.
    vertices: &'a [u8],
    /// `index_count` `u16`s.
    indices: &'a [u8],
    /// `obstacle_count` records of [`OBSTACLE_LEN`].
    obstacles: &'a [u8],
    /// `soft_lock_count` entries of [`SOFT_LOCK_LEN`].
    soft_locks: &'a [u8],
}

/// Expand the cloth block of a `0x0BB8` geometry chunk into its `0x0FA0` form.
///
/// `src` starts at the 8-byte prologue and may run to the end of the chunk;
/// only `CLOTH_PROLOGUE_LEN + byte_size` bytes of it are read. The expansion
/// is appended to `out`, and the returned count is what a one-pass walk should
/// advance its cursor by.
///
/// The emitted form is the no-reduction one — see the module docs for what that
/// costs and why it is not an error.
///
/// # Errors
///
/// [`ClothError`], and `out` is truncated back to the length it had on entry
/// so a partially written block never escapes.
pub fn expand_cloth(src: &[u8], out: &mut Vec<u8>) -> Result<usize, ClothError> {
    let mark = out.len();
    match expand_inner(src, out, mark) {
        Ok(consumed) => Ok(consumed),
        Err(err) => {
            out.truncate(mark);
            Err(err)
        }
    }
}

fn expand_inner(src: &[u8], out: &mut Vec<u8>, mark: usize) -> Result<usize, ClothError> {
    let mut cur = Cursor::new(src);
    let prologue = cur.take(CLOTH_PROLOGUE_LEN)?;
    let byte_size = {
        let mut p = Cursor::new(prologue);
        p.u32_le()?
    };
    let count = {
        let mut p = Cursor::new(prologue);
        p.skip(4)?;
        p.u32_le()?
    };
    if count == 0 {
        return Err(ClothError::ZeroRecordCount);
    }

    let byte_size_usize =
        usize::try_from(byte_size).map_err(|_| ClothError::SizeOverflow { record: u32::MAX })?;
    // Bound the record array before walking it. `take` validates the length
    // against what is actually present, so a `byte_size` larger than the chunk
    // is `Cursor` rather than a wild read.
    let records = cur.take(byte_size_usize)?;

    out.extend_from_slice(prologue);
    let after_prologue = out.len();

    let mut walk = Cursor::new(records);
    for record in 0..count {
        let rec = parse_record(&mut walk, record)?;
        expand_record(&rec, record, out)?;
    }

    let consumed = u32::try_from(walk.position())
        .map_err(|_| ClothError::SizeOverflow { record: u32::MAX })?;
    if consumed != byte_size {
        return Err(ClothError::RecordWalkLength {
            byte_size,
            consumed,
        });
    }

    // The back-patch: `prologue[0]` becomes the expansion's own length.
    let expansion = out
        .len()
        .checked_sub(after_prologue)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(ClothError::SizeOverflow { record: u32::MAX })?;
    let patch = mark
        .checked_add(4)
        .and_then(|end| out.get_mut(mark..end))
        .ok_or(ClothError::SizeOverflow { record: u32::MAX })?;
    patch.copy_from_slice(&expansion.to_le_bytes());

    CLOTH_PROLOGUE_LEN
        .checked_add(byte_size_usize)
        .ok_or(ClothError::SizeOverflow { record: u32::MAX })
}

/// Read one `0x1F`-byte header and borrow its seven arrays, advancing `cur`
/// past all of it.
#[allow(
    clippy::similar_names,
    reason = "a field whose meaning is not known is named for its place in the record, so \
        the names are alike"
)]
fn parse_record<'a>(cur: &mut Cursor<'a>, record: u32) -> Result<RecordIn<'a>, ClothError> {
    let header = cur.take(CLOTH_RECORD_IN_LEN)?;
    let mut h = Cursor::new(header);
    let count_a = h.u32_le()?;
    let count_b = h.u32_le()?;
    let material_index = h.u32_le()?;
    let flags = h.u8()?;
    let at_0d = h.u32_le()?;
    let at_11 = h.u8()?;
    let bend = h.u8()?;
    let uv_set_count = h.u8()?;
    let vertex_count = h.u16_le()?;
    let index_count = h.u32_le()?;
    let lock_count = h.u16_le()?;
    let obstacle_count = h.u8()?;
    let soft_lock_count = h.u16_le()?;

    if uv_set_count > MAX_UV_SETS {
        return Err(ClothError::TooManyUvSets {
            record,
            uv_set_count,
        });
    }
    if lock_count > vertex_count {
        return Err(ClothError::LockCountExceedsVertices {
            record,
            lock_count,
            vertex_count,
        });
    }
    if vertex_count == 0 {
        return Err(ClothError::ZeroCount {
            record,
            field: "vertex_count",
        });
    }
    if index_count == 0 {
        return Err(ClothError::ZeroCount {
            record,
            field: "index_count",
        });
    }
    if index_count % 3 != 0 {
        return Err(ClothError::IndexCountNotTriples {
            record,
            index_count,
        });
    }

    let stride = usize::from(uv_set_count)
        .checked_mul(UV_SET_LEN)
        .and_then(|uv| uv.checked_add(VERTEX_POSITION_LEN))
        .ok_or(ClothError::SizeOverflow { record })?;
    let block_c_count = if flags & FLAG_BLOCK_C_PER_VERTEX == 0 {
        u32::from(lock_count)
    } else {
        u32::from(vertex_count)
    };

    let block_a = take_scaled(cur, record, count_a, 4)?;
    let block_b = take_scaled(cur, record, count_b, 4)?;
    let block_c = take_scaled(cur, record, block_c_count, 4)?;
    let vertices = take_scaled(cur, record, u32::from(vertex_count), stride)?;
    let indices = take_scaled(cur, record, index_count, 2)?;
    let obstacles = take_scaled(cur, record, u32::from(obstacle_count), OBSTACLE_LEN)?;
    let soft_locks = take_scaled(cur, record, u32::from(soft_lock_count), SOFT_LOCK_LEN)?;

    Ok(RecordIn {
        count_a,
        count_b,
        material_index,
        flags,
        at_0d,
        at_11,
        bend,
        uv_set_count,
        vertex_count,
        index_count,
        lock_count,
        obstacle_count,
        soft_lock_count,
        stride,
        block_a,
        block_b,
        block_c,
        vertices,
        indices,
        obstacles,
        soft_locks,
    })
}

/// `cur.take(count * stride)`, with the multiplication checked and the count
/// validated against what remains before anything is sized by it.
fn take_scaled<'a>(
    cur: &mut Cursor<'a>,
    record: u32,
    count: u32,
    stride: usize,
) -> Result<&'a [u8], ClothError> {
    let count = usize::try_from(count).map_err(|_| ClothError::SizeOverflow { record })?;
    // `bounded_count` validates `count * stride` against what remains and then
    // returns the *element* count, not a byte count.
    let count = cur.bounded_count(count, stride)?;
    let len = count
        .checked_mul(stride)
        .ok_or(ClothError::SizeOverflow { record })?;
    Ok(cur.take(len)?)
}

/// Per-corner neighbouring triangle.
///
/// **The key is the directed half-edge, not an undirected pair.**
/// The adjacency builder hashes each corner as `prev << 16 | cur` and inserts only
/// when the key is absent, so a directed edge records the *first* triangle
/// carrying it; the emitter then looks each corner up under the **reversed**
/// key and writes `-1` on a miss.
///
/// Undirected `(min, max)` pairing gives the same answer on a manifold mesh and
/// a different one on a double-sided mesh, where two coincident triangles of
/// opposite winding make an undirected edge four-way and undirected pairing
/// refuses it. Cloth is frequently double-sided — retail model `188277` carries
/// 128 triangles that are 64 distinct triangles each present twice.
fn adjacency(tris: &[[u16; 3]]) -> Vec<[Option<usize>; 3]> {
    let mut first: HashMap<(u16, u16), usize> = HashMap::with_capacity(tris.len());
    for (t, tri) in tris.iter().enumerate() {
        for edge in directed_edges(*tri) {
            first.entry(edge).or_insert(t);
        }
    }
    tris.iter()
        .map(|tri| {
            let [e0, e1, e2] = directed_edges(*tri);
            [
                first.get(&(e0.1, e0.0)).copied(),
                first.get(&(e1.1, e1.0)).copied(),
                first.get(&(e2.1, e2.0)).copied(),
            ]
        })
        .collect()
}

/// The three corners of a triangle as directed edges, in order.
fn directed_edges(tri: [u16; 3]) -> [(u16, u16); 3] {
    [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])]
}

/// The corner of `tri` that is not on edge `(e0, e1)`.
///
/// If the first two corners are both on the edge the answer is the third,
/// otherwise it is whichever of the first two is not.
fn opposite_corner(tri: [u16; 3], e0: u16, e1: u16) -> u16 {
    let on = |v: u16| v == e0 || v == e1;
    if on(tri[0]) {
        if on(tri[1]) { tri[2] } else { tri[1] }
    } else {
        tri[0]
    }
}

/// The constraint edge set, in its insertion order.
///
/// Per triangle: the three structural edges as `(min, max)`, then — when the
/// record's `+0x12` is non-zero — the three bend edges joining this triangle's
/// opposite corner to its neighbour's across each shared edge. Duplicates are
/// dropped on first sight, and the neighbour's raw index membership is
/// re-checked.
fn edge_list(tris: &[[u16; 3]], adj: &[[Option<usize>; 3]], bend: bool) -> Vec<(u16, u16)> {
    let mut seen: HashSet<(u16, u16)> = HashSet::new();
    let mut order: Vec<(u16, u16)> = Vec::new();
    let mut add = |a: u16, b: u16, order: &mut Vec<(u16, u16)>| {
        let key = if a < b { (a, b) } else { (b, a) };
        if seen.insert(key) {
            order.push(key);
        }
    };
    for (tri, neighbours) in tris.iter().zip(adj.iter()) {
        let directed = directed_edges(*tri);
        for (a, b) in directed {
            add(a, b, &mut order);
        }
        if !bend {
            continue;
        }
        for (corner, neighbour) in directed.iter().zip(neighbours.iter()) {
            let (e0, e1) = *corner;
            let Some(other) = neighbour.and_then(|n| tris.get(n)) else {
                continue;
            };
            if !other.contains(&e0) || !other.contains(&e1) {
                continue;
            }
            let mine = opposite_corner(*tri, e0, e1);
            let theirs = opposite_corner(*other, e0, e1);
            if mine != theirs {
                add(mine, theirs, &mut order);
            }
        }
    }
    order
}

/// Distance between two vertex positions, with retail's rounding.
///
/// Each delta rounds to `f32` on its own; the three squares and their two sums
/// then round **once**, in the order `(dx*dx + dy*dy) + dz*dz`. `sqrt` runs in
/// `f64` and its result rounds to `f32` again.
fn rest_length(p0: [f32; 3], p1: [f32; 3]) -> f32 {
    let dx = f64::from(p0[0] - p1[0]);
    let dy = f64::from(p0[1] - p1[1]);
    let dz = f64::from(p0[2] - p1[2]);
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the f32 narrowing is the client's own store; see the doc comment"
    )]
    let squared = (dx * dx + dy * dy + dz * dz) as f32;
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the f32 narrowing is the client's own store; see the doc comment"
    )]
    let length = f64::from(squared).sqrt() as f32;
    length
}

/// Expand one record onto `out`.
fn expand_record(rec: &RecordIn<'_>, record: u32, out: &mut Vec<u8>) -> Result<(), ClothError> {
    let tris = triangles(rec, record)?;
    let positions = positions(rec);
    let adj = adjacency(&tris);
    let edges = edge_list(&tris, &adj, rec.bend != 0);

    // An edge is a constraint only if it touches a vertex the simulation is free
    // to move. `edges` is `(min, max)`, so testing the larger endpoint is the
    // whole condition.
    let kept: Vec<(u16, u16)> = edges
        .into_iter()
        .filter(|&(_, hi)| hi >= rec.lock_count)
        .collect();
    let constraint_count =
        u16::try_from(kept.len()).map_err(|_| ClothError::TooManyConstraints {
            record,
            count: kept.len(),
        })?;

    let soft_locks = soft_lock_weights(rec, record)?;
    let soft_lock_out =
        u16::try_from(soft_locks.len()).map_err(|_| ClothError::SizeOverflow { record })?;

    // The record. Its seventeen fields are contiguous and in this order, so
    // appending them in order is the layout; there are no offsets to get wrong.
    out.extend_from_slice(&rec.count_a.to_le_bytes());
    out.extend_from_slice(&rec.count_b.to_le_bytes());
    out.extend_from_slice(&rec.material_index.to_le_bytes());
    out.push(rec.flags | FLAG_NO_REDUCTION);
    out.extend_from_slice(&rec.at_0d.to_le_bytes());
    out.push(rec.at_11);
    out.push(rec.bend);
    out.push(rec.uv_set_count);
    out.extend_from_slice(&rec.vertex_count.to_le_bytes());
    out.extend_from_slice(&rec.index_count.to_le_bytes());
    out.extend_from_slice(&u32::from(rec.lock_count).to_le_bytes());
    out.extend_from_slice(&u32::from(rec.obstacle_count).to_le_bytes());
    out.extend_from_slice(&soft_lock_out.to_le_bytes());
    out.extend_from_slice(&constraint_count.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // constraint set 1: none
    out.extend_from_slice(&0u16.to_le_bytes()); // reduced vertex count: none
    out.extend_from_slice(&0u32.to_le_bytes()); // reduced index count: none

    // Arrays 1-6, verbatim. On the reduced path arrays 3-5 would be permuted
    // by the vertex compaction; on this one they are not touched.
    out.extend_from_slice(rec.block_a);
    out.extend_from_slice(rec.block_b);
    out.extend_from_slice(rec.block_c);
    out.extend_from_slice(rec.vertices);
    out.extend_from_slice(rec.indices);
    out.extend_from_slice(rec.obstacles);

    // Array 7, the expanded soft locks.
    for weight in &soft_locks {
        out.extend_from_slice(&weight.to_le_bytes());
    }

    // Arrays 8 and 9, constraint set 0: every pair, then every rest length.
    // They are two runs rather than interleaved.
    for &(v0, v1) in &kept {
        out.extend_from_slice(&v0.to_le_bytes());
        out.extend_from_slice(&v1.to_le_bytes());
    }
    for &(v0, v1) in &kept {
        let (Some(&p0), Some(&p1)) = (
            positions.get(usize::from(v0)),
            positions.get(usize::from(v1)),
        ) else {
            return Err(ClothError::IndexOutOfRange {
                record,
                index: v0.max(v1),
                vertex_count: rec.vertex_count,
            });
        };
        let length = rest_length(p0, p1);
        if !length.is_finite() || length <= MIN_REST_LENGTH {
            return Err(ClothError::DegenerateConstraint {
                record,
                v0,
                v1,
                length,
            });
        }
        out.extend_from_slice(&length.to_le_bytes());
    }

    // Arrays 10-14 are the reduction's, and this path has none.
    Ok(())
}

/// Decode the index array into triangles, rejecting any index the record's
/// vertices do not cover.
fn triangles(rec: &RecordIn<'_>, record: u32) -> Result<Vec<[u16; 3]>, ClothError> {
    let mut flat: Vec<u16> = Vec::with_capacity(rec.indices.as_chunks::<2>().0.iter().len());
    for pair in rec.indices.as_chunks::<2>().0 {
        let &[lo, hi] = pair;
        let index = u16::from_le_bytes([lo, hi]);
        if index >= rec.vertex_count {
            return Err(ClothError::IndexOutOfRange {
                record,
                index,
                vertex_count: rec.vertex_count,
            });
        }
        flat.push(index);
    }
    let mut tris: Vec<[u16; 3]> = Vec::with_capacity(flat.as_chunks::<3>().0.iter().len());
    for tri in flat.as_chunks::<3>().0 {
        let &[i0, i1, i2] = tri;
        tris.push([i0, i1, i2]);
    }
    Ok(tris)
}

/// The leading position of every vertex. The UV sets after it are copied
/// verbatim and never read.
fn positions(rec: &RecordIn<'_>) -> Vec<[f32; 3]> {
    let mut out: Vec<[f32; 3]> = Vec::with_capacity(usize::from(rec.vertex_count));
    for vertex in rec.vertices.chunks_exact(rec.stride) {
        let mut position = [0f32; 3];
        let Some(head) = vertex.get(..VERTEX_POSITION_LEN) else {
            continue;
        };
        for (slot, word) in position.iter_mut().zip(head.as_chunks::<4>().0.iter()) {
            *slot = f32::from_le_bytes(*word);
        }
        out.push(position);
    }
    out
}

/// Expand the `{u16 vertex, u8 weight}` triplets into the dense `f32` array of
/// soft-lock weights.
///
/// Its length is `vertex_count - lock_count` when the record carries any
/// triplets at all and the two counts differ, and zero otherwise; entries no
/// triplet names stay zero.
fn soft_lock_weights(rec: &RecordIn<'_>, record: u32) -> Result<Vec<f32>, ClothError> {
    let free = rec.vertex_count.saturating_sub(rec.lock_count);
    if rec.soft_lock_count == 0 || free == 0 {
        return Ok(Vec::new());
    }
    let mut weights = vec![0f32; usize::from(free)];
    for entry in rec.soft_locks.as_chunks::<SOFT_LOCK_LEN>().0 {
        let &[lo, hi, weight] = entry;
        let index = u16::from_le_bytes([lo, hi]);
        let slot = index
            .checked_sub(rec.lock_count)
            .filter(|_| index < rec.vertex_count)
            .and_then(|slot| weights.get_mut(usize::from(slot)))
            .ok_or(ClothError::SoftLockOutOfRange {
                record,
                index,
                lock_count: rec.lock_count,
                vertex_count: rec.vertex_count,
            })?;
        // The byte divided by 255.0, stored as `f32`: one rounding.
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the f32 narrowing is the client's own store"
        )]
        let value = (f64::from(weight) / 255.0) as f32;
        *slot = value;
    }
    Ok(weights)
}

#[cfg(test)]
mod tests;
