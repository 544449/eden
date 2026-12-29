//! The terrain pass' geometry: a map's heightfield turned into drawable
//! patches.
//!
//! A map's ground is a rectangular grid of heights. This module turns one into
//! [`MeshDesc`] descriptors and vertex/index byte blocks — exactly what
//! [`MeshPass::upload_mesh`](crate::MeshPass::upload_mesh) and
//! [`Scene::load`](crate::Scene::load) already take, so terrain enters the
//! renderer through the door a model already uses and adds no second one.
//!
//! # What crosses into this module, and what deliberately does not
//!
//! `crates/eden-assets/src/map/terrain.rs` is the decoder. **Its types do not
//! appear here.** The crate boundary rules let this crate name
//! `eden-assets` only for the declared seam set
//! (`TextureDesc`, `TextureFormat`, `MeshDesc`), and a parser output type is
//! never admissible: `TerrainChunk` borrows the archive buffer and grows a
//! field every time the format is understood better, which are the two
//! properties `MeshDesc` exists to keep out of a frame.
//!
//! So the input is [`HeightGrid`] — a `&[f32]` and two counts — and
//! [`GridPlacement`], four `[f32; 3]`s. Nothing in this file is an
//! `eden-assets` type and nothing here forces one into the seam set.
//!
//! # The placement is DATA, not a convention this module knows
//!
//! Eden's world space **is** the game's, and no crate re-bases the
//! data. This module therefore does not know that the game's cell is 96 units, that
//! grid rows grow toward `−y`, that a stored height is a world `z`, or that
//! world up is `−Z`. All four are the caller's, supplied as
//! [`GridPlacement`]'s three step vectors — the same reason
//! [`SceneCamera::up`](crate::SceneCamera) is a parameter rather than a
//! constant.
//!
//! The consequence worth stating: **the normals follow the placement.** A
//! caller that hands over a mirrored basis gets a mesh whose normals point
//! into the ground, because they are the surface normals of the
//! parametrisation it supplied. That is the correct behaviour for a module
//! that has been told the mapping rather than assumed it, and it is what
//! `the_normal_sense_follows_the_supplied_placement` pins.
//!
//! # The diagonal is the client's
//!
//! Each cell is two triangles, and which diagonal splits them is a visible
//! choice, not an implementation detail: the two options disagree wherever a
//! cell's four corners are not coplanar, which is most of a landscape. The
//! client splits on the **B–C diagonal** — corners `A = (c, r)`,
//! `B = (c+1, r)`, `C = (c, r+1)`, `D = (c+1, r+1)`, triangles `ABC` and
//! `BDC` — so the drawn surface is the one its own height query answers from.
//!
//! Source: `GWToolboxpp/GWToolboxdll/Utils/TerrainDrape.cpp` `SolveSurfaceUnguarded` — *"Cell is
//! split on the B-C diagonal (fx+fy==1), matching the game's triangulation"* — the client uses the same split; a
//! plain bilinear is **not** what the client does. GWToolbox++ is MIT.
//!
//! # The normals agree with that source term for term, and that is checkable
//!
//! Vertex normals are central differences over the grid, lifted through the
//! placement:
//!
//! ```text
//! tu = column_step + (dh/du) * height_step
//! tv = row_step    + (dh/dv) * height_step
//! n  = normalize(cross(tu, tv))
//! ```
//!
//! Under the game's own placement — `column_step = (96, 0, 0)`,
//! `row_step = (0, −96, 0)`, `height_step = (0, 0, 1)` — that reduces to
//! `normalize(dh_du/96, −dh_dv/96, −1)`, which is `TerrainDrape.cpp`'s face
//! normal `normalize(dzdx, dzdy, −1)` with its own `dzdx = (zB−zA)/96`,
//! `dzdy = −(zC−zA)/96` substituted. `the_game_placement_reduces_to_the_client_face_normal`
//! asserts the reduction on a fixture rather than leaving it as prose.
//!
//! **The difference from the client's formula is that these are per-VERTEX and
//! that is Eden's choice, stated rather than implied.** A face normal would
//! need six vertices per cell — the same corner cannot carry two triangles'
//! normals — which is a sixfold cost for a flat-shaded surface. On a flat
//! region the two agree exactly; on a slope the vertex normal is the average
//! of the neighbouring cells' planes.
//!
//! # Patches, and why the grid is split at all
//!
//! [`MeshDesc::index_width`] is `2` for every geoset the model format can
//! express and this module emits the same, so **one draw addresses at most
//! 65,536 vertices**. A retail map reaches 1,048,576 cells
//! (`eden_assets::map::terrain::MAX_GRID_CELLS`), so the grid is cut into
//! patches of at most [`MAX_PATCH_CELLS`] cells a side and each patch is one
//! draw.
//!
//! **Patches duplicate their shared edge vertices, and the seam is invisible
//! because the normals are computed from the WHOLE grid** — a patch's edge
//! vertex reads its neighbour across the boundary exactly as an interior one
//! does. Computing them per patch instead would put a visible crease along
//! every patch boundary, which is the defect
//! `a_patch_edge_normal_matches_the_same_vertex_in_a_single_patch_build`
//! exists to catch.
//!
//! # Failure policy
//!
//! Total, and every refusal is a stated precondition on the caller's own
//! numbers rather than on the map: a grid with no cell, a height count that
//! does not match the dimensions, a patch size that would overflow a `u16`
//! index, and a placement that is not finite or whose two grid steps are
//! parallel. **A map's own bytes cannot reach any of them**, which is the
//! point: a hostile heightfield is `f32`s, and the one thing an `f32` can do
//! here is be non-finite — [`TerrainMesh::non_finite_heights`] counts those and
//! substitutes `0.0`, so one `NaN` costs one flat vertex rather than blanking
//! the map.
//!
//! # The terrain's parts
//!
//! [`texture`] picks each cell's tile texture and bakes the per-cell index map, [`lightmap`]
//! bakes the per-chunk light-map plate, [`pass`] uploads the tiles and draws the terrain,
//! [`shiny`] binds the terrain shiny pass, and [`pool`] is the map where puddles gather.

pub mod lightmap;
pub mod pass;
pub mod pool;
pub mod shiny;
pub mod texture;

use std::num::NonZeroU16;

use eden_assets::model::MeshDesc;
use eden_math::v3::cross;

use crate::terrain::texture::{Layer, TerrainSurface};

/// Bytes per terrain vertex: position at `0`, normal at `12`, both `f32[3]`.
///
/// Deliberately the layout `MeshDesc` already describes for a model geoset
/// rather than a second one — the mesh pipeline reads it through the
/// descriptor, so nothing downstream knows terrain from a model.
pub const VERTEX_STRIDE: u16 = 24;

/// Byte offset of the position attribute within a terrain vertex.
pub const POSITION_OFFSET: u16 = 0;

/// Byte offset of the normal attribute within a terrain vertex.
pub const NORMAL_OFFSET: u16 = 12;

/// The largest patch side, in cells, that keeps a patch inside a `u16` index
/// space.
///
/// A patch of `n` cells a side has `(n + 1)²` vertices, so `n = 255` gives
/// exactly 65,536 — indices `0..=65,535`, which is `u16::MAX` and fits — while
/// `n = 256` gives 66,049 and does not.
///
/// **This constant was 254 for one build**, on the reasoning that 65,536 is
/// *past* what a `u16` can name. It is not: 65,536 is the COUNT and 65,535 is
/// the largest INDEX, and the two differ by one.
/// `the_patch_cap_is_the_largest_side_that_fits_a_u16_index` caught it, which
/// is the whole reason that test asserts the cap is the LARGEST such side
/// rather than merely a safe one — a safety-only assertion passes every value
/// below the true bound, including a wrong one.
pub const MAX_PATCH_CELLS: u32 = 255;

/// The patch side [`build`] is normally called with.
///
/// 64 cells is 4,225 vertices and 8,192 triangles per draw. Smaller than the
/// cap on purpose: the cap is what a `u16` allows, and a draw call is not free,
/// but neither is a 100 KB vertex buffer that a single frustum plane rejects
/// whole. Nothing here culls yet, so this number is a starting point rather
/// than a measurement — it is a parameter of [`build`] so that changing it
/// costs a call-site edit and not a recompile of a constant nobody reads.
pub const DEFAULT_PATCH_CELLS: u32 = 64;

/// Why a terrain mesh could not be built.
///
/// **Every variant is a precondition on the CALLER'S numbers.** None of them
/// is reachable from a map's own bytes — see the module docs' failure policy.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TerrainMeshError {
    /// A grid dimension is under two vertices, so it spans no cell.
    #[error("a terrain grid needs at least 2 columns and 2 rows, got {columns}x{rows}")]
    GridTooSmall {
        /// Vertex columns the caller supplied.
        columns: u32,
        /// Vertex rows the caller supplied.
        rows: u32,
    },
    /// The height slice is not `columns * rows` long.
    #[error("a {columns}x{rows} terrain grid needs {expected} heights, got {found}")]
    HeightCountMismatch {
        /// Vertex columns the caller supplied.
        columns: u32,
        /// Vertex rows the caller supplied.
        rows: u32,
        /// `columns * rows`.
        expected: u64,
        /// `heights.len()`.
        found: u64,
    },
    /// `columns * rows` does not fit this machine's address space.
    #[error("a {columns}x{rows} terrain grid does not fit in memory")]
    GridTooLarge {
        /// Vertex columns the caller supplied.
        columns: u32,
        /// Vertex rows the caller supplied.
        rows: u32,
    },
    /// The surface's cell grid is not the height grid's cell grid.
    ///
    /// **The off-by-one this exists to refuse.** A height grid of `n` vertices
    /// a side has `n - 1` cells, while the terrain's tile map is `dim` cells
    /// for `dim + 1` bordered vertices. Pairing the *unbordered* heights with
    /// the tile map therefore yields a mesh one cell short on two edges, with
    /// the last tile row and column silently unused — which on a large map is
    /// a one-cell strip nobody sees and is wrong all the same. Sample the
    /// heights through `height_bordered` over `(dim + 1)` vertices a side.
    #[error(
        "the terrain surface is {surface_x}x{surface_y} cells but the height grid has {cells_x}x{cells_y}"
    )]
    SurfaceExtent {
        /// Cells across the surface.
        surface_x: u32,
        /// Cells down the surface.
        surface_y: u32,
        /// Cells across the height grid.
        cells_x: u32,
        /// Cells down the height grid.
        cells_y: u32,
    },
    /// The requested patch side is zero, or past [`MAX_PATCH_CELLS`].
    #[error("a terrain patch side must be 1..={max} cells, got {patch_cells}")]
    PatchSide {
        /// What the caller asked for.
        patch_cells: u32,
        /// [`MAX_PATCH_CELLS`].
        max: u32,
    },
    /// A [`GridPlacement`] component is not finite.
    #[error("the terrain grid placement is not finite")]
    PlacementNotFinite,
    /// [`GridPlacement::column_step`] and [`GridPlacement::row_step`] are
    /// parallel (or one is zero), so the grid has no surface.
    ///
    /// Refused rather than tolerated because every vertex normal would then be
    /// the zero vector, and the picture — uniformly ambient-lit terrain — reads
    /// as a lighting problem rather than as a placement one.
    #[error("the terrain grid placement is degenerate: its column and row steps are parallel")]
    PlacementDegenerate,
}

/// A rectangular grid of heights, row-major.
///
/// `columns` and `rows` count **vertices**, so a grid spans `columns − 1` by
/// `rows − 1` cells. Borrowed rather than owned: the caller already holds the
/// heights and this module copies out of them into vertex blocks.
#[derive(Clone, Copy, Debug)]
pub struct HeightGrid<'a> {
    heights: &'a [f32],
    columns: u32,
    rows: u32,
}

impl<'a> HeightGrid<'a> {
    /// Validates a height slice against the dimensions it claims.
    ///
    /// # Errors
    ///
    /// [`TerrainMeshError::GridTooSmall`] for a grid spanning no cell,
    /// [`TerrainMeshError::GridTooLarge`] if `columns * rows` does not fit a
    /// `usize`, and [`TerrainMeshError::HeightCountMismatch`] if the slice
    /// length is not that product.
    ///
    /// **The length check is `==`, not `>=`.** A slice longer than the
    /// dimensions is the shape a wrong stride produces, and accepting it would
    /// read a correct number of heights out of the wrong places — a mesh that
    /// is fully populated and entirely wrong, which is the failure a picture
    /// cannot attribute.
    pub fn new(heights: &'a [f32], columns: u32, rows: u32) -> Result<Self, TerrainMeshError> {
        if columns < 2 || rows < 2 {
            return Err(TerrainMeshError::GridTooSmall { columns, rows });
        }
        let expected = u64::from(columns).saturating_mul(u64::from(rows));
        if usize::try_from(expected).is_err() {
            return Err(TerrainMeshError::GridTooLarge { columns, rows });
        }
        let found = heights.len() as u64;
        if found != expected {
            return Err(TerrainMeshError::HeightCountMismatch {
                columns,
                rows,
                expected,
                found,
            });
        }
        Ok(Self {
            heights,
            columns,
            rows,
        })
    }

    /// Vertex columns.
    #[must_use]
    pub const fn columns(&self) -> u32 {
        self.columns
    }

    /// Vertex rows.
    #[must_use]
    pub const fn rows(&self) -> u32 {
        self.rows
    }

    /// Cells across: `columns − 1`.
    #[must_use]
    pub const fn cells_x(&self) -> u32 {
        self.columns.saturating_sub(1)
    }

    /// Cells down: `rows − 1`.
    #[must_use]
    pub const fn cells_y(&self) -> u32 {
        self.rows.saturating_sub(1)
    }

    /// The height at `(column, row)`, clamped to the grid, with a non-finite
    /// value substituted by `0.0`.
    ///
    /// Clamping rather than `Option` because every caller here is already
    /// inside the grid or one step outside it for a central difference, and an
    /// `Option` at that site would turn an edge vertex into a special case
    /// whose two arms would then need their own agreement about what an absent
    /// neighbour means. Clamping *is* that agreement: the slope at an edge is
    /// the one-sided difference.
    #[must_use]
    pub fn height(&self, column: u32, row: u32) -> f32 {
        let column = column.min(self.columns.saturating_sub(1));
        let row = row.min(self.rows.saturating_sub(1));
        let index = (row as usize)
            .saturating_mul(self.columns as usize)
            .saturating_add(column as usize);
        let raw = self.heights.get(index).copied().unwrap_or(0.0);
        if raw.is_finite() { raw } else { 0.0 }
    }

    /// How many stored heights are not finite.
    ///
    /// One pass, reported by [`TerrainMesh::non_finite_heights`] so a caller
    /// can say *"this map carried 3 NaNs"* instead of finding three flat
    /// vertices in a picture.
    fn non_finite(&self) -> u64 {
        self.heights.iter().filter(|h| !h.is_finite()).count() as u64
    }
}

/// Where a [`HeightGrid`] sits in the world, as four vectors and no convention.
///
/// A vertex at grid `(column, row)` carrying stored height `h` lands at
///
/// ```text
/// origin + column * column_step + row * row_step + h * height_step
/// ```
///
/// The game's own values, for the one caller that has them:
///
/// ```text
/// origin      = (rect.min_x, rect.max_y, 0)   // the map rect's TOP-LEFT
/// column_step = (96, 0, 0)                    // CELL_SIZE, +x is east
/// row_step    = (0, -96, 0)                   // rows grow toward -y
/// height_step = (0, 0, 1)                     // stored, unscaled, unnegated
/// ```
///
/// **`height_step` is `+z` and world up is `−z`**, which is not a
/// contradiction and is the one place a reader reliably stops: a *larger*
/// stored height is *lower*. Negating it suits a Y-up
/// viewer, a renderer convention rather than the
/// file's; Eden does not, here or anywhere.
#[derive(Clone, Copy, Debug)]
pub struct GridPlacement {
    origin: [f32; 3],
    column_step: [f32; 3],
    row_step: [f32; 3],
    height_step: [f32; 3],
}

impl GridPlacement {
    /// Validates a placement.
    ///
    /// # Errors
    ///
    /// [`TerrainMeshError::PlacementNotFinite`] if any component is `NaN` or
    /// infinite, and [`TerrainMeshError::PlacementDegenerate`] if the column
    /// and row steps are parallel or either is zero.
    pub fn new(
        origin: [f32; 3],
        column_step: [f32; 3],
        row_step: [f32; 3],
        height_step: [f32; 3],
    ) -> Result<Self, TerrainMeshError> {
        let finite = origin
            .iter()
            .chain(&column_step)
            .chain(&row_step)
            .chain(&height_step)
            .all(|v| v.is_finite());
        if !finite {
            return Err(TerrainMeshError::PlacementNotFinite);
        }
        if unit(cross(column_step, row_step)).is_none() {
            return Err(TerrainMeshError::PlacementDegenerate);
        }
        Ok(Self {
            origin,
            column_step,
            row_step,
            height_step,
        })
    }

    /// World position of grid `(column, row)` at stored height `h`.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "a grid index is at most GridDim::MAX + 1 = 32,769, and every integer below 2^24 is exact in f32; the format caps a dimension at 32,768 (eden_assets::map::terrain::GridDim::MAX) and HeightGrid::new caps the product, so the value that would lose precision cannot be constructed"
    )]
    pub fn position(&self, column: u32, row: u32, height: f32) -> [f32; 3] {
        let c = column as f32;
        let r = row as f32;
        let mut out = [0.0_f32; 3];
        for axis in 0..3 {
            let o = self.origin.get(axis).copied().unwrap_or(0.0);
            let cs = self.column_step.get(axis).copied().unwrap_or(0.0);
            let rs = self.row_step.get(axis).copied().unwrap_or(0.0);
            let hs = self.height_step.get(axis).copied().unwrap_or(0.0);
            if let Some(slot) = out.get_mut(axis) {
                *slot = o + c * cs + r * rs + height * hs;
            }
        }
        out
    }

    /// The world displacement per grid column.
    #[must_use]
    pub const fn column_step(&self) -> [f32; 3] {
        self.column_step
    }

    /// The world displacement per grid row.
    #[must_use]
    pub const fn row_step(&self) -> [f32; 3] {
        self.row_step
    }

    /// The world displacement per unit of stored height.
    #[must_use]
    pub const fn height_step(&self) -> [f32; 3] {
        self.height_step
    }

    /// The normal of a flat cell under this placement: `cross(column, row)`,
    /// normalised.
    ///
    /// Non-degeneracy is checked in [`GridPlacement::new`], so this is always
    /// a unit vector; the fallback exists so a future constructor cannot make
    /// it a `NaN` source.
    fn flat_normal(&self) -> [f32; 3] {
        unit(cross(self.column_step, self.row_step)).unwrap_or([0.0, 0.0, 0.0])
    }
}

/// One drawable rectangle of a terrain grid.
///
/// The first five accessors are exactly `Scene::load`'s geometry arguments, in
/// order, which is what lets a composition root forward a patch without naming
/// anything else.
#[derive(Clone, Debug)]
pub struct TerrainPatch {
    desc: MeshDesc,
    vertices: Vec<u8>,
    indices: Vec<u8>,
    min: [f32; 3],
    max: [f32; 3],
    first_column: u32,
    first_row: u32,
    columns: u32,
    rows: u32,
}

impl TerrainPatch {
    /// The descriptor the mesh pass binds this patch with.
    #[must_use]
    pub const fn desc(&self) -> MeshDesc {
        self.desc
    }

    /// The packed vertex block: `columns * rows` vertices of
    /// [`VERTEX_STRIDE`] bytes.
    #[must_use]
    pub fn vertices(&self) -> &[u8] {
        &self.vertices
    }

    /// The packed index block: little-endian `u16`, six per cell.
    #[must_use]
    pub fn indices(&self) -> &[u8] {
        &self.indices
    }

    /// The patch's axis-aligned bounding box in world space, `(min, max)`.
    #[must_use]
    pub const fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        (self.min, self.max)
    }

    /// The grid column this patch's first vertex column came from.
    #[must_use]
    pub const fn first_column(&self) -> u32 {
        self.first_column
    }

    /// The grid row this patch's first vertex row came from.
    #[must_use]
    pub const fn first_row(&self) -> u32 {
        self.first_row
    }

    /// Vertex columns in this patch.
    #[must_use]
    pub const fn columns(&self) -> u32 {
        self.columns
    }

    /// Vertex rows in this patch.
    #[must_use]
    pub const fn rows(&self) -> u32 {
        self.rows
    }

    /// Triangles in this patch.
    #[must_use]
    pub const fn triangles(&self) -> u32 {
        self.columns
            .saturating_sub(1)
            .saturating_mul(self.rows.saturating_sub(1))
            .saturating_mul(2)
    }
}

/// A whole terrain grid, cut into drawable patches.
#[derive(Clone, Debug)]
pub struct TerrainMesh {
    patches: Vec<TerrainPatch>,
    non_finite_heights: u64,
    min: [f32; 3],
    max: [f32; 3],
}

impl TerrainMesh {
    /// The patches, in row-major patch order.
    #[must_use]
    pub fn patches(&self) -> &[TerrainPatch] {
        &self.patches
    }

    /// How many heights in the source grid were not finite and were drawn as
    /// `0.0`.
    ///
    /// **Reported rather than refused.** Zero for every retail map measured;
    /// a non-zero count is a fact about the file, and the alternative — one
    /// `NaN` blanking a whole map — hides it.
    #[must_use]
    pub const fn non_finite_heights(&self) -> u64 {
        self.non_finite_heights
    }

    /// The union of every patch's bounding box, in world space.
    #[must_use]
    pub const fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        (self.min, self.max)
    }

    /// Triangles across every patch.
    #[must_use]
    /// Triangles across every patch, from the descriptor's index count for the
    /// same reason [`TerrainMesh::vertices`] gives.
    pub fn triangles(&self) -> u64 {
        self.patches
            .iter()
            .map(|p| u64::from(p.desc.index_count).checked_div(3).unwrap_or(0))
            .fold(0_u64, u64::saturating_add)
    }

    /// Vertices across every patch, edge duplicates included.
    #[must_use]
    /// Vertices across every patch.
    ///
    /// **Read from each patch's `MeshDesc`, not from `columns * rows`.** That
    /// product is the vertex count of a SHARED grid and is wrong by 4x for
    /// [`build_textured`], whose patches carry four unshared vertices per cell.
    /// The descriptor is what the draw actually binds, so it is right for both
    /// builders.
    pub fn vertices(&self) -> u64 {
        self.patches
            .iter()
            .map(|p| u64::from(p.desc.vertex_count))
            .fold(0_u64, u64::saturating_add)
    }
}

/// Builds the drawable patches for one heightfield.
///
/// `patch_cells` is the largest patch side in **cells**; the last patch in each
/// direction is whatever remains. Pass [`DEFAULT_PATCH_CELLS`] unless there is
/// a measurement saying otherwise.
///
/// # Errors
///
/// [`TerrainMeshError::PatchSide`] for a `patch_cells` of zero or past
/// [`MAX_PATCH_CELLS`]. The grid and the placement were validated by their own
/// constructors, so nothing else here can fail.
pub fn build(
    grid: &HeightGrid<'_>,
    placement: &GridPlacement,
    patch_cells: u32,
) -> Result<TerrainMesh, TerrainMeshError> {
    if patch_cells == 0 || patch_cells > MAX_PATCH_CELLS {
        return Err(TerrainMeshError::PatchSide {
            patch_cells,
            max: MAX_PATCH_CELLS,
        });
    }

    let flat = placement.flat_normal();
    let mut patches = Vec::new();
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];

    let mut first_row = 0_u32;
    while first_row < grid.cells_y() {
        let rows = patch_cells
            .min(grid.cells_y().saturating_sub(first_row))
            .saturating_add(1);
        let mut first_column = 0_u32;
        while first_column < grid.cells_x() {
            let columns = patch_cells
                .min(grid.cells_x().saturating_sub(first_column))
                .saturating_add(1);
            let patch = build_patch(
                grid,
                placement,
                flat,
                first_column,
                first_row,
                columns,
                rows,
            );
            merge(&mut min, &mut max, patch.min, patch.max);
            patches.push(patch);
            first_column = first_column.saturating_add(patch_cells);
        }
        first_row = first_row.saturating_add(patch_cells);
    }

    if patches.is_empty() {
        // Unreachable: `HeightGrid::new` refuses a grid spanning no cell, so
        // both loops run at least once. Written so the bounds a caller reads
        // are never the sentinel infinities.
        min = [0.0; 3];
        max = [0.0; 3];
    }

    Ok(TerrainMesh {
        patches,
        non_finite_heights: grid.non_finite(),
        min,
        max,
    })
}

/// One patch: `columns * rows` vertices out of the grid at `(first_column,
/// first_row)`, and two triangles per cell.
///
/// **The heights and their neighbours are read from `grid`, never from the
/// patch**, which is what makes a patch edge normal equal to the same
/// vertex's normal in a single-patch build. See the module docs.
fn build_patch(
    grid: &HeightGrid<'_>,
    placement: &GridPlacement,
    flat: [f32; 3],
    first_column: u32,
    first_row: u32,
    columns: u32,
    rows: u32,
) -> TerrainPatch {
    let vertex_count = (columns as usize).saturating_mul(rows as usize);
    let mut vertices = Vec::with_capacity(vertex_count.saturating_mul(VERTEX_STRIDE as usize));
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];

    for local_row in 0..rows {
        let row = first_row.saturating_add(local_row);
        for local_column in 0..columns {
            let column = first_column.saturating_add(local_column);
            let position = placement.position(column, row, grid.height(column, row));
            let normal = vertex_normal(grid, placement, flat, column, row);
            merge(&mut min, &mut max, position, position);
            for value in position.iter().chain(&normal) {
                vertices.extend_from_slice(&value.to_le_bytes());
            }
        }
    }

    let cells_x = columns.saturating_sub(1);
    let cells_y = rows.saturating_sub(1);
    let index_count = (cells_x as usize)
        .saturating_mul(cells_y as usize)
        .saturating_mul(6);
    let mut indices = Vec::with_capacity(index_count.saturating_mul(2));
    for row in 0..cells_y {
        for column in 0..cells_x {
            // A, B, C, D as `TerrainDrape.cpp` names them, and the B-C
            // diagonal as it splits them: A-B-C is the lower triangle
            // (`fx + fy <= 1`), B-D-C the upper.
            let a = local_index(columns, column, row);
            let b = local_index(columns, column.saturating_add(1), row);
            let c = local_index(columns, column, row.saturating_add(1));
            let d = local_index(columns, column.saturating_add(1), row.saturating_add(1));
            for index in [a, b, c, b, d, c] {
                indices.extend_from_slice(&index.to_le_bytes());
            }
        }
    }

    let desc = MeshDesc {
        vertex_count: u32::try_from(vertex_count).unwrap_or(u32::MAX),
        // `VERTEX_STRIDE` is a non-zero literal, so this cannot be `None`;
        // `1` is the smallest legal stride and would draw nothing recognisable
        // rather than panic.
        stride: NonZeroU16::new(VERTEX_STRIDE).unwrap_or(NonZeroU16::MIN),
        position_offset: POSITION_OFFSET,
        group_offset: None,
        normal_offset: NonZeroU16::new(NORMAL_OFFSET),
        // No texcoord: nothing binds a terrain texture yet.
        texcoord0_offset: None,
        texcoord1_offset: None,
        texcoord2_offset: None,
        texcoord3_offset: None,
        texcoord4_offset: None,
        texcoord5_offset: None,
        tangent_offset: None,
        bitangent_offset: None,
        index_count: u32::try_from(index_count).unwrap_or(u32::MAX),
        index_width: 2,
    };

    TerrainPatch {
        desc,
        vertices,
        indices,
        min,
        max,
        first_column,
        first_row,
        columns,
        rows,
    }
}

// ---------------------------------------------------------------------------
// The textured path: unshared quads carrying three baked UV layers
// ---------------------------------------------------------------------------

/// Bytes per **textured** terrain vertex: position `0`, normal `12`, the three
/// layers' coordinates inside their tile at `24`, `28` and `32`, and the three
/// layers' slices at [`LAYER_SLICES_OFFSET`].
///
/// Four vertices per cell instead of a shared grid — see [`build_textured`]
/// for why that cost is forced rather than chosen.
pub const TEXTURED_VERTEX_STRIDE: u16 = 44;

/// Byte offset of layer 0's coordinate inside its tile: two `u16`, unsigned
/// normalised, `0..1` across the tile.
pub const TEXCOORD0_OFFSET: u16 = 24;

/// Byte offset of layer 1's coordinate inside its tile, as layer 0's.
pub const TEXCOORD1_OFFSET: u16 = 28;

/// Byte offset of layer 2's coordinate inside its tile, as layer 0's.
pub const TEXCOORD2_OFFSET: u16 = 32;

/// Byte offset of the layers' slices: four `u16`, layer 0 to 2 then a zero.
/// Each is the layer's array slice plus one, and [`NO_LAYER_SLICE`] for a slot
/// the cell does not use.
pub const LAYER_SLICES_OFFSET: u16 = 36;

/// The slice word of a layer slot a cell does not use; it draws nothing.
pub const NO_LAYER_SLICE: u16 = 0;

/// The largest textured patch side, in cells, that keeps a patch inside a
/// `u16` index space.
///
/// **Half [`MAX_PATCH_CELLS`], and not by coincidence.** A shared grid of `n`
/// cells a side has `(n + 1)²` vertices; an unshared one has `4n²`. So the cap
/// solves `4n² <= 65_536`, giving `n = 128` exactly — 65,536 vertices, indices
/// `0..=65,535`. `129` gives 66,564 and does not fit.
///
/// Asserted as the **largest** side that fits rather than merely a safe one,
/// for the reason [`MAX_PATCH_CELLS`] records: a safety-only test passes every
/// value below the true bound, including a timid one.
pub const MAX_TEXTURED_PATCH_CELLS: u32 = 128;

/// Builds a terrain mesh whose vertices carry the terrain blend's three baked
/// UV layers.
///
/// # Why this is a second builder rather than a flag on [`build`]
///
/// The two produce genuinely different meshes. [`build`] emits a **shared
/// grid**, which is the right shape for an untextured heightfield and is what
/// every existing caller wants. This emits **four unshared vertices per cell**,
/// as the client's near ground does, and the split is forced by the texture
/// coordinates: each corner of a cell names a corner of its layers' quarters
/// ([`Layer::corner_uv`](crate::terrain::texture::Layer::corner_uv)), so a
/// vertex shared between cells would need different coordinates in each.
///
/// The cost is **4x the vertices of the shared grid** and a longer stride.
///
/// # The normals are the shared grid's
///
/// Each of a cell's four corners takes the vertex normal of the grid node it
/// sits on, computed by the same central difference [`build`] uses. So the
/// surface still shades as one continuous sheet: the split duplicates vertices
/// but does not duplicate *normals*, and a faceted look would mean this went
/// wrong rather than that unshared vertices are faceted by nature.
///
/// # Errors
///
/// As [`build`], plus [`TerrainMeshError::PatchSide`] above
/// [`MAX_TEXTURED_PATCH_CELLS`].
pub fn build_textured(
    grid: &HeightGrid<'_>,
    placement: &GridPlacement,
    surface: &TerrainSurface,
    patch_cells: u32,
) -> Result<TerrainMesh, TerrainMeshError> {
    if patch_cells == 0 || patch_cells > MAX_TEXTURED_PATCH_CELLS {
        return Err(TerrainMeshError::PatchSide {
            patch_cells,
            max: MAX_TEXTURED_PATCH_CELLS,
        });
    }

    let flat = placement.flat_normal();
    let cells_x = grid.cells_x();
    let cells_y = grid.cells_y();
    // Refused rather than clamped. `TerrainSurface` clamps its own reads, so a
    // mismatch here would not crash -- it would draw a mesh one cell short and
    // leave the last tile row unused, which is invisible on a large map.
    if surface.width() != cells_x || surface.height() != cells_y {
        return Err(TerrainMeshError::SurfaceExtent {
            surface_x: surface.width(),
            surface_y: surface.height(),
            cells_x,
            cells_y,
        });
    }
    let mut spans = Vec::new();
    let mut first_row = 0;
    while first_row < cells_y {
        let rows = patch_cells.min(cells_y.saturating_sub(first_row));
        let mut first_column = 0;
        while first_column < cells_x {
            let columns = patch_cells.min(cells_x.saturating_sub(first_column));
            spans.push(PatchSpan {
                first_column,
                first_row,
                columns,
                rows,
            });
            first_column = first_column.saturating_add(columns);
        }
        first_row = first_row.saturating_add(rows);
    }

    // The patches build side by side (~150 ms of a map load in one thread)
    // and keep row-major order.
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let per_thread = spans.len().div_ceil(threads).max(1);
    let patches: Vec<TerrainPatch> = std::thread::scope(|scope| {
        let workers: Vec<_> = spans
            .chunks(per_thread)
            .map(|run| {
                scope.spawn(move || {
                    run.iter()
                        .map(|&span| build_textured_patch(grid, placement, surface, flat, span))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for patch in &patches {
        let (lo, hi) = patch.bounds();
        merge(&mut min, &mut max, lo, hi);
    }

    Ok(TerrainMesh {
        patches,
        non_finite_heights: grid.non_finite(),
        min,
        max,
    })
}

/// Which cells of the grid one patch covers.
///
/// A struct rather than four `u32` arguments: four positional counts of the
/// same type is a call site where a transposition compiles and draws a patch
/// somewhere else.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct PatchSpan {
    first_column: u32,
    first_row: u32,
    columns: u32,
    rows: u32,
}

/// One textured patch: `columns * rows` cells, four unshared vertices each.
fn build_textured_patch(
    grid: &HeightGrid<'_>,
    placement: &GridPlacement,
    surface: &TerrainSurface,
    flat: [f32; 3],
    span: PatchSpan,
) -> TerrainPatch {
    let PatchSpan {
        first_column,
        first_row,
        columns,
        rows,
    } = span;
    let cell_count = (columns as usize).saturating_mul(rows as usize);
    let vertex_count = cell_count.saturating_mul(4);
    let mut vertices =
        Vec::with_capacity(vertex_count.saturating_mul(TEXTURED_VERTEX_STRIDE as usize));
    let mut indices = Vec::with_capacity(cell_count.saturating_mul(12));
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];

    let mut next_vertex = 0_u32;
    for local_row in 0..rows {
        let row = first_row.saturating_add(local_row);
        for local_column in 0..columns {
            let column = first_column.saturating_add(local_column);
            let layers = surface.layers_at(column, row);

            // Corner order is the client's: 0 = TL (c, r), 1 = TR, 2 = BL,
            // 3 = BR, and the two triangles split on the B-C diagonal exactly
            // as `build` does, so both meshes draw the same surface.
            for corner in 0..4_u8 {
                let dx = u32::from(corner & 1);
                let dy = u32::from((corner >> 1) & 1);
                let c = column.saturating_add(dx);
                let r = row.saturating_add(dy);
                let position = placement.position(c, r, grid.height(c, r));
                let normal = vertex_normal(grid, placement, flat, c, r);
                merge(&mut min, &mut max, position, position);
                for value in position.iter().chain(&normal) {
                    vertices.extend_from_slice(&value.to_le_bytes());
                }
                for layer in layers {
                    let uv = layer.map_or([0.0; 2], |layer| layer.corner_uv(corner));
                    for value in uv {
                        vertices.extend_from_slice(&unorm16(value).to_le_bytes());
                    }
                }
                for layer in layers {
                    vertices.extend_from_slice(&slice_word(layer).to_le_bytes());
                }
                vertices.extend_from_slice(&NO_LAYER_SLICE.to_le_bytes());
            }

            let base = u16::try_from(next_vertex).unwrap_or(u16::MAX);
            for offset in [0_u16, 1, 2, 1, 3, 2] {
                indices.extend_from_slice(&base.saturating_add(offset).to_le_bytes());
            }
            next_vertex = next_vertex.saturating_add(4);
        }
    }

    let index_count = cell_count.saturating_mul(6);
    let desc = MeshDesc {
        vertex_count: u32::try_from(vertex_count).unwrap_or(u32::MAX),
        stride: NonZeroU16::new(TEXTURED_VERTEX_STRIDE).unwrap_or(NonZeroU16::MIN),
        position_offset: POSITION_OFFSET,
        group_offset: None,
        normal_offset: NonZeroU16::new(NORMAL_OFFSET),
        // **All three, always, on this path**: the bake always writes three
        // layers' coordinates (two `u16` each, not `f32`; `terrain::pass` reads
        // them by its own vertex layout). A slot a cell does not use carries
        // `NO_LAYER_SLICE` and draws nothing.
        texcoord0_offset: NonZeroU16::new(TEXCOORD0_OFFSET),
        texcoord1_offset: NonZeroU16::new(TEXCOORD1_OFFSET),
        texcoord2_offset: NonZeroU16::new(TEXCOORD2_OFFSET),
        texcoord3_offset: None,
        texcoord4_offset: None,
        texcoord5_offset: None,
        tangent_offset: None,
        bitangent_offset: None,
        index_count: u32::try_from(index_count).unwrap_or(u32::MAX),
        index_width: 2,
    };

    TerrainPatch {
        desc,
        vertices,
        indices,
        min,
        max,
        first_column,
        first_row,
        columns,
        rows,
    }
}

/// A `0..1` coordinate as an unsigned normalised `u16` (clamped, rounded).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0..=65535 and rounded before the cast"
)]
fn unorm16(value: f32) -> u16 {
    (value.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16
}

/// A layer slot's slice word: the slice plus one, or [`NO_LAYER_SLICE`].
fn slice_word(layer: Option<Layer>) -> u16 {
    layer.map_or(NO_LAYER_SLICE, |layer| layer.slice.saturating_add(1))
}

/// The `u16` index of a patch-local vertex.
///
/// `build` caps a patch at [`MAX_PATCH_CELLS`], so `columns * rows` is at most
/// 65,025 and the cast cannot truncate; the saturating fallback draws a
/// degenerate triangle rather than a wrong one if that cap is ever raised
/// without this being revisited.
fn local_index(columns: u32, column: u32, row: u32) -> u16 {
    let flat = (row as usize)
        .saturating_mul(columns as usize)
        .saturating_add(column as usize);
    u16::try_from(flat).unwrap_or(u16::MAX)
}

/// The vertex normal at grid `(column, row)`.
///
/// Central differences over the grid, lifted through the placement — see the
/// module docs for the derivation and for how it reduces to the client's own
/// face normal under the game's placement.
#[allow(
    clippy::similar_names,
    reason = "`dh_du` and `dh_dv` are the partial derivatives along the grid's two parameters, and they are the names the module docs' formula uses; renaming one breaks the link between the code and the derivation it is checked against"
)]
fn vertex_normal(
    grid: &HeightGrid<'_>,
    placement: &GridPlacement,
    flat: [f32; 3],
    column: u32,
    row: u32,
) -> [f32; 3] {
    let (dh_du, dh_dv) = slopes(grid, column, row);
    let tu = axpy(placement.column_step, dh_du, placement.height_step);
    let tv = axpy(placement.row_step, dh_dv, placement.height_step);
    // The fallback is the flat-cell normal and not a constant: a
    // `cross(tu, tv)` of zero needs `tu` parallel to `tv`, which
    // `GridPlacement::new` has already excluded for the steps themselves, so
    // reaching it needs a slope pathological enough to rotate one onto the
    // other. Falling back to the surface's own flat normal keeps that vertex
    // in the same lighting family as its neighbours.
    unit(cross(tu, tv)).unwrap_or(flat)
}

/// `(dh/du, dh/dv)` at `(column, row)`, per one grid step.
///
/// Central where both neighbours exist and one-sided at an edge, which is what
/// [`HeightGrid::height`]'s clamping produces: the span is `2` in the interior
/// and `1` at a boundary, and dividing by the actual span is what keeps an edge
/// slope the same magnitude as an interior one rather than half of it.
#[allow(
    clippy::similar_names,
    clippy::cast_precision_loss,
    reason = "`dh_du`/`dh_dv` are the module docs' own names for the two partials -- see `vertex_normal`; and the span is 1 or 2 by construction, since it is the distance between two clamped neighbours of one vertex"
)]
fn slopes(grid: &HeightGrid<'_>, column: u32, row: u32) -> (f32, f32) {
    let left = column.saturating_sub(1);
    let right = column
        .saturating_add(1)
        .min(grid.columns().saturating_sub(1));
    let up = row.saturating_sub(1);
    let down = row.saturating_add(1).min(grid.rows().saturating_sub(1));

    let du = right.saturating_sub(left);
    let dv = down.saturating_sub(up);
    let dh_du = if du == 0 {
        0.0
    } else {
        (grid.height(right, row) - grid.height(left, row)) / du as f32
    };
    let dh_dv = if dv == 0 {
        0.0
    } else {
        (grid.height(column, down) - grid.height(column, up)) / dv as f32
    };
    (dh_du, dh_dv)
}

/// `a + scale * b`.
fn axpy(a: [f32; 3], scale: f32, b: [f32; 3]) -> [f32; 3] {
    [
        a[0] + scale * b[0],
        a[1] + scale * b[1],
        a[2] + scale * b[2],
    ]
}

/// `None` exactly when the result would not be a finite unit vector — the same
/// predicate `camera::unit` uses, and for the same reason.
fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let len_sq = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if !len_sq.is_finite() || len_sq <= 0.0 {
        return None;
    }
    let len = len_sq.sqrt();
    let out = [v[0] / len, v[1] / len, v[2] / len];
    if out.iter().all(|c| c.is_finite()) {
        Some(out)
    } else {
        None
    }
}

fn merge(min: &mut [f32; 3], max: &mut [f32; 3], other_min: [f32; 3], other_max: [f32; 3]) {
    for axis in 0..3 {
        if let Some(slot) = min.get_mut(axis) {
            *slot = slot.min(other_min.get(axis).copied().unwrap_or(f32::INFINITY));
        }
        if let Some(slot) = max.get_mut(axis) {
            *slot = slot.max(other_max.get(axis).copied().unwrap_or(f32::NEG_INFINITY));
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod gpu;
