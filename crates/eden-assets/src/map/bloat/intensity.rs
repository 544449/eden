//! Terrain tag 9, the `IntensityMap`: synthesised from the heights, it consumes
//! no input (the intensity-map step).
//!
//! # Precision
//!
//! | routine | what is `f64`, and where it rounds |
//! |---|---|
//! | the sin/cos helper | `cos`/`sin` of `(f64) theta` → `f32` store |
//! | the normal helper | `u = a - b`, `v = c - b`: one op, an `f32` store each. Each `n` component: two products and a difference in f64, one `f32` store. The inverse-sqrt argument `(n.x² + n.y²) + n.z²`: f64, one `f32` store. `n·r`: one op each |
//! | the intensity routine | weights `w = inv_sqrt(\|n\|²)` as the normal helper's argument; `M.c` sums and products: one op each, an `f32` store between every one; `Q = r·M.z`, `R = r·M.x` one op each; `d = Q·dir.z + R·dir.x`: f64, one `f32` store **before** the clamps; `1-d`, the two squarings, `1-a`, `·255.0`: one op each |
//! | the inverse sqrt | integer only (`eden_compat::table_math::table_inv_sqrt`) |
//! | the float-to-unsigned | round half away from zero, then truncation (`eden_compat::table_math::f32_to_u32`). [`IntensityRounding`] |
//!
//! # Two client generations in retail
//!
//! `value` lands exactly on `k + 0.5` in a few cells per map (the
//! `255·(1 - a)` grid is coarse near 1), and there the retail stream 1 of most
//! maps holds the **even** neighbour: the writer rounded half to even, where the
//! client rounds away: see [`IntensityRounding`]. Eden follows the client's rounding
//! by default.

use eden_compat::table_math::{f32_to_u32, table_inv_sqrt};

use super::IntensityRounding;
use super::heightfield::{BLOCK_CELLS, BLOCK_DIM, BLOCK_SHIFT};

/// World units between two height samples.
const CELL_SIZE: f32 = 96.0;
/// The intensity scale: `(1 - a) * 255`.
const INTENSITY_SCALE: f64 = 255.0;

/// A point or vector, `f32` per component as the client stores it.
#[derive(Clone, Copy)]
pub(super) struct V3 {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) z: f32,
}

impl V3 {
    pub(super) const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    /// `|v|²` `(x² + y²) + z²`, as the client evaluates it.
    fn length_sq(self) -> f32 {
        let (x, y, z) = (f64::from(self.x), f64::from(self.y), f64::from(self.z));
        round(x * x + y * y + z * z)
    }
}

/// An f64 value stored as `f32`.
#[allow(clippy::cast_possible_truncation, reason = "the client stores an f32")]
const fn round(value: f64) -> f32 {
    value as f32
}

/// `f32 - f32`, one op.
fn sub(a: f32, b: f32) -> f32 {
    round(f64::from(a) - f64::from(b))
}

/// `f32 * f32`, one op.
fn mul(a: f32, b: f32) -> f32 {
    round(f64::from(a) * f64::from(b))
}

/// `f32 + f32`, one op.
fn add(a: f32, b: f32) -> f32 {
    round(f64::from(a) + f64::from(b))
}

/// The normal helper: the unit normal of the triangle `(a, b, c)`
/// from `u = a - b`, `v = c - b`.
pub(super) fn unit_normal(first: V3, apex: V3, last: V3) -> V3 {
    let edge_u = V3::new(
        sub(first.x, apex.x),
        sub(first.y, apex.y),
        sub(first.z, apex.z),
    );
    let edge_v = V3::new(
        sub(last.x, apex.x),
        sub(last.y, apex.y),
        sub(last.z, apex.z),
    );
    // `p·q - r·s`: exact products, one f64 difference, one store.
    let cross = |p: f32, q: f32, r: f32, s: f32| {
        round(f64::from(p) * f64::from(q) - f64::from(r) * f64::from(s))
    };
    let normal = V3::new(
        cross(edge_v.y, edge_u.z, edge_v.z, edge_u.y),
        cross(edge_v.z, edge_u.x, edge_u.z, edge_v.x),
        cross(edge_u.y, edge_v.x, edge_v.y, edge_u.x),
    );
    let scale = table_inv_sqrt(normal.length_sq());
    V3::new(
        mul(normal.x, scale),
        mul(normal.y, scale),
        mul(normal.z, scale),
    )
}

/// The light direction for elevation `theta`: `(cos θ, 0, sin θ)`, each
/// computed in `f64` and stored to `f32`. `dir.y == 0` holds by construction.
fn light_direction(theta: f32) -> (f32, f32) {
    let theta = f64::from(theta);
    (round(theta.cos()), round(theta.sin()))
}

/// A cell's height and its four neighbours' (a missing neighbour is the
/// centre's own height).
#[derive(Clone, Copy)]
pub(super) struct Cross {
    pub(super) centre: f32,
    pub(super) north: f32,
    pub(super) south: f32,
    pub(super) west: f32,
    pub(super) east: f32,
}

/// One cell's byte; `dir` is
/// `(dir.x, dir.z)`.
pub(super) fn intensity(heights: Cross, dir: (f32, f32), rounding: IntensityRounding) -> u8 {
    let north = V3::new(0.0, -CELL_SIZE, heights.north);
    let west = V3::new(-CELL_SIZE, 0.0, heights.west);
    let centre = V3::new(0.0, 0.0, heights.centre);
    let east = V3::new(CELL_SIZE, 0.0, heights.east);
    let south = V3::new(0.0, CELL_SIZE, heights.south);
    let normals = [
        unit_normal(north, centre, west),
        unit_normal(north, east, centre),
        unit_normal(west, centre, south),
        unit_normal(centre, east, south),
    ];
    let [w1, w2, w3, w4] = normals.map(|normal| table_inv_sqrt(normal.length_sq()));
    let [n1, n2, n3, n4] = normals;
    // `((w2·n2 + w1·n1) + w3·n3) + w4·n4`, every op stored.
    let sum = |component: fn(V3) -> f32| {
        let partial = add(mul(w2, component(n2)), mul(w1, component(n1)));
        let partial = add(partial, mul(w3, component(n3)));
        add(partial, mul(w4, component(n4)))
    };
    let mean = V3::new(sum(|n| n.x), sum(|n| n.y), sum(|n| n.z));
    let scale = table_inv_sqrt(mean.length_sq());
    let along_z = mul(scale, mean.z);
    let along_x = mul(scale, mean.x);
    let (dir_x, dir_z) = dir;
    let dot = round(f64::from(along_z) * f64::from(dir_z) + f64::from(along_x) * f64::from(dir_x));
    // `d < 0 ? 0 : d`, then `d > 1 ? 1 : d`; a NaN passes both.
    let dot = if dot < 0.0 { 0.0 } else { dot };
    let dot = if dot > 1.0 { 1.0 } else { dot };
    let shade = sub(1.0, dot);
    let shade = mul(shade, shade);
    let shade = mul(shade, shade);
    let value = round(f64::from(sub(1.0, shade)) * INTENSITY_SCALE);
    to_byte(value, rounding)
}

/// The client's float-to-unsigned of `value` under `rounding`. `value` is in `[0, 255]`, so
/// the low byte is the whole value.
pub(super) fn to_byte(value: f32, rounding: IntensityRounding) -> u8 {
    let rounded = match rounding {
        IntensityRounding::HalfAway => f32_to_u32(value),
        IntensityRounding::HalfEven => f32_to_u32(value.round_ties_even()),
    };
    u8::try_from(rounded).unwrap_or(u8::MAX)
}

/// The cell offset inside a storage block of a coordinate's low bits.
const IN_BLOCK_MASK: usize = BLOCK_DIM - 1;

/// The storage-block index of cell `(x, y)` in a grid `blocks_x` blocks wide:
/// block `(y >> 5) * blocks_x + (x >> 5)`, row-major inside the block.
pub(super) fn tiled_index(x: usize, y: usize, blocks_x: usize) -> usize {
    let block = (y >> BLOCK_SHIFT)
        .saturating_mul(blocks_x)
        .saturating_add(x >> BLOCK_SHIFT);
    block
        .saturating_mul(BLOCK_CELLS)
        .saturating_add((y & IN_BLOCK_MASK).saturating_mul(BLOCK_DIM))
        .saturating_add(x & IN_BLOCK_MASK)
}

/// The `IntensityMap` for block-tiled `heights` of a `dim_x` × `dim_y` grid,
/// in the same tiling.
///
/// `heights` holds `dim_x * dim_y` cells; the caller checked both dimensions
/// are non-zero multiples of 32.
pub(super) fn intensity_map(
    heights: &[f32],
    dim_x: usize,
    dim_y: usize,
    theta: f32,
    rounding: IntensityRounding,
) -> Vec<u8> {
    let blocks_x = dim_x >> BLOCK_SHIFT;
    let height = |x: usize, y: usize| {
        heights
            .get(tiled_index(x, y, blocks_x))
            .copied()
            .unwrap_or(0.0)
    };
    let dir = light_direction(theta);
    let mut out = vec![0_u8; heights.len()];
    for y in 0..dim_y {
        for x in 0..dim_x {
            let centre = height(x, y);
            let near = |inside: bool, nx: usize, ny: usize| {
                if inside { height(nx, ny) } else { centre }
            };
            let cross = Cross {
                centre,
                north: near(y > 0, x, y.wrapping_sub(1)),
                south: near(y.saturating_add(1) < dim_y, x, y.saturating_add(1)),
                west: near(x > 0, x.wrapping_sub(1), y),
                east: near(x.saturating_add(1) < dim_x, x.saturating_add(1), y),
            };
            if let Some(slot) = out.get_mut(tiled_index(x, y, blocks_x)) {
                *slot = intensity(cross, dir, rounding);
            }
        }
    }
    out
}
