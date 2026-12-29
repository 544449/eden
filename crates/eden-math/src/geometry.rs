//! The client's 2D/3D segment, line and circle primitives.
//!
//! The five routines are the client's: closest point, two segment distances, segment intersection,
//! line-circle intersection. Nothing here derives from GWCA or GWToolbox.
//!
//! Line intersection was the sixth routine here; it moved
//! to `eden_compat::intersect_lines` (one copy of every client-exact
//! routine, and its callers are pathing's).
//!
//! # Why these five and not a general geometry library
//!
//! These are the client's primitives, not what a 2D geometry library "ought" to
//! contain.
//!
//! **One block here is not the client's**:
//! [`Vec3`]'s `dot`/`cross`/`length`/`normalize` and its
//! `Add`/`Sub`/`Mul<f32>`/`Neg` operators are **Eden's own general maths**,
//! plain `f32` with no client evaluation model, marked as such where they are
//! defined. Client-exact code keeps inlining its arithmetic.
//!
//! # Scope: tolerance-permitted, but discrete
//!
//! Bit-exactness is required only for pathfinding and collision. A routine's class
//! follows its callers: four of the five routines below are reached only from
//! presentation code and are therefore *tolerance-permitted*; one is reached from
//! the agent movement tracker as well and is *exact-required*. Both classifications
//! are recorded on each function.
//!
//! That distinction changes less than it sounds like. Every routine here
//! returns a **discrete** result — an intersection happened or it did not,
//! this endpoint was picked rather than that one — so tolerance is meaningless:
//! match the comparison operator, operand order and literal threshold exactly.
//! So the comparisons below are written as the client makes them, never reformulated.
//!
//! # Evaluation model
//!
//! Evaluate in `f64`, round to `f32` at
//! each *named* lvalue, and never contract a `*` and `+` into `mul_add`.
//! An unnamed expression tree between two named `float` values is evaluated in
//! `binary64` and rounded to `binary32` exactly once, at the end. The `f64::from(..)`
//! noise below is that model made explicit; it is not defensive conversion.
//!
//! **Precision:** the client's game thread rounds every operation to `f32`. The
//! routines here keep the `f64` model until each is checked against that (line
//! intersection was, and moved to `eden-compat`).
//!
//! # There is no error type here, deliberately
//!
//! Eden's convention is `Result` with `thiserror` domain errors. No function
//! in this module can fail: the client defines an output for every input,
//! including zero-length segments, coincident vertices, infinities and NaN.
//! "No intersection" is an ordinary result, not an error, so it is
//! `Option`/`bool` as the client returns it. Adding an error enum with no
//! reachable variant would be a speculative abstraction.

// Every `as f32` below is the deliberate single-rounding step described in
// "Evaluation model" above -- the whole point of the module, not an accidental
// truncation. Same rationale, and same treatment, as `eden-compat`'s `eval.rs`.
#![allow(clippy::cast_possible_truncation)]

/// A 2D point or direction, two `f32` in `x, y` order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec2 {
    /// East-west world coordinate.
    pub x: f32,
    /// North-south world coordinate. The simulation is strictly 2D:
    /// there is no `z` here.
    pub y: f32,
}

/// A 3D point or direction, three `f32`.
///
/// Only [`closest_point_to_segment`] uses this; the client lifts a 2D
/// simulation point into 3D for presentation, never the other way round.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3 {
    /// East-west world coordinate.
    pub x: f32,
    /// North-south world coordinate.
    pub y: f32,
    /// Height. Presentation only.
    pub z: f32,
}

// ---------------------------------------------------------------------------
// Eden's own general vector maths.
//
// NOT client-exact routines: nothing below mirrors the client, and none of it
// follows the "Evaluation model" in the module docs. It is plain f32
// arithmetic for callers that need ordinary vector operations (first:
// eden-audio's listener). A routine that must match the client's rounding
// does not use these; it inlines its arithmetic as the client does.
// ---------------------------------------------------------------------------

impl Vec3 {
    /// The zero vector.
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    /// A vector from its components.
    #[must_use]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    /// Dot product. Eden's general maths, not a client routine.
    #[must_use]
    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    /// Cross product, right-handed (`self × other`). Eden's general maths.
    #[must_use]
    pub fn cross(self, other: Self) -> Self {
        Self {
            x: self.y * other.z - self.z * other.y,
            y: self.z * other.x - self.x * other.z,
            z: self.x * other.y - self.y * other.x,
        }
    }

    /// Squared length. Eden's general maths.
    #[must_use]
    pub fn length_sq(self) -> f32 {
        self.dot(self)
    }

    /// Length. Eden's general maths.
    #[must_use]
    pub fn length(self) -> f32 {
        self.length_sq().sqrt()
    }

    /// The unit vector in this direction, or `None` for a zero-length (or
    /// non-finite) vector. Eden's general maths.
    #[must_use]
    pub fn normalize(self) -> Option<Self> {
        let len = self.length();
        if len > 0.0 && len.is_finite() {
            #[allow(clippy::arithmetic_side_effects, reason = "f32 maths, len > 0")]
            Some(self * (1.0 / len))
        } else {
            None
        }
    }
}

impl std::ops::Add for Vec3 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self {
            x: self.x + rhs.x,
            y: self.y + rhs.y,
            z: self.z + rhs.z,
        }
    }
}

impl std::ops::Sub for Vec3 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self {
            x: self.x - rhs.x,
            y: self.y - rhs.y,
            z: self.z - rhs.z,
        }
    }
}

impl std::ops::Mul<f32> for Vec3 {
    type Output = Self;

    fn mul(self, rhs: f32) -> Self {
        Self {
            x: self.x * rhs,
            y: self.y * rhs,
            z: self.z * rhs,
        }
    }
}

impl std::ops::Neg for Vec3 {
    type Output = Self;

    fn neg(self) -> Self {
        Self {
            x: -self.x,
            y: -self.y,
            z: -self.z,
        }
    }
}

/// Centre and radius as three consecutive `f32`, as the client stores them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Circle {
    /// Centre, east-west.
    pub x: f32,
    /// Centre, north-south.
    pub y: f32,
    /// Radius. The client never checks its sign here — only `radius * radius`
    /// is used, so a negative radius behaves exactly like its absolute value.
    pub radius: f32,
}

/// Do the two segments `a0 + t·ad` and `b0 + u·bd`, both for parameters in
/// `[0, 1]`, intersect? — the client's segment intersection.
///
/// **Classification: tolerance-permitted.** The client's only caller is the
/// terrain geometry query, out of the exact-required set.
///
/// # Segments are point + direction, not two endpoints
///
/// `ad` and `bd` are **direction vectors**, not second endpoints. The segment
/// runs from `a0` to `a0 + ad`. Passing an endpoint where a direction belongs
/// is the easiest way to misuse this function and it will not fail loudly.
///
/// # The three behaviours worth preserving
///
/// The client tests `denom == 0.0` **exactly** — there is no parallelism
/// epsilon. Two segments a hair off parallel still intersect, and two exactly
/// collinear overlapping segments report **no** intersection. Both are
/// deliberate: this is the one comparison that decides the answer.
///
/// The bounds are **inclusive** — rejection is on `< 0` or `> denom`, so
/// segments that merely touch at an endpoint count as intersecting.
///
/// The test is **division-free**. Rather than computing `t = na / denom` and
/// checking `0 <= t <= 1`, the client compares `na` against `0` and `denom`
/// directly, flipping the sense of both comparisons when `denom < 0`. That is
/// not merely faster; it is exactly equal to the divided form only when the
/// division is exact, so reformulating it would change answers near the
/// boundary.
///
/// NaN propagates by the ordinary IEEE rules rather than being guarded
/// A NaN denominator is *not* caught by
/// `denom == 0.0`, and `denom > 0.0` is false, so the negative-denominator
/// branch runs. Every comparison with a NaN operand is false and therefore
/// cannot reject — so if both numerators are NaN the result is `true`, while a
/// numerator that survives as a real value still rejects normally. Which of
/// those happens depends on where the NaN entered; both are covered by the
/// tests below.
#[must_use]
pub fn intersect_segments(a0: Vec2, ad: Vec2, b0: Vec2, bd: Vec2) -> bool {
    let denom = (f64::from(ad.x) * f64::from(bd.y) - f64::from(bd.x) * f64::from(ad.y)) as f32;
    if denom == 0.0 {
        return false;
    }

    // `w = a0 - b0`, as two single subtractions in the client, so there is no
    // intermediate tree to round differently.
    let wy = a0.y - b0.y;
    let wx = a0.x - b0.x;

    let na = (f64::from(ad.x) * f64::from(wy) - f64::from(ad.y) * f64::from(wx)) as f32;
    // The client negates `wx` and *adds*, rather than subtracting. Identical
    // to a subtraction for every finite value; kept in that form.
    let neg_wx = -wx;
    let nb = (f64::from(bd.x) * f64::from(wy) + f64::from(bd.y) * f64::from(neg_wx)) as f32;

    if denom > 0.0 {
        !(na < 0.0 || na > denom || nb < 0.0 || nb > denom)
    } else {
        !(na > 0.0 || na < denom || nb > 0.0 || nb < denom)
    }
}

/// Squared distance from `p` to the segment `a`–`b` —
/// The client's squared distance from a point to a segment.
///
/// **Classification: tolerance-permitted.** The client's only caller is the
/// environment (water) update.
///
/// The sibling [`dist_sq_from_segment_with_t`] has the same arithmetic but a
/// different classification, because it has different callers.
///
/// # Degenerate segment: NaN clamps to zero, and `f32::clamp` would not
///
/// When `a == b` the parameter is `0.0 / 0.0 = NaN`, and the client's clamp
/// idiom turns that into `0.0` — so the answer is the squared distance to
/// `a`, which is right. But the idiom is
///
/// ```text
/// t = 0.0; if (0.0 <= raw) t = raw;   // NaN fails the test, keeps 0.0
/// u = 1.0; if (t   <= 1.0) u = t;     // 0.0 passes, keeps 0.0
/// ```
///
/// and Rust's `raw.clamp(0.0, 1.0)` returns **NaN** for a NaN input, which
/// would propagate into a NaN distance and make every downstream comparison
/// false. `f32::max`/`min` pick the non-NaN operand and would give a third
/// answer again. The explicit form below is therefore deliberate and must not
/// be "simplified" into `clamp`.
#[must_use]
pub fn dist_sq_from_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    dist_sq_from_segment_with_t(p, a, b).0
}

/// Squared distance from `p` to the segment `a`–`b`, together with the
/// clamped parameter of the closest point — the client's segment distance
/// with a parameter out. Returns `(dist_sq, t)`, `t` in `[0, 1]`.
///
/// **Classification: exact-required.** Both callers are
/// in agent movement tracking, which sits inside the exact-required set: the
/// range-to-segment check (whose `<` / `<=` asymmetry and `0.99f` snap
/// threshold) and the history lookup.
///
/// The division is a **real divide**, not the client's reciprocal: not every division in the exact-required set goes through
/// the table primitives, so check each site rather than assuming.
///
/// See [`dist_sq_from_segment`] for the NaN-clamp behaviour, which is the one
/// thing about this routine that a careful reimplementation gets wrong.
#[must_use]
pub fn dist_sq_from_segment_with_t(p: Vec2, a: Vec2, b: Vec2) -> (f32, f32) {
    let dx = p.x - a.x;
    let sx = b.x - a.x;
    let dy = p.y - a.y;
    let sy = b.y - a.y;

    let raw = ((f64::from(dx) * f64::from(sx) + f64::from(dy) * f64::from(sy))
        / (f64::from(sx) * f64::from(sx) + f64::from(sy) * f64::from(sy))) as f32;

    // Explicit clamp -- see the doc comment. NaN takes the `else` of the
    // first test and the `then` of the second, landing on 0.0.
    let lo = if 0.0 <= raw { raw } else { 0.0 };
    let t = if lo <= 1.0 { lo } else { 1.0 };

    let rx = (f64::from(dx) - f64::from(sx) * f64::from(t)) as f32;
    let ry = (f64::from(dy) - f64::from(sy) * f64::from(t)) as f32;

    let dist_sq = (f64::from(rx) * f64::from(rx) + f64::from(ry) * f64::from(ry)) as f32;
    (dist_sq, t)
}

/// The point on the 3D segment `a`–`b` closest to `p` —
/// The client's closest point on a 3D segment.
///
/// **Classification: tolerance-permitted.** The client's only caller is the
/// UI's sphere trace.
///
/// # Snaps to the endpoint rather than interpolating to it
///
/// Unlike [`dist_sq_from_segment_with_t`], which clamps a parameter and then
/// interpolates, this routine returns `a` or `b` **verbatim** when the
/// projection falls outside the segment — it never evaluates
/// `a + s·0` or `a + s·1`. Those differ in the last bit, and the client makes the same choice in its
/// trapezoid distance. Preserve it.
///
/// A coincident `a == b` gives `num == 0.0`, which takes the `num <= 0.0`
/// branch and returns `a` — a real guard, in contrast to
/// [`dist_sq_from_segment_with_t`]'s NaN route to the same place. A NaN
/// input fails both tests and returns `b`.
///
/// # Accumulation order
///
/// Both dot products accumulate **z, then x, then y** — not the x, y, z a
/// reimplementation would write. Floating-point addition is not associative,
/// so the client's order is kept.
#[must_use]
pub fn closest_point_to_segment(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let sz = b.z - a.z;
    let sx = b.x - a.x;
    let sy = b.y - a.y;

    let num = ((f64::from(p.z) - f64::from(a.z)) * f64::from(sz)
        + (f64::from(p.x) - f64::from(a.x)) * f64::from(sx)
        + f64::from(sy) * (f64::from(p.y) - f64::from(a.y))) as f32;
    if num <= 0.0 {
        return a;
    }

    let den = (f64::from(sz) * f64::from(sz)
        + f64::from(sx) * f64::from(sx)
        + f64::from(sy) * f64::from(sy)) as f32;
    if num < den {
        let t = (f64::from(num) / f64::from(den)) as f32;
        return Vec3 {
            x: (f64::from(a.x) + f64::from(sx) * f64::from(t)) as f32,
            y: (f64::from(a.y) + f64::from(sy) * f64::from(t)) as f32,
            z: (f64::from(a.z) + f64::from(sz) * f64::from(t)) as f32,
        };
    }
    b
}

/// Where does the infinite line `p + t·d` cross `circle`? Returns
/// `Some((t_near, t_far))` with `t_near <= t_far`, or `None` if the line
/// misses or `d` is exactly zero — the client's line-circle intersection.
///
/// **⚠ NOT the client's arithmetic; no production caller.** The client's copy
/// is `eden_compat::pick::agent::intersect_line_circle`: every operation rounds
/// to `f32` (the `double` below buys nothing), and a NaN discriminant is a
/// **hit** with NaN roots, not `None`. The `f64` and NaN statements below
/// describe this function only; where they name the client, the client copy
/// above is what holds.
///
/// **Classification: tolerance-permitted.** The client's only caller is the
/// view agent's cylinder intersection — the *view* agent, which is out of
/// scope.
///
/// # The one place the client uses a real `sqrt`
///
/// This routine widens to **`double`** explicitly and calls a genuine
/// `sqrt` — not the client's square root, the ~0.2%-error integer table that
/// the pathfinding code uses. In the client the discriminant, both divisions
/// and the root are all `double` and only the two results narrow back to `f32`.
/// `f64::sqrt` is correctly rounded on every target Eden builds for, so this
/// needs no table and no libm port.
///
/// Both roots are computed and returned even when the line only grazes the
/// circle; a tangent gives `t_near == t_far`.
///
/// A NaN discriminant returns `None`, because the client's guard is
/// `0.0 <= disc` rather than `disc >= 0.0`-with-NaN-handling.
///
/// # Not ported: segment-circle intersection
///
/// The client's sibling is this function plus a range test on the two
/// roots. Eden has nothing that calls it.
#[must_use]
pub fn intersect_line_circle(circle: Circle, p: Vec2, d: Vec2) -> Option<(f32, f32)> {
    let dd = (f64::from(d.x) * f64::from(d.x) + f64::from(d.y) * f64::from(d.y)) as f32;
    if dd == 0.0 {
        return None;
    }

    let fx = p.x - circle.x;
    let fy = p.y - circle.y;

    // `(double)((fx*d.x + d.y*fy) * -2.0)` -- the f32 expression is formed and
    // rounded first, then widened, exactly as the client does.
    let dot = (f64::from(fx) * f64::from(d.x) + f64::from(d.y) * f64::from(fy)) as f32;
    let b = f64::from(dot * -2.0);

    let a2 = f64::from(dd);
    let c = f64::from(
        (f64::from(fx) * f64::from(fx) + f64::from(fy) * f64::from(fy)
            - f64::from(circle.radius) * f64::from(circle.radius)) as f32,
    );

    let disc = b * b + a2 * -4.0 * c;
    // The client's guard is `0.0 <= disc`, which a NaN fails -- so a NaN
    // discriminant is a miss, not a pair of NaN roots.
    if disc.is_nan() || disc < 0.0 {
        return None;
    }

    let two_a = a2 + a2;
    let mid = b / two_a;
    let half = disc.sqrt() / two_a;
    Some(((mid - half) as f32, (mid + half) as f32))
}

#[cfg(test)]
mod tests;
