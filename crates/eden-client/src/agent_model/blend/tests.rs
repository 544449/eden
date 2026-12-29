//! The two-clip node blend on hand-made samples.

#![allow(clippy::float_cmp, reason = "exact binary fractions")]

use eden_assets::model::LocalSample;

use super::blend_sample;

const PIVOT: [f32; 3] = [1.0, 2.0, 3.0];
/// A quarter turn about `z`, `(x, y, z, w)`.
const QUARTER_Z: [f32; 4] = [
    0.0,
    0.0,
    std::f32::consts::FRAC_1_SQRT_2,
    std::f32::consts::FRAC_1_SQRT_2,
];
const IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn sample(offset: [f32; 3], rotation: [f32; 4], scale: [f32; 3]) -> LocalSample {
    LocalSample {
        pivot: PIVOT,
        translation: [
            PIVOT[0] + offset[0],
            PIVOT[1] + offset[1],
            PIVOT[2] + offset[2],
        ],
        rotation,
        scale,
    }
}

/// Translation: the pivot plus each clip's offset at its weight — the
/// current `(1 − w)`, the outgoing `w`. Scale lerps the same way.
///
/// Fails when the weights are swapped (the outgoing clip dominates at `w = ¼`).
#[test]
fn the_outgoing_clip_weighs_w() {
    let a = sample([4.0, 0.0, 0.0], IDENTITY, [1.0; 3]);
    let b = sample([0.0, 8.0, 0.0], IDENTITY, [2.0; 3]);
    let s = blend_sample(&a, &b, 0.25, false, true);
    assert_eq!(s.translation, [PIVOT[0] + 3.0, PIVOT[1] + 2.0, PIVOT[2]]);
    assert_eq!(s.scale, [1.25; 3]);
    assert_eq!(s.pivot, PIVOT);
}

/// Rotation: half way between identity and a quarter turn is an eighth turn;
/// the outgoing quaternion is negated when it points away (`qA·qB < 0`), so
/// `−q` blends like `q`. Without rotation keys the current rotation stands.
///
/// Fails without the shortest-arc flip (`−q` blends the long way round).
#[test]
fn rotations_blend_along_the_shorter_arc() {
    let a = sample([0.0; 3], IDENTITY, [1.0; 3]);
    let b = sample([0.0; 3], QUARTER_Z, [1.0; 3]);
    let neg = sample([0.0; 3], QUARTER_Z.map(|c| -c), [1.0; 3]);
    let half = blend_sample(&a, &b, 0.5, true, false).rotation;
    let eighth = (std::f32::consts::FRAC_PI_8).sin();
    assert!((half[2] - eighth).abs() < 1e-6, "{half:?}");
    let flipped = blend_sample(&a, &neg, 0.5, true, false).rotation;
    for (x, y) in half.iter().zip(&flipped) {
        assert!((x - y).abs() < 1e-6, "{half:?} vs {flipped:?}");
    }
    assert_eq!(blend_sample(&a, &b, 0.5, false, false).rotation, IDENTITY);
}

/// `w = 0` is the current clip.
#[test]
fn no_weight_is_the_current_clip() {
    let a = sample([4.0, 0.5, 0.25], QUARTER_Z, [2.0; 3]);
    let b = sample([0.0, 8.0, 0.0], IDENTITY, [1.0; 3]);
    let s = blend_sample(&a, &b, 0.0, true, true);
    assert_eq!(s.translation, a.translation);
    assert_eq!(s.scale, a.scale);
    for (x, y) in s.rotation.iter().zip(&a.rotation) {
        assert!((x - y).abs() < 1e-6);
    }
}
