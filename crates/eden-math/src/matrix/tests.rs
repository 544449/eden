use super::{LookAtError, Mat4, look_at};
use crate::geometry::Vec3;

const fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3 { x, y, z }
}

fn close(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

#[track_caller]
fn assert_v4(actual: [f32; 4], expected: [f32; 4], tol: f32, what: &str) {
    let ok = actual
        .iter()
        .zip(expected.iter())
        .all(|(a, e)| close(*a, *e, tol));
    assert!(ok, "{what}: got {actual:?}, want {expected:?} (tol {tol})");
}

/// Determinant of the upper-left 3x3. Local to the tests on purpose: the
/// public API has no `determinant`, because nothing in Eden needs one — and
/// the point of the sign test below is precisely that a determinant does
/// not answer the question anyway.
fn det3(m: Mat4) -> f32 {
    let [c0, c1, c2, _] = m.cols;
    let [m00, m10, m20, _] = c0;
    let [m01, m11, m21, _] = c1;
    let [m02, m12, m22, _] = c2;
    m00 * (m11 * m22 - m12 * m21) - m01 * (m10 * m22 - m12 * m20) + m02 * (m10 * m21 - m11 * m20)
}

/// `(x, y, z)` to `(x, -z, y)`: the game-world to render basis change. Render `+Y` is game `-Z`, which is the game's world up.
const BASIS_X_NEG_Z_Y: Mat4 = Mat4 {
    cols: [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ],
};

/// `(x, y, z)` to `(x, z, -y)`: **the trap.** Also a rotation, also
/// `det = +1`, and it renders the world upside down because it sends render
/// `+Y` to game `+Z` — which is the game's *down*.
const TRAP_X_Z_NEG_Y: Mat4 = Mat4 {
    cols: [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, -1.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ],
};

// ---------------------------------------------------------------------
// The sign test. A determinant cannot decide this; these two tests make that executable.
// ---------------------------------------------------------------------

/// `look_at` with the game's up vector must produce `(x, -z, y)` and NOT
/// `(x, z, -y)`.
///
/// A camera at the origin looking north with `up = (0, 0, -1)` has a view
/// rotation that is exactly the named basis change, so this test compares
/// against a matrix written out by hand rather than against the code's own
/// arithmetic. It fails on the trap by a full sign on the vertical axis.
#[test]
fn look_at_with_game_up_is_the_x_neg_z_y_basis_not_the_x_z_neg_y_trap() {
    let game_north = v3(0.0, 1.0, 0.0);
    let world_up_axis = v3(0.0, 0.0, -1.0);
    let view = look_at(v3(0.0, 0.0, 0.0), game_north, world_up_axis).expect("a valid camera");

    // Directions carry `w = 0`, so only the rotation is exercised.
    assert_v4(
        view.mul_vec4([1.0, 0.0, 0.0, 0.0]),
        [1.0, 0.0, 0.0, 0.0],
        1e-6,
        "game east to view +X",
    );
    assert_v4(
        view.mul_vec4([0.0, 0.0, -1.0, 0.0]),
        [0.0, 1.0, 0.0, 0.0],
        1e-6,
        "game up (-Z) to view +Y — THE SIGN. The trap gives (0, -1, 0)",
    );
    assert_v4(
        view.mul_vec4([0.0, 1.0, 0.0, 0.0]),
        [0.0, 0.0, 1.0, 0.0],
        1e-6,
        "game north (the view direction) to view +Z",
    );

    // Element for element against the named matrix ...
    for (col, want) in view.cols.iter().zip(BASIS_X_NEG_Z_Y.cols.iter()) {
        assert_v4(*col, *want, 1e-6, "view column vs (x, -z, y)");
    }
    // ... and demonstrably not against the trap.
    assert!(
        !TRAP_X_Z_NEG_Y
            .cols
            .iter()
            .flatten()
            .zip(view.cols.iter().flatten())
            .all(|(t, a)| close(*t, *a, 1e-6)),
        "the trap must NOT equal the view matrix"
    );
}

// ---------------------------------------------------------------------
// The algebra convention: column-vector, M * v, column-major storage.
// ---------------------------------------------------------------------

#[test]
fn column_major_storage_puts_translation_at_12_13_14() {
    // Translation by (7, 8, 9) in the last COLUMN.
    let translate = Mat4 {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [7.0, 8.0, 9.0, 1.0],
        ],
    };
    let flat = translate.to_col_major_array();

    // Column-major: the translation is at 12, 13, 14. Row-major storage of
    // the same matrix would put it at 3, 7, 11 — which is what this test
    // exists to catch, since both layouts are sixteen plausible floats.
    assert!(close(flat[12], 7.0, 0.0), "flat[12]");
    assert!(close(flat[13], 8.0, 0.0), "flat[13]");
    assert!(close(flat[14], 9.0, 0.0), "flat[14]");
    assert!(close(flat[3], 0.0, 0.0), "flat[3] must be 0, not 7");
    assert!(close(flat[7], 0.0, 0.0), "flat[7] must be 0, not 8");
    assert!(close(flat[11], 0.0, 0.0), "flat[11] must be 0, not 9");

    // And `M * v` must actually translate a point, which is the half a
    // storage assertion alone cannot check.
    assert_v4(
        translate.mul_vec4([1.0, 2.0, 3.0, 1.0]),
        [8.0, 10.0, 12.0, 1.0],
        0.0,
        "point translated",
    );
    assert_v4(
        translate.mul_vec4([1.0, 2.0, 3.0, 0.0]),
        [1.0, 2.0, 3.0, 0.0],
        0.0,
        "direction NOT translated",
    );
}

#[test]
fn identity_is_the_multiplicative_identity() {
    let m =
        look_at(v3(3.0, -4.0, 5.0), v3(0.0, 0.0, 0.0), v3(0.0, 0.0, -1.0)).expect("a valid camera");
    let v = [1.5, -2.5, 3.5, 1.0];

    assert_v4(Mat4::IDENTITY.mul_vec4(v), v, 0.0, "identity on a vector");
    assert_v4(
        (Mat4::IDENTITY * m).mul_vec4(v),
        m.mul_vec4(v),
        1e-5,
        "I * M",
    );
    assert_v4(
        (m * Mat4::IDENTITY).mul_vec4(v),
        m.mul_vec4(v),
        1e-5,
        "M * I",
    );
}

#[test]
fn mul_composes_as_the_column_vector_convention_requires() {
    // Deliberately non-commuting: a translation and a quarter turn.
    let translate = Mat4 {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            // Off all three axes deliberately. A translation along `x`
            // alone COMMUTES with this rotation, which fixes `x` — the control
            // below guards against that.
            [10.0, 20.0, 30.0, 1.0],
        ],
    };
    let rotate = BASIS_X_NEG_Z_Y;
    let v = [1.0, 2.0, 3.0, 1.0];

    // `(A * B) v == A (B v)`: the defining property of `v' = M · v`. Under
    // a row-vector reading the operands compose the other way round, and
    // this is the assertion that separates them.
    assert_v4(
        (translate * rotate).mul_vec4(v),
        translate.mul_vec4(rotate.mul_vec4(v)),
        1e-5,
        "(T * R) v == T (R v)",
    );
    assert_v4(
        (rotate * translate).mul_vec4(v),
        rotate.mul_vec4(translate.mul_vec4(v)),
        1e-5,
        "(R * T) v == R (T v)",
    );

    // ... and the two orders differ, so the assertions above can fail.
    let a = (translate * rotate).mul_vec4(v);
    let b = (rotate * translate).mul_vec4(v);
    assert!(
        a.iter().zip(b.iter()).any(|(x, y)| !close(*x, *y, 1e-4)),
        "T * R and R * T must differ, or this test proves nothing: {a:?} vs {b:?}"
    );
}

// ---------------------------------------------------------------------
// Properties, over a fixed set of cameras. Fixed rather than generated.
// ---------------------------------------------------------------------

/// `(eye, target, up)`, in game world units and the game's own axes.
const CAMERAS: [(Vec3, Vec3, Vec3); 9] = [
    // At the origin, looking north, with the game's world up.
    (v3(0.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, -1.0)),
    // A character-sized framing, off all three axes.
    (
        v3(300.0, -200.0, -150.0),
        v3(0.0, 0.0, -75.0),
        v3(0.0, 0.0, -1.0),
    ),
    // World scale: retail heights span -19632..+5002.
    (
        v3(12000.0, -9000.0, -4000.0),
        v3(-3000.0, 5000.0, 120.0),
        v3(0.0, 0.0, -1.0),
    ),
    // A non-unit `up`, which the client would have refused.
    (v3(10.0, 10.0, -10.0), v3(0.0, 0.0, 0.0), v3(0.0, 0.0, -7.5)),
    // An `up` that is not perpendicular to the view direction.
    (
        v3(100.0, 0.0, -50.0),
        v3(0.0, 0.0, 0.0),
        v3(0.25, 0.0, -1.0),
    ),
    // Straight down (game `+Z`), so world up cannot be the `up` argument.
    (v3(0.0, 0.0, -500.0), v3(0.0, 0.0, 0.0), v3(0.0, 1.0, 0.0)),
    // Straight up.
    (v3(0.0, 0.0, 0.0), v3(0.0, 0.0, -500.0), v3(0.0, 1.0, 0.0)),
    // Sub-unit magnitudes, where the translation column is tiny.
    (
        v3(1.5, -2.5, 0.25),
        v3(-0.5, 0.75, -1.25),
        v3(0.0, 0.0, -1.0),
    ),
    // Wholly negative octant.
    (
        v3(-800.0, -800.0, -800.0),
        v3(-10.0, 20.0, -30.0),
        v3(0.0, 0.0, -1.0),
    ),
];

/// The tolerance a case earns, from the magnitudes it carries.
///
/// `f32` has 24 bits of mantissa, so the cancellation in the translation
/// column followed by its reconstruction in `mul_vec4` costs about
/// `scale * 2^-24`, i.e. `scale * 6e-8`. `scale * 1e-4` leaves eleven bits
/// of headroom, so no correct camera can fail here — while every defect
/// these properties look for (a wrong axis, a wrong sign, a transpose) is
/// an error of order `scale` itself, ten thousand times the bound.
fn tol_for(eye: Vec3, target: Vec3) -> f32 {
    let scale = [eye.x, eye.y, eye.z, target.x, target.y, target.z]
        .into_iter()
        .fold(1.0_f32, |acc, c| acc.max(c.abs()));
    scale * 1e-4
}

#[test]
fn look_at_is_a_proper_rotation_taking_the_eye_to_the_origin_and_the_target_ahead() {
    for (eye, target, up) in CAMERAS {
        let m = look_at(eye, target, up).expect("corpus cameras are all valid");
        let tol = 1e-5;

        // Rows of the rotation are (right, up_view, forward); under
        // column-major storage row `r` is `cols[c][r]` across `c`.
        let [c0, c1, c2, _] = m.cols;
        let rows = [
            [c0[0], c1[0], c2[0]],
            [c0[1], c1[1], c2[1]],
            [c0[2], c1[2], c2[2]],
        ];
        for (i, row) in rows.iter().enumerate() {
            let len_sq = row[0] * row[0] + row[1] * row[1] + row[2] * row[2];
            assert!(
                close(len_sq, 1.0, tol),
                "row {i} is not unit: {len_sq}, eye {eye:?}"
            );
        }
        for (i, j) in [(0_usize, 1_usize), (0, 2), (1, 2)] {
            let d = rows[i][0] * rows[j][0] + rows[i][1] * rows[j][1] + rows[i][2] * rows[j][2];
            assert!(
                close(d, 0.0, tol),
                "rows {i} and {j} are not orthogonal: {d}, eye {eye:?}"
            );
        }

        // Necessary, not sufficient — see the sign test above.
        assert!(
            close(det3(m), 1.0, tol),
            "not a proper rotation, eye {eye:?}"
        );

        assert_v4(
            m.mul_vec4([eye.x, eye.y, eye.z, 1.0]),
            [0.0, 0.0, 0.0, 1.0],
            tol_for(eye, target),
            &format!("eye {eye:?} to the view origin"),
        );

        let dx = target.x - eye.x;
        let dy = target.y - eye.y;
        let dz = target.z - eye.z;
        let distance = (dx * dx + dy * dy + dz * dz).sqrt();

        // Positive Z, not negative: this is the fact `eden-render`'s
        // projection has to agree with.
        assert_v4(
            m.mul_vec4([target.x, target.y, target.z, 1.0]),
            [0.0, 0.0, distance, 1.0],
            tol_for(eye, target),
            &format!("target {target:?} to (0, 0, +distance)"),
        );
    }
}

#[test]
fn look_at_ignores_the_length_of_up() {
    // The client requires a unit-length `up`; Eden does not, because scaling
    // `up` changes nothing and a length check would reject correct input.
    let eye = v3(120.0, -80.0, -60.0);
    let target = v3(0.0, 0.0, -75.0);
    let unit = look_at(eye, target, v3(0.0, 0.0, -1.0)).expect("unit up");
    for scale in [1e-3_f32, 0.5, 7.5, 1000.0] {
        let scaled =
            look_at(eye, target, v3(0.0, 0.0, -scale)).expect("a scaled up is still valid");
        for (a, b) in scaled.cols.iter().flatten().zip(unit.cols.iter().flatten()) {
            assert!(close(*a, *b, 1e-4), "scale {scale}: {a} vs {b}");
        }
    }
}

#[test]
fn look_at_accepts_an_ill_conditioned_but_legitimate_camera() {
    // A near-top-down camera whose caller passes world up anyway: `up` is
    // about one degree off the view direction. Rejecting this would be the
    // assertion-that-fails-on-correct-input failure mode, so the test pins
    // the absence of any epsilon.
    let eye = v3(0.0, 0.0, -1000.0);
    let target = v3(0.0, 17.45, 0.0);
    let m = look_at(eye, target, v3(0.0, 0.0, -1.0)).expect("one degree is not degenerate");
    assert!(close(det3(m), 1.0, 1e-3), "still a rotation");
}

#[test]
fn look_at_rejects_input_that_describes_no_camera() {
    let up = v3(0.0, 0.0, -1.0);
    let origin = v3(0.0, 0.0, 0.0);
    let north = v3(0.0, 1.0, 0.0);

    assert_eq!(
        look_at(v3(5.0, 5.0, 5.0), v3(5.0, 5.0, 5.0), up).unwrap_err(),
        LookAtError::NoViewDirection,
        "eye == target"
    );
    assert_eq!(
        look_at(v3(f32::NAN, 0.0, 0.0), north, up).unwrap_err(),
        LookAtError::NoViewDirection,
        "NaN eye"
    );
    assert_eq!(
        look_at(origin, v3(f32::INFINITY, 0.0, 0.0), up).unwrap_err(),
        LookAtError::NoViewDirection,
        "infinite target"
    );

    // `up` parallel to the view direction, at three different lengths —
    // including the negative one, which a naive `up == forward` check would
    // miss.
    for parallel in [v3(0.0, 1.0, 0.0), v3(0.0, 12.0, 0.0), v3(0.0, -3.0, 0.0)] {
        assert_eq!(
            look_at(origin, north, parallel).unwrap_err(),
            LookAtError::UpParallelToView,
            "up parallel to the view direction"
        );
    }
    assert_eq!(
        look_at(origin, north, v3(0.0, 0.0, 0.0)).unwrap_err(),
        LookAtError::UpParallelToView,
        "zero up"
    );
    assert_eq!(
        look_at(origin, north, v3(0.0, 0.0, f32::NAN)).unwrap_err(),
        LookAtError::UpParallelToView,
        "NaN up"
    );
}
