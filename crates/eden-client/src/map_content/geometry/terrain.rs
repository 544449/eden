//! One map's heightfield as owned data ([`MapTerrain`]): the client's bordered
//! grid, the lightmap's inputs and the visibility floors.

use super::{
    COLUMN_STEP, ChunkTag, HEIGHT_STEP, MapChunks, ROW_STEP, TerrainChunk, VisDataChunk, VisGrid,
};

/// One map's terrain heightfield, as owned data.
///
/// Opaque for [`crate::CharacterGeometry`]'s reason: the values come back
/// through accessors that are `f32`s and counts, which is what lets a crate
/// that may not *name* `eden-assets` carry and forward them.
#[derive(Debug, Clone)]
pub struct MapTerrain {
    pub(super) columns: u32,
    pub(super) rows: u32,
    pub(super) heights: Vec<f32>,
    /// Tag 9's per-cell **intensity** bytes, bordered and row-major, exactly
    /// as [`MapTerrain::heights`] is. See [`MapTerrain::intensity`].
    pub(super) intensity: Vec<u8>,
    /// Tag 7's per-cell **shadow bits**, chunk-major. See
    /// [`MapTerrain::shadow`].
    pub(super) shadow: Vec<u8>,
    /// Tag 7's per-block compressed fine mask (`data[len]`), chunk-major. See
    /// [`MapTerrain::shadow_masks`].
    pub(super) shadow_masks: Vec<Vec<u8>>,
    /// Chunks across and down: `ceil(dim / 32)` each.
    pub(super) chunks: [u32; 2],
    pub(super) origin: [f32; 3],
    pub(super) min_height: f32,
    pub(super) max_height: f32,
    /// `MapParameters::flags & 0x20` — the map's **mod2x lighting latch**. See
    /// [`MapTerrain::mod2x`].
    pub(super) mod2x: bool,
    /// The map's level byte; `None` without a `MapParameters` chunk.
    pub(super) level: Option<u8>,
    /// `VisData` (chunk 20) floors, one entry per chunk. See
    /// [`MapTerrain::vis_floors`].
    pub(super) vis_floors: Vec<[f32; VIS_CELL_SAMPLES]>,
    /// See [`MapTerrain::max_agent_height`].
    pub(super) max_agent_height: f32,
}

impl MapTerrain {
    /// Vertex columns in the client's bordered grid: `dim_x + 1`.
    #[must_use]
    pub const fn columns(&self) -> u32 {
        self.columns
    }

    /// Vertex rows in the client's bordered grid: `dim_y + 1`.
    #[must_use]
    pub const fn rows(&self) -> u32 {
        self.rows
    }

    /// The bordered grid's heights, row-major, `columns * rows` of them.
    ///
    /// De-tiled: the on-disk order is 32x32 block-tiled, and a row-major read
    /// returns a scrambled surface with exactly the right byte count. These are
    /// already through `TerrainChunk::height`, which resolves the tiling.
    #[must_use]
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    /// World position of grid vertex `(0, 0)` — the map rect's **top-left**,
    /// or the world origin under `Placement::WorldOrigin`.
    #[must_use]
    pub const fn origin(&self) -> [f32; 3] {
        self.origin
    }

    /// The map's **mod2x lighting latch**, `MapParameters::flags & 0x20`.
    ///
    /// `true` means the client doubles this map's terrain lighting: its composite
    /// is `saturate(2 * albedo * (...))` rather than `saturate(albedo *
    /// saturate(...))`. A viewer that ignores this draws every such map **half as
    /// bright as the client does**.
    ///
    /// # Where the flag comes from
    ///
    /// **The `0x20` rule:** `0x20` is set iff the map format is `>= 3`. Eden's
    /// [`eden_assets::map::MapParameters::flags`] normalisation is
    /// `if (byte[0x13] >= 3) flags |= 0x20` — the same rule, and already applied
    /// here, so this reads the normalised flag rather than the authored dword.
    /// Three retail maps set `0x20` with a lower level byte and the client leaves
    /// them alone, so the flag and the level are **not interchangeable** and this
    /// is deliberately the flag.
    #[must_use]
    pub const fn mod2x(&self) -> bool {
        self.mod2x
    }

    /// Whether the client doubles the light of this map's **models** (props,
    /// plants, agents and effects): its **level byte is 3 or more**.
    ///
    /// Not [`MapTerrain::mod2x`], which is the ground's: a few maps set that
    /// bit under a low level, and there the ground is doubled and the models
    /// are not.
    #[must_use]
    pub const fn doubles_models(&self) -> bool {
        matches!(self.level, Some(DOUBLED_MODELS_LEVEL..))
    }

    /// Whether a material drawn by its own `DX9S` program takes half the light
    /// on this map: its **level byte is below 3**
    /// (`eden_assets::map::MapParameters::level`).
    ///
    /// The level and not [`MapTerrain::mod2x`]'s bit: a few maps set the bit
    /// under a low level, and the client sets the models' doubling from the
    /// level. `false` without a `MapParameters` chunk, as the latch.
    #[must_use]
    pub const fn halves_shader_light(&self) -> bool {
        self.level.is_some() && !self.doubles_models()
    }

    /// [`COLUMN_STEP`], forwarded so a caller assembles a placement from one
    /// value rather than from a constant it has to know to import.
    #[must_use]
    pub const fn column_step(&self) -> [f32; 3] {
        COLUMN_STEP
    }

    /// Tag 9's per-cell **intensity** bytes, bordered and row-major,
    /// `columns * rows` of them — the same indexing [`MapTerrain::heights`]
    /// uses, so corner `(x, y)` of both is the same grid position.
    ///
    /// ⚠ **This is tag 9, one BYTE per cell, and it is NOT the shadow map.**
    /// Tag 7's [`MapTerrain::shadow`] is one BIT per cell and is a different
    /// record in the same file. `eden_assets::map::terrain` carries the full
    /// warning.
    ///
    /// `255` where the read fails, because `0` means **fully shadowed** — a
    /// silent failure that blacked the map out would look like a lighting bug
    /// rather than a decode one.
    #[must_use]
    pub fn intensity(&self) -> &[u8] {
        &self.intensity
    }

    /// Tag 7's per-cell **shadow bits**, `128` bytes per chunk in chunk
    /// row-major order, most significant bit first.
    ///
    /// Chunk-major rather than de-tiled, because that is the shape
    /// `eden_render::terrain::lightmap::bake_chunk` consumes — it walks one
    /// chunk's 32x32 bits with a rotating mask, exactly as the client does.
    ///
    /// All zero for a map with no tag-7 record, which is *"no cell is
    /// shadowed"* and is an ordinary map rather than a failure.
    #[must_use]
    pub fn shadow(&self) -> &[u8] {
        &self.shadow
    }

    /// Tag 7's per-block `data[len]`, one entry per chunk in chunk row-major
    /// order: the compressed 272x272 one-bit mask
    /// (`eden_render::terrain::lightmap::decode_shadow_mask`). Empty for a
    /// chunk with no block.
    #[must_use]
    pub fn shadow_masks(&self) -> &[Vec<u8>] {
        &self.shadow_masks
    }

    /// Chunks across and down: `ceil(dim / 32)` each.
    #[must_use]
    pub const fn chunks(&self) -> [u32; 2] {
        self.chunks
    }

    /// [`ROW_STEP`].
    #[must_use]
    pub const fn row_step(&self) -> [f32; 3] {
        ROW_STEP
    }

    /// [`HEIGHT_STEP`].
    #[must_use]
    pub const fn height_step(&self) -> [f32; 3] {
        HEIGHT_STEP
    }

    /// The lowest and highest **stored** heights, `(min, max)`.
    ///
    /// Stored, so under `up = -Z` the *first* is the higher point. Reported
    /// rather than converted for the reason this whole module gives: no crate
    /// re-bases the data.
    ///
    /// `(0.0, 0.0)` for a grid whose every height was non-finite, which no
    /// retail map is.
    #[must_use]
    pub const fn height_range(&self) -> (f32, f32) {
        (self.min_height, self.max_height)
    }

    /// The `VisData` chunk's floors, one `[f32; 256]` per chunk in chunk
    /// row-major order: sample `i` lowers sub-cell `i` of the visibility pass's
    /// 16 x 16 min/max pyramid. `NaN` where the sample is `0` ("no value").
    /// Empty when the map has no `VisData`.
    #[must_use]
    pub fn vis_floors(&self) -> &[[f32; VIS_CELL_SAMPLES]] {
        &self.vis_floors
    }

    /// The max agent height: the `VisData` header float, else the default 240. The
    /// visibility pass raises every cell's top by it.
    #[must_use]
    pub const fn max_agent_height(&self) -> f32 {
        self.max_agent_height
    }
}

/// Samples per `VisData` cell (16 x 16).
pub const VIS_CELL_SAMPLES: usize = eden_assets::map::visibility::CELL_SAMPLES;

/// The max agent height used without `VisData`.
pub const DEFAULT_MAX_AGENT_HEIGHT: f32 = 240.0;

/// Decodes the map's `VisData` chunk into per-chunk floors, and its header's
/// max agent height. `(empty, DEFAULT_MAX_AGENT_HEIGHT)` without one or when
/// it does not parse (the client then draws with its default too).
pub(super) fn vis_floors(
    container: &MapChunks<'_>,
    terrain: &TerrainChunk<'_>,
) -> (Vec<[f32; VIS_CELL_SAMPLES]>, f32) {
    let none = (Vec::new(), DEFAULT_MAX_AGENT_HEIGHT);
    let Some(raw) = container
        .by_tag(ChunkTag::VisData)
        .filter(|chunk| !chunk.id.is_path_table())
        .last()
    else {
        return none;
    };
    let Ok(grid) = VisGrid::from_terrain(terrain) else {
        return none;
    };
    let chunk = match VisDataChunk::parse(raw.bytes, grid) {
        Ok(chunk) => chunk,
        Err(error) => {
            tracing::warn!(%error, "VisData chunk would not decode");
            return none;
        }
    };
    let mut floors = Vec::with_capacity(grid.cell_count());
    for y in 0..grid.height() {
        for x in 0..grid.width() {
            let mut floor = [f32::NAN; VIS_CELL_SAMPLES];
            if let Ok(Some(cell)) = chunk.cell(x, y) {
                for (index, slot) in floor.iter_mut().enumerate() {
                    if let Some(height) = cell.height(index) {
                        *slot = height;
                    }
                }
            }
            floors.push(floor);
        }
    }
    (floors, chunk.height_bias)
}

/// Materialises the client's bordered grid for `terrain`.
///
/// Split out of [`load_map`] so that function stays under the workspace's
/// line limit, and because this is the one loop in the module: everything
/// above it is chunk selection and reporting.
///
/// `min_height`/`max_height` are taken in the same pass, and non-finite values
/// are excluded from them but **kept in the grid** — the renderer counts and
/// substitutes those, and a range computed over them would be `NaN` and would
/// take the camera with it.
pub(super) fn bordered_grid(
    terrain: &TerrainChunk<'_>,
    origin: [f32; 3],
    mod2x: bool,
) -> MapTerrain {
    let columns = terrain.dim_x.get().saturating_add(1);
    let rows = terrain.dim_y.get().saturating_add(1);
    let mut heights = Vec::with_capacity(
        (columns as usize)
            .saturating_mul(rows as usize)
            .min(MAX_BORDERED_VERTICES),
    );
    let mut min_height = f32::INFINITY;
    let mut max_height = f32::NEG_INFINITY;
    for row in 0..rows {
        for column in 0..columns {
            // `None` is unreachable: `height_bordered` clamps both indices into
            // the grid and the arrays were length-checked against the
            // dimensions by `TerrainChunk::parse`. `0.0` rather than a panic
            // because a parser-internal invariant is not worth a fault on a
            // path whose whole contract is that it degrades to a picture.
            let height = terrain.height_bordered(column, row).unwrap_or(0.0);
            if height.is_finite() {
                min_height = min_height.min(height);
                max_height = max_height.max(height);
            }
            heights.push(height);
        }
    }
    if !min_height.is_finite() || !max_height.is_finite() {
        min_height = 0.0;
        max_height = 0.0;
    }
    // The lightmap's two inputs, read on the same bordered indices the heights
    // are. **Two different records with two different shapes**, and the nouns
    // are the trap `terrain.rs` carries a warning about: tag 9's `intensity`
    // is one BYTE per cell, tag 7's `shadow` is one BIT per cell.
    let mut intensity = Vec::with_capacity(heights.len());
    for row in 0..rows {
        for column in 0..columns {
            // `None` is unreachable for the same reason `height_bordered`'s
            // is, and degrades the same way. 255 rather than 0: an intensity
            // of 0 is FULLY SHADOWED, so a silent failure would black the map
            // out, where 255 leaves it lit and unchanged.
            intensity.push(terrain.intensity_bordered(column, row).unwrap_or(u8::MAX));
        }
    }

    let chunks = [
        terrain.dim_x.get().div_ceil(CHUNK_CELLS),
        terrain.dim_y.get().div_ceil(CHUNK_CELLS),
    ];
    let chunk_count = (chunks[0] as usize).saturating_mul(chunks[1] as usize);
    let mut shadow = Vec::with_capacity(chunk_count.saturating_mul(SHADOW_BYTES));
    let shadow_masks = (0..chunk_count)
        .map(|index| {
            terrain
                .blocks
                .get(index)
                .map_or_else(Vec::new, |block| block.data.to_vec())
        })
        .collect();
    for index in 0..chunk_count {
        match terrain.blocks.get(index) {
            // Exactly 128 bytes per block; `TerrainChunk::parse` length-checks
            // them, so the slice is whole or the block is absent.
            Some(block) if block.shadow.len() == SHADOW_BYTES => {
                shadow.extend_from_slice(block.shadow);
            }
            // A map with no tag-7 record at all is ordinary -- ZERO means "no
            // cell is shadowed", which is the unshadowed picture rather than a
            // black one.
            _ => shadow.extend(std::iter::repeat_n(0_u8, SHADOW_BYTES)),
        }
    }

    MapTerrain {
        columns,
        rows,
        heights,
        intensity,
        shadow,
        shadow_masks,
        chunks,
        origin,
        min_height,
        max_height,
        mod2x,
        level: None,
        vis_floors: Vec::new(),
        max_agent_height: DEFAULT_MAX_AGENT_HEIGHT,
    }
}

/// Cells along one side of a terrain chunk. The same 32 as
/// `eden_render::terrain::lightmap::CHUNK_CELLS`, restated because this crate
/// does not depend on that one.
const CHUNK_CELLS: u32 = 32;

/// The map level from which the client doubles its models' lighting.
const DOUBLED_MODELS_LEVEL: u8 = 3;

/// Bytes of shadow bits per chunk: `32 * 32 / 8`.
const SHADOW_BYTES: usize = 128;

/// The largest bordered grid the format admits, as a vertex count.
///
/// `MAX_GRID_CELLS` is 2^20 and a single dimension is capped at 32,768
/// (`GridDim::MAX`), so the worst case is the most elongated legal grid:
/// `32,769 x 33`. Used only to cap the `with_capacity` hint — the loop pushes
/// what it pushes — so a future format change makes this a reallocation rather
/// than a truncation.
const MAX_BORDERED_VERTICES: usize = 32_769 * 33;
