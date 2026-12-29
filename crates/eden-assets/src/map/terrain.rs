//! The heightfield, tile types and per-block data authored in a map's
//! `Terrain` chunk.
//!
//! A map's ground surface is authored in **one** top-level map chunk:
//! [`ChunkTag::Terrain`](super::ChunkTag::Terrain), `baseId` 2 (raw chunk id
//! `0x2000_0002` — stage nibble 2, see [`super::ChunkId`]). Its payload is a
//! self-contained little container with its own magic and version, holding a
//! fixed sequence of tagged sub-records: a 26-byte parameter record, four
//! arrays sized from the grid dimensions, two parallel per-tile-type tables,
//! a variable-length per-block record, an optional 17-byte record and a
//! terminator.
//!
//! This module decodes all of them. The four large arrays are **borrowed, not
//! copied**: the heightmap, the tile-type map, the intensity map (tag 9; the
//! *shadow* map is tag 7's per-block bits) and the
//! variation map stay as slices of the caller's buffer and are read through
//! bounds-checked accessors that resolve the 32×32 block tiling on the way.
//! That is a safety property, not a micro-optimisation — see the
//! maximum-allocation answer below.
//!
//! Nothing here renders or samples a surface. Height interpolation (each cell
//! is triangulated on one diagonal rather than using a plain
//! bilinear), the texture-layer atlas and the map's world placement all live
//! elsewhere; this module hands over the authored bytes and the indexing rule
//! that makes sense of them.
//!
//! # ⚠ Tag `3` occurs twice, with two entirely different payloads
//!
//! The first tag-3 record is the variation map (`dim_x * dim_y / 4` bytes);
//! the second is a fixed 17-byte record that only some maps carry. **Nothing
//! in the bytes distinguishes them — only their position in the record
//! sequence does.** A parser that dispatches on the tag number, or that
//! collects sub-records into a map keyed by tag, either loses one of them or
//! reads a 17-byte record as a variation map, and both failures produce a
//! *plausible* parse rather than an error.
//!
//! [`TerrainChunk::parse`] is therefore driven by the fixed 11-step record
//! sequence, and `tag_three_occurs_twice_and_both_decode` pins both
//! occurrences.
//!
//! # Sources
//!
//! [`CELL_SIZE`] = 96.0 is GWToolbox++'s `Utils/TerrainDrape.cpp`
//! `kTile` (MIT; documentation only, nothing here uses it).
//!
//! **The variation map's bit order is low-first**: cell `i` occupies bits `2 * (i & 3)` of its
//! byte, one byte per four cells.
//!
//! # A consumer-side trap, recorded here because it is invisible from the format
//!
//! **Variation `0` does not mean "variant 0". It means "choose pseudo-randomly"**
//! (`PRNG & 3`), and the lo-res tile blend advances the PRNG on **both** branches. So
//! a renderer that skips the blend call when `variation != 0` desynchronises
//! every subsequent tile in the chunk. This parser only reports the stored
//! 2-bit value and is correct either way, but anything consuming
//! [`TerrainChunk::variation`] must draw from the same stream in the same order.
//!
//! # Sub-record framing: five bytes, because this is stage 2
//!
//! The record header depends on the map load stage. At stage **0 or 2** it is
//! a `u8 tag` and a `u32 size`; at any other stage the tag byte alone. Terrain
//! is a stage-2 chunk, so every sub-record here is `u8 tag`, `u32 size`,
//! `u8 payload[size]` — [`SUBRECORD_HEADER_LEN`] bytes of header.
//!
//! **This is the opposite of [`super::sky`]**, whose `Environment` container
//! is parsed at stage 1 and whose sub-chunk headers are one byte wide. Neither
//! module's conclusion transfers to the other: the size field is a property of
//! the stage, not of the file format.
//!
//! ⚠ For Terrain — and, *unlike* the Path and Zones chunks — the declared
//! `size` is authoritative for every record, and the payload is consumed
//! exactly to the byte in every retail map. This module still never trusts
//! it: every `size` is spent through [`eden_core::Cursor::take`], which bounds
//! it against the buffer. GWToolbox's own `FindChunk` trusts `chunk_size` and
//! can step past the allocation, which is exactly the defect a bounds-checked
//! cursor exists to make unrepresentable.
//!
//! # The border ring is constructed, not stored — and this module does not
//! materialise it
//!
//! The file stores `dim_x * dim_y` elements. The grid in use is
//! `((dim_x >> 5) + 1) × ((dim_y >> 5) + 1)` blocks of 32×32 — **one extra
//! block column and row with no on-disk counterpart** — and that ring
//! replicates the last real column and row (clamp-to-edge). It exists because
//! a 32×32 block of quads needs 33×33 vertices: it supplies the shared edge so
//! neighbouring blocks meet without a seam. A reader that leaves it zero gets
//! a wall dropping to `z = 0` around every map.
//!
//! **Eden reproduces the ring as a read rule, not as memory.**
//! [`TerrainChunk::height_bordered`] and its siblings accept an index one past
//! the last row or column and clamp it to the edge, which is bit-for-bit what
//! replication produces. [`TerrainChunk::parse`] allocates no grid at all.
//!
//! That choice is the whole answer to point 2 below: materialising the bordered
//! layout is what makes terrain dangerous, and the amplification is a property
//! of materialising it rather than of the format.
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input.** [`MIN_PAYLOAD_LEN`] = **6,613 bytes**: the
//!    8-byte header, then the nine mandatory sub-records for the smallest
//!    grid the format admits (32×32) with an empty tile-type table, then the
//!    terminator. A payload of 8 bytes — magic and version alone — is
//!    structurally well-formed and is **rejected**: every other record is
//!    sized from tag 0's dimensions, so a Terrain chunk without tag 0 has no
//!    usable content.
//!
//! 2. **Maximum allocation.** ⚠ **The naive answer — `input.len()` — is wrong
//!    here, and wrong on real retail data rather than only in theory.** The
//!    bordered grid is larger than the file arrays by
//!    `((bx+1)(by+1)) / (bx*by)`, which is **4× at `bx = by = 1`**. In
//!    *bytes against a whole payload* it is lower, because the header, tag 0,
//!    the two tile-type tables, tag 7 and the record headers do not amplify:
//!    **3.871×** at the format's 32×32 minimum — 25,600 bytes of bordered
//!    grid against a 6,613-byte payload — and strictly less for any larger
//!    32×32 map, since only the denominator grows. Both sides count the same
//!    four per-cell arrays at 6.25 bytes a cell (an `f32` height, a tile-type
//!    byte, an intensity byte, two variation bits), and
//!    `the_byte_amplification_is_computed_from_the_payload` computes the
//!    ratio from the fixture rather than restating it.
//!
//!    The *minimum* payload maximises the byte ratio for a 32×32 grid, and
//!    that maximum is 3.871. The figure is computed on the synthetic minimum,
//!    so it pins the shape of the dilution and claims nothing about a shipped
//!    map.
//!
//!    With only the multiple-of-32 rule and a `0x1000000`-cell product limit,
//!    a **26-byte** tag-0 record can demand **≈200 MiB** of bordered grid
//!    (`dim_x = 32, dim_y = 524288`), against 100 MiB of file bytes — same
//!    definition, computed by the same test. And a 32-bit product would wrap:
//!    `dim_x = dim_y = 0x10000` multiply to `2^32` and truncate to `0`, for a
//!    bordered heightmap of ≈16 GiB.
//!
//!    Eden's bound is structural, in four layers:
//!
//!    - Dimensions are validated by [`GridDim`] and their product is taken in
//!      `u64` and capped at [`MAX_GRID_CELLS`] (1 Mi cells — 3.5× the largest
//!      retail map, which is 294,912 cells). There is no 32-bit multiply to
//!      wrap.
//!    - Every dimension-derived record's declared `size` must equal the
//!      dimension formula exactly *before* its bytes are touched, so each
//!      array is bounded by an already-bounded record length.
//!    - The arrays are **borrowed**, so the file-to-runtime amplification
//!      never happens: the border ring is a clamped index, not memory.
//!    - The only heap this module takes is one `Vec` of borrowed per-block
//!      descriptors, whose count is `(dim_x >> 5) * (dim_y >> 5)` — derived
//!      from validated dimensions, so at most
//!      `MAX_GRID_CELLS / BLOCK_CELLS` = **1,024 descriptors** — and which is
//!      additionally validated with [`eden_core::Cursor::bounded_count`]
//!      against the tag-7 record's own length before it is sized.
//!
//!    So the heap cost of parsing is a small constant, independent of the
//!    grid: `max_allocation_is_a_bounded_constant_not_the_bordered_grid` pins
//!    it, and `bordered_grid_amplification_is_why_nothing_is_materialised`
//!    pins the 4× that would apply if it were not.
//!
//!    Tag 7 is the one place a *free* `u32` reaches an allocation-shaped
//!    decision: each block's `len` is unconstrained on disk. It is spent
//!    through a cursor over the tag-7 record alone, so a hostile `len` fails
//!    as truncation inside that window; nothing is copied either way.
//!
//! 3. **Truncation.** Any short read is a hard [`TerrainError::Cursor`]. It is
//!    not recovered from and there is no partial result.
//!
//! 4. **Unknown version.** The magic must be [`TERRAIN_MAGIC`] and the version
//!    must equal [`TERRAIN_VERSION`] **exactly**, an equality and not a
//!    minimum. The version is a `u32`, not a `u16`. Anything else is
//!    [`TerrainError::UnsupportedVersion`].
//!
//! 5. **Invalid offset.** ⚠ **There are no file-relative offsets in this
//!    format at all** — only lengths relative to the cursor — so there is
//!    nothing positional for a hostile file to lie about. The lying is done
//!    with counts and dimensions, which point 2 covers. The one genuine index
//!    hazard is that a tag-2 byte is an **attacker-controlled index** into the
//!    per-tile-type tables: [`TerrainChunk::blend_priority`] and
//!    [`TerrainChunk::tile_flags`] range-check it against the tag-4 count and
//!    return `None`, rather than indexing.
//!
//! # Choices worth knowing
//!
//! - **`dim == 0` is rejected** with [`TerrainError::DimZero`]. Retail never
//!   ships it and nothing downstream wants it.
//! - **The tag-4 and tag-5 tables must agree**, both on their internal `u8`
//!   count matching their declared size and on each other's length. Both hold
//!   in every retail map. A disagreement means the walk has misparsed, and
//!   continuing would silently pair a priority with the wrong tile type's
//!   flags.
//! - **Dimensions are capped at [`MAX_GRID_CELLS`]**. See point 2 above.
//! - **The tile-type index is not eagerly scanned.** Walking every cell to
//!   check it would make parsing cost `O(cells)` where it currently costs
//!   `O(blocks)`. It is checked at each lookup instead.

use std::fmt;

use eden_core::{Cursor, CursorError};

/// The `Terrain` chunk payload's own 4-byte magic, read as a little-endian
/// `u32`.
///
/// A payload that does not start with it is not terrain.
pub const TERRAIN_MAGIC: u32 = 0x8782_1134;

/// The value the version word must hold, exactly.
///
/// An equality, not a minimum. There is no version-gated layout variation in
/// this format.
pub const TERRAIN_VERSION: u32 = 0x11;

/// The payload header: [`TERRAIN_MAGIC`] then [`TERRAIN_VERSION`], both `u32`.
pub const HEADER_LEN: usize = 8;

/// Bytes of sub-record header before every record: the tag byte and a `u32`
/// size.
///
/// This is the header width **at stage 2**, which is the stage Terrain is
/// parsed at — not a constant of the chunk framing. See the module docs.
pub const SUBRECORD_HEADER_LEN: usize = 5;

/// On-disk size of the tag-0 parameter record: exactly 26 (`0x1a`) bytes.
///
/// Every retail map declares exactly this size.
pub const PARAMS_RECORD_LEN: usize = 26;

/// The edge of one storage block, in cells. Both grid dimensions are
/// multiples of this.
pub const BLOCK_DIM: u32 = 32;

/// Cells in one storage block: `BLOCK_DIM * BLOCK_DIM`.
pub const BLOCK_CELLS: usize = 1024;

/// Bytes of per-cell shadow bits trailing every tag-7 block record: 32×32
/// bits, one per cell.
pub const BLOCK_SHADOW_LEN: usize = 128;

/// The smallest a tag-7 block record can be: its `u32` length word (with a
/// zero-length body) plus [`BLOCK_SHADOW_LEN`].
///
/// Used as the stride that bounds the block count before the descriptor `Vec`
/// is sized.
pub const BLOCK_MIN_LEN: usize = 4 + BLOCK_SHADOW_LEN;

/// On-disk size of the optional second tag-3 record: a lead byte and four
/// `f32`s.
pub const EXTRA_RECORD_LEN: usize = 17;

/// Bytes one block of the variation map occupies: 1,024 cells at 2 bits each.
pub const BLOCK_VARIATION_LEN: usize = 256;

/// The cap Eden puts on `dim_x * dim_y`, in cells.
///
/// A 32-bit product of two dimensions wraps (`0x10000 * 0x10000`), so Eden
/// takes the product in `u64` and
/// caps it at 1 Mi cells, which is **3.5× the largest retail map**
/// (294,912 cells — two orientations of 768×384) and holds the whole terrain
/// payload under about 13 MiB even for a consumer that does materialise the
/// bordered grid.
pub const MAX_GRID_CELLS: u64 = 0x10_0000;

/// The world-space size of one terrain cell, in game units. Square.
///
/// **This is not in the Terrain chunk**, and it is here only so a consumer
/// does not have to guess: the payload carries no origin, no bounds and no
/// scale, and a parser that invents one is wrong. The grid's world placement
/// comes from the Map Parameters chunk (`baseId 12`); rows grow toward `−y`;
/// stored heights are world-space and used directly, with no scale or bias.
///
/// Source: `GWToolboxpp/Utils/TerrainDrape.cpp` `constexpr float kTile`.
pub const CELL_SIZE: f32 = 96.0;

/// The smallest payload [`TerrainChunk::parse`] accepts: **6,613 bytes**.
///
/// A 32×32 grid — the smallest the format admits, and the smallest retail
/// ships — with an empty tile-type table and one block whose variable-length
/// body is empty. Derived from the strides rather than written down, so it
/// cannot drift from them:
///
/// - the 8-byte header;
/// - tag 0, `5 + 26`;
/// - tag 1, `5 + 1024 * 4` (heights);
/// - tag 2, `5 + 1024` (tile types);
/// - tags 4 and 5, `5 + 1` each (a count byte and no entries);
/// - tag 3, `5 + 256` (the variation map, 2 bits per cell);
/// - tag 9, `5 + 1024` (intensity);
/// - tag 7, `5 + 4 + 128` (one block, empty body);
/// - the 5-byte `0xFF` terminator.
///
/// A payload of 8 bytes is structurally well-formed and rejected — see the
/// module docs' point 1. A *useful* map needs at least one tile type, which adds
/// two bytes (one per table).
pub const MIN_PAYLOAD_LEN: usize = HEADER_LEN
    + (SUBRECORD_HEADER_LEN + PARAMS_RECORD_LEN)
    + (SUBRECORD_HEADER_LEN + BLOCK_CELLS * 4)
    + (SUBRECORD_HEADER_LEN + BLOCK_CELLS)
    + (SUBRECORD_HEADER_LEN + 1)
    + (SUBRECORD_HEADER_LEN + 1)
    + (SUBRECORD_HEADER_LEN + BLOCK_VARIATION_LEN)
    + (SUBRECORD_HEADER_LEN + BLOCK_CELLS)
    + (SUBRECORD_HEADER_LEN + BLOCK_MIN_LEN)
    + SUBRECORD_HEADER_LEN;

/// Tag 0: dimensions and parameters.
const TAG_PARAMS: u8 = 0;
/// Tag 1: the heightmap.
const TAG_HEIGHTS: u8 = 1;
/// Tag 2: the per-cell tile-type index.
const TAG_TILE_TYPES: u8 = 2;
/// Tag 3: the variation map — **and**, later in the sequence, the optional
/// 17-byte record. See the module docs.
const TAG_THREE: u8 = 3;
/// Tag 4: per-tile-type blend priority.
const TAG_PRIORITIES: u8 = 4;
/// Tag 5: per-tile-type flags.
const TAG_FLAGS: u8 = 5;
/// Tag 7: per-block variable-length data.
///
/// This is the **shadow map**, as each block's
/// [`TerrainBlock::shadow`]: 128 bytes, 32×32 bits, one bit per cell.
const TAG_BLOCKS: u8 = 7;
/// Tag 9: the **intensity map** — one byte per cell.
///
/// ⚠ **Not the shadow map**: `shadow` is the name of a DIFFERENT record in
/// this same file, tag 7's [`TerrainBlock::shadow`]:
///
/// - tag 9 `intensity`, one *byte* per cell;
/// - tag 7 `shadow`, one *bit* per cell.
const TAG_INTENSITY: u8 = 9;
/// Tag `0xFF`: the terminator. Nothing follows it.
const TAG_TERMINATOR: u8 = 0xFF;

/// A terrain grid dimension: non-zero, a multiple of [`BLOCK_DIM`], and small
/// enough that no derived size can overflow.
///
/// The multiple-of-32 invariant is the whole reason the block layout works, so
/// it belongs in the type rather than in a comment on a `u32`.
///
/// A dimension that is not a multiple of 32 is rejected.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct GridDim(u32);

impl GridDim {
    /// The largest single dimension accepted.
    ///
    /// Chosen so that it is exactly [`MAX_GRID_CELLS`] paired with the
    /// smallest legal other dimension (`32768 * 32 = 0x100000`): a dimension
    /// above this cannot appear in any grid that passes the cell cap, so
    /// rejecting it early costs nothing and keeps every later multiply
    /// trivially in range.
    pub const MAX: u32 = 32_768;

    /// Validates one raw dimension word.
    ///
    /// # Errors
    ///
    /// [`TerrainError::DimZero`] for `0`, see the module docs,
    /// [`TerrainError::DimNotBlockAligned`] for a
    /// non-multiple of 32, and [`TerrainError::DimTooLarge`] above
    /// [`GridDim::MAX`].
    pub const fn new(raw: u32) -> Result<Self, TerrainError> {
        if raw == 0 {
            return Err(TerrainError::DimZero);
        }
        if !raw.is_multiple_of(BLOCK_DIM) {
            return Err(TerrainError::DimNotBlockAligned { dim: raw });
        }
        if raw > Self::MAX {
            return Err(TerrainError::DimTooLarge {
                dim: raw,
                max: Self::MAX,
            });
        }
        Ok(Self(raw))
    }

    /// The dimension in cells.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Storage blocks along this axis, `dim >> 5`. Exact by construction.
    #[must_use]
    pub const fn blocks(self) -> u32 {
        self.0 >> 5
    }

    /// Blocks along this axis **in the bordered grid**, `(dim >> 5) + 1`
    /// — one more than the file supplies.
    ///
    /// Nothing in this module allocates that grid; the extra block is the
    /// border ring, which [`TerrainChunk::height_bordered`] and its siblings
    /// reproduce by clamping an index. The method exists because the `+1` is
    /// the term a consumer that *does* materialise the grid must not forget,
    /// and because it is the source of the amplification in the module docs'
    /// point 2.
    #[must_use]
    pub const fn bordered_blocks(self) -> u32 {
        (self.0 >> 5).saturating_add(1)
    }
}

/// The flags authored for one tile type: file byte, masked and widened.
///
/// ⚠ These are per **tile type**, not per cell. A cell's flags are
/// `tile_flags(tile_type(x, y))` — a real compression, and a parser that
/// models flags per cell has invented a dimension the file does not have.
/// Walkability is *not* here: it comes from the Path chunk's trapezoid
/// navmesh.
///
/// Each file byte is masked with `0x7f` and widened to a `u32`, so bit `0x80`
/// is never set; every retail tile type has bit `0x01` set and no known
/// meaning for it, so Eden carries it rather than branching on it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TileFlags(u32);

impl TileFlags {
    /// A prop placement on this tile type is rejected when water is not
    /// allowed.
    pub const WATER: u32 = 0x0000_0002;

    /// Bits 2..=5 are a land-type **enum value**, not independent flags:
    /// `flags & 0x3c`.
    pub const LAND_TYPE_MASK: u32 = 0x0000_003c;

    /// A second placement class tested alongside [`TileFlags::WATER`].
    pub const PLACE_CLASS_2: u32 = 0x0000_0040;

    /// The whole widened word, unknown bits included.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Whether this tile type is water.
    #[must_use]
    pub const fn is_water(self) -> bool {
        self.0 & Self::WATER != 0
    }

    /// The land-type enum value, `(flags & 0x3c) >> 2`. Values `0..=13` occur
    /// across retail; `8` and `9` never occur.
    #[must_use]
    pub const fn land_type(self) -> u8 {
        // The mask leaves four bits, so the shifted value is 0..=15 and
        // the narrowing cannot lose anything.
        ((self.0 & Self::LAND_TYPE_MASK) >> 2) as u8
    }

    /// Whether the second placement class bit is set.
    #[must_use]
    pub const fn is_place_class_2(self) -> bool {
        self.0 & Self::PLACE_CLASS_2 != 0
    }
}

/// One block's entry in the tag-7 record: a variable-length body and 128
/// bytes of per-cell shadow bits.
///
/// Both are borrowed from the payload. The body's contents are **not
/// decoded** — it is plausibly bit-packed
/// or Huffman-coded, but that is not known and guessing would be worse than
/// carrying bytes.
///
/// `Debug` is hand-written: a derived one would dump a block body that runs to
/// thousands of bytes into any `tracing::debug!(?block)`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct TerrainBlock<'a> {
    /// The block's opaque variable-length body, exactly as authored.
    pub data: &'a [u8],
    /// 32×32 shadow bits, one per cell. Exactly [`BLOCK_SHADOW_LEN`] bytes.
    pub shadow: &'a [u8],
}

impl fmt::Debug for TerrainBlock<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TerrainBlock")
            .field("data_len", &self.data.len())
            .field("shadow_len", &self.shadow.len())
            .finish()
    }
}

/// The optional second tag-3 record: 17 bytes, present in a minority of retail
/// maps — exactly those whose terrain texture table carries one entry more
/// than there are tile types.
///
/// The terrain **shiny** parameters: strength `d`, scale `c`, nscale `a`,
/// height `b` (`eden_client::map_content::shiny`). The fields keep their
/// letters.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TerrainExtra {
    /// The lead byte. `1` in every map that carries the record.
    pub lead: u8,
    /// `f32` at `+0x01`. Typically ≈0.05, and 0.0 in a few maps.
    pub a: f32,
    /// `f32` at `+0x05`. A large distance.
    pub b: f32,
    /// `f32` at `+0x09`. A mid distance.
    pub c: f32,
    /// `f32` at `+0x0d`. Typically ≈0.32–0.44.
    pub d: f32,
}

/// A parsed `Terrain` chunk.
///
/// Borrows the payload: the heightmap, tile-type map, variation map,
/// intensity map and every block body stay in the caller's buffer. The only heap taken
/// is the block descriptor `Vec` — see the module docs' point 2.
///
/// `Debug` is hand-written for the same reason [`eden_core::Cursor`]'s is: a
/// derived one would dump a multi-megabyte heightmap into any log line that
/// formatted a chunk.
#[derive(Clone)]
pub struct TerrainChunk<'a> {
    /// Grid width, in cells.
    pub dim_x: GridDim,
    /// Grid height, in cells.
    pub dim_y: GridDim,
    /// `f32` at tag 0 `+0x08`, carried uninterpreted.
    ///
    /// Required `>= 0.0`, so NaN is rejected too. **Not the cell size**: it
    /// takes only two values across retail
    /// (24576.0 and 55296.0) and does not vary with the dimensions, while the
    /// cell size is a fixed [`CELL_SIZE`]. Both values are a multiple of 96,
    /// so it is a world-space distance of some kind.
    pub unknown_f32_08: f32,
    /// `f32` at tag 0 `+0x0c`. Required in `0.0 ..= π/2`.
    pub max_slope_angle: f32,
    /// `u16` at tag 0 `+0x10`, carried uninterpreted. Behaves as a bitfield:
    /// across retail its high byte only ever sets bits 0, 3, 4 and 5.
    pub unknown_u16_10: u16,
    /// `f32` at tag 0 `+0x12` — **unaligned on disk** — carried
    /// uninterpreted. Every retail value is exactly `k/255` for integer `k`,
    /// so it is a normalised byte quantity. It is clamped to a minimum
    /// of `0.01` at use; this is the authored value, unclamped.
    pub unknown_f32_12: f32,
    /// `f32` at tag 0 `+0x16` — **unaligned on disk** — carried
    /// uninterpreted, same shape and same clamp as [`Self::unknown_f32_12`].
    pub unknown_f32_16: f32,
    /// Tag 7, one descriptor per storage block, in file order.
    ///
    /// ⚠ There are `(dim_x >> 5) * (dim_y >> 5)` of them — the **unbordered**
    /// block count. Using the bordered count overruns the record in every
    /// retail map.
    pub blocks: Vec<TerrainBlock<'a>>,
    /// The optional second tag-3 record, if this map carries one.
    pub extra: Option<TerrainExtra>,
    /// How many bytes of the payload the walk consumed, up to and including
    /// the terminator.
    ///
    /// The payload is consumed exactly — `consumed_bytes == payload.len()` —
    /// in every retail map. Anything after the terminator is ignored; this
    /// field is how a caller can tell.
    pub consumed_bytes: usize,

    /// Tag 1: `dim_x * dim_y` little-endian `f32`s, 32×32 block-tiled.
    heights: &'a [u8],
    /// Tag 2: one tile-type index per cell, same tiling.
    tile_types: &'a [u8],
    /// Tag 9: one intensity byte per cell, same tiling.
    intensity: &'a [u8],
    /// Tag 3 (first): two bits per cell, same tiling.
    variation: &'a [u8],
    /// Tag 4 body, without its count byte: one blend priority per tile type.
    priorities: &'a [u8],
    /// Tag 5 body, without its count byte: one flag byte per tile type.
    flags: &'a [u8],
}

impl fmt::Debug for TerrainChunk<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TerrainChunk")
            .field("dim_x", &self.dim_x.get())
            .field("dim_y", &self.dim_y.get())
            .field("tile_types", &self.priorities.len())
            .field("blocks", &self.blocks.len())
            .field("extra", &self.extra.is_some())
            .field("consumed_bytes", &self.consumed_bytes)
            .finish_non_exhaustive()
    }
}

impl<'a> TerrainChunk<'a> {
    /// Parses a `Terrain` chunk payload.
    ///
    /// The payload is the raw bytes of the map container's
    /// [`ChunkTag::Terrain`](super::ChunkTag::Terrain) chunk — see
    /// [`super::MapChunks`].
    ///
    /// The walk follows the fixed 11-step record sequence:
    /// magic and version, then tags
    /// `0, 1, 2, 4, 5, 3, 9, 7`, then an **optional** second tag 3, then the
    /// `0xFF` terminator. It is driven by that sequence because tag 3 appears
    /// twice with unrelated payloads — see the module docs.
    ///
    /// # Errors
    ///
    /// [`TerrainError::BadMagic`], [`TerrainError::UnsupportedVersion`],
    /// [`TerrainError::UnexpectedTag`] for a sub-record out of sequence,
    /// [`TerrainError::BadParamsLen`], the [`GridDim`] errors,
    /// [`TerrainError::GridTooLarge`], [`TerrainError::BadUnknown08`],
    /// [`TerrainError::BadSlopeAngle`], [`TerrainError::RecordSizeMismatch`]
    /// where a record's declared size does not match the dimension formula,
    /// [`TerrainError::BadTableLen`] or [`TerrainError::TableCountMismatch`]
    /// for the tile-type tables, [`TerrainError::BlockDataTrailing`] where the
    /// tag-7 walk does not land exactly on the record end,
    /// [`TerrainError::BadExtraLen`], or [`TerrainError::Cursor`] for any
    /// truncation. See the module docs' five parser questions.
    pub fn parse(payload: &'a [u8]) -> Result<Self, TerrainError> {
        let mut cur = Cursor::new(payload);

        // Step 1: magic and version. Both are exact equalities; there is no
        // alternate layout to fall back to.
        let magic = cur.u32_le()?;
        if magic != TERRAIN_MAGIC {
            return Err(TerrainError::BadMagic { found: magic });
        }
        let version = cur.u32_le()?;
        if version != TERRAIN_VERSION {
            return Err(TerrainError::UnsupportedVersion { found: version });
        }

        // Step 2: tag 0 -- dimensions and parameters.
        let params = subrecord(&mut cur, TAG_PARAMS)?;
        if params.len() != PARAMS_RECORD_LEN {
            return Err(TerrainError::BadParamsLen {
                found: params.len(),
            });
        }
        let mut p = Cursor::new(params);
        let dim_x = GridDim::new(p.u32_le()?)?;
        let dim_y = GridDim::new(p.u32_le()?)?;
        let param_08 = p.f32_le()?;
        let slope = p.f32_le()?;
        let bitfield = p.u16_le()?;
        // Unaligned on disk. Reading sequentially through the cursor makes
        // that a non-issue; a struct overlay would not.
        let norm_a = p.f32_le()?;
        let norm_b = p.f32_le()?;

        // The two value gates, written so NaN fails them: `is_nan()` rather
        // than relying on `!(x >= 0.0)`.
        if param_08.is_nan() || param_08 < 0.0 {
            return Err(TerrainError::BadUnknown08 { found: param_08 });
        }
        if !(0.0..=std::f32::consts::FRAC_PI_2).contains(&slope) {
            return Err(TerrainError::BadSlopeAngle { found: slope });
        }

        // Every array below is sized from this product. Taken in `u64` and
        // capped, so it cannot wrap.
        let cells = u64::from(dim_x.get())
            .checked_mul(u64::from(dim_y.get()))
            .filter(|&cells| cells <= MAX_GRID_CELLS)
            .ok_or(TerrainError::GridTooLarge {
                cells: u64::from(dim_x.get()).saturating_mul(u64::from(dim_y.get())),
                max: MAX_GRID_CELLS,
            })?;
        // At most 2^20, so this fits `usize` on every target Eden builds for
        // and the multiplies below cannot saturate.
        let cells = usize::try_from(cells).unwrap_or(usize::MAX);

        // Steps 3, 4: the two arrays whose declared size must equal the
        // dimension formula exactly. Validating the size *before* the bytes
        // are used is what lets every later read be bounded by an
        // already-bounded record length rather than by the dimension product.
        let heights = sized_subrecord(&mut cur, TAG_HEIGHTS, cells.saturating_mul(4))?;
        let tile_types = sized_subrecord(&mut cur, TAG_TILE_TYPES, cells)?;

        // Steps 5, 6: the two parallel per-tile-type tables.
        let priorities = table_subrecord(&mut cur, TAG_PRIORITIES)?;
        let flags = table_subrecord(&mut cur, TAG_FLAGS)?;
        if priorities.len() != flags.len() {
            return Err(TerrainError::TableCountMismatch {
                priorities: priorities.len(),
                flags: flags.len(),
            });
        }

        // Step 7: the FIRST tag 3 -- the variation map, 2 bits per cell.
        // `cells` is a multiple of 1024, so the shift is an exact quarter.
        let variation = sized_subrecord(&mut cur, TAG_THREE, cells >> 2)?;

        // Step 8: tag 9 -- the INTENSITY map (not the shadow map, see
        // `TAG_INTENSITY`). Same layout and border replication as tag 2.
        let intensity = sized_subrecord(&mut cur, TAG_INTENSITY, cells)?;

        // Step 9: tag 7 -- per-block data, the one variable-length record.
        // The block count is the UNBORDERED one.
        let block_count = block_count(dim_x, dim_y);
        let blocks = read_blocks(subrecord(&mut cur, TAG_BLOCKS)?, block_count)?;

        // Step 10: the SECOND tag 3, optional, rewound on a mismatch.
        // Step 11: the terminator.
        let extra = optional_extra(&mut cur)?;
        subrecord(&mut cur, TAG_TERMINATOR)?;

        Ok(Self {
            dim_x,
            dim_y,
            unknown_f32_08: param_08,
            max_slope_angle: slope,
            unknown_u16_10: bitfield,
            unknown_f32_12: norm_a,
            unknown_f32_16: norm_b,
            blocks,
            extra,
            consumed_bytes: cur.position(),
            heights,
            tile_types,
            intensity,
            variation,
            priorities,
            flags,
        })
    }

    /// How many tile types this map authored — the length of both
    /// per-tile-type tables, and the exclusive upper bound every tag-2 index
    /// must respect.
    ///
    /// ⚠ Range-check against **this**, not against the terrain texture table
    /// (chunk `0x2100_0002`), which may carry one entry more.
    #[must_use]
    pub const fn tile_type_count(&self) -> usize {
        self.priorities.len()
    }

    /// Storage blocks in the grid, `(dim_x >> 5) * (dim_y >> 5)` — the
    /// unbordered count, and the length of [`Self::blocks`].
    #[must_use]
    pub fn block_count(&self) -> usize {
        block_count(self.dim_x, self.dim_y)
    }

    /// Height at grid vertex `(x, y)`, resolving the 32×32 block tiling.
    ///
    /// This is the only correct way to index the heightmap: the on-disk order
    /// is block-tiled, so a row-major read returns a scrambled surface **with
    /// exactly the right byte count** — it looks like a working parser and
    /// fails only visually.
    ///
    /// The value is a world-space height in game units, used directly: there
    /// is no scale or bias anywhere in the sampling, and the retail range is
    /// roughly −19,632 to +5,002. Do not negate it — negating suits a Y-up
    /// viewer, a renderer convention rather than the file's.
    ///
    /// `None` outside the grid; see [`Self::height_bordered`] for the
    /// constructed ring.
    #[must_use]
    pub fn height(&self, x: u32, y: u32) -> Option<f32> {
        let at = self.cell_index(x, y)?.checked_mul(4)?;
        let end = at.checked_add(4)?;
        let word = <[u8; 4]>::try_from(self.heights.get(at..end)?).ok()?;
        Some(f32::from_le_bytes(word))
    }

    /// Tile-type index at grid vertex `(x, y)`, same tiling as
    /// [`Self::height`].
    ///
    /// The value indexes the per-tile-type tables — see
    /// [`Self::tile_flags_at`].
    #[must_use]
    pub fn tile_type(&self, x: u32, y: u32) -> Option<u8> {
        self.tile_types.get(self.cell_index(x, y)?).copied()
    }

    /// The per-cell **intensity** byte at grid vertex `(x, y)`, same tiling.
    ///
    /// ⚠ **This is tag 9's one *byte* per cell; the *shadow* map is tag 7's
    /// one *bit* per cell, at [`TerrainBlock::shadow`].**
    ///
    /// This is tag 9, **not** tag 6: tag 6 occurs in no retail map.
    ///
    /// What it holds: the per-corner intensity that
    /// the light-map shade interpolates bilinearly across a
    /// cell, gated by tag 7's shadow *bit*.
    #[must_use]
    pub fn intensity(&self, x: u32, y: u32) -> Option<u8> {
        self.intensity.get(self.cell_index(x, y)?).copied()
    }

    /// The 2-bit texture-variation code at grid cell `(x, y)`, `0..=3`.
    ///
    /// ⚠ The variation map is block-tiled on disk like the other arrays, but it
    /// has **no border ring** — so it is the one array modelled differently,
    /// and a uniform "every terrain array is chunked and bordered" reader is
    /// wrong for it. This accessor reads the on-disk (tiled) bytes and yields
    /// the value at `(x, y)`.
    ///
    /// Code `0` is the overwhelming default across retail (about 99.9 % of
    /// cells); the other three are used sparsely and near-equally, which is
    /// the shape of a decorative selector rather than a gameplay flag.
    ///
    /// The within-byte order: cell `i` occupies bits `2 * (i & 3)` (see the
    /// module docs).
    #[must_use]
    pub fn variation(&self, x: u32, y: u32) -> Option<u8> {
        let index = self.cell_index(x, y)?;
        let byte = *self.variation.get(index >> 2)?;
        let shift = u32::try_from(index & 3).ok()?.checked_mul(2)?;
        Some(byte.checked_shr(shift)? & 3)
    }

    /// [`Self::height`] over the **bordered** grid, which is one row and one
    /// column larger than the file: `x <= dim_x`, `y <= dim_y`.
    ///
    /// The extra row and column are not in the file. They replicate the last
    /// real column and row (clamp-to-edge), so clamping the index here
    /// reproduces them exactly — and costs nothing, where materialising them
    /// costs up to 4× the file size. See the module docs.
    #[must_use]
    pub fn height_bordered(&self, x: u32, y: u32) -> Option<f32> {
        self.height(clamp_border(x, self.dim_x)?, clamp_border(y, self.dim_y)?)
    }

    /// [`Self::tile_type`] over the bordered grid. Tags 2 and 9 get the same
    /// border as tag 1.
    #[must_use]
    pub fn tile_type_bordered(&self, x: u32, y: u32) -> Option<u8> {
        self.tile_type(clamp_border(x, self.dim_x)?, clamp_border(y, self.dim_y)?)
    }

    /// [`Self::intensity`] over the bordered grid.
    ///
    /// This is the accessor a lightmap baker wants: the light-map shade reads the
    /// four corners `(x, y)`, `(x+1, y)`, `(x, y+1)`, `(x+1, y+1)`, and at the
    /// grid edge the `+1` lands on the replicated ring rather than off the
    /// map.
    #[must_use]
    pub fn intensity_bordered(&self, x: u32, y: u32) -> Option<u8> {
        self.intensity(clamp_border(x, self.dim_x)?, clamp_border(y, self.dim_y)?)
    }

    /// Blend priority for a tile type, or `None` if `index` names no tile
    /// type.
    ///
    /// The array is non-decreasing and usually the identity `0, 1, 2, …`;
    /// repeats mean two tile types share a priority. It is what sorts a
    /// cell's corners before blending.
    #[must_use]
    pub fn blend_priority(&self, index: u8) -> Option<u8> {
        self.priorities.get(usize::from(index)).copied()
    }

    /// Flags for a tile type, or `None` if `index` names no tile type.
    ///
    /// The `& 0x7f` mask and the widening to `u32` are part of the format's
    /// meaning.
    #[must_use]
    pub fn tile_flags(&self, index: u8) -> Option<TileFlags> {
        let raw = *self.flags.get(usize::from(index))?;
        Some(TileFlags(u32::from(raw & 0x7f)))
    }

    /// Flags for the tile type at grid vertex `(x, y)`.
    ///
    /// `None` outside the grid **and** when the cell's tile-type byte names no
    /// tile type. That second case is the format's one genuine index hazard:
    /// the byte is attacker-controlled. It held in every retail
    /// map, so a `None` here means the file is hostile or corrupt.
    #[must_use]
    pub fn tile_flags_at(&self, x: u32, y: u32) -> Option<TileFlags> {
        self.tile_flags(self.tile_type(x, y)?)
    }

    /// The index of cell `(x, y)` in the on-disk, block-tiled element order:
    /// `(block * 1024 + within)`, where blocks iterate row-major over the
    /// `(dim_x >> 5) × (dim_y >> 5)` block grid and cells iterate row-major
    /// within a block.
    ///
    /// The single place the tiling lives; multiply by the element size to get
    /// a byte offset.
    fn cell_index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.dim_x.get() || y >= self.dim_y.get() {
            return None;
        }
        let block = (y >> 5)
            .checked_mul(self.dim_x.blocks())?
            .checked_add(x >> 5)?;
        let within = (y & 31).checked_mul(BLOCK_DIM)?.checked_add(x & 31)?;
        usize::try_from(block)
            .ok()?
            .checked_mul(BLOCK_CELLS)?
            .checked_add(usize::try_from(within).ok()?)
    }
}

/// Clamps one bordered-grid coordinate onto the real grid, or `None` if it is
/// past even the border.
///
/// `dim` is non-zero by construction, so the `saturating_sub` never actually
/// saturates.
fn clamp_border(v: u32, dim: GridDim) -> Option<u32> {
    if v > dim.get() {
        None
    } else {
        Some(v.min(dim.get().saturating_sub(1)))
    }
}

/// Storage blocks in a grid: the **unbordered** count, `(dim_x >> 5) * (dim_y >> 5)`.
///
/// Both factors are at most `GridDim::MAX >> 5` = 1024 and their product is
/// capped by [`MAX_GRID_CELLS`], so the multiply cannot overflow.
fn block_count(dim_x: GridDim, dim_y: GridDim) -> usize {
    let blocks = usize::try_from(dim_x.blocks()).unwrap_or(usize::MAX);
    blocks.saturating_mul(usize::try_from(dim_y.blocks()).unwrap_or(usize::MAX))
}

/// Reads one sub-record header and borrows its payload: `u8 tag` (which must
/// equal `expect`), `u32 size`, then `size` bytes.
///
/// The declared size is spent through [`Cursor::take`], which bounds it
/// against the buffer with checked arithmetic — the size field is data, not a
/// promise.
fn subrecord<'a>(cur: &mut Cursor<'a>, expect: u8) -> Result<&'a [u8], TerrainError> {
    let tag = cur.u8()?;
    if tag != expect {
        return Err(TerrainError::UnexpectedTag {
            expected: expect,
            found: tag,
        });
    }
    let size = cur.u32_le()?;
    // Only matters on a hypothetical <32-bit `usize` target; there the
    // saturated length fails in `take` as truncation rather than wrapping.
    let len = usize::try_from(size).unwrap_or(usize::MAX);
    Ok(cur.take(len)?)
}

/// [`subrecord`], with the declared size required to equal the size the
/// dimensions imply.
///
/// This equality held in every retail map, which makes it a
/// legitimate hard requirement — and it is the check that lets every array be
/// bounded by a validated record length rather than by an attacker-controlled
/// dimension product.
fn sized_subrecord<'a>(
    cur: &mut Cursor<'a>,
    expect: u8,
    want: usize,
) -> Result<&'a [u8], TerrainError> {
    let body = subrecord(cur, expect)?;
    if body.len() != want {
        return Err(TerrainError::RecordSizeMismatch {
            tag: expect,
            expected: want,
            found: body.len(),
        });
    }
    Ok(body)
}

/// Reads a per-tile-type table: a `u8` count followed by exactly that many
/// bytes, and nothing else in the record.
///
/// The count byte equalling `size - 1` held in every retail map for
/// both tables. It is required; a disagreement means the walk has misparsed,
/// and the two readings would silently differ.
fn table_subrecord<'a>(cur: &mut Cursor<'a>, expect: u8) -> Result<&'a [u8], TerrainError> {
    let body = subrecord(cur, expect)?;
    let mut c = Cursor::new(body);
    let count = c.u8()?;
    // Checked before the read rather than after, so a count that overruns and
    // a count that underruns give the same, specific error rather than one of
    // each.
    if c.remaining() != usize::from(count) {
        return Err(TerrainError::BadTableLen {
            tag: expect,
            count,
            found: body.len(),
        });
    }
    Ok(c.take(usize::from(count))?)
}

/// Walks the tag-7 record into one borrowed descriptor per block.
///
/// Each block is `{u32 len; u8 data[len]; u8 shadow[128]}` and the walk is a
/// pure sequential chain with no offset table, so it must land exactly on the
/// record end — it does, in every retail map, and an error in any
/// term would desynchronise it. `len` is the one free `u32` in this format;
/// the cursor is over the record alone, so a hostile value fails as truncation
/// inside it.
fn read_blocks(record: &[u8], count: usize) -> Result<Vec<TerrainBlock<'_>>, TerrainError> {
    let mut cur = Cursor::new(record);
    // `count` is already derived from validated dimensions (at most 1,024);
    // this bounds it a second time against the bytes that actually exist
    // before the `Vec` is sized.
    let count = cur.bounded_count(count, BLOCK_MIN_LEN)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let len = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
        let data = cur.take(len)?;
        let shadow = cur.take(BLOCK_SHADOW_LEN)?;
        out.push(TerrainBlock { data, shadow });
    }
    if !cur.is_empty() {
        return Err(TerrainError::BlockDataTrailing {
            declared: record.len(),
            consumed: cur.position(),
        });
    }
    Ok(out)
}

/// Step 10: the optional second tag-3 record, rewound on a mismatch.
///
/// An absent optional record is normal and must not be an error. Eden rewinds
/// on a tag mismatch or a truncated header for that reason, but once the tag
/// *does* match, a wrong body length is a hard error: the record is present
/// and malformed, which is not the case the rewind exists for.
fn optional_extra(cur: &mut Cursor<'_>) -> Result<Option<TerrainExtra>, TerrainError> {
    let saved = cur.clone();
    let Ok(body) = subrecord(cur, TAG_THREE) else {
        *cur = saved;
        return Ok(None);
    };
    if body.len() != EXTRA_RECORD_LEN {
        return Err(TerrainError::BadExtraLen { found: body.len() });
    }
    let mut c = Cursor::new(body);
    Ok(Some(TerrainExtra {
        lead: c.u8()?,
        a: c.f32_le()?,
        b: c.f32_le()?,
        c: c.f32_le()?,
        d: c.f32_le()?,
    }))
}

/// Why [`TerrainChunk::parse`] failed.
///
/// `PartialEq` but not `Eq`: two variants carry an `f32` straight from the
/// file, and one of the values they report is NaN.
#[derive(Clone, Copy, PartialEq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TerrainError {
    /// A read ran past the end of the payload, or a count could not fit in
    /// the bytes available.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`TERRAIN_MAGIC`].
    #[error("bad terrain magic: expected {TERRAIN_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version word is not [`TERRAIN_VERSION`]. The test is exact
    /// equality, so there is no layout to fall back to.
    #[error("unsupported terrain version {found:#x}: must be {TERRAIN_VERSION:#x}")]
    UnsupportedVersion {
        /// The version word actually present.
        found: u32,
    },
    /// A sub-record appeared out of the fixed sequence.
    #[error("expected sub-record tag {expected}, found {found}")]
    UnexpectedTag {
        /// The tag the stage sequence requires at this position.
        expected: u8,
        /// The tag byte actually present.
        found: u8,
    },
    /// Tag 0 does not declare exactly [`PARAMS_RECORD_LEN`] bytes.
    #[error("terrain parameter record is {found} bytes, must be {PARAMS_RECORD_LEN}")]
    BadParamsLen {
        /// The declared size.
        found: usize,
    },
    /// A grid dimension is zero — see the module docs.
    #[error("grid dimension is zero")]
    DimZero,
    /// A grid dimension is not a multiple of [`BLOCK_DIM`].
    #[error("grid dimension {dim} is not a multiple of {BLOCK_DIM}")]
    DimNotBlockAligned {
        /// The dimension read from the file.
        dim: u32,
    },
    /// A single grid dimension exceeds [`GridDim::MAX`].
    #[error("grid dimension {dim} exceeds the maximum {max}")]
    DimTooLarge {
        /// The dimension read from the file.
        dim: u32,
        /// [`GridDim::MAX`].
        max: u32,
    },
    /// `dim_x * dim_y` exceeds [`MAX_GRID_CELLS`].
    #[error("grid of {cells} cells exceeds the maximum {max}")]
    GridTooLarge {
        /// The product, computed in `u64` so it cannot wrap.
        cells: u64,
        /// [`MAX_GRID_CELLS`].
        max: u64,
    },
    /// Tag 0's `f32` at `+0x08` is negative or NaN.
    ///
    /// Named by its offset, not by a meaning: the field is uninterpreted, and
    /// the one reference project that did name it ("cellSize") named it wrong.
    #[error("terrain parameter at +0x08 is {found}: must be non-negative and not NaN")]
    BadUnknown08 {
        /// The value read from the file.
        found: f32,
    },
    /// Tag 0's maximum slope angle falls outside `[0, π/2]`, NaN included.
    #[error("max slope angle {found} is outside [0, pi/2]")]
    BadSlopeAngle {
        /// The value read from the file.
        found: f32,
    },
    /// A dimension-derived record's declared size does not match the formula
    /// its dimensions imply.
    #[error("sub-record {tag} declares {found} bytes, dimensions require {expected}")]
    RecordSizeMismatch {
        /// Which sub-record.
        tag: u8,
        /// The size the dimensions imply.
        expected: usize,
        /// The size the record declares.
        found: usize,
    },
    /// A per-tile-type table's internal `u8` count does not account for its
    /// declared size.
    #[error("tile table {tag} declares {found} bytes but counts {count} entries")]
    BadTableLen {
        /// Which table: 4 (priorities) or 5 (flags).
        tag: u8,
        /// The count byte.
        count: u8,
        /// The record's declared size, count byte included.
        found: usize,
    },
    /// The two per-tile-type tables are not the same length. They are
    /// parallel arrays; a mismatch means the walk has misparsed.
    #[error("tile tables disagree: {priorities} priorities, {flags} flag entries")]
    TableCountMismatch {
        /// Entries in the tag-4 table.
        priorities: usize,
        /// Entries in the tag-5 table.
        flags: usize,
    },
    /// The per-block walk did not consume the tag-7 record exactly.
    #[error("block data walk consumed {consumed} of {declared} declared bytes")]
    BlockDataTrailing {
        /// The record's declared size.
        declared: usize,
        /// What the walk consumed.
        consumed: usize,
    },
    /// The optional second tag-3 record is present but is not
    /// [`EXTRA_RECORD_LEN`] bytes.
    #[error("optional terrain record is {found} bytes, must be {EXTRA_RECORD_LEN}")]
    BadExtraLen {
        /// The declared size.
        found: usize,
    },
}

#[cfg(test)]
mod tests;
