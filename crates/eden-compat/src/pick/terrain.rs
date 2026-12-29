//! The terrain leg of the pick: the client's terrain intersection, a
//! two-level grid march over the heightfield
//! with two triangles per cell, and the sea plane.
//!
//! | here | client |
//! |---|---|
//! | [`ray_on_terrain`] | the terrain intersection query |
//! | [`query_intersection`] | the terrain's segment intersection |
//! | `chunk_query` | part of it |
//! | `plane_segment` | part of it |
//! | [`plane_from_3`] | part of it |
//! | [`ChunkBounds`] | the heightmap's bounds and chunk bounds |
//! | [`RayTracer`] | the ray tracer: constructor / init / tile init / advance / tile rect |
//! | [`RayTracer::init_ray`] | the ray tracer's ray-mode init |
//!
//! The ray mode (`init_ray`, used by the obstacle map's intersect) is the same
//! march with an unnormalised direction, no end, and a clipped cell range
//! checked by the tile init and advance. Its divisions are `f32`, its bounds
//! the client's float-to-unsigned floor / ceil.
//!
//! # What the client does
//!
//! - **First hit, not nearest.** The march returns on the first chunk, then
//!   the first cell, then triangle 1 before triangle 2, whose plane test and
//!   containment pass.
//! - **Triangles are NE–SW split**: `(NW, NE, SW)` then `(NE, SE, SW)`, the
//!   normal `(C − B) × (A − B)` normalised with the **table** inverse square
//!   root (not the high-quality plane), `d = −(n · A)`.
//! - **Containment rebuilds the hit from the segment** `p0 + f·(p1 − p0)`, not
//!   the unit direction, and tests only the half-planes the diagonal does not
//!   bound; a NaN passes each test, as in the client.
//! - **Cell corners come from the chunk rect and the tracer's accumulated
//!   steps**, not `min_x + gx·96`; the two agree whenever the rect is
//!   integral.
//! - The sea plane (`n = (0, 0, −1)`, `d = 0`, gated on the map's water flag)
//!   is tested once and folded in with `min` only at the return; a segment that
//!   never enters the terrain rect returns `false` **without** testing it or
//!   writing the out-parameter.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::similar_names
)]
// The rejections are the client's negated compares, so a NaN passes them;
// `contains`/`partial_cmp` would reject it. `edges` is `[Edge; 4]` indexed by
// `TOP..=RIGHT`, an axis is `0 | 1`, and `compute` divides only whole chunks.
#![allow(
    clippy::manual_range_contains,
    clippy::neg_cmp_op_on_partial_ord,
    clippy::indexing_slicing,
    clippy::integer_division
)]

use super::{Vec3, client_min};
use crate::intersect::{CELL_SIZE, CHUNK_CELLS, HeightGrid};
use crate::line_math::intersect_lines;
use crate::table_math::{f32_to_u32_ceil, f32_to_u32_floor, table_inv_sqrt};

/// The terrain intersection's hard cap on the ray length, `40000.0`.
pub const TERRAIN_RAY_CAP: f32 = 40_000.0;

/// One chunk's width in world units: `32 × 96`, `3072.0`.
pub const CHUNK_SIZE: f32 = 3072.0;

/// A chunk index to its first cell: a left shift by 5
/// (`CHUNK_CELLS == 1 << CHUNK_SHIFT`; a shift wraps where a multiply would
/// overflow).
pub const CHUNK_SHIFT: u32 = 5;

/// The sea plane (`n · p + d = 0`): `n = (0, 0, −1)`, `d = 0` — the water
/// surface at `z = 0`, facing up.
pub const SEA_PLANE: Plane = Plane {
    n: [0.0, 0.0, -1.0],
    d: 0.0,
};

/// A plane `n · p + d = 0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    /// The unit normal.
    pub n: Vec3,
    /// The offset.
    pub d: f32,
}

/// The plane through three points, `B` the base vertex:
/// `n = (C − B) × (A − B)` normalised by the **table** inverse square root,
/// `d = −(n · A)`.
#[must_use]
pub fn plane_from_3(a: Vec3, b: Vec3, c: Vec3) -> Plane {
    let e1z = a[2] - b[2];
    let e2y = c[1] - b[1];
    let e1y = a[1] - b[1];
    let e2z = c[2] - b[2];
    let nx = e2y * e1z - e2z * e1y;
    let e1x = a[0] - b[0];
    let e2x = c[0] - b[0];
    let ny = e2z * e1x - e1z * e2x;
    let nz = e1y * e2x - e2y * e1x;
    let inv = table_inv_sqrt((nx * nx + ny * ny) + nz * nz);
    let (x, y, z) = (nx * inv, ny * inv, inv * nz);
    Plane {
        n: [x, y, z],
        d: -((a[1] * y + a[0] * x) + a[2] * z),
    }
}

/// Plane against segment, used for the sea plane **and**
/// every terrain triangle. Rejects a plane the unit `dir` moves along the
/// normal of (`0 < dir · n`), a segment that does not straddle it, and a
/// fraction below `t_min`; otherwise **writes `*out` before any containment
/// test** and returns `true`.
fn plane_segment(pl: &Plane, a: Vec3, b: Vec3, dir: Vec3, t_min: f32, out: &mut f32) -> bool {
    let [nx, ny, nz] = pl.n;
    let dd = (dir[1] * ny + dir[0] * nx) + dir[2] * nz;
    if 0.0 < dd {
        return false;
    }
    let s0 = ((a[1] * ny + a[0] * nx) + a[2] * nz) + pl.d;
    let s1 = pl.d + ((nx * b[0] + ny * b[1]) + nz * b[2]);
    if s0 > 0.0 && s1 > 0.0 {
        return false;
    }
    if s0 < 0.0 && s1 < 0.0 {
        return false;
    }
    let frac = if s0 == s1 { 0.0 } else { s0 / (s0 - s1) };
    // `!(t_min <= frac)`: NaN rejects.
    if t_min <= frac {
        *out = frac;
        true
    } else {
        false
    }
}

/// Each real chunk's `{minZ, maxZ}`, as the heightmap import stores
/// them once: over the chunk's **33 × 33**
/// bordered samples, row-major, NaN samples ignored (an all-NaN chunk is
/// `(+INF, −INF)` and never overlaps).
#[derive(Clone, Debug, PartialEq)]
pub struct ChunkBounds {
    chunks: [u32; 2],
    z: Vec<[f32; 2]>,
}

impl ChunkBounds {
    /// The bounds of `grid`, or `None` when its cells are not a whole number
    /// of 32 × 32 chunks (the client's grid always is: terrain creation rounds
    /// the dimensions up to a multiple of 32).
    #[must_use]
    pub fn compute(grid: &HeightGrid<'_>) -> Option<Self> {
        let dims = [grid.columns().checked_sub(1)?, grid.rows().checked_sub(1)?];
        if dims[0] == 0 || dims[1] == 0 || dims[0] % CHUNK_CELLS != 0 || dims[1] % CHUNK_CELLS != 0
        {
            return None;
        }
        let chunks = [dims[0] / CHUNK_CELLS, dims[1] / CHUNK_CELLS];
        let mut z = Vec::new();
        for cy in 0..chunks[1] {
            for cx in 0..chunks[0] {
                let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
                for gy in cy * CHUNK_CELLS..=(cy + 1) * CHUNK_CELLS {
                    for gx in cx * CHUNK_CELLS..=(cx + 1) * CHUNK_CELLS {
                        let v = grid.height_at(gx, gy);
                        if v <= lo {
                            lo = v;
                        }
                        if hi <= v {
                            hi = v;
                        }
                    }
                }
                z.push([lo, hi]);
            }
        }
        Some(Self { chunks, z })
    }

    /// Chunks across and down.
    #[must_use]
    pub const fn chunks(&self) -> [u32; 2] {
        self.chunks
    }
}

/// `{minX, minY, maxX, maxY, minZ, maxZ}` — the terrain volume.
#[derive(Clone, Copy, Debug)]
struct Volume {
    rect: [f32; 4],
    z: [f32; 2],
}

/// The client's chunk bounds.
fn chunk_volume(rect: [f32; 4], bounds: &ChunkBounds, chunk: [u32; 2]) -> Option<Volume> {
    let [cx, cy] = chunk;
    let idx = bounds.chunks[0].checked_mul(cy)?.checked_add(cx)?;
    let z = *bounds.z.get(usize::try_from(idx).ok()?)?;
    let fx = (cx << CHUNK_SHIFT) as f32;
    let min_x = (fx * CELL_SIZE) + rect[0];
    let max_x = min_x + CHUNK_SIZE;
    let fy = (cy << CHUNK_SHIFT) as f32;
    let max_y = rect[3] - (CELL_SIZE * fy);
    let min_y = max_y - CHUNK_SIZE;
    Some(Volume {
        rect: [min_x, min_y, max_x, max_y],
        z,
    })
}

/// The 1-D closed-interval overlap of the whole segment `[a, b]` against
/// `[lo, hi]`; NaN fails.
fn overlap(a: f32, b: f32, lo: f32, hi: f32) -> bool {
    let (mn, mx) = if a > b { (b, a) } else { (a, b) };
    let lower = if mn > lo { mn } else { lo };
    let upper = if hi > mx { mx } else { hi };
    lower <= upper
}

/// One edge of a tracer cell: a point and the edge vector.
#[derive(Clone, Copy, Debug, Default)]
struct Edge {
    p: [f32; 2],
    d: [f32; 2],
}

/// `TOP`, `BOTTOM`, `LEFT`, `RIGHT`.
fn rect_edges(r: [f32; 4]) -> [Edge; 4] {
    let w = r[2] - r[0];
    let h = r[3] - r[1];
    [
        Edge {
            p: [r[0], r[3]],
            d: [w, 0.0],
        },
        Edge {
            p: [r[2], r[1]],
            d: [-w, 0.0],
        },
        Edge {
            p: [r[0], r[1]],
            d: [0.0, h],
        },
        Edge {
            p: [r[2], r[3]],
            d: [0.0, -h],
        },
    ]
}

const TOP: usize = 0;
const BOTTOM: usize = 1;
const LEFT: usize = 2;
const RIGHT: usize = 3;

/// The client's ray tracer: a float, edge-crossing 2-D grid march. Cell row 0 is the
/// **top** (largest `y`); the `y` axis is always tried first, so a corner
/// crossing moves in `y` and then in `x` at `t = 0` — the diagonal
/// neighbour is never visited.
#[derive(Clone, Debug)]
pub struct RayTracer {
    /// The ray mode [`RayTracer::init_ray`] sets — the cells `{col0, row0,
    /// col1, row1}` (high ends exclusive) the march may visit; `None`: the
    /// whole grid.
    clip: Option<[u32; 4]>,
    remaining: f32,
    dims: [u32; 2],
    rect: [f32; 4],
    pos: [f32; 2],
    dir: [f32; 2],
    cell: [u32; 2],
    edges: [Edge; 4],
    size: [f32; 2],
}

impl RayTracer {
    /// The constructor: `rect` split into `dims` cells.
    #[must_use]
    pub fn new(rect: [f32; 4], dims: [u32; 2]) -> Self {
        Self {
            clip: None,
            remaining: 0.0,
            dims,
            rect,
            pos: [0.0; 2],
            dir: [0.0; 2],
            cell: [0; 2],
            edges: [Edge::default(); 4],
            size: [
                (rect[2] - rect[0]) / dims[0] as f32,
                (rect[3] - rect[1]) / dims[1] as f32,
            ],
        }
    }

    /// The current cell.
    #[must_use]
    pub const fn cell(&self) -> [u32; 2] {
        self.cell
    }

    /// The tile rect: `{x0, yBot, x1, yTop}` of the current
    /// cell, from the accumulated edges.
    #[must_use]
    pub const fn tile_rect(&self) -> [f32; 4] {
        [
            self.edges[LEFT].p[0],
            self.edges[BOTTOM].p[1],
            self.edges[RIGHT].p[0],
            self.edges[TOP].p[1],
        ]
    }

    /// Init `(start, end)`: direction and length, then the
    /// first cell. `false` when the segment never enters the rect.
    pub fn init(&mut self, start: [f32; 2], end: [f32; 2]) -> bool {
        let dx = end[0] - start[0];
        let dy = end[1] - start[1];
        let (mut dir, mut len) = ([dx, dy], 0.0);
        if dx != 0.0 || dy != 0.0 {
            len = (dx * dx + dy * dy).sqrt();
            dir = [dx / len, dy / len];
        }
        self.dir = dir;
        self.pos = start;
        self.remaining = len;
        self.init_tile()
    }

    /// Init `(p, d, clip)`: a
    /// ray from `p` along `d` (not normalised: the march's `t` is in units of
    /// `d`), unbounded, limited to the cells `clip ∩ rect` covers — floor at
    /// the low ends, ceiling at the high ones. Each bound keeps the grid
    /// rect's side unless `clip`'s is strictly inside it (ordered: NaN keeps
    /// the rect's). `false` when the first cell is outside that range or the
    /// ray never enters the rect.
    pub fn init_ray(&mut self, p: [f32; 2], d: [f32; 2], clip: [f32; 4]) -> bool {
        let r = self.rect;
        self.pos = p;
        self.dir = d;
        self.remaining = f32::INFINITY;
        // `y1`, `x1` take `clip`'s only when the rect's is
        // larger; `y0`, `x0` only when the rect's is smaller.
        let top = if r[3] > clip[3] { clip[3] } else { r[3] };
        let right = if r[2] > clip[2] { clip[2] } else { r[2] };
        let bottom = if r[1] < clip[1] { clip[1] } else { r[1] };
        let left = if clip[0] > r[0] { clip[0] } else { r[0] };
        self.clip = Some([
            f32_to_u32_floor((left - r[0]) / self.size[0]),
            f32_to_u32_floor((r[3] - top) / self.size[1]),
            f32_to_u32_ceil((right - r[0]) / self.size[0]),
            f32_to_u32_ceil((r[3] - bottom) / self.size[1]),
        ]);
        self.init_tile()
    }

    /// Whether the cell is one the march may visit: in the ray's clip range,
    /// else in the grid.
    fn cell_allowed(&self) -> bool {
        let [cx, cy] = self.cell;
        match self.clip {
            Some([c0, r0, c1, r1]) => c0 <= cx && r0 <= cy && cx < c1 && cy < r1,
            None => cx < self.dims[0] && cy < self.dims[1],
        }
    }

    /// The tile init.
    fn init_tile(&mut self) -> bool {
        let r = self.rect;
        let p = self.pos;
        let inside = r[0] <= p[0] && r[1] <= p[1] && p[0] < r[2] && p[1] < r[3];
        if !inside {
            if self.dir[0] == 0.0 && self.dir[1] == 0.0 {
                return false;
            }
            let e = rect_edges(r);
            let mut tb = self.remaining;
            let h0 = self.clip_edge(e[TOP], &mut tb);
            let h1 = self.clip_edge(e[BOTTOM], &mut tb);
            let h3 = self.clip_edge(e[RIGHT], &mut tb);
            let h2 = self.clip_edge(e[LEFT], &mut tb);
            if !(h0 || h1 || h3 || h2) {
                return false;
            }
            if tb > self.remaining {
                return false;
            }
            self.remaining -= tb;
            self.pos[0] += self.dir[0] * tb;
            self.pos[1] += tb * self.dir[1];
        }
        let p = &mut self.pos;
        let v = if p[0] > r[0] { p[0] } else { r[0] };
        p[0] = if r[2] > v { v } else { r[2] };
        let w = if r[3] > p[1] { p[1] } else { r[3] };
        p[1] = if r[1] < w { w } else { r[1] };
        let mut cx = f32_to_u32_floor((p[0] - r[0]) / self.size[0]);
        let mut cy = f32_to_u32_floor((r[3] - p[1]) / self.size[1]);
        let last = [self.dims[0].wrapping_sub(1), self.dims[1].wrapping_sub(1)];
        if cx >= last[0] {
            cx = last[0];
        }
        if cy >= last[1] {
            cy = last[1];
        }
        self.cell = [cx, cy];
        // The ray mode's range, tested only while a clip is set.
        if self.clip.is_some() && !self.cell_allowed() {
            return false;
        }
        let x0t = (cx as f32 * self.size[0]) + r[0];
        let y_top = r[3] - (cy as f32 * self.size[1]);
        let y_bot = y_top - self.size[1];
        let x1t = x0t + self.size[0];
        self.edges = rect_edges([x0t, y_bot, x1t, y_top]);
        true
    }

    /// The tile init's edge clip: the ray against one edge of
    /// the whole rect, keeping the nearest crossing in `tb`. Non-strict: a
    /// crossing at exactly `tb` also counts. NaN passes each test.
    fn clip_edge(&self, e: Edge, tb: &mut f32) -> bool {
        let Some((s, t)) = intersect_lines(e.p, e.d, self.pos, self.dir) else {
            return false;
        };
        if s < 0.0 || 1.0 < s || t < 0.0 || *tb < t {
            return false;
        }
        *tb = t;
        true
    }

    /// The advance's edge test and move.
    fn try_edge(&mut self, which: usize) -> bool {
        let e = self.edges[which];
        let Some((s, t)) = intersect_lines(e.p, e.d, self.pos, self.dir) else {
            return false;
        };
        if s < 0.0 || 1.0 < s || t < 0.0 || self.remaining < t {
            return false;
        }
        self.pos[0] += self.dir[0] * t;
        self.pos[1] += t * self.dir[1];
        self.remaining -= t;
        true
    }

    /// Moves every edge of the cell by `dy` in `y` or `dx` in `x`.
    fn shift(&mut self, axis: usize, by: f32) {
        for e in &mut self.edges {
            e.p[axis] += by;
        }
    }

    /// Advance: one step. `false` when the segment ends
    /// inside the current cell or the cell leaves the grid.
    pub fn advance(&mut self) -> bool {
        let dy = self.dir[1];
        let moved_y = if dy > 0.0 {
            let moved = self.try_edge(TOP);
            if moved {
                self.cell[1] = self.cell[1].wrapping_sub(1);
                self.shift(1, self.size[1]);
            }
            moved
        } else if dy < 0.0 {
            let moved = self.try_edge(BOTTOM);
            if moved {
                self.cell[1] = self.cell[1].wrapping_add(1);
                self.shift(1, -self.size[1]);
            }
            moved
        } else {
            false
        };
        if !moved_y {
            let dx = self.dir[0];
            if 0.0 < dx {
                if !self.try_edge(RIGHT) {
                    return false;
                }
                self.cell[0] = self.cell[0].wrapping_add(1);
                self.shift(0, self.size[0]);
            } else if dx < 0.0 {
                if !self.try_edge(LEFT) {
                    return false;
                }
                self.cell[0] = self.cell[0].wrapping_sub(1);
                self.shift(0, -self.size[0]);
            } else {
                return false;
            }
        }
        // The grid, or in the ray mode the clip range.
        self.cell_allowed()
    }
}

/// The terrain's segment intersection: the segment `p0 → p1` against the
/// heightfield and, when the map has water, the sea plane. `*out_t` is the
/// hit's **fraction** of the segment.
///
/// Mirrors the client's out-parameter exactly: `*out_t` may be written on a
/// miss (a triangle whose plane test passed and containment failed leaves
/// its fraction there, then the final miss writes `0.0`), except when the
/// segment never enters the terrain rect, which returns `false` untouched.
pub fn query_intersection(
    grid: &HeightGrid<'_>,
    bounds: &ChunkBounds,
    p0: Vec3,
    p1: Vec3,
    t_min: f32,
    out_t: &mut f32,
) -> bool {
    let rect = grid.rect();
    let mut outer = RayTracer::new(rect, bounds.chunks);
    if !outer.init([p0[0], p0[1]], [p1[0], p1[1]]) {
        return false;
    }
    let dx = p1[0] - p0[0];
    let dy = p1[1] - p0[1];
    let dz = p1[2] - p0[2];
    let inv = table_inv_sqrt((dx * dx + dy * dy) + dz * dz);
    let dir = [dx * inv, dy * inv, inv * dz];

    let mut plane_frac = 0.0_f32;
    let mut plane_hit = false;
    if grid.has_water() && plane_segment(&SEA_PLANE, p0, p1, dir, t_min, &mut plane_frac) {
        let y = (plane_frac * dy) + p0[1];
        let x = (plane_frac * dx) + p0[0];
        plane_hit = rect[0] <= x && rect[1] <= y && x < rect[2] && y < rect[3];
    }
    let delta = [dx, dy, dz];
    loop {
        if chunk_query(
            grid,
            bounds,
            rect,
            outer.cell(),
            p0,
            p1,
            delta,
            dir,
            t_min,
            out_t,
        ) {
            if plane_hit {
                *out_t = client_min(*out_t, plane_frac);
            }
            return true;
        }
        if !outer.advance() {
            break;
        }
    }
    if plane_hit {
        *out_t = plane_frac;
        true
    } else {
        *out_t = 0.0;
        false
    }
}

/// The per-chunk query: the chunk volume against the
/// whole segment, then a 32 × 32 march of its cells, two triangles each.
#[allow(
    clippy::too_many_arguments,
    reason = "the client routine's own argument list"
)]
fn chunk_query(
    grid: &HeightGrid<'_>,
    bounds: &ChunkBounds,
    rect: [f32; 4],
    chunk: [u32; 2],
    p0: Vec3,
    p1: Vec3,
    delta: Vec3,
    dir: Vec3,
    t_min: f32,
    out_t: &mut f32,
) -> bool {
    let Some(vol) = chunk_volume(rect, bounds, chunk) else {
        return false;
    };
    if !overlap(p0[0], p1[0], vol.rect[0], vol.rect[2])
        || !overlap(p0[1], p1[1], vol.rect[1], vol.rect[3])
        || !overlap(p0[2], p1[2], vol.z[0], vol.z[1])
    {
        return false;
    }
    let mut inner = RayTracer::new(vol.rect, [CHUNK_CELLS, CHUNK_CELLS]);
    if !inner.init([p0[0], p0[1]], [p1[0], p1[1]]) {
        return false;
    }
    let (bx, by) = (chunk[0] << CHUNK_SHIFT, chunk[1] << CHUNK_SHIFT);
    loop {
        let [cx, cy] = inner.cell();
        let (gx, gy) = (cx.wrapping_add(bx), cy.wrapping_add(by));
        let [x0, y_bot, x1, y_top] = inner.tile_rect();
        let nw = [x0, y_top, grid.height_at(gx, gy)];
        let ne = [x1, y_top, grid.height_at(gx.wrapping_add(1), gy)];
        let sw = [x0, y_bot, grid.height_at(gx, gy.wrapping_add(1))];
        let se = [
            x1,
            y_bot,
            grid.height_at(gx.wrapping_add(1), gy.wrapping_add(1)),
        ];
        if plane_segment(&plane_from_3(nw, ne, sw), p0, p1, dir, t_min, out_t) {
            let f = *out_t;
            let x = (delta[0] * f) + p0[0];
            if !(nw[0] > x) {
                let y = (f * delta[1]) + p0[1];
                if !(nw[1] < y) && !((y - ne[1]) < (x - ne[0])) {
                    return true;
                }
            }
        }
        if plane_segment(&plane_from_3(ne, se, sw), p0, p1, dir, t_min, out_t) {
            let f = *out_t;
            let x = (delta[0] * f) + p0[0];
            if !(ne[0] < x) {
                let y = (f * delta[1]) + p0[1];
                if !(se[1] > y) && !((y - sw[1]) > (x - sw[0])) {
                    return true;
                }
            }
        }
        if !inner.advance() {
            return false;
        }
    }
}

/// The terrain intersection query `(terrain, o, d, t)`: the ray
/// `o + t·d` capped at [`TERRAIN_RAY_CAP`] (a NaN `*t` becomes the cap, as in
/// the client), [`query_intersection`] over it, then `*t = frac · L` on a hit.
/// `*t` is untouched on a miss.
pub fn ray_on_terrain(
    grid: &HeightGrid<'_>,
    bounds: &ChunkBounds,
    o: Vec3,
    d: Vec3,
    t: &mut f32,
) -> bool {
    let t_in = *t;
    let len = if t_in < TERRAIN_RAY_CAP {
        t_in
    } else {
        TERRAIN_RAY_CAP
    };
    let end = [
        (d[0] * len) + o[0],
        (d[1] * len) + o[1],
        (len * d[2]) + o[2],
    ];
    let mut frac = 0.0_f32;
    if !query_intersection(grid, bounds, o, end, 0.0, &mut frac) {
        return false;
    }
    *t = frac * len;
    true
}

#[cfg(test)]
mod ray_tests;
