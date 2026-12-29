//! `f64` vector and matrix helpers for the light-box fit.

// ---- f64 vector and matrix helpers, private (eden-math exports none) ----

pub(super) type V3 = [f64; 3];
pub(super) type M4 = [[f64; 4]; 4];

pub(super) fn widen(v: [f32; 3]) -> V3 {
    [f64::from(v[0]), f64::from(v[1]), f64::from(v[2])]
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "f64 -> f32 at the GPU boundary; every value is a world coordinate \
              or a matrix entry, far inside f32's range"
)]
pub(super) fn narrow(v: f64) -> f32 {
    v as f32
}

pub(super) fn narrow3(v: V3) -> [f32; 3] {
    [narrow(v[0]), narrow(v[1]), narrow(v[2])]
}

pub(super) fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(super) fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(super) fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub(super) fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}

pub(super) fn normalize(a: V3) -> Option<V3> {
    let len = length(a);
    (len.is_finite() && len > 1e-12).then(|| scale(a, 1.0 / len))
}

pub(super) fn widen_matrix(m: [[f32; 4]; 4]) -> M4 {
    let mut out = [[0.0; 4]; 4];
    for (dst, src) in out.iter_mut().zip(m) {
        for (d, s) in dst.iter_mut().zip(src) {
            *d = f64::from(s);
        }
    }
    out
}

/// Column-major `m * v`.
pub(super) fn mul_point(m: &M4, v: [f64; 4]) -> [f64; 4] {
    let mut out = [0.0; 4];
    for (column, factor) in m.iter().zip(v) {
        for (slot, entry) in out.iter_mut().zip(column) {
            *slot += entry * factor;
        }
    }
    out
}

/// Column-major `a * b`.
pub(super) fn mul_matrix(a: &M4, b: &M4) -> M4 {
    let mut out = [[0.0; 4]; 4];
    for (dst, column) in out.iter_mut().zip(b) {
        *dst = mul_point(a, *column);
    }
    out
}

/// Gauss-Jordan inverse with partial pivoting; `None` when singular.
pub(super) fn invert(m: M4) -> Option<M4> {
    // Row-major working copy: a[r][c] = m[c][r], augmented with the identity.
    let mut a = [[0.0_f64; 8]; 4];
    for (r, row) in a.iter_mut().enumerate() {
        for (c, slot) in row.iter_mut().take(4).enumerate() {
            *slot = m.get(c).and_then(|col| col.get(r)).copied().unwrap_or(0.0);
        }
        if let Some(slot) = row.get_mut(r.saturating_add(4)) {
            *slot = 1.0;
        }
    }
    for pivot in 0..4 {
        let best = (pivot..4).max_by(|&x, &y| {
            let vx = a
                .get(x)
                .and_then(|row| row.get(pivot))
                .map_or(0.0, |v| v.abs());
            let vy = a
                .get(y)
                .and_then(|row| row.get(pivot))
                .map_or(0.0, |v| v.abs());
            vx.total_cmp(&vy)
        })?;
        a.swap(pivot, best);
        let p = a.get(pivot)?.get(pivot).copied()?;
        if p.is_nan() || p.abs() <= 1e-300 {
            return None;
        }
        let pivot_row = a.get(pivot).copied()?;
        let pivot_row = pivot_row.map(|v| v / p);
        if let Some(row) = a.get_mut(pivot) {
            *row = pivot_row;
        }
        for (r, row) in a.iter_mut().enumerate() {
            if r == pivot {
                continue;
            }
            let factor = row.get(pivot).copied().unwrap_or(0.0);
            for (slot, value) in row.iter_mut().zip(pivot_row) {
                *slot -= factor * value;
            }
        }
    }
    let mut out = [[0.0_f64; 4]; 4];
    for (c, column) in out.iter_mut().enumerate() {
        for (r, slot) in column.iter_mut().enumerate() {
            *slot = a
                .get(r)
                .and_then(|row| row.get(c.saturating_add(4)))
                .copied()?;
        }
    }
    Some(out)
}

/// The rotation of column-major `model` (each axis's scale divided out) as
/// a unit quaternion `[x, y, z, w]`: what turns a caster's normal into the
/// The prepass's world normal (`prepass_nrm.vert`). Identity for a
/// degenerate axis.
#[allow(
    clippy::many_single_char_names,
    clippy::indexing_slicing,
    reason = "the matrix-to-quaternion formula's names; r, c < 3"
)]
pub(super) fn rotation_quaternion(model: [[f32; 4]; 4]) -> [f32; 4] {
    let axis = |c: usize| {
        model
            .get(c)
            .and_then(|col| normalize([f64::from(col[0]), f64::from(col[1]), f64::from(col[2])]))
    };
    let (Some(x), Some(y), Some(z)) = (axis(0), axis(1), axis(2)) else {
        return [0.0, 0.0, 0.0, 1.0];
    };
    // Row r, column c of the rotation: column c's component r.
    let m = |r: usize, c: usize| [x, y, z][c][r];
    let trace = m(0, 0) + m(1, 1) + m(2, 2);
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [
            (m(2, 1) - m(1, 2)) / s,
            (m(0, 2) - m(2, 0)) / s,
            (m(1, 0) - m(0, 1)) / s,
            0.25 * s,
        ]
    } else if m(0, 0) > m(1, 1) && m(0, 0) > m(2, 2) {
        let s = (1.0 + m(0, 0) - m(1, 1) - m(2, 2)).sqrt() * 2.0;
        [
            0.25 * s,
            (m(0, 1) + m(1, 0)) / s,
            (m(0, 2) + m(2, 0)) / s,
            (m(2, 1) - m(1, 2)) / s,
        ]
    } else if m(1, 1) > m(2, 2) {
        let s = (1.0 + m(1, 1) - m(0, 0) - m(2, 2)).sqrt() * 2.0;
        [
            (m(0, 1) + m(1, 0)) / s,
            0.25 * s,
            (m(1, 2) + m(2, 1)) / s,
            (m(0, 2) - m(2, 0)) / s,
        ]
    } else {
        let s = (1.0 + m(2, 2) - m(0, 0) - m(1, 1)).sqrt() * 2.0;
        [
            (m(0, 2) + m(2, 0)) / s,
            (m(1, 2) + m(2, 1)) / s,
            0.25 * s,
            (m(1, 0) - m(0, 1)) / s,
        ]
    };
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if len.is_finite() && len > 1e-12 {
        q.map(|c| narrow(c / len))
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}
