//! What the click pick tests a model against: a `0x0FA0` chunk's **collision
//! geosets** and a `0x0FA1` chunk's three **bounding cylinders**.
//!
//! | here | what the client reads it with |
//! |---|---|
//! | [`collision_geosets`] | the geometry's V1 collision parse (the size rule) |
//! | [`bounding_cylinders`] | the skeleton parse |
//! | [`BoundingCylinder`] consumer | the model's bounding-cylinder getter |
//!
//! # Collision geosets
//!
//! `hdr+0x4C` (`u16`) records, right after the geoset array (the section
//! [`crate::animation::vis::VisObjectLists::from_geometry`] walks past):
//! `u32 indexCount, u32 vertexCount, u16 indices[indexCount],
//! f32x3 vertices[vertexCount]`, both counts non-zero. The client makes one geoset of
//! each — one group, stride `0xC`, position only — and the prop pick tests nothing
//! else: **no render geosets, no LOD**. A model with none can never be picked as
//! walkable ground.
//!
//! # Bounding cylinders
//!
//! The skeleton header's `+0x14` count of 16-byte records at `+0x58` are `{u32
//! kind, f32 radius, f32 top, f32 bottom}` as the skeleton parse reads them: it
//! keeps three of them, and the model's bounding cylinder `i` returns `(radius,
//! top, bottom)` of slot `i`. The agent's model set makes slot
//! [`PICK_CYLINDER`] the pick cylinder, height `top − bottom`.
//!
//! # Untrusted input
//!
//! Both parsers read the chunk through `eden_core::Cursor`, bounds-checked.
//!
//! - **Minimum valid input.** [`collision_geosets`]: a chunk holding the
//!   `u16` at [`COLLISION_COUNT_OFFSET`]; a count of `0` is valid and returns
//!   no geosets without walking further. Otherwise the geoset array must walk,
//!   then each record needs its two `u32` counts, both non-zero, and
//!   `2·indexCount + 0xC·vertexCount` bytes. [`bounding_cylinders`]: the
//!   skeleton header ([`SKELETON_HEADER_LEN`] bytes, version
//!   [`SKELETON_VERSION`]); a record count of `0` is valid (every slot
//!   [`DEFAULT_CYLINDER`]).
//! - **Maximum allocation.** The outer `Vec` is at most `u16::MAX` records.
//!   Each record's two arrays are allocated only after `Cursor::bounded_count`
//!   has proved the chunk still holds them, so their capacity is bounded by
//!   the chunk's own length (at most `len / 2` indices, `len / 0xC` vertices).
//!   The cylinder table copies three records and allocates nothing.
//! - **Truncation, unknown version, invalid offset.** A read past the end is
//!   [`CollisionError::Cursor`]; a zero count [`CollisionError::ZeroCount`]
//!   (the client refuses it); a count that will not fit `usize` or an offset
//!   that overflows [`CollisionError::SizeOverflow`]; a skeleton version the
//!   client discards [`CollisionError::SkeletonVersion`]. Nothing panics and
//!   nothing is partially returned.

use eden_core::{Cursor, CursorError};

use super::chunk::{GeometryChunkError, locate_geoset_array};
use super::geoset::GeosetError;
use super::skeleton::{LOD_BAND_LEN, SKELETON_HEADER_LEN, SKELETON_VERSION};

/// Chunk-header offset of the collision-geoset count (`u16`).
pub const COLLISION_COUNT_OFFSET: usize = 0x4C;

/// Bytes of one collision vertex: `f32x3`, the geoset's stride `0xC`.
pub const COLLISION_VERTEX_LEN: usize = 0xC;

/// Skeleton-header offset of the bounding-cylinder record count.
pub const CYLINDER_COUNT_OFFSET: usize = 0x14;

/// The bounding-cylinder slot the agent's model set keeps, the one the bounds
/// intersect reads.
pub const PICK_CYLINDER: usize = 1;

/// `kind` of the record the skeleton parse may take for slot 1.
pub const CYLINDER_KIND_PICK: u32 = 1;

/// `kind` of the record the skeleton parse may take for slot 2.
pub const CYLINDER_KIND_SLOT_2: u32 = 2;

/// Every slot when the skeleton declares no record: `(36, 72, 0)`.
pub const DEFAULT_CYLINDER: BoundingCylinder = BoundingCylinder {
    radius: 36.0,
    top: 72.0,
    bottom: 0.0,
};

/// Why a collision section or a cylinder table will not read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CollisionError {
    /// A read ran past the end of the chunk.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The geoset array in front of the section could not be located.
    #[error(transparent)]
    Geometry(#[from] GeometryChunkError),
    /// A geoset record in front of the section would not walk.
    #[error(transparent)]
    Geoset(#[from] GeosetError),
    /// A collision record declares no indices or no vertices, which
    /// The V1 collision parse refuses.
    #[error("collision geoset {index} declares a zero count")]
    ZeroCount {
        /// Its position in the section.
        index: u16,
    },
    /// The skeleton chunk's leading word is not [`SKELETON_VERSION`].
    #[error("skeleton version {found:#x}")]
    SkeletonVersion {
        /// The word found.
        found: u32,
    },
    /// A size term overflowed on this target.
    #[error("a collision size overflowed")]
    SizeOverflow,
}

/// One collision geoset: a `u16` triangle list over model-space positions.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct CollisionGeoset {
    /// `indexCount` indices, three per triangle.
    pub indices: Vec<u16>,
    /// `vertexCount` positions, `−Z` up.
    pub vertices: Vec<[f32; 3]>,
}

/// Decodes the collision geosets out of a whole `0x0FA0` chunk.
///
/// `texture_name_count` is the `0x0FA5` table's declared count, as
/// [`locate_geoset_array`] takes it. An empty `Vec` for a chunk declaring
/// none.
///
/// # Errors
///
/// [`CollisionError`]: the array in front will not walk, a record is
/// truncated, or a record declares a zero count.
pub fn collision_geosets(
    chunk: &[u8],
    texture_name_count: u32,
) -> Result<Vec<CollisionGeoset>, CollisionError> {
    let header = Cursor::new(chunk);
    let count = header.at(COLLISION_COUNT_OFFSET)?.u16_le()?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let array = locate_geoset_array(chunk, texture_name_count)?;
    let mut walk = array.geosets()?;
    for geoset in walk.by_ref() {
        geoset?;
    }
    let tail = array
        .offset()
        .checked_add(walk.consumed_bytes())
        .ok_or(CollisionError::SizeOverflow)?;
    let mut cur = header.at(tail)?;
    let mut out = Vec::with_capacity(usize::from(count));
    for index in 0..count {
        let index_count = cur.u32_le()?;
        let vertex_count = cur.u32_le()?;
        if index_count == 0 || vertex_count == 0 {
            return Err(CollisionError::ZeroCount { index });
        }
        let index_count = usize::try_from(index_count).map_err(|_| CollisionError::SizeOverflow)?;
        let vertex_count =
            usize::try_from(vertex_count).map_err(|_| CollisionError::SizeOverflow)?;
        // Each count is checked before its array is read.
        let _ = cur.bounded_count(index_count, 2)?;
        let mut indices = Vec::with_capacity(index_count);
        for _ in 0..index_count {
            indices.push(cur.u16_le()?);
        }
        let _ = cur.bounded_count(vertex_count, COLLISION_VERTEX_LEN)?;
        let mut vertices = Vec::with_capacity(vertex_count);
        for _ in 0..vertex_count {
            vertices.push([cur.f32_le()?, cur.f32_le()?, cur.f32_le()?]);
        }
        out.push(CollisionGeoset { indices, vertices });
    }
    Ok(out)
}

/// One bounding cylinder, model units, `−Z` up.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BoundingCylinder {
    /// `R`.
    pub radius: f32,
    /// `A`: the agent's model set's height is `A − B`.
    pub top: f32,
    /// `B`.
    pub bottom: f32,
}

/// The skeleton parse's three bounding-cylinder slots from a whole `0x0FA1`
/// chunk (as the client's skeleton parse fills them):
///
/// ```text
/// n == 0:  every slot = DEFAULT_CYLINDER
/// slot 0 = rec[0]
/// i      = (rec[0].kind == 0) ? 1 : 0
/// slot 1 = (i < n && rec[i].kind == 1) ? rec[i] : rec[0]
/// j      = (i < n) ? i + (rec[i].kind == 1) : 1
/// slot 2 = (j < n && rec[j].kind == 2) ? rec[j] : rec[0]
/// ```
///
/// The words are copied, not converted, so this reads them bit for bit.
///
/// # Errors
///
/// [`CollisionError::SkeletonVersion`] for a chunk the client discards,
/// [`CollisionError::Cursor`] when the records overrun the chunk.
pub fn bounding_cylinders(chunk: &[u8]) -> Result<[BoundingCylinder; 3], CollisionError> {
    let base = Cursor::new(chunk);
    let found = base.at(0)?.u32_le()?;
    if found != SKELETON_VERSION {
        return Err(CollisionError::SkeletonVersion { found });
    }
    let count = base.at(CYLINDER_COUNT_OFFSET)?.u32_le()?;
    let n = usize::try_from(count).map_err(|_| CollisionError::SizeOverflow)?;
    let mut cur = base.at(SKELETON_HEADER_LEN)?;
    let _ = cur.bounded_count(n, LOD_BAND_LEN)?;
    if n == 0 {
        return Ok([DEFAULT_CYLINDER; 3]);
    }
    let records = cur.take(
        n.checked_mul(LOD_BAND_LEN)
            .ok_or(CollisionError::SizeOverflow)?,
    )?;
    let record = |k: usize| -> Result<(u32, BoundingCylinder), CollisionError> {
        let mut r = Cursor::new(records).at(k
            .checked_mul(LOD_BAND_LEN)
            .ok_or(CollisionError::SizeOverflow)?)?;
        let kind = r.u32_le()?;
        let cylinder = BoundingCylinder {
            radius: r.f32_le()?,
            top: r.f32_le()?,
            bottom: r.f32_le()?,
        };
        Ok((kind, cylinder))
    };
    let (kind0, first) = record(0)?;
    let i = usize::from(kind0 == 0);
    let (slot1, j) = if i < n {
        let (kind, candidate) = record(i)?;
        let pick = kind == CYLINDER_KIND_PICK;
        (
            if pick { candidate } else { first },
            i.saturating_add(usize::from(pick)),
        )
    } else {
        (first, 1)
    };
    let slot2 = if j < n {
        let (kind, candidate) = record(j)?;
        if kind == CYLINDER_KIND_SLOT_2 {
            candidate
        } else {
            first
        }
    } else {
        first
    };
    Ok([first, slot1, slot2])
}

#[cfg(test)]
mod tests;
