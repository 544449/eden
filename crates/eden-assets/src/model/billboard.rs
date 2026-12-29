//! Camera-facing skeleton transforms ("billboards"): the two per-view bases and
//! the substitution the pose evaluator makes with them.
//!
//! A skeleton transform whose flags word sets bit 31 or bit 30 has its
//! accumulated **rotation discarded** and replaced by a basis built from the
//! camera, every frame, with no distance or LOD gate. The evaluator does, for such a node, after the
//! translate-and-rotate and before scale and `T(-pivot)`:
//!
//! ```text
//! remove(WORLD, 2)          // 3x3 := diag(|row0|, |row1|, |row2|); translation kept
//! basis(WORLD, B)           // post-multiply: M := M * [B | 0]
//! ```
//!
//! so the node's world matrix is `[diag(s) * B | t]` and everything below it
//! (its scale key, `T(-pivot)`, its descendants) composes on top of that.
//! [`substitute`] is those two steps; [`ViewBases`] is the client's model-view change.
//!
//! # What the client does
//!
//! - The model-view change `(eye, direction)`. With `d` the
//!   camera direction as passed: `a = -d`; **returns without writing either
//!   basis when `a.x == 0 && a.y == 0`** (exact compares); otherwise
//!   `h = normalise2(-d.y, d.x)` (the client's high-quality scale) and `n =
//!   normalise3(-d)`, from which both bases are built.
//! - The high-quality vector scale (3-D and 2-D):
//!   `v / sqrtf((x*x + y*y) + z*z)` (resp. `y*y + x*x`), the sum and the root
//!   each rounded to `f32`; skipped when every component's bits are zero (a
//!   `-0.0` is scaled). A real square root and divide, not the table math.
//!   Plain `f32` arithmetic in that order is the same bits.
//! - The matrix remove with mask `2`: the 3x3
//!   becomes `diag(table_sqrt(x*x + y*y + z*z))` per row, translation untouched
//!   (mask bit `1` is not set), flags bit 0 cleared. That square root **is** the
//!   table routine, [`eden_compat::table_math::table_sqrt`].
//! - The flag test: with `flags > 0x3FFF_FFFF`, bit 31 selects cylindrical,
//!   else spherical (bit 31 wins).
//!
//! # Conventions
//!
//! [`Mat3x4`] rows, translation in each row's `.w`, column-vector algebra
//! (`eden_compat`'s root type). The bases are in **game world space** (up is
//! `-Z`), because the client pushes the instance's placement onto the same
//! stack before the skeleton: a billboard can only be substituted into a
//! matrix that already includes the instance's world transform.
//!
//! **All billboards in a frame share one basis** — it is not a per-object
//! look-at, so cards at the screen edge stay parallel to the screen plane.
//!
//! The client compares `|(d.x, d.y)|` against exactly zero for the degenerate case (not a
//! small epsilon such as `1e-6`), and this follows the client.

use eden_compat::Mat3x4;
use eden_compat::table_math::table_sqrt;

/// Flags bit 31: yaw-only about world Z (cylindrical). Wins over bit 30.
pub const FLAG_CYLINDRICAL: u32 = 0x8000_0000;

/// Flags bit 30: fully camera-facing (spherical).
pub const FLAG_SPHERICAL: u32 = 0x4000_0000;

/// Which basis a billboard transform takes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BillboardMode {
    /// Bit 30: columns `[h, n, h x n]`.
    Spherical,
    /// Bit 31: a yaw about world Z; model Z is kept.
    Cylindrical,
}

impl BillboardMode {
    /// The mode a transform's `+0x0C` flags word selects, or `None`.
    ///
    /// Bit 31 is tested as the sign, so it wins whatever bit 30 says.
    #[must_use]
    pub const fn from_flags(flags: u32) -> Option<Self> {
        if flags & FLAG_CYLINDRICAL != 0 {
            Some(Self::Cylindrical)
        } else if flags & FLAG_SPHERICAL != 0 {
            Some(Self::Spherical)
        } else {
            None
        }
    }
}

/// The two 3x3 bases the model-view change builds, as rows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ViewBases {
    /// Rows `(h.x, n.x, h.y*n.z)`, `(h.y, n.y, -h.x*n.z)`, `(0, n.z, h.x*n.y -
    /// h.y*n.x)`.
    pub spherical: [[f32; 3]; 3],
    /// Rows `(h.x, -h.y, 0)`, `(h.y, h.x, 0)`, `(0, 0, 1)`.
    pub cylindrical: [[f32; 3]; 3],
}

impl ViewBases {
    /// The model-view change for a camera looking along `direction`
    /// (`target - eye`; it need not be unit).
    ///
    /// `None` exactly where the client returns early — `-d.x == 0 && -d.y
    /// == 0`, a camera looking straight up or down — and the caller must then
    /// **keep the previous view's bases**, as the client does.
    #[must_use]
    pub fn from_direction(direction: [f32; 3]) -> Option<Self> {
        let a = [-direction[0], -direction[1], -direction[2]];
        if a[0] == 0.0 && a[1] == 0.0 {
            return None;
        }
        let h = scale_vector_hq2([a[1], -a[0]]);
        let n = scale_vector_hq3(a);
        Some(Self {
            spherical: [
                [h[0], n[0], h[1] * n[2]],
                [h[1], n[1], n[2] * -h[0]],
                [0.0, n[2], h[0] * n[1] - h[1] * n[0]],
            ],
            cylindrical: [[h[0], -h[1], 0.0], [h[1], h[0], 0.0], [0.0, 0.0, 1.0]],
        })
    }

    /// The basis `mode` selects.
    #[must_use]
    pub const fn basis(&self, mode: BillboardMode) -> [[f32; 3]; 3] {
        match mode {
            BillboardMode::Spherical => self.spherical,
            BillboardMode::Cylindrical => self.cylindrical,
        }
    }
}

/// The matrix remove with mask `2`, then the post-multiply by `basis`, on the
/// accumulated world matrix `m`.
///
/// Row `i` of the result is `|row_i(m)| * basis_row_i`, with `m`'s
/// translation kept: the node's own rotation — and every parent and instance
/// rotation above it — is gone, while the row magnitudes (the instance
/// scale) survive. The magnitudes use the client's table square root.
#[must_use]
pub fn substitute(m: Mat3x4, mode: BillboardMode, bases: &ViewBases) -> Mat3x4 {
    let turn = bases.basis(mode);
    let mut out = m;
    for (row, b) in out.iter_mut().zip(turn) {
        let s = table_sqrt(row[0] * row[0] + row[1] * row[1] + row[2] * row[2]);
        // diag(s) * [B | 0]: the multiply's other two terms are `0 * b`, so
        // writing `s * b` is the same number (up to the sign of a zero).
        *row = [s * b[0], s * b[1], s * b[2], row[3]];
    }
    out
}

/// The client's high-quality 2-D vector scale: divide by the length, skip a
/// vector whose bits are all zero.
fn scale_vector_hq2(v: [f32; 2]) -> [f32; 2] {
    if v.iter().all(|c| c.to_bits() == 0) {
        return v;
    }
    let len = (v[1] * v[1] + v[0] * v[0]).sqrt();
    [v[0] / len, v[1] / len]
}

/// The client's high-quality 3-D vector scale: the sum is `(x*x + y*y) + z*z`,
/// in that order; a vector whose bits are all zero is skipped. The same routine
/// normalises the pregame breath's direction (`eden-client` `scene::effects`).
#[must_use]
pub fn scale_vector_hq3(v: [f32; 3]) -> [f32; 3] {
    if v.iter().all(|c| c.to_bits() == 0) {
        return v;
    }
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / len, v[1] / len, v[2] / len]
}

#[cfg(test)]
// Fixture arithmetic; exact compares are on values built to be exact.
#[allow(clippy::float_cmp, clippy::indexing_slicing)]
mod tests {
    use super::{BillboardMode, ViewBases, substitute};
    use eden_compat::Mat3x4;
    use eden_math::v3::dot;

    const EPS: f32 = 1e-5;

    fn column(b: [[f32; 3]; 3], c: usize) -> [f32; 3] {
        [b[0][c], b[1][c], b[2][c]]
    }

    fn unit(v: [f32; 3]) -> [f32; 3] {
        let l = dot(v, v).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < EPS)
    }

    fn det(b: [[f32; 3]; 3]) -> f32 {
        b[0][0] * (b[1][1] * b[2][2] - b[1][2] * b[2][1])
            - b[0][1] * (b[1][0] * b[2][2] - b[1][2] * b[2][0])
            + b[0][2] * (b[1][0] * b[2][1] - b[1][1] * b[2][0])
    }

    /// A few camera directions, including pitched-down views in the game's `-Z`-up
    /// world and non-unit lengths.
    const DIRS: [[f32; 3]; 5] = [
        [1.0, 0.0, 0.0],
        [0.0, -3.0, 0.5],
        [2.0, 2.0, 1.5],
        [-0.3, 0.7, -0.4],
        [5.0, -1.0, 2.0],
    ];

    #[test]
    fn bit_31_wins_over_bit_30() {
        assert_eq!(BillboardMode::from_flags(0), None);
        assert_eq!(BillboardMode::from_flags(0x3FFF_FFFF), None);
        assert_eq!(
            BillboardMode::from_flags(0x4000_0000),
            Some(BillboardMode::Spherical)
        );
        assert_eq!(
            BillboardMode::from_flags(0x8000_0000),
            Some(BillboardMode::Cylindrical)
        );
        assert_eq!(
            BillboardMode::from_flags(0xC000_0012),
            Some(BillboardMode::Cylindrical)
        );
    }

    #[test]
    fn spherical_model_y_points_back_at_the_camera() {
        for d in DIRS {
            let b = ViewBases::from_direction(d).unwrap().spherical;
            let toward_camera = unit([-d[0], -d[1], -d[2]]);
            assert!(close(column(b, 1), toward_camera), "{d:?}: {b:?}");
            // Model X stays horizontal: no roll.
            assert_eq!(column(b, 0)[2], 0.0);
            // Orthonormal and right-handed: a rotation, not a mirror.
            for i in 0..3 {
                for j in 0..3 {
                    let want = if i == j { 1.0 } else { 0.0 };
                    assert!((dot(column(b, i), column(b, j)) - want).abs() < EPS);
                }
            }
            assert!((det(b) - 1.0).abs() < EPS, "{d:?}");
        }
    }

    #[test]
    fn cylindrical_turns_about_world_z_only() {
        for d in DIRS {
            let b = ViewBases::from_direction(d).unwrap().cylindrical;
            // Model Z is world Z, whatever the pitch.
            assert_eq!(column(b, 2), [0.0, 0.0, 1.0]);
            // Model Y is the horizontal direction toward the camera.
            let toward = unit([-d[0], -d[1], 0.0]);
            assert!(close(column(b, 1), toward), "{d:?}: {b:?}");
            assert!((det(b) - 1.0).abs() < EPS);
        }
    }

    #[test]
    fn both_bases_share_the_horizontal_axis() {
        let v = ViewBases::from_direction([2.0, -1.0, 0.7]).unwrap();
        assert_eq!(column(v.spherical, 0), column(v.cylindrical, 0));
    }

    #[test]
    fn a_vertical_camera_leaves_the_bases_to_the_caller() {
        assert_eq!(ViewBases::from_direction([0.0, 0.0, 1.0]), None);
        assert_eq!(ViewBases::from_direction([0.0, -0.0, -7.0]), None);
        // Any horizontal component at all is a real view; the client has no
        // epsilon here.
        assert!(ViewBases::from_direction([1e-20, 0.0, -1.0]).is_some());
    }

    #[test]
    fn substitution_keeps_translation_and_row_scale_and_drops_rotation() {
        let bases = ViewBases::from_direction([1.0, 2.0, 0.5]).unwrap();
        // A 30-degree rotation about Z, scaled by 2, translated.
        let (sin, cos) = (0.5_f32, 0.866_025_4_f32);
        let m: Mat3x4 = [
            [2.0 * cos, -2.0 * sin, 0.0, 10.0],
            [2.0 * sin, 2.0 * cos, 0.0, -4.0],
            [0.0, 0.0, 2.0, 7.0],
        ];
        for mode in [BillboardMode::Spherical, BillboardMode::Cylindrical] {
            let out = substitute(m, mode, &bases);
            let b = bases.basis(mode);
            for i in 0..3 {
                assert_eq!(out[i][3], m[i][3], "translation row {i}");
                let r = m[i];
                let s =
                    eden_compat::table_math::table_sqrt(r[0] * r[0] + r[1] * r[1] + r[2] * r[2]);
                // The table sqrt has no refinement step; it is near 2, not 2.
                assert!((s - 2.0).abs() < 0.02, "{s}");
                for j in 0..3 {
                    assert_eq!(out[i][j], s * b[i][j], "{mode:?} [{i}][{j}]");
                }
            }
        }
    }

    /// The 3-D scale sums `(x*x + y*y) + z*z`: on this vector the other
    /// order, `(z*z + x*x) + y*y`, lands every component one bit lower. A
    /// `-0.0` vector is not the all-zero skip.
    #[test]
    fn the_3d_scale_sums_x_then_y_then_z() {
        let v = [0xc00c_28f6, 0x4005_1eb8, 0x3fca_3d71].map(f32::from_bits);
        let n = super::scale_vector_hq3(v).map(f32::to_bits);
        assert_eq!(n, [0xbf24_79c4, 0x3f1c_36dd, 0x3eed_535a]);
        assert!(super::scale_vector_hq3([-0.0, 0.0, 0.0])[0].is_nan());
        assert_eq!(super::scale_vector_hq2([0.0, 0.0]), [0.0, 0.0]);
    }
}
