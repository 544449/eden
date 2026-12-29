//! The character-select card frame's mesh, read out of the game executable at runtime
//! (a compiled-in table is read from the executable, never
//! committed). Consumer: `eden-ui`'s card ring.
//!
//! # The mesh in the executable
//!
//! - The frame is 184 vertices of 36 bytes (position, a `u32` bone group, a
//!   normal, a uv) and 1014 `u16` indices. The indices are static in the
//!   executable.
//! - **The vertices are NOT static in the executable**: the client computes
//!   them at startup. This module reads them out of the executable
//!   (`eden_exedata::idiom::initializer`), all 1472 floats (184 × 8).
//! - The mesh's normals are kept **as stored**. Their y and z are swapped
//!   against the positions'; the client lights
//!   with them as stored.
//! - Each vertex's `u32` bone group (0–3, one per corner) is static, at `+12`
//!   of the vertex. The card moves each group by its own offset.
//!
//! Only numbers cross this seam: no text, nothing logged.
//!
//! # Parser questions
//!
//! - Minimum valid input: a PE whose `.text` holds the anchor once, whose
//!   index array reads in full from a constant section, and whose
//!   initializer writes every float from constant sections. The result must
//!   be shaped like the frame (`frame_shape`): every vertex used, no
//!   degenerate triangle, x and y spans of at least 0.1, each group its
//!   corner. A well-typed mesh that is not the frame is refused, so the ring
//!   falls back instead of drawing nothing.
//! - Maximum allocation: the file, at most
//!   [`eden_exedata::file::MAX_EXE_BYTES`] (read once), the fixed-size mesh
//!   (184 × 6 `f32`, 1014 `u16`), and the initializer's writes and frame,
//!   at most [`initializer::MAX_STEPS`] entries each.
//! - Truncation, an initializer fault (`initializer`'s own list), a
//!   writable-section constant, or a mesh not shaped like the frame: an
//!   error, never a panic. The caller then uses [`CardFrameMesh::empty`],
//!   and the ring draws its parametric frame.

use std::path::Path;
use std::sync::Arc;

use eden_exedata::file::read_exe;
use eden_exedata::idiom::initializer::{self, Writes};
use eden_exedata::pe::PeImage;

/// The frame's vertex count.
pub const VERTEX_COUNT: usize = 184;
/// The frame's index count (`0x3f6`).
pub const INDEX_COUNT: usize = 1014;
/// Bytes per vertex of FVF `0x107`.
const STRIDE: u32 = 36;
/// Byte offsets, inside a vertex, of the floats the initializer writes:
/// position, normal, uv.
const FLOAT_SLOTS: [u32; 8] = [0, 4, 8, 16, 20, 24, 28, 32];
/// Byte offset, inside a vertex, of its bone group.
const GROUP_SLOT: u32 = 12;
/// The frame's group count: one bone per corner.
pub const GROUP_COUNT: u8 = 4;

/// The frame mesh: per vertex `[x, y, z, nx, ny, nz]` as stored and its bone
/// group, and the triangle list. Empty when there is no exe.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardFrameMesh {
    vertices: Arc<[[f32; 6]]>,
    groups: Arc<[u8]>,
    indices: Arc<[u16]>,
}

/// Why [`CardFrameMesh::open`] could not read the mesh. The messages are
/// Eden's; none carries data from the exe.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UiCardMeshError {
    /// The game executable would not read or parse.
    #[error("Gw.exe: {0}")]
    Exe(String),
    /// The frame's mesh was not found exactly once in the executable.
    #[error("Gw.exe: the card frame's mesh was not found exactly once")]
    Anchor,
    /// The vertex initializer was not found, or did not run as expected.
    #[error("Gw.exe: the card frame's vertex initializer did not run as expected")]
    Initializer,
    /// The data is not shaped like the frame mesh.
    #[error("the card frame mesh is not shaped like one")]
    Shape,
}

impl CardFrameMesh {
    /// Reads the frame mesh out of `game_exe`.
    ///
    /// # Errors
    ///
    /// [`UiCardMeshError`]; a caller that gets one uses [`Self::empty`].
    pub fn open(game_exe: &Path) -> Result<Self, UiCardMeshError> {
        let exe = read_exe(game_exe).map_err(|e| UiCardMeshError::Exe(e.to_string()))?;
        let image = PeImage::parse(&exe).map_err(|e| UiCardMeshError::Exe(e.to_string()))?;
        Self::from_image(&image)
    }

    /// [`Self::open`] on a parsed image.
    ///
    /// # Errors
    ///
    /// As [`Self::open`], less the file errors.
    pub fn from_image(image: &PeImage<'_>) -> Result<Self, UiCardMeshError> {
        let text = image
            .sections()
            .find(|s| s.name_str() == Some(".text"))
            .ok_or(UiCardMeshError::Anchor)?;
        let text_va = u32::try_from(image.image_base())
            .ok()
            .and_then(|base| base.checked_add(text.virtual_address))
            .ok_or(UiCardMeshError::Anchor)?;
        let bytes = image
            .read_va(u64::from(text_va), text.raw_size.min(text.virtual_size))
            .map_err(|_| UiCardMeshError::Anchor)?;
        let (indices_va, vertices_va) = find_anchor(bytes)?;
        let writes = initializer::writes_to(image, bytes, vertices_va)
            .map_err(|_| UiCardMeshError::Initializer)?;
        let vertices = collect_vertices(vertices_va, &writes)?;
        // The groups sit in writable `.data`, unwritten by the initializer:
        // their file bytes are their values. `frame_shape` checks them.
        let groups = collect_groups(vertices_va, &|va| {
            writes.get(&va).copied().or_else(|| {
                image
                    .read_va(u64::from(va), 4)
                    .ok()
                    .and_then(|b| b.first_chunk::<4>().copied())
            })
        })?;
        let index_bytes = u32::try_from(INDEX_COUNT * 2).map_err(|_| UiCardMeshError::Shape)?;
        let raw = initializer::const_bytes(image, indices_va, index_bytes)
            .ok_or(UiCardMeshError::Shape)?;
        let indices: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| {
                u16::from_le_bytes([
                    b.first().copied().unwrap_or(0),
                    b.get(1).copied().unwrap_or(0),
                ])
            })
            .collect();
        let mesh = Self::from_parts(vertices, indices)?.with_groups(groups)?;
        if frame_shape(&mesh) {
            Ok(mesh)
        } else {
            Err(UiCardMeshError::Shape)
        }
    }

    /// A mesh from its parts: `[x, y, z, nx, ny, nz]` per vertex (normals in
    /// the stored convention) and a triangle list.
    ///
    /// # Errors
    ///
    /// [`UiCardMeshError::Shape`] if an index is out of range, the list is
    /// not whole triangles, or a value is not finite.
    pub fn from_parts(vertices: Vec<[f32; 6]>, indices: Vec<u16>) -> Result<Self, UiCardMeshError> {
        let whole = indices.len().is_multiple_of(3);
        let in_range = indices.iter().all(|&i| usize::from(i) < vertices.len());
        let finite = vertices.iter().flatten().all(|v| v.is_finite());
        if !whole || !in_range || !finite {
            return Err(UiCardMeshError::Shape);
        }
        Ok(Self {
            vertices: Arc::from(vertices),
            groups: Arc::from([]),
            indices: Arc::from(indices),
        })
    }

    /// The mesh with a bone group per vertex (`0 .. GROUP_COUNT`).
    ///
    /// # Errors
    ///
    /// [`UiCardMeshError::Shape`] if there is not one group per vertex or a
    /// group is out of range.
    pub fn with_groups(mut self, groups: Vec<u8>) -> Result<Self, UiCardMeshError> {
        if groups.len() != self.vertices.len() || groups.iter().any(|&g| g >= GROUP_COUNT) {
            return Err(UiCardMeshError::Shape);
        }
        self.groups = Arc::from(groups);
        Ok(self)
    }

    /// No exe: no mesh.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Whether there is no mesh ([`Self::empty`]).
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() || self.indices.is_empty()
    }

    /// Per vertex `[x, y, z, nx, ny, nz]`; the normal as stored (y and z
    /// swapped against the position's).
    pub fn vertices(&self) -> &[[f32; 6]] {
        &self.vertices
    }

    /// Per vertex its bone group; empty when none were given
    /// ([`Self::with_groups`]).
    pub fn groups(&self) -> &[u8] {
        &self.groups
    }

    /// The triangle list.
    pub fn indices(&self) -> &[u16] {
        &self.indices
    }
}

/// Whether a mesh read from an exe is the frame, not just well typed: every
/// vertex is used, no triangle repeats a vertex, x and y each span at least
/// 0.1 (the card is 0.4 across), and each vertex's group is its corner (0
/// `(−x, +y)`, 1 `(+x, +y)`, 2 `(−x, −y)`, 3 `(+x, −y)`).
fn frame_shape(mesh: &CardFrameMesh) -> bool {
    let vertices = mesh.vertices();
    let mut used = vec![false; vertices.len()];
    for tri in mesh.indices().as_chunks::<3>().0 {
        let &[a, b, c] = tri;
        if a == b || b == c || a == c {
            return false;
        }
        for i in [a, b, c] {
            if let Some(u) = used.get_mut(usize::from(i)) {
                *u = true;
            }
        }
    }
    let span = |k: usize| {
        let (lo, hi) = vertices
            .iter()
            .filter_map(|v| v.get(k).copied())
            .fold((f32::MAX, f32::MIN), |(lo, hi), c| (lo.min(c), hi.max(c)));
        hi - lo
    };
    let corners = vertices
        .iter()
        .zip(mesh.groups())
        .all(|(v, &g)| corner(v[0], v[1]) == Some(g));
    used.iter().all(|&u| u)
        && span(0) >= 0.1
        && span(1) >= 0.1
        && mesh.groups().len() == vertices.len()
        && corners
}

/// The corner group of a frame vertex at `(x, y)`, by strict sign; `None`
/// on an axis.
fn corner(x: f32, y: f32) -> Option<u8> {
    let side = |c: f32| (c != 0.0).then_some(c > 0.0);
    match (side(x)?, side(y)?) {
        (false, true) => Some(0),
        (true, true) => Some(1),
        (false, false) => Some(2),
        (true, false) => Some(3),
    }
}

/// Every vertex's bone group at `vertices_va`, read through `read` (the
/// initializer's writes over the file).
fn collect_groups(
    vertices_va: u32,
    read: &dyn Fn(u32) -> Option<[u8; 4]>,
) -> Result<Vec<u8>, UiCardMeshError> {
    (0..VERTEX_COUNT)
        .map(|k| {
            let va = u32::try_from(k)
                .ok()
                .and_then(|k| k.checked_mul(STRIDE))
                .and_then(|off| off.checked_add(GROUP_SLOT))
                .and_then(|off| vertices_va.checked_add(off))
                .ok_or(UiCardMeshError::Shape)?;
            let group = read(va)
                .map(u32::from_le_bytes)
                .ok_or(UiCardMeshError::Shape)?;
            u8::try_from(group)
                .ok()
                .filter(|&g| g < GROUP_COUNT)
                .ok_or(UiCardMeshError::Shape)
        })
        .collect()
}

/// The one `push indices; push 0x3f6; push verts; push 0x107; push 0xb8`
/// run in `text`: `(indices_va, vertices_va)`.
fn find_anchor(text: &[u8]) -> Result<(u32, u32), UiCardMeshError> {
    let mut found = None;
    for window in text.windows(25) {
        if let &[
            0x68,
            i0,
            i1,
            i2,
            i3,
            0x68,
            0xF6,
            0x03,
            0x00,
            0x00,
            0x68,
            v0,
            v1,
            v2,
            v3,
            0x68,
            0x07,
            0x01,
            0x00,
            0x00,
            0x68,
            0xB8,
            0x00,
            0x00,
            0x00,
        ] = window
        {
            if found.is_some() {
                return Err(UiCardMeshError::Anchor);
            }
            found = Some((
                u32::from_le_bytes([i0, i1, i2, i3]),
                u32::from_le_bytes([v0, v1, v2, v3]),
            ));
        }
    }
    found.ok_or(UiCardMeshError::Anchor)
}

/// The vertices the initializer wrote at `vertices_va`: every float slot of
/// every vertex must have been written.
fn collect_vertices(vertices_va: u32, writes: &Writes) -> Result<Vec<[f32; 6]>, UiCardMeshError> {
    let mut out = Vec::with_capacity(VERTEX_COUNT);
    for k in 0..VERTEX_COUNT {
        let base = u32::try_from(k)
            .ok()
            .and_then(|k| k.checked_mul(STRIDE))
            .and_then(|off| vertices_va.checked_add(off))
            .ok_or(UiCardMeshError::Shape)?;
        let slot = |off: u32| -> Option<f32> {
            writes
                .get(&base.checked_add(off)?)
                .map(|b| f32::from_le_bytes(*b))
        };
        let all: Option<Vec<f32>> = FLOAT_SLOTS.iter().map(|&off| slot(off)).collect();
        let all = all.ok_or(UiCardMeshError::Shape)?;
        let v = [0, 1, 2, 3, 4, 5].map(|i| all.get(i).copied().unwrap_or(f32::NAN));
        // The frame is 0.4 world units across; anything far outside is not it.
        let plausible = v.iter().all(|c| c.is_finite())
            && v.get(..3).is_some_and(|p| p.iter().all(|c| c.abs() <= 1.0));
        if !plausible {
            return Err(UiCardMeshError::Shape);
        }
        out.push(v);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
