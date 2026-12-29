//! The two-clip node blend, used whenever the cross-fade weight is not zero
//! ([`super::crossfade`]): every transform sampled at the current clip's tick
//! (`A`) and at the outgoing clip's (`B`), `B` weighted `w`.
//!
//! ```text
//! acc = A.pivot; acc += posA·(1 − w) (A has position keys); acc += posB·w
//! rotation (either clip has keys): s = (qA·qB >= 0) ? w : −w // w·w', z, x, y order
//!     q = normalise((1 − w)·qA + s·qB) // the client's polynomial
//! scale (either clip has keys): w·sB + (1 − w)·sA
//! ```
//!
//! Built on the evaluator's public seam (`LocalSample::at_tick`,
//! `normalise_quaternion`, `Pose::from_samples`): `posA`/`posB` are the
//! samples' translations less the pivot, so a component may differ from the
//! client's in its last bit (within the tolerance drawing allows).

use eden_assets::model::billboard::ViewBases;
use eden_assets::model::{
    LocalSample, Pose, PoseError, PoseMatrix, Skeleton, normalise_quaternion,
};

/// One transform's blended sample: `a` the current clip's, `b` the outgoing
/// clip's at weight `w`; `rotates` / `scales` whether the transform has
/// rotation / scale keys (one track serves both clips).
#[must_use]
pub fn blend_sample(
    a: &LocalSample,
    b: &LocalSample,
    w: f32,
    rotates: bool,
    scales: bool,
) -> LocalSample {
    let keep = 1.0 - w;
    let mut acc = a.pivot;
    for ((acc, (&ta, &pa)), (&tb, &pb)) in acc
        .iter_mut()
        .zip(a.translation.iter().zip(&a.pivot))
        .zip(b.translation.iter().zip(&b.pivot))
    {
        // `posA·(1 − w) + acc`, then `posB·w + acc` (a sum commutes exactly).
        *acc += (ta - pa) * keep;
        *acc += (tb - pb) * w;
    }
    let rotation = if rotates {
        let [ax, ay, az, aw] = a.rotation;
        let [bx, by, bz, bw] = b.rotation;
        // `0.0 <= dot` (NaN takes `−w`), summed `w, z, x, y`.
        let dot = aw * bw + az * bz + ax * bx + ay * by;
        let s = if 0.0 <= dot { w } else { -w };
        normalise_quaternion([
            keep * ax + bx * s,
            keep * ay + by * s,
            keep * az + bz * s,
            keep * aw + bw * s,
        ])
    } else {
        a.rotation
    };
    let scale = if scales {
        let mut s = a.scale;
        for (out, (&sa, &sb)) in s.iter_mut().zip(a.scale.iter().zip(&b.scale)) {
            *out = w * sb + keep * sa;
        }
        s
    } else {
        a.scale
    };
    LocalSample {
        pivot: a.pivot,
        translation: acc,
        rotation,
        scale,
    }
}

/// The two clips of a blend, each on its own skeleton (the current sequence's,
/// and the outgoing one's: the model's or an additional animation file's), and
/// the outgoing clip's weight.
#[derive(Debug, Clone, Copy)]
pub struct Clips<'s, 'a> {
    /// The current clip: its skeleton and tick.
    pub current: (&'s Skeleton<'a>, i32),
    /// The outgoing clip: its skeleton and tick.
    pub outgoing: (&'s Skeleton<'a>, i32),
    /// `w`.
    pub weight: f32,
}

/// The model-space pose blending the current clip with the outgoing one at
/// its weight; the hierarchy is the current skeleton's.
///
/// # Errors
///
/// As [`Pose::from_samples`].
pub fn blended_pose(clips: &Clips<'_, '_>) -> Result<Pose, PoseError> {
    Pose::from_samples(clips.current.0, &blended_samples(clips))
}

/// [`blended_pose`] in world space under `root`, billboards turned to
/// `view` (`Pose::from_samples_viewed`).
///
/// # Errors
///
/// As [`Pose::from_samples`].
pub fn blended_pose_viewed(
    clips: &Clips<'_, '_>,
    root: PoseMatrix,
    view: &ViewBases,
) -> Result<Pose, PoseError> {
    let samples = blended_samples(clips);
    Pose::from_samples_viewed(clips.current.0, &samples, root, Some(view))
}

/// [`blended_pose`] in world space under `root`, nothing turned to a view:
/// the geometry the action points read, so a linked item rides the blended
/// hand.
///
/// # Errors
///
/// As [`Pose::from_samples`].
pub fn blended_pose_placed(clips: &Clips<'_, '_>, root: PoseMatrix) -> Result<Pose, PoseError> {
    Pose::from_samples_viewed(clips.current.0, &blended_samples(clips), root, None)
}

/// Transform `i` of the current skeleton blended with transform `i` of the
/// outgoing one (the loop runs over the current skeleton's transforms; a
/// transform the outgoing skeleton lacks is the current one's alone);
/// rotation and scale blend when either clip's track has keys.
pub(crate) fn blended_samples(clips: &Clips<'_, '_>) -> Vec<LocalSample> {
    let ((a_skel, tick), (b_skel, old), w) = (clips.current, clips.outgoing, clips.weight);
    let b_transforms = b_skel.transforms();
    a_skel
        .transforms()
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let u = b_transforms.get(i).unwrap_or(t);
            let a = LocalSample::at_tick(t, tick);
            let b = LocalSample::at_tick(u, old);
            let rotates = !t.rotation().is_empty() || !u.rotation().is_empty();
            let scales = !t.scale().is_empty() || !u.scale().is_empty();
            blend_sample(&a, &b, w, rotates, scales)
        })
        .collect()
}

#[cfg(test)]
mod tests;
