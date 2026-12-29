//! The agent leg's model fallback: a cone test at radius `0.01` over an
//! agent's posed render geosets.
//!
//! | here | what it is |
//! |---|---|
//! | [`sphere_cone`] | a submodel's broad phase |
//! | [`outcode_cone`] | a vertex's outcode |
//! | [`intersect_segment_cone`] | segment × cone |
//! | [`intersect_triangle_cone`] | triangle × cone |
//! | [`intersect_cone`] | one geoset (+ the line-space transform) |
//! | [`model_intersect_cone`] | all of a model's submodels |
//! | [`model_cone_hit`] | the entry, with the agent radius |
//!
//! # Arithmetic
//!
//! `f32` per operation. Two details matter: the inside-cone test is `(r·z)²`, the
//! square of one product, not `((r·z)·r)·z`; and the sphere test sums `(d.y·p.y +
//! d.x·p.x) + d.z·p.z`.
//!
//! # What is the caller's
//!
//! The model intersect's gate (the agent drawn this frame and visible) and each
//! submodel's skips are the caller's: it passes only the parts it draws. The
//! submodel's bound sphere may be any sphere that holds the posed part: it only
//! prunes.

#![allow(
    clippy::indexing_slicing,
    reason = "fixed [f32; 3] vectors indexed by the constants 0..=2 of the client's vector code"
)]

use super::geoset::{
    OUT_ALL, OUT_BEHIND, OUT_BEYOND, OUT_X_NEG, OUT_X_POS, OUT_Y_NEG, OUT_Y_POS, line_space,
    multiply, transform_point,
};
use super::{Vec3, client_min};
use crate::Mat3x4;
use crate::intersect::plane_hq;
use crate::table_math::table_sqrt;

/// The model intersect's cone radius: `0.01`. The target widens by one unit per
/// hundred of distance.
pub const AGENT_MODEL_CONE_RADIUS: f32 = 0.01;

/// The model cone entry's tolerance on `|d|² − 1`: `0.02`. Past it Eden
/// refuses.
pub const DIR_UNIT_TOLERANCE: f64 = 0.02_f32 as f64;

/// Segment × cone's discriminant factor: `4.0`.
pub const SEGMENT_DISC_FACTOR: f32 = 4.0;

/// The broad phase: the sphere `centre`/`radius` against
/// the cone of apex `o`, unit axis `d` and slope `r`. The closest point on the
/// axis is taken only for `k > 0` (a NaN `k` too); the distance is the
/// **table** square root. There is no test against the current hit.
#[must_use]
pub fn sphere_cone(centre: Vec3, radius: f32, o: Vec3, d: Vec3, r: f32) -> bool {
    let px = centre[0] - o[0];
    let py = centre[1] - o[1];
    let pz = centre[2] - o[2];
    let k = (d[1] * py + d[0] * px) + d[2] * pz;
    // Greater or unordered projects.
    let (k, q) = if k > 0.0 || k.is_nan() {
        (k, [px - d[0] * k, py - d[1] * k, pz - k * d[2]])
    } else {
        (0.0, [px, py, pz])
    };
    let dist = table_sqrt((q[0] * q[0] + q[1] * q[1]) + q[2] * q[2]);
    dist <= k * r + radius
}

/// The cone outcode of a line-space vertex. At or behind
/// the apex (`z <= 0`, or NaN) it is the ray's sides plus [`OUT_BEHIND`]
/// (a NaN side codes positive); in front, `x` and `y` against `±r·z` (a NaN
/// codes inside) and [`OUT_BEYOND`] past `t`.
#[must_use]
pub fn outcode_cone(v: Vec3, r: f32, t: f32) -> u8 {
    // Below, equal or unordered is behind.
    if v[2] <= 0.0 || v[2].is_nan() {
        let x = if v[0] < 0.0 { OUT_X_NEG } else { OUT_X_POS };
        let y = if v[1] < 0.0 { OUT_Y_NEG } else { OUT_Y_POS };
        return x | y | OUT_BEHIND;
    }
    let w = r * v[2];
    let band = |c: f32, neg: u8, pos: u8| {
        if c < -w {
            neg
        } else if c > w {
            pos
        } else {
            0
        }
    };
    let mut code = band(v[0], OUT_X_NEG, OUT_X_POS) | band(v[1], OUT_Y_NEG, OUT_Y_POS);
    if v[2] > t {
        code |= OUT_BEYOND;
    }
    code
}

/// Segment × cone `(p, e, r, t)`: the segment
/// `p + s·e`, `s ∈ [0, 1]`, against the line-space cone `x² + y² = (r·z)²`;
/// `*t` becomes `client_min(*t, z)` at the root the client keeps. The roots use
/// the real square root; a NaN discriminant goes on.
pub fn intersect_segment_cone(p: Vec3, e: Vec3, r: f32, t: &mut f32) {
    let r2 = r * r;
    let a = (e[0] * e[0] + e[1] * e[1]) - (e[2] * e[2]) * r2;
    let half_b = (e[1] * p[1] + e[0] * p[0]) - (e[2] * p[2]) * r2;
    let b = half_b + half_b;
    let c = (p[0] * p[0] + p[1] * p[1]) - (p[2] * p[2]) * r2;
    let disc = b * b - c * (a * SEGMENT_DISC_FACTOR);
    if disc < 0.0 {
        return;
    }
    let q = disc.sqrt();
    let (lo, hi) = if a == 0.0 {
        let q = if b > 0.0 { -q } else { q };
        let s = (c + c) / (q - b);
        (s, s)
    } else {
        let s_lo = (-b - q) / (a + a);
        let s_hi = (q - b) / (a + a);
        // Only a smaller `s_hi` swaps.
        if s_hi < s_lo {
            (s_hi, s_lo)
        } else {
            (s_lo, s_hi)
        }
    };
    let on = |s: f32| (0.0..=1.0).contains(&s);
    let z = match (on(lo), on(hi)) {
        (false, false) => return,
        (true, true) => {
            let s = if e[2] > 0.0 { lo } else { hi };
            s * e[2] + p[2]
        }
        // Only one root on the segment, descending: its end, or `hi`.
        (in_lo, _) if e[2] < 0.0 => {
            if in_lo {
                e[2] + p[2]
            } else {
                hi * e[2] + p[2]
            }
        }
        (true, false) => lo * e[2] + p[2],
        // Only `hi`, not descending: the segment's start.
        (false, true) => p[2],
    };
    *t = client_min(*t, z);
}

/// Triangle × cone `(a, b, c, r, t)`: nothing if
/// `*t` is not past the lowest vertex; the lowest `z` when all three are
/// inside the cone; else the plane's hit on the cone's near side
/// (the high-quality plane) when it falls inside the triangle; else the three
/// edges ([`intersect_segment_cone`]).
pub fn intersect_triangle_cone(a: Vec3, b: Vec3, c: Vec3, r: f32, t: &mut f32) {
    let zmin = client_min(a[2], client_min(b[2], c[2]));
    if *t <= zmin {
        return;
    }
    let inside = |v: Vec3| {
        let w = v[2] * r;
        v[0] * v[0] + v[1] * v[1] <= w * w
    };
    if inside(a) && inside(b) && inside(c) {
        *t = zmin;
        return;
    }
    let p = plane_hq(a, b, c);
    if p.z != 0.0 {
        let (t_hit, hx, hy) = if p.x == 0.0 && p.y == 0.0 {
            (0.0 - p.z * p.d, 0.0, 0.0)
        } else {
            let s = (p.y * p.y + p.x * p.x).sqrt();
            let t0 = (-p.d) / p.z;
            let sp = s / p.z;
            let k = (r * t0) / (1.0 - r * sp);
            ((t0 + k * sp), (-p.x * k) / s, (-p.y * k) / s)
        };
        if *t <= t_hit {
            return;
        }
        // The `z` of `(v − u0) × (h − u0)`, each `<= 0`.
        let side = |u0: Vec3, u1: Vec3| {
            (u1[0] - u0[0]) * (hy - u0[1]) - (u1[1] - u0[1]) * (hx - u0[0]) <= 0.0
        };
        if side(a, b) && side(b, c) && side(c, a) {
            *t = t_hit;
            return;
        }
    }
    let edge = |u: Vec3, v: Vec3| [v[0] - u[0], v[1] - u[1], v[2] - u[2]];
    intersect_segment_cone(a, edge(a, b), r, t);
    intersect_segment_cone(b, edge(b, c), r, t);
    intersect_segment_cone(c, edge(c, a), r, t);
}

/// A posed render geoset as the cone test reads it: model-space positions,
/// each vertex's group (its palette matrix) and a `u16` triangle list (a
/// trailing partial triangle is ignored).
#[derive(Clone, Copy, Debug)]
pub struct SkinnedGeoset<'a> {
    /// `f32x3` model-space positions.
    pub vertices: &'a [Vec3],
    /// One group per vertex; a group past the palette takes its last matrix,
    /// as the draw does (`mesh.vert`). Missing: group 0.
    pub groups: &'a [u32],
    /// Three per triangle.
    pub indices: &'a [u16],
}

/// Reusable line-space scratch.
#[derive(Clone, Debug, Default)]
pub struct ConeScratch {
    matrices: Vec<Mat3x4>,
    points: Vec<Vec3>,
    codes: Vec<u8>,
}

/// The geoset cone test: every vertex into line space through `line_space(o, d)
/// × palette[group]` (the line-space transform, one matrix per section), the
/// cone outcodes, then each triangle not rejected and not back-facing (`0 < e`
/// culls, NaN is tested) through [`intersect_triangle_cone`]. `true` iff `*t`
/// changed (a NaN counts). `r == 0` gives no hit. An index past the vertices
/// skips its triangle.
pub fn intersect_cone(
    geoset: SkinnedGeoset<'_>,
    palette: &[Mat3x4],
    o: Vec3,
    d: Vec3,
    r: f32,
    t: &mut f32,
    scratch: &mut ConeScratch,
) -> bool {
    if r == 0.0 || palette.is_empty() {
        return false;
    }
    let line = line_space(o, d);
    scratch.matrices.clear();
    scratch
        .matrices
        .extend(palette.iter().map(|m| multiply(&line, m)));
    let last = scratch.matrices.len() - 1;
    scratch.points.clear();
    for (i, &v) in geoset.vertices.iter().enumerate() {
        let group = geoset.groups.get(i).copied().unwrap_or(0);
        let g = usize::try_from(group).map_or(last, |g| g.min(last));
        scratch
            .points
            .push(transform_point(&scratch.matrices[g], v));
    }
    let t_in = *t;
    scratch.codes.clear();
    scratch
        .codes
        .extend(scratch.points.iter().map(|&p| outcode_cone(p, r, t_in)));
    if scratch.codes.iter().fold(OUT_ALL, |acc, &c| acc & c) != 0 {
        return false;
    }
    let t0 = *t;
    for tri in geoset.indices.as_chunks::<3>().0 {
        let [i0, i1, i2] = [tri[0], tri[1], tri[2]].map(usize::from);
        let (Some(&c0), Some(&c1), Some(&c2)) = (
            scratch.codes.get(i0),
            scratch.codes.get(i1),
            scratch.codes.get(i2),
        ) else {
            continue;
        };
        if c0 & c1 & c2 & OUT_ALL != 0 {
            continue;
        }
        let (Some(&a), Some(&b), Some(&c)) = (
            scratch.points.get(i0),
            scratch.points.get(i1),
            scratch.points.get(i2),
        ) else {
            continue;
        };
        let e = (a[1] - b[1]) * (c[0] - b[0]) - (a[0] - b[0]) * (c[1] - b[1]);
        if 0.0 < e {
            continue;
        }
        intersect_triangle_cone(a, b, c, r, t);
    }
    *t != t0
}

/// One drawn submodel: its bound sphere (world space), its geoset and the
/// frame's palette (world-space matrices, one per group).
#[derive(Clone, Copy, Debug)]
pub struct ConeSubmodel<'a> {
    /// The sphere's centre.
    pub centre: Vec3,
    /// The sphere's radius.
    pub radius: f32,
    /// The posed geoset.
    pub geoset: SkinnedGeoset<'a>,
    /// One matrix per group.
    pub palette: &'a [Mat3x4],
}

/// The model's cone test `r != 0`: the submodels **last to first**, each whose
/// sphere passes [`sphere_cone`] through [`intersect_cone`] with the one shared
/// `*t` (the nearest hit wins); `true` if any changed it.
pub fn model_intersect_cone(
    submodels: &[ConeSubmodel<'_>],
    o: Vec3,
    d: Vec3,
    r: f32,
    t: &mut f32,
    scratch: &mut ConeScratch,
) -> bool {
    let mut hit = false;
    for s in submodels.iter().rev() {
        if !sphere_cone(s.centre, s.radius, o, d, r) {
            continue;
        }
        hit |= intersect_cone(s.geoset, s.palette, o, d, r, t, scratch);
    }
    hit
}

/// The model cone entry as the model intersect calls it: the hit distance from
/// `o` along `d`, nearer than `t_max`, or `None`. A `d` whose `|d|² − 1` is
/// past [`DIR_UNIT_TOLERANCE`] gives no hit (a NaN passes).
#[must_use]
pub fn model_cone_hit(
    submodels: &[ConeSubmodel<'_>],
    o: Vec3,
    d: Vec3,
    t_max: f32,
    scratch: &mut ConeScratch,
) -> Option<f32> {
    let m = (d[1] * d[1] + d[0] * d[0]) + d[2] * d[2];
    if f64::from((m - 1.0).abs()) > DIR_UNIT_TOLERANCE {
        return None;
    }
    let mut t = t_max;
    model_intersect_cone(submodels, o, d, AGENT_MODEL_CONE_RADIUS, &mut t, scratch).then_some(t)
}

#[cfg(test)]
mod tests;
