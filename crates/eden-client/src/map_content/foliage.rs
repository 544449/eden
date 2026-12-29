//! The world side of the foliage scatter: the gates `eden_foliage` asks
//! of terrain and zone geometry, and the driver that walks the chunk grid.
//!
//! # What this is, and why it is here rather than in `eden-compat`
//!
//! `eden_foliage::place_props` places props bit for bit as the client does. It
//! owns everything that touches the RNG, and it deliberately owns **nothing**
//! that needs a heightfield or a spatial index — those arrive through the
//! [`ScatterEnv`] trait, whose methods belong to the caller. **This module is
//! that caller.**
//!
//! `eden-client` is the right layer: it may name `eden-assets` (for the
//! terrain and zone parsers) and `eden-compat` (for the scatter), and it has no
//! `eden-render` edge, so nothing here is a rendering decision.
//!
//! # The multi-zone cell, and the seam that now expresses it
//!
//! One cell's `entries` slice legitimately holds **several zones** — that is
//! what `ScatterEntry::chunk_class` being per-entry means — and the five-slot
//! `taken[]` array is shared across all of them, in order, by the prop placement.
//!
//! `ScatterEnv::zone_contains_circle` takes the zone's identity. Most retail zones have seed
//! 0, which becomes `0x075BD924`, and same-seed zones in one `(mip, chunk)` draw **identical
//! streams and identical candidate points**; what separates their output is the shared
//! `taken[]` *and* the containment test checking **different polygons**.
//!
//! `eden_foliage::ZoneId` is that identity, and [`cell_props`] is therefore one
//! `place_props` call over **all** the cell's entries, with `taken[]` shared
//! exactly as the client shares it. [`MapScatterEnv`] holds every zone's
//! polygon and indexes them by that id.
//!
//! # The layers, and the two traps in reading them
//!
//! `mip`, `radius`, `density`, `scale_variance`, `distribution` and the
//! per-model CDF and flags live in the `Zones` chunk's **sub-record tag 1**,
//! which `eden_assets::map::zones` decodes into `ZoneDef`/`ZoneLayer`.
//! [`MapZones`] resolves them against the zone list and owns the per-layer
//! arrays `ScatterLayer` borrows.
//!
//! Two things there are easy to get wrong and are handled at the site:
//!
//! * **`mip` is not on disk.** It follows from the radius — `<9.6 → 0,
//!   <19.2 → 1, <38.4 → 2, <76.8 → 3, else 4` — so anything reading a `mip` field
//!   off disk is reading a different field. [`MapZones`] calls `ZoneLayer::mip`,
//!   which is that derivation.
//! * **`Zone::zone_def` is a key, not an index.** A zone is matched to the
//!   `ZoneDef` whose `id` equals it, never to `defs[zone_def]`. A remap of the
//!   key is not decoded, so a map relying on it resolves to the wrong def or
//!   to none.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use eden_assets::map::terrain::{CELL_SIZE, TerrainChunk, TileFlags};
use eden_assets::map::{
    ChunkTag, MapChunks, MapParameters, WorldRect, ZoneLayer, ZonesChunk, parse_zone_model_names,
};
use eden_compat::intersect::{GroundSample, HeightGrid, query_altitude};
use eden_foliage::{
    Distribution, FoliageTables, LayerId, ScatterEntry, ScatterEnv, ScatterLayer, ScatteredProp,
    ZoneId, place_props,
};
use eden_store::AssetSource;

use crate::geometry::fetch;

/// The radius the ground query is made at: the smallest there is.
///
/// A query's radius is never below 1.0, so `1.0` is what a point sample becomes.
/// [`ScatterEnv::ground_altitude`] takes no radius, which is the seam deciding
/// that a foliage candidate is a point rather than a disc.
pub const GROUND_QUERY_RADIUS: f32 = 1.0;

/// The coarsest mip scattered, and the one placed first.
///
/// The whole-map population walks `4` down to the minimum mip so that big props
/// reserve space against smaller ones; [`ScatterEnv::intersects_coarser_mip`]'s docs
/// say the same thing from the other side.
pub const MAX_MIP: u32 = 4;

/// The radius above which there is no terrain shadow query: `76.8`, i.e. `0.8`
/// of a mip-0 chunk.
///
/// See [`FoliageTerrain::place_flags`] for why the branch is reproduced
/// although the shadow map itself is not read.
pub const SHADOW_QUERY_MAX_RADIUS: f32 = 76.8;

/// The placement flags test's reject bit. The caller places iff `result & 2 == 0`.
pub const PLACE_REJECT: u32 = 2;

/// The land type's tile-flag bits.
const LAND_TYPE_MASK: u32 = 0x3C;
/// ... and its answer when none is set.
const LAND_TYPE_DEFAULT: u32 = 4;

/// The squared-cosine threshold that separates "too steep" from placeable:
/// reject a `0x10` model where `n.z² < 2.9929001 · (n.x² + n.y²)`.
pub const SLOPE_STEEP_LIMIT: f32 = 2.992_900_1;

/// The threshold on the other side: reject a `0x08` model where
/// `n.z² > 0.332929 · (n.x² + n.y²)`, i.e. where the ground is too flat.
pub const SLOPE_FLAT_LIMIT: f32 = 0.332_929;

/// Why a foliage terrain could not be built.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FoliageError {
    /// The map rect has no area, so no chunk grid can be laid over it.
    #[error("the map rect is empty or not finite")]
    RectDegenerate,
    /// The terrain grid has no cells.
    #[error("the terrain grid has no cells")]
    GridEmpty,
}

/// One map's terrain, decoded into exactly what the placement gate reads.
///
/// Owned rather than borrowed from the chunk payload: the gate is called once
/// per candidate over a whole map — millions of times — and re-walking a
/// block-structured chunk per call would dominate everything else. The cost is
/// bounded by `terrain.rs`'s own `MAX_GRID_CELLS`.
#[derive(Clone, PartialEq, Debug)]
pub struct FoliageTerrain {
    rect: WorldRect,
    dim_x: u32,
    dim_y: u32,
    /// The bordered vertex grid, `(dim_x + 1) * (dim_y + 1)`, row-major.
    heights: Vec<f32>,
    /// Per-cell tile flag words, `dim_x * dim_y`, row-major.
    tile_flags: Vec<u32>,
    /// The **sea clamp** switch.
    ///
    /// [`query_altitude`] consults it alone: after the fold, an altitude
    /// `> 0.0` with the bit set is replaced by `0.0` and the normal forced to
    /// `(0, 0, -1)`. Up is `-Z`, so a positive altitude is *below* sea level
    /// and the clamp reads ground under water as the surface.
    ///
    /// **Its source is the map's `MapParameters` flags dword, bit 0**, and NOT
    /// whether the map draws water. Most water maps have the bit clear, and their
    /// foliage stands on the seabed. The same word's `0x20` is the mod2x latch
    /// Eden reads from `MapParameters::flags`.
    has_water: bool,
}

impl FoliageTerrain {
    /// Builds the gate's view of a decoded terrain chunk.
    ///
    /// # The grid-to-world mapping, and the sign that matters
    ///
    /// ```text
    /// world.x = rect.min_x + gx * 96.0
    /// world.y = rect.max_y - gy * 96.0 // note the minus: rows grow toward -y
    /// ```
    ///
    /// **The minus is the whole of it.** Dividing `y − min_y` by a positive
    /// cell size mirrors every map north-to-south, which is the failure
    /// a picture does not show.
    ///
    /// # Errors
    ///
    /// [`FoliageError::RectDegenerate`] for a rect with no area or a
    /// non-finite corner, [`FoliageError::GridEmpty`] for a grid with no cells.
    pub fn from_chunks(
        params: &MapParameters,
        terrain: &TerrainChunk<'_>,
        has_water: bool,
    ) -> Result<Self, FoliageError> {
        let rect = params.rect;
        let finite = [rect.min_x, rect.min_y, rect.max_x, rect.max_y]
            .into_iter()
            .all(f32::is_finite);
        if !finite || rect.max_x <= rect.min_x || rect.max_y <= rect.min_y {
            return Err(FoliageError::RectDegenerate);
        }
        let dim_x = terrain.dim_x.get();
        let dim_y = terrain.dim_y.get();
        if dim_x == 0 || dim_y == 0 {
            return Err(FoliageError::GridEmpty);
        }

        let columns = dim_x.saturating_add(1);
        let rows = dim_y.saturating_add(1);
        let mut heights = Vec::with_capacity((columns as usize).saturating_mul(rows as usize));
        for row in 0..rows {
            for column in 0..columns {
                // `height_bordered` clamps both indices: the border ring
                // repeats the edge.
                heights.push(terrain.height_bordered(column, row).unwrap_or(0.0));
            }
        }

        let mut tile_flags = Vec::with_capacity((dim_x as usize).saturating_mul(dim_y as usize));
        for row in 0..dim_y {
            for column in 0..dim_x {
                tile_flags.push(
                    terrain
                        .tile_flags_at(column, row)
                        .map_or(0, TileFlags::bits),
                );
            }
        }

        Ok(Self {
            rect,
            dim_x,
            dim_y,
            heights,
            tile_flags,
            has_water,
        })
    }

    /// The map rect the gate's first step tests against.
    #[must_use]
    pub const fn rect(&self) -> WorldRect {
        self.rect
    }

    /// The grid's cell dimensions, `(x, y)`.
    #[must_use]
    pub const fn dims(&self) -> (u32, u32) {
        (self.dim_x, self.dim_y)
    }

    /// The heightfield, in the terms [`query_altitude`] takes.
    ///
    /// Rebuilt per call rather than stored: `HeightGrid` borrows the slice and
    /// is `Copy`, so this is four field reads and no allocation.
    fn grid(&self) -> Option<HeightGrid<'_>> {
        HeightGrid::new(
            &self.heights,
            self.dim_x.saturating_add(1),
            self.dim_y.saturating_add(1),
            [
                self.rect.min_x,
                self.rect.min_y,
                self.rect.max_x,
                self.rect.max_y,
            ],
            self.has_water,
        )
    }

    /// The ground solve at a point: altitude, and optionally the
    /// accumulated surface normal.
    ///
    /// # This delegates
    ///
    /// `eden_compat::intersect::query_altitude` is the full-resolution terrain
    /// altitude query, with its tile-rect walk, its chunk-major fold order, its
    /// `min`-from-`+INFINITY` accumulation and its sea clamp.
    ///
    /// **Not an interpolation of the containing triangle**: the two can differ
    /// by more than a whole 96-unit cell. The normal differs too: the
    /// normals of every triangle the query touches are **summed** and
    /// normalised once, so a point on a ridge gets the average of the faces.
    fn ground(&self, point: [f32; 2], want_normal: bool) -> Option<GroundSample> {
        query_altitude(&self.grid()?, point, GROUND_QUERY_RADIUS, want_normal)
    }

    /// A bordered-grid vertex height.
    fn vertex(&self, column: u32, row: u32) -> Option<f32> {
        let columns = self.dim_x.saturating_add(1);
        let rows = self.dim_y.saturating_add(1);
        if column >= columns || row >= rows {
            return None;
        }
        let index = (row as usize)
            .checked_mul(columns as usize)?
            .checked_add(column as usize)?;
        self.heights.get(index).copied().filter(|h| h.is_finite())
    }

    /// A cell's tile flag word.
    fn tile(&self, column: u32, row: u32) -> Option<u32> {
        if column >= self.dim_x || row >= self.dim_y {
            return None;
        }
        let index = (row as usize)
            .checked_mul(self.dim_x as usize)?
            .checked_add(column as usize)?;
        self.tile_flags.get(index).copied()
    }

    /// Ground height at a world point — the full-resolution terrain altitude query.
    ///
    /// `None` off the map or for a non-finite point, which is the answer
    /// [`ScatterEnv::ground_altitude`]'s `Option` exists for. See
    /// the private `ground` helper below for why this delegates rather than
    /// interpolates.
    #[must_use]
    pub fn altitude(&self, point: [f32; 2]) -> Option<f32> {
        Some(self.ground(point, false)?.altitude)
    }

    /// The surface normal at a world point, for the slope arms.
    ///
    /// ⚠ Assumed to be the game's terrain normal. What is returned here is the
    /// normal [`query_altitude`] accumulates over the same solve the altitude comes
    /// from, which at least cannot disagree with the height about which triangles
    /// the point touched.
    #[must_use]
    pub fn geometry_normal(&self, point: [f32; 2]) -> Option<[f32; 3]> {
        self.ground(point, true)?.normal
    }

    /// The land type on the ground plane: the cell's tile flags `& 0x3C`, `4`
    /// when none of those bits is set. Assumed: the land type is read from
    /// this module's per-cell tile word. `None` off the map.
    #[must_use]
    pub fn land_type(&self, point: [f32; 2]) -> Option<u32> {
        let [px, py] = point;
        if !px.is_finite()
            || !py.is_finite()
            || px < self.rect.min_x
            || py < self.rect.min_y
            || self.rect.max_x <= px
            || self.rect.max_y <= py
        {
            return None;
        }
        let cell = |v: f32| -> Option<u32> {
            let floor = (v / CELL_SIZE).floor();
            (0.0..=f32::from(u16::MAX)).contains(&floor).then(|| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "checked non-negative and below u16::MAX just above"
                )]
                let index = floor as u32;
                index
            })
        };
        let flags = self.tile(cell(px - self.rect.min_x)?, cell(self.rect.max_y - py)?)?;
        let land = flags & LAND_TYPE_MASK;
        Some(if land == 0 { LAND_TYPE_DEFAULT } else { land })
    }

    /// The place flags — the terrain gate.
    ///
    /// [`PLACE_REJECT`] means refuse, `1` means place and the point is in
    /// terrain shadow, `0` means place. `place_props` refuses iff
    /// `result & 2 != 0`.
    ///
    /// # The arms
    ///
    /// * **The slope arms are exclusive**: `0x10` *else* `0x8`. A model with both
    ///   bits gets the steep test alone.
    /// * The `radius > 76.8` branch does not affect placement, because `place_props`
    ///   tests only `& 2`, but it decides `0` versus `1`.
    ///
    /// # The shadow bit is always `0`, and that is a stated absence
    ///
    /// The terrain shadow query reads the per-block shadow bitmap —
    /// `terrain.rs`'s `BLOCK_SHADOW_LEN`, 128 bytes per 32×32 block, one bit
    /// per cell — which `TerrainChunk` does not expose. So the
    /// `radius > 76.8` branch is there and the query behind it returns `0`.
    /// **This cannot change any placement.**
    #[must_use]
    pub fn place_flags(&self, point: [f32; 2], radius: f32, plane_z: f32, model_flags: u32) -> u32 {
        let [px, py] = point;
        if !px.is_finite() || !py.is_finite() || !radius.is_finite() {
            return PLACE_REJECT;
        }
        // 1. Inside the map rect. The upper bounds are exclusive.
        if px < self.rect.min_x
            || py < self.rect.min_y
            || self.rect.max_x <= px
            || self.rect.max_y <= py
        {
            return PLACE_REJECT;
        }

        // 2. The footprint, in tile indices. Note the asymmetric `+96` on the
        // east edge and `−96` on the south, and that the y arms are written
        // against `max_y` because rows grow toward `−y` — the sign this file's
        // `from_chunks` docs are about.
        let Some(footprint) = self.footprint(px, py, radius) else {
            // An inverted rect is a reject; an EMPTY one is a place.
            return PLACE_REJECT;
        };
        let (x0, y0, x1, y1) = footprint;
        if x0 >= x1 || y0 >= y1 {
            return 0;
        }

        // 3. Tile flags over the footprint.
        let water_ok = model_flags & 0x200 != 0;
        let needs_place_class = model_flags & 0x400 != 0;
        for row in y0..y1 {
            for column in x0..x1 {
                let Some(tile) = self.tile(column, row) else {
                    continue;
                };
                if !water_ok && tile & TileFlags::WATER != 0 {
                    return PLACE_REJECT;
                }
                if needs_place_class && tile & TileFlags::PLACE_CLASS_2 == 0 {
                    return PLACE_REJECT;
                }
            }
        }

        // 4. Height, skipped entirely for a `flags & 1` model. Three
        // mutually exclusive arms. Up is `−Z`, so "at least 16 units above the
        // plane" is `h <= plane_z − 16`.
        if model_flags & 1 == 0 {
            for row in y0..=y1 {
                for column in x0..=x1 {
                    let Some(h) = self.vertex(column, row) else {
                        continue;
                    };
                    let reject = if model_flags & 0x100 != 0 {
                        h < plane_z + 120.0
                    } else if model_flags & 0xC0 != 0 {
                        h < plane_z
                    } else {
                        h > plane_z - 16.0
                    };
                    if reject {
                        return PLACE_REJECT;
                    }
                }
            }
        }

        // 5. Slope. Exclusive arms; see the section above.
        if model_flags & 0x18 != 0 {
            let Some(n) = self.geometry_normal(point) else {
                return PLACE_REJECT;
            };
            let vertical = n[2] * n[2];
            let horizontal = n[0].mul_add(n[0], n[1] * n[1]);
            if model_flags & 0x10 != 0 {
                if vertical < SLOPE_STEEP_LIMIT * horizontal {
                    return PLACE_REJECT;
                }
            } else if vertical > SLOPE_FLAT_LIMIT * horizontal {
                return PLACE_REJECT;
            }
        }

        // 6. The shadow query, and the radius branch in front of it.
        if radius > SHADOW_QUERY_MAX_RADIUS {
            return 0;
        }
        0
    }

    /// The gate's footprint rect, in tile indices, as `(x0, y0, x1, y1)` with
    /// `x1`/`y1` exclusive. `None` when the arithmetic does not land on the
    /// grid at all.
    fn footprint(&self, px: f32, py: f32, radius: f32) -> Option<(u32, u32, u32, u32)> {
        let clamp_index = |v: f32, limit: u32| -> u32 {
            if !v.is_finite() || v <= 0.0 {
                return 0;
            }
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "v is finite and positive here and is clamped to `limit` immediately"
            )]
            let raw = v as u32;
            raw.min(limit)
        };
        let west = (px - radius).max(self.rect.min_x) - self.rect.min_x;
        let east = (px + radius + CELL_SIZE).min(self.rect.max_x) - self.rect.min_x;
        let north = self.rect.max_y - (py + radius).min(self.rect.max_y);
        let south = self.rect.max_y - (py - radius - CELL_SIZE).max(self.rect.min_y);
        if !west.is_finite() || !east.is_finite() || !north.is_finite() || !south.is_finite() {
            return None;
        }
        let x0 = clamp_index((west / CELL_SIZE).floor(), self.dim_x);
        let x1 = clamp_index((east / CELL_SIZE).ceil(), self.dim_x);
        let y0 = clamp_index((north / CELL_SIZE).floor(), self.dim_y);
        let y1 = clamp_index((south / CELL_SIZE).ceil(), self.dim_y);
        Some((x0, y0, x1, y1))
    }
}

/// One map's zones, paired with the layer definitions they select.
///
/// **A borrow, not a copy.** `eden_assets::map::zones::ZoneLayer` already
/// stores `model_cdf` and `model_flags` as the two separate arrays
/// `ScatterLayer` wants, and `Zone` already stores the polygon, so nothing
/// needs owning: this is the decoded chunk plus the resolution from each zone
/// to its definition.
#[derive(Clone, PartialEq, Debug)]
pub struct MapZones<'a> {
    chunk: &'a ZonesChunk,
    /// `(zone index, def index)` for every zone that resolved.
    resolved: Vec<(usize, usize)>,
    /// The [`LayerId`] of `defs[i].layers[0]`, indexed by `i`.
    ///
    /// A running count of layers over the def table in file order, so a layer's
    /// identity is `layer_base[def] + layer_index` and is **the definition's**,
    /// not the zone's: several zones select one def and every one of them
    /// scatters the same layer. [`MapZones::layer`] is the inverse.
    layer_base: Vec<u32>,
}

impl<'a> MapZones<'a> {
    /// Resolves every zone against the chunk's definition table.
    ///
    /// Zones with fewer than three polygon points, and zones whose `zone_def`
    /// matches no def, are dropped: the first cannot bound anything and the
    /// second has nothing to scatter.
    ///
    /// ⚠ **`Zone::zone_def` is a key, not an index.** The client indexes its
    /// def array *by the value*, so a zone is matched to the `ZoneDef` whose
    /// `id` equals it, never to `defs[zone_def]`. The client also remaps
    /// through a table built earlier in the chunk and falls back to the raw
    /// value when the remap yields zero; that table is not decoded, so this is
    /// the fallback path only and a map relying on the remap resolves to the
    /// wrong def or to none.
    #[must_use]
    pub fn from_chunk(chunk: &'a ZonesChunk) -> Self {
        let mut resolved = Vec::new();
        for (zone_index, zone) in chunk.zones.iter().enumerate() {
            if zone.polygon.len() < 3 {
                continue;
            }
            let Some(def_index) = chunk.defs.iter().position(|d| d.id == zone.zone_def) else {
                tracing::debug!(zone_def = zone.zone_def, "no zone definition for this zone");
                continue;
            };
            resolved.push((zone_index, def_index));
        }
        let mut layer_base = Vec::with_capacity(chunk.defs.len());
        let mut running = 0_u32;
        for def in &chunk.defs {
            layer_base.push(running);
            running = running.saturating_add(u32::try_from(def.layers.len()).unwrap_or(u32::MAX));
        }
        Self {
            chunk,
            resolved,
            layer_base,
        }
    }

    /// The definition layer a [`LayerId`] names, or `None` for an id this
    /// instance did not assign.
    ///
    /// The inverse of the assignment [`MapZones::scatters`] makes, and the
    /// join that lets a finished [`ScatteredProp`] be resolved back to a
    /// model: `layer.model_name_base + prop.model_index` is the prop's entry
    /// in the map's `Zones` variant-1 name table.
    #[must_use]
    pub fn layer(&self, id: LayerId) -> Option<&'a ZoneLayer> {
        let wanted = id.get();
        // The def table is short -- 8 defs on the busiest retail map -- so a
        // scan beats carrying a second index, and it cannot disagree with
        // `layer_base` because it reads it.
        for (def_index, def) in self.chunk.defs.iter().enumerate() {
            let base = self.layer_base.get(def_index).copied()?;
            let count = u32::try_from(def.layers.len()).unwrap_or(u32::MAX);
            if wanted >= base && wanted < base.saturating_add(count) {
                return def.layers.get(wanted.wrapping_sub(base) as usize);
            }
        }
        None
    }

    /// How many zones resolved to a definition.
    #[must_use]
    pub fn len(&self) -> usize {
        self.resolved.len()
    }

    /// Whether no zone resolved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.resolved.is_empty()
    }

    /// A borrowed view for [`scatter_map`].
    ///
    /// A layer whose `distribution` byte is not `0..=4` is **dropped**: the
    /// client rejects it, so there is no defined behaviour to reproduce and
    /// inventing one would be an invented constant.
    ///
    /// Entry order within a zone is **file order of its layers**.
    /// The original's ordering is not known, and it is load-bearing — so this
    /// is a self-consistent choice.
    #[must_use]
    pub fn scatters(&self, map: WorldRect) -> Vec<ZoneScatter<'a>> {
        let mut out = Vec::with_capacity(self.resolved.len());
        // The bloat's budget, over the whole zones chunk as it counts it.
        let mut cells_left = eden_assets::map::bloat::DEFAULT_MAX_ZONE_CELLS;
        for &(zone_index, def_index) in &self.resolved {
            let (Some(zone), Some(def)) = (
                self.chunk.zones.get(zone_index),
                self.chunk.defs.get(def_index),
            ) else {
                continue;
            };
            let base = self.layer_base.get(def_index).copied().unwrap_or(0);
            let mut entries = Vec::with_capacity(def.layers.len());
            let mut exclusion = Vec::with_capacity(def.layers.len());
            for (layer_index, layer) in def.layers.iter().enumerate() {
                let Some(distribution) = Distribution::from_u32(u32::from(layer.distribution))
                else {
                    tracing::warn!(
                        distribution = layer.distribution,
                        "zone layer has a distribution the client would refuse"
                    );
                    continue;
                };
                entries.push(ScatterEntry {
                    // Both are assigned by `cell_props`: the id from the
                    // zone's position in this list, the class from the chunk.
                    zone: ZoneId(0),
                    chunk_class: 0,
                    // The def's own layer, so every zone selecting this
                    // definition reports the same layer -- which is what makes
                    // the id resolvable through `MapZones::layer`.
                    layer_id: LayerId(
                        base.saturating_add(u32::try_from(layer_index).unwrap_or(u32::MAX)),
                    ),
                    zone_seed: zone.seed,
                    place_param: zone.place_param,
                    layer: ScatterLayer {
                        // NOT a field: derived from the radius. See the module
                        // docs.
                        mip: u32::from(layer.mip()),
                        radius: layer.radius,
                        density: layer.density,
                        // The raw variance, which is what `ScatterLayer` takes
                        // -- NOT `ZoneLayer::scale_range`, which resolves it
                        // into a `(min, max)` pair for one model's flags.
                        scale_range: layer.scale_variance,
                        distribution,
                        model_cdf: &layer.model_cdf,
                        model_flags: &layer.model_flags,
                    },
                });
                exclusion.push(layer.radius_secondary);
            }
            if entries.is_empty() {
                continue;
            }
            let coverage =
                match eden_assets::map::bloat::zone_coverage(&zone.polygon, map, cells_left) {
                    Ok(coverage) => coverage,
                    Err(why) => {
                        tracing::warn!(%why, "a zone's coverage bitmap was not built: no plants");
                        continue;
                    }
                };
            cells_left = cells_left.saturating_sub(coverage.0.len().saturating_mul(4));
            out.push(ZoneScatter {
                polygon: &zone.polygon,
                bounds: polygon_bounds(&zone.polygon),
                entries,
                exclusion,
                coverage,
            });
        }
        out
    }
}

/// One zone's boundary, and the layers scattered inside it.
#[derive(Clone, Debug)]
pub struct ZoneScatter<'a> {
    /// The zone's boundary polygon, as `zones.rs` decodes it.
    pub polygon: &'a [[f32; 2]],
    /// `polygon`'s box, `[min_x, min_y, max_x, max_y]` ([`polygon_bounds`]):
    /// [`cell_props`] skips a zone whose box no candidate of the cell can
    /// reach, which places nothing either way.
    pub bounds: [f32; 4],
    /// This zone's `(zone, layer)` entries, in the order they are placed.
    ///
    /// ⚠ **That order is part of the output**,
    /// and the original ordering is not known, so a caller supplying a
    /// different order gets a different, self-consistent field.
    ///
    /// ⚠ **`ScatterEntry::chunk_class` is IGNORED and recomputed per chunk.**
    /// It is the zone/chunk overlap test's classification of this zone against **one
    /// chunk**, so a value stored once on a per-zone entry is right for at most
    /// one cell. [`cell_props`] overwrites it from the zone's coverage
    /// bitmap (`eden_assets::map::bloat::intersects`); a caller may leave it
    /// zero.
    pub entries: Vec<ScatterEntry<'a>>,
    /// Each entry's `ZoneLayer::radius_secondary`, parallel to `entries`: the
    /// radius a prop that layer placed reserves against finer mips
    /// ([`PlacedProps::insert`]).
    pub exclusion: Vec<f32>,
    /// The zone's 2-bit coverage bitmap and its cell rect, built once at
    /// load (`eden_assets::map::bloat::zone_coverage`): a chunk is classified
    /// against the zone from it.
    pub coverage: (Vec<u8>, [i32; 4]),
}

/// A polygon's box, `[min_x, min_y, max_x, max_y]`; inverted (empty) for no
/// points.
#[must_use]
pub fn polygon_bounds(polygon: &[[f32; 2]]) -> [f32; 4] {
    polygon.iter().fold(
        [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ],
        |[x0, y0, x1, y1], &[x, y]| [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
    )
}

/// Whether a circle lies wholly inside a polygon — the zone circle-containment test.
///
/// Geometrically: *"the centre is inside and no boundary segment is nearer
/// than `radius`"*, which is what this computes directly;
/// `ScatterEnv::zone_contains_circle`'s own docs give the same equivalence.
///
/// ⚠ **An approximation errs toward placing more.** This
/// tests the distance to every segment, so it does not.
#[must_use]
pub fn polygon_contains_circle(polygon: &[[f32; 2]], point: [f32; 2], radius: f32) -> bool {
    if polygon.len() < 3 || !radius.is_finite() || radius < 0.0 {
        return false;
    }
    if !point_in_polygon(polygon, point) {
        return false;
    }
    let radius_sq = radius * radius;
    for (&a, &b) in edges(polygon) {
        if point_segment_distance_sq(point, a, b) < radius_sq {
            return false;
        }
    }
    true
}

/// The polygon's closing edge list, `(v[i], v[i+1])` with the last wrapping to
/// the first.
///
/// `cycle.skip(1).take(len)` rather than an index and a modulo: the modulo
/// is the arithmetic the workspace lints refuse, and it would be a divide by a
/// length the caller has already had to check anyway.
fn edges(polygon: &[[f32; 2]]) -> impl Iterator<Item = (&[f32; 2], &[f32; 2])> {
    polygon
        .iter()
        .zip(polygon.iter().cycle().skip(1))
        .take(polygon.len())
}

/// Even-odd ray cast. Points exactly on an edge are not decided by this and do
/// not need to be: the radius test above rejects them for any positive radius.
fn point_in_polygon(polygon: &[[f32; 2]], point: [f32; 2]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let [px, py] = point;
    let mut inside = false;
    for (&a, &b) in edges(polygon) {
        if (a[1] > py) != (b[1] > py) {
            let dy = b[1] - a[1];
            if dy != 0.0 {
                let x = (b[0] - a[0]) * (py - a[1]) / dy + a[0];
                if px < x {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

/// Squared distance from a point to a segment.
fn point_segment_distance_sq(point: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let apx = point[0] - a[0];
    let apy = point[1] - a[1];
    let len_sq = abx.mul_add(abx, aby * aby);
    let t = if len_sq > 0.0 {
        (apx.mul_add(abx, apy * aby) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = apx - t * abx;
    let dy = apy - t * aby;
    dx.mul_add(dx, dy * dy)
}

/// Props already placed at coarser mips, indexed for the occupancy test.
///
/// **The coarser-mip overlap test agrees with
/// `eden_assets::map::bloat::scatter::place::coarser_hit`.** Halving with C's `/` or
/// skipping the neighbour would not.
#[derive(Clone, Default, Debug)]
pub struct PlacedProps {
    by_chunk: HashMap<(u32, i32, i32), ChunkProps, BuildHasherDefault<ChunkKeyHasher>>,
    len: usize,
}

/// [`PlacedProps`]' key hash: a multiply-rotate over the three words (the
/// `rustc-hash` 2 scheme), for the scatter's hottest lookup, up to 8 probes
/// per candidate. The map is only probed, never iterated, so
/// the hash cannot change what is placed; nothing hostile picks the keys.
#[derive(Clone, Copy, Default, Debug)]
struct ChunkKeyHasher(u64);

impl ChunkKeyHasher {
    /// `rustc-hash` 2's multiplier.
    const K: u64 = 0xf135_7aea_2e62_a9c5;

    fn add(&mut self, word: u64) {
        self.0 = self.0.wrapping_add(word).wrapping_mul(Self::K);
    }
}

impl Hasher for ChunkKeyHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.add(u64::from(byte));
        }
    }

    fn write_u32(&mut self, word: u32) {
        self.add(u64::from(word));
    }

    fn write_i32(&mut self, word: i32) {
        self.add(u64::from(word.cast_unsigned()));
    }

    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}

/// One `(mip, chunk)`'s placements: in placement order, with the mask of the
/// candidate slots they took.
#[derive(Clone, Default, Debug)]
struct ChunkProps {
    /// `[x, y, exclusion radius]`, placement order.
    props: Vec<[f32; 3]>,
    /// Bit `slot` set when that candidate slot placed.
    mask: u8,
}

/// The chunk-prop mask bit of candidate slot 0, which the quadrant-1
/// neighbour test requires.
const SLOT0_TAKEN: u8 = 1;
/// ... and of slot 1, which the quadrant-0 test requires.
const SLOT1_TAKEN: u8 = 2;

impl PlacedProps {
    /// An empty index.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a prop placed by candidate `slot` against the `(mip, chunk)`
    /// it was placed in.
    ///
    /// `exclusion_radius` is the PLACING layer's `ZoneLayer::radius_secondary`
    /// -- the radius **finer mips test against**, a different field from the
    /// placement radius. There is no fallback to the placement radius when it
    /// is not positive.
    pub fn insert(
        &mut self,
        mip: u32,
        chunk: [i32; 2],
        slot: u8,
        point: [f32; 2],
        exclusion_radius: f32,
    ) {
        let held = self.by_chunk.entry((mip, chunk[0], chunk[1])).or_default();
        held.props.push([point[0], point[1], exclusion_radius]);
        held.mask |= 1_u8.checked_shl(u32::from(slot)).unwrap_or(0);
        self.len = self.len.saturating_add(1);
    }

    /// Does a candidate circle overlap anything already placed at a coarser
    /// mip?
    ///
    /// Walks `mip + 1 ..= 4`, **halving the chunk coordinate toward zero at
    /// each step** (signed division; a coarser mip's cell is twice as wide), and
    /// at each tests every prop of the parent chunk, then by the finer
    /// chunk's quadrant (`(x & 1) | (y & 1) << 1`, taken before the halving)
    /// one neighbour's: quadrant 0, the west neighbour's `props[mask & 1]`
    /// when its slot 1 placed; quadrant 1, the south neighbour's `props[0]`
    /// when its slot 0 placed; quadrants 2 and 3, none. A neighbour never
    /// scattered has no entry.
    #[must_use]
    pub fn intersects_coarser(
        &self,
        point: [f32; 2],
        radius: f32,
        mip: u32,
        chunk: [i32; 2],
    ) -> bool {
        // Unfused f32 (`dx*dx + dy*dy < reach*reach`).
        let hit = |prop: &[f32; 3]| {
            let dx = point[0] - prop[0];
            let dy = point[1] - prop[1];
            let reach = radius + prop[2];
            dx * dx + dy * dy < reach * reach
        };
        let [mut hx, mut hy] = chunk;
        for coarser in mip.saturating_add(1)..=MAX_MIP {
            let quadrant = (hx & 1) | ((hy & 1) << 1);
            hx = hx.wrapping_div(2);
            hy = hy.wrapping_div(2);
            if self
                .by_chunk
                .get(&(coarser, hx, hy))
                .is_some_and(|held| held.props.iter().any(hit))
            {
                return true;
            }
            let neighbour = match quadrant {
                0 => self
                    .by_chunk
                    .get(&(coarser, hx.wrapping_sub(1), hy))
                    .filter(|held| held.mask & SLOT1_TAKEN != 0)
                    .and_then(|held| held.props.get(usize::from(held.mask & SLOT0_TAKEN != 0))),
                1 => self
                    .by_chunk
                    .get(&(coarser, hx, hy.wrapping_sub(1)))
                    .filter(|held| held.mask & SLOT0_TAKEN != 0)
                    .and_then(|held| held.props.first()),
                _ => None,
            };
            if neighbour.is_some_and(hit) {
                return true;
            }
        }
        false
    }

    /// How many props the index holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the index is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// The world gates for one cell, as `place_props` consumes them.
///
/// Holds **every** zone reaching the cell, indexed by
/// [`ZoneId`], because one cell's entries may span
/// several zones and each must be tested against its own polygon.
#[derive(Clone, Copy, Debug)]
pub struct MapScatterEnv<'a> {
    terrain: &'a FoliageTerrain,
    zones: &'a [ZoneScatter<'a>],
    placed: &'a PlacedProps,
}

impl<'a> MapScatterEnv<'a> {
    /// Binds a cell's zones to a terrain and an occupancy index.
    ///
    /// A [`ZoneId`] is an index into `zones`; that
    /// is the identity [`cell_props`] assigns, and the only contract between
    /// the two.
    #[must_use]
    pub const fn new(
        terrain: &'a FoliageTerrain,
        zones: &'a [ZoneScatter<'a>],
        placed: &'a PlacedProps,
    ) -> Self {
        Self {
            terrain,
            zones,
            placed,
        }
    }
}

impl ScatterEnv for MapScatterEnv<'_> {
    fn zone_contains_circle(&self, zone: ZoneId, point: [f32; 2], radius: f32) -> bool {
        // An id with no zone is a caller error, not a placement: answering
        // `true` would put that zone's foliage everywhere.
        self.zones
            .get(zone.get() as usize)
            .is_some_and(|z| polygon_contains_circle(z.polygon, point, radius))
    }

    fn intersects_coarser_mip(
        &self,
        point: [f32; 2],
        radius: f32,
        mip: u32,
        chunk: [i32; 2],
    ) -> bool {
        self.placed.intersects_coarser(point, radius, mip, chunk)
    }

    fn place_flags(&self, point: [f32; 2], radius: f32, place_param: f32, model_flags: u32) -> u32 {
        self.terrain
            .place_flags(point, radius, place_param, model_flags)
    }

    fn ground_altitude(&self, point: [f32; 2]) -> Option<f32> {
        self.terrain.altitude(point)
    }
}

/// The world-space rect of one chunk at one mip.
///
/// A chunk is 96 world units at mip 0, `96 << mip` at mip *m*, and the grid is
/// **world-anchored**: `rect = chunkCoord * cellSize`.
#[must_use]
pub fn chunk_rect(mip: u32, chunk: [i32; 2]) -> [f32; 4] {
    #[expect(
        clippy::cast_precision_loss,
        reason = "mip is at most 4, so the shift is at most 1536 and exact in f32"
    )]
    let cell = (1_u32 << mip.min(MAX_MIP)) as f32 * CELL_SIZE;
    #[expect(
        clippy::cast_precision_loss,
        reason = "retail chunk indices are in the low thousands and exact in f32"
    )]
    let x0 = chunk[0] as f32 * cell;
    #[expect(
        clippy::cast_precision_loss,
        reason = "retail chunk indices are in the low thousands and exact in f32"
    )]
    let y0 = chunk[1] as f32 * cell;
    [x0, y0, x0 + cell, y0 + cell]
}

/// The [`chunk_rect`] at `mip` holding the world point `xy`: the cell a
/// scattered prop is filed under, which the visibility culling tests for it.
#[must_use]
pub fn chunk_of(mip: u32, xy: [f32; 2]) -> [f32; 4] {
    #[expect(
        clippy::cast_precision_loss,
        reason = "mip is at most 4, so the shift is at most 1536 and exact in f32"
    )]
    let cell = (1_u32 << mip.min(MAX_MIP)) as f32 * CELL_SIZE;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a retail chunk index is in the low thousands"
    )]
    let index = |v: f32| (v / cell).floor() as i32;
    chunk_rect(mip, [index(xy[0]), index(xy[1])])
}

/// Whether no candidate of a `mip` cell at `rect` can land in a zone whose
/// polygon box is `bounds`, for entry radii up to `radius`.
///
/// A candidate is `x0 + ox + jx * e` with `ox` drawn in `[min(r, 0.4e - r),
/// max(r, 0.4e - r)]` and `jx <= 0.8` (`eden_foliage::place_props`), so
/// it lies in `[x0 - r, x1 + 0.2e + r]`, and likewise in `y`. A point outside
/// the polygon's box is outside the polygon, so the zone circle-containment test refuses
/// it; and a zone that wholly contains the cell (class 3, the one that skips
/// that test) has every corner inside its box. So a zone this answers `true`
/// for places nothing in the cell -- and its entries, each reseeded and
/// taking no slot, change nothing for the others. Skipping it is exact.
fn out_of_reach(bounds: [f32; 4], rect: [f32; 4], radius: f32) -> bool {
    let reach = radius + (rect[2] - rect[0]);
    // `!(a <= b)` rather than `a > b`, so a NaN radius keeps the zone.
    !(bounds[0] <= rect[2] + reach
        && bounds[2] >= rect[0] - reach
        && bounds[1] <= rect[3] + reach
        && bounds[3] >= rect[1] - reach)
        && reach.is_finite()
}

/// Scatters one `(mip, chunk)` cell over every zone that reaches it: its
/// placements and their exclusion radii, `placed` only
/// read: it is tested at COARSER mips alone, so the cells of one mip are
/// independent and [`scatter_map`] scatters them side by side.
///
/// **One `place_props` call for the whole cell**, so the five candidate slots
/// are shared across every `(zone, layer)` entry in order, exactly as
/// the prop placement shares them. Each entry carries the
/// [`ZoneId`] of the zone it came from — its index
/// in `zones` — which is what lets [`MapScatterEnv`] test the right polygon.
///
/// ⚠ **Entry order is part of the output**, and
/// the order here is `zones` order then each zone's own `entries` order.
/// The original order is not known, so a caller supplying a
/// different order gets a different, self-consistent field.
fn cell_props(
    tables: &FoliageTables,
    terrain: &FoliageTerrain,
    zones: &[ZoneScatter<'_>],
    mip: u32,
    chunk: [i32; 2],
    placed: &PlacedProps,
) -> Vec<(ScatteredProp, f32)> {
    let rect = chunk_rect(mip, chunk);

    // `chunk_class` is per (zone, CHUNK) -- `3` means this zone wholly
    // contains this cell, the one case that skips the per-candidate
    // containment test. It cannot be carried on a per-zone entry, so it is
    // recomputed here and the caller's value is overwritten rather than
    // trusted.
    let mut entries: Vec<ScatterEntry<'_>> = Vec::new();
    let mut exclusion: Vec<f32> = Vec::new();
    for (index, zone) in zones.iter().enumerate() {
        let at_mip = || {
            zone.entries
                .iter()
                .zip(&zone.exclusion)
                .filter(|(e, _)| e.layer.mip == mip)
        };
        // The load-time prefilter: a zone with no layer at
        // this mip, or none its box can reach, costs no classification.
        let Some(widest) = at_mip().map(|(e, _)| e.layer.radius.abs()).reduce(f32::max) else {
            continue;
        };
        if out_of_reach(zone.bounds, rect, widest) {
            continue;
        }
        // The zone/chunk test over the zone's coverage bitmap: 0
        // adds nothing, 3 skips the per-candidate test, 1 runs it.
        let (bitmap, cells) = &zone.coverage;
        let class = match eden_assets::map::bloat::intersects(bitmap, 0, *cells, mip, chunk) {
            Ok(0) | Err(_) => continue,
            Ok(class) => class,
        };
        let id = ZoneId(u32::try_from(index).unwrap_or(u32::MAX));
        for (entry, &reserve) in at_mip() {
            entries.push(ScatterEntry {
                zone: id,
                chunk_class: class,
                ..*entry
            });
            exclusion.push(reserve);
        }
    }
    if entries.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    let env = MapScatterEnv::new(terrain, zones, placed);
    place_props(tables, mip, chunk, rect, &entries, &env, &mut out);

    // Recorded by the caller once the cell is finished, each with the exclusion
    // radius of the layer that placed it ([`PlacedProps::insert`]), not the
    // cell's FIRST entry's placement radius for every prop.
    out.into_iter()
        .map(|prop| {
            let reserve = entries
                .iter()
                .position(|e| e.zone == prop.zone && e.layer_id == prop.layer)
                .and_then(|i| exclusion.get(i).copied())
                .unwrap_or(0.0);
            (prop, reserve)
        })
        .collect()
}

/// [`cell_props`] for every chunk of `cells`, in order, on up to one thread
/// per core.
fn scatter_cells(
    tables: &FoliageTables,
    terrain: &FoliageTerrain,
    zones: &[ZoneScatter<'_>],
    mip: u32,
    cells: &[[i32; 2]],
    placed: &PlacedProps,
) -> Vec<Vec<(ScatteredProp, f32)>> {
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let per_thread = cells.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let workers: Vec<_> = cells
            .chunks(per_thread)
            .map(|run| {
                scope.spawn(move || {
                    run.iter()
                        .map(|&chunk| cell_props(tables, terrain, zones, mip, chunk, placed))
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
    })
}

/// Scatters a whole map: mips **`MAX_MIP` down to `min_mip`**, every chunk
/// that meets the map rect.
///
/// # The order is not a preference
///
/// `ScatterEnv::intersects_coarser_mip` tests against props **already
/// placed**, so walking finer-to-coarser makes every such test vacuous and
/// silently doubles the population — `the_occupancy_walk_halves_the_chunk_coordinate`
/// is the unit-level half of that.
///
/// `min_mip` is the finest mip walked: the whole-map population runs from `4`
/// down to it. Passing `0` scatters the ground layer, which on
/// a large map is a million cells; a caller sampling the coarse population
/// passes `2`.
///
/// A cancelled `progress` (a superseded map load) stops the walk before the
/// next mip.
#[must_use]
pub fn scatter_map(
    tables: &FoliageTables,
    terrain: &FoliageTerrain,
    zones: &[ZoneScatter<'_>],
    min_mip: u32,
    progress: &crate::load_progress::LoadProgress,
) -> Vec<ScatteredProp> {
    let mut out = Vec::new();
    let mut placed = PlacedProps::new();
    let rect = terrain.rect();
    for mip in (min_mip.min(MAX_MIP)..=MAX_MIP).rev() {
        if progress.is_cancelled() {
            break;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "mip is at most 4, so the shift is at most 1536 and exact in f32"
        )]
        let cell = (1_u32 << mip) as f32 * CELL_SIZE;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "retail world coordinates over a 96-unit cell are in the low thousands"
        )]
        let ci0 = (rect.min_x / cell).floor() as i32;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "retail world coordinates over a 96-unit cell are in the low thousands"
        )]
        let ci1 = (rect.max_x / cell).ceil() as i32;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "retail world coordinates over a 96-unit cell are in the low thousands"
        )]
        let cj0 = (rect.min_y / cell).floor() as i32;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "retail world coordinates over a 96-unit cell are in the low thousands"
        )]
        let cj1 = (rect.max_y / cell).ceil() as i32;
        let cells: Vec<[i32; 2]> = (cj0..cj1)
            .flat_map(|cj| (ci0..ci1).map(move |ci| [ci, cj]))
            .collect();
        // One mip's cells side by side, then recorded in the walk's order: a
        // cell tests only coarser mips, so the result is the serial walk's.
        let per_cell = scatter_cells(tables, terrain, zones, mip, &cells, &placed);
        for (chunk, props) in cells.iter().zip(per_cell) {
            for (prop, radius) in props {
                placed.insert(
                    mip,
                    *chunk,
                    prop.slot,
                    [prop.position[0], prop.position[1]],
                    radius,
                );
                out.push(prop);
            }
        }
    }
    out
}

/// The scatter's noise and jitter tables, found in the game executable beside the
/// archive at `dat` ([`FoliageTables::find`]); `None` when it is not there or
/// holds no single match.
#[must_use]
pub fn tables_beside(dat: &std::path::Path) -> Option<FoliageTables> {
    let exe = std::fs::read(dat.with_file_name("Gw.exe")).ok()?;
    FoliageTables::find(&exe)
}

/// The file id under which the archive holds the game's own executable: a hard
/// link `{0x1006, <asset id>}` to one MFT entry.
const EXECUTABLE_FILE_ID: u32 = 0x1006;

/// [`tables_beside`]'s fallback when no game executable sits
/// beside the archive: the executable copy the archive itself holds
/// (`EXECUTABLE_FILE_ID`), searched the same way ([`FoliageTables::find`],
/// exactly one match). `None` when the archive will not open, holds no such
/// file, or the copy holds no single match.
#[must_use]
pub fn tables_in_archive(dat: &std::path::Path) -> Option<FoliageTables> {
    let provisioning = eden_store::bootstrap_legacy_archive(dat).ok()?;
    let exe = crate::geometry::fetch(provisioning.source().as_ref(), EXECUTABLE_FILE_ID).ok()?;
    FoliageTables::find(&exe)
}

/// The tables in the executable Eden's container recorded
/// (its provisioning record's `latest_exe`, `eden_store::ProvisioningRecord`;
/// `-image` stores the announced exe as the decoded PE, `ServerIds::latest_exe`),
/// read through `chain` only where the chain holds both locally
/// ([`Presence::Present`](eden_store::Presence): the fetch makes no network
/// request). With the exe's asset id; `None` when there is no record, it names
/// no exe (`0`), the container does not hold it, or it holds no single match.
#[must_use]
pub fn tables_in_container(chain: &dyn eden_store::AssetSource) -> Option<(FoliageTables, u32)> {
    let exe = recorded_exe(chain)?;
    if !held(chain, exe) {
        return None;
    }
    let bytes = crate::geometry::fetch(chain, exe).ok()?;
    FoliageTables::find(&bytes).map(|tables| (tables, exe))
}

/// The executable `chain`'s container recorded (its provisioning record's
/// `latest_exe`), read only where the chain holds the record locally; `None`
/// with no record or one naming no exe (`0`).
fn recorded_exe(chain: &dyn eden_store::AssetSource) -> Option<u32> {
    use eden_store::{FetchRequest, PROVISIONING_RECORD_ID, Presence, ProvisioningRecord};
    if chain.probe(PROVISIONING_RECORD_ID) != Presence::Present {
        return None;
    }
    let record =
        eden_store::block_on(chain.fetch(FetchRequest::one_off(PROVISIONING_RECORD_ID))).ok()?;
    let exe = ProvisioningRecord::parse(&record.bytes).ok()?.latest_exe;
    (exe != 0).then_some(exe)
}

/// Whether `chain` holds `id` locally ([`eden_store::Presence::Present`]).
fn held(chain: &dyn eden_store::AssetSource, id: u32) -> bool {
    chain.probe(eden_core::AssetId::from_raw(u64::from(id))) == eden_store::Presence::Present
}

/// The executable the container at
/// `root` recorded and does not hold, for the composition root to fetch with
/// `-image`'s own path (`image::image`, `Updates::Explicit`) under the
/// permit before the foliage chain opens. `None` with no container, no record,
/// no recorded exe, or the exe already held: nothing to fetch.
#[must_use]
pub fn recorded_exe_not_held(root: Option<&std::path::Path>) -> Option<u32> {
    let provisioning = eden_store::bootstrap_read_only(root).ok()?;
    exe_to_fetch(provisioning.source().as_ref())
}

/// [`recorded_exe_not_held`] over an open chain: the recorded exe when the
/// chain does not hold it locally.
fn exe_to_fetch(chain: &dyn eden_store::AssetSource) -> Option<u32> {
    recorded_exe(chain).filter(|&exe| !held(chain, exe))
}

/// [`installed_tables_in`] with no chain: the archive at `dat` alone.
pub fn installed_tables(dat: Option<&std::path::Path>) -> Option<&'static FoliageTables> {
    installed_tables_in(dat, None)
}

/// [`tables_beside`], else [`tables_in_archive`] (from `dat`), else
/// [`tables_in_container`] (from `chain`), once per process: the first call
/// decides (`None` for both: no local install), and every later call returns
/// that answer. One log line names the source used; not found: ONE warning,
/// and the foliage scatter stays off (nothing is placed, never a guessed
/// table).
pub fn installed_tables_in(
    dat: Option<&std::path::Path>,
    chain: Option<&dyn eden_store::AssetSource>,
) -> Option<&'static FoliageTables> {
    static TABLES: std::sync::OnceLock<Option<FoliageTables>> = std::sync::OnceLock::new();
    TABLES
        .get_or_init(|| {
            let found = dat
                .and_then(|dat| {
                    tables_beside(dat)
                        .map(|tables| (tables, "the Gw.exe beside Gw.dat".to_owned()))
                        .or_else(|| {
                            tables_in_archive(dat)
                                .map(|tables| (tables, "Gw.dat's executable (0x1006)".to_owned()))
                        })
                })
                .or_else(|| {
                    chain.and_then(tables_in_container).map(|(tables, exe)| {
                        (
                            tables,
                            format!("the container's recorded executable ({exe})"),
                        )
                    })
                });
            if let Some((_, source)) = &found {
                tracing::info!(dat = ?dat, source, "foliage tables found");
            } else {
                tracing::warn!(
                    dat = ?dat,
                    "no foliage noise table in a Gw.exe beside Gw.dat, in Gw.dat's own copy or in \
                     the container's recorded executable; the foliage scatter is off"
                );
            }
            found.map(|(tables, _)| tables)
        })
        .as_ref()
}

/// The terrain's sea-clamp switch from the map's `MapParameters::flags`:
/// bit 0.
#[must_use]
pub const fn sea_clamp(map_flags: u32) -> bool {
    map_flags & 1 != 0
}

/// Loads one map's terrain gate and zone polygons.
///
/// `None` when the map has no terrain, no map rect, or no zones — an interior
/// has none of the three and the answer to all of them is the same.
///
/// The layers are in the returned chunk; [`MapZones`] resolves them to zones.
#[must_use]
pub fn load_map_foliage(
    source: &dyn AssetSource,
    file_id: u32,
) -> Option<(FoliageTerrain, ZonesChunk)> {
    let bytes = fetch(source, file_id)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map fetch failed"))
        .ok()?;
    let container = MapChunks::parse(&bytes)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map container would not walk"))
        .ok()?;

    let params = container
        .by_tag(ChunkTag::MapParameters)
        .find_map(|chunk| MapParameters::parse(chunk.bytes).ok())?;
    // The variant-1 sibling of each tag is a filename table, never data; the
    // same split `map_content::sky` and `map_content::water` make.
    let terrain_chunk = container
        .by_tag(ChunkTag::Terrain)
        .find(|chunk| !chunk.id.is_path_table())
        .and_then(|chunk| {
            TerrainChunk::parse(chunk.bytes)
                .inspect_err(|error| tracing::warn!(file_id, %error, "terrain would not decode"))
                .ok()
        })?;
    let has_water = sea_clamp(params.flags);

    let terrain = FoliageTerrain::from_chunks(&params, &terrain_chunk, has_water)
        .inspect_err(|error| tracing::warn!(file_id, %error, "terrain gate would not build"))
        .ok()?;

    let zones = container
        .by_tag(ChunkTag::Zones)
        .find(|chunk| !chunk.id.is_path_table())
        .and_then(|chunk| {
            ZonesChunk::parse(chunk.bytes)
                .inspect_err(|error| tracing::warn!(file_id, %error, "zones would not decode"))
                .ok()
        })?;

    Some((terrain, zones))
}

/// Loads the terrain gate, the zones, **and the model-name table** out of one
/// container.
///
/// [`load_map_foliage`]'s superset, and the entry point [`draw`] uses. The
/// third element is the `Zones` chunk at **variant 1** — a
/// filename table whose entries [`ZoneLayer::model_name_base`] indexes.
///
/// `None` for the same three reasons [`load_map_foliage`] returns `None`; a
/// **missing or malformed name table is not one of them** and yields an empty
/// `Vec`, because a map's terrain and zone polygons are still worth having when
/// nothing can be drawn from them. [`draw::load_map_foliage_models`] reports
/// the empty table as its own outcome rather than as a load failure.
#[must_use]
pub fn load_map_foliage_named(
    source: &dyn AssetSource,
    file_id: u32,
) -> Option<(FoliageTerrain, ZonesChunk, Vec<String>)> {
    let bytes = fetch(source, file_id)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map fetch failed"))
        .ok()?;
    let container = MapChunks::parse(&bytes)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map container would not walk"))
        .ok()?;
    let names = container
        .by_tag(ChunkTag::Zones)
        .find(|chunk| chunk.id.is_path_table())
        .and_then(|chunk| {
            parse_zone_model_names(chunk.bytes)
                .inspect_err(
                    |error| tracing::warn!(file_id, %error, "zone name table would not decode"),
                )
                .ok()
        })
        .unwrap_or_default();
    let (terrain, zones) = load_map_foliage(source, file_id)?;
    Some((terrain, zones, names))
}

pub mod draw;

#[cfg(test)]
mod tests;
