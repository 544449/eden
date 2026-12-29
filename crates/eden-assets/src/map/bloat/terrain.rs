//! Terrain (`baseId 2`): the stage-1 chunk to its stage-2 form, in eleven
//! steps.
//!
//! Output: an 8-byte header, then `u8 tag, u32 size, payload` records in the
//! order `0, 1, 2, [4], [5], 3, 9, 7, [3], FF` — the stage-2 sequence
//! [`crate::map::TerrainChunk`] reads.
//!
//! # Precision
//!
//! | step | precision |
//! |---|---|
//! | the terrain header | θ: `f64` multiply → `f64` divide → `f32`: one `f32` rounding. Extent `code × 3072.0`: exact. `2b / 255.0`: one op, one store |
//! | the height map | integer; to `f32` exact ([`super::heightfield`]) |
//! | the intensity map | [`super::intensity`] |
//! | every other step | byte copies |

use thiserror::Error;
use tracing::warn;

use super::heightfield::{
    self, BLOCK_CELLS, BLOCK_SHIFT, CodecError, PackedError, PackedTable, read_packed_table,
};
use super::{BloatLimits, IntensityRounding, Records, intensity};
use crate::map::WorldRect;

/// The version header's input signature, and the output header's first word.
const SIGNATURE: u32 = 0x8782_1134;
/// The format version: a `u8` in, a `u32` out.
const VERSION: u8 = 0x11;

/// The terrain header record.
const TAG_HEADER: u8 = 0x00;
/// The heightfield record.
const TAG_HEIGHTS: u8 = 0x01;
/// The tile map record.
const TAG_TILE_MAP: u8 = 0x02;
/// The variation map record, and the optional shiny parameters record.
const TAG_VARIATION_OR_SHINY: u8 = 0x03;
/// The tile types record.
const TAG_TILE_TYPES: u8 = 0x04;
/// The tile flags record.
const TAG_TILE_FLAGS: u8 = 0x05;
/// The shadow map record.
const TAG_SHADOW: u8 = 0x07;
/// The synthesised `IntensityMap` record.
const TAG_INTENSITY: u8 = 0x09;
/// The end-of-data record.
const TAG_END: u8 = 0xFF;

/// Bytes of the stage-1 header after its tag: `u32 P`, then the bytes below.
const HEADER_IN_LEN: usize = 9;
/// `+4 u8`: θ's byte.
const THETA_AT: usize = 4;
/// `+5 u16`: copied verbatim to stage-2 `+0x10` (uninterpreted).
const WORD_AT: usize = 5;
/// `+7 u8`: the first `2b/255` value's byte.
const SLOPE_A_AT: usize = 7;
/// `+8 u8`: the second's.
const SLOPE_B_AT: usize = 8;
/// `P`'s byte 1: the cell scale.
const SCALE_SHIFT: u32 = 8;
/// `P`'s byte 2: `dim_y / 32 - 1`.
const DIM_Y_SHIFT: u32 = 16;
/// `P`'s byte 3: `dim_x / 32 - 1`.
const DIM_X_SHIFT: u32 = 24;
/// Variation map cells per byte, as a shift: 2 bits each.
const VARIATION_SHIFT: u32 = 2;
/// Bytes of the version header: the signature and the `u8` version.
const VERSION_HEADER_LEN: usize = LEN_FIELD + 1;
/// Bytes of the stage-2 header payload.
const HEADER_OUT_LEN: u32 = 26;
/// `(P & FORMAT_MASK)` must equal [`FORMAT_MARK`].
const FORMAT_MASK: u32 = 0xC0;
/// See [`FORMAT_MASK`].
const FORMAT_MARK: u32 = 0x80;
/// The extent code, `P & 0x3F`.
const CODE_MASK: u32 = 0x3F;
/// `P`'s byte 1 must be this (96).
const CELL_SCALE: u32 = 0x60;
/// The world size of one terrain sample.
const CELL_SIZE: f64 = 96.0;
/// One extent-code step in world units.
const EXTENT_STEP: f64 = 3072.0;
/// θ's byte scale: `b * 282.74334716796875 / 45720.0`.
const THETA_SCALE: f64 = 282.743_347_167_968_75;
/// See [`THETA_SCALE`].
const THETA_DIVISOR: f64 = 45720.0;
/// The two slope bytes' divisor: `2b / 255.0`.
const BYTE_DIVISOR: f64 = 255.0;

/// Bytes of a `u32` field: the signature, a shadow block's length.
const LEN_FIELD: usize = 4;
/// Bytes of a shadow block's bit mask.
const SHADOW_LEN: usize = 128;
/// Bytes of the shiny parameters payload.
const SHINY_LEN: usize = 17;

/// Why the terrain chunk did not bloat. No stream 1 is written for such a map.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
#[non_exhaustive]
pub enum TerrainBloatError {
    /// The version header is short or not `0x87821134, 0x11`.
    #[error("the terrain version header is not 0x87821134 / 0x11")]
    Version,
    /// A required sub-record tag was missing or different. A mismatch has
    /// already consumed the byte.
    #[error("expected terrain sub-record {expected:#04x}, found {found:?}")]
    Tag {
        /// The tag the step requires.
        expected: u8,
        /// The byte found, or `None` at the end of the chunk.
        found: Option<u8>,
    },
    /// A sub-record runs past the chunk.
    #[error("terrain sub-record {tag:#04x} runs past the chunk")]
    Truncated {
        /// The sub-record's tag.
        tag: u8,
    },
    /// The header's format word fails `(P & 0xC0) == 0x80` or byte 1 `== 0x60`.
    #[error("terrain format word {word:#010x} fails the header checks")]
    Format {
        /// `P` as read.
        word: u32,
    },
    /// `dim_y` is 0 (byte 2 `0xFF`), or the grid has more cells than
    /// [`BloatLimits::max_terrain_cells`].
    #[error("a {dim_x}x{dim_y} terrain grid is refused")]
    Grid {
        /// Cells along x.
        dim_x: u32,
        /// Cells along y.
        dim_y: u32,
    },
    /// The map rect's span is not `dim × 96` on an axis.
    #[error("the map rect does not span the {dim_x}x{dim_y} terrain grid")]
    Rect {
        /// Cells along x.
        dim_x: u32,
        /// Cells along y.
        dim_y: u32,
    },
    /// The heightfield did not decode.
    #[error("terrain heightfield: {0}")]
    Codec(#[from] CodecError),
    /// Tag 4 or 5's packed table did not read.
    #[error("terrain sub-record {tag:#04x}: {error}")]
    Packed {
        /// The sub-record's tag.
        tag: u8,
        /// Why.
        error: PackedError,
    },
}

/// The stage-1 bytes, read forward. Every read is bounds-checked.
struct Input<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Input<'a> {
    fn rest(&self) -> &'a [u8] {
        self.bytes.get(self.at..).unwrap_or_default()
    }

    fn take(&mut self, n: usize, tag: u8) -> Result<&'a [u8], TerrainBloatError> {
        let end = self
            .at
            .checked_add(n)
            .ok_or(TerrainBloatError::Truncated { tag })?;
        let taken = self
            .bytes
            .get(self.at..end)
            .ok_or(TerrainBloatError::Truncated { tag })?;
        self.at = end;
        Ok(taken)
    }

    /// The tag parse: the byte is consumed **before** the compare.
    fn tag(&mut self, expected: u8) -> Result<(), TerrainBloatError> {
        let found = self.rest().first().copied();
        if found.is_some() {
            self.at = self.at.saturating_add(1);
        }
        if found == Some(expected) {
            Ok(())
        } else {
            Err(TerrainBloatError::Tag { expected, found })
        }
    }

    /// Advances by a wrapping byte count; past the end, every later read fails.
    fn advance(&mut self, n: u32) {
        let n = usize::try_from(n).unwrap_or(usize::MAX);
        self.at = self.at.saturating_add(n);
    }
}

/// The grid and light angle step 2 hands the later steps.
struct Grid {
    dim_x: u32,
    dim_y: u32,
    cells: usize,
    theta: f32,
}

/// The stage-1 terrain `data` to its stage-2 form, appended to `out`. `rect` is
/// the map parameters' rect (zero when they did not load).
pub(super) fn bloat_terrain(
    data: &[u8],
    rect: WorldRect,
    limits: &BloatLimits,
    rounding: IntensityRounding,
    out: &mut Records,
) -> Result<(), TerrainBloatError> {
    let mut input = Input { bytes: data, at: 0 };
    version_header(&mut input, out)?;
    let grid = terrain_header(&mut input, rect, limits, out)?;
    let heights = height_map(&mut input, &grid, limits, out)?;
    copy_record(&mut input, TAG_TILE_MAP, grid.cells, out)?;
    packed_table(&mut input, TAG_TILE_TYPES, out)?;
    packed_table(&mut input, TAG_TILE_FLAGS, out)?;
    copy_record(
        &mut input,
        TAG_VARIATION_OR_SHINY,
        grid.cells >> VARIATION_SHIFT,
        out,
    )?;
    let dim_x = usize::try_from(grid.dim_x).unwrap_or(0);
    let dim_y = usize::try_from(grid.dim_y).unwrap_or(0);
    out.record(
        TAG_INTENSITY,
        &intensity::intensity_map(&heights, dim_x, dim_y, grid.theta, rounding),
    );
    shadow_map(&mut input, &grid, out)?;
    shiny_params(&mut input, out)?;
    input.tag(TAG_END)?;
    out.record(TAG_END, &[]);
    Ok(())
}

/// Step 1, the version header: `u32 0x87821134, u8 0x11` →
/// `u32 0x87821134, u32 0x11`.
fn version_header(input: &mut Input<'_>, out: &mut Records) -> Result<(), TerrainBloatError> {
    let header = input
        .take(VERSION_HEADER_LEN, TAG_HEADER)
        .map_err(|_| TerrainBloatError::Version)?;
    let (signature, version) = header.split_at(LEN_FIELD);
    if signature != SIGNATURE.to_le_bytes() || version != [VERSION] {
        return Err(TerrainBloatError::Version);
    }
    out.raw(&SIGNATURE.to_le_bytes());
    out.raw(&u32::from(VERSION).to_le_bytes());
    Ok(())
}

/// An f64 value stored as `f32`.
#[allow(clippy::cast_possible_truncation, reason = "the client stores an f32")]
const fn store(value: f64) -> f32 {
    value as f32
}

/// θ from its byte: times `282.74334716796875`, divided by `45720.0`, product
/// and quotient in `f64`, then `f32`.
pub(super) fn theta(byte: u8) -> f32 {
    store(f64::from(byte) * THETA_SCALE / THETA_DIVISOR)
}

/// Step 2, the terrain header.
fn terrain_header(
    input: &mut Input<'_>,
    rect: WorldRect,
    limits: &BloatLimits,
    out: &mut Records,
) -> Result<Grid, TerrainBloatError> {
    input.tag(TAG_HEADER)?;
    let body = input.take(HEADER_IN_LEN, TAG_HEADER)?;
    let byte = |i: usize| body.get(i).copied().unwrap_or(0);
    let word = u32::from_le_bytes([byte(0), byte(1), byte(2), byte(3)]);
    let field = |shift: u32| (word >> shift) & BYTE_MASK;
    if word & FORMAT_MASK != FORMAT_MARK || field(SCALE_SHIFT) != CELL_SCALE {
        return Err(TerrainBloatError::Format { word });
    }
    // `((P >> 24) + 1) * 32` and `(((P >> 16) + 1) & 0xFF) << 5`: byte 2 of
    // `0xFF` wraps to a zero-height grid.
    let dim_x = field(DIM_X_SHIFT).wrapping_add(1).wrapping_shl(BLOCK_SHIFT);
    let dim_y = (field(DIM_Y_SHIFT).wrapping_add(1) & BYTE_MASK).wrapping_shl(BLOCK_SHIFT);
    let cells = usize::try_from(dim_x)
        .ok()
        .zip(usize::try_from(dim_y).ok())
        .and_then(|(x, y)| x.checked_mul(y))
        .filter(|&cells| dim_y != 0 && cells <= limits.max_terrain_cells)
        .ok_or(TerrainBloatError::Grid { dim_x, dim_y })?;
    // `rect.x1 - rect.x0 == dim_x * 96.0`.
    let span = |lo: f32, hi: f32| f64::from(hi) - f64::from(lo);
    #[allow(clippy::float_cmp, reason = "the client's own exact equality")]
    let spans = span(rect.min_x, rect.max_x) == f64::from(dim_x) * CELL_SIZE
        && span(rect.min_y, rect.max_y) == f64::from(dim_y) * CELL_SIZE;
    if !spans {
        return Err(TerrainBloatError::Rect { dim_x, dim_y });
    }
    let theta = theta(byte(THETA_AT));
    // Doubled then divided by `255.0` in `f64`: one rounding.
    let slope = |b: u8| {
        let b = f64::from(b);
        store((b + b) / BYTE_DIVISOR)
    };
    let mut payload = Vec::with_capacity(usize::try_from(HEADER_OUT_LEN).unwrap_or(0));
    payload.extend_from_slice(&dim_x.to_le_bytes());
    payload.extend_from_slice(&dim_y.to_le_bytes());
    payload.extend_from_slice(&store(f64::from(word & CODE_MASK) * EXTENT_STEP).to_le_bytes());
    payload.extend_from_slice(&theta.to_le_bytes());
    payload.extend_from_slice(body.get(WORD_AT..SLOPE_A_AT).unwrap_or_default());
    payload.extend_from_slice(&slope(byte(SLOPE_A_AT)).to_le_bytes());
    payload.extend_from_slice(&slope(byte(SLOPE_B_AT)).to_le_bytes());
    out.record(TAG_HEADER, &payload);
    Ok(Grid {
        dim_x,
        dim_y,
        cells,
        theta,
    })
}

/// The low byte of a `u32`.
const BYTE_MASK: u32 = 0xFF;

/// Step 3, the height map: the codec reads to the end of the
/// whole chunk, then the cursor advances by what it consumed.
fn height_map(
    input: &mut Input<'_>,
    grid: &Grid,
    limits: &BloatLimits,
    out: &mut Records,
) -> Result<Vec<f32>, TerrainBloatError> {
    input.tag(TAG_HEIGHTS)?;
    let mut heights = vec![0.0_f32; grid.cells];
    let consumed =
        heightfield::decode_heights(input.rest(), &mut heights, limits.max_huffman_symbols)?;
    input.advance(consumed);
    let bytes: Vec<u8> = heights.iter().flat_map(|h| h.to_le_bytes()).collect();
    out.record(TAG_HEIGHTS, &bytes);
    Ok(heights)
}

/// Steps 4 and 7, the tile map and the variation map:
/// `len` raw bytes copied under the same tag.
fn copy_record(
    input: &mut Input<'_>,
    tag: u8,
    len: usize,
    out: &mut Records,
) -> Result<(), TerrainBloatError> {
    input.tag(tag)?;
    out.record(tag, input.take(len, tag)?);
    Ok(())
}

/// Steps 5 and 6, the tile types and the tile flags:
/// `n == 0` writes **no** record.
fn packed_table(
    input: &mut Input<'_>,
    tag: u8,
    out: &mut Records,
) -> Result<(), TerrainBloatError> {
    input.tag(tag)?;
    match read_packed_table(input.rest())
        .map_err(|error| TerrainBloatError::Packed { tag, error })?
    {
        PackedTable::Empty => input.advance(1),
        PackedTable::Values { values, advance } => {
            let mut payload = Vec::with_capacity(values.len().saturating_add(1));
            payload.push(u8::try_from(values.len()).unwrap_or(u8::MAX));
            payload.extend_from_slice(&values);
            out.record(tag, &payload);
            input.advance(advance);
        }
    }
    Ok(())
}

/// Step 9, the shadow map: per storage block `u32 len,
/// len bytes, 128 shadow bytes`, copied verbatim.
///
/// A missing tag 7 still consumes its byte and still writes the record, with
/// `len = 0` and zero shadows (never in retail). Eden warns.
fn shadow_map(
    input: &mut Input<'_>,
    grid: &Grid,
    out: &mut Records,
) -> Result<(), TerrainBloatError> {
    let present = input.tag(TAG_SHADOW).is_ok();
    let blocks = grid.cells.checked_div(BLOCK_CELLS).unwrap_or(0);
    if !present {
        warn!("terrain has no shadow record; writing empty blocks with zero shadows");
        let empty = [0_u8; LEN_FIELD + SHADOW_LEN];
        let payload: Vec<u8> = (0..blocks).flat_map(|_| empty).collect();
        out.record(TAG_SHADOW, &payload);
        return Ok(());
    }
    let start = input.at;
    for _ in 0..blocks {
        let len = input.take(LEN_FIELD, TAG_SHADOW)?;
        let len = u32::from_le_bytes(len.try_into().unwrap_or_default());
        input.take(usize::try_from(len).unwrap_or(usize::MAX), TAG_SHADOW)?;
        input.take(SHADOW_LEN, TAG_SHADOW)?;
    }
    let span = data_between(input, start);
    out.record(TAG_SHADOW, span);
    Ok(())
}

/// The bytes from `start` to the cursor.
fn data_between<'a>(input: &Input<'a>, start: usize) -> &'a [u8] {
    input.bytes.get(start..input.at).unwrap_or_default()
}

/// Step 10, the shiny parameters: an optional tag 3 with 17 bytes.
/// Absent, the cursor is restored.
fn shiny_params(input: &mut Input<'_>, out: &mut Records) -> Result<(), TerrainBloatError> {
    if input.rest().first() != Some(&TAG_VARIATION_OR_SHINY) {
        return Ok(());
    }
    input.advance(1);
    let body = input.take(SHINY_LEN, TAG_VARIATION_OR_SHINY)?;
    out.record(TAG_VARIATION_OR_SHINY, body);
    Ok(())
}

#[cfg(test)]
pub(super) mod tests;
