//! The ground queries: terrain altitude `F(x, y) -> height` and the
//! collision-mesh floor test that lifts an agent onto a bridge.
//!
//! # What this module answers
//!
//! | Question | Function |
//! |---|---|
//! | terrain altitude, under foliage and agents | [`query_altitude`] |
//! | the floor of a mesh triangle under an agent | [`intersect_triangle_cylinder`] |
//!
//! Picking's ray and cone tests are deliberately **not** here: neither caller
//! of this module uses them.
//!
//! # What this module does not own
//!
//! The **line-space transform** and the outcode pre-pass that precede
//! [`intersect_triangle_cylinder`] are the caller's: the function receives
//! vertices already in the frame where the query axis is `+z` through the
//! origin. They need bone and world matrices, which `eden-compat` has no
//! business holding, the same split `eden-foliage` draws at its `ScatterEnv`.
//!
//! [`query_altitude`] likewise stops at the terrain. The map altitude's other
//! two sources (a path-engine short-circuit that bypasses terrain entirely,
//! and the prop altitude that only counts when the point is on a prop plane)
//! are composition, not geometry, and belong to whoever owns the map context.
//! Their order is written out in the map altitude composition section below.
//! The composition is in [`crate::pick::altitude`] (the clamp, this terrain
//! leg, and the prop leg through [`intersect_triangle_cylinder`]); the
//! path-engine leg is unused by the shipped maps.
//!
//! Nothing here is copied from GWToolbox++, GWCA or
//! OpenTyria, so this file carries no distribution restriction. `GWToolbox++`'s
//! `Utils/TerrainDrape.cpp` interpolates the cell by plain barycentric weights on the B-C
//! diagonal, which is the *shape* of the game's surface but not the *value*: see
//! [`query_altitude`]'s "Where the obvious implementation differs". A four-corner bilinear is a
//! different surface again.
//!
//! # Evaluation model
//!
//! **`f32` per operation**: every operation below is plain `f32` arithmetic in a
//! fixed order, so that it rounds as the game does. The constants
//! (`96.0`, `4.0`, `-1.0`) are all exact in `f32`.
//!
//! No `mul_add` anywhere, per this crate's module docs.
//!
//! # Non-finite inputs
//!
//! [`query_altitude`] rejects a non-finite `point` or `radius` before it does
//! anything else; see that function's docs. Non-finite *heights* are a
//! different matter. The result there is not the
//! intuitive one: a `NaN` corner height yields an altitude of `+INFINITY`,
//! not of `NaN`, because the fold's `z <= altitude` test is false on a `NaN`
//! candidate and never lowers the accumulator off its `+INFINITY` start.
//!
//! # Map altitude composition
//!
//! 1. If the map has a path engine, the normal is `(0, 0, -1)` and the altitude is the
//!    path engine's; on failure it is 0 and the query misses. **Terrain is never
//!    consulted on this path.**
//! 2. Otherwise clamp the point into the map rect when it falls outside.
//!    The inset is `min(extent, 1.0)` per axis, applied on both sides.
//! 3. The full-detail terrain altitude ([`query_altitude`]). If
//!    it misses, the altitude is 0.
//! 4. On plane 0, return the terrain result. Otherwise the normal is `(0, 0, -1)` (**an
//!    agent standing on a bridge never gets the mesh normal**), the plane names a prop
//!    and a layer, and the prop's altitude is folded in with `min`. The result is
//!    the **prop** hit flag, discarding the terrain one.

// The float comparisons are exact on purpose: `p.z == 0.0` and `A == 0.0`
// select entirely different branches, so an epsilon there would be a
// control-flow change dressed as a tolerance. Every value the casts convert has
// been made non-negative by the surrounding clamps. The branch order matters,
// hence `if_not_else`.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::if_not_else,
    clippy::integer_division,
    clippy::many_single_char_names,
    clippy::similar_names
)]

use crate::pick::client_min;
use crate::table_math::table_inv_sqrt;

/// The world size of one terrain grid cell, in both axes.
pub const CELL_SIZE: f32 = 96.0;

/// How many cells a terrain chunk spans on each axis.
///
/// It matters here for one reason only, and it is not storage: the altitude
/// fold visits cells in **chunk-major** order, and both `min` over `NaN` and
/// float addition are order-dependent.
pub const CHUNK_CELLS: u32 = 32;

/// The `4` of the cylinder quadratics' `b² − 4ac`.
const DISCRIMINANT_FOUR: f32 = 4.0;

/// One map's terrain heightfield, borrowed, as this module needs to see it.
///
/// Row-major over the **bordered** vertex grid: the `+1` column and
/// row are clamp-to-edge duplicates of the last
/// real column and row. That ring is not decoration: a cell at `gx` reads
/// vertex `gx + 1`, so the last cell of a map is only samplable because the
/// ring is there.
///
/// This type takes the flat, de-tiled grid Eden's parser produces.
///
/// `min_x`/`max_y` are the grid origin:
/// `world.x = min_x + gx * 96`, `world.y = max_y - gy * 96`. **The minus on
/// `y` is the whole content of the `max_y` field**: grid rows grow toward
/// `-y`, and a `+` here mirrors every map north-to-south.
#[derive(Debug, Clone, Copy)]
pub struct HeightGrid<'a> {
    heights: &'a [f32],
    columns: u32,
    rows: u32,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    has_water: bool,
}

impl<'a> HeightGrid<'a> {
    /// Borrows a heightfield, or `None` if the parts do not describe one.
    ///
    /// Refused when `columns` or `rows` is zero, when `columns * rows`
    /// overflows `usize`, when `heights` is shorter than that, or when any
    /// rect bound is non-finite. A rect whose bounds are inverted is *not*
    /// refused: a query over one already finds no tiles.
    ///
    /// The rect is **not** required to agree with `columns`/`rows`: cell indices
    /// come from the rect and each cell read bounds-checks the grid
    /// independently, so requiring agreement would refuse usable inputs.
    #[must_use]
    pub fn new(
        heights: &'a [f32],
        columns: u32,
        rows: u32,
        rect: [f32; 4],
        has_water: bool,
    ) -> Option<Self> {
        let [min_x, min_y, max_x, max_y] = rect;
        if columns == 0 || rows == 0 {
            return None;
        }
        if !(min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite()) {
            return None;
        }
        let needed = usize::try_from(columns)
            .ok()?
            .checked_mul(usize::try_from(rows).ok()?)?;
        if heights.len() < needed {
            return None;
        }
        Some(Self {
            heights,
            columns,
            rows,
            min_x,
            min_y,
            max_x,
            max_y,
            has_water,
        })
    }

    /// Vertex count along `+x`, border column included.
    #[must_use]
    pub const fn columns(&self) -> u32 {
        self.columns
    }

    /// Vertex count along `-y`, border row included.
    #[must_use]
    pub const fn rows(&self) -> u32 {
        self.rows
    }

    /// The world rect as `[min_x, min_y, max_x, max_y]`.
    #[must_use]
    pub const fn rect(&self) -> [f32; 4] {
        [self.min_x, self.min_y, self.max_x, self.max_y]
    }

    /// Whether this map has a water plane.
    ///
    /// Consulted by [`query_altitude`] alone, to decide the sea clamp.
    #[must_use]
    pub const fn has_water(&self) -> bool {
        self.has_water
    }

    /// The stored height at grid vertex `(gx, gy)`, unscaled.
    ///
    /// **Out of range returns the height at `(0, 0)`, not an error and not a
    /// clamp to the edge.**
    #[must_use]
    pub fn height_at(&self, gx: u32, gy: u32) -> f32 {
        if gx < self.columns && gy < self.rows {
            let index = (gy as usize)
                .checked_mul(self.columns as usize)
                .and_then(|row| row.checked_add(gx as usize));
            if let Some(&z) = index.and_then(|index| self.heights.get(index)) {
                return z;
            }
        }
        self.heights.first().copied().unwrap_or(0.0)
    }
}

/// What the ground is at a queried point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundSample {
    /// The folded altitude, in world units, unscaled.
    ///
    /// Folded with `min` across every triangle the query cylinder
    /// touches, starting from `+INFINITY`.
    pub altitude: f32,
    /// The accumulated surface normal, normalised, or `None` if it was not
    /// asked for.
    ///
    /// The per-triangle normals are **summed** and the sum is normalised
    /// once at the end, with [`crate::table_math::table_inv_sqrt`], so a query
    /// straddling a ridge gets the average of the faces it touched, not the
    /// face it landed on.
    pub normal: Option<[f32; 3]>,
}

/// A cell rect or a chunk rect.
///
/// Half-open on both axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TileRect {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

/// The ground altitude, and optionally the surface normal, under a world
/// point, at full terrain detail.
///
/// `None` when the query cylinder is off the map
/// rect, or it covers no terrain triangle.
///
/// # ⚠ This is the terrain layer only. It is NOT where an agent stands.
///
/// Stated here rather than only in the module header, because a reader
/// arriving at this function by search is exactly the reader who will use it
/// as the whole answer. **The map altitude uses this as
/// one of three sources**, and taking this one alone is wrong in three
/// separate ways, each of which produces a plausible number rather than an
/// error:
///
/// - When the map has a valid path engine, the altitude is the path engine's
///   and **terrain is never consulted**. Almost no shipped map has one.
/// - When the point carries a **non-zero `plane`** (a bridge, a raised floor, any
///   layered structure), the prop altitude is folded in with `min`. Terrain alone
///   puts the agent on the ground *under* the bridge.
/// - On that same path the normal is **overwritten with `(0, 0, -1)`**, so an
///   agent on a bridge never gets the mesh normal, and the hit flag is the
///   **prop** one, not this function's.
///
/// The composition, with the map-rect clamp that precedes it, is written out
/// in the module docs and implemented as [`crate::pick::altitude::map_altitude_at`],
/// which takes the map context (the props, the path planes) from its caller.
///
/// # The query is a cylinder, not a point, and the radius is floored at `1.0`
///
/// The radius is replaced with `max(radius, 1.0)` before anything reads it.
/// So there is **no such thing as a point query here**: the smallest query is
/// a vertical cylinder one world unit across.
///
/// That floor is not cosmetic. A zero radius covers no tiles, and foliage
/// placement passes **exactly `0.0`**, so it runs at radius `1.0`.
///
/// # Where the obvious implementation differs, and by how much
///
/// A barycentric interpolation of the cell (what
/// `GWToolbox++`'s `TerrainDrape.cpp` computes, and what
/// `eden-client`'s test-scope `sample_ground` computes) returns the height of
/// the plane **at the query point**. This returns the extreme, in the
/// `min` direction, of the whole radius-`1.0` disk lying on that plane. On a
/// plane of gradient `g` the two differ by about `g` world units: nothing on
/// flat ground, one unit on a 45-degree slope, and systematically in one
/// direction. It is not an interpolation at all; it is a solve, and
/// `intersect_triangle_cylinder_terrain` is where it happens.
///
/// The two agree about **which** triangle, though: a cell is tested as
/// `(NW, NE, SW)` then `(NE, SE, SW)`, so the shared diagonal is **NE-SW**,
/// GWToolbox's "B-C diagonal".
///
/// # Order of the fold is part of the answer
///
/// Cells are visited **chunk-major**: chunk rows, then chunk columns, then the
/// cell rows and columns inside each chunk clipped to the tile rect. Within a
/// cell the `(NW, NE, SW)` triangle is tested before `(NE, SE, SW)`. Neither
/// `min` over `NaN` nor float addition is order-independent, so the order is
/// kept rather than flattened to a row-major sweep.
///
/// The per-chunk corner coordinates are **accumulated** (`+= 96.0` per column,
/// `-= 96.0` per row, with the row reset subtracting `columns * 96.0`) rather
/// than recomputed from the index: accumulation
/// and recomputation are not the same sequence of roundings.
///
/// # Sea clamp
///
/// After the fold, if the altitude is `> 0.0` and the map has water
/// ([`HeightGrid::has_water`]), it is replaced with `0.0` and
/// the normal forced to `(0, 0, -1)`. Ground below the water surface reads as the
/// water surface. Note the direction: the game's up axis is `-z`, so a positive
/// altitude is *below* sea level.
///
/// # Non-finite inputs are refused, deliberately
///
/// A non-finite `point` or `radius` returns `None` before any work: a `NaN`
/// would pass the tile rect's clamps and reach a float-to-integer floor with no
/// defined value.
///
/// `None` is the safe side: it is the same answer as for a point
/// off the map, and every caller already handles it (`ScatterEnv::
/// ground_altitude` returns `Option<f32>` for exactly this case).
///
/// Non-finite **heights** are a different question and are *not* guarded. A
/// `NaN` corner yields `+INFINITY` with a *hit*, not a `NaN` and not a
/// plausible-looking height; the tests pin that, because it is the shape a
/// caller has to be ready for.
#[must_use]
pub fn query_altitude(
    grid: &HeightGrid<'_>,
    point: [f32; 2],
    radius: f32,
    want_normal: bool,
) -> Option<GroundSample> {
    // Named rather than folded into the `if` below: see this function's
    // "Non-finite inputs" section. `!x.is_finite()` and `x <= k` differ only
    // on NaN, and that difference is the whole decision.
    if !(point[0].is_finite() && point[1].is_finite() && radius.is_finite()) {
        return None;
    }

    // The radius floor, before anything reads it (a NaN is already excluded).
    let radius = if radius <= 1.0 { 1.0 } else { radius };

    let (tiles, chunks) = tiles_under(grid, point, radius)?;

    let mut altitude = f32::INFINITY;
    let mut normal = [0.0_f32; 3];
    let mut hit = false;

    for cy in chunks.y0..chunks.y1 {
        for cx in chunks.x0..chunks.x1 {
            hit |= chunk_altitude(
                grid,
                (cx, cy),
                &tiles,
                point,
                radius,
                want_normal,
                &mut altitude,
                &mut normal,
            );
        }
    }

    // The accumulated normal is normalised exactly once, here, with
    // the integer table, not with an IEEE rsqrt. The squared length is summed
    // `z*z + x*x + y*y`.
    let normal = want_normal.then(|| {
        if !hit {
            return [0.0, 0.0, 0.0];
        }
        let len_sq = normal[2] * normal[2] + normal[0] * normal[0] + normal[1] * normal[1];
        let inv = table_inv_sqrt(len_sq);
        [inv * normal[0], inv * normal[1], inv * normal[2]]
    });

    // The sea clamp is tested BEFORE the miss, not by accident. `altitude` is
    // still `+INFINITY` on a total miss, and `0.0 < INFINITY` holds, so on a
    // water map a miss reports the water surface with a hit, rather than
    // nothing. `0.0 < altitude` also means a NaN altitude (from a NaN corner
    // height) is NOT clamped and is returned as it stands.
    if 0.0 < altitude && grid.has_water() {
        return Some(GroundSample {
            altitude: 0.0,
            normal: normal.map(|_| [0.0, 0.0, -1.0]),
        });
    }
    if !hit {
        return None;
    }
    Some(GroundSample { altitude, normal })
}

/// The cell rect a query circle
/// covers, and the chunk rect containing it.
///
/// `None` when the circle, clipped to the map rect,
/// has no extent on one axis.
fn tiles_under(
    grid: &HeightGrid<'_>,
    point: [f32; 2],
    radius: f32,
) -> Option<(TileRect, TileRect)> {
    // A zero radius cannot arrive: `query_altitude` floors it at 1.0 first.
    let [min_x, min_y, max_x, max_y] = grid.rect();

    let x_hi = if max_x <= point[0] + radius {
        max_x
    } else {
        point[0] + radius
    };
    let x_lo = if point[0] - radius <= min_x {
        min_x
    } else {
        point[0] - radius
    };
    if x_hi <= x_lo {
        return None;
    }
    let y_hi = if max_y <= radius + point[1] {
        max_y
    } else {
        radius + point[1]
    };
    let y_lo = if point[1] - radius <= min_y {
        min_y
    } else {
        point[1] - radius
    };
    if y_hi <= y_lo {
        return None;
    }

    // Both operands of each are non-negative after the clamps above.
    //
    // Note the y axis inverts: the low row index comes from the HIGH world y,
    // because rows grow toward -y.
    let tiles = TileRect {
        x0: ((x_lo - min_x) / CELL_SIZE).floor() as u32,
        y0: ((max_y - y_hi) / CELL_SIZE).floor() as u32,
        x1: ((x_hi - min_x) / CELL_SIZE).ceil() as u32,
        y1: ((max_y - y_lo) / CELL_SIZE).ceil() as u32,
    };
    let chunks = TileRect {
        x0: tiles.x0 / CHUNK_CELLS,
        y0: tiles.y0 / CHUNK_CELLS,
        x1: tiles.x1.saturating_add(CHUNK_CELLS - 1) / CHUNK_CELLS,
        y1: tiles.y1.saturating_add(CHUNK_CELLS - 1) / CHUNK_CELLS,
    };
    Some((tiles, chunks))
}

/// Every cell of one chunk that the tile rect covers, two triangles each.
///
/// Returns whether any triangle in this chunk reported a hit.
#[allow(clippy::too_many_arguments)] // the query, plus two folds
fn chunk_altitude(
    grid: &HeightGrid<'_>,
    chunk: (u32, u32),
    tiles: &TileRect,
    point: [f32; 2],
    radius: f32,
    want_normal: bool,
    altitude: &mut f32,
    normal: &mut [f32; 3],
) -> bool {
    let (cx, cy) = chunk;
    let base_x = cx.saturating_mul(CHUNK_CELLS);
    let base_y = cy.saturating_mul(CHUNK_CELLS);

    // The chunk's cell range, clipped to the tile rect.
    let gx0 = base_x.max(tiles.x0);
    let gy0 = base_y.max(tiles.y0);
    let gx1 = tiles.x1.min(base_x.saturating_add(CHUNK_CELLS));
    let gy1 = tiles.y1.min(base_y.saturating_add(CHUNK_CELLS));
    if gx1 <= gx0 || gy1 <= gy0 {
        return false;
    }
    let columns = gx1 - gx0;

    let [min_x, _, _, max_y] = grid.rect();

    // Corner coordinates are QUERY-RELATIVE: the cylinder is the z axis
    // through the origin, so the triangle test never sees the query point.
    //
    // These four are accumulated, not recomputed per cell: see the function
    // docs on `query_altitude`. `x[0]`/`x[2]` are the west edge, `x[1]`/`x[3]`
    // the east; `y[0]`/`y[1]` the north edge, `y[2]`/`y[3]` the south.
    let mut xs = [
        (min_x + gx0 as f32 * CELL_SIZE) - point[0],
        (min_x + gx0 as f32 * CELL_SIZE) - point[0] + CELL_SIZE,
        (min_x + gx0 as f32 * CELL_SIZE) - point[0],
        (min_x + gx0 as f32 * CELL_SIZE) - point[0] + CELL_SIZE,
    ];
    let mut ys = [
        (max_y - gy0 as f32 * CELL_SIZE) - point[1],
        (max_y - gy0 as f32 * CELL_SIZE) - point[1],
        (max_y - gy0 as f32 * CELL_SIZE) - point[1] - CELL_SIZE,
        (max_y - gy0 as f32 * CELL_SIZE) - point[1] - CELL_SIZE,
    ];
    let row_reset = columns as f32 * CELL_SIZE;

    let mut hit = false;
    for gy in gy0..gy1 {
        for gx in gx0..gx1 {
            // NW, NE, SW, SE. `gx + 1` and `gy + 1` are why the border ring
            // exists; `height_at` handles the out-of-range case.
            let v = [
                [xs[0], ys[0], grid.height_at(gx, gy)],
                [xs[1], ys[1], grid.height_at(gx.saturating_add(1), gy)],
                [xs[2], ys[2], grid.height_at(gx, gy.saturating_add(1))],
                [
                    xs[3],
                    ys[3],
                    grid.height_at(gx.saturating_add(1), gy.saturating_add(1)),
                ],
            ];
            // Both triangles share the NE-SW diagonal.
            hit |= intersect_triangle_cylinder_terrain(
                v[0],
                v[1],
                v[2],
                radius,
                want_normal,
                altitude,
                normal,
            );
            hit |= intersect_triangle_cylinder_terrain(
                v[1],
                v[3],
                v[2],
                radius,
                want_normal,
                altitude,
                normal,
            );
            for x in &mut xs {
                *x += CELL_SIZE;
            }
        }
        for x in &mut xs {
            *x -= row_reset;
        }
        for y in &mut ys {
            *y -= CELL_SIZE;
        }
    }
    hit
}

/// One terrain triangle against the vertical query cylinder about the origin.
///
/// Vertices are query-relative. Returns whether the cylinder touched the
/// triangle at all, folding the altitude with `min` and **adding** to the
/// normal accumulator.
///
/// Three cases, in this order:
///
/// 1. **Any of the three edges crosses the cylinder wall**, or the origin is
///    inside the triangle in 2D: solve the plane for the lowest point of the
///    radius disk lying on it, test that point for containment, and fold it.
///    The edge crossings also contribute their own z, folded first.
/// 2. **A vertex is inside the cylinder but no edge crosses it** (so the
///    triangle is smaller than the query): fold `min(a.z, b.z, c.z)` with no
///    plane solve at all.
/// 3. Otherwise: miss, and neither output is touched.
///
/// **The two roots differ in which square root they use, inside one
/// function.** The plane normalisation on the altitude path is a real IEEE
/// `sqrt` with three divides. The normal accumulation uses
/// [`crate::table_math::table_inv_sqrt`], the ~0.2%-error integer table, and a
/// multiply. Substituting either for the other is a large error, not a small
/// one.
fn intersect_triangle_cylinder_terrain(
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    radius: f32,
    want_normal: bool,
    altitude: &mut f32,
    normal: &mut [f32; 3],
) -> bool {
    let r2 = radius * radius;
    let mut best = f32::INFINITY;

    let (e0, inside_a) = edge_cylinder(a, b, r2, &mut best);
    let (e1, inside_b) = edge_cylinder(b, c, r2, &mut best);
    let (e2, inside_c) = edge_cylinder(c, a, r2, &mut best);

    let any_edge = e0 || e1 || e2;
    if !any_edge && !inside_b && !inside_a && !inside_c {
        // No edge met the cylinder wall and no vertex is inside it, so the
        // only way this triangle covers the query is by containing it. Three
        // 2D edge tests of the ORIGIN; `> 0.0` rejects, so `== 0.0` (exactly
        // on an edge) is a hit in BOTH adjacent triangles. That is harmless
        // under a `min` fold and must not be "fixed" to a strict interior
        // test.
        if 0.0 < (b[0] - a[0]) * (0.0 - a[1]) - (b[1] - a[1]) * (0.0 - a[0])
            || 0.0 < (c[0] - b[0]) * (0.0 - b[1]) - (c[1] - b[1]) * (0.0 - b[0])
            || 0.0 < (a[0] - c[0]) * (0.0 - c[1]) - (a[1] - c[1]) * (0.0 - c[0])
        {
            return false;
        }
        fold_disk_on_plane(a, b, c, radius, false, altitude);
    } else if any_edge {
        fold_disk_on_plane(a, b, c, radius, true, altitude);
        // The edge crossings' own z, folded first:
        // `*alt = min(*alt, best)` happens BEFORE the
        // plane solve, and the plane solve then folds again.
        if best <= *altitude {
            *altitude = best;
        }
    } else {
        // Case 2: a vertex inside the cylinder, no edge crossing. The
        // comparison ORDER is load-bearing for NaN:
        // `min(b.z, c.z)` first, then against `a.z`. A NaN in `a.z` poisons
        // the result; a NaN in `b.z` or `c.z` does not.
        let mut z = b[2];
        if c[2] <= b[2] {
            z = c[2];
        }
        let mut z_min = a[2];
        if z <= a[2] {
            z_min = z;
        }
        if *altitude <= z_min {
            z_min = *altitude;
        }
        *altitude = z_min;
    }

    if want_normal {
        // n = (c - b) x (a - b), normalised with the TABLE inverse sqrt, then
        // ADDED to the accumulator. The squared length is summed z, x, y:
        // float addition is not associative.
        let e1x = c[0] - b[0];
        let e2y = a[1] - b[1];
        let e1y = c[1] - b[1];
        let e2x = a[0] - b[0];
        let nz = e1x * e2y - e1y * e2x;
        let e2z = a[2] - b[2];
        let e1z = c[2] - b[2];
        let nx = e1y * e2z - e1z * e2y;
        let ny = e1z * e2x - e1x * e2z;
        let inv = table_inv_sqrt(nz * nz + nx * nx + ny * ny);
        normal[0] += nx * inv;
        normal[1] += ny * inv;
        normal[2] += nz * inv;
    }
    true
}

/// One edge of a terrain triangle against the query cylinder wall.
///
/// Returns `(crossed, start_inside)`. `best` is folded with `min` over the z
/// of whichever crossing points lie on the segment.
fn edge_cylinder(p: [f32; 3], q: [f32; 3], r2: f32, best: &mut f32) -> (bool, bool) {
    let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
    let p2 = p[0] * p[0] + p[1] * p[1];
    let start_inside = p2 < r2;
    let end_dist_sq = (p[0] + d[0]) * (p[0] + d[0]) + (p[1] + d[1]) * (p[1] + d[1]);
    // The wall test is written so that a NaN end distance counts as "inside",
    // which differs from `end_dist_sq < r2` ONLY on NaN. Spelled with `is_nan`
    // so the choice is where a reader sees it rather than in operator
    // precedence.
    let end_inside = end_dist_sq.is_nan() || end_dist_sq < r2;

    if start_inside && end_inside {
        // Wholly inside: the edge never crosses the wall, so take the lower
        // endpoint and report a hit.
        let mut z = p[2];
        if p[2] + d[2] <= p[2] {
            z = p[2] + d[2];
        }
        if z <= *best {
            *best = z;
        }
        return (true, start_inside);
    }

    let mut bb = p[0] * d[0] + p[1] * d[1];
    bb += bb;
    let aa = d[0] * d[0] + d[1] * d[1];
    let cc = p2 - r2;
    let disc = bb * bb + aa * -DISCRIMINANT_FOUR * cc;
    if disc < 0.0 {
        return (false, start_inside);
    }
    let s = disc.sqrt();
    let (t1, t0) = if aa == 0.0 {
        // A vertically-aligned edge: `t0 = -1` is out of range by construction,
        // so only `t1` can fold.
        let u = if bb <= 0.0 { s } else { -s };
        ((cc + cc) / (u - bb), -1.0)
    } else {
        ((s - bb) / (aa + aa), (-bb - s) / (aa + aa))
    };

    let mut hit = false;
    for t in [t1, t0] {
        if (0.0..=1.0).contains(&t) {
            let z = d[2] * t + p[2];
            if z <= *best {
                *best = z;
            }
            hit = true;
        }
    }
    (hit, start_inside)
}

/// The lowest point of the radius disk lying on the triangle's plane, folded
/// into `altitude`.
///
/// `check_containment`: on the origin-inside path the fold
/// is unconditional, and on the edge-crossing path the solved point must lie
/// inside the triangle in 2D before it counts.
///
/// `1.0 / p.z` is computed once and multiplied twice, and the root is a real
/// `sqrt`.
fn fold_disk_on_plane(
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    radius: f32,
    check_containment: bool,
    altitude: &mut f32,
) {
    // n = (c - b) x (a - b), normalised by a REAL sqrt and three divides,
    // not the table.
    let e1x = c[0] - b[0];
    let e2y = a[1] - b[1];
    let e1y = c[1] - b[1];
    let e2x = a[0] - b[0];
    let e2z = a[2] - b[2];
    let e1z = c[2] - b[2];
    let nz = e1x * e2y - e1y * e2x;
    let nx = e1y * e2z - e1z * e2y;
    let ny = e1z * e2x - e1x * e2z;
    let len = (nz * nz + nx * nx + ny * ny).sqrt();
    let nz = nz / len;
    let nx = nx / len;
    let ny = ny / len;

    if nx == 0.0 && ny == 0.0 {
        // A plane with no horizontal gradient: every point of the disk is at
        // the same height, so the solve is skipped and `a.z` is used.
        if a[2] <= *altitude {
            *altitude = a[2];
        }
        return;
    }
    let d = -(a[2] * nz + a[0] * nx + a[1] * ny);

    // Both branches are the same solve with the roles of x and y swapped, so
    // that the division is by the larger-magnitude component. The second needs
    // a non-zero plane `y`, which the
    // `nx == 0.0 && ny == 0.0` test above has already ensured.
    let (px, py, z) = if nx != 0.0 {
        let k = ny / nx;
        let q = ny * k + nx;
        let inv = 1.0 / nz;
        let h = (q * radius * inv) / (k * k + 1.0).sqrt();
        let e = inv * d;
        let (lo, hi) = (-h - e, h - e);
        let z = if lo < hi { lo } else { hi };
        let px = -(nz * z + d) / q;
        (px, k * px, z)
    } else {
        let k = nx / ny;
        let q = nx * k + ny;
        let inv = 1.0 / nz;
        let h = (q * radius * inv) / (k * k + 1.0).sqrt();
        let e = inv * d;
        let (lo, hi) = (-h - e, h - e);
        let z = if lo < hi { lo } else { hi };
        let py = -(nz * z + d) / q;
        (k * py, py, z)
    };

    if check_containment {
        // `<= 0.0` accepts, so the three tests must ALL accept. Note this is
        // the opposite polarity from the origin-in-triangle test above, which
        // rejects on `> 0.0`; they are the same predicate written twice.
        let inside = (b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0]) <= 0.0
            && (c[0] - b[0]) * (py - b[1]) - (c[1] - b[1]) * (px - b[0]) <= 0.0
            && (a[0] - c[0]) * (py - c[1]) - (a[1] - c[1]) * (px - c[0]) <= 0.0;
        if !inside {
            return;
        }
    }
    if z <= *altitude {
        *altitude = z;
    }
}

// --------------------------------------------------------------------------
// The collision-mesh side: agent floor placement.
// --------------------------------------------------------------------------

/// A plane: a unit normal and a signed offset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    /// Normal `x`.
    pub x: f32,
    /// Normal `y`.
    pub y: f32,
    /// Normal `z`.
    pub z: f32,
    /// Signed offset: the plane is `dot(n, p) + d == 0`.
    pub d: f32,
}

/// The high-quality plane through three points.
///
/// "Hq" means a real IEEE `sqrt` and four divides, against the
/// [`crate::table_math::table_inv_sqrt`] table used almost everywhere else.
///
/// The two three-term sums associate as `(nx² + ny²) + nz²`
/// and `−((a.y·y + a.x·x) + a.z·z)`. `f32` per operation.
///
/// A degenerate triangle divides by zero and yields a non-finite plane. That
/// is deliberate and not guarded: unlike in [`query_altitude`], the result is a
/// defined IEEE value.
#[must_use]
pub fn plane_hq(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Plane {
    let e1 = [c[0] - b[0], c[1] - b[1], c[2] - b[2]];
    let e2 = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let nx = e2[2] * e1[1] - e1[2] * e2[1];
    let ny = e2[0] * e1[2] - e1[0] * e2[2];
    let nz = e2[1] * e1[0] - e1[1] * e2[0];
    let len = ((nx * nx + ny * ny) + nz * nz).sqrt();
    let x = nx / len;
    let y = ny / len;
    let z = nz / len;
    Plane {
        x,
        y,
        z,
        d: -((a[1] * y + a[0] * x) + a[2] * z),
    }
}

/// One mesh
/// triangle against a vertical cylinder of `radius` about the origin.
///
/// **Vertices are in line space**: the frame in which the query axis is `+z`
/// through the origin and `z` is distance along it. The caller transforms them;
/// this module does not, for the reason in the module docs.
///
/// Returns the folded `t`, only ever lowered, so passing the previous best and
/// taking the result chains calls.
///
/// This is **not** the terrain test `intersect_triangle_cylinder_terrain`,
/// private to this module, and the difference
/// is not cosmetic: this one has no normal output, tests whole-triangle
/// containment against the cylinder before anything else, and falls through to
/// three edge *capsules* ([`intersect_segment_cylinder`]) when the plane solve
/// does not land inside the triangle. It is also not a cone test, whose disk
/// radius grows with distance; here the radius
/// is constant, because a floor query is a cylinder and a pick is a cone.
///
/// # The compares
///
/// Their NaN behaviour matters:
/// the lowest `z` is `client_min(a.z, client_min(b.z, c.z))` (a NaN goes to
/// the second operand); both `t <= …` exits let a NaN through; the inside and
/// containment tests fail on NaN; the solved height is `0 − q`, never `−q`
/// (`+0`, not `−0`).
#[must_use]
pub fn intersect_triangle_cylinder(
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    radius: f32,
    t: f32,
) -> f32 {
    let z_min = client_min(a[2], client_min(b[2], c[2]));
    // Less or equal returns, a NaN goes on.
    if t <= z_min {
        return t;
    }

    let r2 = radius * radius;
    if a[0] * a[0] + a[1] * a[1] <= r2
        && b[0] * b[0] + b[1] * b[1] <= r2
        && c[0] * c[0] + c[1] * c[1] <= r2
    {
        // The whole triangle sits inside the cylinder: no solve needed.
        return z_min;
    }

    let plane = plane_hq(a, b, c);
    // Only an ordered zero goes to the edges.
    if plane.z != 0.0 {
        // Each test: a NaN component is "not zero".
        let (px, py, hit) = if plane.x == 0.0 && plane.y == 0.0 {
            // The plane is horizontal, so the disk is flat on it and its
            // lowest point is the plane's own height: `0 − p.z·p.d`, which
            // for `|p.z| == 1` equals `−p.d / p.z`.
            (0.0, 0.0, 0.0 - plane.z * plane.d)
        } else {
            let s = (plane.x * plane.x + plane.y * plane.y).sqrt();
            let px = (-plane.x / s) * radius;
            let py = radius * (-plane.y / s);
            (
                px,
                py,
                0.0 - (((px * plane.x + py * plane.y) + plane.d) / plane.z),
            )
        };
        // As above: a NaN goes on.
        if t <= hit {
            return t;
        }
        if (b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0]) <= 0.0
            && (c[0] - b[0]) * (py - b[1]) - (c[1] - b[1]) * (px - b[0]) <= 0.0
            && (a[0] - c[0]) * (py - c[1]) - (a[1] - c[1]) * (px - c[0]) <= 0.0
        {
            return hit;
        }
    }

    // Either the plane is parallel to the cylinder axis, or the solved point
    // fell outside the triangle. Fall through to the three edge capsules.
    let mut t = t;
    t = intersect_segment_cylinder(a, [b[0] - a[0], b[1] - a[1], b[2] - a[2]], radius, t);
    t = intersect_segment_cylinder(b, [c[0] - b[0], c[1] - b[1], c[2] - b[2]], radius, t);
    intersect_segment_cylinder(c, [a[0] - c[0], a[1] - c[1], a[2] - c[2]], radius, t)
}

/// One line-space segment against
/// a vertical cylinder of `radius` about the origin.
///
/// `p` is the start, `d` the full displacement to the end, so the segment is
/// `p + u * d` for `u` in `[0, 1]`. Returns the folded `t`.
///
/// # `f32` per operation
///
/// Every multiply, add, subtract, divide and `sqrt` rounds to `f32`. The
/// operation order is: `a = dy*dy + dx*dx`, `b = 2(px*dx +
/// py*dy)`, `disc = b*b - (a*4)*((py*py + px*px) - r*r)`, roots `(-b - s)/(a +
/// a)` and `(s - b)/(a + a)`, `z = u*dz + pz`.
///
/// # NaN
///
/// A NaN discriminant goes on; a NaN root
/// orders as `lo = r0, hi = r1` and is OUT of range on both sides; a NaN
/// `d.z` takes `hi` when both roots are in and `p.z + d.z` when vertical;
/// every fold is `client_min(t, z)`, which stores a NaN `z`.
///
/// # The endpoint clamps
///
/// When exactly one root lies in `[0, 1]` the segment crosses the wall once,
/// and the answer is the minimum `z` over the clipped part: the
/// in-range root when that root is on the descending side, otherwise
/// the segment endpoint (`u = 1` when `d.z < 0`, `u = 0` when not).
///
/// Note the asymmetry, which is kept rather than tidied: the
/// both-roots-in-range branch tests `d.z <= 0.0` and the one-root branch tests
/// `d.z < 0.0`. A segment with `d.z == 0` takes different sides of the two.
#[must_use]
pub fn intersect_segment_cylinder(p: [f32; 3], d: [f32; 3], radius: f32, t: f32) -> f32 {
    let a = d[1] * d[1] + d[0] * d[0];
    let mut b = p[0] * d[0] + p[1] * d[1];
    b += b;
    let c = (p[1] * p[1] + p[0] * p[0]) - radius * radius;
    let disc = b * b - (a * DISCRIMINANT_FOUR) * c;
    // Only an ordered `disc < 0` returns.
    if disc < 0.0 {
        return t;
    }
    let s = disc.sqrt();

    // A NaN `a` takes the general branch.
    if a == 0.0 {
        // A vertical segment: it is inside the cylinder for all `u` or none,
        // and the discriminant test above already decided which.
        let z = if d[2] > 0.0 { p[2] } else { p[2] + d[2] };
        return client_min(t, z);
    }

    let aa = a + a;
    let r0 = (-b - s) / aa;
    let r1 = (s - b) / aa;
    let (lo, hi) = if r1 < r0 { (r1, r0) } else { (r0, r1) };
    let lo_in = (0.0..=1.0).contains(&lo);
    let hi_in = (0.0..=1.0).contains(&hi);

    let z = if lo_in && hi_in {
        let u = if d[2] > 0.0 { lo } else { hi };
        u * d[2] + p[2]
    } else if !lo_in && !hi_in {
        return t;
    } else if d[2] < 0.0 {
        if lo_in { p[2] + d[2] } else { hi * d[2] + p[2] }
    } else if lo_in {
        lo * d[2] + p[2]
    } else {
        p[2]
    };
    client_min(t, z)
}

#[cfg(test)]
mod tests;
