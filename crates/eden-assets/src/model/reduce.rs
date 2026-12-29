//! The parts of the client's geoset LOD reduction: the error quadrics, the
//! texture-coordinate cloud, and the collapse veto.
//!
//! When the client turns a downloaded model into its stored form, each geoset
//! may get two reduced index lists. The reducer is a quadric half-edge
//! collapse: a vertex is folded onto a neighbour, never moved, and no vertex is
//! added. This module holds the leaf maths it is built from; the mesh, the
//! priority queue and the collapse loop come on top of it.
//!
//! # Precision
//!
//! Every operation is an `f64` operation, as the client's is, and a value
//! becomes `f32` only where the client rounds it; the docs of each routine say
//! where. A single operation on two `f32` values rounded once to `f32` equals
//! the `f32` operation, so those are written in `f32`; sums of products, which
//! the client keeps unrounded, are written in `f64`. Square roots are of two
//! kinds and they are not interchangeable: the client's table root and inverse
//! root ([`table_sqrt`], [`table_inv_sqrt`]), and the hardware root of an `f64`
//! where a face area is weighted or a vector is normalised.
//!
//! [`CALC_ERROR_FACTOR`]'s role is not known.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "corner, plane and coordinate names of the maths it ports"
)]

pub mod adjacency;
pub mod mesh;

use std::ops::AddAssign;

use eden_compat::table_math::{table_inv_sqrt, table_sqrt};

/// Weight of an edge-constraint plane on an edge with flag [`EDGE_FLAG_A`].
pub const EDGE_WEIGHT_A: f32 = 100.0;
/// Weight of an edge-constraint plane on an edge with flag [`EDGE_FLAG_B`].
pub const EDGE_WEIGHT_B: f32 = 100.0;
/// Edge flag that adds [`EDGE_WEIGHT_A`]. Assumed: an open (one-face) edge.
pub const EDGE_FLAG_A: u8 = 0x02;
/// Edge flag that adds [`EDGE_WEIGHT_B`]. Assumed: a texture-coordinate seam.
pub const EDGE_FLAG_B: u8 = 0x04;
/// Distance under which two vertex positions weld into one shared vertex.
pub const WELD_EPSILON: f32 = 0.1;
/// The weld's bucket width is `WELD_EPSILON * WELD_BUCKET_SCALE`.
pub const WELD_BUCKET_SCALE: f32 = 10.0;
/// A reduced list is kept only with fewer than this share of LOD 0's indices
/// (the `f32` value, multiplied unrounded in `f64`).
pub const KEEP_RATIO: f32 = 0.9;
/// A collapse leaving a face smaller than this (cross-product length) is vetoed.
pub const MIN_FACE_AREA: f32 = 0.001;
/// A collapse turning a face's normal by this little alignment or less is vetoed.
pub const MIN_NORMAL_DOT: f32 = 0.001;
/// A collapse leaving less than this share of the texture area is vetoed (the
/// `f32` value, multiplied unrounded in `f64`).
pub const MIN_UV_AREA_RATIO: f32 = 0.6;
/// Factor the edge cost applies to a chosen collapse's error. Unknown role.
pub const CALC_ERROR_FACTOR: f32 = 4.0;

/// Rounds an `f64` result to the `f32` the client stores.
#[allow(clippy::cast_possible_truncation, reason = "the client's float store")]
fn store(x: f64) -> f32 {
    x as f32
}

/// `a x b`, each component `a.i*b.j - a.j*b.i` in `f64`, stored as `f32`.
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    let [ax, ay, az] = a.map(f64::from);
    let [bx, by, bz] = b.map(f64::from);
    [
        store(ay * bz - az * by),
        store(az * bx - ax * bz),
        store(ax * by - ay * bx),
    ]
}

/// `(x*x + y*y) + z*z` in `f64`, stored as `f32`.
fn length_sq(v: [f32; 3]) -> f32 {
    let [x, y, z] = v.map(f64::from);
    store((x * x + y * y) + z * z)
}

/// `b - a`, per component in `f32`.
fn delta(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [b[0] - a[0], b[1] - a[1], b[2] - a[2]]
}

/// The face normal: `(c - b) x (a - b)`, unnormalised.
fn face_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    cross(delta(b, c), delta(b, a))
}

/// The face's area cross product: `(b - a) x (c - a)`.
fn area_cross(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    cross(delta(a, b), delta(a, c))
}

/// A face's area weight: the hardware root of [`area_cross`]'s squared length,
/// stored, then halved.
fn face_area(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    store(f64::from(length_sq(area_cross(a, b, c))).sqrt()) * 0.5
}

/// `n` scaled by the table inverse root of its squared length, each component stored.
fn unit_normal(n: [f32; 3]) -> [f32; 3] {
    let inv = table_inv_sqrt(length_sq(n));
    n.map(|c| c * inv)
}

/// The client's high-quality normalise: an all-`+0.0` vector (bit test)
/// stays zero, else each component over the stored hardware root of the
/// stored [`length_sq`].
fn normalise_hq(v: [f32; 3]) -> [f32; 3] {
    if v.iter().all(|c| c.to_bits() == 0) {
        return [0.0; 3];
    }
    let len = store(f64::from(length_sq(v)).sqrt());
    v.map(|c| c / len)
}

/// `(n.x*p.x + n.y*p.y) + n.z*p.z` in `f64`, stored.
fn dot_stored(n: [f32; 3], p: [f32; 3]) -> f32 {
    let [nx, ny, nz] = n.map(f64::from);
    let [px, py, pz] = p.map(f64::from);
    store((nx * px + ny * py) + nz * pz)
}

/// A symmetric 4x4 error quadric and the area weight it was built from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quadric {
    /// The upper triangle `[aa, ab, ac, ad, bb, bc, bd, cc, cd, dd]` of the
    /// plane `(a, b, c, d)`'s outer product, weighted.
    pub m: [f32; 10],
    /// The summed area weight; the error divides by it.
    pub area: f32,
}

impl Quadric {
    /// The plane `(a, b, c, d)` weighted by `weight`: each entry `(p * q) * weight`,
    /// both products stored.
    #[must_use]
    pub fn from_plane(plane: [f32; 4], weight: f32) -> Self {
        let [a, b, c, d] = plane;
        Self {
            m: [
                a * a,
                b * a,
                c * a,
                a * d,
                b * b,
                c * b,
                b * d,
                c * c,
                c * d,
                d * d,
            ]
            .map(|e| e * weight),
            area: weight,
        }
    }

    /// A face's quadric: [`Self::from_plane`] of the plane through `a` with
    /// normal [`face_normal`] scaled by the table inverse root, last coefficient
    /// `-((n.x*a.x + n.y*a.y) + n.z*a.z)`, weighted by [`face_area`].
    #[must_use]
    pub fn from_face(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Self {
        let n = unit_normal(face_normal(a, b, c));
        let d = dot_stored(n, a);
        Self::from_plane([n[0], n[1], n[2], -d], face_area(a, b, c))
    }

    /// An edge-constraint quadric for edge `p -> q` of the face `[a, b, c]`:
    /// the plane through `p` whose normal is the face's unit normal (as
    /// [`Self::from_face`]) crossed with `q - p` and normalised by
    /// [`normalise_hq`], weighted by the face's area; then its matrix (not its
    /// area) is scaled by the weight `w = 0`, `w = weights.0 + 0` with flag A,
    /// then `w = w + weights.1` with flag B, each stored.
    #[must_use]
    pub fn edge_constraint(
        face: [[f32; 3]; 3],
        p: [f32; 3],
        q: [f32; 3],
        flags: u8,
        weights: (f32, f32),
    ) -> Self {
        let [a, b, c] = face;
        let n = unit_normal(face_normal(a, b, c));
        let m = normalise_hq(cross(n, delta(p, q)));
        let d = dot_stored(m, p);
        let mut quadric = Self::from_plane([m[0], m[1], m[2], -d], face_area(a, b, c));
        let mut weight = 0.0_f32;
        if flags & EDGE_FLAG_A != 0 {
            weight = weights.0 + 0.0;
        }
        if flags & EDGE_FLAG_B != 0 {
            weight += weights.1;
        }
        quadric.scale(weight);
        quadric
    }

    /// Scales the ten matrix entries; the area weight is left as it is.
    pub fn scale(&mut self, s: f32) {
        for e in &mut self.m {
            *e *= s;
        }
    }

    /// The error of placing a vertex at `v`: the table root of `|S| / area`,
    /// with `S = v' Q v` one `f64` sum, stored, grouped innermost first as
    /// `(2xy*ab + xx*aa) + 2xz*ac`, then `2x*ad +` on the left, `+ yy*bb`,
    /// `+ 2yz*bc`, `2y*bd +` on the left, `+ zz*cc`, `+ 2z*cd`, `+ dd`.
    #[must_use]
    pub fn error(&self, v: [f32; 3]) -> f32 {
        let [aa, ab, ac, ad, bb, bc, bd, cc, cd, dd] = self.m.map(f64::from);
        let [x, y, z] = v.map(f64::from);
        let (x2, y2, z2) = (x + x, y + y, z + z);
        let inner = ((x2 * y) * ab + (x * x) * aa) + (x2 * z) * ac;
        let inner = ((x2 * ad + inner) + (y * y) * bb) + (y2 * z) * bc;
        let sum = (((y2 * bd + inner) + (z * z) * cc) + z2 * cd) + dd;
        table_sqrt(store(sum).abs() / self.area)
    }
}

impl AddAssign for Quadric {
    /// Entry by entry, the area weight included, each stored.
    fn add_assign(&mut self, o: Self) {
        for (e, f) in self.m.iter_mut().zip(o.m) {
            *e = f + *e;
        }
        self.area = o.area + self.area;
    }
}

/// A weighted cloud of texture coordinates: `[w, w*u, w*v, w*(u*u + v*v)]` summed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TexCloud {
    /// Summed weight.
    pub weight: f32,
    /// Summed `w * u`.
    pub u: f32,
    /// Summed `w * v`.
    pub v: f32,
    /// Summed `w * (u*u + v*v)`.
    pub sq: f32,
}

impl TexCloud {
    /// One coordinate with weight `w`; `w * (v*v + u*u)` is one `f64` expression.
    #[must_use]
    pub fn new(uv: [f32; 2], w: f32) -> Self {
        let [u, v] = uv;
        let (u64, v64) = (f64::from(u), f64::from(v));
        Self {
            weight: w,
            u: w * u,
            v: w * v,
            sq: store(f64::from(w) * (v64 * v64 + u64 * u64)),
        }
    }

    /// The error of placing a coordinate at `uv`:
    /// `t = ((u*u + v*v)*w - (a + a)) + sq` with `a = su*u + sv*v` (one `f64`
    /// expression, stored), `s` = the
    /// table root of `t / w`, then the table root of the stored
    /// `((w * s) * SQRT_2) / TAU` (`f64`, the constants the `f32` values).
    #[must_use]
    pub fn error(&self, uv: [f32; 2]) -> f32 {
        let [u, v] = uv.map(f64::from);
        let w = f64::from(self.weight);
        let a = f64::from(self.u) * u + f64::from(self.v) * v;
        let t = store(((u * u + v * v) * w - (a + a)) + f64::from(self.sq));
        let s = f64::from(table_sqrt(t / self.weight));
        let spread =
            ((w * s) * f64::from(std::f32::consts::SQRT_2)) / f64::from(std::f32::consts::TAU);
        table_sqrt(store(spread))
    }
}

impl AddAssign for TexCloud {
    /// Component by component, each stored.
    fn add_assign(&mut self, o: Self) {
        self.weight = o.weight + self.weight;
        self.u = o.u + self.u;
        self.v = o.v + self.v;
        self.sq = o.sq + self.sq;
    }
}

/// A face's texture area: `|h * (base * 0.5)|`, where `base` is the table root
/// of the stored `dv*dv + du*du` (`du, dv = c - a`), the line normal
/// `(dv, a.u - c.u)` is scaled by the table inverse root of its stored squared
/// length, and `h = (n.u*b.u + n.v*b.v) - (a.u*n.u + a.v*n.v)`, each dot an
/// `f64` sum stored.
#[must_use]
pub fn attribute_area(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    let dv = c[1] - a[1];
    let du = c[0] - a[0];
    let dot2 = |p: [f32; 2], q: [f32; 2]| {
        let ([p0, p1], [q0, q1]) = (p.map(f64::from), q.map(f64::from));
        store(p0 * q0 + p1 * q1)
    };
    let base = table_sqrt(dot2([dv, du], [dv, du]));
    let back = a[0] - c[0];
    let inv = table_inv_sqrt(dot2([back, dv], [back, dv]));
    let n = [dv * inv, back * inv];
    let dot = |p: [f32; 2]| dot2(p, n);
    let h = dot(b) - dot(a);
    (h * (base * 0.5)).abs()
}

/// One vertex as the collapse veto sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReduceVertex {
    /// Position.
    pub pos: [f32; 3],
    /// First texture coordinate (unread when the geoset has none).
    pub uv: [f32; 2],
}

/// Whether folding vertex `from` onto `to` is allowed, given the faces around
/// `from` in the order the mesh visits them (corners as ids `vertex` resolves,
/// in the face's corner order). Per face, in order:
///
/// 1. its area (table root of [`area_cross`]'s stored squared length) joins a
///    running total, and its texture area joins the old texture total;
/// 2. with `from` replaced by `to`, a face that loses a corner is skipped;
/// 3. otherwise it is vetoed when its new area is under [`MIN_FACE_AREA`] while
///    the running total is at least that, or when the stored `f64` dot
///    `(x*x' + y*y') + z*z'` of its old and new cross products is under
///    [`MIN_NORMAL_DOT`]; its new texture area joins the new total.
///
/// Allowed unless the new texture total is under the old times
/// [`MIN_UV_AREA_RATIO`] (that product unrounded). Without texture
/// coordinates both totals are zero. A corner `vertex` cannot resolve vetoes.
#[must_use]
pub fn allow_collapse(
    vertex: impl Fn(u32) -> Option<ReduceVertex>,
    faces: &[[u32; 3]],
    from: u32,
    to: u32,
    has_uv: bool,
) -> bool {
    let uv_area = |a: ReduceVertex, b: ReduceVertex, c: ReduceVertex| {
        if has_uv {
            attribute_area(a.uv, b.uv, c.uv)
        } else {
            0.0
        }
    };
    let mut new_uv = 0.0_f32;
    let mut old_uv = 0.0_f32;
    let mut old_area = 0.0_f32;
    for &[ia, ib, ic] in faces {
        let (Some(a), Some(b), Some(c)) = (vertex(ia), vertex(ib), vertex(ic)) else {
            return false;
        };
        let old = area_cross(a.pos, b.pos, c.pos);
        old_area += table_sqrt(length_sq(old));
        old_uv += uv_area(a, b, c);
        let moved = |i: u32| if i == from { to } else { i };
        let (ja, jb, jc) = (moved(ia), moved(ib), moved(ic));
        if ja == jb || ja == jc || jb == jc {
            continue;
        }
        let (Some(a2), Some(b2), Some(c2)) = (vertex(ja), vertex(jb), vertex(jc)) else {
            return false;
        };
        let new = area_cross(a2.pos, b2.pos, c2.pos);
        if table_sqrt(length_sq(new)) < MIN_FACE_AREA && old_area >= MIN_FACE_AREA {
            return false;
        }
        let [x, y, z] = old.map(f64::from);
        let [x2, y2, z2] = new.map(f64::from);
        if store((x * x2 + y * y2) + z * z2) < MIN_NORMAL_DOT {
            return false;
        }
        new_uv += uv_area(a2, b2, c2);
    }
    // The client's strict compare: a NaN total allows the collapse.
    f64::from(new_uv).partial_cmp(&(f64::from(old_uv) * f64::from(MIN_UV_AREA_RATIO)))
        != Some(std::cmp::Ordering::Less)
}

/// A geoset's two reduced index lists and the counts its record stores.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GeosetLods {
    /// The record's `+0x08`: LOD 1's index count, LOD 0's when not reduced.
    pub n1: u32,
    /// The record's `+0x0C`: LOD 2's index count, `n1` when not reduced.
    pub n2: u32,
    /// LOD 1's indices, stored after LOD 0's iff `n1 != n0`.
    pub lod1: Vec<u16>,
    /// LOD 2's indices, stored after LOD 1's iff `n2 != n1`.
    pub lod2: Vec<u16>,
}

/// The client's LOD calculation for one geoset: `scales` are the maximum
/// collapse errors of LOD 1 and LOD 2 (`0` skips one), `seams` the seam
/// vertices (never removed). Both lists reduce LOD 0; a list is kept only
/// with fewer than [`KEEP_RATIO`] of LOD 0's indices (`f32` counts, the
/// product unrounded). `None` when the mesh is malformed (then the record
/// keeps LOD 0 alone).
#[must_use]
pub fn calculate_lod(
    scales: [f32; 2],
    vertices: &[ReduceVertex],
    has_uv: bool,
    indices: &[u16],
    seams: &[u16],
) -> Option<GeosetLods> {
    let n0 = u32::try_from(indices.len()).ok()?;
    let mut out = GeosetLods {
        n1: n0,
        n2: n0,
        ..GeosetLods::default()
    };
    if scales.iter().all(|&s| s == 0.0) {
        return Some(out);
    }
    let adj = adjacency::adjacency(&vertices.iter().map(|v| v.pos).collect::<Vec<_>>(), indices)?;
    let reduce = |max: f32| -> Option<Vec<u16>> {
        let mut mesh = mesh::Mesh::build(vertices, indices, &adj, has_uv).ok()?;
        mesh.lock(seams).ok()?;
        mesh.optimize_error(max).ok()?;
        mesh.indices().ok()
    };
    #[allow(
        clippy::cast_precision_loss,
        reason = "the client's u32 to float store"
    )]
    let keep = |count: usize| {
        let count = u32::try_from(count).unwrap_or(u32::MAX) as f32;
        f64::from(count) < f64::from(n0 as f32) * f64::from(KEEP_RATIO)
    };
    let [e1, e2] = scales;
    if e1 != 0.0 {
        let lod = reduce(e1)?;
        if keep(lod.len()) {
            out.n1 = u32::try_from(lod.len()).ok()?;
            out.lod1 = lod;
        }
    }
    out.n2 = out.n1;
    if e2 != 0.0 {
        let lod = reduce(e2)?;
        if keep(lod.len()) {
            out.n2 = u32::try_from(lod.len()).ok()?;
            out.lod2 = lod;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests;
