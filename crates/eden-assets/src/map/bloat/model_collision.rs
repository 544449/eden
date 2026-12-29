//! A prop model's collision input to the props gatherer: the points and
//! cylinders the client reads from the model's **stream 11** riff, taken
//! straight from its **stream 0** (download form) instead.

//!
//! # Why stream 0 is enough
//!
//! When stream 11 is missing the client bloats stream 0 and re-opens: `0xFA4` is
//! a gated copy of `0x0BBA`, and `0xFA7` holds the cylinder records of the
//! `0x0BB9` skeleton header. The gatherer reads those two and nothing else, so
//! both are a pure function of stream 0 and Eden never serialises stream 11.
//!
//! # The parser questions
//!
//! - **Minimum valid input:** an FFNA container of type 2 or 5; any other
//!   input yields no points and no cylinders, as the client's failed re-open
//!   does.
//! - **Maximum allocation:** one point or cylinder per 16 input bytes.
//! - **Truncation:** a gate that fails yields an empty list, never an error —
//!   the client logs and appends nothing. A count whose `16n` overflows is
//!   refused (the client's `u32` wraps).
//!
//! No float arithmetic.

use crate::map::MapChunks;

/// The model riff types a model bloat accepts (RIFF type 2 or 5).
const MODEL_CONTAINER_TYPES: [u8; 2] = [2, 5];
/// The download-form collision points, copied to `0xFA4`.
const POINTS_CHUNK_ID: u32 = 0x0000_0BBA;
/// Component `0xB`'s (stream 11's) collision points: the copy of `0x0BBA`
/// that bloating a model writes and parsing the collision data reads.
const COMPONENT_POINTS_CHUNK_ID: u32 = 0x0000_0FA4;
/// The download-form skeleton, whose header holds the cylinders.
const SKELETON_CHUNK_ID: u32 = 0x0000_0BB9;
/// The points chunk's version.
const POINTS_VERSION: u32 = 2;
/// Bytes of the points chunk's `u32 version, u32 count`.
const POINTS_HEADER_LEN: usize = 8;
/// The download-form sight solids, copied to `0xFAB` (the Sight filter's
/// input).
const SOLIDS_CHUNK_ID: u32 = 0x0000_0BBF;
/// The solids chunk's version.
const SOLIDS_VERSION: u32 = 1;
/// Bytes of a solid record's `u32 kind, u32 planes`.
const SOLID_HEADER_LEN: usize = 8;
/// Bytes of one plane, `f32 nx, ny, nz, d`.
const PLANE_LEN: usize = 16;
/// The skeleton header's length; the cylinder records follow it.
const SKELETON_HEADER_LEN: usize = 0x2C;
/// The skeleton header's cylinder count.
const CYLINDER_COUNT_AT: usize = 0x14;
/// Bytes of one point or cylinder record.
const RECORD_LEN: usize = 16;
/// A cylinder `kind` the gatherer takes its radius from first.
pub(super) const RADIUS_KIND: u32 = 0;

/// One collision point (16 bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollisionPoint {
    /// `b0`: the material; non-zero points go to the second list.
    pub material: u8,
    /// `b1`: bit 1 breaks a run, bits 0–1 forbid merging.
    pub flags: u8,
    /// `b2`: a portal number, `0` for none.
    pub portal: u8,
    /// `b3`: the portal's material reference.
    pub portal_material: u8,
    /// Model-space position.
    pub position: [f32; 3],
}

/// One bounding cylinder (`{u32 kind, f32 radius, f32 top, f32 bottom}`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollisionCylinder {
    /// The record kind.
    pub kind: u32,
    /// The radius.
    pub radius: f32,
    /// The top.
    pub top: f32,
    /// The bottom.
    pub bottom: f32,
}

/// One convex sight solid (an `0xFAB` record): its kind and its planes,
/// each `(nx, ny, nz, d)` as the file's bits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SightSolid {
    /// The record's kind (the solids parse maps 0..=4 to flags).
    pub kind: u32,
    /// The planes, as `f32` bits.
    pub planes: Vec<[u32; 4]>,
}

/// What the props gatherer, the path filter's zone scatter and the Sight
/// filter read of one model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelCollision {
    /// The `0xFA4` points.
    pub points: Vec<CollisionPoint>,
    /// The `0xFA7` cylinders.
    pub cylinders: Vec<CollisionCylinder>,
    /// The `0xFAB` sight solids (the `0x0BBF` gate).
    pub solids: Vec<SightSolid>,
}

impl ModelCollision {
    /// The collision input of a model from its **download form** (stream 0).
    ///
    /// Anything that is not an FFNA container of type 2 or 5 has none, as the
    /// client's re-open after a refused model bloat finds none. A **runtime
    /// form** (an archive head stream) carries neither source chunk and so also
    /// reads as none: the caller passes stream 0.
    #[must_use]
    pub fn from_download_form(model: &[u8]) -> Self {
        let Ok(chunks) = MapChunks::parse(model) else {
            return Self::default();
        };
        if !MODEL_CONTAINER_TYPES.contains(&chunks.container_type) {
            return Self::default();
        }
        let chunk = |raw: u32| {
            chunks
                .iter()
                .filter(|c| c.id.raw() == raw)
                .last()
                .map(|c| c.bytes)
        };
        Self {
            points: chunk(POINTS_CHUNK_ID).map_or_default(points),
            cylinders: chunk(SKELETON_CHUNK_ID).map_or_default(cylinders),
            solids: chunk(SOLIDS_CHUNK_ID).map_or_default(solids),
        }
    }

    /// The collision points of a model's **component `0xB`** (its stream 11
    /// in the archive): the `0xFA4` chunk, under the same gate as the download
    /// form's `0x0BBA` (version 2, `8 + 16n` within the chunk). The stream's
    /// riff is `0xFAC` (a `{version 1, cylinders, points}` header), `0xFA4`,
    /// `0xFA7` (the cylinders) and on some models `0xFAB` (not known).
    ///
    /// **Points only**: `cylinders` stays empty (the `0xFA7` layout is not
    /// read here; the runtime skeleton's `0x0FA1` carries the same records).
    /// Not an FFNA container of type 2 or 5, or no `0xFA4`: no points, as the
    /// client's failed open finds none.
    #[must_use]
    pub fn from_collision_stream(stream: &[u8]) -> Self {
        let Ok(chunks) = MapChunks::parse(stream) else {
            return Self::default();
        };
        if !MODEL_CONTAINER_TYPES.contains(&chunks.container_type) {
            return Self::default();
        }
        Self {
            points: chunks
                .iter()
                .filter(|c| c.id.raw() == COMPONENT_POINTS_CHUNK_ID)
                .last()
                .map_or_default(|c| points(c.bytes)),
            cylinders: Vec::new(),
            solids: Vec::new(),
        }
    }

    /// The radius the gatherer stores (the prop cache lookup): the first
    /// cylinder of kind 0, else the last cylinder's, else `0`.
    #[must_use]
    pub fn radius(&self) -> f32 {
        let mut radius = 0.0;
        for cylinder in &self.cylinders {
            radius = cylinder.radius;
            if cylinder.kind == RADIUS_KIND {
                break;
            }
        }
        radius
    }
}

/// A little-endian `u32` at `at`.
fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(size_of::<u32>())?;
    Some(u32::from_le_bytes(bytes.get(at..end)?.try_into().ok()?))
}

/// `n` 16-byte records starting at `at`, if they fit.
fn records(bytes: &[u8], at: usize, n: u32) -> Option<&[u8]> {
    let len = usize::try_from(n).ok()?.checked_mul(RECORD_LEN)?;
    bytes.get(at..at.checked_add(len)?)
}

/// The `0x0BBA` → `0xFA4` gate, then the collision-data parse's: version 2,
/// `8 + 16n` within the chunk; `n == 0` is valid.
fn points(chunk: &[u8]) -> Vec<CollisionPoint> {
    let (Some(POINTS_VERSION), Some(n)) = (word(chunk, 0), word(chunk, size_of::<u32>())) else {
        return Vec::new();
    };
    let Some(body) = records(chunk, POINTS_HEADER_LEN, n) else {
        return Vec::new();
    };
    body.as_chunks::<RECORD_LEN>()
        .0
        .iter()
        .map(|r| {
            let f = |at: usize| f32::from_bits(word(r, at).unwrap_or(0));
            let byte = |at: usize| r.get(at).copied().unwrap_or(0);
            CollisionPoint {
                material: byte(0),
                flags: byte(1),
                portal: byte(2),
                portal_material: byte(3),
                position: [f(4), f(8), f(12)],
            }
        })
        .collect()
}

/// The `0x0BBF` → `0xFAB` gate: under 5 bytes,
/// version not 1, no records, or fewer than `n` records that fit: none.
/// Otherwise the `n` records `{u32 kind, u32 m, m × 16 B}`.
fn solids(chunk: &[u8]) -> Vec<SightSolid> {
    let (Some(SOLIDS_VERSION), Some(n)) = (word(chunk, 0), word(chunk, size_of::<u32>())) else {
        return Vec::new();
    };
    let mut at = SOLID_HEADER_LEN;
    let mut out = Vec::new();
    for _ in 0..n {
        let (Some(kind), Some(m)) = (word(chunk, at), word(chunk, at.saturating_add(4))) else {
            return Vec::new();
        };
        let Some(body) = usize::try_from(m)
            .ok()
            .and_then(|m| m.checked_mul(PLANE_LEN))
            .and_then(|len| {
                chunk.get(
                    at.checked_add(SOLID_HEADER_LEN)?
                        ..at.checked_add(SOLID_HEADER_LEN)?.checked_add(len)?,
                )
            })
        else {
            return Vec::new();
        };
        out.push(SightSolid {
            kind,
            planes: body
                .as_chunks::<PLANE_LEN>()
                .0
                .iter()
                .map(|p| [0, 4, 8, 12].map(|i| word(p, i).unwrap_or(0)))
                .collect(),
        });
        at = at
            .saturating_add(SOLID_HEADER_LEN)
            .saturating_add(body.len());
    }
    out
}

/// The `0x0BB9` header's cylinder records: none below 5
/// bytes or below the header, `N` at `+0x14`, records at `+0x2C`, all of
/// them or none.
fn cylinders(chunk: &[u8]) -> Vec<CollisionCylinder> {
    // Below 5 bytes the client succeeds with none, below the header it fails
    // with none: the same empty list either way.
    if chunk.len() < SKELETON_HEADER_LEN {
        return Vec::new();
    }
    let Some(n) = word(chunk, CYLINDER_COUNT_AT) else {
        return Vec::new();
    };
    let Some(body) = records(chunk, SKELETON_HEADER_LEN, n) else {
        return Vec::new();
    };
    body.as_chunks::<RECORD_LEN>()
        .0
        .iter()
        .map(|r| {
            let w = |at: usize| word(r, at).unwrap_or(0);
            CollisionCylinder {
                kind: w(0),
                radius: f32::from_bits(w(4)),
                top: f32::from_bits(w(8)),
                bottom: f32::from_bits(w(12)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
