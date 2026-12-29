//! Which texture each terrain cell draws with: the tile palette and the
//! per-cell index map.
//!
//! [`terrain`](crate::terrain) turns a map's heightfield into drawable
//! patches. This module answers the other half of the question — *what does
//! each cell look like* — and it answers it as **addressing**, not as pixels:
//! it maps a per-cell tile-type byte to a slice of a texture array, and packs
//! the per-cell result into a plain `u32` map.
//!
//! # What crosses into this module, and what deliberately does not
//!
//! `crates/eden-assets/src/map/terrain_textures.rs` is the decoder. **Its types
//! do not appear here.** The crate boundary rules let this crate name
//! `eden-assets` only for the declared seam set, and a
//! parser output type is never admissible. So the input is `&[u32]` file ids,
//! `&[u8]` tile bytes and two counts — scalars and slices, nothing borrowed
//! from an archive buffer and nothing that grows a field when the map format is
//! understood better.
//!
//! The caller does the crossing: it reads
//! `TerrainTextureTable::texture_for(tile, count)` and
//! `TerrainChunk::tile_type(x, y)` on the asset side and hands the results over
//! as plain data.
//!
//! # A per-cell table feeding a per-vertex bake, not a sampled index map
//!
//! A *shared* terrain vertex sits on up to four cells, so a per-vertex tile
//! index cannot represent a cell whose neighbours differ. That does not force
//! a per-cell map sampled in the fragment shader, for two reasons:
//!
//! 1. **Cells need not share terrain vertices**: four unshared vertices per
//!    cell make a per-vertex UV exact.
//! 2. **One UV channel cannot carry the blend, but three can**: up to three
//!    layers per vertex, as texture coordinates.
//!
//! **So the per-cell table below is the CPU input to a per-vertex UV bake**,
//! not a texture a shader samples. Nothing about how it is built or packed
//! depends on which of the two it feeds.
//!
//! # What this module does NOT do, stated because the gaps are load-bearing
//!
//! - **It decodes nothing**, as a division of labour: texels come from
//!   `eden_assets::texture` (`eden-assets/tests/real_terrain_textures.rs`
//!   checks that the tiles decode); this module is the addressing that says
//!   *which* texture a cell wants.
//! - **The lightmap** is not built here: `terrain::lightmap` bakes it.
//!
//! # Sources
//!
//! The packing layout below is this module's own.

use std::collections::BTreeMap;

/// Cells along each axis of one terrain chunk. The variation generator is
/// seeded once per chunk and advanced once per cell inside one.
pub const CHUNK_CELLS: u32 = 32;

/// The client's own generator, reproduced exactly, for resolving variation `0`.
///
/// # Why this exists: `0` means *randomise*, not *quadrant 0*
///
/// When the variation is zero, the client substitutes a random draw `& 3`. So a
/// `VariationMap` byte of `0` is an instruction, not a value.
///
/// **This is not a corner case — it is almost the whole world.** Almost all
/// retail cells store `0`. Treating `0` as quadrant 0 freezes every one of
/// those cells onto the same quadrant of its tile, which reads as a repeating
/// wrap rather than the client's varied, mirrored tiling.
///
/// # The generator
///
/// It is a Lehmer/Park-Miller generator with Schrage's method:
///
/// ```text
/// v = ((s / 0xadc8) * -0x7fffffff + s * 0xbc8f) & 0x7fffffff
/// if v == 0 { v = 0x075bd924 }
/// ```
///
/// `0xbc8f` = 48,271, `0xadc8` = 44,488, `0x075bd924` = 123,459,876.
///
/// The seed is per chunk: `x << 16 ^ y`. A seed of zero (chunk `(0, 0)`) starts
/// at 123,459,876, the value a zero state takes after a draw.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VariationRng {
    state: u32,
}

/// The state the generator takes in place of zero, at the seed and after a draw.
const ZERO_STATE_SEED: u32 = 123_459_876;

impl VariationRng {
    /// Seeds for chunk `(chunk_x, chunk_y)`: `(chunk_x << 16) ^ chunk_y`, and
    /// [`ZERO_STATE_SEED`] when that is zero (chunk `(0, 0)`).
    #[must_use]
    pub const fn for_chunk(chunk_x: u32, chunk_y: u32) -> Self {
        let seed = (chunk_x << 16) ^ chunk_y;
        Self {
            state: if seed == 0 { ZERO_STATE_SEED } else { seed },
        }
    }

    /// One draw, advancing the state.
    #[allow(
        clippy::integer_division,
        reason = "Schrage's method needs the integer quotient -- it is the                   algorithm, not a rounding convenience"
    )]
    pub fn next_u32(&mut self) -> u32 {
        let s = self.state;
        // `* -0x7fffffff` on a u32 is `* 0x8000_0001` in wrapping arithmetic.
        let v = s
            .wrapping_mul(0xbc8f)
            .wrapping_add((s / 0xadc8).wrapping_mul(0x8000_0001))
            & 0x7fff_ffff;
        self.state = if v == 0 { ZERO_STATE_SEED } else { v };
        self.state
    }

    /// The next variation quadrant, `0..=3`.
    pub fn next_variation(&mut self) -> u8 {
        // The low two bits.
        (self.next_u32() & 3) as u8
    }
}

/// Resolves a grid of raw `VariationMap` codes into quadrant ordinals.
///
/// `raw[y * width + x]` is the file's 2-bit code. A non-zero code is the
/// quadrant; a zero code is replaced by the chunk RNG's draw for that cell.
///
/// **The RNG advances once per cell of every 32x32 chunk, row-major, whether or
/// not that cell needed a draw** — the sequence position is a function of where
/// the cell is, not of which of its neighbours happened to be zero. Cells past
/// the grid edge in a partial chunk still consume a draw, because the client
/// walks whole chunks. Getting either wrong yields a plausible but different
/// tiling, which is the failure that looks like art.
///
/// Returns `None` if `raw` is not exactly `width * height`.
///
/// # ⚠ Do not return the raw stored code
///
/// **Almost all retail cells store code 0**, so a reader that returns
/// the **raw stored code** whenever the map has a `VariationMap` pins nearly
/// the whole world to quadrant 0 — one 128x128 quadrant of every tile,
/// repeated everywhere.
///
/// This function resolves instead, as the client does, whether or not the map
/// has the record.
#[must_use]
pub fn resolve_variations(raw: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let cells = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|n| usize::try_from(n).ok())?;
    if raw.len() != cells {
        return None;
    }
    let mut out = vec![0u8; cells];
    let chunks_x = width.div_ceil(CHUNK_CELLS);
    let chunks_y = height.div_ceil(CHUNK_CELLS);
    for cy in 0..chunks_y {
        for cx in 0..chunks_x {
            let mut rng = VariationRng::for_chunk(cx, cy);
            for ly in 0..CHUNK_CELLS {
                for lx in 0..CHUNK_CELLS {
                    let draw = rng.next_variation();
                    let (gx, gy) = (
                        cx.saturating_mul(CHUNK_CELLS).saturating_add(lx),
                        cy.saturating_mul(CHUNK_CELLS).saturating_add(ly),
                    );
                    if gx >= width || gy >= height {
                        continue;
                    }
                    let Some(offset) = u64::from(gy)
                        .checked_mul(u64::from(width))
                        .and_then(|n| n.checked_add(u64::from(gx)))
                        .and_then(|n| usize::try_from(n).ok())
                    else {
                        continue;
                    };
                    let code = raw.get(offset).copied().unwrap_or(0) & 3;
                    if let Some(slot) = out.get_mut(offset) {
                        *slot = if code == 0 { draw } else { code };
                    }
                }
            }
        }
    }
    Some(out)
}

/// How many tile types a map may have.
///
/// The per-cell tile byte is a `u8`, so it can name at most 256 tile types and
/// no map can have more. **This is the format's true bound, not a budget**: the
/// largest tile-type count in the retail archive is 63, and capping at 63 would
/// be a timid cap that silently refused a valid map.
pub const MAX_TILE_TYPES: usize = 256;

/// A cell's resolved appearance, unpacked from the index map.
///
/// See [`TerrainTextureLayout::index_map`] for the packed form.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct TileIndex {
    /// Which slice of the texture array this cell samples.
    pub slice: u16,
    /// The tile type's blend priority, from the map's tag-4 table.
    ///
    /// It orders a cell's corners ([`TerrainTextureLayout::cell_layers`]).
    pub priority: u8,
    /// Which of the four variation quadrants this cell uses, `0..=3`.
    ///
    /// **Already resolved.** A raw `0` in the file's `VariationMap` does *not*
    /// mean quadrant 0 — it means *randomise this cell* — so this field never
    /// carries the raw value. See [`VariationRng`].
    ///
    /// An **ordinal**, not a UV offset.
    pub variation: u8,
}

impl TileIndex {
    /// Packs into the `u32` an index-map texel holds.
    ///
    /// Layout: `variation << 24 | priority << 16 | slice`. The slice takes the
    /// low 16 bits because it is the only field that can exceed a byte —
    /// `MAX_TILE_TYPES` is 256, so a map may need more than 255 slices.
    #[must_use]
    pub const fn pack(self) -> u32 {
        (self.variation as u32) << 24 | (self.priority as u32) << 16 | self.slice as u32
    }

    /// The exact inverse of [`pack`](Self::pack).
    #[allow(
        clippy::cast_possible_truncation,
        reason = "each cast is preceded by a mask to exactly the destination                   width -- `& 0xffff` into a u16 and `& 0xff` into a u8 -- so                   no bit that could be truncated survives to the cast;                   `pack_and_unpack_are_exact_inverses_across_every_field_boundary`                   pins it at every field's maximum"
    )]
    #[must_use]
    pub const fn unpack(word: u32) -> Self {
        Self {
            slice: (word & 0xffff) as u16,
            priority: ((word >> 16) & 0xff) as u8,
            variation: ((word >> 24) & 0xff) as u8,
        }
    }
}

/// The tile palette: which distinct textures a map needs, and which slice each
/// tile type resolves to.
///
/// Two tile types may name the same texture file, so the slice count is the
/// count of **distinct** textures rather than of tile types — uploading one
/// array slice per tile type would upload the same image twice.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct TerrainTextureLayout {
    /// Distinct `.dat` file ids, in slice order.
    slices: Vec<u32>,
    /// Slice index per tile type, parallel to the map's tile-type table.
    slice_of_tile: Vec<u16>,
    /// Blend priority per tile type, parallel to the same table.
    priority_of_tile: Vec<u8>,
}

impl TerrainTextureLayout {
    /// Builds the palette from a map's per-tile-type texture ids and blend
    /// priorities.
    ///
    /// `textures[i]` is the `.dat` file id for tile type `i` and
    /// `priorities[i]` its tag-4 blend priority. The two are parallel arrays in
    /// the file and are required to be parallel here, as
    /// `count(tag 4) == count(tag 5)` in every retail map.
    ///
    /// # Errors
    ///
    /// [`LayoutError`] when the two inputs disagree in length, or when there
    /// are more tile types than a `u8` cell byte can name.
    pub fn new(textures: &[u32], priorities: &[u8]) -> Result<Self, LayoutError> {
        if textures.len() != priorities.len() {
            return Err(LayoutError::MismatchedTables {
                textures: textures.len(),
                priorities: priorities.len(),
            });
        }
        if textures.len() > MAX_TILE_TYPES {
            return Err(LayoutError::TooManyTileTypes {
                count: textures.len(),
            });
        }

        // Deduplicate by file id, keeping first-seen order so the slice order
        // is a deterministic function of the map rather than of hash iteration.
        let mut slice_for_id: BTreeMap<u32, u16> = BTreeMap::new();
        let mut slices = Vec::new();
        let mut slice_of_tile = Vec::with_capacity(textures.len());

        for &id in textures {
            let next = u16::try_from(slices.len()).map_err(|_| LayoutError::TooManyTileTypes {
                count: textures.len(),
            })?;
            let slice = *slice_for_id.entry(id).or_insert_with(|| {
                slices.push(id);
                next
            });
            slice_of_tile.push(slice);
        }

        Ok(Self {
            slices,
            slice_of_tile,
            priority_of_tile: priorities.to_vec(),
        })
    }

    /// The distinct `.dat` file ids to upload, in slice order.
    #[must_use]
    pub fn slices(&self) -> &[u32] {
        &self.slices
    }

    /// How many array slices the palette needs.
    #[must_use]
    pub fn slice_count(&self) -> usize {
        self.slices.len()
    }

    /// How many tile types the map has.
    #[must_use]
    pub fn tile_type_count(&self) -> usize {
        self.slice_of_tile.len()
    }

    /// Whether the palette is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slice_of_tile.is_empty()
    }

    /// Whether this map's blend priorities never decrease with tile-type index.
    ///
    /// A statistic only: layers are ordered by priority itself
    /// ([`TerrainTextureLayout::cell_layers`]), so nothing depends on it.
    /// True of every retail map.
    #[must_use]
    pub fn priorities_are_non_decreasing(&self) -> bool {
        self.priority_of_tile
            .windows(2)
            .all(|w| w.first() <= w.last())
    }

    /// The resolved appearance of one tile type, or `None` when `tile` names no
    /// tile type this map has.
    #[must_use]
    pub fn tile(&self, tile: u8, variation: u8) -> Option<TileIndex> {
        let index = usize::from(tile);
        Some(TileIndex {
            slice: *self.slice_of_tile.get(index)?,
            priority: *self.priority_of_tile.get(index)?,
            variation: variation & 3,
        })
    }

    /// Packs a whole grid into the index map a fragment shader samples.
    ///
    /// `tiles[y * width + x]` is the cell's tile-type byte and
    /// `variations[y * width + x]` its **raw** 2-bit `VariationMap` code. The
    /// result is row-major `width * height` `u32`s in [`TileIndex::pack`]'s
    /// layout.
    ///
    /// ⚠ **The variation codes are resolved here, not passed through**: a raw
    /// `0` means *randomise this cell*, and [`resolve_variations`] replaces it
    /// with the client's per-chunk random draw. Hand this the file's bytes;
    /// do not pre-mask them.
    ///
    /// A cell whose tile byte names no tile type is packed as slice 0 with
    /// variation 0 and counted in [`IndexMap::out_of_range`] rather than
    /// failing the whole map: one bad cell is a defect in one cell, and
    /// refusing the map would lose the other million.
    ///
    /// # Errors
    ///
    /// [`LayoutError`] when either input is not exactly `width * height`, or
    /// when the grid does not fit in memory.
    pub fn index_map(
        &self,
        tiles: &[u8],
        variations: &[u8],
        width: u32,
        height: u32,
    ) -> Result<IndexMap, LayoutError> {
        let cells = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(LayoutError::GridTooLarge { width, height })?;
        if tiles.len() != cells {
            return Err(LayoutError::WrongGridLength {
                what: "tiles",
                found: tiles.len(),
                expected: cells,
            });
        }
        if variations.len() != cells {
            return Err(LayoutError::WrongGridLength {
                what: "variations",
                found: variations.len(),
                expected: cells,
            });
        }

        let resolved =
            resolve_variations(variations, width, height).ok_or(LayoutError::WrongGridLength {
                what: "variations",
                found: variations.len(),
                expected: cells,
            })?;

        let mut words = Vec::with_capacity(cells);
        let mut out_of_range = 0_u64;
        for (&tile, &variation) in tiles.iter().zip(&resolved) {
            if let Some(index) = self.tile(tile, variation) {
                words.push(index.pack());
            } else {
                out_of_range = out_of_range.saturating_add(1);
                words.push(TileIndex::default().pack());
            }
        }

        Ok(IndexMap {
            words,
            width,
            height,
            out_of_range,
        })
    }
}

/// A packed per-cell index map, ready to upload as an `R32_UINT` image.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct IndexMap {
    words: Vec<u32>,
    width: u32,
    height: u32,
    out_of_range: u64,
}

impl IndexMap {
    /// The packed texels, row-major.
    #[must_use]
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// Texel width — one per terrain cell.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Texel height — one per terrain cell.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// One cell's unpacked index, or `None` outside the grid.
    #[must_use]
    pub fn get(&self, x: u32, y: u32) -> Option<TileIndex> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = u64::from(y)
            .checked_mul(u64::from(self.width))?
            .checked_add(u64::from(x))
            .and_then(|n| usize::try_from(n).ok())?;
        self.words.get(offset).copied().map(TileIndex::unpack)
    }

    /// How many cells named a tile type the map does not have.
    ///
    /// **Reported rather than asserted.** Zero on every well-formed map, and a
    /// caller that wants to refuse a malformed one can test it — but the map
    /// still renders, which is the behaviour the client has.
    #[must_use]
    pub const fn out_of_range(&self) -> u64 {
        self.out_of_range
    }
}

/// Why a terrain texture layout could not be built.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LayoutError {
    /// The texture and priority tables are different lengths. They are parallel
    /// per-tile-type arrays in the file and must be parallel here.
    #[error("{textures} tile textures but {priorities} blend priorities: not parallel tables")]
    MismatchedTables {
        /// How many texture ids were supplied.
        textures: usize,
        /// How many blend priorities were supplied.
        priorities: usize,
    },
    /// More tile types than the per-cell `u8` can name.
    #[error("{count} tile types, but a cell byte can name at most {MAX_TILE_TYPES}")]
    TooManyTileTypes {
        /// How many tile types were supplied.
        count: usize,
    },
    /// A per-cell input is not exactly `width * height` long.
    #[error("{what} has {found} cells, expected {expected}")]
    WrongGridLength {
        /// Which input — `"tiles"` or `"variations"`.
        what: &'static str,
        /// How many were supplied.
        found: usize,
        /// How many the dimensions call for.
        expected: usize,
    },
    /// `width * height` does not fit in memory.
    #[error("a {width}x{height} grid does not fit in memory")]
    GridTooLarge {
        /// The width asked for.
        width: u32,
        /// The height asked for.
        height: u32,
    },
}

/// Texels a tile texture is on each side at level 0.
pub const TILE_TEXELS: f32 = 256.0;

/// Texels a quarter of a tile is on each side. Quarter `q` sits at column
/// `q & 1`, row `q >> 1`: 0 top left, 1 top right, 2 bottom left, 3 bottom right.
pub const QUARTER_TEXELS: f32 = 128.0;

/// Where a cell starts inside its quarter, in texels: the 8 mirrored border
/// texels plus half a texel, the centre of the first picture texel.
pub const QUARTER_INSET_TEXELS: f32 = 8.5;

/// Texels a cell spans inside a quarter: from the centre of the first picture
/// texel (8) to the centre of the last (119), at every mip level.
pub const CELL_SPAN_TEXELS: f32 = 111.0;

/// The most layers a cell draws, the base included.
pub const MAX_LAYERS: usize = 3;

/// One shape of a tile: a quarter, drawn as stored or turned by 180 degrees.
///
/// The quarter's alpha is the transition's shape and its colour turns with it.
/// A turn only exchanges the corners' coordinates; there is no mirroring and
/// no 90 degree turn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shape {
    /// Which quarter, `0..=3`.
    pub quarter: u8,
    /// Turned by 180 degrees.
    pub turned: bool,
}

impl Shape {
    /// A quarter as stored.
    const fn plain(quarter: u8) -> Self {
        Self {
            quarter,
            turned: false,
        }
    }

    /// A quarter turned by 180 degrees.
    const fn turned(quarter: u8) -> Self {
        Self {
            quarter,
            turned: true,
        }
    }

    /// Corner `corner` (0 TL, 1 TR, 2 BL, 3 BR) of this shape, in texels of
    /// the tile at level 0.
    #[must_use]
    pub fn corner_texel(self, corner: u8) -> [f32; 2] {
        let origin = |half: u8| QUARTER_INSET_TEXELS + QUARTER_TEXELS * f32::from(half);
        let (mut dx, mut dy) = (corner & 1, (corner >> 1) & 1);
        if self.turned {
            (dx, dy) = (dx ^ 1, dy ^ 1);
        }
        [
            origin(self.quarter & 1) + CELL_SPAN_TEXELS * f32::from(dx),
            origin((self.quarter >> 1) & 1) + CELL_SPAN_TEXELS * f32::from(dy),
        ]
    }
}

/// The shapes a transition group adds, by its corner mask (the sum of
/// `2^corner` over its corners), in slot order. Masks 0 and 15 cannot occur
/// for a group above the base.
pub const SHAPE_TABLE: [[Option<Shape>; 2]; 16] = [
    [Some(Shape::turned(0)), Some(Shape::plain(0))],
    [Some(Shape::turned(3)), None],
    [Some(Shape::plain(1)), None],
    [Some(Shape::turned(0)), None],
    [Some(Shape::turned(1)), None],
    [Some(Shape::plain(2)), None],
    [Some(Shape::turned(1)), Some(Shape::plain(1))],
    [Some(Shape::plain(2)), Some(Shape::plain(1))],
    [Some(Shape::plain(3)), None],
    [Some(Shape::turned(3)), Some(Shape::plain(3))],
    [Some(Shape::turned(2)), None],
    [Some(Shape::turned(0)), Some(Shape::plain(3))],
    [Some(Shape::plain(0)), None],
    [Some(Shape::plain(0)), Some(Shape::turned(3))],
    [Some(Shape::plain(0)), Some(Shape::plain(1))],
    [Some(Shape::turned(2)), Some(Shape::plain(2))],
];

/// One layer of a cell: which tile, its array slice, and the shape drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layer {
    /// The tile type.
    pub tile: u8,
    /// The tile type's slice of the texture array.
    pub slice: u16,
    /// The quarter, and whether it is turned.
    pub shape: Shape,
}

impl Layer {
    /// Corner `corner` (0 TL, 1 TR, 2 BL, 3 BR) inside the tile, `0..1` on
    /// each axis.
    #[must_use]
    pub fn corner_uv(self, corner: u8) -> [f32; 2] {
        self.shape.corner_texel(corner).map(|t| t / TILE_TEXELS)
    }
}

/// The order of compare-and-swap steps that sorts a cell's corners by
/// priority. A step swaps only when the later position's priority is
/// strictly smaller, which fixes the order among equal priorities.
const CORNER_SORT_STEPS: [(usize, usize); 6] = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];

impl TerrainTextureLayout {
    /// The up-to-three layers of a cell whose corners (0 TL, 1 TR, 2 BL, 3 BR)
    /// carry tile types `tiles`, its base drawn with quarter `variation`.
    ///
    /// The corners are sorted by priority ([`CORNER_SORT_STEPS`]). The first
    /// one's tile is the base, drawn whole with quarter `variation & 3`; every
    /// corner of the base's priority belongs to it. Each further priority, low
    /// to high, is one group: the tile of its first sorted corner, with the
    /// shapes [`SHAPE_TABLE`] lists for its corner mask, each in its own slot.
    /// Shapes past [`MAX_LAYERS`] are dropped (retail maps never need them).
    ///
    /// A tile byte the map has no tile type for reads as tile type 0; with no
    /// tile types at all the cell has no layer.
    #[must_use]
    pub fn cell_layers(&self, tiles: [u8; 4], variation: u8) -> [Option<Layer>; MAX_LAYERS] {
        let mut out = [None; MAX_LAYERS];
        let mut corners = [(0_u8, TileIndex::default()); 4];
        for (slot, &tile) in corners.iter_mut().zip(&tiles) {
            let found = self.tile(tile, 0).map(|index| (tile, index));
            let Some(entry) = found.or_else(|| self.tile(0, 0).map(|index| (0, index))) else {
                return out;
            };
            *slot = entry;
        }
        let priority = |corner: usize| corners.get(corner).map_or(0, |c| c.1.priority);

        let mut order = [0_usize, 1, 2, 3];
        for (a, b) in CORNER_SORT_STEPS {
            let (Some(&pa), Some(&pb)) = (order.get(a), order.get(b)) else {
                continue;
            };
            if priority(pb) < priority(pa) {
                order.swap(a, b);
            }
        }

        let layer = |corner: usize, shape: Shape| {
            corners.get(corner).map(|&(tile, index)| Layer {
                tile,
                slice: index.slice,
                shape,
            })
        };
        let base = order.first().copied().unwrap_or(0);
        if let Some(slot) = out.first_mut() {
            *slot = layer(
                base,
                Shape {
                    quarter: variation & 3,
                    turned: false,
                },
            );
        }

        let mut next_slot = 1;
        let mut done = priority(base);
        let mut rest = order.iter().skip(1).peekable();
        while let Some(&first) = rest.next() {
            let level = priority(first);
            if level == done {
                continue;
            }
            done = level;
            let mut mask = 1_usize << first;
            while let Some(&&corner) = rest.peek() {
                if priority(corner) != level {
                    break;
                }
                mask |= 1 << corner;
                rest.next();
            }
            for shape in SHAPE_TABLE.get(mask).into_iter().flatten().flatten() {
                if let Some(slot) = out.get_mut(next_slot) {
                    *slot = layer(first, *shape);
                }
                next_slot = next_slot.saturating_add(1);
            }
        }
        out
    }
}

/// Row-major offset of cell `(x, y)` in a `width`-wide grid, or `None` if it
/// does not fit a `usize`.
fn cell_offset(x: u32, y: u32, width: u32) -> Option<usize> {
    u64::from(y)
        .checked_mul(u64::from(width))?
        .checked_add(u64::from(x))
        .and_then(|n| usize::try_from(n).ok())
}

/// A map's terrain surface: which tile each cell draws and which quadrant of
/// it, ready to be baked into per-vertex UVs.
///
/// This is the whole input the mesh builder needs from the texture chain, and
/// it is **plain data** — counts and byte slices — so
/// [`crate::terrain`] can consume it without naming an `eden-assets` type.
///
/// The caller fills it from the asset side: `TerrainChunk::tile_type` for the
/// tiles, the first tag-3 record for the raw variations, and
/// `TerrainTextureTable` + `TerrainTextureLayout` for the palette.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TerrainSurface {
    layout: TerrainTextureLayout,
    tiles: Vec<u8>,
    variations: Vec<u8>,
    width: u32,
    height: u32,
}

impl TerrainSurface {
    /// Builds a surface from a map's per-cell tile bytes and **raw** variation
    /// codes.
    ///
    /// The variations are resolved here — a raw `0` means *randomise*, not
    /// *quadrant 0* (see [`resolve_variations`]) — so a caller hands over the
    /// file's bytes and never has to know that rule.
    ///
    /// # Errors
    ///
    /// [`LayoutError`] when either grid is not exactly `width * height`, or the
    /// dimensions do not fit in memory.
    pub fn new(
        layout: TerrainTextureLayout,
        tiles: &[u8],
        raw_variations: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Self, LayoutError> {
        let cells = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(LayoutError::GridTooLarge { width, height })?;
        if tiles.len() != cells {
            return Err(LayoutError::WrongGridLength {
                what: "tiles",
                found: tiles.len(),
                expected: cells,
            });
        }
        let variations = resolve_variations(raw_variations, width, height).ok_or(
            LayoutError::WrongGridLength {
                what: "variations",
                found: raw_variations.len(),
                expected: cells,
            },
        )?;
        Ok(Self {
            layout,
            tiles: tiles.to_vec(),
            variations,
            width,
            height,
        })
    }

    /// Cells across.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Cells down.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The palette this surface indexes into.
    #[must_use]
    pub const fn layout(&self) -> &TerrainTextureLayout {
        &self.layout
    }

    /// The tile byte at grid point `(x, y)`, clamped to the grid: points one
    /// step past the last column or row repeat it.
    ///
    /// A byte with no tile type is handled by
    /// [`TerrainTextureLayout::cell_layers`]. No retail map has one;
    /// `tests/terrain_corpus_sweep.rs` checks that over the archive.
    fn tile_at(&self, x: u32, y: u32) -> u8 {
        let cx = x.min(self.width.saturating_sub(1));
        let cy = y.min(self.height.saturating_sub(1));
        cell_offset(cx, cy, self.width)
            .and_then(|offset| self.tiles.get(offset).copied())
            .unwrap_or(0)
    }

    /// The resolved variation quadrant at cell `(x, y)`, clamped.
    #[must_use]
    fn variation_at(&self, x: u32, y: u32) -> u8 {
        let cx = x.min(self.width.saturating_sub(1));
        let cy = y.min(self.height.saturating_sub(1));
        cell_offset(cx, cy, self.width)
            .and_then(|o| self.variations.get(o).copied())
            .unwrap_or(0)
            & 3
    }

    /// The up-to-three layers cell `(x, y)` draws, bottom first.
    ///
    /// The four corners are the tiles of this cell and its `+x`, `+y` and
    /// `+x+y` neighbours — the same four the tile blend reads — and the base
    /// variation is this cell's own, as the client takes it.
    #[must_use]
    pub fn layers_at(&self, x: u32, y: u32) -> [Option<Layer>; MAX_LAYERS] {
        let corners = [
            self.tile_at(x, y),
            self.tile_at(x.saturating_add(1), y),
            self.tile_at(x, y.saturating_add(1)),
            self.tile_at(x.saturating_add(1), y.saturating_add(1)),
        ];
        self.layout.cell_layers(corners, self.variation_at(x, y))
    }

    /// How many cells draw more than one layer.
    ///
    /// **A picture diagnostic, not a parser statistic.** A terrain whose cells
    /// are all single-layer is a terrain with no visible blending, and that is
    /// indistinguishable by eye from a blend that is not being sampled — so a
    /// caller rendering a map can report this number beside the image instead
    /// of asserting the picture looks right.
    #[must_use]
    pub fn blended_cell_count(&self) -> u64 {
        let mut n = 0_u64;
        for y in 0..self.height {
            for x in 0..self.width {
                if self.layers_at(x, y)[1].is_some() {
                    n = n.saturating_add(1);
                }
            }
        }
        n
    }
}

#[cfg(test)]
mod tests;
