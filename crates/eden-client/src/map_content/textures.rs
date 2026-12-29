//! One map's terrain **texturing** inputs, as owned plain data a renderer can
//! turn into a tile array and per-vertex UVs.
//!
//! [`crate::map_content::geometry`] is the sibling that loads the *shape* — the
//! heightfield and its placement — and this module is built to its shape:
//! **total, one outcome per subject, and no failure that is not a reported
//! outcome.** A map that will not fetch, a container with no texture table, a
//! tile type with no texture id, a texture that will not decode — each is a
//! counted state in [`SurfaceOutcome`] and a [`MapSurface`] that textures
//! nothing. Nothing here can fault the process and nothing here invents a
//! texture.
//!
//! # Why this is a separate module from `map_content::geometry`
//!
//! The two halves fail independently and cost two different orders of
//! magnitude. A heightfield is one chunk and about 30 ms; the textures are
//! **one fetch and one ATEX decode per tile type**, measured at 13–100 ms and
//! 3–21 MiB of RGBA across eight retail maps. A caller that wants a shape and
//! not a picture must not pay for the second, and a caller whose textures all
//! refused still has a map to draw.
//!
//! # The seam, and why the renderer is handed bytes and counts
//!
//! `eden-render` owns `TerrainTextureLayout`, `TerrainSurface` and the tile
//! array, and **`eden-client` may not name `eden-render`** — the dependency
//! runs the other way. So this module stops at plain data: two per-cell byte
//! grids, two per-tile-type tables, and a decoded mip chain per tile. The
//! composition root joins them, exactly as it already joins
//! [`crate::map_content::geometry`]'s heights to `HeightGrid` and `GridPlacement`
//! without either crate naming the other's types.
//!
//! # What this is deliberately not
//!
//! It does not resolve variations, choose quadrants, order layers or blend
//! anything. Those are the renderer's, and [`MapSurface::variations`] carries
//! the file's **raw** codes for that reason — see its docs, because the
//! difference is a defect that would freeze almost every cell onto one
//! quadrant while looking entirely plausible.

use std::sync::Arc;

use eden_assets::map::{ChunkTag, MapChunks, MapParameters, TerrainChunk, TerrainTextureTable};
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP, TextureFormat, expand_into};
use eden_store::AssetSource;

use crate::geometry::{GeometryError, fetch};

/// The largest tile texture this module will decode, per side.
///
/// Retail's tile textures are 256x256 and `eden_render::terrain::pass`'s tile
/// array is built for that extent, so anything else is refused as
/// [`TileFault::WrongExtent`] rather than scaled. **A cap and a contract at
/// once**: it bounds the allocation below and it states the one shape the
/// renderer can bind.
pub const TILE_SIDE: u32 = 256;

/// Bytes per texel in a decoded level: `R`, `G`, `B`, `A`.
const CHANNELS: u64 = 4;

/// The largest decoded mip chain one tile can produce, in bytes.
///
/// `256*256*4` for level 0 and a quarter of the previous for each level after
/// it, which converges below `4/3` of level 0. Rounded up to twice level 0,
/// which is the bound stated rather than the sum computed: a file declaring
/// more levels than its dimensions imply is stopped by this, not by arithmetic
/// on numbers it supplied.
const MAX_TILE_BYTES: u64 = 2 * (TILE_SIDE as u64) * (TILE_SIDE as u64) * CHANNELS;

/// Why one tile type has no texture.
///
/// **Five causes, kept apart**, for [`crate::map_content::geometry`]'s reason: each is a
/// different thing to go and look at, and collapsing them into *"the texture
/// failed"* sends the reader to the wrong place. The counts live in
/// [`SurfaceOutcome`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TileFault {
    /// The texture table names no file for this tile type.
    ///
    /// A table shorter than the tile-type count, which
    /// `TerrainTextureTable::texture_for` reports rather than indexing past.
    NoTextureId,
    /// The store would not answer for that file id.
    Fetch,
    /// The bytes came back and are not an ATEX image.
    NotAtex,
    /// It is an ATEX image and not [`TILE_SIDE`] square.
    ///
    /// Refused rather than scaled: the renderer's array binds one extent, and
    /// a scaled tile would be a texture Eden invented.
    WrongExtent,
    /// A mip level would not decode or would not expand to RGBA.
    Level,
}

impl TileFault {
    /// Every cause, for a report that lists them all including the zeroes.
    ///
    /// **A count that reads zero is evidence; a state nobody built is not** —
    /// which is why a caller iterates this rather than printing only what
    /// occurred.
    pub const ALL: [Self; 5] = [
        Self::NoTextureId,
        Self::Fetch,
        Self::NotAtex,
        Self::WrongExtent,
        Self::Level,
    ];

    /// A short word for a log line or a panel.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoTextureId => "no texture id",
            Self::Fetch => "fetch failed",
            Self::NotAtex => "not an ATEX image",
            Self::WrongExtent => "not 256x256",
            Self::Level => "a mip level would not decode",
        }
    }
}

/// One tile texture's decoded mip chain, level 0 first.
#[derive(Debug, Clone)]
pub struct TileTexture {
    file_id: u32,
    /// RGBA8: filled at decode for a tile in any other format, and on the
    /// first [`Self::levels`] for a `DXT3` one.
    levels: std::sync::OnceLock<Vec<Vec<u8>>>,
    /// A `DXT3` tile's own block levels, which the GPU takes as `BC2`, as the client draws them.
    /// Retail tiles are `DXT3`.
    dxt3: Option<Vec<Vec<u8>>>,
}

/// Equal levels, whether or not a `DXT3` tile has expanded them yet.
impl PartialEq for TileTexture {
    fn eq(&self, other: &Self) -> bool {
        self.file_id == other.file_id
            && self.dxt3 == other.dxt3
            && (self.dxt3.is_some() || self.levels() == other.levels())
    }
}

impl Eq for TileTexture {}

impl TileTexture {
    /// The archive file this came from.
    #[must_use]
    pub const fn file_id(&self) -> u32 {
        self.file_id
    }

    /// The mip chain, level 0 first, each `width * height * 4` bytes. A
    /// `DXT3` tile expands on the first call, as decode used to.
    #[must_use]
    pub fn levels(&self) -> &[Vec<u8>] {
        self.levels.get_or_init(|| {
            self.dxt3
                .iter()
                .flatten()
                .zip(0_u8..)
                .map(|(blocks, level)| {
                    let side = TILE_SIDE.checked_shr(u32::from(level)).unwrap_or(0).max(1);
                    let len = usize::try_from(
                        u64::from(side)
                            .saturating_mul(u64::from(side))
                            .saturating_mul(CHANNELS),
                    )
                    .unwrap_or(0);
                    let mut rgba = vec![0_u8; len];
                    if expand_into(TextureFormat::Dxt3, side, side, blocks, &mut rgba).is_err() {
                        tracing::warn!(
                            file_id = self.file_id,
                            level,
                            "tile level would not expand; its CPU readers see transparent black"
                        );
                    }
                    rgba
                })
                .collect()
        })
    }

    /// A `DXT3` tile's block levels, level 0 first; `None` for any other
    /// format.
    #[must_use]
    pub fn dxt3_levels(&self) -> Option<&[Vec<u8>]> {
        self.dxt3.as_deref()
    }
}

/// What happened to one map's texturing, drawn or not.
///
/// Every field is a scalar or a small array, so the composition root can log
/// and draw it without naming anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceOutcome {
    /// The archive file id asked for.
    pub file_id: u32,
    /// Tile types the map authored — the length of both per-tile-type tables.
    pub tile_types: usize,
    /// Tile types whose texture decoded.
    pub decoded: u32,
    /// One count per [`TileFault`], in [`TileFault::ALL`] order.
    ///
    /// **Parallel to that array rather than a map**, so a reader who prints it
    /// gets every cause including the ones that did not occur.
    pub faults: [u32; 5],
    /// Why nothing was loaded at all, or `None` when the surface was built.
    ///
    /// Whole-map refusals, distinct from a per-tile [`TileFault`]:
    ///
    /// | reason | what it means |
    /// |---|---|
    /// | `fetch failed` | the store has no such id, or would not read it |
    /// | `not a map container` | the bytes are not an `ffna` chunk container |
    /// | `no terrain chunk` | it is a container and carries no `Terrain` data record |
    /// | `terrain would not decode` | the record is there and its payload is not a terrain payload |
    /// | `no texture table` | the terrain decoded and the container carries no texture-table sibling |
    ///
    /// The first four are [`crate::map_content::geometry::load_map`]'s own four, word
    /// for word, because the same four things went wrong in the same order and
    /// a second vocabulary for them would be a second thing to learn.
    pub skipped: Option<&'static str>,
}

impl SurfaceOutcome {
    /// The count for one cause.
    #[must_use]
    pub fn fault(&self, fault: TileFault) -> u32 {
        TileFault::ALL
            .iter()
            .position(|candidate| *candidate == fault)
            .and_then(|at| self.faults.get(at).copied())
            .unwrap_or(0)
    }

    /// Tile types that ended in some fault.
    #[must_use]
    pub fn failed(&self) -> u32 {
        self.faults.iter().copied().fold(0, u32::saturating_add)
    }

    /// The empty outcome carrying `reason`.
    fn skipped(file_id: u32, tile_types: usize, reason: &'static str) -> Self {
        Self {
            file_id,
            tile_types,
            decoded: 0,
            faults: [0; 5],
            skipped: Some(reason),
        }
    }
}

/// One map's terrain texturing, as owned plain data.
#[derive(Debug, Clone)]
pub struct MapSurface {
    cells_x: u32,
    cells_y: u32,
    tiles: Vec<u8>,
    variations: Vec<u8>,
    texture_ids: Vec<u32>,
    priorities: Vec<u8>,
    textures: Vec<Option<TileTexture>>,
    outcome: SurfaceOutcome,
    shiny_plate: Option<u32>,
}

impl MapSurface {
    /// The terrain shiny bump plate's file, when the map names one
    /// (`TerrainTextureTable::split_shiny_plate`).
    #[must_use]
    pub const fn shiny_plate(&self) -> Option<u32> {
        self.shiny_plate
    }

    /// Cells across. `0` when nothing was built.
    #[must_use]
    pub const fn cells_x(&self) -> u32 {
        self.cells_x
    }

    /// Cells down. `0` when nothing was built.
    #[must_use]
    pub const fn cells_y(&self) -> u32 {
        self.cells_y
    }

    /// The tile type each cell draws, row-major, `cells_x * cells_y` of them.
    ///
    /// De-tiled: the on-disk order is 32x32 block-tiled, exactly as the
    /// heights are, so a row-major read of the raw bytes returns a scrambled
    /// map with the right byte count.
    #[must_use]
    pub fn tiles(&self) -> &[u8] {
        &self.tiles
    }

    /// The **RAW** variation code each cell carries, row-major.
    ///
    /// # ⚠ These are raw codes and `0` does not mean quadrant 0
    ///
    /// **`0` means *randomise*.** The renderer resolves it —
    /// `eden_render::terrain::texture::resolve_variations` owns that rule and
    /// this module deliberately does not apply it, so there is exactly one
    /// implementation of it in the tree.
    ///
    /// **The warning is on this field rather than on the loader** because the
    /// value is what crosses the crate boundary and the loader is not: a
    /// caller reads this accessor, and a caller who takes these for resolved
    /// quadrant indices freezes almost every cell onto quadrant 0 — a map that
    /// draws, tiles correctly, and repeats one corner of every texture. That
    /// is a picture nothing about the frame would call wrong.
    #[must_use]
    pub fn variations(&self) -> &[u8] {
        &self.variations
    }

    /// The archive file id for each tile type, `0` where the table names
    /// none. Length is [`SurfaceOutcome`]'s `tile_types`.
    #[must_use]
    pub fn texture_ids(&self) -> &[u32] {
        &self.texture_ids
    }

    /// The blend priority for each tile type, from the terrain chunk's tag 4.
    ///
    /// # The order is not guaranteed
    ///
    /// `eden_render::terrain::texture::TerrainTextureLayout` exposes
    /// `priorities_are_non_decreasing` so a caller can **ask** rather than assume. Retail maps are
    /// non-decreasing, but nothing in the format forbids a decreasing run, so a reader that
    /// requires ordering must check for it and say what it did when the check fails — this accessor
    /// promises the file's bytes and nothing about their order.
    ///
    /// `0` where the chunk names no priority for a tile type.
    #[must_use]
    pub fn priorities(&self) -> &[u8] {
        &self.priorities
    }

    /// The decoded texture for each tile type, `None` where one faulted.
    ///
    /// **Parallel to [`MapSurface::texture_ids`] and never shortened.**
    /// Dropping a failed entry would renumber every tile type after it and
    /// silently repaint the map, which is the defect a caller cannot see.
    #[must_use]
    pub fn textures(&self) -> &[Option<TileTexture>] {
        &self.textures
    }

    /// What happened, textured or not.
    #[must_use]
    pub const fn outcome(&self) -> SurfaceOutcome {
        self.outcome
    }

    /// Whether no tile texture decoded at all.
    ///
    /// **A valid state and not an error**: the caller draws the map flat and
    /// says which of the counted causes produced it.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.outcome.decoded == 0
    }

    /// The empty value carrying `reason`.
    fn refused(file_id: u32, tile_types: usize, reason: &'static str) -> Self {
        Self {
            cells_x: 0,
            cells_y: 0,
            tiles: Vec::new(),
            variations: Vec::new(),
            texture_ids: Vec::new(),
            priorities: Vec::new(),
            textures: Vec::new(),
            outcome: SurfaceOutcome::skipped(file_id, tile_types, reason),
            shiny_plate: None,
        }
    }
}

/// Fetches one map and decodes everything its terrain needs to be textured.
///
/// **Total.** Every failure is a [`MapSurface`] with a reason in
/// [`SurfaceOutcome`]'s `skipped` or a count in its `faults`;
/// nothing returns an error and nothing panics.
///
/// # Cost, measured rather than estimated
///
/// One container fetch (1–31 ms across eight retail maps) plus one fetch and
/// one full-mip-chain ATEX decode per tile type: **13–100 ms for 9–63 tile
/// types, yielding 3.0–21.0 MiB of RGBA**, measured. That is four
/// to six frames at 60 Hz, so a caller must not do this inside one — see
/// `eden_cli`'s explorer, which performs it on the frame *after* the one that
/// announced it.
///
/// **It fetches the container again rather than sharing
/// [`crate::map_content::geometry::load_map`]'s.** The two are separate calls because
/// they fail independently and a caller may want one without the other; the
/// duplicated fetch is the price and it is the smaller half of the cost above.
#[must_use]
pub fn load_map_surface(source: &dyn AssetSource, file_id: u32) -> MapSurface {
    let bytes = match fetch(source, file_id) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(file_id, %error, "map surface fetch failed");
            return MapSurface::refused(file_id, 0, "fetch failed");
        }
    };

    let Ok(container) = MapChunks::parse(&bytes) else {
        tracing::warn!(file_id, "map surface container would not walk");
        return MapSurface::refused(file_id, 0, "not a map container");
    };

    // The two `Terrain`-tagged records are told apart by the variant, not by
    // position: the path-table sibling carries the texture table and the other
    // carries the heightfield. `map_content::geometry` selects the same way and for the
    // same documented reason.
    let (mut data, mut table) = (None, None);
    for chunk in container.by_tag(ChunkTag::Terrain) {
        if chunk.id.is_path_table() {
            table = Some(chunk.bytes);
        } else {
            data = Some(chunk.bytes);
        }
    }

    let Some(data) = data else {
        tracing::warn!(file_id, "map surface carries no terrain chunk");
        return MapSurface::refused(file_id, 0, "no terrain chunk");
    };
    let terrain = match TerrainChunk::parse(data) {
        Ok(terrain) => terrain,
        Err(error) => {
            tracing::warn!(file_id, %error, "map surface terrain would not decode");
            return MapSurface::refused(file_id, 0, "terrain would not decode");
        }
    };
    let tile_types = terrain.tile_type_count();

    let table = match table.map(TerrainTextureTable::parse) {
        Some(Ok(table)) => table,
        // Both arms are the same outcome and that is deliberate: a container
        // with no table sibling and one whose table will not parse are both
        // "this map cannot be textured from its own file", and neither is a
        // per-tile fault. The parse error is logged; the state is one.
        Some(Err(error)) => {
            tracing::warn!(file_id, %error, "map surface texture table would not parse");
            return MapSurface::refused(file_id, tile_types, "no texture table");
        }
        None => {
            tracing::warn!(file_id, "map surface carries no terrain texture table");
            return MapSurface::refused(file_id, tile_types, "no texture table");
        }
    };

    // A shiny map's first entry is the bump plate, not tile type 0.
    let map_flags = container
        .by_tag(ChunkTag::MapParameters)
        .find_map(|chunk| MapParameters::parse(chunk.bytes).ok())
        .map_or(0, |params| params.flags);
    let (shiny_plate, table) = table.split_shiny_plate(map_flags);

    let (tiles, variations) = per_cell_grids(&terrain);
    let (texture_ids, priorities) = per_tile_tables(&terrain, &table, tile_types);
    let (textures, decoded, faults) = decode_tiles(source, &texture_ids);

    tracing::info!(
        file_id,
        cells_x = terrain.dim_x.get(),
        cells_y = terrain.dim_y.get(),
        tile_types,
        decoded,
        failed = faults.iter().copied().fold(0, u32::saturating_add),
        "map surface decoded"
    );

    MapSurface {
        cells_x: terrain.dim_x.get(),
        cells_y: terrain.dim_y.get(),
        tiles,
        variations,
        texture_ids,
        priorities,
        textures,
        outcome: SurfaceOutcome {
            file_id,
            tile_types,
            decoded,
            faults,
            skipped: None,
        },
        shiny_plate: shiny_plate.map(eden_assets::map::FileId::get),
    }
}

/// The per-cell tile and **raw** variation grids, row-major and de-tiled.
///
/// `cells_x * cells_y` of each — the *cell* grid, which is one smaller in each
/// axis than the *vertex* grid `map_content::geometry` materialises. Pairing the two
/// wrongly yields a mesh one cell short on two edges that silently drops the
/// last tile row and column, which `eden_render::terrain::build_textured`
/// refuses with its `SurfaceExtent` guard rather than drawing.
fn per_cell_grids(terrain: &TerrainChunk<'_>) -> (Vec<u8>, Vec<u8>) {
    let cells_x = terrain.dim_x.get();
    let cells_y = terrain.dim_y.get();
    let cells = usize::try_from(u64::from(cells_x).saturating_mul(u64::from(cells_y)))
        .unwrap_or(usize::MAX)
        .min(MAX_CELLS);
    let mut tiles = Vec::with_capacity(cells);
    let mut variations = Vec::with_capacity(cells);
    for y in 0..cells_y {
        for x in 0..cells_x {
            // `0` on an unreachable `None`, for `map_content::geometry`'s reason: the
            // dimensions were length-checked by `TerrainChunk::parse`, and a
            // parser-internal invariant is not worth a fault on a path whose
            // whole contract is that it degrades to a picture.
            tiles.push(terrain.tile_type(x, y).unwrap_or(0));
            variations.push(terrain.variation(x, y).unwrap_or(0));
        }
    }
    (tiles, variations)
}

/// The largest cell grid this module will materialise.
///
/// `eden_assets::map::terrain`'s own `MAX_GRID_CELLS` is 2^20 and every retail
/// map is far below it; this is that bound restated as a `usize` so the two
/// `with_capacity` hints above cannot be sized from a hostile header. The
/// loops push what they push, so a format change makes this a reallocation
/// rather than a truncation.
const MAX_CELLS: usize = 1 << 20;

/// The per-tile-type texture ids and blend priorities.
fn per_tile_tables(
    terrain: &TerrainChunk<'_>,
    table: &TerrainTextureTable,
    tile_types: usize,
) -> (Vec<u32>, Vec<u8>) {
    let mut texture_ids = Vec::with_capacity(tile_types.min(usize::from(u8::MAX) + 1));
    let mut priorities = Vec::with_capacity(tile_types.min(usize::from(u8::MAX) + 1));
    for tile in 0..tile_types {
        // A tile-type index that will not fit a `u8` cannot be asked about:
        // both accessors take one. Pushing the empty answer keeps the two
        // tables parallel to the tile-type count, which every consumer indexes
        // by.
        let Ok(tile) = u8::try_from(tile) else {
            texture_ids.push(0);
            priorities.push(0);
            continue;
        };
        texture_ids.push(
            table
                .texture_for(tile, tile_types)
                .map_or(0, eden_assets::map::FileId::get),
        );
        priorities.push(terrain.blend_priority(tile).unwrap_or(0));
    }
    (texture_ids, priorities)
}

/// Fetches and decodes every tile texture, counting each cause of failure.
fn decode_tiles(
    source: &dyn AssetSource,
    texture_ids: &[u32],
) -> (Vec<Option<TileTexture>>, u32, [u32; 5]) {
    let mut textures = Vec::with_capacity(texture_ids.len());
    let mut decoded = 0_u32;
    let mut faults = [0_u32; 5];
    let mut count = |fault: TileFault| {
        if let Some(at) = TileFault::ALL.iter().position(|c| *c == fault)
            && let Some(slot) = faults.get_mut(at)
        {
            *slot = slot.saturating_add(1);
        }
    };

    // Decoded side by side (~150 ms of a map load in one thread),
    // then counted in table order.
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let per_thread = texture_ids.len().div_ceil(threads).max(1);
    let results: Vec<Option<Result<TileTexture, TileFault>>> = std::thread::scope(|scope| {
        let workers: Vec<_> = texture_ids
            .chunks(per_thread)
            .map(|run| {
                scope.spawn(move || {
                    run.iter()
                        .map(|&id| (id != 0).then(|| decode_tile(source, id)))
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
    for (id, result) in texture_ids.iter().zip(results) {
        let Some(result) = result else {
            count(TileFault::NoTextureId);
            textures.push(None);
            continue;
        };
        match result {
            Ok(texture) => {
                decoded = decoded.saturating_add(1);
                textures.push(Some(texture));
            }
            Err(fault) => {
                // Logged here rather than returned: this is the place that
                // handles it, and the caller gets the count.
                tracing::warn!(
                    file_id = *id,
                    fault = fault.as_str(),
                    "tile texture skipped"
                );
                count(fault);
                textures.push(None);
            }
        }
    }
    (textures, decoded, faults)
}

/// A texture pack's replacement as a tile's `count` RGBA8 levels: its own
/// when it brought that many, else level 0 halved down. `None` for an image
/// that is not [`TILE_SIDE`] square (a tile array has one extent).
fn replaced_levels(
    image: eden_assets::texmod::image::Replacement,
    count: usize,
) -> Option<Vec<Vec<u8>>> {
    if image.width != TILE_SIDE || image.height != TILE_SIDE {
        return None;
    }
    let mut levels = image.levels;
    if levels.len() != count {
        levels.truncate(1);
        let mut side = usize::try_from(TILE_SIDE).ok()?;
        while levels.len() < count {
            levels.push(crate::texmod_hook::halved(levels.last()?, side)?);
            side = side.checked_div(2)?.max(1);
        }
    }
    Some(levels)
}

/// Fetches one tile texture and decodes its whole mip chain to RGBA8.
fn decode_tile(source: &dyn AssetSource, file_id: u32) -> Result<TileTexture, TileFault> {
    let bytes: Arc<[u8]> = fetch(source, file_id).map_err(|_| TileFault::Fetch)?;
    let image = AtexImage::parse(&bytes, DEFAULT_DIMENSION_CAP).map_err(|_| TileFault::NotAtex)?;
    let desc = image.desc();
    if u32::from(desc.width) != TILE_SIDE || u32::from(desc.height) != TILE_SIDE {
        return Err(TileFault::WrongExtent);
    }
    if let Some(levels) = crate::texmod_hook::swap(&bytes)
        .and_then(|image| replaced_levels(image, usize::from(desc.levels)))
    {
        return Ok(TileTexture {
            file_id,
            levels: std::sync::OnceLock::from(levels),
            dxt3: None,
        });
    }
    let dxt3 = desc.format == TextureFormat::Dxt3;

    let mut levels = Vec::with_capacity(usize::from(desc.levels));
    let mut spent = 0_u64;
    for level in 0..desc.levels {
        // Both allocations are bounded before they are made, against the
        // running total rather than against each level: a file declaring many
        // levels is stopped by the chain's own bound, which a per-level check
        // would not reach.
        let blocks_len = desc.level_bytes(level);
        spent = spent.saturating_add(blocks_len);
        if spent > MAX_TILE_BYTES {
            return Err(TileFault::Level);
        }
        let mut blocks = vec![0_u8; usize::try_from(blocks_len).map_err(|_| TileFault::Level)?];
        image
            .decode_level_into(level, &mut blocks)
            .map_err(|_| TileFault::Level)?;

        let (width, height) = desc.level_dimensions(level);
        let rgba_len = u64::from(width)
            .saturating_mul(u64::from(height))
            .saturating_mul(CHANNELS);
        spent = spent.saturating_add(rgba_len);
        if spent > MAX_TILE_BYTES {
            return Err(TileFault::Level);
        }
        if dxt3 {
            levels.push(blocks);
            continue;
        }
        let mut rgba = vec![0_u8; usize::try_from(rgba_len).map_err(|_| TileFault::Level)?];
        expand_into(desc.format, width, height, &blocks, &mut rgba)
            .map_err(|_| TileFault::Level)?;
        levels.push(rgba);
    }

    Ok(if dxt3 {
        TileTexture {
            file_id,
            levels: std::sync::OnceLock::new(),
            dxt3: Some(levels),
        }
    } else {
        TileTexture {
            file_id,
            levels: std::sync::OnceLock::from(levels),
            dxt3: None,
        }
    })
}

/// The read-only asset chain, held open, for loading map surfaces out of.
///
/// [`crate::map_content::geometry::MapLoader`]'s sibling and deliberately the same
/// shape. **It is separate rather than a method on that type for that type's
/// own stated reason**: the two loads fail independently and cost two
/// different orders of magnitude, and a caller that wants a heightfield must
/// not be handed one that has already spent 100 ms on textures. The cost of
/// the separation is one more chain open at startup, which is what
/// `PregameLoader` and `MapLoader` already pay side by side.
///
/// **Must be constructed inside the composition root's tokio runtime, and must
/// not outlive it** — `bootstrap_read_only_or_network` binds the game servers' file
/// transport to the current runtime. The same statement its two siblings make,
/// for the same reason.
#[derive(Debug)]
pub struct SurfaceLoader {
    provisioning: eden_store::ReadOnlyProvisioning,
    /// The map file the last call read, so one load decompresses it once.
    memo: crate::map_content::memo::MapFileMemo,
}

impl SurfaceLoader {
    /// The chain, with `file_id` (the map) served out of the memo.
    fn source(&self, file_id: u32) -> crate::map_content::memo::MemoSource<'_> {
        self.memo
            .source(self.provisioning.source().as_ref(), file_id)
    }

    /// Opens the local container, falling back to the file service when there
    /// is no container at all.
    ///
    /// # Errors
    ///
    /// [`GeometryError::Source`] if the container location cannot be resolved,
    /// or a container that is there will not open.
    pub fn open_or_network(root: Option<&std::path::Path>) -> Result<Self, GeometryError> {
        let provisioning = eden_store::bootstrap_read_only_or_network(root)
            .map_err(|error| GeometryError::Source { error })?;
        Ok(Self {
            provisioning,
            memo: crate::map_content::memo::MapFileMemo::default(),
        })
    }

    /// Opens a chain over a retail archive: no container, no network.
    ///
    /// # Errors
    ///
    /// [`GeometryError::Source`] if the archive will not open or parse,
    /// including the retail client holding it open (Windows error 32).
    pub fn open_legacy_archive(path: &std::path::Path) -> Result<Self, GeometryError> {
        let provisioning = eden_store::bootstrap_legacy_archive(path)
            .map_err(|error| GeometryError::Source { error })?;
        Ok(Self {
            provisioning,
            memo: crate::map_content::memo::MapFileMemo::default(),
        })
    }

    /// Eden's container (`root`, else the resolved one)
    /// first and `game_dat` behind it, either alone
    /// (`eden_store::bootstrap_container_then_legacy`, the pregame's chain).
    /// An ingested container holds each map in its head (runtime) form,
    /// which draws; an `-image` one holds stream 0, which does not until
    /// the bloat is implemented
    /// ([`crate::map_content::geometry::MapLoader::open_legacy_archive`]'s docs).
    ///
    /// # Errors
    ///
    /// [`GeometryError::Source`] if neither the container nor `game_dat`
    /// opens.
    pub fn open_container_then_legacy(
        root: Option<&std::path::Path>,
        game_dat: Option<&std::path::Path>,
    ) -> Result<Self, GeometryError> {
        let provisioning = eden_store::bootstrap_container_then_legacy(root, game_dat)
            .map_err(|error| GeometryError::Source { error })?;
        Ok(Self::from_provisioning(provisioning))
    }

    /// Over a chain already provisioned
    /// (`eden_store::bootstrap_source`, a test's recording wrapper).
    #[must_use]
    pub fn from_provisioning(provisioning: eden_store::ReadOnlyProvisioning) -> Self {
        Self {
            provisioning,
            memo: crate::map_content::memo::MapFileMemo::default(),
        }
    }

    /// The head source's own name: `composite`, `arenanet`, or `gw-dat`.
    #[must_use]
    pub fn source_name(&self) -> &'static str {
        self.provisioning.source_name()
    }

    /// Whether this loader has no container behind it.
    #[must_use]
    pub fn is_network_only(&self) -> bool {
        self.provisioning.is_network_only()
    }

    /// Loads one map's texturing out of the open chain.
    ///
    /// Total, exactly as [`load_map_surface`] is.
    #[must_use]
    pub fn surface(&self, file_id: u32) -> MapSurface {
        load_map_surface(&self.source(file_id), file_id)
    }

    /// The map's terrain shiny pass (`crate::map_content::shiny`), its bump plate
    /// `plate` ([`MapSurface::shiny_plate`]).
    #[must_use]
    pub fn shiny(
        &self,
        file_id: u32,
        terrain: &crate::map_content::geometry::MapTerrain,
        plate: Option<u32>,
    ) -> Option<crate::map_content::shiny::TerrainShiny> {
        crate::map_content::shiny::load_terrain_shiny(
            &self.source(file_id),
            file_id,
            terrain,
            plate,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{MapSurface, SurfaceOutcome, TileFault};

    /// Fails on a `faults` array indexed by a hand-written constant rather than
    /// by [`TileFault::ALL`]'s order, which reports one cause's count under
    /// another's name — a report that is well-formed, plausible, and sends the
    /// reader to the wrong subsystem.
    #[test]
    fn every_fault_reads_back_under_its_own_name() {
        let mut faults = [0_u32; 5];
        for (at, _) in TileFault::ALL.iter().enumerate() {
            if let Some(slot) = faults.get_mut(at) {
                // A distinct count per cause, so a transposition cannot pass.
                *slot = u32::try_from(at).unwrap_or(0) + 1;
            }
        }
        let outcome = SurfaceOutcome {
            file_id: 10_682,
            tile_types: 57,
            decoded: 50,
            faults,
            skipped: None,
        };
        for (at, fault) in TileFault::ALL.iter().enumerate() {
            assert_eq!(
                outcome.fault(*fault),
                u32::try_from(at).unwrap_or(0) + 1,
                "{fault:?} reads back another cause's count"
            );
        }
        assert_eq!(outcome.failed(), 1 + 2 + 3 + 4 + 5);
    }

    /// Fails on a refusal that leaves the per-tile counts non-zero, which reads
    /// as *"57 tile types failed to decode"* when the truth is that the map
    /// carries no table and nothing was ever attempted. Those are different
    /// faults with different owners.
    #[test]
    fn a_whole_map_refusal_counts_no_per_tile_faults() {
        let surface = MapSurface::refused(10_682, 57, "no texture table");
        let outcome = surface.outcome();
        assert_eq!(outcome.skipped, Some("no texture table"));
        assert_eq!(outcome.decoded, 0);
        assert_eq!(outcome.failed(), 0, "a refusal blamed the tiles");
        // The tile-type count survives the refusal: it is what says how much
        // texturing this map would have had, and a reader needs it to tell a
        // map with no table from a map with no tiles.
        assert_eq!(outcome.tile_types, 57);
        assert!(surface.is_empty());
        assert!(surface.tiles().is_empty() && surface.variations().is_empty());
    }

    /// Fails on a fault word reused between two causes, which makes two different
    /// things print the same and cannot be told apart in a log; and a word borrowed
    /// from `map_content::geometry`'s whole-map reasons, which would make a per-tile
    /// fault read as a map that would not load.
    #[test]
    fn the_five_fault_words_are_distinct_and_not_the_map_reasons() {
        let mut words: Vec<&str> = TileFault::ALL.iter().map(|f| f.as_str()).collect();
        assert_eq!(words.len(), 5);
        words.sort_unstable();
        words.dedup();
        assert_eq!(words.len(), 5, "two causes print alike");

        // `fetch failed` is deliberately shared with `map_content::geometry` -- it is
        // the same failure one level down -- so it is excluded here and the
        // rest must not collide.
        for reason in [
            "not a map container",
            "no terrain chunk",
            "terrain would not decode",
            "no texture table",
        ] {
            assert!(
                !words.contains(&reason),
                "a per-tile fault reuses the whole-map reason {reason:?}"
            );
        }
    }

    /// Real maps, out of the retail archive, end to end.
    ///
    /// The tests above are over literals and cannot reach a single line of the
    /// decode. This is the one that can, and the things it pins are the ones a
    /// fixture cannot supply: that the two per-cell grids are the **cell**
    /// extent rather than the vertex extent, that the two per-tile tables are
    /// as long as the tile-type count, and that a decoded chain is a real mip
    /// chain rather than one level.
    ///
    /// **The maps are chosen against the property under test rather than for
    /// convenience** — the largest, a 1:4 canyon, a square, and the smallest
    /// arena — because a hand-picked square would hide a transposed grid.
    ///
    /// Fails on a per-cell grid built at the vertex extent, which is the
    /// off-by-one `build_textured`'s `SurfaceExtent` guard exists to refuse and
    /// which no unit fixture here would catch; a tile table indexed past its
    /// end; a mip chain truncated to level 0, which draws correctly at full
    /// zoom and shimmers at distance; and a fault counter that never fires
    /// because the loop counts the wrong thing. `decoded == tile types` is
    /// deliberately **not** asserted: a retail map may ship a tile whose
    /// texture is missing. What is asserted is that the counts *reconcile*:
    /// decoded plus failed equals the tile-type count, which holds however many
    /// fail.
    #[test]
    #[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
    fn real_maps_decode_their_tile_textures() {
        let Some(path) = crate::retail_dat::game_dat() else {
            return;
        };
        let loader = match super::SurfaceLoader::open_legacy_archive(&path) {
            Ok(loader) => loader,
            Err(error) => {
                crate::retail_dat::skip(&format!("{} will not open ({error})", path.display()));
                return;
            }
        };

        // Riverside (largest), Snake Dance (1:4), Lion's Arch (square),
        // and a 64x64 arena.
        for file_id in [10_682_u32, 12_244, 13_565, 12_269] {
            let surface = loader.surface(file_id);
            let outcome = surface.outcome();
            assert_eq!(outcome.skipped, None, "map {file_id} refused");

            let cells =
                usize::try_from(u64::from(surface.cells_x()) * u64::from(surface.cells_y()))
                    .expect("cells fit");
            assert_eq!(surface.tiles().len(), cells, "map {file_id} tile grid");
            assert_eq!(
                surface.variations().len(),
                cells,
                "map {file_id} variation grid"
            );
            assert_eq!(surface.texture_ids().len(), outcome.tile_types);
            assert_eq!(surface.priorities().len(), outcome.tile_types);
            assert_eq!(surface.textures().len(), outcome.tile_types);

            let tile_types = u32::try_from(outcome.tile_types).expect("tile types fit");
            assert_eq!(
                outcome.decoded + outcome.failed(),
                tile_types,
                "map {file_id}: {} decoded + {} failed != {tile_types} tile types",
                outcome.decoded,
                outcome.failed()
            );

            // A real mip chain, not one level: 256 halves to 1 in nine steps,
            // and level 0 is exactly 256*256*4 bytes of RGBA.
            let mut levels_seen = 0;
            for texture in surface.textures().iter().flatten() {
                levels_seen = levels_seen.max(texture.levels().len());
                let first = texture
                    .levels()
                    .first()
                    .expect("a decoded tile has a level");
                assert_eq!(
                    first.len(),
                    (super::TILE_SIDE as usize) * (super::TILE_SIDE as usize) * 4,
                    "map {file_id}: level 0 of tile {} is not 256x256 RGBA",
                    texture.file_id()
                );
            }
            assert!(
                levels_seen > 1,
                "map {file_id}: every decoded tile has one level, so the chain was truncated"
            );

            let faults: Vec<(&str, u32)> = TileFault::ALL
                .iter()
                .map(|fault| (fault.as_str(), outcome.fault(*fault)))
                .collect();
            eprintln!(
                "map {file_id}: {}x{} cells, {} tile types, {} decoded, {} levels deepest, faults {faults:?}",
                surface.cells_x(),
                surface.cells_y(),
                outcome.tile_types,
                outcome.decoded,
                levels_seen,
            );
        }
    }
}
