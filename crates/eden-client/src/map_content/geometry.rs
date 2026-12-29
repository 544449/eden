//! One map's drawable geometry: the terrain heightfield, as owned data a
//! surface can turn into a mesh.
//!
//! [`crate::scene::geometry`] is the pregame equivalent and this module is
//! built to its shape: **total, one outcome per subject, and no failure that is
//! not a reported outcome.** A map that will not fetch, a container that will
//! not walk, a chunk that will not decode — each is one [`MapOutcome`] with a
//! reason in it and a [`MapGeometry`] that draws nothing. Nothing here can
//! fault the process and nothing here draws a placeholder.
//!
//! # What this is, and what it is deliberately not
//!
//! It is the **terrain**, and only the terrain. A map container also carries
//! props, zones, water, shore, sky, visibility and a path graph, all of which
//! `eden-assets` already decodes; none of them is loaded here.
//!
//! # The seam, and why the renderer is handed `f32`s
//!
//! `eden-render` may name `eden-assets` only for the declared seam set
//! (the crate boundaries), and `TerrainChunk` is a parser output type — it
//! borrows the archive buffer and it grows a field whenever the format is
//! understood better. So this module does what [`crate::geometry`] does for a
//! model: it decodes on this side of the boundary and hands over **owned
//! plain data** — a `Vec<f32>` of heights, two counts, and four `[f32; 3]`
//! vectors. `eden_render::terrain::HeightGrid` and `GridPlacement` take
//! exactly those, so the composition root joins the two without either crate
//! naming the other's types.
//!
//! # The grid this materialises is the GAME'S, one row and column larger
//! than the file
//!
//! `map::terrain`'s decoder deliberately allocates no grid: the file stores
//! `dim_x * dim_y` heights and the drawn grid is
//! `(dim_x + 1) x (dim_y + 1)` vertices, the extra row and column filled by
//! replicating the last real ones. A 32x32 block of quads needs 33x33
//! vertices; a reader that leaves the ring zero gets a wall dropping to `z = 0`
//! around every map.
//!
//! This module materialises that bordered grid through
//! `TerrainChunk::height_bordered`, which is the read rule rather than a
//! second copy of the replication. **The allocation is bounded by the format,
//! not by the file's declared length:** `MAX_GRID_CELLS` is 2^20 and a
//! dimension is capped at 32,768, so the worst bordered grid is under 1.09 M
//! `f32` — about 4.4 MB — whatever a hostile header claims.
//!
//! # The placement is read, not assumed
//!
//! The Terrain chunk carries **no origin, no bounds and no scale**
//! (a Terrain parser that invents an origin is wrong). The rect comes from the **Map Parameters**
//! chunk, `baseId 12`, in the same container. When it is there, [`MapTerrain::origin`] is the
//! rect's top-left; when it is not, the grid is placed at the world origin and
//! [`MapOutcome::placement`] says so — a translated map is still a map, and a
//! refusal here would trade a legible picture for nothing.
//!
//! The three step vectors: `column_step = (96, 0, 0)`, `row_step = (0, -96, 0)`
//! — **rows grow toward `-y`** — and `height_step = (0, 0, 1)`, the stored
//! height used directly. ⚠ Do not negate it: negating suits a Y-up viewer, a
//! renderer convention rather than the file's. In Eden's world frame up is
//! `-Z`, so a *larger* stored height is *lower*.

use std::path::Path;

use eden_assets::map::terrain::CELL_SIZE;
use eden_assets::map::{
    ChunkTag, MapChunks, MapParameters, PropInstance, TerrainChunk, VisDataChunk, VisGrid,
};
use eden_assets::model::MeshDesc;
use eden_store::AssetSource;

use crate::agent_model::part_bound::{RestBound, Sphere};
use crate::geometry::{GeometryError, GeometryPart, fetch};
use crate::scene::geometry::SceneTexture;

mod bake;
mod draw_state;
mod loader;
mod map_props;
pub mod model_view;
mod part_glow;
mod props_bake;
mod props_load;
mod terrain;
pub(crate) use bake::prop_rotation;
pub(super) use bake::read_vec3;
use bake::{add_instance, add_template, bake_instance};
pub use draw_state::{PartAlphaTest, PartDrawState};
pub(crate) use draw_state::{
    alpha_test_of, draw_state_of, prop_draw_state_of, see_through_textures,
};
pub use loader::MapLoader;
pub use map_props::*;
pub use part_glow::PartGlow;
pub(crate) use props_bake::decode_models;
#[cfg(test)]
use props_bake::*;
pub use props_bake::{PropPolicy, PropsOutcome, load_props, load_props_with};
#[cfg(test)]
use props_load::props_and_table;
pub(crate) use props_load::props_path_table;
pub(crate) use props_load::props_table_and_tags;
use props_load::{add_lit_instance, props_table_and_lightmaps, unbaked_props};
pub use terrain::{DEFAULT_MAX_AGENT_HEIGHT, MapTerrain, VIS_CELL_SAMPLES};
use terrain::{bordered_grid, vis_floors};

/// The world displacement per grid column: one cell east.
///
/// `CELL_SIZE` is `TerrainDrape.cpp`'s `kTile = 96.0f`.
pub const COLUMN_STEP: [f32; 3] = [CELL_SIZE, 0.0, 0.0];

/// The world displacement per grid row: one cell **south**.
///
/// The minus is the whole content of this constant:
/// `world.y = bounds.max.y - gy * 96.0`, corroborated by
/// `GWToolboxpp`'s `TerrainDrape.cpp` — `gyf = (max_y - y) / kTile; // grid
/// rows grow toward -y`. A `+96` here mirrors every map north-to-south, which
/// is the failure that is *not* obvious in a picture.
pub const ROW_STEP: [f32; 3] = [0.0, -CELL_SIZE, 0.0];

/// The world displacement per unit of stored height: `+z`, unscaled.
///
/// The stored `f32` is a world-space height, used
/// directly, with no scale or bias.
pub const HEIGHT_STEP: [f32; 3] = [0.0, 0.0, 1.0];

/// Where a map's grid was placed, and on what evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// The Map Parameters chunk's world rect: origin at `(min_x, max_y)`, the
    /// rect's top-left.
    MapRect,
    /// No usable Map Parameters chunk, so the grid sits at the world origin.
    ///
    /// **A translation, not a distortion** — every relative distance, slope and
    /// normal is unaffected, and a single-map view cannot tell the difference.
    /// It matters the moment a second thing is placed beside it.
    WorldOrigin,
}

impl Placement {
    /// A short word for a log line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MapRect => "map-rect",
            Self::WorldOrigin => "world-origin",
        }
    }
}

/// What happened to one map file id.
///
/// The report a reader gets: *did it draw, how big is it, and if not, why
/// not.* Every field is a scalar, so the composition root can log it without
/// naming anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapOutcome {
    /// The archive file id asked for.
    pub file_id: u32,
    /// The container's type byte, or `None` if the container did not walk.
    ///
    /// `3` is a map; the reader carries it uninterpreted, so this is reported
    /// rather than enforced — a container that walks and carries a different
    /// type is a fact worth seeing in a log line, and refusing it here would
    /// be this module inventing a rule the parser deliberately does not have.
    pub container_type: Option<u8>,
    /// Chunk records the container held, duplicates included.
    pub chunks: usize,
    /// Grid cells across, `0` when no terrain decoded.
    pub cells_x: u32,
    /// Grid cells down, `0` when no terrain decoded.
    pub cells_y: u32,
    /// Tile types the map authored, `0` when no terrain decoded.
    pub tile_types: usize,
    /// How the grid was placed. Meaningless when `skipped` is `Some`.
    pub placement: Placement,
    /// Why nothing was loaded, or `None` when the terrain decoded.
    ///
    /// A short reason for a summary line; the detail — the store's error, the
    /// parser's error — is in the log at `WARN` beside the same file id.
    pub skipped: Option<&'static str>,
}

/// One map's drawable geometry, and the report of how it got there.
#[derive(Debug, Clone)]
pub struct MapGeometry {
    terrain: Option<MapTerrain>,
    outcome: MapOutcome,
}

impl MapGeometry {
    /// The terrain, or `None` when nothing decoded — see [`Self::outcome`] for
    /// why.
    #[must_use]
    pub const fn terrain(&self) -> Option<&MapTerrain> {
        self.terrain.as_ref()
    }

    /// What happened, drawn or not.
    #[must_use]
    pub const fn outcome(&self) -> MapOutcome {
        self.outcome
    }

    /// Whether nothing decoded. A valid state, not an error.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.terrain.is_none()
    }

    /// The empty value carrying `reason`.
    fn skipped(
        file_id: u32,
        container_type: Option<u8>,
        chunks: usize,
        reason: &'static str,
    ) -> Self {
        Self {
            terrain: None,
            outcome: MapOutcome {
                file_id,
                container_type,
                chunks,
                cells_x: 0,
                cells_y: 0,
                tile_types: 0,
                placement: Placement::WorldOrigin,
                skipped: Some(reason),
            },
        }
    }
}

/// Fetches one map file id and decodes its terrain.
///
/// **Total.** Every failure is a [`MapGeometry`] with a reason in
/// [`MapOutcome::skipped`]; nothing returns an error and nothing panics.
/// The four reasons, and each is a different thing to go and look at:
///
/// | reason | what it means |
/// |---|---|
/// | `fetch failed` | the store has no such id, or would not read it |
/// | `not a map container` | the bytes are not an `ffna` chunk container |
/// | `no terrain chunk` | it is a container, and carries no `Terrain` record |
/// | `terrain would not decode` | the record is there and its payload is not a terrain payload |
///
/// The last two are deliberately separate. Collapsing them into *"no
/// terrain"* would be a statement true of the chunk and false of the file,
/// which sends the reader to the fetch.
pub fn load_map(source: &dyn AssetSource, file_id: u32) -> MapGeometry {
    let bytes = match fetch(source, file_id) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(file_id, %error, "map fetch failed");
            return MapGeometry::skipped(file_id, None, 0, "fetch failed");
        }
    };

    let container = match MapChunks::parse(&bytes) {
        Ok(container) => container,
        Err(error) => {
            tracing::warn!(file_id, %error, "map container would not walk");
            return MapGeometry::skipped(file_id, None, 0, "not a map container");
        }
    };
    let container_type = Some(container.container_type);
    let chunks = container.len();

    // The LAST record that decodes, and path-table siblings skipped by
    // predicate rather than by position. `ChunkId::is_path_table` records the
    // trap: the variant-1 chunk is last in most maps, so "the last chunk with
    // this tag" gets a filename list and never sees the data. Selecting on the
    // VARIANT is what that documentation asks for.
    //
    // `find_last` is not used because it requires naming a variant **and a
    // stage**, and this module has no business binding a stage.
    let Some(terrain) = container
        .by_tag(ChunkTag::Terrain)
        .filter(|chunk| !chunk.id.is_path_table())
        .last()
    else {
        tracing::warn!(file_id, chunks, "map carries no terrain chunk");
        return MapGeometry::skipped(file_id, container_type, chunks, "no terrain chunk");
    };

    let terrain = match TerrainChunk::parse(terrain.bytes) {
        Ok(terrain) => terrain,
        Err(error) => {
            tracing::warn!(file_id, %error, "terrain chunk would not decode");
            return MapGeometry::skipped(
                file_id,
                container_type,
                chunks,
                "terrain would not decode",
            );
        }
    };

    // The rect is a different chunk and its absence is not a terrain failure.
    // Same variant rule, same reason.
    let rect = container
        .by_tag(ChunkTag::MapParameters)
        .filter(|chunk| !chunk.id.is_path_table())
        .filter_map(|chunk| MapParameters::parse(chunk.bytes).ok())
        .last();
    // The mod2x latch comes off the SAME chunk as the origin, in the same match,
    // because both are `MapParameters` and a second walk could disagree with the
    // first about which duplicate record won.
    let (origin, placement, mod2x, level) = match rect {
        // The grid origin is world `(bounds.min.x,
        // bounds.max.y)` -- the rect's TOP-LEFT, because rows grow toward -y.
        // The z term is 0 because a stored height IS the world z; adding an
        // origin height here would bias every vertex by a number the file does
        // not have.
        Some(params) => (
            [params.rect.min_x, params.rect.max_y, 0.0],
            Placement::MapRect,
            params.flags & MOD2X_LIGHTING_FLAG != 0,
            Some(params.level()),
        ),
        // No `MapParameters` chunk: no latch either, and `false` is the value
        // that changes nothing. A map whose rect would not decode is already
        // drawn at the world origin; guessing that it doubles as well would put
        // two guesses in one picture.
        None => ([0.0, 0.0, 0.0], Placement::WorldOrigin, false, None),
    };

    let mut bordered = bordered_grid(&terrain, origin, mod2x);
    bordered.level = level;
    (bordered.vis_floors, bordered.max_agent_height) = vis_floors(&container, &terrain);

    tracing::info!(
        file_id,
        chunks,
        cells_x = terrain.dim_x.get(),
        cells_y = terrain.dim_y.get(),
        tile_types = terrain.tile_type_count(),
        blocks = terrain.blocks.len(),
        placement = placement.as_str(),
        min_height = bordered.min_height,
        max_height = bordered.max_height,
        "map terrain decoded"
    );

    MapGeometry {
        outcome: MapOutcome {
            file_id,
            container_type,
            chunks,
            cells_x: terrain.dim_x.get(),
            cells_y: terrain.dim_y.get(),
            tile_types: terrain.tile_type_count(),
            placement,
            skipped: None,
        },
        terrain: Some(bordered),
    }
}

/// `MapParameters::flags`' **mod2x lighting** bit.
///
/// Named rather than written `0x20` at the test site, because the same word
/// carries a level byte and four other bits whose meanings are unknown —
/// `{0x01, 0x08, 0x10, 0x20}` in combination
/// (`eden_assets::map::MapParameters::flags`). A bare `0x20` two lines from a
/// rect is the shape that becomes the wrong bit in a year.
const MOD2X_LIGHTING_FLAG: u32 = 0x20;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod retail;
