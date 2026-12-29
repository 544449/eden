//! The zone scatter the path (and sight) filters ask for:
//! The zones' placement → the populate-all, run on the zones the zones filter
//! wrote. It is the foliage generator at the bloat's precision, with a placement
//! sink: one record per placed instance whose model has a collision radius.
//!
//! # Order
//!
//! The populate-all walks the min mip's chunk range in windows of the chunk
//! map's size (40 chunks at mip 2), each with its coarser windows (`(x0 >> 1) −
//! 1 .. (x1 + 1) >> 1`, clamped), and populates mips 4 down to the min, row by
//! row, then unloads them all. A chunk is recorded only the first time it is
//! populated (the sink's chunk set); the coarser-mip test reads whatever the
//! chunk map's ring holds, wrapped once, as the client does.
//!
//! # Precision
//!
//! | routine | where it rounds |
//! |---|---|
//! | the chunk map initialise | `rect / cell` one `f64` division, an `f32` store, float-to-int |
//! | the partition create | `1/1536` stored `f32`; `(max − min) · inv` one store, float-to-unsigned |
//! | the partition update | `(a − b) · inv` one store, `Floor`/`Ceil` unsigned |
//! | the import | `place` → float-to-int |
//!
//! The `place` and `ground` modules carry their own tables.
//!
//! # The parser questions
//!
//! - **Minimum valid input:** the zones the zones filter wrote; none places
//!   nothing.
//! - **Maximum allocation:** the chunk maps (`W²` slots per mip, at most
//!   48² at the default size), the partition (`< 256²` cells, the client's
//!   assert), and one record per placed prop — at most five per chunk per
//!   mip over the map rect.
//! - **Truncation, unknown version, invalid offset:** the inputs are the
//!   filters' own output. Every client assert the walk can reach is a typed
//!   [`ScatterError`]; a ring read past the chunk table (client memory) too.

use std::collections::{HashMap, HashSet};

use thiserror::Error;

use super::props::ModelSource;
use super::zones::{BuiltZone, BuiltZones};
use super::{IntensityRounding, MapDetail, model_collision::ModelCollision};
use crate::animation::merge::file_id_from_name;
use crate::map::{TerrainChunk, WorldRect, ZoneDef, ZoneLayer};

mod altitude;
mod ground;
mod place;

use ground::Ground;

/// The coarsest mip.
const MAX_MIP: u32 = 4;
/// Mip levels.
const MIPS: usize = 5;
/// The chunk map initialise's per-mip draw distance.
const WINDOW_DIST: [u32; MIPS] = [1920, 4416, 7296, 12288, 15360];
/// Its per-mip chunk size.
const WINDOW_CELL: [u32; MIPS] = [96, 192, 384, 768, 1536];
/// Its per-mip padding.
const WINDOW_PAD: [u32; MIPS] = [4, 1, 1, 1, 1];
/// The chunk maps' size factor: 1, or 2 under "maximum detail"
/// ([`MapDetail`]).
///
/// The bloat runs in the client that downloaded the map, under that player's preference. Retail
/// 380794 and 380822 were written with 2.
const fn window_scale(detail: MapDetail) -> u32 {
    match detail {
        MapDetail::Normal => 1,
        MapDetail::Maximum => 2,
    }
}
/// Mip 0's draw distance per size step when the size exceeds 1 (`0xF00`).
const WINDOW_DIST_MIP0_WIDE: u32 = 0xF00;
/// The window is the distance on both sides of the viewer.
const WINDOW_SIDES: u32 = 2;
/// The partition keeps cell rects in bytes.
const PARTITION_BYTE: u32 = 0xFF;
/// Bits per bitmap cell, and the mask of one.
const BITMAP_BITS: u32 = 2;
/// See [`BITMAP_BITS`].
const BITMAP_CELL_MASK: u8 = 3;
/// A bitmap byte's first (highest) cell's shift.
const BITMAP_FIRST_SHIFT: u32 = 6;
/// Bitmap cells per byte, as a shift.
const BITMAP_BYTE_SHIFT: u32 = 2;
/// The cell index within a byte.
const BITMAP_CELL_IN_BYTE: u32 = 3;
/// A chunk at mip 0 is this many world units.
const CHUNK_UNIT: f32 = 96.0;
/// The partition's cell, in chunks at mip 0 (the zone manager creates it with
/// 16).
const PARTITION_TILES: u32 = 16;
/// The partition's per-axis cap (asserted).
const PARTITION_MAX_DIM: u32 = 256;
/// The import drops a zone of more vertices.
const MAX_ZONE_VERTICES: usize = 100;
/// The collision-cylinder kind whose radius is the zone model's.
const ZONE_RADIUS_KIND: u32 = 1;
/// Bitmap cell states (2 bits).
const CELL_PARTIAL: u8 = 1;
/// See [`CELL_PARTIAL`].
const CELL_INSIDE: u8 = 3;
/// The zone/chunk intersect: the zone covers the whole chunk.
const CLASS_CONTAINS: u32 = 3;
/// The zone/chunk intersect: the zone touches the chunk.
const CLASS_TOUCHES: u32 = 1;

/// Why the scatter stopped where the client asserts (or reads memory it
/// does not own).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
#[non_exhaustive]
pub enum ScatterError {
    /// A zone names a definition id the import has none for, or a zone with no
    /// definition reached a chunk.
    #[error("zone definition {id} is missing")]
    NoDefinition {
        /// The id.
        id: u32,
    },
    /// The partition is 256 or more cells wide or high (a client
    /// assertion).
    #[error("the zone partition is too large")]
    Partition,
    /// A float-to-unsigned conversion's argument is out of the client's
    /// asserted range.
    #[error("a float-to-unsigned conversion asserts")]
    Conversion,
    /// A coverage bitmap read lies outside the bitmaps (a client assertion).
    #[error("a zone bitmap read lies outside the bitmaps")]
    Bitmap,
    /// A layer's distribution is not 0..=4 (the client asserts).
    #[error("a zone layer's distribution {0} asserts")]
    Distribution(u8),
    /// A layer with no models was asked for one.
    #[error("a zone layer has no models")]
    NoModels,
    /// The placement footprint is inverted (a client assertion).
    #[error("a placement footprint is inverted")]
    Footprint,
    /// A terrain tile type past the tile table (a client assertion).
    #[error("a terrain tile type is past its table")]
    TileType,
    /// The scatter needs the terrain and it did not import.
    #[error("the zone scatter needs the terrain")]
    NoTerrain,
    /// A chunk-map read past its table: the client reads memory it does not
    /// own.
    #[error("a chunk map read lies outside its table")]
    Ring,
}

/// One placement: what the path and sight filters read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ZonePlacement {
    /// The model, as its index in the zones path table's names.
    pub name: usize,
    /// The position.
    pub x: f32,
    /// See [`ZonePlacement::x`].
    pub y: f32,
    /// The terrain altitude (the terrain's undecimated altitude query, radius 1), or
    /// the zone's `place` for a model flagged `0x40`.
    pub z: f32,
    /// The second orientation vector.
    pub b: [f32; 3],
    /// The model's layer flags: `0x4` / `0x20` lean `b` onto the ground.
    pub flags: u32,
    /// The scale times the model's collision radius.
    pub radius: f32,
    /// The scale.
    pub scale: f32,
}

/// What the scatter imports.
pub(super) struct ScatterInputs<'a> {
    /// The map rect.
    pub rect: WorldRect,
    /// The zones the zones filter wrote.
    pub zones: &'a BuiltZones,
    /// Its zone definitions (stage-2 tag 1).
    pub defs: &'a [ZoneDef],
    /// The zones path table's names (variant 1), which the layers' models
    /// index.
    pub names: &'a [Vec<u16>],
    /// The terrain the terrain filter wrote.
    pub terrain: Option<TerrainChunk<'a>>,
    /// The map's float-to-int generation.
    pub rounding: IntensityRounding,
    /// The writer's map detail preference (the window walk's size).
    pub detail: MapDetail,
    /// The client's noise and jitter tables, found in its
    /// executable; `None` places nothing (the scatter is off).
    pub tables: Option<&'a eden_foliage::FoliageTables>,
    /// The terrain's sea clamp (`MapParameters` flags bit 0): a positive
    /// altitude on such a map reads as 0.
    pub sea_clamp: bool,
}

/// `f64` stored as `f32`.
#[allow(clippy::cast_possible_truncation, reason = "the client stores an f32")]
const fn store(v: f64) -> f32 {
    v as f32
}

/// The client's float-to-int under the map's generation; `i32::MIN` out
/// of range.
fn round_i32(v: f32, rounding: IntensityRounding) -> i32 {
    #[allow(clippy::cast_possible_truncation, reason = "integral, in range")]
    let i = super::props::round_to_int(v, rounding) as i32;
    i
}

/// The client's float-to-unsigned: defined for `v >= -0.5` only.
fn round_u32(v: f32, rounding: IntensityRounding) -> Result<u32, ScatterError> {
    if v.partial_cmp(&-0.5)
        .is_none_or(|o| o == std::cmp::Ordering::Less)
    {
        return Err(ScatterError::Conversion);
    }
    #[allow(
        clippy::cast_sign_loss,
        reason = "the low word, as the client takes it"
    )]
    let u = round_i32(v, rounding) as u32;
    Ok(u)
}

/// The client's float-to-unsigned floor: defined for `v >= 0` only.
fn floor_u32(v: f32) -> Result<u32, ScatterError> {
    if v >= 0.0 {
        Ok(eden_compat::table_math::f32_to_u32_floor(v))
    } else {
        Err(ScatterError::Conversion)
    }
}

/// The client's float-to-unsigned ceil: defined for `v > -1` only.
fn ceil_u32(v: f32) -> Result<u32, ScatterError> {
    if v > -1.0 {
        Ok(eden_compat::table_math::f32_to_u32_ceil(v))
    } else {
        Err(ScatterError::Conversion)
    }
}

/// A chunk's side at mip `m` (`(float)(1 << m) · 96`, exact).
fn chunk_size(m: u32) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "a power of two at most 16")]
    let k = (1_u32 << m) as f32;
    k * CHUNK_UNIT
}

/// One placed prop as a chunk map holds it:
/// what the coarser-mip test reads.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ChunkProp {
    x: f32,
    y: f32,
    /// The layer's exclusion.
    exclusion: f32,
}

/// One chunk slot: its props in placement order and the slots they took.
#[derive(Clone, Debug, Default)]
struct ChunkSlot {
    props: Vec<ChunkProp>,
    mask: u8,
}

/// The chunk map: the chunk range over the map, the window (ring) size and
/// origin, and the ring.
struct ChunkMap {
    range: [i32; 4],
    w: u32,
    h: u32,
    origin: [i32; 2],
    slots: Vec<Option<ChunkSlot>>,
}

impl ChunkMap {
    /// The chunk map initialise, at the size factor `scale`
    /// ([`window_scale`]).
    fn new(rect: WorldRect, m: u32, rounding: IntensityRounding, scale: u32) -> Self {
        let i = usize::try_from(m).unwrap_or(0);
        let dist = if m == 0 && scale > 1 {
            scale.saturating_mul(WINDOW_DIST_MIP0_WIDE)
        } else {
            WINDOW_DIST
                .get(i)
                .copied()
                .unwrap_or(0)
                .saturating_mul(scale)
        };
        let cell = WINDOW_CELL.get(i).copied().unwrap_or(1).max(1);
        let pad = WINDOW_PAD.get(i).copied().unwrap_or(0);
        // The client's unsigned division, truncating.
        let w = dist
            .checked_div(cell)
            .unwrap_or(0)
            .saturating_add(pad)
            .saturating_mul(WINDOW_SIDES);
        let c = f64::from(chunk_size(m));
        let at = |v: f32| round_i32(store(f64::from(v) / c), rounding);
        Self {
            range: [
                at(rect.min_x),
                at(rect.min_y),
                at(rect.max_x),
                at(rect.max_y),
            ],
            w,
            h: w,
            origin: [0, 0],
            slots: vec![None; usize::try_from(w.saturating_mul(w)).unwrap_or(0)],
        }
    }

    /// The ring slot of chunk `c`: offsets from the window
    /// origin, each wrapped once; `None` past the table.
    fn slot(&self, c: [i32; 2]) -> Option<usize> {
        #[allow(clippy::cast_sign_loss, reason = "the client's unsigned offsets")]
        let mut u = c[0].wrapping_sub(self.origin[0]) as u32;
        #[allow(clippy::cast_sign_loss, reason = "the client's unsigned offsets")]
        let mut v = c[1].wrapping_sub(self.origin[1]) as u32;
        if self.w <= u {
            u = u.wrapping_sub(self.w);
        }
        if self.h <= v {
            v = v.wrapping_sub(self.h);
        }
        let at = self.w.checked_mul(v)?.checked_add(u)?;
        let at = usize::try_from(at).ok()?;
        (at < self.slots.len()).then_some(at)
    }

    /// What the ring holds for chunk `c`.
    fn props(&self, c: [i32; 2]) -> Result<Option<&ChunkSlot>, ScatterError> {
        let at = self.slot(c).ok_or(ScatterError::Ring)?;
        Ok(self.slots.get(at).and_then(Option::as_ref))
    }
}

/// The zone partition over the map rect in 1536-unit cells: each cell's zones
/// in insertion order.
struct Partition {
    rect: WorldRect,
    inv: f32,
    dims: [u32; 2],
    cells: Vec<Vec<usize>>,
}

impl Partition {
    /// The partition create.
    fn new(rect: WorldRect, rounding: IntensityRounding) -> Result<Self, ScatterError> {
        #[allow(clippy::cast_precision_loss, reason = "16, exact")]
        let cell = PARTITION_TILES as f32 * CHUNK_UNIT;
        let inv = store(1.0 / f64::from(cell));
        let span = |a: f32, b: f32| store((f64::from(a) - f64::from(b)) * f64::from(inv));
        let dx = round_u32(span(rect.max_x, rect.min_x), rounding)?;
        let dy = round_u32(span(rect.max_y, rect.min_y), rounding)?;
        if dx >= PARTITION_MAX_DIM || dy >= PARTITION_MAX_DIM {
            return Err(ScatterError::Partition);
        }
        let n = usize::try_from(dx.saturating_mul(dy)).unwrap_or(0);
        Ok(Self {
            rect,
            inv,
            dims: [dx, dy],
            cells: vec![Vec::new(); n],
        })
    }

    /// The partition update of a new zone: its bounds
    /// clamped to the map; the cells `floor .. ceil`, rows from the top.
    fn insert(&mut self, zone: usize, b: [f32; 4]) -> Result<(), ScatterError> {
        let r = self.rect;
        let x0 = if b[0] < r.min_x { r.min_x } else { b[0] };
        let y0 = if b[1] < r.min_y { r.min_y } else { b[1] };
        let x1 = if r.max_x < b[2] { r.max_x } else { b[2] };
        let y1 = if r.max_y < b[3] { r.max_y } else { b[3] };
        if x1 <= x0 || y1 <= y0 {
            return Ok(());
        }
        let inv = f64::from(self.inv);
        let q = |a: f32, b: f32| store((f64::from(a) - f64::from(b)) * inv);
        let cy1 = ceil_u32(q(r.max_y, y0))?;
        let cx1 = ceil_u32(q(x1, r.min_x))?;
        let cy0 = floor_u32(q(r.max_y, y1))?;
        let cx0 = floor_u32(q(x0, r.min_x))?;
        let byte = |v: u32| v & PARTITION_BYTE;
        for y in byte(cy0)..byte(cy1) {
            for x in byte(cx0)..byte(cx1) {
                let at = y.checked_mul(self.dims[0]).and_then(|v| v.checked_add(x));
                if let Some(list) = at
                    .and_then(|a| usize::try_from(a).ok())
                    .and_then(|a| self.cells.get_mut(a))
                {
                    list.push(zone);
                }
            }
        }
        Ok(())
    }

    /// One cell's zones in order, the cell clamped to the grid.
    fn query(&self, ux: u32, uy: u32) -> &[usize] {
        let x1 = ux.wrapping_add(1).min(self.dims[0]);
        let y1 = uy.wrapping_add(1).min(self.dims[1]);
        if ux < x1 && uy < y1 {
            let at = uy.saturating_mul(self.dims[0]).saturating_add(ux);
            usize::try_from(at)
                .ok()
                .and_then(|a| self.cells.get(a))
                .map_or(&[], Vec::as_slice)
        } else {
            &[]
        }
    }
}

/// One imported zone.
struct Zone<'a> {
    built: &'a BuiltZone,
    /// Its definition, by position in [`ScatterInputs::defs`].
    def: Option<usize>,
    /// The placement value rounded to the nearest whole number.
    place: f32,
}

/// Everything the chunk populate reads: the zones, the partition, the bitmaps,
/// the definitions, the terrain gate and the zone models' radii.
struct World<'a, 'm> {
    zones: Vec<Zone<'a>>,
    /// The record's `z` (the Sight filter).
    altitude: Altitude,
    partition: Partition,
    bitmap: &'a [u8],
    defs: &'a [ZoneDef],
    names: &'a [Vec<u16>],
    ground: Ground<'a>,
    rounding: IntensityRounding,
    models: &'m mut ModelSource<'m>,
    radii: HashMap<u32, f32>,
    missing: &'m mut Vec<u32>,
    /// The noise and jitter tables ([`ScatterInputs::tables`]).
    tables: &'a eden_foliage::FoliageTables,
}

/// The terrain as the undecimated altitude query reads it: the
/// bordered height grid over the map rect, queried by [`altitude`].
struct Altitude {
    heights: Vec<f32>,
    columns: u32,
    rows: u32,
    rect: [f32; 4],
    sea_clamp: bool,
}

impl Altitude {
    fn new(t: &TerrainChunk<'_>, rect: WorldRect, sea_clamp: bool) -> Self {
        let columns = t.dim_x.get().saturating_add(1);
        let rows = t.dim_y.get().saturating_add(1);
        let mut heights = Vec::new();
        for y in 0..rows {
            for x in 0..columns {
                heights.push(t.height_bordered(x, y).unwrap_or(0.0));
            }
        }
        Self {
            heights,
            columns,
            rows,
            rect: [rect.min_x, rect.min_y, rect.max_x, rect.max_y],
            sea_clamp,
        }
    }

    /// The altitude at `p` with the record's radius (`0`, raised to 1); `0`
    /// where the query finds no ground, as the client stores. The bloat's
    /// `f64` form ([`altitude`]), not the game thread's.
    fn at(&self, p: [f32; 2]) -> f32 {
        if self.columns == 0 || self.rows == 0 || !self.rect.iter().all(|v| v.is_finite()) {
            return 0.0;
        }
        altitude::altitude(
            &altitude::Grid {
                heights: &self.heights,
                columns: self.columns,
                rows: self.rows,
                rect: self.rect,
                sea_clamp: self.sea_clamp,
            },
            p,
        )
    }
}

/// The zone/chunk intersect: the zone's 2-bit bitmap (at
/// `offset` in `bitmap`, cell rect `rect`) over the chunk's 192-unit cells:
/// 1 as soon as a partial cell is met, 3 when every met cell is inside and
/// the chunk lies wholly in the bitmap, 1 when some are, else 0. A chunk
/// `c` of mip `m` spans cells `c / 2` (mip 0: half a cell) or
/// `c · 2^(m-1) ..+ 2^(m-1)`. Reads only the cells the chunk overlaps; no
/// allocation.
///
/// # Errors
///
/// [`ScatterError::Bitmap`] when a read lies outside `bitmap`.
#[allow(
    clippy::many_single_char_names,
    reason = "the client's chunk c, mip m and rect corners"
)]
pub fn intersects(
    bitmap: &[u8],
    offset: u32,
    rect: [i32; 4],
    m: u32,
    c: [i32; 2],
) -> Result<u32, ScatterError> {
    let (k0x, k0y, k1x, k1y) = if m == 0 {
        let (x, y) = (c[0].wrapping_div(2), c[1].wrapping_div(2));
        (x, y, x.wrapping_add(1), y.wrapping_add(1))
    } else {
        let k = 1_i32.checked_shl(m.saturating_sub(1)).unwrap_or(0);
        let (x, y) = (c[0].wrapping_mul(k), c[1].wrapping_mul(k));
        (x, y, x.wrapping_add(k), y.wrapping_add(k))
    };
    let [rx0, ry0, rx1, ry1] = rect;
    let y1 = if k1y < ry1 { k1y } else { ry1 };
    let x1 = if k1x < rx1 { k1x } else { rx1 };
    let y0 = if ry0 < k0y { k0y } else { ry0 };
    let x0 = if rx0 < k0x { k0x } else { rx0 };
    if !(x0 < x1 && y0 < y1) {
        return Ok(0);
    }
    let offset = usize::try_from(offset).map_err(|_| ScatterError::Bitmap)?;
    if offset >= bitmap.len() {
        return Err(ScatterError::Bitmap);
    }
    #[allow(clippy::cast_sign_loss, reason = "the client's unsigned index")]
    let width = rx1.wrapping_sub(rx0) as u32;
    #[allow(clippy::cast_sign_loss, reason = "the client's unsigned index")]
    let first = (y0.wrapping_sub(ry0) as u32)
        .wrapping_mul(width)
        .wrapping_add(x0.wrapping_sub(rx0) as u32);
    let row_bytes = usize::try_from(width >> BITMAP_BYTE_SHIFT).unwrap_or(0);
    let mut row = offset.saturating_add(usize::try_from(first >> BITMAP_BYTE_SHIFT).unwrap_or(0));
    let shift0 = BITMAP_CELL_IN_BYTE
        .wrapping_sub(first & BITMAP_CELL_IN_BYTE)
        .wrapping_mul(BITMAP_BITS);
    let mut inside = false;
    for _ in y0..y1 {
        let (mut at, mut shift) = (row, shift0);
        for _ in x0..x1 {
            let byte = *bitmap.get(at).ok_or(ScatterError::Bitmap)?;
            match (byte >> shift) & BITMAP_CELL_MASK {
                CELL_PARTIAL => return Ok(CLASS_TOUCHES),
                CELL_INSIDE => inside = true,
                _ => {}
            }
            if shift == 0 {
                shift = BITMAP_FIRST_SHIFT;
                at = at.saturating_add(1);
            } else {
                shift = shift.saturating_sub(BITMAP_BITS);
            }
        }
        row = row.saturating_add(row_bytes);
    }
    Ok(if !inside {
        0
    } else if x0 == k0x && y0 == k0y && x1 == k1x && y1 == k1y {
        CLASS_CONTAINS
    } else {
        CLASS_TOUCHES
    })
}

impl World<'_, '_> {
    /// The zone model's collision radius: the last
    /// kind-1 cylinder's, 0 when the model has none or does not open.
    fn model_radius(&mut self, layer: &ZoneLayer, model: usize) -> f32 {
        let at = usize::try_from(layer.model_name_base)
            .unwrap_or(usize::MAX)
            .saturating_add(model);
        let Some(id) = self.names.get(at).and_then(|n| file_id_from_name(n)) else {
            return 0.0;
        };
        if let Some(&r) = self.radii.get(&id) {
            return r;
        }
        let collision = (self.models)(id).unwrap_or_else(|| {
            self.missing.push(id);
            ModelCollision::default()
        });
        let r = collision
            .cylinders
            .iter()
            .rfind(|c| c.kind == ZONE_RADIUS_KIND)
            .map_or(0.0, |c| c.radius);
        self.radii.insert(id, r);
        r
    }
}

/// The scatter's state across the populate-all: the chunk maps, the chunks
/// already recorded, the records.
struct Populate {
    maps: Vec<ChunkMap>,
    recorded: HashSet<(u32, i32, i32)>,
    out: Vec<ZonePlacement>,
}

/// The zones' placement `(zones, min_mip, 1)`: every placement of mips 4 down to
/// `min_mip` whose model has a collision radius, in the client's order.
/// Models are served by `models`; ids it cannot serve go to `missing` and
/// read as no radius.
///
/// # Errors
///
/// Any [`ScatterError`].
pub(super) fn zone_placements<'m>(
    inputs: ScatterInputs<'_>,
    min_mip: u32,
    models: &'m mut ModelSource<'m>,
    missing: &'m mut Vec<u32>,
) -> Result<Vec<ZonePlacement>, ScatterError> {
    let Some(tables) = inputs.tables else {
        return Ok(Vec::new());
    };
    let rect = inputs.rect;
    let terrain = inputs.terrain.ok_or(ScatterError::NoTerrain)?;
    let mut partition = Partition::new(rect, inputs.rounding)?;
    let mut zones = Vec::new();
    for built in &inputs.zones.zones {
        if built.vertices.len() > MAX_ZONE_VERTICES {
            continue;
        }
        let def = if built.def == 0 {
            None
        } else {
            Some(
                inputs
                    .defs
                    .iter()
                    .position(|d| d.id == built.def)
                    .ok_or(ScatterError::NoDefinition { id: built.def })?,
            )
        };
        let index = zones.len();
        zones.push(Zone {
            built,
            def,
            place: super::props::round_to_int(built.place, inputs.rounding),
        });
        partition.insert(index, bounds(&built.vertices))?;
    }
    let mut world = World {
        zones,
        partition,
        bitmap: &inputs.zones.bitmap,
        defs: inputs.defs,
        names: inputs.names,
        altitude: Altitude::new(&terrain, rect, inputs.sea_clamp),
        ground: Ground::new(terrain, rect),
        rounding: inputs.rounding,
        models,
        radii: HashMap::new(),
        missing,
        tables,
    };
    let min_mip = min_mip.min(MAX_MIP);
    let mut pop = Populate {
        maps: (0..=MAX_MIP)
            .map(|m| ChunkMap::new(rect, m, inputs.rounding, window_scale(inputs.detail)))
            .collect(),
        recorded: HashSet::new(),
        out: Vec::new(),
    };
    populate_all(&mut world, &mut pop, min_mip)?;
    Ok(pop.out)
}

/// The zone place's bounds of a zone's vertices.
fn bounds(v: &[[f32; 2]]) -> [f32; 4] {
    let [x, y] = v.first().copied().unwrap_or_default();
    let mut b = [x, y, x, y];
    for &[x, y] in v.iter().skip(1) {
        if y <= b[1] {
            b[1] = y;
        }
        if b[3] <= y {
            b[3] = y;
        }
        if b[2] <= x {
            b[2] = x;
        }
        if x <= b[0] {
            b[0] = x;
        }
    }
    b
}

/// The populate-all: the min mip's range in windows; per window
/// the coarser windows, then mips 4 down to the min populated, then all
/// unloaded.
#[allow(
    clippy::many_single_char_names,
    reason = "the client's window x, y, w, h and mip m"
)]
fn populate_all(
    world: &mut World<'_, '_>,
    pop: &mut Populate,
    lo: u32,
) -> Result<(), ScatterError> {
    let lo_i = usize::try_from(lo).unwrap_or(0);
    let Some((range, w, h)) = pop.maps.get(lo_i).map(|m| (m.range, m.w, m.h)) else {
        return Ok(());
    };
    let (w, h) = (
        i32::try_from(w).unwrap_or(i32::MAX),
        i32::try_from(h).unwrap_or(i32::MAX),
    );
    let [rx0, ry0, rx1, ry1] = range;
    let mut y = ry0;
    while y < ry1 {
        let mut x = rx0;
        while x < rx1 {
            let mut windows = [[0_i32; 4]; MIPS];
            let mut window = clamp_window([x, y, x.saturating_add(w), y.saturating_add(h)], range);
            if let Some(slot) = windows.get_mut(lo_i) {
                *slot = window;
            }
            for m in lo_i.saturating_add(1)..MIPS {
                let r = pop.maps.get(m).map_or([0; 4], |c| c.range);
                let [px0, py0, px1, py1] = window;
                window = clamp_window(
                    [
                        (px0 >> 1).wrapping_sub(1),
                        (py0 >> 1).wrapping_sub(1),
                        px1.wrapping_add(1) >> 1,
                        py1.wrapping_add(1) >> 1,
                    ],
                    r,
                );
                if let Some(slot) = windows.get_mut(m) {
                    *slot = window;
                }
            }
            for (m, &[sx0, sy0, sx1, sy1]) in windows.iter().enumerate().skip(lo_i).rev() {
                if let Some(map) = pop.maps.get_mut(m) {
                    map.origin = [sx0, sy0];
                }
                let mip = u32::try_from(m).unwrap_or(MAX_MIP);
                for cy in sy0..sy1 {
                    for cx in sx0..sx1 {
                        populate_chunk(world, pop, mip, [cx, cy])?;
                    }
                }
            }
            for map in pop.maps.iter_mut().skip(lo_i) {
                map.slots.iter_mut().for_each(|s| *s = None);
            }
            x = x.saturating_add(w);
        }
        y = y.saturating_add(h);
    }
    Ok(())
}

/// A window `[x0, y0, x1, y1]` clamped into the chunk range `r`
/// (the populate-all's `<=` compares).
fn clamp_window([x0, y0, x1, y1]: [i32; 4], [r0, r1, r2, r3]: [i32; 4]) -> [i32; 4] {
    [
        if x0 <= r0 { r0 } else { x0 },
        if y0 <= r1 { r1 } else { y0 },
        if r2 <= x1 { r2 } else { x1 },
        if r3 <= y1 { r3 } else { y1 },
    ]
}

/// The chunk populate: the zones of the chunk's partition cell
/// that the zone/chunk intersect, each with its definition's layers of this
/// mip, placed by the prop placement.
fn populate_chunk(
    world: &mut World<'_, '_>,
    pop: &mut Populate,
    m: u32,
    c: [i32; 2],
) -> Result<(), ScatterError> {
    let mi = usize::try_from(m).unwrap_or(0);
    let range = pop.maps.get(mi).map_or([0; 4], |map| map.range);
    let shift = MAX_MIP.saturating_sub(m);
    #[allow(clippy::cast_sign_loss, reason = "the client's unsigned cell index")]
    let ux = (c[0].wrapping_sub(range[0]) as u32) >> shift;
    #[allow(clippy::cast_sign_loss, reason = "the client's unsigned cell index")]
    let uy = (range[3].wrapping_sub(c[1]).wrapping_sub(1) as u32) >> shift;
    let mut entries = Vec::new();
    for &zi in world.partition.query(ux, uy) {
        let Some(zone) = world.zones.get(zi) else {
            continue;
        };
        let class = intersects(
            world.bitmap,
            zone.built.mask_offset,
            zone.built.mask_rect,
            m,
            c,
        )?;
        if class == 0 {
            continue;
        }
        let def = zone
            .def
            .and_then(|d| world.defs.get(d))
            .ok_or(ScatterError::NoDefinition { id: zone.built.def })?;
        for layer in &def.layers {
            if u32::from(layer.mip()) == m {
                entries.push(place::Entry {
                    zone: zi,
                    layer,
                    class,
                });
            }
        }
    }
    if entries.is_empty() {
        return Ok(());
    }
    let first = pop.recorded.insert((m, c[0], c[1]));
    let slot = place::place_props(world, pop, m, c, &entries, first)?;
    if !slot.props.is_empty() {
        let map = pop.maps.get_mut(mi).ok_or(ScatterError::Ring)?;
        let at = map.slot(c).ok_or(ScatterError::Ring)?;
        if let Some(s) = map.slots.get_mut(at) {
            *s = Some(slot);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
