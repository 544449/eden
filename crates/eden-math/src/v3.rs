//! Plain `[f32; 3]` vector helpers, for code that keeps its vectors as
//! arrays rather than [`crate::Vec3`].
//!
//! The ordinary case of this crate: nothing here mirrors the
//! client. Each function is one fixed expression, written left to right
//! with no fused multiply-add, so every caller gets the same bits every
//! run. Code that must match the client's own float order (pathing,
//! collision, movement, terrain height, sight) uses these only where its
//! expression is this one.

/// `a - b`, component by component.
#[must_use]
pub fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `a + b`, component by component.
#[must_use]
pub fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `v * s`.
#[must_use]
pub fn scale(v: [f32; 3], s: f32) -> [f32; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

/// `a · b`: `a0 b0 + a1 b1 + a2 b2`, summed left to right.
#[must_use]
pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `a × b`.
#[must_use]
pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `|v|`: the square root of [`dot`]`(v, v)`.
#[must_use]
pub fn length(v: [f32; 3]) -> f32 {
    dot(v, v).sqrt()
}

/// `v` scaled by `1 / |v|`; `v` itself when its length is not above 0
/// (the zero vector stays zero).
#[must_use]
pub fn normalize(v: [f32; 3]) -> [f32; 3] {
    let len = length(v);
    if len > 0.0 { scale(v, 1.0 / len) } else { v }
}

#[cfg(test)]
mod tests;
