//! The undecimated altitude query as the **bloat** runs it: every intermediate
//! in `f64`, rounded to `f32` at the points that reproduce retail stream 1.
//!
//! `eden_compat::intersect::query_altitude` is the same algorithm with one
//! `f32` rounding per operation, as during play. The bloat keeps `f64`
//! intermediates, so a zone placement's `z` differs from it by a few ULP on
//! some maps. This module is that difference, used by the zone scatter only.
//! # Untrusted input
//!
//! The grid is the terrain filter's own output; indices are bounded by the
//! tile rect and read through `get` (out of range reads vertex `(0, 0)`).
//! No allocation.

// Float arithmetic on bounded cell indices.
#![allow(
    clippy::many_single_char_names,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::suboptimal_flops,
    clippy::neg_cmp_op_on_partial_ord,
    clippy::integer_division,
    reason = "the client's arithmetic, its stores and compares (a NaN fails them); its unsigned tile-to-chunk divisions"
)]

/// A grid cell's side.
const CELL: f64 = 96.0;
/// Cells per chunk side.
const CHUNK: u32 = 32;
/// The quadratic's `4`.
const FOUR: f64 = 4.0;

/// An `f64` stored as `f32`.
const fn st(v: f64) -> f32 {
    v as f32
}

/// An `f32` widened to `f64`.
fn w(v: f32) -> f64 {
    f64::from(v)
}

/// `min`: `b` when `b <= a` or either is NaN, else `a`.
fn fmin(a: f32, b: f32) -> f32 {
    if b > a { a } else { b }
}

/// `u − v`, each component stored.
fn sub(u: [f32; 3], v: [f32; 3]) -> [f32; 3] {
    [
        st(w(u[0]) - w(v[0])),
        st(w(u[1]) - w(v[1])),
        st(w(u[2]) - w(v[2])),
    ]
}

/// The cross product's `z`: `u.x·v.y − u.y·v.x`, exact products, one store.
fn cross_z(u: [f32; 3], v: [f32; 3]) -> f32 {
    st(w(u[0]) * w(v[1]) - w(u[1]) * w(v[0]))
}

/// The terrain as the query reads it: the bordered height grid, the map
/// rect `[min_x, min_y, max_x, max_y]` and the sea clamp.
pub(super) struct Grid<'a> {
    pub heights: &'a [f32],
    pub columns: u32,
    pub rows: u32,
    pub rect: [f32; 4],
    pub sea_clamp: bool,
}

impl Grid<'_> {
    /// Vertex `(x, y)`, or vertex `(0, 0)` out of range.
    fn h(&self, x: u32, y: u32) -> f32 {
        let at = (x < self.columns && y < self.rows).then(|| {
            (y as usize)
                .saturating_mul(self.columns as usize)
                .saturating_add(x as usize)
        });
        at.and_then(|i| self.heights.get(i))
            .or_else(|| self.heights.first())
            .copied()
            .unwrap_or(0.0)
    }
}

/// A half-open cell or chunk rect.
#[derive(Clone, Copy)]
struct Rect {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

/// The query with radius 0 (the zone writer's), floored to 1: the
/// altitude under `p`, 0 where the query finds no ground, and 0 for a
/// positive altitude on a sea-clamped map.
pub(super) fn altitude(g: &Grid<'_>, p: [f32; 2]) -> f32 {
    const RADIUS: f32 = 1.0;
    let Some((tiles, chunks)) = tile_rect(g, p, RADIUS) else {
        return 0.0;
    };
    let mut alt = f32::INFINITY;
    let mut hit = false;
    for cy in chunks.y0..chunks.y1 {
        for cx in chunks.x0..chunks.x1 {
            hit |= chunk(g, (cx, cy), tiles, p, RADIUS, &mut alt);
        }
    }
    if 0.0 < alt && g.sea_clamp {
        return 0.0;
    }
    if hit { alt } else { 0.0 }
}

/// The tile rect: the cells the query circle covers and
/// their chunks; the differences divided in `f64`, stored, then floored or
/// ceiled.
fn tile_rect(g: &Grid<'_>, p: [f32; 2], r: f32) -> Option<(Rect, Rect)> {
    let [min_x, min_y, max_x, max_y] = g.rect;
    let x_lo = st(w(p[0]) - w(r));
    let y_lo = st(w(p[1]) - w(r));
    let x_hi = st(w(p[0]) + w(r));
    let y_hi = st(w(p[1]) + w(r));
    let y_hi = if max_y <= y_hi { max_y } else { y_hi };
    let x_hi = if max_x <= x_hi { max_x } else { x_hi };
    let y_lo = if y_lo <= min_y { min_y } else { y_lo };
    let x_lo = if x_lo <= min_x { min_x } else { x_lo };
    if !(x_lo < x_hi) || !(y_lo < y_hi) {
        return None;
    }
    let q = |a: f32, b: f32| st((w(a) - w(b)) / CELL);
    let tiles = Rect {
        x0: q(x_lo, min_x).floor() as u32,
        y0: q(max_y, y_hi).floor() as u32,
        x1: q(x_hi, min_x).ceil() as u32,
        y1: q(max_y, y_lo).ceil() as u32,
    };
    let chunks = Rect {
        x0: tiles.x0 / CHUNK,
        y0: tiles.y0 / CHUNK,
        x1: tiles.x1.saturating_add(CHUNK - 1) / CHUNK,
        y1: tiles.y1.saturating_add(CHUNK - 1) / CHUNK,
    };
    Some((tiles, chunks))
}

/// One chunk's cells, two triangles each, corners relative
/// to the query point (the first corner in `f64`, the walk in `f32` steps).
fn chunk(g: &Grid<'_>, (cx, cy): (u32, u32), t: Rect, p: [f32; 2], r: f32, alt: &mut f32) -> bool {
    let (bx, by) = (cx.saturating_mul(CHUNK), cy.saturating_mul(CHUNK));
    let (gx0, gy0) = (bx.max(t.x0), by.max(t.y0));
    let gx1 = t.x1.min(bx.saturating_add(CHUNK));
    let gy1 = t.y1.min(by.saturating_add(CHUNK));
    if gx1 <= gx0 || gy1 <= gy0 {
        return false;
    }
    let [min_x, _, _, max_y] = g.rect;
    let x0 = st((w(gx0 as f32) * CELL + w(min_x)) - w(p[0]));
    let y0 = st((w(max_y) - w(gy0 as f32) * CELL) - w(p[1]));
    let x1 = st(w(x0) + CELL);
    let y1 = st(w(y0) - CELL);
    let mut xs = [x0, x1, x0, x1];
    let mut ys = [y0, y0, y1, y1];
    let reset = st(w(gx1.saturating_sub(gx0) as f32) * CELL);
    let mut hit = false;
    for gy in gy0..gy1 {
        for gx in gx0..gx1 {
            let ([xa, xb, xc, xd], [ya, yb, yc, yd]) = (xs, ys);
            let (east, south) = (gx.saturating_add(1), gy.saturating_add(1));
            let nw = [xa, ya, g.h(gx, gy)];
            let ne = [xb, yb, g.h(east, gy)];
            let sw = [xc, yc, g.h(gx, south)];
            let se = [xd, yd, g.h(east, south)];
            hit |= triangle(nw, ne, sw, r, alt);
            hit |= triangle(ne, se, sw, r, alt);
            for x in &mut xs {
                *x = st(w(*x) + CELL);
            }
        }
        for x in &mut xs {
            *x = st(w(*x) - w(reset));
        }
        for y in &mut ys {
            *y = st(w(*y) - CELL);
        }
    }
    hit
}

/// One triangle, altitude only: the edges against the cylinder wall,
/// else a vertex inside it, else the origin inside the triangle; then the
/// disk on the plane.
fn triangle(a: [f32; 3], b: [f32; 3], c: [f32; 3], r: f32, alt: &mut f32) -> bool {
    let mut best = f32::INFINITY;
    let edges = edge(a, sub(b, a), r, &mut best)
        | edge(b, sub(c, b), r, &mut best)
        | edge(c, sub(a, c), r, &mut best);
    if edges {
        *alt = fmin(*alt, best);
        plane(a, b, c, r, true, alt);
        return true;
    }
    let rr = st(w(r) * w(r));
    let inside = |v: [f32; 3]| w(v[0]) * w(v[0]) + w(v[1]) * w(v[1]) < w(rr);
    if inside(a) || inside(b) || inside(c) {
        let m = if c[2] <= b[2] { c[2] } else { b[2] };
        let m = if m <= a[2] { m } else { a[2] };
        *alt = if *alt <= m { *alt } else { m };
        return true;
    }
    for (u, v) in [(a, b), (b, c), (c, a)] {
        if 0.0 < cross_z(sub(v, u), [-u[0], -u[1], -u[2]]) {
            return false;
        }
    }
    plane(a, b, c, r, false, alt);
    true
}

/// The triangle's unit plane (one `sqrt`, three divides), the lowest point
/// of the radius disk on it, folded when `contain` finds
/// it inside the triangle (or unconditionally).
fn plane(a: [f32; 3], b: [f32; 3], c: [f32; 3], r: f32, contain: bool, alt: &mut f32) {
    let e2z = st(w(a[2]) - w(b[2]));
    let e1y = st(w(c[1]) - w(b[1]));
    let e2y = st(w(a[1]) - w(b[1]));
    let e1z = st(w(c[2]) - w(b[2]));
    let e2x = st(w(a[0]) - w(b[0]));
    let e1x = st(w(c[0]) - w(b[0]));
    let ny = st(w(e2x) * w(e1z) - w(e1x) * w(e2z));
    let nx = st(w(e2z) * w(e1y) - w(e1z) * w(e2y));
    let nz = st(w(e1x) * w(e2y) - w(e1y) * w(e2x));
    let len2 = st((w(nx) * w(nx) + w(ny) * w(ny)) + w(nz) * w(nz));
    let len = st(w(len2).sqrt());
    let (nx, ny, nz) = (st(w(nx) / w(len)), st(w(ny) / w(len)), st(w(nz) / w(len)));
    let d = -st((w(a[1]) * w(ny) + w(a[0]) * w(nx)) + w(a[2]) * w(nz));
    if nx == 0.0 && ny == 0.0 {
        *alt = fmin(*alt, a[2]);
        return;
    }
    let out = disk([nx, ny, nz, d], r);
    if contain {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let z = cross_z(sub(v, u), sub(out, u));
            if !(z <= 0.0) {
                return;
            }
        }
    }
    *alt = fmin(*alt, out[2]);
}

/// The disk on the plane: the lowest point of the radius-`r` disk centred on the
/// `z` axis lying on plane `(x, y, z, d)`; `q` and the half-height
/// numerator stay `f64`.
fn disk([x, y, z, d]: [f32; 4], r: f32) -> [f32; 3] {
    let solve = |big: f32, small: f32| {
        let k = st(w(small) / w(big));
        let q = w(big) + w(small) * w(k);
        let inv = st(1.0 / w(z));
        let num = q * (w(inv) * w(r));
        let s = st((1.0 + w(k) * w(k)).sqrt());
        let h = st(num / w(s));
        let e = st(w(d) * w(inv));
        let lo = st(-w(h) - w(e));
        let hi = st(w(h) - w(e));
        let zz = if hi > lo { lo } else { hi };
        let u = st(-(w(d) + w(zz) * w(z)) / q);
        (u, st(w(u) * w(k)), zz)
    };
    if x == 0.0 {
        let (py, px, zz) = solve(y, x);
        [px, py, zz]
    } else {
        let (px, py, zz) = solve(x, y);
        [px, py, zz]
    }
}

/// The edge test: the edge `p .. p + d` against the cylinder wall of
/// radius `r`, folding the `z` of every crossing (or of the lower end when
/// the edge lies wholly inside) into `best`.
fn edge(p: [f32; 3], d: [f32; 3], r: f32, best: &mut f32) -> bool {
    let [px, py, pz] = p;
    let ex = st(w(d[0]) + w(px));
    let ey = st(w(d[1]) + w(py));
    let ez = st(w(d[2]) + w(pz));
    let p2 = w(px) * w(px) + w(py) * w(py);
    let rr = st(w(r) * w(r));
    if p2 < w(rr) && w(ex) * w(ex) + w(ey) * w(ey) < w(rr) {
        let z = if ez <= pz { ez } else { pz };
        *best = fmin(*best, z);
        return true;
    }
    let aa = st(w(d[1]) * w(d[1]) + w(d[0]) * w(d[0]));
    let bb = st((w(d[1]) * w(py) + w(d[0]) * w(px)) * 2.0);
    let cc = st(p2 - w(rr));
    let disc = st(w(bb) * w(bb) - (w(aa) * FOUR) * w(cc));
    if disc < 0.0 {
        return false;
    }
    let s = st(w(disc).sqrt());
    let (t1, t0) = if aa == 0.0 {
        let u = if bb <= 0.0 { s } else { -s };
        (st((w(cc) * 2.0) / (w(u) - w(bb))), -1.0)
    } else {
        let two = w(aa) * 2.0;
        (st((w(s) - w(bb)) / two), st((-w(bb) - w(s)) / two))
    };
    let mut hit = false;
    for t in [t1, t0] {
        if (0.0..=1.0).contains(&t) {
            *best = fmin(*best, st(w(t) * w(d[2]) + w(pz)));
            hit = true;
        }
    }
    hit
}

#[cfg(test)]
mod tests;
