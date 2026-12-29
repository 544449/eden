//! The cloth records of a runtime `0x0FA0` chunk — the `0x2E`-stride table
//! [`super::cloth::expand_cloth`] writes.
//!
//! The record's arrays in file order: `u32 a[+0x00]` and `u32 b[+0x04]` (the
//! transform tables), `u32 groups[lock_count or vertex_count (flags & 0x40)]`,
//! the vertices (three floats then `uv_sets` pairs), `u16` indices, obstacles
//! (`0x24`: bone, type, point `a`, direction `b`, radius), soft-lock weights
//! (`f32`), then constraint set 0 (`u16` pairs, then `f32` rest lengths) and set
//! 1 when `flags & 0x02` is clear.
//!
//! Assumed: what the simulation makes of the record's fields (`scale` as the force's
//! divisor, `rigidness` as the `[1, 31]` relaxation count, the soft-lock weights, the three
//! obstacle resolvers, the constraint rest lengths).
//!
//! # Parsing
//!
//! Minimum input: a chunk whose material section parses and whose
//! `hdr[0x08]` lacks [`SECTION_FLAG_TABLE_2E`] (no cloth: empty). With the
//! flag, the 8-byte table prologue, then per record the `0x2E`-byte head
//! (every count zero is a valid, empty record) and the payload the cloth skip's
//! size rule gives it.
//!
//! Maximum allocation: every count read from the input passes
//! `Cursor::bounded_count` against the bytes left before anything is
//! reserved, so each array's LENGTH is at most those bytes over its on-disk
//! stride and stores no more than it read, except a vertex with no UV set,
//! which reads 12 bytes and stores 20 (position and a zero UV; a vertex's
//! sets are all kept, so it otherwise stores what it reads). The largest
//! ratio is the record list itself: one [`ClothRecord`] (nine `Vec`
//! headers, under `6 * 0x2E` bytes) per `0x2E`-byte head, so the lengths
//! stay under 6x the chunk. The
//! CAPACITY can be up to twice that: the record list and every array but the
//! vertices are `collect`ed from fallible iterators, whose lower size hint
//! is 0, so they grow by doubling. So under 12x the chunk, transiently; each
//! record is also copied once to join its head and payload.
//!
//! Truncation, or a count the bytes cannot back: [`ClothRecordError::Cursor`]
//! (`Truncated` or `ImplausibleCount`), never a partial record. Unknown
//! version: the table has no version word; an obstacle type outside the three
//! is [`ClothRecordError::ObstacleKind`], and unknown flag bits are ignored.
//! Invalid offset: the table stores none; it starts where
//! the material section ends (a `BadWindow` past the chunk), and a record's
//! payload length is the size rule's ([`ClothRecordError::Size`] when it
//! overflows, `Truncated` when it runs past the chunk).

use eden_core::{Cursor, CursorError};

use super::chunk::{SECTION_FLAG_TABLE_2E, TABLE_2E_PROLOGUE_LEN};
use super::cloth::{CLOTH_RECORD_OUT_LEN, FLAG_BLOCK_C_PER_VERTEX, FLAG_NO_REDUCTION};
use crate::material::MaterialSection;

/// The cloth obstacle type: the three resolvers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ObstacleKind {
    /// `0`: a capsule from `a` along `b` (radius `r`).
    Capsule,
    /// `1`: a half-space through `a` with normal `b`.
    Plane,
    /// `2`: a sphere at `a` (radius `r`).
    Sphere,
}

/// One collision obstacle riding a bone.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ClothObstacle {
    /// The resolver.
    pub kind: ObstacleKind,
    /// The model group (skeleton bone) whose matrix places it.
    pub bone: u32,
    /// A point, in the bone's space.
    pub a: [f32; 3],
    /// A direction or plane normal, in the bone's space.
    pub b: [f32; 3],
    /// The radius (capsule, sphere).
    pub radius: f32,
}

/// One cloth piece.
#[derive(Clone, PartialEq, Debug)]
pub struct ClothRecord {
    /// Record `+0x08`: the piece's material index in the chunk's material
    /// section, and read as one by the geometry decoder (`eden-client`
    /// `geometry::model`). Assumed from file 156384, whose geosets use
    /// materials 0 and 1 and whose two cloths 2 and 3.
    pub material_index: u32,
    /// Record `+0x0C`.
    pub flags: u8,
    /// Record `+0x0D`: the scale the force divides by.
    pub scale: f32,
    /// Record `+0x11`: the relaxation iterations, `1..=31`.
    pub rigidness: u8,
    /// The transform table (`+0x00` array): the model group of each of the
    /// cloth's own groups.
    pub transforms: Vec<u32>,
    /// The `+0x04` array (the second transform table).
    pub table_b: Vec<u32>,
    /// Each locked vertex's group (every vertex's with `flags & 0x40`).
    pub groups: Vec<u32>,
    /// The pinned-vertex prefix.
    pub lock_count: usize,
    /// Rest positions.
    pub positions: Vec<[f32; 3]>,
    /// Every UV set of every vertex, vertex-major: `uv_sets` per vertex
    /// (one `[0, 0]` when the record has none); read with
    /// [`ClothRecord::uv`].
    pub uvs: Vec<[f32; 2]>,
    /// The vertex's UV set count (record `+0x13`).
    pub uv_sets: u8,
    /// Triangle indices.
    pub indices: Vec<u16>,
    /// Collision obstacles.
    pub obstacles: Vec<ClothObstacle>,
    /// Soft-lock weights of the free vertices.
    pub soft_locks: Vec<f32>,
    /// Constraint set 0: `(i0, i1, rest length)`.
    pub constraints: Vec<(u16, u16, f32)>,
    /// The cloth's LOD 1, when the record carries
    /// the reduction (no [`FLAG_NO_REDUCTION`]) and it is
    /// consistent ([`ClothLod::fits`]); `None` keeps the piece at LOD 0.
    pub lod: Option<Box<ClothLod>>,
}

/// A cloth's LOD 1: the reduced mesh over the vertex prefix, its own
/// constraint set, and how LOD 0's other vertices come back from it.
#[derive(Clone, PartialEq, Debug)]
pub struct ClothLod {
    /// The reduced prefix: LOD 1 simulates and draws vertices `0..vertex_count`.
    pub vertex_count: usize,
    /// The reduced triangle list, over the prefix.
    pub indices: Vec<u16>,
    /// Constraint set 1: `(i0, i1, rest length)`, over the prefix.
    pub constraints: Vec<(u16, u16, f32)>,
    /// One per vertex past the prefix, in order: the barycentric weights and
    /// the three prefix vertices they weigh.
    pub transitions: Vec<([f32; 3], [u16; 3])>,
}

impl ClothLod {
    /// The requirements (the prefix holds every locked vertex and is no longer
    /// than the record) and every index inside the prefix, with one transition
    /// per vertex past it.
    #[must_use]
    pub fn fits(&self, lock_count: usize, vertex_count: usize) -> bool {
        let n = self.vertex_count;
        let inside = |i: u16| usize::from(i) < n;
        n >= lock_count
            && n > 0
            && n <= vertex_count
            && Some(self.transitions.len()) == vertex_count.checked_sub(n)
            && self.indices.iter().all(|&i| inside(i))
            && self
                .constraints
                .iter()
                .all(|&(a, b, _)| inside(a) && inside(b))
            && self
                .transitions
                .iter()
                .all(|(_, from)| from.iter().all(|&i| inside(i)))
    }
}

/// Why a chunk's cloth table did not read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ClothRecordError {
    /// A read ran past the table.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The materials ahead of the table did not parse.
    #[error("the material section will not parse")]
    Materials,
    /// An unknown obstacle type.
    #[error("obstacle type {0}")]
    ObstacleKind(u32),
    /// A record's size rule overflowed or underflowed.
    #[error("cloth record {0}: size rule failed")]
    Size(u32),
    /// A record's arrays ended before its size rule's payload did.
    #[error("{0} bytes past a cloth record's arrays")]
    Trailing(usize),
}

/// Bytes of one obstacle record.
const OBSTACLE_LEN: usize = 0x24;
/// Bytes of one barycentric entry on disk: three `f32` weights, three `u16`.
const TRANSITION_LEN: usize = 18;
/// Bytes of one vertex's position.
const POSITION_LEN: usize = 12;
/// Bytes of one UV set.
const UV_LEN: usize = 8;

/// The cloth records of runtime geometry chunk `chunk` (whose `0x0FA5`
/// table has `texture_name_count` entries); empty without the table.
///
/// # Errors
///
/// Any [`ClothRecordError`].
pub fn cloth_records(
    chunk: &[u8],
    texture_name_count: u32,
) -> Result<Vec<ClothRecord>, ClothRecordError> {
    let materials = MaterialSection::parse(chunk, texture_name_count)
        .map_err(|_| ClothRecordError::Materials)?;
    if materials.header.section_flags & SECTION_FLAG_TABLE_2E == 0 {
        return Ok(Vec::new());
    }
    cloth_table(Cursor::new(chunk).at(materials.consumed_bytes)?)
}

/// The records of a `0x2E` table whose prologue starts at `cur`.
///
/// # Errors
///
/// Any [`ClothRecordError`].
pub fn cloth_table(mut cur: Cursor<'_>) -> Result<Vec<ClothRecord>, ClothRecordError> {
    let prologue = cur.take(TABLE_2E_PROLOGUE_LEN)?;
    let count = Cursor::new(prologue).at(4)?.u32_le()?;
    let _ = cur.bounded_count(len(count), CLOTH_RECORD_OUT_LEN)?;
    (0..count)
        .map(|index| {
            let head = cur.take(CLOTH_RECORD_OUT_LEN)?;
            // The size rule bounds the record's arrays.
            let size = super::chunk::table_2e_payload_len(head, index)
                .map_err(|_| ClothRecordError::Size(index))?;
            let payload = cur.take(usize::try_from(size).unwrap_or(usize::MAX))?;
            let whole = [head, payload].concat();
            record(&mut Cursor::new(&whole))
        })
        .collect()
}

impl ClothRecord {
    /// The cloth's group table (its `+0x00`/`+0x04` arrays: per-group
    /// transform counts, then the ids), which its locked vertices' groups
    /// index; `None` when it will not form one.
    #[must_use]
    pub fn group_table(&self) -> Option<super::GroupTable> {
        super::GroupTable::from_parts(&self.transforms, &self.table_b)
    }

    /// Vertex `vertex`'s UV set `set`. A set the record does not carry
    /// repeats set 0; `[0, 0]` past
    /// the vertices.
    #[must_use]
    pub fn uv(&self, vertex: usize, set: usize) -> [f32; 2] {
        let sets = usize::from(self.uv_sets).max(1);
        let set = if set < sets { set } else { 0 };
        vertex
            .checked_mul(sets)
            .and_then(|at| at.checked_add(set))
            .and_then(|at| self.uvs.get(at))
            .copied()
            .unwrap_or([0.0; 2])
    }
}

fn record(cur: &mut Cursor<'_>) -> Result<ClothRecord, ClothRecordError> {
    let count_a = len(cur.u32_le()?);
    let count_b = len(cur.u32_le()?);
    let material_index = cur.u32_le()?;
    let flags = cur.u8()?;
    let scale = f32::from_bits(cur.u32_le()?);
    let rigidness = cur.u8()?;
    let _bend = cur.u8()?;
    let uv_set_count = cur.u8()?;
    let uv_sets = usize::from(uv_set_count);
    let vertex_count = usize::from(cur.u16_le()?);
    let index_count = len(cur.u32_le()?);
    let lock_count = len(cur.u32_le()?);
    let obstacle_count = len(cur.u32_le()?);
    let soft_lock_count = usize::from(cur.u16_le()?);
    let constraint_count = usize::from(cur.u16_le()?);
    // Set 1's count, the reduced vertex and index counts (`+0x26..+0x2E`).
    let set1_count = usize::from(cur.u16_le()?);
    let reduced_vertices = usize::from(cur.u16_le()?);
    let reduced_index_count = len(cur.u32_le()?);
    let words = |cur: &mut Cursor<'_>, n: usize| -> Result<Vec<u32>, ClothRecordError> {
        let n = cur.bounded_count(n, 4)?;
        (0..n).map(|_| Ok(cur.u32_le()?)).collect()
    };
    let transforms = words(cur, count_a)?;
    let table_b = words(cur, count_b)?;
    let group_count = if flags & FLAG_BLOCK_C_PER_VERTEX != 0 {
        vertex_count
    } else {
        lock_count
    };
    let groups = words(cur, group_count)?;
    let stride = POSITION_LEN.saturating_add(uv_sets.saturating_mul(UV_LEN));
    let vertex_count = cur.bounded_count(vertex_count, stride)?;
    let mut positions = Vec::with_capacity(vertex_count);
    let mut uvs = Vec::with_capacity(vertex_count.saturating_mul(uv_sets.max(1)));
    for _ in 0..vertex_count {
        let mut v = Cursor::new(cur.take(stride)?);
        positions.push([v.f32_le()?, v.f32_le()?, v.f32_le()?]);
        if uv_sets == 0 {
            uvs.push([0.0; 2]);
        }
        for _ in 0..uv_sets {
            uvs.push([v.f32_le()?, v.f32_le()?]);
        }
    }
    let index_count = cur.bounded_count(index_count, 2)?;
    let indices = (0..index_count)
        .map(|_| cur.u16_le())
        .collect::<Result<_, _>>()?;
    let obstacle_count = cur.bounded_count(obstacle_count, OBSTACLE_LEN)?;
    let obstacles = (0..obstacle_count)
        .map(|_| obstacle(cur))
        .collect::<Result<_, _>>()?;
    let soft_lock_count = cur.bounded_count(soft_lock_count, 4)?;
    let soft_locks = (0..soft_lock_count)
        .map(|_| cur.f32_le())
        .collect::<Result<_, _>>()?;
    let constraints = constraint_set(cur, constraint_count)?;
    // The order: set 1, the reduced indices, then the barycentric table (the
    // weights, then the vertex triples) for the vertices past the reduced
    // prefix, none with the no-reduction bit.
    let set1 = constraint_set(cur, set1_count)?;
    let reduced_index_count = cur.bounded_count(reduced_index_count, 2)?;
    let reduced_indices: Vec<u16> = (0..reduced_index_count)
        .map(|_| cur.u16_le())
        .collect::<Result<_, _>>()?;
    let transitions = if flags & FLAG_NO_REDUCTION == 0 {
        transition_table(cur, positions.len().saturating_sub(reduced_vertices))?
    } else {
        Vec::new()
    };
    if !cur.is_empty() {
        return Err(ClothRecordError::Trailing(cur.remaining()));
    }
    let lod = (flags & FLAG_NO_REDUCTION == 0)
        .then_some(ClothLod {
            vertex_count: reduced_vertices,
            indices: reduced_indices,
            constraints: set1,
            transitions,
        })
        .filter(|lod| lod.fits(lock_count, positions.len()))
        .map(Box::new);
    Ok(ClothRecord {
        material_index,
        flags,
        scale,
        rigidness,
        transforms,
        table_b,
        groups,
        lock_count,
        positions,
        uvs,
        uv_sets: uv_set_count,
        indices,
        obstacles,
        soft_locks,
        constraints,
        lod,
    })
}

/// `[u32 bone, u32 type, a, b, radius]`: word 1 is the obstacle type and word 0
/// the bone.
fn obstacle(cur: &mut Cursor<'_>) -> Result<ClothObstacle, ClothRecordError> {
    let bone = cur.u32_le()?;
    let kind = match cur.u32_le()? {
        0 => ObstacleKind::Capsule,
        1 => ObstacleKind::Plane,
        2 => ObstacleKind::Sphere,
        other => return Err(ClothRecordError::ObstacleKind(other)),
    };
    let a = [cur.f32_le()?, cur.f32_le()?, cur.f32_le()?];
    let b = [cur.f32_le()?, cur.f32_le()?, cur.f32_le()?];
    let radius = cur.f32_le()?;
    Ok(ClothObstacle {
        kind,
        bone,
        a,
        b,
        radius,
    })
}

/// One reduced-away vertex: its barycentric weights and the three vertices.
type Transition = ([f32; 3], [u16; 3]);

/// The barycentric table for `n` vertices: the weights, then the vertex
/// triples.
fn transition_table(cur: &mut Cursor<'_>, n: usize) -> Result<Vec<Transition>, ClothRecordError> {
    let n = cur.bounded_count(n, TRANSITION_LEN)?;
    let weights = (0..n)
        .map(|_| Ok([cur.f32_le()?, cur.f32_le()?, cur.f32_le()?]))
        .collect::<Result<Vec<_>, CursorError>>()?;
    let from = (0..n)
        .map(|_| Ok([cur.u16_le()?, cur.u16_le()?, cur.u16_le()?]))
        .collect::<Result<Vec<_>, CursorError>>()?;
    Ok(weights.into_iter().zip(from).collect())
}

fn constraint_set(
    cur: &mut Cursor<'_>,
    n: usize,
) -> Result<Vec<(u16, u16, f32)>, ClothRecordError> {
    let n = cur.bounded_count(n, 8)?;
    let pairs = (0..n)
        .map(|_| Ok((cur.u16_le()?, cur.u16_le()?)))
        .collect::<Result<Vec<_>, CursorError>>()?;
    pairs
        .into_iter()
        .map(|(a, b)| Ok((a, b, cur.f32_le()?)))
        .collect()
}

fn len(word: u32) -> usize {
    usize::try_from(word).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests;
