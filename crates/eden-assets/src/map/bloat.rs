//! "Map bloat": the stream-0 → stream-1 map transform.

//! # Why this exists
//!
//! The file service sends a map's **stage-1** form (the archive stream 0); Eden's
//! map parsers read the **stage-2** form (stream 1), which is derived at
//! download. This is that derivation, run in memory at load behind
//! `fetch_runtime_form`, like [`crate::model::bloat`]. Nothing is cached and
//! nothing is written back.
//!
//! # The filters
//!
//! | base | here |
//! |---|---|
//! | 0, 6, 7, 9, 15, 16, 18–21 | copied (mask `0x3DAAE3`) |
//! | 12 `MapParameters` | copied; rect and flags from [`MapParameters::parse`] |
//! | 14 `Collision`, 22 `PathEngine` | copied |
//! | 2 `Terrain` | the `terrain` module |
//! | 10 `Locations` | the `locations` module |
//! | 4 `Props` | the `props` module: instances dequantised, path points gathered from every prop model; models through a [`ModelSource`] ([`ModelCollision`]) |
//! | 3 `Zones` | the `zones` module: `place` dequantised, a BSP and a 2-bit coverage bitmap built per zone |
//! | 8 `Path` | the `path` module: the walkable terrain flooded and traced, the prop walls added, every plane trapezoidated, the zone scatter's circles gridded; the circles from the `scatter` module (the zones' placement `(zones, 2, 1)`, the zone models through the [`ModelSource`]) |
//! | 17 `Sight` | the `sight` module: a placement BSP over the props, the zone scatter at mips 4..1 and each model's `0xFAB` solids; the zone lean arms in `scatter::place` |
//!
//! Every variant-1 path table is re-emitted directly after its variant-0
//! sibling, including those of the bases not yet handled.
//!
//! `tests/real_map_bloat.rs` checks every handled base and every variant-1
//! table against stream 1 of the archive's maps, byte for byte, the terrain and
//! the props under one of the two [`IntensityRounding`]s, the same one for both
//! in every map.
//!
//! # Parsing limits
//!
//! - **Minimum valid input:** `"ffna"`, type 3, and at least one chunk whose id
//!   carries stage 1 — 14 bytes. A map with none of the listed bases bloats to
//!   an empty container.
//! - **Maximum allocation:** the output, plus the terrain grid: at most
//!   [`BloatLimits::max_terrain_cells`] cells of `f32` heights (4 B each)
//!   decoded and re-serialised, one intensity byte per cell, and at most
//!   [`BloatLimits::max_huffman_symbols`] symbols per block table, and at most
//!   [`BloatLimits::max_path_points`] gathered prop path points (24 B each;
//!   not bounded by the input), and at most
//!   [`BloatLimits::max_zone_cells`] zone bitmap cells (a quarter byte each;
//!   four vertices can span the map), and per path plane at most
//!   [`BloatLimits::max_path_segments`] segments (the trapezoids and query
//!   nodes they create are linear in them, the flood grid in the terrain
//!   cells), and at most [`BloatLimits::max_obstacle_cells`] obstacle cells
//!   and circle copies. Every other output record
//!   is bounded by the input bytes it copies, times 16/11 for locations and
//!   at most 2.4 for prop instances.
//! - **Truncation, unknown version, invalid offset:** every filter step is
//!   bounds-checked and refuses with a typed error; a refused filter fails the
//!   whole map. There are no offsets. Unknown chunk ids are not in the list and
//!   are dropped.
//!
//! # Precision
//!
//! Each float expression is evaluated here in `f64` and stored to `f32` at the
//! points that reproduce retail stream 1.

use thiserror::Error;

use crate::map::{
    ChunkId, ChunkTag, MapChunkError, MapChunks, MapParameters, WorldRect, write_container,
};

mod heightfield;
mod intensity;
mod locations;
mod model_collision;
mod path;
mod props;
mod scatter;
mod sight;
mod terrain;
mod zones;

pub use heightfield::{CodecError, PackedError};
pub use locations::LocationsBloatError;
pub use model_collision::{CollisionCylinder, CollisionPoint, ModelCollision, SightSolid};
pub use path::PathBloatError;
pub use props::{ModelSource, PropsBloatError};
pub use scatter::{ScatterError, intersects};
pub use sight::SightBloatError;
pub use terrain::TerrainBloatError;
pub use zones::{ZonesBloatError, zone_coverage};

/// The zone placement's finest mip for the path chunk's obstacle grid.
const PATH_MIN_MIP: u32 = 2;
/// The zone placement's finest mip for the Sight chunk.
const SIGHT_MIN_MIP: u32 = 1;

/// The FFNA container type of a map, in and out (RIFF type 3).
pub const MAP_CONTAINER_TYPE: u8 = 3;
/// The stage the downloaded (strip) form's chunk ids carry.
pub const STRIP_STAGE: u8 = 1;
/// The stage the bloated form's chunk ids carry.
pub const BLOAT_STAGE: u8 = 2;
/// The variant of a base's data chunk.
const DATA_VARIANT: u8 = 0;
/// The variant of a base's path table (`ChunkId::is_path_table`).
const PATH_TABLE_VARIANT: u8 = 1;

/// The bases walked for map type 0, in stream 1's order.
pub const CHUNK_ORDER: [u32; 19] = [
    0, 12, 4, 3, 14, 19, 2, 7, 6, 8, 9, 10, 15, 16, 17, 18, 20, 21, 22,
];
/// Bases copied verbatim: bit `b` set for base `b`.
pub const PASS_THROUGH_MASK: u32 = 0x003D_AAE3;

/// `MapParameters`: copied, and its rect becomes the `FilterState` rect.
const BASE_MAP_PARAMETERS: u32 = 12;
/// `Collision`: copied.
const BASE_COLLISION: u32 = 14;
/// `PathEngine`: copied.
const BASE_PATH_ENGINE: u32 = 22;
/// `Terrain`.
const BASE_TERRAIN: u32 = 2;
/// `Locations`.
const BASE_LOCATIONS: u32 = 10;
/// `Props`.
const BASE_PROPS: u32 = 4;
/// `Zones`.
const BASE_ZONES: u32 = 3;
/// `Path`.
const BASE_PATH: u32 = 8;
/// `Sight`.
const BASE_SIGHT: u32 = 17;

/// The path-table signature written; [`PATH_TABLE_SIGNATURE_B`] is also
/// accepted.
const PATH_TABLE_SIGNATURE_A: u32 = 0x2993_9830;
/// The second accepted signature.
const PATH_TABLE_SIGNATURE_B: u32 = 0x7698_1124;
/// The only path-table version.
const PATH_TABLE_VERSION: u8 = 1;
/// Bytes of a path table's signature.
const SIGNATURE_LEN: usize = 4;
/// Bytes of a path table's header: signature and version.
const PATH_TABLE_HEADER_LEN: usize = SIGNATURE_LEN + 1;
/// Bytes of one `wchar_t` in a path table.
const WCHAR_LEN: usize = 2;
/// A chunk id's variant nibble (`ChunkId`).
const VARIANT_SHIFT: u32 = 24;
/// A chunk id's stage nibble (`ChunkId`).
const STAGE_SHIFT: u32 = 28;
/// [`BloatLimits::max_terrain_cells`] by default: Eden's stage-2 parser's
/// own cap ([`crate::map::terrain::MAX_GRID_CELLS`]), so the bloat never
/// builds a grid the parser refuses (retail max 294,912).
#[allow(
    clippy::cast_possible_truncation,
    reason = "0x10_0000 fits every usize Eden builds for"
)]
pub const DEFAULT_MAX_TERRAIN_CELLS: usize = crate::map::terrain::MAX_GRID_CELLS as usize;
/// [`BloatLimits::max_zone_vertices`] by default: 16 times the largest retail
/// zone (64 vertices).
pub const DEFAULT_MAX_ZONE_VERTICES: u32 = 1 << 10;
/// [`BloatLimits::max_huffman_symbols`] by default: the codec's alphabet.
pub const DEFAULT_MAX_HUFFMAN_SYMBOLS: u32 = 1024;
/// [`BloatLimits::max_path_points`] by default (24 bytes each).
pub const DEFAULT_MAX_PATH_POINTS: usize = 1 << 21;
/// [`BloatLimits::max_zone_cells`] by default: a 1 MiB bitmap (retail max
/// 109,112 cells).
pub const DEFAULT_MAX_ZONE_CELLS: usize = 1 << 22;
/// [`BloatLimits::max_path_segments`] by default (56 bytes each, twice that
/// in the builder's pool). Retail plane 0 exceeds `1 << 16`.
pub const DEFAULT_MAX_PATH_SEGMENTS: usize = 1 << 20;
/// [`BloatLimits::max_obstacle_cells`] by default (12 bytes per circle copy).
pub const DEFAULT_MAX_OBSTACLE_CELLS: usize = 1 << 20;

/// Caps on what a bloat may allocate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BloatLimits {
    /// The most terrain cells (`dim_x * dim_y`) accepted. Default
    /// `0x10_0000`, Eden's stage-2 terrain parser's own cap
    /// (retail max 294,912).
    pub max_terrain_cells: usize,
    /// The most symbols one heightfield block's Huffman table may declare.
    /// Default 1,024, the alphabet.
    pub max_huffman_symbols: u32,
    /// The most path points the props gatherer may collect. Not bounded by
    /// the input: 65,535 instances can each name the largest collision model.
    pub max_path_points: usize,
    /// The most zone bitmap cells (192 units square, a quarter byte each)
    /// over a whole map. Not bounded by the input: four vertices can span the
    /// map. Each cell costs five BSP walks.
    pub max_zone_cells: usize,
    /// The most vertices one zone may have: its BSP grows up to quadratically
    /// in them and every bitmap cell walks it.
    pub max_zone_vertices: u32,
    /// The most segments one pathing plane may trapezoidate. Seidel's worst
    /// case on unshuffled prop walls is quadratic.
    pub max_path_segments: usize,
    /// The most obstacle grid cells, and the most circle copies over them.
    pub max_obstacle_cells: usize,
}

impl Default for BloatLimits {
    fn default() -> Self {
        Self {
            max_terrain_cells: DEFAULT_MAX_TERRAIN_CELLS,
            max_huffman_symbols: DEFAULT_MAX_HUFFMAN_SYMBOLS,
            max_path_points: DEFAULT_MAX_PATH_POINTS,
            max_zone_cells: DEFAULT_MAX_ZONE_CELLS,
            max_zone_vertices: DEFAULT_MAX_ZONE_VERTICES,
            max_path_segments: DEFAULT_MAX_PATH_SEGMENTS,
            max_obstacle_cells: DEFAULT_MAX_OBSTACLE_CELLS,
        }
    }
}

/// How the bloat rounds a value exactly halfway between two integers: the
/// terrain intensity map's float-to-unsigned (the last step of the intensity
/// value) and the float-to-int of each prop model point's map `X`, `Y`.
///
/// Retail maps were written under either rule, one rule per map. The difference
/// is one level (terrain) or one unit (a prop point) at an exact half.
/// Assumed: older writers rounded half to even.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum IntensityRounding {
    /// Half away from zero, then truncated: what the game writes today.
    #[default]
    HalfAway,
    /// Half to even: most retail maps. For reproducing such a map byte for byte.
    HalfEven,
}

/// The map detail preference: whether "maximum detail" (a Graphics option) was
/// on when the map was bloated. It changes the zone scatter's window walk, and
/// so the **order** of the Path chunk's tag-13 obstacle circles, not which
/// circles there are.
///
/// It sets the chunk maps' size factor: `2` when it is on and `1` when it is
/// off. Retail maps hold both; nearly all are [`MapDetail::Normal`], while
/// 380794 and 380822 are [`MapDetail::Maximum`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum MapDetail {
    /// The default: the chunk maps' size factor is 1.
    #[default]
    Normal,
    /// "Maximum detail" on: the size factor is 2.
    Maximum,
}

/// A bloated map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BloatedMap {
    /// The stage-2 FFNA type 3 container.
    pub bytes: Vec<u8>,
    /// Bases the input carries whose filter is not written yet, in list order.
    /// Their variant-0 chunk is absent from [`BloatedMap::bytes`]; a loader
    /// takes them from another source or goes without.
    pub missing: Vec<ChunkTag>,
    /// Prop and zone model file ids the [`ModelSource`] could not serve, in
    /// first-use order. Each read as no points and no radius, so with any here
    /// the props or path chunk may differ from retail.
    pub missing_models: Vec<u32>,
}

/// Why a map did not bloat.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
#[non_exhaustive]
pub enum MapBloatError {
    /// The input is not a well-formed FFNA container.
    #[error("not an FFNA container: {0}")]
    Container(#[from] MapChunkError),
    /// The container is not a map (type 3).
    #[error("FFNA type {container_type} is not a map")]
    NotAMap {
        /// The type byte.
        container_type: u8,
    },
    /// No chunk id carries stage 1: already bloated, or not a download form.
    #[error("no chunk carries the strip stage")]
    NotStrip,
    /// The terrain chunk did not bloat.
    #[error("terrain: {0}")]
    Terrain(#[from] TerrainBloatError),
    /// The locations chunk did not bloat.
    #[error("locations: {0}")]
    Locations(#[from] LocationsBloatError),
    /// The props chunk did not bloat.
    #[error("props: {0}")]
    Props(#[from] PropsBloatError),
    /// The zones chunk did not bloat.
    #[error("zones: {0}")]
    Zones(#[from] ZonesBloatError),
    /// The path chunk did not bloat.
    #[error("path: {0}")]
    Path(#[from] PathBloatError),
    /// The zone scatter the path filter asks for stopped.
    #[error("zone scatter: {0}")]
    Scatter(#[from] ScatterError),
    /// The Sight chunk did not bloat.
    #[error("sight: {0}")]
    Sight(#[from] SightBloatError),
}

/// One chunk's output records: `u8 tag, u32 size, payload` after any raw
/// header bytes.
#[derive(Default)]
struct Records {
    bytes: Vec<u8>,
}

impl Records {
    /// Bytes with no record framing.
    fn raw(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// One sub-record. Every payload here is bounded far below `u32::MAX` by
    /// the limits, so the size field saturates only on a broken invariant.
    fn record(&mut self, tag: u8, payload: &[u8]) {
        self.bytes.push(tag);
        let size = u32::try_from(payload.len()).unwrap_or(u32::MAX);
        self.bytes.extend_from_slice(&size.to_le_bytes());
        self.bytes.extend_from_slice(payload);
    }
}

/// Whether `base` is a pass-through base.
const fn passes_through(base: u32) -> bool {
    base < u32::BITS && PASS_THROUGH_MASK & (1 << base) != 0
}

/// A variant-1 path table, loaded and written out again: `None` when the loaded
/// table is empty (it is then not re-emitted).
///
/// The header must be at least 5 bytes, signature `0x29939830` or
/// `0x76981124`, version 1. Strings are NUL-terminated `u16`s, taken until one
/// has no terminator before the end; an empty string ends the table as invalid.
/// Writes signature A, version 1, then the strings with their terminators — so
/// a signature-B table comes out as A.
///
/// Further per-string rules are unknown. Retail tables round-trip byte for byte.
fn export_path_table(table: &[u8]) -> Option<Vec<u8>> {
    let (header, strings) = table.split_at_checked(PATH_TABLE_HEADER_LEN)?;
    let signature = u32::from_le_bytes(header.get(..SIGNATURE_LEN)?.try_into().ok()?);
    if signature != PATH_TABLE_SIGNATURE_A && signature != PATH_TABLE_SIGNATURE_B {
        return None;
    }
    if header.get(SIGNATURE_LEN) != Some(&PATH_TABLE_VERSION) {
        return None;
    }
    let mut end = 0_usize;
    let mut at = 0_usize;
    let units: Vec<[u8; WCHAR_LEN]> = strings.as_chunks::<WCHAR_LEN>().0.to_vec();
    while let Some(len) = units
        .get(at..)?
        .iter()
        .position(|unit| *unit == [0; WCHAR_LEN])
    {
        if len == 0 {
            return None;
        }
        at = at.saturating_add(len).saturating_add(1);
        end = at;
    }
    if end == 0 {
        return None;
    }
    let bytes = end.saturating_mul(WCHAR_LEN);
    let mut out = Vec::with_capacity(PATH_TABLE_HEADER_LEN.saturating_add(bytes));
    out.extend_from_slice(&PATH_TABLE_SIGNATURE_A.to_le_bytes());
    out.push(PATH_TABLE_VERSION);
    out.extend_from_slice(strings.get(..bytes)?);
    Some(out)
}

/// The id a base and variant carry at `stage`.
const fn chunk_id(base: u32, variant: u8, stage: u8) -> ChunkId {
    let raw = base | ((variant as u32) << VARIANT_SHIFT) | ((stage as u32) << STAGE_SHIFT);
    ChunkId::from_raw(raw)
}

/// Bloats a map's stage-1 (download) form into its stage-2 form, with
/// [`IntensityRounding::HalfAway`]. `models` serves each prop model's collision
/// input by file id ([`ModelCollision::from_download_form`] over the model's
/// stream 0).
///
/// # Errors
///
/// [`MapBloatError::Container`] for a malformed container,
/// [`MapBloatError::NotAMap`] for a type other than 3,
/// [`MapBloatError::NotStrip`] when no chunk is at stage 1, and the terrain,
/// locations, props, zones or path filter's refusal (the path needs the terrain
/// and the props). A model `models` cannot serve is not an error: it reads as
/// no collision and is named in [`BloatedMap::missing_models`].
///
/// The zone scatter (the path chunk's obstacles) needs
/// the game's noise and jitter tables, which only [`bloat_map_as`] takes;
/// here and in [`bloat_map_with`] it places nothing.
pub fn bloat_map(
    stage1: &[u8],
    models: &mut ModelSource<'_>,
    limits: &BloatLimits,
) -> Result<BloatedMap, MapBloatError> {
    bloat_map_with(stage1, models, limits, IntensityRounding::default())
}

/// [`bloat_map`] with the halfway rounding chosen.
///
/// # Errors
///
/// As [`bloat_map`].
pub fn bloat_map_with(
    stage1: &[u8],
    models: &mut ModelSource<'_>,
    limits: &BloatLimits,
    rounding: IntensityRounding,
) -> Result<BloatedMap, MapBloatError> {
    bloat_map_as(stage1, models, limits, rounding, MapDetail::default(), None)
}

/// [`bloat_map_with`] with the map detail preference `detail`, the zone scatter
/// run over `foliage` (the game's tables,
/// `eden_foliage::FoliageTables::find`; `None` places nothing).
///
/// # Errors
///
/// As [`bloat_map`].
pub fn bloat_map_as(
    stage1: &[u8],
    models: &mut ModelSource<'_>,
    limits: &BloatLimits,
    rounding: IntensityRounding,
    detail: MapDetail,
    foliage: Option<&eden_foliage::FoliageTables>,
) -> Result<BloatedMap, MapBloatError> {
    let chunks = MapChunks::parse(stage1)?;
    if chunks.container_type != MAP_CONTAINER_TYPE {
        return Err(MapBloatError::NotAMap {
            container_type: chunks.container_type,
        });
    }
    if !chunks.iter().any(|chunk| chunk.id.stage == STRIP_STAGE) {
        return Err(MapBloatError::NotStrip);
    }
    let mut state = FilterState::default();
    let mut written: Vec<(ChunkId, Vec<u8>)> = Vec::new();
    let mut missing = Vec::new();
    for base in CHUNK_ORDER {
        let tag = chunk_id(base, DATA_VARIANT, BLOAT_STAGE).base;
        let table = chunks
            .find_last(tag, PATH_TABLE_VARIANT, STRIP_STAGE)
            .and_then(|chunk| export_path_table(chunk.bytes));
        let data = chunks.find_last(tag, DATA_VARIANT, STRIP_STAGE);
        if data.is_none() && table.is_none() {
            continue;
        }
        // An absent variant 0 beside a path table reaches its filter as zero
        // bytes.
        let payload = data.map_or(&[][..], |chunk| chunk.bytes);
        let mut out = Records::default();
        let filtered = state.filter(
            base,
            payload,
            table.as_deref(),
            models,
            limits,
            (rounding, detail, foliage),
            &mut out,
        )?;
        if !filtered {
            missing.push(tag);
        }
        if filtered {
            written.push((chunk_id(base, DATA_VARIANT, BLOAT_STAGE), out.bytes));
        }
        if let Some(table) = table {
            written.push((chunk_id(base, PATH_TABLE_VARIANT, BLOAT_STAGE), table));
        }
    }
    let records: Vec<(ChunkId, &[u8])> = written
        .iter()
        .map(|(id, bytes)| (*id, bytes.as_slice()))
        .collect();
    let bytes = write_container(MAP_CONTAINER_TYPE, &records)?;
    Ok(BloatedMap {
        bytes,
        missing,
        missing_models: state.missing_models,
    })
}

/// What one map's filters hand the later ones: the map parameters' rect and
/// flags (zero when they were refused), and Eden's import of the terrain and
/// props just written.
struct FilterState {
    rect: WorldRect,
    flags: u32,
    terrain: Option<((u32, u32), Vec<f32>)>,
    /// The terrain filter's stage-2 output, for the zone scatter's gate.
    terrain_stage2: Option<Vec<u8>>,
    props: Option<props::PropsPath>,
    /// The props filter's stage-2 output and its path table's names, for
    /// the Sight filter.
    props_stage2: Option<(Vec<u8>, Vec<Vec<u16>>)>,
    /// The zones filter's output: the zones, their definitions and the
    /// model names the layers index.
    zones: Option<(zones::BuiltZones, Vec<crate::map::ZoneDef>, Vec<Vec<u16>>)>,
    missing_models: Vec<u32>,
}

impl Default for FilterState {
    fn default() -> Self {
        Self {
            rect: WorldRect {
                min_x: 0.0,
                min_y: 0.0,
                max_x: 0.0,
                max_y: 0.0,
            },
            flags: 0,
            terrain: None,
            terrain_stage2: None,
            props: None,
            props_stage2: None,
            zones: None,
            missing_models: Vec::new(),
        }
    }
}

impl FilterState {
    /// Runs `base`'s filter into `out`; `false` for a base not handled yet.
    #[allow(
        clippy::too_many_arguments,
        reason = "the filter's inputs, as the driver holds them"
    )]
    fn filter(
        &mut self,
        base: u32,
        payload: &[u8],
        table: Option<&[u8]>,
        models: &mut ModelSource<'_>,
        limits: &BloatLimits,
        (rounding, detail, foliage): (
            IntensityRounding,
            MapDetail,
            Option<&eden_foliage::FoliageTables>,
        ),
        out: &mut Records,
    ) -> Result<bool, MapBloatError> {
        match base {
            BASE_TERRAIN => {
                terrain::bloat_terrain(payload, self.rect, limits, rounding, out)?;
                // The later filters read the stage-2 import of what was just
                // written.
                self.terrain = path::terrain_heights(&out.bytes);
                self.terrain_stage2 = Some(out.bytes.clone());
            }
            BASE_PATH => {
                // The obstacle placement `(zones, 2, 1)`.
                let places = self.scatter(PATH_MIN_MIP, models, (rounding, detail, foliage))?;
                let places: Vec<path::Placement> = places
                    .iter()
                    .map(|p| path::Placement {
                        x: p.x,
                        y: p.y,
                        radius: p.radius,
                    })
                    .collect();
                let inputs = path::PathInputs {
                    rect: self.rect,
                    flags: self.flags,
                    terrain: self.terrain.take(),
                    props: self.props.as_ref(),
                    places: &places,
                };
                path::bloat_path(payload, &inputs, limits, rounding, out)?;
            }
            BASE_SIGHT => {
                // The sight placement `(zones, 1, 1)`.
                let places = self.scatter(SIGHT_MIN_MIP, models, (rounding, detail, foliage))?;
                let empty = Vec::new();
                let zone_names = self.zones.as_ref().map_or(&empty, |(_, _, names)| names);
                let inputs = sight::SightInputs {
                    rect: self.rect,
                    props: self
                        .props_stage2
                        .as_ref()
                        .map(|(bytes, _)| bytes.as_slice()),
                    prop_names: self.props_stage2.as_ref().map_or(&[][..], |(_, n)| n),
                    zones: &places,
                    zone_names,
                };
                sight::bloat_sight(payload, &inputs, models, &mut self.missing_models, out)?;
            }
            BASE_LOCATIONS => locations::bloat_locations(payload, out)?,
            BASE_PROPS => {
                self.props = Some(props::bloat_props(
                    payload,
                    table,
                    models,
                    limits,
                    rounding,
                    out,
                    &mut self.missing_models,
                )?);
                self.props_stage2 =
                    Some((out.bytes.clone(), table.map_or_default(props::table_names)));
            }
            BASE_ZONES => {
                let built = zones::bloat_zones(payload, self.rect, limits, out)?;
                // Read the output back for its definitions, and the path table
                // for the model names.
                let defs = crate::map::ZonesChunk::parse(&out.bytes).map_or_default(|c| c.defs);
                let names = table.map_or_default(props::table_names);
                self.zones = Some((built, defs, names));
            }
            BASE_MAP_PARAMETERS => {
                // The rect stays zero when the parameters are refused.
                if let Ok(parameters) = MapParameters::parse(payload) {
                    self.rect = parameters.rect;
                    self.flags = parameters.flags;
                }
                out.raw(payload);
            }
            _ if base == BASE_COLLISION || base == BASE_PATH_ENGINE || passes_through(base) => {
                out.raw(payload);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

impl FilterState {
    /// The zones' placement `(zones, min_mip, 1)` over the zones and terrain
    /// already written; none without zones.
    fn scatter(
        &mut self,
        min_mip: u32,
        models: &mut ModelSource<'_>,
        (rounding, detail, foliage): (
            IntensityRounding,
            MapDetail,
            Option<&eden_foliage::FoliageTables>,
        ),
    ) -> Result<Vec<scatter::ZonePlacement>, MapBloatError> {
        let Some((built, defs, names)) = &self.zones else {
            return Ok(Vec::new());
        };
        Ok(scatter::zone_placements(
            scatter::ScatterInputs {
                rect: self.rect,
                zones: built,
                defs,
                names,
                terrain: self
                    .terrain_stage2
                    .as_deref()
                    .and_then(|t| crate::map::TerrainChunk::parse(t).ok()),
                rounding,
                detail,
                tables: foliage,
                sea_clamp: self.flags & 1 != 0,
            },
            min_mip,
            models,
            &mut self.missing_models,
        )?)
    }
}

#[cfg(test)]
mod tests;
