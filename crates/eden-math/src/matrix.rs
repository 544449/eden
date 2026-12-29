//! `Mat4` and the view construction, in one fixed matrix algebra.
//!
//! This is the *ordinary* case for this crate, not [`crate::geometry`]'s
//! documented exception, and the separation is required: nothing
//! here mirrors the client, so nothing here carries the comparison
//! semantics or the `f64`-at-every-lvalue evaluation model that
//! [`crate::geometry`] reproduces on purpose. A reader who found a `Mat4`
//! sitting inside that module would reasonably infer that it did.
//!
//! # The algebra convention, and it is tested
//!
//! **Column-vector, `v' = M · v`, column-major storage.** Translation lives in
//! the **last column**, so [`Mat4::to_col_major_array`] puts it at indices
//! `12, 13, 14` — a row-major matrix would put it at `3, 7, 11`. The reason is
//! narrow: a SPIR-V/GLSL `mat4` is column-major used as `M · v`, so any other
//! choice buys a transpose at the one site that must never be silently wrong,
//! the push-constant or uniform write.
//!
//! This is arbitrary-but-fixed, not a graphics convention leaking in. Row- vs
//! column-vector and storage order are not *coordinate* conventions: they say
//! nothing about which way is up, and reversing them costs a transpose rather
//! than a re-derivation. Leaving them unstated is what costs, because a
//! transposed matrix renders as a smeared or inverted model rather than as an
//! error. `column_major_storage_puts_translation_at_12_13_14` and
//! `mul_composes_as_the_column_vector_convention_requires` are the tests.
//!
//! # Coordinate conventions — this module has none
//!
//! No axis is named, no handedness is chosen, no up vector is baked in.
//! [`look_at`] takes `up` as a **parameter**; the game's own `(0, 0, -1)` is
//! a fact the composition root holds, not a fact this crate holds. The
//! game-world to render-space basis change and the Vulkan projection both live
//! in `eden-render`, which is the only crate permitted to know that a
//! conversion exists at all.
//!
//! # What [`look_at`] produces, stated as a map rather than as a label
//!
//! No handedness is named here, and the reason is sound: a
//! handedness label describes the space you view the world *from*, which this
//! crate does not know. What it can state — and must, because `eden-render`
//! has to pair a projection with this matrix — is the map itself. Writing
//! `forward` for `normalize(target - eye)`:
//!
//! | Input direction | Maps to |
//! |---|---|
//! | `forward` | view `+Z` |
//! | the component of `up` perpendicular to `forward` | view `+Y` |
//! | `normalize(cross(up, forward))` | view `+X` |
//!
//! and the point `eye` maps to the view-space origin.
//!
//! **The view direction is `+Z`, not `-Z`.** That is the one fact a projection
//! must agree with. A projection written for a `-Z` view direction and applied
//! to this matrix puts the entire scene behind the camera, and the symptom is
//! an empty frame rather than a wrong one — which reads as "nothing decoded"
//! and sends the reader into the parser.
//!
//! # Determinism — this is on the tolerance-permitted side
//!
//! Bit-exact client compatibility is required only for pathfinding and
//! collision; camera and rendering transforms are explicitly
//! tolerance-permitted. So there is no compatibility claim here at all.
//!
//! What *is* guaranteed, because the tests depend on it: every operation below
//! is `+`, `-`, `*`, `/` or `sqrt` on `f32`. All five are IEEE-754
//! correctly-rounded, Rust performs no floating-point contraction (no implicit
//! `mul_add`), and no transcendental is used — so results are reproducible run
//! to run and across Eden's target architectures. What is *not* guaranteed is
//! agreement with the client's arithmetic, with any other matrix library, or
//! across any reassociation of the expressions below.
//!
//! # What is deliberately absent
//!
//! No `Quat`, no `Transform`, no `Vec4`, no `transpose`, `inverse`,
//! `determinant`, `from_translation`, `from_rotation` or `perspective`, and no
//! operator overloads beyond the one `Mul` that `projection * view` needs:
//! no speculative abstraction. The client's own matrix is a different type entirely —
//! a row-major 3x4 — and belongs to `eden-compat` if a bone palette ever needs
//! it, not here.

use std::ops::Mul;

use crate::geometry::Vec3;

/// A 4x4 matrix of `f32`, stored as four columns.
///
/// See the module docs for the convention: column-vector, `v' = M · v`,
/// column-major storage.
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct Mat4 {
    /// The four columns, left to right: `cols[c][r]` is the element in row
    /// `r`, column `c`. `cols[3]` is therefore the translation column, and the
    /// whole array is already in the byte layout a GLSL `mat4` expects.
    pub cols: [[f32; 4]; 4],
}

impl Mat4 {
    /// The identity matrix.
    ///
    /// A character drawn at rest has exactly this as its model transform.
    pub const IDENTITY: Self = Self {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    /// `M · v`, the convention this crate fixed — a **column** vector on the
    /// right.
    ///
    /// The `w` component is neither divided out nor asserted about: for a view
    /// matrix it is whatever came in, and for a projection it is the
    /// perspective divisor the caller wants to read. Pass `w = 1.0` for a
    /// point and `w = 0.0` for a direction.
    pub fn mul_vec4(self, v: [f32; 4]) -> [f32; 4] {
        // The destructuring pattern is the storage decision written out: each
        // element of `cols` is one COLUMN, so its four entries are rows 0..3.
        let [
            [m00, m10, m20, m30],
            [m01, m11, m21, m31],
            [m02, m12, m22, m32],
            [m03, m13, m23, m33],
        ] = self.cols;
        let [vx, vy, vz, vw] = v;
        [
            m00 * vx + m01 * vy + m02 * vz + m03 * vw,
            m10 * vx + m11 * vy + m12 * vz + m13 * vw,
            m20 * vx + m21 * vy + m22 * vz + m23 * vw,
            m30 * vx + m31 * vy + m32 * vz + m33 * vw,
        ]
    }

    /// The sixteen elements in column-major order, which is the layout a
    /// SPIR-V/GLSL `mat4` expects — so a push-constant or uniform write is a
    /// memcpy and needs no transpose.
    ///
    /// Element `4 * c + r` is row `r`, column `c`. The translation is at
    /// `12, 13, 14`.
    pub fn to_col_major_array(self) -> [f32; 16] {
        let mut out = [0.0; 16];
        for (dst, src) in out.iter_mut().zip(self.cols.as_flattened()) {
            *dst = *src;
        }
        out
    }
}

impl Mul for Mat4 {
    type Output = Self;

    /// `self · rhs`, so `projection * view` transforms by the view first.
    ///
    /// Column `c` of the product is `self` applied to column `c` of `rhs`.
    /// Writing it that way rather than as sixteen sums is not brevity: it makes
    /// `(a * b).mul_vec4(v) == a.mul_vec4(b.mul_vec4(v))` hold by construction,
    /// so the storage order cannot disagree between the two operations. The
    /// test asserts it anyway, because a later rewrite can break what this
    /// spelling gets for free.
    fn mul(self, rhs: Self) -> Self {
        let [c0, c1, c2, c3] = rhs.cols;
        Self {
            cols: [
                self.mul_vec4(c0),
                self.mul_vec4(c1),
                self.mul_vec4(c2),
                self.mul_vec4(c3),
            ],
        }
    }
}

/// Why a [`look_at`] call had no answer.
///
/// Both variants mean the arguments do not describe a camera, not that the
/// arithmetic went wrong. Returning them is what keeps a `NaN` matrix out of a
/// vertex shader, where the symptom would be an empty frame with no
/// diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LookAtError {
    /// `eye` and `target` coincide, or one of them is not finite, so there is
    /// no view direction. Also reached when the two are so close that the
    /// squared distance between them underflows to zero.
    #[error("eye and target give no view direction (coincident, or not finite)")]
    NoViewDirection,
    /// `up` is parallel to the view direction, or is the zero vector, or is not
    /// finite — in every case `cross(up, forward)` is zero and the view's `+X`
    /// axis is undefined.
    #[error("`up` is parallel to the view direction, or is zero or not finite")]
    UpParallelToView,
}

/// The view matrix for a camera at `eye` looking at `target`, with `up`
/// choosing the roll.
///
/// The map it produces is tabulated in the module docs, and the sentence that
/// matters is repeated here: **`target - eye` maps to view `+Z`**.
///
/// # `up` need not be perpendicular to the view direction
///
/// Only its perpendicular component is used, which is what lets a caller pass
/// one fixed world up vector for every camera. The game's is `(0, 0, -1)`
/// — but that is the caller's fact, not this function's.
///
/// # `up` need not be unit length either, and that is a deliberate departure
///
/// The client's view construction requires a unit-length `up` and refuses
/// otherwise. Eden reproduces the *structure* of that function and **not** the
/// check, because it would reject correct input: `right` is normalised here and
/// the view's up axis is then built orthogonal to it, so scaling `up` by any
/// positive factor produces the identical matrix. A length check would fail on
/// a caller doing nothing wrong.
///
/// # Errors
///
/// [`LookAtError::NoViewDirection`] when `eye` and `target` give no direction;
/// [`LookAtError::UpParallelToView`] when `up` cannot supply an `+X` axis.
/// There is no near-parallel *epsilon*: a camera looking almost along its own
/// `up` vector is ill-conditioned but legitimate — a near-top-down view is the
/// ordinary case — and any threshold chosen here would reject it.
pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Result<Mat4, LookAtError> {
    let forward = normalize(sub(target, eye)).ok_or(LookAtError::NoViewDirection)?;
    let right = normalize(cross(up, forward)).ok_or(LookAtError::UpParallelToView)?;
    // `forward` and `right` are unit and orthogonal, so this cross is already
    // unit to within the rounding of the two normalisations above.
    let up_view = cross(forward, right);

    // Rows are (right, up_view, forward) with the eye offset in the fourth
    // column — the structure of the client's view construction, written in this
    // crate's column-major storage rather than in the client's row-vector one.
    Ok(Mat4 {
        cols: [
            [right.x, up_view.x, forward.x, 0.0],
            [right.y, up_view.y, forward.y, 0.0],
            [right.z, up_view.z, forward.z, 0.0],
            [
                -dot(eye, right),
                -dot(eye, up_view),
                -dot(eye, forward),
                1.0,
            ],
        ],
    })
}

// The four vector helpers below are private: `look_at`'s own arithmetic, kept
// as it is (its `normalize` divides by the length, where `Vec3::normalize` in
// `geometry` multiplies by its inverse, so the two can differ in the last bit).
// The crate's public vector helpers are `geometry`'s `Vec3` methods and `v3`'s
// array functions; add to those, not here.

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    Vec3 {
        x: a.x - b.x,
        y: a.y - b.y,
        z: a.z - b.z,
    }
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3 {
        x: a.y * b.z - a.z * b.y,
        y: a.z * b.x - a.x * b.z,
        z: a.x * b.y - a.y * b.x,
    }
}

/// `None` exactly when the result would not be a finite unit vector: a zero or
/// non-finite input, or one small enough that its squared length underflows.
fn normalize(v: Vec3) -> Option<Vec3> {
    let len_sq = dot(v, v);
    if len_sq.is_finite() && len_sq > 0.0 {
        let len = len_sq.sqrt();
        Some(Vec3 {
            x: v.x / len,
            y: v.y / len,
            z: v.z / len,
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
