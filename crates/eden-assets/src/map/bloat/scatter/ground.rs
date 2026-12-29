//! The scatter's terrain gate: the prop place flags and the
//! geometry normal it reads (the terrain geometry-normal query → the normal
//! helper), over the terrain the terrain filter wrote.
//!
//! # Precision
//!
//! | routine | where it rounds |
//! |---|---|
//! | footprint | `p ± r ± 96` two ops, one store; `(a − b) / 96` one store each, then `Floor`/`Ceil` unsigned |
//! | heights | `f32` heights against `place ± 120 / 16` in `f64` |
//! | slope | `(ny² + nx²) · k` in `f64` against `nz²` (`k` = `2.9929001f` widened, or the `f64` `0.332929`) |
//! | normal | block and cell from `(a − b) / 3072` and `/ 96` (one store each); `f32(B − C)`, `f32(96·u − 96·v)` per component; `\|n\|²` one store, the inverse-square-root table, three single products |

use eden_compat::table_math::table_inv_sqrt;

use super::{ScatterError, ceil_u32, floor_u32, store};
use crate::map::{TerrainChunk, WorldRect};

/// The prop place flags: reject.
pub(super) const PLACE_REJECT: u32 = 2;
/// A terrain cell's side.
const CELL: f64 = 96.0;
/// A terrain block's side in cells.
const BLOCK_CELLS: u32 = 32;
/// A terrain block's side.
const BLOCK: f64 = 3072.0;
/// The normal's fixed `z`: `−96²`.
const NORMAL_Z: f32 = -9216.0;
/// The steep-slope factor (`2.9929001f` widened).
const STEEP: f32 = 2.992_900_1;
/// The flat-slope factor (a genuine `f64`).
const FLAT: f64 = 0.332_929;
/// The height arms' margins.
const HIGH_MARGIN: f64 = 120.0;
/// See [`HIGH_MARGIN`].
const LOW_MARGIN: f64 = 16.0;
/// Model flag: skip the height arms.
const FLAG_NO_HEIGHT: u32 = 0x1;
/// Model flag: reject too-flat ground.
const FLAG_FLAT: u32 = 0x8;
/// Model flag: reject too-steep ground.
const FLAG_STEEP: u32 = 0x10;
/// Model flags: the low-plane height arm.
const FLAG_LOW: u32 = 0xC0;
/// Model flag: the high-plane height arm.
const FLAG_HIGH: u32 = 0x100;
/// Model flag: water tiles allowed.
const FLAG_WATER_OK: u32 = 0x200;
/// Model flag: needs the place class.
const FLAG_PLACE_CLASS: u32 = 0x400;
/// Tile flag: water.
const TILE_WATER: u32 = 0x2;
/// Tile flag: the place class.
const TILE_PLACE_CLASS: u32 = 0x40;

/// The terrain as the gate reads it: the stage-2 grid (with the client's
/// replicated border) and the map rect it covers.
pub(super) struct Ground<'a> {
    t: TerrainChunk<'a>,
    rect: WorldRect,
}

impl<'a> Ground<'a> {
    /// The gate over `t`, whose rect is `rect`.
    pub(super) const fn new(t: TerrainChunk<'a>, rect: WorldRect) -> Self {
        Self { t, rect }
    }

    /// A height of the bordered grid.
    fn h(&self, x: u32, y: u32) -> f32 {
        self.t.height_bordered(x, y).unwrap_or(0.0)
    }

    /// The prop place flags without its shadow query: 0 to
    /// place, [`PLACE_REJECT`].
    ///
    /// # Errors
    ///
    /// [`ScatterError::Footprint`], [`ScatterError::TileType`], and the
    /// conversions' asserts.
    #[allow(
        clippy::many_single_char_names,
        reason = "the client's point p, radius r, rect m and quotient q"
    )]
    pub(super) fn place_flags(
        &self,
        p: [f32; 2],
        r: f32,
        place: f32,
        flags: u32,
    ) -> Result<u32, ScatterError> {
        let m = self.rect;
        let [px, py] = p;
        if !(m.min_x <= px && m.min_y <= py && px < m.max_x && py < m.max_y) {
            return Ok(PLACE_REJECT);
        }
        let (p0, p1, r64) = (f64::from(px), f64::from(py), f64::from(r));
        let x0r = store(p0 - r64);
        let y0r = store((p1 - r64) - CELL);
        let x1r = store((p0 + r64) + CELL);
        let y1r = store(p1 + r64);
        let y1c = if y1r < m.max_y { y1r } else { m.max_y };
        let x1c = if x1r < m.max_x { x1r } else { m.max_x };
        let y0c = if m.min_y < y0r { y0r } else { m.min_y };
        let x0c = if m.min_x < x0r { x0r } else { m.min_x };
        let q = |a: f32, b: f32| store((f64::from(a) - f64::from(b)) / CELL);
        let y1 = ceil_u32(q(m.max_y, y0c))?;
        let x1 = ceil_u32(q(x1c, m.min_x))?;
        let y0 = floor_u32(q(m.max_y, y1c))?;
        let x0 = floor_u32(q(x0c, m.min_x))?;
        if x1 < x0 || y1 < y0 {
            return Err(ScatterError::Footprint);
        }
        if y1.wrapping_sub(y0).wrapping_mul(x1.wrapping_sub(x0)) == 0 {
            return Ok(0);
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let tile = self
                    .t
                    .tile_type_bordered(x, y)
                    .and_then(|t| self.t.tile_flags(t))
                    .ok_or(ScatterError::TileType)?
                    .bits();
                if tile & TILE_WATER != 0 && flags & FLAG_WATER_OK == 0 {
                    return Ok(PLACE_REJECT);
                }
                if flags & FLAG_PLACE_CLASS != 0 && tile & TILE_PLACE_CLASS == 0 {
                    return Ok(PLACE_REJECT);
                }
            }
        }
        if flags & FLAG_NO_HEIGHT == 0 {
            let place = f64::from(place);
            for y in y0..y1 {
                for x in x0..x1 {
                    let h = f64::from(self.h(x, y));
                    let reject = if flags & FLAG_HIGH != 0 {
                        h < place + HIGH_MARGIN
                    } else if flags & FLAG_LOW != 0 {
                        h < place
                    } else {
                        place - LOW_MARGIN < h
                    };
                    if reject {
                        return Ok(PLACE_REJECT);
                    }
                }
            }
        }
        if flags & FLAG_STEEP != 0 {
            let [nx, ny, nz] = self.normal(p)?.map(f64::from);
            if nz * nz < (ny * ny + nx * nx) * f64::from(STEEP) {
                return Ok(PLACE_REJECT);
            }
        } else if flags & FLAG_FLAT != 0 {
            let [nx, ny, nz] = self.normal(p)?.map(f64::from);
            if (ny * ny + nx * nx) * FLAT < nz * nz {
                return Ok(PLACE_REJECT);
            }
        }
        Ok(0)
    }

    /// The terrain geometry-normal query: the cell under `p` (its block
    /// from the map's top-left, the origin clamped to `p`), one of its two
    /// triangles by `fx <= fy`, the unnormalised normal
    /// `(96·Δ…, 96·Δ…, −9216)`, then the normal helper.
    #[allow(
        clippy::many_single_char_names,
        reason = "the cell's corner heights a, b, c and d"
    )]
    pub(super) fn normal(&self, p: [f32; 2]) -> Result<[f32; 3], ScatterError> {
        let m = self.rect;
        let [px, py] = p;
        let by = floor_u32(store((f64::from(m.max_y) - f64::from(py)) / BLOCK))?;
        let bx = floor_u32(store((f64::from(px) - f64::from(m.min_x)) / BLOCK))?;
        let block = f64::from(BLOCK_CELLS);
        #[allow(clippy::cast_precision_loss, reason = "the client's int → f32 store")]
        let (fbx, fby) = (f64::from(bx as f32), f64::from(by as f32));
        let bx0 = store(f64::from(m.min_x) + fbx * CELL * block);
        let by0 = store(f64::from(m.max_y) - fby * CELL * block);
        let xo = if px < bx0 { px } else { bx0 };
        let yo = if by0 < py { py } else { by0 };
        let iy = floor_u32(store((f64::from(yo) - f64::from(py)) / CELL))?;
        let ix = floor_u32(store((f64::from(px) - f64::from(xo)) / CELL))?;
        #[allow(clippy::cast_precision_loss, reason = "the client's int → f32 store")]
        let (fix, fiy) = (f64::from(ix as f32), f64::from(iy as f32));
        let cx0 = store(fix * CELL + f64::from(xo));
        let fx = store(f64::from(px) - f64::from(cx0));
        let cy0 = store(f64::from(yo) - CELL * fiy);
        let fy = store(f64::from(cy0) - f64::from(py));
        let x = bx.wrapping_mul(BLOCK_CELLS).wrapping_add(ix);
        let y = by.wrapping_mul(BLOCK_CELLS).wrapping_add(iy);
        let a = f64::from(self.h(x, y));
        let b = f64::from(self.h(x.wrapping_add(1), y));
        let c = f64::from(self.h(x, y.wrapping_add(1)));
        let d = f64::from(self.h(x.wrapping_add(1), y.wrapping_add(1)));
        let bc = f64::from(store(b - c));
        let zero = bc * 0.0;
        let (nx, ny) = if fy < fx {
            let dc = f64::from(store(d - c));
            (store(CELL * dc - zero), store(CELL * bc - CELL * dc))
        } else {
            let ac = f64::from(store(a - c));
            (store(CELL * bc - CELL * ac), store(CELL * ac - zero))
        };
        Ok(normalize([nx, ny, NORMAL_Z]))
    }
}

/// The normal helper: `|v|²` as `(x² + y²) + z²`, one store, the inverse-square-root
/// table, three single products.
pub(super) fn normalize(v: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = v.map(f64::from);
    let inv = f64::from(table_inv_sqrt(store((x * x + y * y) + z * z)));
    [store(x * inv), store(y * inv), store(z * inv)]
}

#[cfg(test)]
mod tests;
