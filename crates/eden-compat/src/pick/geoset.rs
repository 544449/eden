//! The walkable-prop leg of the pick: a prop's collision geosets, taken into
//! the ray's own frame and tested triangle by triangle.
//!
//! | here | client |
//! |---|---|
//! | [`prop_world`] | the model instance's world transform (+ the model's set position) |
//! | [`multiply_rows`] | the matrix multiply by three rows |
//! | [`multiply`] | the matrix product constructor |
//! | [`line_space`] | the look-at matrix constructor |
//! | [`transform_point`] | the vertex loop of the line-space transform |
//! | [`outcode`] | part of the geoset ray test |
//! | [`intersect_triangle_ray`] | triangle × ray |
//! | [`intersect_ray`] | the geoset ray test |
//! | [`first_geoset_hit`] | the model collision cone test |
//! | [`outcode_cylinder`] | part of the geoset cylinder test |
//! | [`intersect_cylinder`] | the geoset cylinder test |
//! | [`geoset_intersect_cylinder`] | the geoset cylinder entry |
//!
//! # Props take the RAY leaf, not the cone
//!
//! The client's geoset cone entry sends `radius == 0.0` to
//! the geoset ray test, whose leaf is triangle × ray; only a
//! non-zero radius reaches the cone test. Props always pass `0.0`.
//!
//! # What a prop is tested with
//!
//! The model file's **collision geosets** (`0x0FA0`), one group, `u16`
//! triangles, never the render geosets and never a LOD. The world matrix is
//! built from the Props record's position, forward, up and uniform scale; bones
//! are never used for a prop.

#![allow(
    clippy::indexing_slicing,
    reason = "fixed [f32; 4] / [f32; 3] rows indexed by the constants 0..=3 of the client's matrix loops"
)]

use super::{Vec3, client_max, client_min};
use crate::Mat3x4;
use crate::intersect::intersect_triangle_cylinder;
use crate::table_math::table_inv_sqrt;

/// The default forward, `(0, 1, 0)`, used when either basis vector's squared
/// length is off by `0.01` or more.
pub const DEFAULT_FORWARD: Vec3 = [0.0, 1.0, 0.0];

/// The default up, `(0, 0, -1)`.
pub const DEFAULT_UP: Vec3 = [0.0, 0.0, -1.0];

/// The tolerance on `|v|² − 1`.
pub const BASIS_TOLERANCE: f32 = 0.01;

/// The identity matrix the transform identity pushes.
pub const IDENTITY: Mat3x4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// The outcode bits of [`outcode`]: `x < 0`, `x >= 0`, `y < 0`, `y >= 0`,
/// `z < 0` (behind the origin) and `z > t` (past the current hit).
pub const OUT_X_NEG: u8 = 0x01;
/// See [`OUT_X_NEG`].
pub const OUT_X_POS: u8 = 0x02;
/// See [`OUT_X_NEG`].
pub const OUT_Y_NEG: u8 = 0x04;
/// See [`OUT_X_NEG`].
pub const OUT_Y_POS: u8 = 0x08;
/// See [`OUT_X_NEG`].
pub const OUT_BEHIND: u8 = 0x10;
/// See [`OUT_X_NEG`].
pub const OUT_BEYOND: u8 = 0x20;
/// Every outcode bit: the AND of a geoset's codes starts here.
pub const OUT_ALL: u8 = 0x3f;

/// The client's matrix multiply: `M × R` where `R`'s rows are `a`, `b`, `c`
/// (each `[x, y, z, w]`).
#[must_use]
pub fn multiply_rows(m: &Mat3x4, a: [f32; 4], b: [f32; 4], c: [f32; 4]) -> Mat3x4 {
    let mut out = [[0.0_f32; 4]; 3];
    for (o, r) in out.iter_mut().zip(m) {
        for j in 0..3 {
            o[j] = (r[0] * a[j] + r[1] * b[j]) + r[2] * c[j];
        }
        o[3] = ((r[0] * a[3] + r[1] * b[3]) + r[2] * c[3]) + r[3];
    }
    out
}

/// The client's matrix product `(A, B)`: `A × B` — `B` applied
/// first. The client's association.
#[must_use]
pub fn multiply(a: &Mat3x4, b: &Mat3x4) -> Mat3x4 {
    let mut out = [[0.0_f32; 4]; 3];
    for (o, r) in out.iter_mut().zip(a) {
        for j in 0..3 {
            o[j] = (r[0] * b[0][j] + r[1] * b[1][j]) + r[2] * b[2][j];
        }
        o[3] = ((r[0] * b[0][3] + r[1] * b[1][3]) + r[2] * b[2][3]) + r[3];
    }
    out
}

/// A prop's world matrix: `Identity × Basis(pos, fwd, up) × Scale(s)`, as
/// positioning and then the world transform build it.
///
/// **Both** vectors are replaced with [`DEFAULT_FORWARD`]/[`DEFAULT_UP`] when
/// either squared length is off by [`BASIS_TOLERANCE`] or more (a NaN length
/// passes the test, as it does in the client). The basis rows are `(-c.x, c.y,
/// -c.z | pos.x)`, `(-f.x, f.y, -f.z | pos.y)` and `(-u.x, u.y, -u.z | pos.z)`
/// with `c = f × u`; the scale step runs unless `scale` is `1.0` **bit for
/// bit** (the client compares bits).
#[must_use]
pub fn prop_world(position: Vec3, forward: Vec3, up: Vec3, scale: f32) -> Mat3x4 {
    let [f, u] = settle_basis(forward, up);
    let cx = u[2] * f[1] - f[2] * u[1];
    let cy = u[0] * f[2] - f[0] * u[2];
    let cz = u[1] * f[0] - f[1] * u[0];
    let a = [-cx, cy, -cz, position[0]];
    let b = [-f[0], f[1], -f[2], position[1]];
    let c = [-u[0], u[1], -u[2], position[2]];
    let world = multiply_rows(&IDENTITY, a, b, c);
    if scale.to_bits() == 1.0_f32.to_bits() {
        return world;
    }
    multiply_rows(
        &world,
        [scale, 0.0, 0.0, 0.0],
        [0.0, scale, 0.0, 0.0],
        [0.0, 0.0, scale, 0.0],
    )
}

/// Validates the two basis vectors.
fn settle_basis(forward: Vec3, up: Vec3) -> [Vec3; 2] {
    let [fx, fy, fz] = forward;
    let [ux, uy, uz] = up;
    let fm = (fz * fz + fy * fy) + fx * fx;
    let um = (ux * ux + uy * uy) + uz * uz;
    // `0.01 <= fabs(m - 1.0)`: a NaN magnitude is not `>=`, so it passes.
    if BASIS_TOLERANCE <= (fm - 1.0).abs() || BASIS_TOLERANCE <= (um - 1.0).abs() {
        [DEFAULT_FORWARD, DEFAULT_UP]
    } else {
        [forward, up]
    }
}

/// The client's look-at `(o, d, up)`: the look-at whose
/// rows are the **line-space** axes, the ray being `+z` through the origin.
///
/// `up` is `(1, 0, 0)` when `|d.y| > |d.x|`, else `(0, 1, 0)` — a tie or a NaN
/// takes `(0, 1, 0)` (the line-space transform). Row 2 is `d`
/// itself, so line-space `z` is the distance along the (unit) ray. The two
/// normalisations use the real `sqrt` and a real divide, not the table.
#[must_use]
pub fn line_space(o: Vec3, d: Vec3) -> Mat3x4 {
    let up: Vec3 = if d[1].abs() > d[0].abs() {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let neg = [0.0 - o[0], 0.0 - o[1], 0.0 - o[2]];
    // Row 0 = normalize(up × d).
    let x0 = d[2] * up[1] - up[2] * d[1];
    let y0 = d[0] * up[2] - up[0] * d[2];
    let z0 = d[1] * up[0] - up[1] * d[0];
    let n0 = 1.0 / ((y0 * y0 + x0 * x0) + z0 * z0).sqrt();
    let (m00, m01, m02) = (n0 * x0, n0 * y0, n0 * z0);
    let m03 = (neg[0] * m00 + neg[1] * m01) + neg[2] * m02;
    // Row 1 = normalize(d × row 0).
    let x1 = m02 * d[1] - d[2] * m01;
    let y1 = d[2] * m00 - d[0] * m02;
    let z1 = m01 * d[0] - m00 * d[1];
    let n1 = 1.0 / ((x1 * x1 + y1 * y1) + z1 * z1).sqrt();
    let (m10, m11, m12) = (n1 * x1, y1 * n1, n1 * z1);
    let m13 = (m10 * neg[0] + m11 * neg[1]) + m12 * neg[2];
    // Row 2 = d, verbatim.
    let m23 = (d[0] * neg[0] + d[1] * neg[1]) + d[2] * neg[2];
    [
        [m00, m01, m02, m03],
        [m10, m11, m12, m13],
        [d[0], d[1], d[2], m23],
    ]
}

/// One vertex through `m`: `((M0·x + M1·y) + M2·z) + M3` per row, the client's
/// order.
#[must_use]
pub fn transform_point(m: &Mat3x4, v: Vec3) -> Vec3 {
    let row = |r: &[f32; 4]| ((r[0] * v[0] + r[1] * v[1]) + r[2] * v[2]) + r[3];
    [row(&m[0]), row(&m[1]), row(&m[2])]
}

/// The ray outcode of a line-space vertex against the current hit `t`. Its NaN
/// outcomes are kept: a NaN `x` or `y` codes as the non-negative side, a NaN
/// `z` as neither behind nor beyond.
#[must_use]
pub fn outcode(v: Vec3, t: f32) -> u8 {
    let mut code = if v[0] < 0.0 { OUT_X_NEG } else { OUT_X_POS };
    code |= if v[1] < 0.0 { OUT_Y_NEG } else { OUT_Y_POS };
    if v[2] < 0.0 {
        code |= OUT_BEHIND;
    } else if v[2] > t {
        code |= OUT_BEYOND;
    }
    code
}

/// The client's triangle × ray `(a, b, c, t)`: the line-space ray
/// (`+z` through the origin) against one triangle; `*t` becomes
/// `min(*t, z)` on a hit.
///
/// The three 2-D edge tests reject on `> 0` (so an edge or vertex on the
/// ray is a hit, and NaN passes), the normal is `(c − b) × (a − b)`
/// normalised with the **table** inverse square root over `(nx² + ny²) + nz²`
/// (in that order), the plane's `z` at the origin is clamped
/// into the triangle's `z` range, and there is **no `z >= 0` guard**. A
/// ray parallel to the plane takes the triangle's smallest `z`.
///
/// Where the client asserts — a NaN normal `z` or a NaN hit — Eden leaves
/// `*t` untouched instead.
pub fn intersect_triangle_ray(a: Vec3, b: Vec3, c: Vec3, t: &mut f32) {
    let e0 = (b[0] - a[0]) * (0.0 - a[1]) - (b[1] - a[1]) * (0.0 - a[0]);
    if 0.0 < e0 {
        return;
    }
    let e1 = (c[0] - b[0]) * (0.0 - b[1]) - (c[1] - b[1]) * (0.0 - b[0]);
    if e1 > 0.0 {
        return;
    }
    let e2 = (a[0] - c[0]) * (0.0 - c[1]) - (a[1] - c[1]) * (0.0 - c[0]);
    if e2 > 0.0 {
        return;
    }
    let az_bz = a[2] - b[2];
    let cy_by = c[1] - b[1];
    let ay_by = a[1] - b[1];
    let cz_bz = c[2] - b[2];
    let mut nx = cy_by * az_bz - cz_bz * ay_by;
    let ax_bx = a[0] - b[0];
    let cx_bx = c[0] - b[0];
    let mut ny = cz_bz * ax_bx - az_bz * cx_bx;
    let mut nz = ay_by * cx_bx - cy_by * ax_bx;
    let inv = table_inv_sqrt((nx * nx + ny * ny) + nz * nz);
    nx *= inv;
    ny *= inv;
    nz *= inv;
    if nz.is_nan() {
        return;
    }
    // `nz == 0` (a vertical triangle) takes the lowest vertex.
    let z = if nz == 0.0 {
        client_min(a[2], client_min(b[2], c[2]))
    } else {
        let s = (a[0] * nx + ny * a[1]) + a[2] * nz;
        let z = s / nz;
        if z.is_nan() {
            return;
        }
        let zmin = client_min(a[2], client_min(b[2], c[2]));
        let zmax = client_max(a[2], client_max(b[2], c[2]));
        let mut zr = z;
        if zmin > z {
            zr = zmin;
        }
        if zmax < zr {
            zr = zmax;
        }
        zr
    };
    *t = client_min(*t, z);
}

/// A collision geoset as the pick reads it: vertices in model space and a
/// `u16` triangle list (a trailing partial triangle is ignored).
#[derive(Clone, Copy, Debug)]
pub struct Geoset<'a> {
    /// `f32x3` model-space positions.
    pub vertices: &'a [Vec3],
    /// `indexCount` `u16`s, three per triangle.
    pub indices: &'a [u16],
}

/// Reusable line-space scratch, owned by the caller.
#[derive(Clone, Debug, Default)]
pub struct Scratch {
    points: Vec<Vec3>,
    codes: Vec<u8>,
}

/// The cylinder outcode of a line-space vertex: `x` and
/// `y` against the band `±radius` (`x < −r` → [`OUT_X_NEG`], `x > r` →
/// [`OUT_X_POS`], inside → `0`; the same for `y`), `z` as in [`outcode`].
/// Every compare is ordered, so a NaN coordinate codes `0` (inside); `−r` is
/// an exact negation.
#[must_use]
pub fn outcode_cylinder(v: Vec3, radius: f32, t: f32) -> u8 {
    let band = |x: f32, neg: u8, pos: u8| {
        if x < -radius {
            neg
        } else if x > radius {
            pos
        } else {
            0
        }
    };
    let mut code = band(v[0], OUT_X_NEG, OUT_X_POS) | band(v[1], OUT_Y_NEG, OUT_Y_POS);
    if v[2] < 0.0 {
        code |= OUT_BEHIND;
    } else if v[2] > t {
        code |= OUT_BEYOND;
    }
    code
}

/// The geoset ray test: every vertex into line space ([`line_space`] ×
/// `world`), the outcode pre-pass, then each triangle not trivially rejected
/// and not back-facing through [`intersect_triangle_ray`]. `true` iff `*t`
/// changed (a NaN counts as a change, as in the client).
///
/// An index past the vertex array is an assertion in the client; here that
/// triangle is skipped.
pub fn intersect_ray(
    geoset: Geoset<'_>,
    world: &Mat3x4,
    o: Vec3,
    d: Vec3,
    t: &mut f32,
    scratch: &mut Scratch,
) -> bool {
    let line = Line { world, o, d };
    intersect_geoset(geoset, line, t, scratch, outcode, intersect_triangle_ray)
}

/// The geoset cylinder test: [`intersect_ray`]'s loop, with the band outcode
/// [`outcode_cylinder`] and the leaf
/// [`crate::intersect::intersect_triangle_cylinder`]. Its `radius != 0`
/// assertion is the caller's dispatch, [`geoset_intersect_cylinder`].
pub fn intersect_cylinder(
    geoset: Geoset<'_>,
    world: &Mat3x4,
    o: Vec3,
    d: Vec3,
    radius: f32,
    t: &mut f32,
    scratch: &mut Scratch,
) -> bool {
    let line = Line { world, o, d };
    intersect_geoset(
        geoset,
        line,
        t,
        scratch,
        |v, t| outcode_cylinder(v, radius, t),
        |a, b, c, t: &mut f32| *t = intersect_triangle_cylinder(a, b, c, radius, *t),
    )
}

/// The geoset cylinder entry `(geoset, o, d, radius, t)`:
/// `radius == 0` (an ordered equal, `−0` included) takes the ray, anything
/// else — a NaN too — the cylinder.
pub fn geoset_intersect_cylinder(
    geoset: Geoset<'_>,
    world: &Mat3x4,
    o: Vec3,
    d: Vec3,
    radius: f32,
    t: &mut f32,
    scratch: &mut Scratch,
) -> bool {
    if radius == 0.0 {
        intersect_ray(geoset, world, o, d, t, scratch)
    } else {
        intersect_cylinder(geoset, world, o, d, radius, t, scratch)
    }
}

/// The ray a geoset is intersected with: its world matrix and the line.
#[derive(Clone, Copy)]
struct Line<'a> {
    world: &'a Mat3x4,
    o: Vec3,
    d: Vec3,
}

/// The loop the client's two geoset ray tests share: line space, the outcode
/// pre-pass, the per-triangle reject and back-face cull, then `leaf`.
fn intersect_geoset(
    geoset: Geoset<'_>,
    line: Line<'_>,
    t: &mut f32,
    scratch: &mut Scratch,
    code: impl Fn(Vec3, f32) -> u8,
    mut leaf: impl FnMut(Vec3, Vec3, Vec3, &mut f32),
) -> bool {
    let m = multiply(&line_space(line.o, line.d), line.world);
    scratch.points.clear();
    scratch
        .points
        .extend(geoset.vertices.iter().map(|&v| transform_point(&m, v)));
    let t_in = *t;
    scratch.codes.clear();
    scratch
        .codes
        .extend(scratch.points.iter().map(|&p| code(p, t_in)));
    let all = scratch.codes.iter().fold(OUT_ALL, |acc, &c| acc & c);
    if all != 0 {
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
        // Back-face cull on XY, in line space: `0 < e` culls; NaN is tested.
        let e = (a[1] - b[1]) * (c[0] - b[0]) - (a[0] - b[0]) * (c[1] - b[1]);
        if 0.0 < e {
            continue;
        }
        leaf(a, b, c, t);
    }
    // Unordered counts as changed, which `!=` is.
    *t != t0
}

/// The model collision cone test: the geosets in order, `*t` **reset to its
/// entry value before each**, and the **first** geoset that hits wins — not the
/// nearest. Returns that geoset's 1-based layer, or `None` (and `*t` as the
/// last geoset left it) on a miss.
pub fn first_geoset_hit(
    geosets: &[Geoset<'_>],
    world: &Mat3x4,
    o: Vec3,
    d: Vec3,
    t: &mut f32,
    scratch: &mut Scratch,
) -> Option<u32> {
    let t0 = *t;
    for (i, geoset) in geosets.iter().enumerate() {
        *t = t0;
        if intersect_ray(*geoset, world, o, d, t, scratch) {
            return u32::try_from(i).ok()?.checked_add(1);
        }
    }
    None
}
