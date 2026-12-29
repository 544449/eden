//! The follow camera's terrain steps: the slope step ([`slope_pitch`], [`adjust_slope`]: the camera
//! line raised over the terrain between the target and the eye) and the clearance (the eye
//! lifted out of the ground by sweeping a sphere down onto the heightfield
//! triangles under it).
//!
//! - The slope pitch and the slope adjust,
//!   ported; their line list
//!   (the map's line-list query) is **Eden-derived** from the undecimated
//!   heightfield (OURS; `line_list` says how it differs). Precision:
//!   `tan`/`atan`/`sqrt` on `f64`, stored `f32`.
//!
//! - The terrain clearance `(eye, radius)`, called with `50.0` when the camera
//!   distance is past 55 and 25 and the camera has no flag `4`.
//! - The sphere sweep against one triangle (a sphere trace), with its helpers: the
//!   barycentric solve, the closest point on a triangle
//!   and on a segment.
//!
//! **What it does.** Inside the map rect, a sphere of `radius` starts
//! `10000` units above the eye (the game world is `−Z` up: `z − 10000`) and moves along
//! `(0, 0, +1)`; every 96-unit cell under `eye.xy ± radius` is tested as its
//! two triangles, NW-NE-SW then SW-NE-SE. The first contact `t < 10000` sets
//! `eye.z = (z − 10000) + t`: the eye keeps `radius` clear of the ground and is
//! never pushed below where it was. No contact: the eye as it was. Outside the
//! map rect: the eye as it was. A rect that covers no whole cell: the client
//! returns `(0, 0, 0)`, ported as is.
//!
//! **Precision:** `f32` per operation in the client's order. The plane normal
//! is normalised with the table root (`eden_compat::table_inv_sqrt`); the square
//! root is `f32::sqrt`; the cell bounds use the client's float-to-unsigned
//! floor and ceil.

use eden_compat::intersect::{CELL_SIZE, HeightGrid};
use eden_compat::pick::altitude::map_altitude_at;
use eden_compat::pick::geoset::Scratch;
use eden_compat::table_math::{f32_to_u32_floor, table_inv_sqrt};

/// The terrain clearance's sphere radius (`50.0f`).
pub const CLEARANCE_RADIUS: f32 = 50.0;
/// How far above the eye the sweep starts, and its reach.
pub const CLEARANCE_REACH: f32 = 10_000.0;
/// The sweep's direction: down, game `+Z`.
const SWEEP_DOWN: [f32; 3] = [0.0, 0.0, 1.0];

/// The ground the camera keeps clear of: the map rect
/// and the terrain heightfield (the clearance bounds it
/// `(0, 0, dim_x + 1, dim_y + 1)` — the grid's columns and rows).
#[derive(Debug, Clone, Copy)]
pub struct CameraGround<'a> {
    /// The heightfield, rows from the rect's `y1`.
    pub grid: HeightGrid<'a>,
    /// `{x0, y0, x1, y1}`; the cells start at `(x0, y1)`.
    pub map_rect: [f32; 4],
    /// The map's `Sight` chunk and its instance states, for the occlusion
    /// pull-in (`super::sight`); `None`: no pull-in.
    pub sight: Option<super::sight::CameraSight<'a>>,
}

/// The ground's altitude under `at` (the sea's surface where it is higher;
/// `at` clamped to the map; 0 where there is no terrain).
#[must_use]
pub fn altitude(ground: &CameraGround<'_>, at: [f32; 3]) -> f32 {
    map_altitude_at(
        ground.map_rect,
        Some(&ground.grid),
        (at[0], at[1], 0),
        0.0,
        |_| None,
        &mut Scratch::default(),
    )
}

/// **OURS**: how far `eye` goes up (`z`, negative or 0) to stand
/// [`CLEARANCE_RADIUS`] over the ground under it.
#[must_use]
pub fn lift_over(ground: &CameraGround<'_>, eye: [f32; 3]) -> f32 {
    (altitude(ground, eye) - CLEARANCE_RADIUS - eye[2]).min(0.0)
}

/// The terrain clearance `(eye, radius)` (module docs).
#[must_use]
pub fn terrain_clearance(ground: &CameraGround<'_>, eye: [f32; 3], radius: f32) -> [f32; 3] {
    let [x0, y0, x1, y1] = ground.map_rect;
    let [ex, ey, ez] = eye;
    // `!(x0 <= x)`, `!(y0 <= y)`, `x1 <= x`, `y1 <= y`: outside (or NaN).
    if !ordered_le(x0, ex) || !ordered_le(y0, ey) || x1 <= ex || y1 <= ey {
        return eye;
    }
    let origin = [ex + 0.0, ey + 0.0, ez - CLEARANCE_REACH];
    let max_row = cell_ceil(radius + (y1 - ey));
    let max_col = cell_ceil((ex - x0) + radius);
    let min_row = cell_floor((y1 - ey) - radius);
    let min_col = cell_floor((ex - x0) - radius);
    // The bounds: `(0, 0, columns, rows)`, the high ends less one.
    let max_row = max_row.min(ground.grid.rows().saturating_sub(1));
    let max_col = max_col.min(ground.grid.columns().saturating_sub(1));
    if !(min_col < max_col && min_row < max_row) {
        return [0.0, 0.0, 0.0];
    }
    let mut best = f32::INFINITY;
    for row in min_row..max_row {
        #[allow(
            clippy::cast_precision_loss,
            reason = "the client's `(float)(row * 96)`; a row index is far below 2^24"
        )]
        let top = y1 - row.saturating_mul(CELL_STEP) as f32;
        let bottom = top - CELL_SIZE;
        for col in min_col..max_col {
            #[allow(
                clippy::cast_precision_loss,
                reason = "the client's `(float)(col * 96)`"
            )]
            let left = col.saturating_mul(CELL_STEP) as f32 + x0;
            let right = left + CELL_SIZE;
            let h = |c: u32, r: u32| ground.grid.height_at(c, r);
            // `col + 1 <= max_col <= columns - 1`: in the grid.
            let (east, south) = (col.saturating_add(1), row.saturating_add(1));
            let nw = [left, top, h(col, row)];
            let ne = [right, top, h(east, row)];
            let sw = [left, bottom, h(col, south)];
            let se = [right, bottom, h(east, south)];
            for [a, b, c] in [[nw, ne, sw], [sw, ne, se]] {
                if let Some(t) = sphere_sweep(origin, radius, SWEEP_DOWN, CLEARANCE_REACH, a, b, c)
                    && t < best
                {
                    best = t;
                }
            }
        }
    }
    #[allow(clippy::float_cmp, reason = "the client tests the exact infinity")]
    if best == f32::INFINITY {
        return eye;
    }
    let [ox, oy, oz] = origin;
    [ox + best * 0.0, best * 0.0 + oy, best + oz]
}

/// The integer cell size the client multiplies indices by (`* 0x60`).
const CELL_STEP: u32 = 96;

/// The client's float-to-unsigned floor of `max(v, 0) / 96`.
fn cell_floor(v: f32) -> u32 {
    let v = if v < 0.0 { 0.0 } else { v };
    f32_to_u32_floor(v / CELL_SIZE)
}

/// The client's float-to-unsigned ceil of `max(v, 0) / 96`.
fn cell_ceil(v: f32) -> u32 {
    let v = if v < 0.0 { 0.0 } else { v };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "non-negative and far below 2^32 cells; the client's `(int)ceilf`"
    )]
    let cells = (v / CELL_SIZE).ceil() as u32;
    cells
}

/// The sphere sweep against triangle `(a, b, c)`:
/// the first `t` in `[0, max_t)` at which a sphere of `radius` at `origin +
/// t·dir` touches the triangle, from its front side.
///
/// The plane's normal is `(c − b) × (a − b)`, table-normalised; a sphere
/// starting nearer the plane than `radius` (or behind it) does not hit. The
/// contact point on the plane inside the triangle is the answer; outside it,
/// the triangle's nearest point to it is swept back against the sphere.
#[allow(clippy::many_single_char_names, reason = "the geometry's own names")]
fn sphere_sweep(
    origin: [f32; 3],
    radius: f32,
    dir: [f32; 3],
    max_t: f32,
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
) -> Option<f32> {
    let az = a[2] - b[2];
    let cy = c[1] - b[1];
    let ay = a[1] - b[1];
    let cz = c[2] - b[2];
    let nx = cy * az - cz * ay;
    let ny = (a[0] - b[0]) * cz - (c[0] - b[0]) * az;
    let nz = (c[0] - b[0]) * ay - (a[0] - b[0]) * cy;
    let inv = table_inv_sqrt(nz * nz + ny * ny + nx * nx);
    let (ny, nx, nz) = (ny * inv, nx * inv, nz * inv);
    let d = -(a[2] * nz + a[0] * nx + a[1] * ny);
    if origin[2] * nz + origin[0] * nx + origin[1] * ny + d < radius {
        return None;
    }
    let p = [
        origin[0] - nx * radius,
        origin[1] - ny * radius,
        origin[2] - nz * radius,
    ];
    let dist = nz * p[2] + nx * p[0] + ny * p[1] + d;
    let along = dir[1] * ny + dir[0] * nx + dir[2] * nz;
    // Misses only when
    // `dist / max_t > -along` (ordered); NaN goes on.
    if dist / max_t > -along {
        return None;
    }
    let mut t = -dist / along;
    let q = [dir[0] * t + p[0], p[1] + dir[1] * t, p[2] + dir[2] * t];
    let (u, v) = barycentric(a, b, c, q);
    let s = u + v;
    // `u < 0 || v < 0 || (s < 1) == (s == 1)`: past the far edge, or NaN.
    if u < 0.0 || v < 0.0 || !ordered_le(s, 1.0) {
        let r = closest_on_triangle(q, a, b, c);
        let e = [r[0] - origin[0], r[1] - origin[1], r[2] - origin[2]];
        let bq = (0.0 - dir[2]) * e[2] + (0.0 - dir[1]) * e[1] + (0.0 - dir[0]) * e[0];
        let cq = (e[2] * e[2] + e[0] * e[0] + e[1] * e[1]) - radius * radius;
        if 0.0 < cq && 0.0 < bq {
            return None;
        }
        let root_sq = bq * bq - cq;
        if root_sq < 0.0 {
            return None;
        }
        t = -bq - root_sq.sqrt();
    }
    // A hit only when
    // `max_t > t` (ordered); a NaN `t` misses.
    if max_t > t { Some(t) } else { None }
}

/// Ordered `a <= b`: false when either is NaN.
fn ordered_le(a: f32, b: f32) -> bool {
    a <= b
}

/// `p`'s coordinates along `b − a` and `c − a`.
fn barycentric(a: [f32; 3], b: [f32; 3], c: [f32; 3], p: [f32; 3]) -> (f32, f32) {
    let (e1x, e1y, e1z) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    let (e2x, e2y, e2z) = (c[0] - a[0], c[1] - a[1], c[2] - a[2]);
    let e22 = e2z * e2z + e2y * e2y + e2x * e2x;
    let e11 = e1z * e1z + e1y * e1y + e1x * e1x;
    let e12 = e2z * e1z + e2x * e1x + e2y * e1y;
    let w1 = (p[1] - a[1]) * e1y + (p[0] - a[0]) * e1x + (p[2] - a[2]) * e1z;
    let w2 = e2x * (p[0] - a[0]) + e2y * (p[1] - a[1]) + e2z * (p[2] - a[2]);
    let inv = 1.0 / (e11 * e22 - e12 * e12);
    ((w1 * e22 - w2 * e12) * inv, (w2 * e11 - w1 * e12) * inv)
}

/// The nearest point of triangle `(a, b, c)`'s edges to `p`:
/// `ab` wins only when strictly nearest, then `ca` over
/// `bc` on a tie.
fn closest_on_triangle(p: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let ab = closest_on_segment(p, a, b);
    let bc = closest_on_segment(p, b, c);
    let ca = closest_on_segment(p, c, a);
    let sq = |q: [f32; 3]| {
        (p[2] - q[2]) * (p[2] - q[2])
            + (p[1] - q[1]) * (p[1] - q[1])
            + (p[0] - q[0]) * (p[0] - q[0])
    };
    let (d_ab, d_bc) = (sq(ab), sq(bc));
    let d_ca = (p[2] - ca[2]) * (p[2] - ca[2])
        + (p[0] - ca[0]) * (p[0] - ca[0])
        + (p[1] - ca[1]) * (p[1] - ca[1]);
    if d_ab < d_bc && d_ab < d_ca {
        ab
    } else if d_ca <= d_bc {
        ca
    } else {
        bc
    }
}

/// The nearest point of segment `ab` to `p`.
fn closest_on_segment(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    let dy = b[1] - a[1];
    let dx = b[0] - a[0];
    let dz = b[2] - a[2];
    let t = (p[2] - a[2]) * dz + (p[0] - a[0]) * dx + (p[1] - a[1]) * dy;
    // `(t < 0) != (t == 0)`: at or before `a`; NaN goes on.
    if t <= 0.0 {
        return a;
    }
    let len_sq = dz * dz + dx * dx + dy * dy;
    // `(l < t) != (l == t)`: at or past `b`.
    if len_sq <= t {
        return b;
    }
    let t = t / len_sq;
    [t * dx + a[0], dy * t + a[1], dz * t + a[2]]
}

/// The slope adjust's margin over the terrain at the eye end of the line.
pub const SLOPE_MARGIN: f32 = 40.0;
/// The slope adjust ignores terrain nearer the target than this, horizontally.
pub const SLOPE_NEAR: f32 = 25.0;
/// The line list's copy keeps a point only when it differs from the
/// next by more than this on an axis.
pub const LINE_KEEP: f32 = 0.1;

/// The slope pitch `(dir, pitch, dist, T)`: the pitch that
/// lifts the camera line from `T` along `−dir` over the terrain between them; `pitch` itself when
/// `dir` is zero or nothing is in the way.
#[must_use]
pub fn slope_pitch(
    ground: &CameraGround<'_>,
    dir: [f32; 2],
    pitch: f32,
    dist: f32,
    target: [f32; 3],
) -> f32 {
    // Either component non-zero (the flag-0x10 test is the caller's).
    #[allow(clippy::float_cmp, reason = "the client tests the exact zeros")]
    let zero = dir[0] == 0.0 && dir[1] == 0.0;
    if zero {
        return pitch;
    }
    let slope = -crt(f64::from(pitch).tan());
    let adjusted = adjust_slope(ground, dir, slope, dist, target);
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    let same = adjusted == slope;
    if same {
        pitch
    } else {
        -crt(f64::from(adjusted).atan())
    }
}

/// The slope adjust `(dir, m, dist, T)`:
/// in the vertical plane through `T` along `−dir`, the
/// steepest line from `T` (slope `m`, rise per unit, game `−Z` up) that clears
/// the terrain profile by a margin growing to [`SLOPE_MARGIN`] at the eye
/// circle of radius `dist`; terrain within [`SLOPE_NEAR`] of `T` is ignored.
#[must_use]
#[allow(clippy::many_single_char_names, reason = "the geometry's own names")]
pub fn adjust_slope(
    ground: &CameraGround<'_>,
    dir: [f32; 2],
    slope: f32,
    dist: f32,
    target: [f32; 3],
) -> f32 {
    #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
    if dist == 0.0 {
        return slope;
    }
    let from = [target[0], target[1]];
    let to = [target[0] - dir[0] * dist, target[1] - dir[1] * dist];
    adjust_profile(line_list(ground, from, to), slope, dist, target)
}

/// The slope adjust after the line-list query: `list` (map points from
/// `target` outward) as the profile `(s, 0, z − 40·s/dist − T.z)`, then the
/// steepest clearing slope (module docs of [`adjust_slope`]).
#[allow(clippy::many_single_char_names, reason = "the geometry's own names")]
fn adjust_profile(mut list: Vec<[f32; 3]>, slope: f32, dist: f32, target: [f32; 3]) -> f32 {
    // The client requires at least two: the fallback guarantees it.
    for q in &mut list {
        let dy = q[1] - target[1];
        let dx = q[0] - target[0];
        let s = (dy * dy + dx * dx).sqrt();
        let z = q[2] - (s * SLOPE_MARGIN) / dist;
        *q = [s, 0.0, z - target[2]];
    }
    let d2 = dist * dist;
    let mut m = slope;
    let mut points = list.into_iter();
    let Some(mut prev) = points.next() else {
        return m;
    };
    let mut stopped = None;
    for q in points.by_ref() {
        let [qx, _, qz] = q;
        let along = qx * m;
        let zz = if along < qz { along } else { qz };
        // `zz² + qx² < d2`, ordered: at or past the eye circle (or NaN) stops.
        if !ordered_lt(zz * zz + qx * qx, d2) {
            stopped = Some(q);
            break;
        }
        if SLOPE_NEAR <= qx {
            let s = qz / qx;
            // `m < s` keeps `m`; equal, lower or NaN takes `s`.
            if !ordered_lt(m, s) {
                m = s;
            }
        }
        prev = q;
    }
    let Some(mut q) = stopped else {
        return m;
    };
    // Points at the previous point's distance are skipped.
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    while q[0] == prev[0] {
        match points.next() {
            Some(next) => q = next,
            None => return m,
        }
    }
    let [qx, _, qz] = q;
    if !ordered_lt(qz, qx * m) {
        return m;
    }
    let k = (qz - prev[2]) / (qx - prev[0]);
    let c = qz - qx * k;
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    let xi = if k == m { qx } else { c / (m - k) };
    let reach = (xi * m) * (xi * m) + xi * xi;
    // `(d2 < reach) != (d2 == reach)`: the crossing is at or past the eye.
    if d2 <= reach {
        return m;
    }
    let b = (k + k) * c;
    let q = k * k + 1.0;
    let xe = ((b * b - (4.0 * (c * c - d2)) * q).sqrt() - b) / (q + q);
    (xe * k + c) / xe
}

/// Ordered `a < b`: false when either is NaN.
fn ordered_lt(a: f32, b: f32) -> bool {
    a < b
}

/// An `f64` result stored as `f32`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the client stores a double result as f32"
)]
const fn crt(v: f64) -> f32 {
    v as f32
}

/// The line-list query `(from, to)` — **Eden-derived, not the client's
/// producer (OURS).** The client's line list walks the terrain's streamed chunk
/// meshes (their quadtree at the chunk's current decimation), which Eden's
/// camera does not have. This walks the undecimated heightfield instead: the
/// segment's start, every crossing of a cell edge or a cell's NE–SW diagonal,
/// and its end, each at the triangle's height there — the same surface where a
/// chunk is not decimated. Then the client's copy (ported): a point is kept
/// only when it differs from the next by more than [`LINE_KEEP`] on an axis,
/// the last always; fewer than two points → `[(from, 0), (to, 0)]` (the
/// client's fallback, ported).
#[must_use]
pub fn line_list(ground: &CameraGround<'_>, from: [f32; 2], to: [f32; 2]) -> Vec<[f32; 3]> {
    let raw = heightfield_line(ground, from, to);
    let mut out = Vec::with_capacity(raw.len());
    if raw.len() > 2 {
        for pair in raw.windows(2) {
            let [a, b] = pair else {
                continue;
            };
            // `|a − b| > 0.1` on an axis, ordered.
            let differs = a
                .iter()
                .zip(b)
                .any(|(p, n)| ordered_lt(LINE_KEEP, (p - n).abs()));
            if differs {
                out.push(*a);
            }
        }
        out.extend(raw.last().copied());
    } else {
        out = raw;
    }
    if out.len() < 2 {
        return vec![[from[0], from[1], 0.0], [to[0], to[1], 0.0]];
    }
    out
}

/// The heightfield's profile under the segment `from → to` (Eden-derived,
/// see [`line_list`]), clipped to the grid.
#[allow(clippy::many_single_char_names, reason = "the geometry's own names")]
fn heightfield_line(ground: &CameraGround<'_>, from: [f32; 2], to: [f32; 2]) -> Vec<[f32; 3]> {
    let [x0, _, _, y1] = ground.map_rect;
    #[allow(
        clippy::cast_precision_loss,
        reason = "a grid side is far below 2^24 cells"
    )]
    let (cols, rows) = (
        ground.grid.columns().saturating_sub(1) as f32,
        ground.grid.rows().saturating_sub(1) as f32,
    );
    // Cell coordinates: `u` east from `x0`, `v` south from `y1`, in cells.
    let cell = |p: [f32; 2]| [(p[0] - x0) / CELL_SIZE, (y1 - p[1]) / CELL_SIZE];
    let (a, b) = (cell(from), cell(to));
    let (du, dv) = (b[0] - a[0], b[1] - a[1]);
    // The segment's part inside `[0, cols] × [0, rows]`.
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;
    for (start, delta, size) in [(a[0], du, cols), (a[1], dv, rows)] {
        #[allow(clippy::float_cmp, reason = "a segment parallel to the axis")]
        if delta == 0.0 {
            if !(ordered_le(0.0, start) && ordered_le(start, size)) {
                return Vec::new();
            }
            continue;
        }
        let (ta, tb) = ((0.0 - start) / delta, (size - start) / delta);
        t0 = t0.max(ta.min(tb));
        t1 = t1.min(ta.max(tb));
    }
    if !ordered_le(t0, t1) {
        return Vec::new();
    }
    let mut ts = vec![t0, t1];
    // Crossings of `u = k`, `v = k` and `u + v = k` (the diagonals).
    for (start, delta) in [(a[0], du), (a[1], dv), (a[0] + a[1], du + dv)] {
        #[allow(clippy::float_cmp, reason = "no crossing of a parallel family")]
        if delta == 0.0 {
            continue;
        }
        let (lo, hi) = {
            let (s, e) = (start + delta * t0, start + delta * t1);
            (s.min(e), s.max(e))
        };
        let mut k = lo.ceil();
        while k <= hi {
            ts.push((k - start) / delta);
            k += 1.0;
        }
    }
    ts.retain(|t| *t >= t0 && *t <= t1);
    ts.sort_by(f32::total_cmp);
    ts.dedup();
    ts.into_iter()
        .map(|t| {
            let (u, v) = (a[0] + du * t, a[1] + dv * t);
            let x = x0 + u * CELL_SIZE;
            let y = y1 - v * CELL_SIZE;
            [x, y, surface(ground, u, v, cols, rows)]
        })
        .collect()
}

/// The terrain triangle's height at cell coordinates `(u, v)`: NW-NE-SW when
/// `u + v <= 1` inside the cell, else SW-NE-SE.
fn surface(ground: &CameraGround<'_>, u: f32, v: f32, cols: f32, rows: f32) -> f32 {
    let cu = u.floor().clamp(0.0, (cols - 1.0).max(0.0));
    let cv = v.floor().clamp(0.0, (rows - 1.0).max(0.0));
    let (fu, fv) = (u - cu, v - cv);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to the grid above"
    )]
    let (col, row) = (cu as u32, cv as u32);
    let h = |c: u32, r: u32| ground.grid.height_at(c, r);
    let (east, south) = (col.saturating_add(1), row.saturating_add(1));
    let (nw, ne, sw, se) = (h(col, row), h(east, row), h(col, south), h(east, south));
    if fu + fv <= 1.0 {
        nw + fu * (ne - nw) + fv * (sw - nw)
    } else {
        se + (1.0 - fu) * (sw - se) + (1.0 - fv) * (ne - se)
    }
}

#[cfg(test)]
mod tests;
