// Fixture arithmetic and exact float comparison: every value under test is
// a literal or a small integer, so the pedantic guards that exist for
// parser code are noise here. `float_cmp` in particular: the identity and
// translation assertions below are exact by construction (`1.0 - 0.0`,
// `m * 1.0`), and rounding them into a tolerance would weaken them.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

use eden_math::v3::sub;

use super::{
    IDENTITY_ROTATION, IDENTITY_SCALE, LocalSample, PROP_DEFAULT_FLAGS, Pose, PoseError,
    PoseMatrix, SEQUENCE_FLAG_FROZEN, SEQUENCE_FLAG_ONE_SHOT, SEQUENCE_FLAG_START_AT_END,
    SequencePlayback, nlerp_shortest, normalise_quaternion,
};
use crate::model::TransformId;
use crate::model::billboard::ViewBases;
use crate::model::skeleton::tests::{blob, empty_blob, put32, record};
use crate::model::skeleton::{
    SEQUENCE_RECORD_LEN, SKELETON_FLAG_COMPOSITED, SKELETON_HEADER_LEN, SKELETON_VERSION, Skeleton,
    SkeletonError, TRANSFORM_FLAG_ANCESTOR_ONLY, TRANSFORM_FLAG_BILLBOARD,
};

const EPS: f32 = 1e-5;

// ---- fixtures ---------------------------------------------------------

/// A header with the version word, one sequence, and `transforms` bones.
fn header(transforms: u32, flags: u32) -> Vec<u8> {
    let mut h = vec![0u8; SKELETON_HEADER_LEN];
    put32(&mut h, 0x00, SKELETON_VERSION);
    put32(&mut h, 0x08, flags);
    put32(&mut h, 0x18, 1);
    put32(&mut h, 0x2C, transforms);
    h
}

fn chunk(flags: u32, records: &[Vec<u8>], blobs: &[Vec<u8>]) -> Vec<u8> {
    let mut c = header(u32::try_from(records.len()).unwrap(), flags);
    for r in records {
        c.extend_from_slice(r);
    }
    for b in blobs {
        c.extend_from_slice(b);
    }
    c.extend_from_slice(&[0u8; SEQUENCE_RECORD_LEN]);
    c
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < EPS)
}

/// A unit quaternion for `angle` radians about `+z`, stored `(x, y, z, w)`.
fn quat_z(angle: f32) -> [f32; 4] {
    [0.0, 0.0, (angle * 0.5).sin(), (angle * 0.5).cos()]
}

/// A one-bone skeleton whose only track is the given position track.
fn one_bone_with_position(keys: &[(i32, [f32; 3])]) -> Vec<u8> {
    chunk(0, &[record([0.0, 0.0, 0.0], 0)], &[blob(keys, &[], &[])])
}

/// A two-bone chain, pop-count encoded: `byte == 0` twice is push, push,
/// so bone 1 is bone 0's child.
fn chain(child_flags: u32) -> Vec<u8> {
    chunk(
        0,
        &[
            record([0.0, 0.0, 0.0], 0),
            record([0.0, 0.0, 0.0], child_flags),
        ],
        &[empty_blob(), empty_blob()],
    )
}

// ---- the matrix type --------------------------------------------------

/// The test that pins the transpose.
///
/// Catches exactly the forbidden repair — someone "correcting" the six
/// off-diagonal signs to the textbook column-vector form. Under the textbook
/// matrix a 90-degree rotation about `+z` sends `x` to `+y`; the transposed
/// basis sends it to `-y`, and a mirrored character is what shipping
/// the other one costs. A mirror renders plausibly on a symmetric humanoid, so
/// nothing downstream would notice.
#[test]
fn the_basis_is_the_transpose_of_the_textbook_form() {
    let m =
        PoseMatrix::from_rotation_translation(quat_z(std::f32::consts::FRAC_PI_2), [0.0, 0.0, 0.0]);
    assert!(
        close(m.transform_point([1.0, 0.0, 0.0]), [0.0, -1.0, 0.0]),
        "x maps to {:?}; +y would mean the basis had been transposed back \
         to the textbook column-vector form",
        m.transform_point([1.0, 0.0, 0.0])
    );
    assert!(close(m.transform_point([0.0, 1.0, 0.0]), [1.0, 0.0, 0.0]));
    assert!(close(m.transform_point([0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]));
}

/// Catches a `Mul` written in the opposite order — the commonest way a
/// hierarchy walk goes wrong, and one that produces a model that is *almost*
/// right.
#[test]
fn mul_applies_the_right_hand_side_first() {
    let t = PoseMatrix::IDENTITY.translate([10.0, 0.0, 0.0]);
    let r =
        PoseMatrix::from_rotation_translation(quat_z(std::f32::consts::FRAC_PI_2), [0.0, 0.0, 0.0]);
    let p = [1.0, 0.0, 0.0];
    assert!(close(
        (t * r).transform_point(p),
        t.transform_point(r.transform_point(p))
    ));
    // The two orders genuinely differ, or the assertion above would be
    // satisfied by an implementation that ignored the order entirely.
    assert!(!close(
        (t * r).transform_point(p),
        (r * t).transform_point(p)
    ));
}

/// Catches a row-major/column-major slip at the uniform write — the one site
/// the module docs single out.
#[test]
fn column_major_conversion_puts_translation_at_12_13_14() {
    let a = PoseMatrix::IDENTITY
        .translate([1.0, 2.0, 3.0])
        .to_col_major_array();
    assert_eq!([a[12], a[13], a[14], a[15]], [1.0, 2.0, 3.0, 1.0]);
    assert_eq!([a[3], a[7], a[11]], [0.0, 0.0, 0.0]);
}

/// Catches `scale` multiplying rows instead of columns — the transpose of the
/// intended operation, and invisible under a uniform scale, which is what most
/// fixtures would use.
#[test]
fn scale_multiplies_columns_and_leaves_the_translation() {
    let m = PoseMatrix::IDENTITY
        .translate([1.0, 1.0, 1.0])
        .scale([2.0, 3.0, 4.0]);
    assert!(close(m.transform_point([1.0, 1.0, 1.0]), [3.0, 4.0, 5.0]));
    assert_eq!([m.rows[0][3], m.rows[1][3], m.rows[2][3]], [1.0, 1.0, 1.0]);
}

/// Catches `transform_direction` picking up the translation column, which would
/// move every normal by the bone's position.
#[test]
fn a_direction_ignores_the_translation() {
    let m = PoseMatrix::IDENTITY.translate([100.0, 0.0, 0.0]);
    assert!(close(
        m.transform_direction([1.0, 0.0, 0.0]),
        [1.0, 0.0, 0.0]
    ));
}

// ---- the pivot sandwich -----------------------------------------------

/// Catches a missing `T(+rest)` seed on the accumulator and a missing or misplaced `T(-rest)`.
/// With a non-zero pivot and no keys, any of those leaves a translation behind.
#[test]
fn a_keyless_transform_composes_to_exactly_the_identity() {
    let s = LocalSample::keyless([7.0, -3.0, 2.5]);
    assert_eq!(s.translation, [7.0, -3.0, 2.5]);
    assert_eq!(s.rotation, IDENTITY_ROTATION);
    assert_eq!(s.scale, IDENTITY_SCALE);
    assert_eq!(s.local_matrix(), PoseMatrix::IDENTITY);
}

/// The composition-order test, and the sharpest one in this module.
///
/// Catches every reordering of the four factors. The pivot is the **fixed
/// point** of `T(rest)·R·S·T(-rest)` and of nothing else: put the `T(-rest)`
/// first, drop the seed, or move the scale outside the sandwich and the pivot
/// moves.
#[test]
fn a_rotation_leaves_its_own_pivot_fixed() {
    let pivot = [5.0, -2.0, 1.0];
    let s = LocalSample {
        pivot,
        translation: pivot,
        rotation: quat_z(0.7),
        scale: [2.0, 2.0, 2.0],
    };
    let m = s.local_matrix();
    assert!(
        close(m.transform_point(pivot), pivot),
        "the pivot moved to {:?}; the sandwich is not T(rest)*R*S*T(-rest)",
        m.transform_point(pivot)
    );
    // A point that is not the pivot does move, or the assertion above
    // would be satisfied by an identity.
    assert!(!close(m.transform_point([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]));
}

// ---- key selection ----------------------------------------------------

/// Catches a search that extrapolates past either end, or returns the wrong
/// end. Both ends clamp, with the `time <= times[0]` early-out.
#[test]
fn key_selection_clamps_at_both_ends() {
    let c = one_bone_with_position(&[(100, [1.0, 0.0, 0.0]), (200, [3.0, 0.0, 0.0])]);
    let s = Skeleton::parse(&c).unwrap();
    let t = &s.transforms()[0];
    for (tick, want) in [
        (-9_999, 1.0),
        (100, 1.0),
        (150, 2.0),
        (200, 3.0),
        (9_999, 3.0),
    ] {
        let got = LocalSample::at_tick(t, tick).translation;
        assert!(close(got, [want, 0.0, 0.0]), "tick {tick} gave {got:?}");
    }
}

/// Catches a binary search that lands on the wrong bracket in a track long
/// enough for the midpoint to matter — a linear scan and a broken search agree
/// on two keys and can disagree on nine.
#[test]
fn the_search_finds_the_right_bracket_in_a_long_track() {
    let keys: Vec<(i32, [f32; 3])> = (0..9u8)
        .map(|i| (i32::from(i) * 100, [f32::from(i), 0.0, 0.0]))
        .collect();
    let c = one_bone_with_position(&keys);
    let s = Skeleton::parse(&c).unwrap();
    let t = &s.transforms()[0];
    for i in 0..8i32 {
        let mid = i * 100 + 50;
        let got = LocalSample::at_tick(t, mid).translation;
        let want = [i as f32 + 0.5, 0.0, 0.0];
        assert!(close(got, want), "at tick {mid} got {got:?}, want {want:?}");
    }
}

/// The retail-driven check.
///
/// Catches a bracket selection that can return a pair with equal or inverted
/// times — the input that would turn a repeated key time into a `NaN` weight
/// and make the model disappear. Retail skeletons do repeat times
/// (`Skeleton::check_key_times`), so this is archive data and not a fuzzing
/// hypothetical.
///
/// A repeated key time is benign: on a non-decreasing array the interval
/// *ending* at a repeated time always contains that tick and is reached first,
/// and a repeat at either end is taken by a clamp. So the `span <= 0` guard
/// inside `bracket` is unreachable, and this is a regression test that the
/// retail skeletons which repeat a time decode to finite, correctly bracketed
/// values.
#[test]
fn a_repeated_key_time_selects_a_bracket_with_a_positive_span() {
    let c = one_bone_with_position(&[
        (100, [1.0, 0.0, 0.0]),
        (200, [2.0, 0.0, 0.0]),
        (200, [9.0, 0.0, 0.0]),
        (300, [3.0, 0.0, 0.0]),
    ]);
    let s = Skeleton::parse(&c).unwrap();
    let t = &s.transforms()[0];
    let track = t.position();
    let mut bracketed = 0;
    for tick in [50, 100, 150, 199, 200, 201, 250, 300, 400] {
        let (lo, hi, w) = super::bracket(&track, tick).unwrap();
        assert!(w.is_finite(), "tick {tick} gave weight {w}");
        if lo == hi {
            // A clamped end: weight is 0 and no span is computed.
            assert_eq!(w, 0.0);
        } else {
            bracketed += 1;
            let (t0, t1) = (track.time(lo).unwrap(), track.time(hi).unwrap());
            assert!(
                t1 > t0,
                "tick {tick} selected keys {lo},{hi} with times {t0},{t1};                      an equal or inverted pair is what produces a NaN weight"
            );
        }
        assert!(
            LocalSample::at_tick(t, tick)
                .translation
                .iter()
                .all(|v| v.is_finite())
        );
    }
    assert!(
        bracketed > 0,
        "every tick clamped, so the interpolating path was never entered"
    );
}

// ---- rotation blending ------------------------------------------------

/// Catches a missing shortest-arc flip. Without it, blending `q` with `-q` —
/// the same rotation — gives the zero quaternion at the midpoint, and
/// normalising that is either a `NaN` or a fabricated identity: a bone that
/// snaps.
#[test]
fn nlerp_takes_the_shorter_arc() {
    let q = quat_z(0.6);
    let anti = [-q[0], -q[1], -q[2], -q[3]];
    for w in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let b = nlerp_shortest(q, anti, w);
        assert!(b.iter().all(|c| c.is_finite()), "w = {w} gave {b:?}");
        let dot = b[0] * q[0] + b[1] * q[1] + b[2] * q[2] + b[3] * q[3];
        assert!(
            (dot.abs() - 1.0).abs() < EPS,
            "w = {w} gave {b:?}, which is not the same rotation as {q:?}"
        );
    }
}

/// Catches a transcription slip in the polynomial: a wrong constant
/// makes it disagree with `1/sqrt` by far more than a ulp inside the guard
/// band. The expression is exactly `1` at `n = 1` by construction.
#[test]
fn the_normalisation_polynomial_agrees_with_one_over_sqrt() {
    for n in [0.90f32, 0.95, 1.0, 1.05, 1.10] {
        let out = normalise_quaternion([n.sqrt(), 0.0, 0.0, 0.0]);
        assert!(
            (out[0] - 1.0).abs() < 1e-4,
            "magnitude^2 {n} normalised to {out:?}"
        );
    }
    // Outside the band the exact reciprocal square root is used.
    assert!((normalise_quaternion([4.0, 0.0, 0.0, 0.0])[0] - 1.0).abs() < EPS);
}

/// Catches a division by zero on a degenerate quaternion, which a malformed
/// chunk can supply.
#[test]
fn a_degenerate_quaternion_normalises_to_the_identity() {
    assert_eq!(normalise_quaternion([0.0; 4]), IDENTITY_ROTATION);
    assert_eq!(
        normalise_quaternion([f32::NAN, 0.0, 0.0, 0.0]),
        IDENTITY_ROTATION
    );
}

// ---- the hierarchy walk and the palette -------------------------------

/// Catches a walk that composes children against the identity instead of
/// against the parent, and one that composes in the wrong order: with the
/// parent rotating and the child translating, the two orders put the child in
/// different places.
///
/// `M_i = M_parent · L_i`.
#[test]
fn a_child_is_composed_against_its_parent() {
    let quarter = quat_z(std::f32::consts::FRAC_PI_2);
    let c = chunk(
        0,
        &[record([0.0, 0.0, 0.0], 0), record([0.0, 0.0, 0.0], 0)],
        &[
            blob(&[], &[(0, quarter), (100, quarter)], &[]),
            blob(&[(0, [1.0, 0.0, 0.0]), (100, [1.0, 0.0, 0.0])], &[], &[]),
        ],
    );
    let s = Skeleton::parse(&c).unwrap();
    assert_eq!(s.parents().unwrap(), vec![None, Some(0)]);
    let pose = Pose::rest(&s).unwrap();
    let world = pose.world_matrices();
    assert_eq!(world.len(), 2);
    // The parent's basis sends +x to -y, so the child's +x offset lands
    // there rather than at +x -- which is what makes this test see the
    // parent at all.
    let child = world[1].transform_point([0.0, 0.0, 0.0]);
    assert!(close(child, [0.0, -1.0, 0.0]), "child origin at {child:?}");
}

/// Catches a palette built from the transform array — the exact conflation.
/// With bit 28 set on the parent the palette must be one shorter, and
/// `TransformId(0)` must name the *child* while still carrying the skipped
/// parent's rotation.
///
/// Retail skeletons do set bit 28 (`tests/real_model_skeleton.rs`), so it is
/// live code rather than a theoretical branch.
#[test]
fn an_ancestor_only_transform_occupies_no_palette_slot() {
    let plain_bytes = chain(0);
    let plain = Skeleton::parse(&plain_bytes).unwrap();
    assert_eq!(plain.palette_len(), 2);
    assert_eq!(Pose::rest(&plain).unwrap().palette().len(), 2);

    let quarter = quat_z(std::f32::consts::FRAC_PI_2);
    let c = chunk(
        0,
        &[
            record([0.0, 0.0, 0.0], TRANSFORM_FLAG_ANCESTOR_ONLY),
            record([0.0, 0.0, 0.0], 0),
        ],
        &[
            blob(&[], &[(0, quarter), (100, quarter)], &[]),
            blob(&[(0, [1.0, 0.0, 0.0]), (100, [1.0, 0.0, 0.0])], &[], &[]),
        ],
    );
    let s = Skeleton::parse(&c).unwrap();
    assert_eq!(s.palette_len(), 1);
    let pose = Pose::rest(&s).unwrap();
    assert_eq!(pose.world_matrices().len(), 2, "both bones still compose");
    assert_eq!(pose.palette().len(), 1, "only one occupies a slot");
    let m = pose.matrix(TransformId(0)).unwrap();
    assert!(close(m.transform_point([0.0, 0.0, 0.0]), [0.0, -1.0, 0.0]));
    assert!(pose.matrix(TransformId(1)).is_none());
}

/// Catches a billboard node being posed as an ordinary one with nothing
/// recorded. The node's own rotation is *discarded* here, so a caller
/// that is not told renders it wrong and has no way to know.
#[test]
fn billboard_transforms_are_reported_by_slot() {
    let bytes = chain(TRANSFORM_FLAG_BILLBOARD);
    let s = Skeleton::parse(&bytes).unwrap();
    let pose = Pose::rest(&s).unwrap();
    assert_eq!(pose.billboard_count(), 1);
    assert_eq!(pose.billboard_slots(), &[1]);

    let plain_bytes = chain(0);
    let plain = Skeleton::parse(&plain_bytes).unwrap();
    let pose = Pose::rest(&plain).unwrap();
    assert_eq!(pose.billboard_count(), 0);
    assert_eq!(pose.billboard_slots(), []);
}

// ---- billboards turned to a view (`at_tick_viewed`) ---------------------

/// One billboard bone at pivot `(1, 2, 3)`, with a rotation key the
/// substitution must discard.
fn billboard_bone(flags: u32) -> Vec<u8> {
    chunk(
        0,
        &[record([1.0, 2.0, 3.0], flags)],
        &[blob(&[], &[(0, quat_z(0.7)), (50, quat_z(1.4))], &[])],
    )
}

/// Scale 2, a turn about an axis the view does not share, and a shift.
fn placed_root() -> PoseMatrix {
    let half = 0.6_f32;
    PoseMatrix::from_rotation_translation([half.sin(), 0.0, 0.0, half.cos()], [10.0, 20.0, 30.0])
        .scale([2.0, 2.0, 2.0])
}

fn unit3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / l, v[1] / l, v[2] / l]
}

/// Catches a viewed pose that drops or double-applies the root, and a view that
/// leaks into ordinary nodes. An identity root is an exact multiply, so the two
/// paths must agree bit for bit.
#[test]
fn an_identity_root_without_billboards_is_the_model_space_pose() {
    let bytes = chunk(
        0,
        &[record([1.0, 0.0, 0.0], 0), record([0.0, 2.0, 0.0], 0)],
        &[
            blob(&[(0, [0.0; 3]), (100, [4.0, 0.0, 0.0])], &[], &[]),
            blob(&[], &[(0, quat_z(0.0)), (100, quat_z(1.0))], &[]),
        ],
    );
    let s = Skeleton::parse(&bytes).unwrap();
    let view = ViewBases::from_direction([1.0, 2.0, -0.5]).unwrap();
    let plain = Pose::at_tick(&s, 37).unwrap();
    let viewed = Pose::at_tick_viewed(&s, 37, PoseMatrix::IDENTITY, Some(&view)).unwrap();
    assert_eq!(plain.palette(), viewed.palette());
    assert!(!viewed.billboards_applied());

    let root = placed_root();
    let placed = Pose::at_tick_viewed(&s, 37, root, None).unwrap();
    for (w, m) in placed.world_matrices().iter().zip(plain.world_matrices()) {
        assert!(close(
            w.transform_point([0.3, -0.2, 0.9]),
            root.transform_point(m.transform_point([0.3, -0.2, 0.9]))
        ));
    }
}

/// Catches a spherical card that keeps its own or the root's rotation, spins
/// about the prop origin instead of its pivot, or loses the instance scale.
#[test]
fn a_spherical_billboard_faces_the_camera_about_its_own_pivot() {
    let bytes = billboard_bone(0x4000_0000);
    let s = Skeleton::parse(&bytes).unwrap();
    let root = placed_root();
    let dir = [2.0, -1.0, 0.8];
    let view = ViewBases::from_direction(dir).unwrap();
    let pose = Pose::at_tick_viewed(&s, 0, root, Some(&view)).unwrap();
    assert!(pose.billboards_applied());
    let m = pose.palette()[0];

    let pivot = [1.0, 2.0, 3.0];
    let anchor = m.transform_point(pivot);
    assert!(close(anchor, root.transform_point(pivot)), "{anchor:?}");

    let toward_camera = unit3([-dir[0], -dir[1], -dir[2]]);
    let y = sub(m.transform_point([1.0, 3.0, 3.0]), anchor);
    // Instance scale 2, through the table sqrt (within 1%).
    assert!(close(unit3(y), toward_camera), "{y:?}");
    let len = (y[0] * y[0] + y[1] * y[1] + y[2] * y[2]).sqrt();
    assert!((len - 2.0).abs() < 0.02, "{len}");
}

/// Catches a cylindrical card that tips with the root or the camera pitch: its
/// model Z must stay world Z.
#[test]
fn a_cylindrical_billboard_stays_upright_under_a_tilted_root() {
    let bytes = billboard_bone(0x8000_0000);
    let s = Skeleton::parse(&bytes).unwrap();
    let view = ViewBases::from_direction([-1.0, 0.5, 2.0]).unwrap();
    let pose = Pose::at_tick_viewed(&s, 0, placed_root(), Some(&view)).unwrap();
    let m = pose.palette()[0];
    let up = sub(
        m.transform_point([1.0, 2.0, 4.0]),
        m.transform_point([1.0, 2.0, 3.0]),
    );
    assert!(close(unit3(up), [0.0, 0.0, 1.0]), "{up:?}");
}

/// Catches a substitution applied only to the slot and not during composition:
/// a child of a billboard must inherit the turn.
#[test]
fn a_billboards_child_inherits_the_turn() {
    let bytes = chunk(
        0,
        &[
            record([0.0, 0.0, 0.0], 0x4000_0000),
            record([0.0, 0.0, 0.0], 0),
        ],
        &[empty_blob(), empty_blob()],
    );
    let s = Skeleton::parse(&bytes).unwrap();
    let view = ViewBases::from_direction([0.0, 1.0, 0.0]).unwrap();
    let pose = Pose::at_tick_viewed(&s, 0, PoseMatrix::IDENTITY, Some(&view)).unwrap();
    let [parent, child] = [pose.palette()[0], pose.palette()[1]];
    assert_eq!(parent, child);
    // And it is turned: model Y points back along -d.
    let y = parent.transform_direction([0.0, 1.0, 0.0]);
    assert!(close(unit3(y), [0.0, -1.0, 0.0]), "{y:?}");
}

/// Catches an ancestor-only billboard whose turn is lost because it has no
/// slot: it must still reach its descendants.
#[test]
fn an_ancestor_only_billboard_still_turns_its_descendants() {
    let bytes = chain(0);
    let plain = Skeleton::parse(&bytes).unwrap();
    let bytes = chunk(
        0,
        &[
            record([0.0, 0.0, 0.0], 0x4000_0000 | TRANSFORM_FLAG_ANCESTOR_ONLY),
            record([0.0, 0.0, 0.0], 0),
        ],
        &[empty_blob(), empty_blob()],
    );
    let s = Skeleton::parse(&bytes).unwrap();
    let view = ViewBases::from_direction([0.0, 1.0, 0.0]).unwrap();
    let pose = Pose::at_tick_viewed(&s, 0, PoseMatrix::IDENTITY, Some(&view)).unwrap();
    assert_eq!(pose.palette().len(), 1);
    // Counted, but no slot a renderer could substitute into the wrong bone.
    assert_eq!(pose.billboard_count(), 1);
    assert_eq!(pose.billboard_slots(), []);
    let unturned = Pose::rest(&plain).unwrap().palette()[1];
    assert_ne!(pose.palette()[0], unturned);
}

/// Catches the two entry points drifting apart — `rest` claiming to be
/// something other than the earliest sample. The key search early-outs at
/// `time <= times[0]`.
#[test]
fn the_rest_pose_is_the_earliest_tick() {
    let c = chunk(
        0,
        &[record([1.0, 2.0, 3.0], 0)],
        &[blob(
            &[(50, [1.0, 0.0, 0.0]), (60, [9.0, 0.0, 0.0])],
            &[(50, quat_z(0.3)), (60, quat_z(1.3))],
            &[(50, [2.0, 2.0, 2.0]), (60, [5.0, 5.0, 5.0])],
        )],
    );
    let s = Skeleton::parse(&c).unwrap();
    assert!(!s.is_bind_pose());
    let rest = Pose::rest(&s).unwrap();
    assert_eq!(rest, Pose::at_tick(&s, i32::MIN).unwrap());
    assert_eq!(rest, Pose::at_tick(&s, 50).unwrap());
    assert_ne!(rest, Pose::at_tick(&s, 60).unwrap());
}

/// Catches a bind-pose skeleton posing to something other than identities — the
/// property every static placed object depends on. Non-zero, differing pivots
/// are the point: a broken sandwich shows up as a translation.
#[test]
fn a_bind_pose_skeleton_yields_identities_whatever_its_pivots() {
    let c = chunk(
        0,
        &[
            record([3.0, 4.0, 5.0], 0),
            record([-7.0, 0.5, 11.0], 0),
            record([0.0, 0.0, 0.0], 0),
        ],
        &[empty_blob(), empty_blob(), empty_blob()],
    );
    let s = Skeleton::parse(&c).unwrap();
    assert!(s.is_bind_pose());
    assert_eq!(Pose::rest(&s).unwrap().palette(), [PoseMatrix::IDENTITY; 3]);
}

// ---- refusals ---------------------------------------------------------

/// Catches `from_samples` reading past the end of a short slice, or silently
/// ignoring the tail of a long one.
#[test]
fn a_sample_count_that_is_not_one_per_transform_is_refused() {
    let bytes = chain(0);
    let s = Skeleton::parse(&bytes).unwrap();
    assert_eq!(
        Pose::from_samples(&s, &[LocalSample::keyless([0.0; 3])]).unwrap_err(),
        PoseError::SampleCountMismatch {
            expected: 2,
            found: 1
        }
    );
}

/// Catches a pose being fabricated for a skeleton whose hierarchy bytes do not
/// read as a tree — the honest outcome for a byte whose meaning is assumed. The
/// fixture sets the composited flag, which selects the parent-index reading,
/// and gives bone 0 a non-zero parent byte, which no root can have.
///
/// `Skeleton::parents` already refuses it; this asserts only that the refusal
/// is propagated rather than swallowed into an identity.
#[test]
fn a_hierarchy_that_is_not_a_tree_is_refused_rather_than_posed() {
    let c = chunk(
        SKELETON_FLAG_COMPOSITED,
        &[record([0.0, 0.0, 0.0], 3), record([0.0, 0.0, 0.0], 1)],
        &[empty_blob(), empty_blob()],
    );
    let s = Skeleton::parse(&c).unwrap();
    let err = Pose::rest(&s).unwrap_err();
    assert!(
        matches!(
            err,
            PoseError::Hierarchy(SkeletonError::NotAParentTree { index: 0, byte: 3 })
        ),
        "got {err:?}"
    );
}

/// Catches a `matrix()` that indexes the world array instead of the palette, or
/// wraps an out-of-range id round to a valid slot.
#[test]
fn a_transform_id_past_the_palette_is_none() {
    let bytes = chain(0);
    let s = Skeleton::parse(&bytes).unwrap();
    let pose = Pose::rest(&s).unwrap();
    assert!(pose.matrix(TransformId(1)).is_some());
    assert!(pose.matrix(TransformId(2)).is_none());
    assert!(pose.matrix(TransformId(u32::MAX)).is_none());
}

// ---- sequence playback ------------------------------------------------
//
// A third copy of a fixture builder, for the reason the block at the top
// of this module gives: `skeleton.rs`'s are private to its own test
// module. Recorded rather than hidden.

/// A bone-less chunk carrying exactly these sequences.
fn seq_chunk(records: &[Vec<u8>]) -> Vec<u8> {
    let mut c = header(0, 0);
    put32(&mut c, 0x18, u32::try_from(records.len()).unwrap());
    for r in records {
        c.extend_from_slice(r);
    }
    c
}

fn seq_record(animation_file: u8, id: u32, start: i32, end: i32, loop_offset: u32) -> Vec<u8> {
    let mut r = Vec::new();
    r.push(animation_file);
    r.extend_from_slice(&id.to_le_bytes());
    r.extend_from_slice(&start.to_le_bytes());
    r.extend_from_slice(&end.to_le_bytes());
    r.push(0);
    r.push(0);
    r.extend_from_slice(&loop_offset.to_le_bytes());
    r.extend_from_slice(&0.0f32.to_le_bytes());
    r
}

/// **The test that distinguishes an intro from a loop-start offset**, and
/// the one most easily got backwards.
///
/// Catches a wrap taken relative to `start` instead of to `loop_point`. Both
/// readings use the same two numbers and both produce a looping animation, so
/// nothing downstream would look broken — the head of the clip would simply
/// replay every cycle. Here the window is `[1000, 2000)` with a `250`-tick
/// intro: after the first wrap the time must never fall below `1250` again, and
/// a loop-start-offset implementation returns to `1000`.
///
/// The wrap is `loopPoint = start + loop_offset; t = loopPoint + (t - loopPoint)
/// % (end - loopPoint)`. Catches a prop default that picks another index, starts
/// at the end, or clamps instead of looping.
#[test]
fn a_placed_prop_loops_sequence_zero_from_its_start() {
    let bytes = seq_chunk(&[
        seq_record(0, 9, 1_000, 2_000, 250),
        seq_record(0, 3, 5_000, 6_000, 0),
    ]);
    let s = Skeleton::parse(&bytes).unwrap();
    let mut p = SequencePlayback::default_for_prop(&s).unwrap();
    assert_eq!(p.tick(), 1_000);
    assert!(!p.advance(1_100, PROP_DEFAULT_FLAGS));
    assert_eq!(p.tick(), 1_350);
}

#[test]
fn the_loop_offset_is_an_intro_and_not_a_loop_start() {
    let bytes = seq_chunk(&[seq_record(0, 1, 1_000, 2_000, 250)]);
    let s = Skeleton::parse(&bytes).unwrap();
    let q = s.sequence(0).unwrap();
    assert_eq!(q.loop_point(), 1_250);

    let mut p = SequencePlayback::start(q, 0).unwrap();
    assert_eq!(
        p.tick(),
        1_000,
        "playback begins at start, not at the loop point"
    );

    // Cross the end several times; the intro must never come back.
    let mut lowest_after_wrap = i32::MAX;
    let mut wrapped = false;
    for _ in 0..40 {
        let finished = p.advance(137, 0);
        assert!(!finished, "a looping sequence never reports finished");
        if p.tick() < 1_250 && !wrapped {
            continue; // still in the intro, first pass
        }
        wrapped = true;
        lowest_after_wrap = lowest_after_wrap.min(p.tick());
        assert!(
            (1_250..2_000).contains(&p.tick()),
            "time {} left the repeating window",
            p.tick()
        );
    }
    assert!(wrapped, "the sweep never reached the repeating part");
    assert!(
        lowest_after_wrap >= 1_250,
        "time fell back to {lowest_after_wrap}, which is the loop-start-offset \
         reading; the intro must play once"
    );
}

/// Catches a one-shot that wraps instead of clamping, and one that never
/// reports finishing — the edge the end trigger is scheduled on.
///
/// A one-shot sets `time = end` and reports finished under `flags & 4`, with
/// that bit arriving from the animation state.
#[test]
fn a_one_shot_clamps_at_the_end_and_reports_it() {
    let bytes = seq_chunk(&[seq_record(0, 1, 0, 1_000, 0)]);
    let s = Skeleton::parse(&bytes).unwrap();
    let q = s.sequence(0).unwrap();
    let mut p = SequencePlayback::start(q, SEQUENCE_FLAG_ONE_SHOT).unwrap();
    assert!(!p.advance(999, SEQUENCE_FLAG_ONE_SHOT));
    assert_eq!(p.tick(), 999);
    assert!(
        p.advance(5, SEQUENCE_FLAG_ONE_SHOT),
        "it must report finishing"
    );
    assert_eq!(p.tick(), 1_000);
    // And it stays there.
    assert!(p.advance(10_000, SEQUENCE_FLAG_ONE_SHOT));
    assert_eq!(p.tick(), 1_000);
}

/// Catches a frozen sequence advancing anyway.
#[test]
fn a_frozen_sequence_does_not_advance() {
    let bytes = seq_chunk(&[seq_record(0, 1, 100, 900, 0)]);
    let s = Skeleton::parse(&bytes).unwrap();
    let q = s.sequence(0).unwrap();
    let mut p = SequencePlayback::start(q, SEQUENCE_FLAG_FROZEN).unwrap();
    assert!(!p.advance(5_000, SEQUENCE_FLAG_FROZEN));
    assert_eq!(p.tick(), 100);
}

/// Catches a negative `dt` running off the front of the window, and a backward
/// wrap that lands outside the repeating part. An implementation with only the
/// forward wrap drifts below `start` and evaluates keys the sequence does not
/// own.
///
/// The time need not stay in `[loop_point, end)`: the *outer* gate is
/// `end <= t || t < start`, so a time inside `[start, loop_point)` is simply in
/// the window and is left alone. Only the *inner* backward branch is relative
/// to `loop_point`. So running backwards does pass through the intro region —
/// what it cannot do is fall below `start`, and each wrap must land in
/// `[loop_point, end)`.
#[test]
fn a_negative_delta_wraps_backwards_into_the_window() {
    let bytes = seq_chunk(&[seq_record(0, 1, 1_000, 2_000, 250)]);
    let s = Skeleton::parse(&bytes).unwrap();
    let q = s.sequence(0).unwrap();
    let mut p = SequencePlayback::start(q, SEQUENCE_FLAG_START_AT_END).unwrap();
    assert_eq!(p.tick(), 2_000, "flag 0x1 begins at the end");

    let mut wraps = 0;
    for _ in 0..40 {
        let before = p.tick();
        assert!(!p.advance(-137, 0));
        assert!(
            (1_000..2_000).contains(&p.tick()),
            "time {} left the window going backwards",
            p.tick()
        );
        if p.tick() > before {
            // A wrap: it must land in the repeating part, never in the
            // intro, which is what the inner branch's `loop_point` does.
            wraps += 1;
            assert!(
                (1_250..2_000).contains(&p.tick()),
                "a backward wrap landed at {}, outside [loop_point, end)",
                p.tick()
            );
        }
    }
    assert!(wraps > 0, "the sweep never wrapped, so it tested nothing");
}

/// Catches a sequence whose keys live in another animation file being evaluated
/// against *this* model's tracks — a wrong animation that plays smoothly and
/// looks deliberate. Eden loads no additional animation files, so the only
/// honest answer is to refuse.
#[test]
fn a_sequence_from_another_animation_file_is_refused() {
    let bytes = seq_chunk(&[seq_record(2, 1, 0, 1_000, 0)]);
    let s = Skeleton::parse(&bytes).unwrap();
    let q = s.sequence(0).unwrap();
    assert!(!q.is_local());
    assert!(SequencePlayback::start(q, 0).is_none());
}

/// Catches the three degenerate windows the archive can contain reaching the
/// modulo: an empty window divides by zero, an inverted one makes every wrap
/// nonsense, and a `loop_offset` past the end makes the loop span negative.
#[test]
fn a_degenerate_window_is_refused_rather_than_divided_by() {
    for (start, end, loop_offset) in [
        (500, 500, 0),     // empty
        (900, 100, 0),     // inverted
        (0, 1_000, 1_000), // loop point at the end: zero span
        (0, 1_000, 5_000), // loop point past the end
    ] {
        let bytes = seq_chunk(&[seq_record(0, 1, start, end, loop_offset)]);
        let s = Skeleton::parse(&bytes).unwrap();
        let q = s.sequence(0).unwrap();
        assert!(
            SequencePlayback::start(q, 0).is_none(),
            "({start}, {end}, +{loop_offset}) was accepted"
        );
    }
}

/// An empty window `start` refuses is held at its one tick, through any
/// advance and either flag, and nothing else is held. Catches a held clip
/// leaving its frame or dividing by its zero span.
#[test]
fn a_one_frame_window_is_held_at_its_tick() {
    let bytes = seq_chunk(&[seq_record(0, 1, 6_666, 6_666, 0)]);
    let s = Skeleton::parse(&bytes).unwrap();
    let q = s.sequence(0).unwrap();
    let mut p = SequencePlayback::hold(q).expect("a one-frame clip holds");
    assert_eq!(p.tick(), 6_666);
    for flags in [0, SEQUENCE_FLAG_ONE_SHOT] {
        p.advance(500, flags);
        assert_eq!(p.tick(), 6_666);
    }
    let bytes = seq_chunk(&[seq_record(0, 1, 0, 1_000, 0)]);
    let s = Skeleton::parse(&bytes).unwrap();
    assert!(
        SequencePlayback::hold(s.sequence(0).unwrap()).is_none(),
        "a real window plays"
    );
}

/// Catches `at_sequence` doing anything other than handing the tick to
/// `at_tick` — a conversion inserted here would put the sequence in a different
/// clock from the keys.
#[test]
fn at_sequence_is_at_tick_of_the_playback_time() {
    let mut bytes = header(0, 0);
    put32(&mut bytes, 0x2C, 1);
    put32(&mut bytes, 0x18, 1);
    bytes.extend_from_slice(&record([0.0, 0.0, 0.0], 0));
    bytes.extend_from_slice(&blob(
        &[(0, [0.0, 0.0, 0.0]), (1_000, [4.0, 0.0, 0.0])],
        &[],
        &[],
    ));
    bytes.extend_from_slice(&seq_record(0, 1, 0, 1_000, 0));
    let s = Skeleton::parse(&bytes).unwrap();
    let q = *s.sequence(0).unwrap();
    let mut p = SequencePlayback::start(&q, 0).unwrap();
    p.advance(500, 0);
    assert_eq!(p.tick(), 500);
    assert_eq!(
        Pose::at_sequence(&s, &p).unwrap(),
        Pose::at_tick(&s, 500).unwrap()
    );
    // And the window genuinely moved the pose, or the identity above
    // would hold for a broken evaluator too.
    assert_ne!(
        Pose::at_sequence(&s, &p).unwrap(),
        Pose::at_tick(&s, 0).unwrap()
    );
}

/// Catches a zero-transform skeleton panicking or producing a spurious slot.
/// `skeleton.rs` documents zero transforms as legal.
#[test]
fn a_skeleton_with_no_transforms_poses_to_an_empty_palette() {
    let bytes = chunk(0, &[], &[]);
    let s = Skeleton::parse(&bytes).unwrap();
    let pose = Pose::rest(&s).unwrap();
    assert_eq!(pose.palette(), []);
    assert_eq!(pose.world_matrices(), []);
    assert_eq!(pose.billboard_count(), 0);
}
