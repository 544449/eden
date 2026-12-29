//! The path flood map → the flood: the terrain's
//! walkable region around each start point, traced into boundary segments
//! (the client's flood).
//!
//! # Precision
//!
//! | routine | where it rounds |
//! |---|---|
//! | ctor | the grid rect: `f32(gw)·96 + left`, one store; `left`, `top` one op |
//! | per-triangle | each edge component one subtraction stored; each normal component `a·b − c·d`, one store; the squared length two adds, one store; the inverse-sqrt table; `n_z·r` one store; `acos` on `f64`, **compared unrounded** |
//! | start cell | `(x − left)/96` two ops, one store; the triangle pick sums two stored `f32` differences and compares with `1.0` |
//! | the start-point block in the ctor | `(top − y)/96`, one store, then a float-to-unsigned floor |
//! | edge trace | `left + f32(x)·96`: the product is exact, one rounding |
//! | simplifier | every difference stored; cross, dot, `\|d\|²` products summed, one store; the inverse table; `sqrt` in `f64`; the corner ratio `dot²/(\|a\|²·\|b\|²)` one store; float-to-int under [`IntensityRounding`] |
//! | segment emit | `f32`s widened to `f64`; `dx`, `dy` one `f64` subtraction each |
//!
//! The ray tracer is
//! [`eden_compat::pick::terrain::RayTracer`]; it only picks cells.

use std::cmp::Ordering;
use std::collections::HashMap;

use eden_compat::client_random::ClientRandom;
use eden_compat::pick::terrain::RayTracer;
use eden_compat::table_math::{f32_to_u32_floor, table_inv, table_inv_sqrt};

use super::{PathBloatError, Segment};
use crate::map::bloat::IntensityRounding;
use crate::map::bloat::props::round_to_int;

/// World units per terrain cell.
const CELL: f32 = 96.0;
/// [`CELL`] as `f64`.
const CELL_F64: f64 = 96.0;
/// The ring of cells the flood grid adds on each side.
const BORDER: u32 = 2;
/// The triangles of one cell.
const TRIS_PER_CELL: usize = 2;
/// A triangle that cannot be walked.
pub(super) const TRI_BLOCKED: u32 = 0x01;
/// A triangle too steep to enter except from a similar slope.
pub(super) const TRI_STEEP: u32 = 0x02;
/// A triangle the flood reached.
pub(super) const TRI_VISITED: u32 = 0x04;
/// A seed cell: a start point or a portal line.
pub(super) const TRI_SEED: u32 = 0x10;
/// Near a seed: the simplifier checks its rays.
pub(super) const TRI_NEAR_SEED: u32 = 0x20;
/// A seed cell's triangles: [`TRI_SEED`] | [`TRI_NEAR_SEED`], assigned.
const TRI_SEED_CELL: u32 = TRI_SEED | TRI_NEAR_SEED;
/// On a traced point: the polyline ends (the segment emit).
const POINT_END: u32 = 0x40;
/// [`TRI_BLOCKED`] | [`TRI_VISITED`]: a neighbour the flood does not push.
const TRI_CLOSED: u32 = TRI_BLOCKED | TRI_VISITED;
/// The border's triangle angle, π/2 as an `f32` (`0x3fc90fdb`).
const BORDER_ANGLE: f32 = f32::from_bits(0x3fc9_0fdb);
/// The block mark's reach on each side of the seed cell.
const BLOCK_BEFORE: u32 = 2;
/// One past the block mark's reach.
const BLOCK_AFTER: u32 = 3;
/// A height below which (the game's `z` is down) a triangle is "under water" when
/// all three corners are.
const WATER_DEPTH: f32 = 40.0;
/// The start cell's triangle pick: tri 1 past this sum.
const DIAGONAL: f64 = 1.0;
/// The edge trace's search: at most this many turns (asserted past it).
const MAX_TURN: usize = 4;
/// The simplifier's deviation limit, squared: 136².
const MAX_DEVIATION_SQ: f32 = 18_496.0;
/// The simplifier's accumulated deviation limit.
const MAX_DEVIATION_SUM: f32 = 300.0;
/// Consecutive failed candidates that end a search.
const MAX_STRIKES: u32 = 7;
/// The corner ratio above which a corner is relaxed.
const CORNER_SHARP: f32 = 0.75;
/// The ratio above which a corner with a short leg is relaxed (the `f32`
/// `0x3effffff`, as `f64`).
const CORNER_SHORT: f64 = 0.499_999_970_197_677_6;
/// Fewer kept points than this: no polyline.
const MIN_POINTS: usize = 4;
/// Fewer traced points than this: nothing to simplify.
const MIN_TRACE: usize = 3;
/// Portal points come in pairs.
const PAIR: usize = 2;

/// The slope thresholds of one level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Angles {
    /// Steeper is steep ([`TRI_STEEP`]).
    pub walk: f32,
    /// Steeper is blocked ([`TRI_BLOCKED`]).
    pub wall: f32,
    /// A steep triangle is entered from one whose angle differs by less.
    pub step: f32,
}

/// Levels below this use the gentle angles.
const STEEP_LEVEL: u32 = 2;
/// 30°, 35°, 15° (`0x3f060a92`, `0.6108653`, `0.2617994`).
const GENTLE: Angles = Angles {
    walk: f32::from_bits(0x3f06_0a92),
    wall: f32::from_bits(0x3f1c_61ab),
    step: f32::from_bits(0x3e86_0a92),
};
/// 40°, 45°, 10° (`0x3f32b8c3`, `0.7853982`, `0.17453294`).
const STEEP: Angles = Angles {
    walk: f32::from_bits(0x3f32_b8c3),
    wall: f32::from_bits(0x3f49_0fdb),
    step: f32::from_bits(0x3e32_b8c3),
};

/// The angles of `level` (`MapParams flags >> 24`).
pub(super) const fn angles(level: u32) -> Angles {
    if level < STEEP_LEVEL { GENTLE } else { STEEP }
}

/// One triangle of the grid.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Tri {
    /// Its slope, `acos` of the normal's `z`, stored.
    pub angle: f32,
    /// [`TRI_BLOCKED`] and the other bits.
    pub flags: u32,
}

/// What the flood reads.
pub(super) struct FloodInput<'a> {
    /// `MapParams flags >> 24`.
    pub level: u32,
    /// `MapParams flags & 1`: at or below `z = 0` is walkable.
    pub water: bool,
    /// Terrain cells `(dim_x, dim_y)`.
    pub dims: (u32, u32),
    /// `dim_x · dim_y` heights, row-major, row 0 at `origin.y`.
    pub heights: &'a [f32],
    /// `(rect.min_x, rect.max_y)`.
    pub origin: [f32; 2],
    /// The stage-1 start points.
    pub starts: &'a [[f32; 2]],
    /// The props' portal points, in pairs.
    pub portals: &'a [[f32; 2]],
}

/// The flood grid: the terrain's cells plus a ring of blocked ones.
pub(super) struct Grid {
    /// Cells across (`dim_x + 2`).
    pub width: u32,
    /// Cells down (`dim_y + 2`).
    pub height: u32,
    /// `{left, bottom, right, top}`.
    pub rect: [f32; 4],
    /// Two per cell, row-major.
    pub tris: Vec<Tri>,
}

impl Grid {
    /// The index of cell `(x, y)`'s triangle 0.
    fn cell(&self, x: u32, y: u32) -> usize {
        to_usize(y)
            .saturating_mul(to_usize(self.width))
            .saturating_add(to_usize(x))
            .saturating_mul(TRIS_PER_CELL)
    }

    fn tri(&self, i: usize) -> Result<Tri, PathBloatError> {
        self.tris
            .get(i)
            .copied()
            .ok_or(PathBloatError::FloodOutside)
    }

    fn flags_mut(&mut self, i: usize) -> Result<&mut u32, PathBloatError> {
        self.tris
            .get_mut(i)
            .map(|t| &mut t.flags)
            .ok_or(PathBloatError::FloodOutside)
    }

    /// The block mark: [`TRI_NEAR_SEED`] over the 5×5 window,
    /// then the cell itself assigned [`TRI_SEED_CELL`].
    fn mark_block(&mut self, cx: u32, cy: u32) {
        let x0 = cx.saturating_sub(BLOCK_BEFORE);
        let y0 = cy.saturating_sub(BLOCK_BEFORE);
        let x1 = cx.saturating_add(BLOCK_AFTER).min(self.width);
        let y1 = cy.saturating_add(BLOCK_AFTER).min(self.height);
        for y in y0..y1 {
            for x in x0..x1 {
                let i = self.cell(x, y);
                for t in self.tris.iter_mut().skip(i).take(TRIS_PER_CELL) {
                    t.flags |= TRI_NEAR_SEED;
                }
            }
        }
        if x0 <= cx && y0 <= cy && cx < x1 && cy < y1 {
            let i = self.cell(cx, cy);
            for t in self.tris.iter_mut().skip(i).take(TRIS_PER_CELL) {
                t.flags = TRI_SEED_CELL;
            }
        }
    }

    /// A new ray tracer over the grid.
    fn tracer(&self) -> RayTracer {
        RayTracer::new(self.rect, [self.width, self.height])
    }
}

fn to_usize(v: u32) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

/// An f64 value stored as `f32`.
#[allow(clippy::cast_possible_truncation, reason = "the client stores an f32")]
const fn store(value: f64) -> f32 {
    value as f32
}

/// The per-triangle passability: `p` is the corner whose depth
/// the water rule reads.
#[allow(
    clippy::many_single_char_names,
    reason = "the client's corners p, q, r, angles a, length s"
)]
fn classify(a: Angles, water: bool, p: [f32; 3], q: [f32; 3], r: [f32; 3]) -> Tri {
    let sub = |u: f32, v: f32| store(f64::from(u) - f64::from(v));
    // e1 = p − q, e2 = r − q, each component stored.
    let e1 = [sub(p[0], q[0]), sub(p[1], q[1]), sub(p[2], q[2])].map(f64::from);
    let e2 = [sub(r[0], q[0]), sub(r[1], q[1]), sub(r[2], q[2])].map(f64::from);
    let n_z = f64::from(store(e2[0] * e1[1] - e1[0] * e2[1]));
    let n_y = f64::from(store(e2[2] * e1[0] - e2[0] * e1[2]));
    let n_x = f64::from(store(e2[1] * e1[2] - e2[2] * e1[1]));
    let s = store(n_x * n_x + n_y * n_y + n_z * n_z);
    let inv = f64::from(table_inv_sqrt(s));
    let angle = f64::from(-store(n_z * inv)).acos();
    Tri {
        angle: store(angle),
        flags: flags(a, water, [p[2], q[2], r[2]], angle),
    }
}

/// The per-triangle routine's tests on the corner depths (`p`'s first, the
/// water rule's) and the unrounded angle. Every compare there puts an
/// unordered result on the not-taken side, and each NaN
/// decision is the predicate's below: a NaN depth is not at or below zero
/// and not deep; a NaN angle is neither a wall
/// nor steep, so it is walkable. Infinities
/// are ordered and compare as values.
fn flags(a: Angles, water: bool, depths: [f32; 3], angle: f64) -> u32 {
    let at_or_below_zero = |z: f32| !z.is_nan() && z >= 0.0;
    let deep = |z: f32| !z.is_nan() && z > WATER_DEPTH;
    let past = |limit: f32| !angle.is_nan() && angle > f64::from(limit);
    let [p, q, r] = depths;
    if water && at_or_below_zero(p) {
        0
    } else if (deep(p) && deep(q) && deep(r)) || past(a.wall) {
        TRI_BLOCKED
    } else if past(a.walk) {
        TRI_STEEP
    } else {
        0
    }
}

/// The height-map passability over the interior cells, the
/// copied last column and row, and the border — the border
/// comes later in the client, after the marks; [`build_grid`] orders it.
fn passability(grid: &mut Grid, input: &FloodInput<'_>) -> Result<(), PathBloatError> {
    let a = angles(input.level);
    let (dim_x, _) = input.dims;
    let dx = to_usize(dim_x);
    let h = |i: usize| input.heights.get(i).copied().ok_or(PathBloatError::Heights);
    for y in 1..grid.height.saturating_sub(BORDER) {
        let row = to_usize(y.saturating_sub(1)).saturating_mul(dx);
        for x in 1..grid.width.saturating_sub(BORDER) {
            let i = row.saturating_add(to_usize(x.saturating_sub(1)));
            let below = i.saturating_add(dx);
            let pa = [0.0, 0.0, h(i)?];
            let pb = [CELL, 0.0, h(i.saturating_add(1))?];
            let pc = [0.0, -CELL, h(below)?];
            let pd = [CELL, -CELL, h(below.saturating_add(1))?];
            let at = grid.cell(x, y);
            let pair = [
                classify(a, input.water, pa, pb, pc),
                classify(a, input.water, pb, pd, pc),
            ];
            store_cell(grid, at, pair);
        }
        let last = grid.width.saturating_sub(BORDER);
        let from = grid.cell(last.saturating_sub(1), y);
        let pair = cell_pair(grid, from)?;
        let to = grid.cell(last, y);
        store_cell(grid, to, pair);
    }
    let last_row = grid.height.saturating_sub(BORDER);
    for x in 1..=grid.width.saturating_sub(BORDER) {
        let pair = cell_pair(grid, grid.cell(x, last_row.saturating_sub(1)))?;
        let to = grid.cell(x, last_row);
        store_cell(grid, to, pair);
    }
    Ok(())
}

fn cell_pair(grid: &Grid, at: usize) -> Result<[Tri; 2], PathBloatError> {
    Ok([grid.tri(at)?, grid.tri(at.saturating_add(1))?])
}

fn store_cell(grid: &mut Grid, at: usize, pair: [Tri; 2]) {
    for (slot, t) in grid.tris.iter_mut().skip(at).zip(pair) {
        *slot = t;
    }
}

/// The border: every border cell's two triangles blocked at π/2.
fn border(grid: &mut Grid) {
    let blocked = Tri {
        angle: BORDER_ANGLE,
        flags: TRI_BLOCKED,
    };
    let (w, h) = (grid.width, grid.height);
    for y in 0..h {
        for x in 0..w {
            if x == 0 || y == 0 || x.saturating_add(1) == w || y.saturating_add(1) == h {
                let at = grid.cell(x, y);
                store_cell(grid, at, [blocked; 2]);
            }
        }
    }
}

/// The portal raster: each portal pair walked by the ray tracer, every visited cell
/// blocked around (the block mark).
fn portal_raster(grid: &mut Grid, portals: &[[f32; 2]]) -> Result<(), PathBloatError> {
    if !portals.len().is_multiple_of(PAIR) {
        return Err(PathBloatError::OddPortalPoints);
    }
    let mut tracer = grid.tracer();
    for pair in portals.as_chunks::<PAIR>().0 {
        let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else {
            continue;
        };
        let mut ok = tracer.init(a, b);
        while ok {
            let [cx, cy] = tracer.cell();
            grid.mark_block(cx, cy);
            ok = tracer.advance();
        }
    }
    Ok(())
}

/// The ctor's start-point block: the clamped point's cell, `(x, y)`.
fn start_block(rect: [f32; 4], start: [f32; 2]) -> (u32, u32) {
    let [left, bottom, right, top] = rect;
    let above_left = if left < start[0] { start[0] } else { left };
    let px = if above_left < right {
        above_left
    } else {
        right
    };
    let above_bottom = if bottom < start[1] { start[1] } else { bottom };
    let py = if above_bottom < top {
        above_bottom
    } else {
        top
    };
    let row = f32_to_u32_floor(store((f64::from(top) - f64::from(py)) / CELL_F64));
    let col = f32_to_u32_floor(store((f64::from(px) - f64::from(left)) / CELL_F64));
    (col, row)
}

/// The start cell's triangle, as an index into the grid.
fn start_tri(grid: &Grid, s: [f32; 2]) -> Result<usize, PathBloatError> {
    let [left, _, _, top] = grid.rect;
    let fx = store((f64::from(s[0]) - f64::from(left)) / CELL_F64);
    let fy = store((f64::from(top) - f64::from(s[1])) / CELL_F64);
    // The client's float-to-unsigned floor requires a value `>= 0`: a start point left of or
    // above the grid stops the client.
    if !(fx >= 0.0 && fy >= 0.0) {
        return Err(PathBloatError::StartOutside);
    }
    let ix = f32_to_u32_floor(fx);
    let iy = f32_to_u32_floor(fy);
    if ix >= grid.width || iy >= grid.height {
        return Err(PathBloatError::StartOutside);
    }
    #[allow(clippy::cast_precision_loss, reason = "the client's int → f32 store")]
    let (gx, gy) = (ix as f32, iy as f32);
    let ax = store(f64::from(fx) - f64::from(gx));
    let ay = store(f64::from(fy) - f64::from(gy));
    let second = f64::from(ax) + f64::from(ay) > DIAGONAL;
    Ok(grid.cell(ix, iy).saturating_add(usize::from(second)))
}

/// Builds the grid: passability, the portal raster, the start blocks, the
/// border — in the ctor's order.
pub(super) fn build_grid(input: &FloodInput<'_>) -> Result<Grid, PathBloatError> {
    let (dim_x, dim_y) = input.dims;
    if dim_x < BORDER || dim_y < BORDER {
        return Err(PathBloatError::Heights);
    }
    let width = dim_x.saturating_add(BORDER);
    let height = dim_y.saturating_add(BORDER);
    let cells = to_usize(width).saturating_mul(to_usize(height));
    if input.heights.len() != to_usize(dim_x).saturating_mul(to_usize(dim_y)) {
        return Err(PathBloatError::Heights);
    }
    let left = store(f64::from(input.origin[0]) - CELL_F64);
    let top = store(f64::from(input.origin[1]) + CELL_F64);
    let right = store(f64::from(width) * CELL_F64 + f64::from(left));
    let bottom = store(f64::from(top) - f64::from(height) * CELL_F64);
    let mut grid = Grid {
        width,
        height,
        rect: [left, bottom, right, top],
        tris: vec![Tri::default(); cells.saturating_mul(TRIS_PER_CELL)],
    };
    passability(&mut grid, input)?;
    portal_raster(&mut grid, input.portals)?;
    for &s in input.starts {
        let (cx, cy) = start_block(grid.rect, s);
        grid.mark_block(cx, cy);
    }
    border(&mut grid);
    Ok(grid)
}

/// The three neighbours the flood fill tries, in its order.
fn neighbours(grid: &Grid, t: usize) -> [usize; 3] {
    let row = to_usize(grid.width).saturating_mul(TRIS_PER_CELL);
    let third = if t.is_multiple_of(TRIS_PER_CELL) {
        t.wrapping_sub(row).wrapping_add(1)
    } else {
        t.wrapping_add(row).wrapping_sub(1)
    };
    [t.wrapping_sub(1), t.wrapping_add(1), third]
}

/// The flood fill: marks [`TRI_VISITED`] over every
/// triangle reachable from `start`. The client's queue order does not reach
/// the visited set. Whether it marked any triangle not marked before.
fn flood_fill(grid: &mut Grid, start: usize, step: f32) -> Result<bool, PathBloatError> {
    if grid.tri(start)?.flags & TRI_BLOCKED != 0 {
        return Ok(false);
    }
    let mut marked = false;
    let mut stack = vec![start];
    while let Some(t) = stack.pop() {
        let here = grid.tri(t)?;
        if here.flags & TRI_VISITED != 0 {
            continue;
        }
        *grid.flags_mut(t)? |= TRI_VISITED;
        marked = true;
        for n in neighbours(grid, t) {
            let there = grid.tri(n)?;
            // `|a − b|` stored as `f32`, then `step` compared: pushed unless
            // `step <= d` (a NaN is pushed).
            let d = (here.angle - there.angle).abs();
            let close = step.partial_cmp(&d) != Some(Ordering::Less)
                && step.partial_cmp(&d) != Some(Ordering::Equal);
            if there.flags & TRI_CLOSED == 0 && (there.flags & TRI_STEEP == 0 || close) {
                stack.push(n);
            }
        }
    }
    Ok(marked)
}

/// A lattice edge between a visited and an unvisited triangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Edge {
    from: (i64, i64),
    to: (i64, i64),
    dir: usize,
    tri: usize,
}

/// The edges in insertion order, found by exact key (the client's hash
/// table appends to its global list).
/// A lattice corner `(x, y)`, `y` down.
type Corner = (i64, i64);

#[derive(Default)]
struct Edges {
    list: Vec<Option<Edge>>,
    index: HashMap<(Corner, Corner), usize>,
    first: usize,
    live: usize,
}

impl Edges {
    fn add(&mut self, e: Edge) {
        self.index.insert((e.from, e.to), self.list.len());
        self.list.push(Some(e));
        self.live = self.live.saturating_add(1);
    }

    fn take_first(&mut self) -> Option<Edge> {
        while let Some(slot) = self.list.get_mut(self.first) {
            self.first = self.first.saturating_add(1);
            if let Some(e) = slot.take() {
                self.index.remove(&(e.from, e.to));
                self.live = self.live.saturating_sub(1);
                return Some(e);
            }
        }
        None
    }

    fn take(&mut self, from: (i64, i64), to: (i64, i64)) -> Option<Edge> {
        let at = self.index.remove(&(from, to))?;
        self.live = self.live.saturating_sub(1);
        self.list.get_mut(at)?.take()
    }
}

/// The edge scan after a flood: pass 1 over every visited triangle 0, pass 2
/// over every visited triangle 1, rows then columns of the interior.
fn scan_edges(grid: &Grid) -> Result<Edges, PathBloatError> {
    let mut edges = Edges::default();
    let visited = |i: usize| grid.tri(i).map(|t| t.flags & TRI_VISITED != 0);
    let row = to_usize(grid.width).saturating_mul(TRIS_PER_CELL);
    for pass in 0..TRIS_PER_CELL {
        for r in 1..grid.height.saturating_sub(1) {
            for c in 1..grid.width.saturating_sub(1) {
                let t = grid.cell(c, r).saturating_add(pass);
                if !visited(t)? {
                    continue;
                }
                let (c0, r0) = (i64::from(c), i64::from(r));
                let (c1, r1) = (c0.saturating_add(1), r0.saturating_add(1));
                // `(other triangle, from, to, dir)` in the client's order.
                let tests = if pass == 0 {
                    [
                        (t.saturating_add(1), (c1, r0), (c0, r1), 5),
                        (t.wrapping_sub(1), (c0, r1), (c0, r0), 2),
                        (t.wrapping_sub(row).wrapping_add(1), (c0, r0), (c1, r0), 0),
                    ]
                } else {
                    [
                        (t.saturating_add(1), (c1, r0), (c1, r1), 3),
                        (t.wrapping_sub(1), (c0, r1), (c1, r0), 4),
                        (t.wrapping_add(row).wrapping_sub(1), (c1, r1), (c0, r1), 1),
                    ]
                };
                for (other, from, to, dir) in tests {
                    if !visited(other)? {
                        edges.add(Edge {
                            from,
                            to,
                            dir,
                            tri: t,
                        });
                    }
                }
            }
        }
    }
    Ok(edges)
}

/// The edge trace's turn tables.
const NEXT: [[usize; 5]; 6] = [
    [5, 3, 0, 4, 2],
    [4, 2, 1, 5, 3],
    [0, 4, 2, 1, 5],
    [1, 5, 3, 0, 4],
    [3, 0, 4, 2, 1],
    [2, 1, 5, 3, 0],
];
const STEP_X: [[i64; 5]; 6] = [
    [-1, 0, 1, 1, 0],
    [1, 0, -1, -1, 0],
    [1, 1, 0, -1, -1],
    [-1, -1, 0, 1, 1],
    [0, 1, 1, 0, -1],
    [0, -1, -1, 0, 1],
];
const STEP_Y: [[i64; 5]; 6] = [
    [1, 1, 0, -1, -1],
    [-1, -1, 0, 1, 1],
    [0, -1, -1, 0, 1],
    [0, 1, 1, 0, -1],
    [1, 0, -1, -1, 0],
    [-1, 0, 1, 1, 0],
];

/// The edge trace's triangle offsets per direction (`g2` = two rows of
/// triangles).
#[allow(
    clippy::arithmetic_side_effects,
    reason = "g2 = 2 · a u32 width: every term is far inside i64"
)]
fn offsets(width: u32) -> [[i64; 6]; 6] {
    let g2 = i64::from(width) * 2;
    [
        [0, 1, 2, 3 - g2, 2 - g2, 1 - g2],
        [0, -1, -2, g2 - 3, g2 - 2, g2 - 1],
        [0, 1 - g2, -g2, -g2 - 1, -2, -1],
        [0, g2 - 1, g2, g2 + 1, 2, 1],
        [0, 1, 2 - g2, 1 - g2, -g2, -1],
        [0, -1, g2 - 2, g2 - 1, g2, 1],
    ]
}

/// A point of a traced polyline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TracePoint {
    pub x: f32,
    pub y: f32,
    pub flags: u32,
}

fn offset(t: usize, by: i64) -> usize {
    let t = i64::try_from(t).unwrap_or(i64::MAX);
    usize::try_from(t.saturating_add(by)).unwrap_or(usize::MAX)
}

#[allow(clippy::cast_precision_loss, reason = "the client's u32 → f32")]
fn lattice(v: i64) -> f32 {
    v as f32
}

/// A closed lattice loop: each corner and the flags of the triangle the walk
/// stood on there.
type LatticeLoop = Vec<(Corner, u32)>;

/// One closed loop of the edge trace's walk from `e0`, consuming its edges.
fn trace_loop(grid: &Grid, edges: &mut Edges, e0: Edge) -> Result<LatticeLoop, PathBloatError> {
    let off = offsets(grid.width);
    let mut pts = vec![(e0.from, grid.tri(e0.tri)?.flags)];
    let (mut at, mut dir, mut t) = (e0.to, e0.dir, e0.tri);
    loop {
        pts.push((at, grid.tri(t)?.flags));
        let row = off.get(dir).ok_or(PathBloatError::Trace)?;
        let mut k = 0_usize;
        loop {
            let probe = offset(
                t,
                *row.get(k.saturating_add(1)).ok_or(PathBloatError::Trace)?,
            );
            if grid.tri(probe)?.flags & TRI_VISITED == 0 {
                break;
            }
            k = k.saturating_add(1);
            if k > MAX_TURN {
                return Err(PathBloatError::Trace);
            }
        }
        let pick = |table: &[[i64; 5]; 6]| table.get(dir).and_then(|r| r.get(k)).copied();
        let next = NEXT
            .get(dir)
            .and_then(|r| r.get(k))
            .copied()
            .ok_or(PathBloatError::Trace)?;
        t = offset(t, *row.get(k).ok_or(PathBloatError::Trace)?);
        let to = (
            at.0.saturating_add(pick(&STEP_X).ok_or(PathBloatError::Trace)?),
            at.1.saturating_add(pick(&STEP_Y).ok_or(PathBloatError::Trace)?),
        );
        if (at, to) == (e0.from, e0.to) {
            return Ok(pts);
        }
        edges.take(at, to).ok_or(PathBloatError::Trace)?;
        at = to;
        dir = next;
    }
}

/// The edge trace: every edge into closed polylines,
/// each simplified; kept polylines appended to `polys`, each followed by its
/// terminator.
fn trace_edges(
    grid: &Grid,
    tracer: &mut RayTracer,
    mut edges: Edges,
    rounding: IntensityRounding,
    polys: &mut Vec<TracePoint>,
) -> Result<(), PathBloatError> {
    let [left, _, _, top] = grid.rect;
    while let Some(e0) = edges.take_first() {
        let lattice_pts = trace_loop(grid, &mut edges, e0)?;
        let mut pts: Vec<TracePoint> = lattice_pts
            .iter()
            .map(|&((x, y), flags)| TracePoint {
                x: store(f64::from(left) + f64::from(lattice(x)) * CELL_F64),
                y: store(f64::from(top) - f64::from(lattice(y)) * CELL_F64),
                flags,
            })
            .collect();
        let n = simplify(grid, tracer, &mut pts, rounding)?;
        if n != 0 {
            polys.extend(pts.iter().take(n));
            polys.push(TracePoint {
                x: 0.0,
                y: 0.0,
                flags: POINT_END,
            });
        }
    }
    if edges.live != 0 {
        return Err(PathBloatError::Trace);
    }
    Ok(())
}

#[allow(
    clippy::float_cmp,
    reason = "the client compares exactly; NaN is unequal"
)]
fn same_xy(a: TracePoint, b: TracePoint) -> bool {
    a.x == b.x && a.y == b.y
}

/// Whether the ray `a → e` crosses a seed cell (the simplifier's flag-0x20
/// test).
fn crosses_seed(grid: &Grid, tracer: &mut RayTracer, a: TracePoint, e: TracePoint) -> bool {
    let mut ok = tracer.init([a.x, a.y], [e.x, e.y]);
    while ok {
        let [cx, cy] = tracer.cell();
        let at = grid.cell(cx, cy);
        let seed = |i: usize| grid.tris.get(i).is_some_and(|t| t.flags & TRI_SEED != 0);
        if seed(at) || seed(at.saturating_add(1)) {
            return true;
        }
        ok = tracer.advance();
    }
    false
}

/// Whether candidate `e` fails for anchor `a` (a "strike"): some point
/// between them is right of `a → e`, too far from it, too far in sum, or
/// near a seed with the ray crossing one.
fn strike(grid: &Grid, tracer: &mut RayTracer, pts: &[TracePoint], a: usize, e: usize) -> bool {
    let (Some(&pa), Some(&pe)) = (pts.get(a), pts.get(e)) else {
        return true;
    };
    let sub = |u: f32, v: f32| store(f64::from(u) - f64::from(v));
    let dxe = f64::from(sub(pe.x, pa.x));
    let dye = f64::from(sub(pe.y, pa.y));
    let mut sum = 0.0_f32;
    for &pm in pts.get(a.saturating_add(1)..e).unwrap_or_default() {
        let mxd = f64::from(sub(pm.x, pa.x));
        let myd = f64::from(sub(pm.y, pa.y));
        if store(myd * dxe - mxd * dye) < 0.0 {
            return true;
        }
        let inv = f64::from(table_inv(store(dxe * dxe + dye * dye)));
        // Clamped to `[0, 1]`; a NaN passes both compares unchanged.
        let t = store(f64::from(store(mxd * dxe + myd * dye)) * inv).clamp(0.0, 1.0);
        let t = f64::from(t);
        let off_y = f64::from(store(myd - f64::from(store(dye * t))));
        let off_x = f64::from(store(mxd - f64::from(store(dxe * t))));
        let dist_sq = store(off_x * off_x + off_y * off_y);
        if MAX_DEVIATION_SQ < dist_sq {
            return true;
        }
        let dev = store(f64::from(dist_sq).sqrt());
        sum = store(f64::from(dev) + f64::from(sum));
        if sum > MAX_DEVIATION_SUM {
            return true;
        }
        if pm.flags & TRI_NEAR_SEED != 0 && crosses_seed(grid, tracer, pa, pe) {
            return true;
        }
    }
    false
}

/// The simplifier, in place: the number of points kept, or 0
/// when fewer than four remain.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "a, e, w and out stay below pts.len(); w > 1 before w − 2"
)]
fn simplify(
    grid: &Grid,
    tracer: &mut RayTracer,
    pts: &mut [TracePoint],
    rounding: IntensityRounding,
) -> Result<usize, PathBloatError> {
    let n = pts.len();
    if n < MIN_TRACE {
        return Ok(0);
    }
    let sub = |u: f32, v: f32| f64::from(store(f64::from(u) - f64::from(v)));
    // `w` is the next write slot; the last kept point is `w − 1`.
    let mut w = 1_usize;
    let mut a = 0_usize;
    while a + 1 < n {
        let mut strikes = 0;
        let mut good = a + 1;
        let mut e = a + 2;
        while e < n {
            if strike(grid, tracer, pts, a, e) {
                strikes += 1;
                if strikes == MAX_STRIKES {
                    break;
                }
            } else {
                strikes = 0;
                good = e;
            }
            e += 1;
        }
        let chosen = pts.get(good).copied().unwrap_or(TracePoint {
            x: 0.0,
            y: 0.0,
            flags: 0,
        });
        let last = pts.get(w - 1).copied().unwrap_or(chosen);
        if !same_xy(chosen, last) {
            let mut merged = false;
            if w > 1 {
                let prev = pts.get(w - 2).copied().unwrap_or(last);
                let u1 = sub(prev.x, last.x);
                let u2 = sub(prev.y, last.y);
                let v1 = sub(last.x, chosen.x);
                let v2 = sub(last.y, chosen.y);
                #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
                if store(u1 * v2 - u2 * v1) == 0.0 {
                    if let Some(slot) = pts.get_mut(w - 1) {
                        *slot = chosen;
                    }
                    merged = true;
                    // A client assertion: a collinear merge that
                    // lands back on the point before.
                    if same_xy(chosen, prev) {
                        return Err(PathBloatError::Trace);
                    }
                }
            }
            if !merged {
                if let Some(slot) = pts.get_mut(w) {
                    *slot = chosen;
                }
                w += 1;
            }
        }
        a = good;
    }
    if w < MIN_POINTS {
        return Ok(0);
    }
    relax_corners(pts, w, rounding);
    let mut out = 1_usize;
    for i in 1..w {
        let (Some(&c), Some(&prev)) = (pts.get(i), pts.get(out - 1)) else {
            break;
        };
        if !same_xy(c, prev) {
            if let Some(slot) = pts.get_mut(out) {
                *slot = c;
            }
            out += 1;
        }
    }
    Ok(if out < MIN_POINTS { 0 } else { out })
}

/// The simplifier's second pass: each corner `p` between `q` and `r` (the
/// last point wraps to the first) moves onto the longer leg when it is
/// sharp, or nearly so with a short leg; both coordinates then round to
/// integers.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::many_single_char_names,
    reason = "n >= 4 kept points; the client's corner p between q and r, leg (u, v), factor k"
)]
fn relax_corners(pts: &mut [TracePoint], n: usize, rounding: IntensityRounding) {
    let last = n - 1;
    let sub = |u: f32, v: f32| f64::from(store(f64::from(u) - f64::from(v)));
    let mut q_at = 0;
    for p_at in 1..last {
        let r_at = if p_at + 1 == last { 0 } else { p_at + 1 };
        let (Some(&q), Some(&p), Some(&r)) = (pts.get(q_at), pts.get(p_at), pts.get(r_at)) else {
            return;
        };
        q_at = p_at;
        let (a1, a2) = (sub(q.x, p.x), sub(q.y, p.y));
        let (b1, b2) = (sub(r.x, p.x), sub(r.y, p.y));
        let dot = store(a1 * b1 + a2 * b2);
        // Not above zero (or NaN): kept.
        if dot.partial_cmp(&0.0) != Some(Ordering::Greater) {
            continue;
        }
        let dot = f64::from(dot);
        let la = store(a1 * a1 + a2 * a2);
        let lb = store(b1 * b1 + b2 * b2);
        let c2 = store(dot * dot / (f64::from(la) * f64::from(lb)));
        let sharp = CORNER_SHARP < c2;
        let short =
            CORNER_SHORT < f64::from(c2) && (la <= MAX_DEVIATION_SQ || lb <= MAX_DEVIATION_SQ);
        if !(sharp || short) {
            continue;
        }
        // `la <= lb` (or NaN): project onto `p → r`.
        let (k, u, v) = if lb < la {
            (store(dot / f64::from(la)), a1, a2)
        } else {
            (store(dot / f64::from(lb)), b1, b2)
        };
        let k = f64::from(k);
        let ny = store(f64::from(store(v * k)) + f64::from(p.y));
        let nx = store(f64::from(store(u * k)) + f64::from(p.x));
        if let Some(slot) = pts.get_mut(p_at) {
            slot.x = round_to_int(nx, rounding);
            slot.y = round_to_int(ny, rounding);
        }
    }
}

/// The segment emit: one segment per consecutive pair of each
/// polyline, `A` the higher point (equal `y`: the larger `x`; equal points:
/// the second).
fn emit_segments(polys: &[TracePoint], segs: &mut Vec<Segment>) -> Result<(), PathBloatError> {
    let mut i = 0_usize;
    while let (Some(&p), Some(&q)) = (polys.get(i), polys.get(i.saturating_add(1))) {
        // `Q.y < P.y`, else (equal or NaN, not `Q.y > P.y`) `Q.x < P.x`.
        let q_above = q.y.partial_cmp(&p.y) == Some(Ordering::Greater);
        let (a, b) = if q.y < p.y || (!q_above && q.x < p.x) {
            (p, q)
        } else {
            (q, p)
        };
        let seg = Segment::between(
            [f64::from(a.x), f64::from(a.y)],
            [f64::from(b.x), f64::from(b.y)],
            0,
            super::NO_PORTAL,
        );
        #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
        if seg.d == [0.0, 0.0] {
            return Err(PathBloatError::ZeroFloodSegment);
        }
        segs.push(seg);
        let ends = polys
            .get(i.saturating_add(2))
            .is_none_or(|next| next.flags & POINT_END != 0);
        i = i.saturating_add(if ends { 3 } else { 1 });
    }
    Ok(())
}

/// The client's flood map (→ the flood constructor): the shuffled flood
/// segments of plane 0.
pub(super) fn flood_segments(
    input: &FloodInput<'_>,
    rounding: IntensityRounding,
    max_segments: usize,
) -> Result<Vec<Segment>, PathBloatError> {
    let mut grid = build_grid(input)?;
    let mut tracer = grid.tracer();
    let step = angles(input.level).step;
    let mut segs = Vec::new();
    // Every start traces the whole grid's flooded boundary again, so a start
    // that floods nothing new traces exactly the previous polylines: they are
    // reused rather than rescanning the grid.
    let mut polys: Option<Vec<TracePoint>> = None;
    for &s in input.starts {
        let start = start_tri(&grid, s)?;
        let marked = flood_fill(&mut grid, start, step)?;
        if marked || polys.is_none() {
            let edges = scan_edges(&grid)?;
            let mut lines = Vec::new();
            trace_edges(&grid, &mut tracer, edges, rounding, &mut lines)?;
            polys = Some(lines);
        }
        emit_segments(polys.as_deref().unwrap_or_default(), &mut segs)?;
        // The plane build refuses this many anyway; refusing here bounds the
        // work and the memory a start list can ask for.
        if segs.len() > max_segments {
            return Err(PathBloatError::TooManySegments { cap: max_segments });
        }
    }
    shuffle(&mut segs);
    Ok(segs)
}

/// The shuffle (the client's random draw seeded 0; `j = rand % n` with the full `n`).
pub(super) fn shuffle(segs: &mut [Segment]) {
    let n = segs.len();
    let Ok(n32) = u32::try_from(n) else {
        return;
    };
    if n32 == 0 {
        return;
    }
    let mut rng = ClientRandom::new(0);
    for i in (0..n).rev() {
        let j = to_usize(rng.next_u32().checked_rem(n32).unwrap_or(0));
        segs.swap(i, j);
    }
}

#[cfg(test)]
mod tests;
