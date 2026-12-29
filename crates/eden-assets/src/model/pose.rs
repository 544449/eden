//! Skeleton evaluation: bone hierarchy plus a keyframe track to a matrix
//! palette.
//!
//! [`super::skeleton`] parses the `0x0FA1` chunk and [`super::geoset`] carries
//! a [`TransformId`] opaquely. This module is what sits between them: given a
//! [`Skeleton`] and a point in time, it composes every bone's world matrix and
//! compacts them into the **palette** a [`TransformId`] indexes.
//!
//! # The two questions a caller most needs answered
//!
//! **What a [`TransformId`] indexes: the *compacted* palette, not the
//! transform array.** A slot is numbered only for transforms whose
//! [`TRANSFORM_FLAG_ANCESTOR_ONLY`](super::TRANSFORM_FLAG_ANCESTOR_ONLY)
//! (bit 28) is clear. A bit-28 transform still contributes to its descendants'
//! matrices and occupies no slot, so `slot != index` for every model that ships
//! one — and retail models do, which [`Skeleton::ancestor_only_count`] exists
//! to count. [`Pose::matrix`] performs that lookup; [`Pose::world_matrices`] is
//! the uncompacted array beside it.
//!
//! **How a group's `1..=4` transforms combine: unweighted arithmetic mean,
//! with no re-orthonormalisation**. **That collapse is not implemented here**: it is
//! [`super::combine`], the two billboard bases are [`super::billboard`], and
//! [`super::GroupIndex`]'s own doc comment repeats the placement. What this module
//! owes such a collapser is the matrix for one id, which is [`Pose::matrix`]. The
//! absent re-orthonormalisation is *why* GW1 geometry looks segmented at joints; a
//! nlerp or Gram-Schmidt "fix" is a visible behaviour divergence, not an improvement.
//!
//! # This module names no axis and no handedness, deliberately
//!
//! `eden-assets` does not know that a
//! coordinate conversion exists, and [`super`]'s own docs say nothing here may
//! name an axis convention. Nothing below does: the composition is whatever
//! the file's numbers say, in the file's own space. The game's world up being `-Z`
//! is a fact the composition root holds, and the game-world-to-render-space
//! basis change belongs to `eden-render`. **If a matrix from
//! here renders mirrored, the defect is at the conversion site** — there is
//! nothing in this module to flip.
//!
//! The *algebra* convention is fixed and stated below, because a matrix type
//! that leaves it implicit is unusable. Row- versus column-vector and storage
//! order are not coordinate conventions; the same distinction holds
//! for `eden_math`'s `Mat4`.
//!
//! # The composition rule
//!
//! Per transform, in order:
//!
//! ```text
//! start in the parent's frame (flags & 0xFF)
//! pos = rest; if (n0) pos += lerp(position track)
//! if (n1) apply basis(rot, pos) else translate(pos)
//! if (flags & 0xC0000000) substitute the billboard basis
//! if (n2) scale by lerp(scale track)
//! translate(-rest)
//! if ((flags & 0x10000000) == 0) palette[slot++] = the result
//! ```
//!
//! The translate **post**-multiplies: `m[r][3] += row_r · t`, which
//! is `M := M · T(t)` in column-vector algebra. So the composition order is:
//!
//! > `L_i = T(rest_i + anim_i) · R_i · S_i · T(−rest_i)`, and
//! > `M_i = M_parent · L_i`.
//!
//! `rest` is therefore a **pivot**, not a bone-length offset — the classic
//! rotate-about-a-point sandwich — and that is exactly why **no inverse-bind
//! matrix exists anywhere in this format**: the mesh is stored in the pose the
//! pivots are defined in. The pivot being the *fixed point* of `L_i` is a
//! property only the correct sandwich has, and it is what this module's
//! `a_rotation_leaves_its_own_pivot_fixed` test asserts.
//!
//! The translation accumulator **starts at the pivot rather than at zero**.
//!
//! # The algebra convention this module fixes
//!
//! **Column-vector, `v' = M · v`, translation in the last column, rows stored
//! first.** [`PoseMatrix`] is `[[f32; 4]; 3]` with the implicit fourth row
//! `(0, 0, 0, 1)`. `A * B` composes as the convention requires: **`B` applies to a point first**.
//!
//! [`PoseMatrix::to_col_major_array`] is the one conversion offered, because a
//! push-constant or uniform write is the single site a silent transpose must
//! never happen at. It is a storage-order change and carries no axis.
//!
//! # The quaternion basis is the row-vector form, transpose and all
//!
//! `q = (x, y, z, w)`, **`w` last**, and the emitted 3×3 is the **transpose**
//! of the textbook column-vector rotation matrix.
//!
//! [`crate::animation::QuatKey`] records the same component order on the decode side, and
//!   warns against the `(x, -z, y, w)` swap a Y-up renderer applies.
//!
//! **Do not "correct" it.** A
//! transposed rotation is a *mirrored* model — which renders
//! plausibly on a bilaterally symmetric humanoid, so the failure would not
//! announce itself. The `the_basis_is_the_transpose_of_the_textbook_form` test
//! pins the signs so a well-meaning repair fails a test instead of shipping.
//!
//! # Interpolation
//!
//! Assumed:
//!
//! * **Clamp on both ends.** Looping is the caller's, never the
//!   interpolator's. The same early-out holds from the other
//!   end: the key search returns key `[0]` with weight `0.0` whenever
//!   `time <= times[0]`, which is what makes [`Pose::rest`] exactly
//!   [`Pose::at_tick`] at `i32::MIN`.
//!
//!   **And the caller must not derive loop-versus-clamp from the clip
//!   either.** The one-shot (`0x4`) and frozen (`0x8`) bits are authored **per animation
//!   state, not per sequence**. Nothing in the `0x0FA1` chunk decides it, so nothing this
//!   module can see decides it; it arrives beside the sequence index.
//! * **Translation and scale are componentwise LERP.** A *structural*
//!   negative rather than an absence: a track is exactly `times[] + values[]`
//!   and there is nowhere for tangent data to live.
//! * **Rotation is NLERP with a shortest-arc flip, never SLERP**. The
//!   normalisation is the polynomial [`normalise_quaternion`] reproduces, with
//!   the `0.9`/`1.1` guards and an exact `1/sqrt` outside the band.
//! * **The defaults, written before interpolation:** rotation `(0, 0, 0, 1)`,
//!   scale `(1, 1, 1)`. Building the basis for a node with no rotation keys is
//!   **bit-identical** to a bare translate — with `x = y = z = 0` every
//!   off-diagonal term is exactly `0.0` and every diagonal exactly `1.0`.
//!   Likewise `m * 1.0` is exact, so an unconditional scale by `(1, 1, 1)`
//!   changes nothing.
//!
//! # What reaches this module, and from where
//!
//! The animation-state selector, the transition tables and the per-frame install all
//! sit **above** this module. What arrives here is a time: `elapsed * rate`, the rate
//! being `natural_duration / requested_duration`.
//!
//! # Time is in ticks, and this module does not know what a second is
//!
//! [`Pose::at_tick`] takes an `i32` **tick of 1/100000 s** — the unit every
//! time in the system uses. The `seconds → ticks`
//! conversion is `eden_particles::clock`'s and is **not restated here**
//! (one canonical copy); that module already documents
//! the identical `(long)(dt * 100000.0f)` truncation, because emitters run on
//! the same clock. Taking ticks also keeps this crate free of that dependency
//! edge, and the rate multiplier above is applied by the caller before the
//! conversion.
//!
//! **`sequence_index` → tick.** [`Skeleton::sequence_table`] decodes the
//! `hdr+0x18` table and [`SequencePlayback`] is the sequence-time animation — so a caller
//! holding a sequence index takes [`Skeleton::sequence`], starts a playback,
//! advances it by `elapsed * rate` in ticks, and hands
//! [`SequencePlayback::tick`] to [`Pose::at_tick`].
//!
//! **The hand-off is a pass-through and not a conversion.** Sequence time and key time are one
//! clock with one origin — the model's global timeline — and a sequence selects a span of it
//! rather than carrying keys of its own.
//!
//! **A limit:** some sequences name a different animation file, which Eden does
//! not load; [`SequencePlayback::start`] refuses those rather than evaluating
//! this model's tracks under another model's window.
//!
//! The on-disk decoder [`crate::animation::fa1`] validates key times as
//! **`u32`**, while the evaluator indexes them as **`i32`**. A track whose times
//! exceed `i32::MAX` (≈5.96 h of animation time) decodes there and misbehaves
//! here. No retail track comes near it.
//!
//! # What this module does not do
//!
//! * **The group mean-collapse and the billboard bases** — [`super::combine`]'s
//!   and [`super::billboard`]'s. See the second question at the top.
//! * **Build a billboard basis.** Bits 30/31 *discard* the node's own rotation
//!   and substitute a basis built from the camera.
//!   The bases and the
//!   substitution are [`super::billboard`]'s; this module only *applies* them,
//!   during composition, when [`Pose::at_tick_viewed`] is handed a
//!   [`ViewBases`] — it never sees a camera. Every other constructor composes
//!   the node's own rotation and reports where the substitutions belong
//!   ([`Pose::billboard_slots`], [`Pose::billboard_count`]): **such a pose is
//!   not what the game shows for those nodes**, and
//!   [`Pose::billboards_applied`] says which kind a pose is.
//! * **Sequences, two-clip blending, events, action points, deformers, cloth,
//!   or the `0x0FA8` additional-animation files.** A single-clip sample is
//!   what a still frame and a placed object need.
//!
//!   **Blending is not built**: the source of the two-key interpolation's
//!   cross-fade weight `w` is not known. [`Pose::from_samples`] is the seam one
//!   would plug into.
//! * **Skinning.** There is none to do: rendering is a rigid transform per
//!   vertex *group*, with no weights and no per-vertex bone list anywhere in
//!   the format.
//!
//! # Allocation
//!
//! Two `Vec<PoseMatrix>` and, for a sampled pose, one `Vec<LocalSample>` —
//! each `transform_count` long, and `transform_count` was already bounded
//! against the chunk by [`Skeleton::parse`]. This module reads no bytes, so it
//! is never the first to see an attacker-controlled count; every index it does
//! take is checked with [`slice::get`] rather than `[]`.

use std::ops::Mul;

use super::billboard::{self, BillboardMode, ViewBases};
use super::geoset::TransformId;
use super::skeleton::{KeyTrack, Sequence, Skeleton, SkeletonError, Transform};

/// The rotation a transform with no rotation keys contributes: `(x, y, z, w)`
/// with `w` last.
///
/// It is also what makes an unconditional basis build bit-identical to a bare
/// translate — see the module docs.
pub const IDENTITY_ROTATION: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// The scale a transform with no scale keys contributes.
///
/// Written before interpolation.
pub const IDENTITY_SCALE: [f32; 3] = [1.0, 1.0, 1.0];

/// The `[0.9, 1.1]` band inside which `1/sqrt(n)` is approximated with a
/// polynomial instead of computed.
///
/// [`normalise_quaternion`] is the whole of it.
pub const NORMALISE_GUARD: (f32, f32) = (0.9, 1.1);

/// A `3x4` affine transform.
///
/// **Column-vector, `v' = M · v`, translation in the last column, rows stored
/// first**, with the implicit fourth row `(0, 0, 0, 1)`; `rows[r][c]` is row
/// `r`, column `c`.
///
/// The convention is not a matter of taste: a translate does
/// `m[r][3] += row_r · t`, which is `M · T(t)` and is not something a
/// row-vector matrix could produce (module docs).
///
/// **This type carries no coordinate convention** — no axis, no handedness, no
/// up vector.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PoseMatrix {
    /// The three rows, each four wide. `rows[r][3]` is the translation
    /// component of row `r`.
    pub rows: [[f32; 4]; 3],
}

impl PoseMatrix {
    /// The identity.
    pub const IDENTITY: Self = Self {
        rows: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
    };

    /// The basis build: a quaternion in the 3×3, a translation in the last
    /// column.
    ///
    /// The standard row-vector rotation matrix of `q = (x, y, z, w)`: the
    /// **transpose** of the textbook column-vector form, deliberately — read
    /// the module docs before changing a sign here.
    ///
    /// `q` is used as given: neither normalised nor checked.
    /// [`crate::animation::fa1`] already refuses a stored key whose magnitude
    /// is more than `0.1` from unit, and [`normalise_quaternion`] is applied
    /// wherever this module produces a quaternion by blending.
    // `x, y, z, w` are the quaternion's own component names, in the order
    // the standard formula uses. Renaming them would break the
    // correspondence a reader checks this against.
    #[allow(clippy::many_single_char_names)]
    #[must_use]
    pub fn from_rotation_translation(q: [f32; 4], t: [f32; 3]) -> Self {
        let [x, y, z, w] = q;
        let [tx, ty, tz] = t;
        Self {
            rows: [
                [
                    1.0 - 2.0 * (y * y + z * z),
                    2.0 * x * y + 2.0 * w * z,
                    2.0 * x * z - 2.0 * w * y,
                    tx,
                ],
                [
                    2.0 * x * y - 2.0 * w * z,
                    1.0 - 2.0 * (z * z + x * x),
                    2.0 * y * z + 2.0 * w * x,
                    ty,
                ],
                [
                    2.0 * x * z + 2.0 * w * y,
                    2.0 * y * z - 2.0 * w * x,
                    1.0 - 2.0 * (x * x + y * y),
                    tz,
                ],
            ],
        }
    }

    /// `self · T(t)` — a translate, which **post**-multiplies:
    /// `m[r][3] += row_r · t`.
    #[must_use]
    pub fn translate(self, t: [f32; 3]) -> Self {
        fn row(r: [f32; 4], t: [f32; 3]) -> [f32; 4] {
            [
                r[0],
                r[1],
                r[2],
                r[3] + r[0] * t[0] + r[1] * t[1] + r[2] * t[2],
            ]
        }
        let [r0, r1, r2] = self.rows;
        Self {
            rows: [row(r0, t), row(r1, t), row(r2, t)],
        }
    }

    /// `self · S(s)` — a scale: a diagonal on the right, so column `c` is
    /// multiplied by `s[c]` and the translation column is untouched.
    ///
    /// Components are not checked here: Eden rejects bad data at the
    /// **parser** boundary — and a scale key is data [`Skeleton`] has
    /// already handed over, not a length this module is the first to read.
    #[must_use]
    pub fn scale(self, s: [f32; 3]) -> Self {
        fn row(r: [f32; 4], s: [f32; 3]) -> [f32; 4] {
            [r[0] * s[0], r[1] * s[1], r[2] * s[2], r[3]]
        }
        let [r0, r1, r2] = self.rows;
        Self {
            rows: [row(r0, s), row(r1, s), row(r2, s)],
        }
    }

    /// `M · p` for a point: the affine transform, with the implicit `w = 1`.
    #[must_use]
    pub fn transform_point(self, p: [f32; 3]) -> [f32; 3] {
        fn dot(r: [f32; 4], p: [f32; 3]) -> f32 {
            r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]
        }
        let [r0, r1, r2] = self.rows;
        [dot(r0, p), dot(r1, p), dot(r2, p)]
    }

    /// `M · d` for a direction: the 3×3 only, with the implicit `w = 0`.
    #[must_use]
    pub fn transform_direction(self, d: [f32; 3]) -> [f32; 3] {
        fn dot(r: [f32; 4], d: [f32; 3]) -> f32 {
            r[0] * d[0] + r[1] * d[1] + r[2] * d[2]
        }
        let [r0, r1, r2] = self.rows;
        [dot(r0, d), dot(r1, d), dot(r2, d)]
    }

    /// The sixteen elements of the expanded `4x4`, **column-major** — the
    /// layout a SPIR-V/GLSL `mat4` expects, so a uniform or push-constant
    /// write is a memcpy.
    ///
    /// The translation lands at indices `12, 13, 14`; a row-major array would
    /// put it at `3, 7, 11`. That is the one site a silent transpose must
    /// never happen at, which is why this conversion is offered here rather
    /// than left to each caller.
    #[must_use]
    pub fn to_col_major_array(self) -> [f32; 16] {
        let [r0, r1, r2] = self.rows;
        [
            r0[0], r1[0], r2[0], 0.0, //
            r0[1], r1[1], r2[1], 0.0, //
            r0[2], r1[2], r2[2], 0.0, //
            r0[3], r1[3], r2[3], 1.0,
        ]
    }
}

impl Default for PoseMatrix {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Mul for PoseMatrix {
    type Output = Self;

    /// `self · rhs`. In the column-vector convention this module fixed,
    /// **`rhs` applies to a point first**: `(a * b).transform_point(p)` equals
    /// `a.transform_point(b.transform_point(p))`.
    fn mul(self, rhs: Self) -> Self {
        // The implicit fourth row of `rhs` is `(0, 0, 0, 1)`, which is why the
        // translation column picks up `a`'s own translation unchanged.
        fn row(a: [f32; 4], b: [[f32; 4]; 3]) -> [f32; 4] {
            let [b0, b1, b2] = b;
            [
                a[0] * b0[0] + a[1] * b1[0] + a[2] * b2[0],
                a[0] * b0[1] + a[1] * b1[1] + a[2] * b2[1],
                a[0] * b0[2] + a[1] * b1[2] + a[2] * b2[2],
                a[0] * b0[3] + a[1] * b1[3] + a[2] * b2[3] + a[3],
            ]
        }
        let [a0, a1, a2] = self.rows;
        Self {
            rows: [row(a0, rhs.rows), row(a1, rhs.rows), row(a2, rhs.rows)],
        }
    }
}

/// One transform's three animated channels, sampled at one instant.
///
/// [`LocalSample::translation`] **is** the accumulator, seeded with the pivot
/// before any track contribution is added, which is why it already includes
/// [`LocalSample::pivot`] and why a
/// keyless transform samples to *the pivot* and not to the origin.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LocalSample {
    /// The transform record's `rest` — the rotation pivot, in model space.
    ///
    /// Kept beside the accumulator because the composition needs it twice:
    /// once as the accumulator's seed, once as the `T(−rest)` that closes the
    /// sandwich.
    pub pivot: [f32; 3],
    /// The translation accumulator: `pivot + position_track(t)`, or `pivot`
    /// when the transform has no position keys.
    pub translation: [f32; 3],
    /// The rotation, `(x, y, z, w)` with `w` last, or [`IDENTITY_ROTATION`].
    pub rotation: [f32; 4],
    /// The scale, or [`IDENTITY_SCALE`].
    pub scale: [f32; 3],
}

impl LocalSample {
    /// The sample a keyless transform produces: pivot, identity, unit scale.
    ///
    /// Its [`LocalSample::local_matrix`] is exactly the identity — the
    /// `T(rest) · I · I · T(−rest)` collapse the whole
    /// bind-pose answer rests on.
    #[must_use]
    pub fn keyless(pivot: [f32; 3]) -> Self {
        Self {
            pivot,
            translation: pivot,
            rotation: IDENTITY_ROTATION,
            scale: IDENTITY_SCALE,
        }
    }

    /// Samples one transform at `tick`, clamping at both ends of every track.
    ///
    /// `tick` is in units of 1/100000 s; the module docs say why this module
    /// takes ticks and not seconds.
    #[must_use]
    pub fn at_tick(transform: &Transform<'_>, tick: i32) -> Self {
        let pivot = transform.rest();
        let translation = sample_vec3(&transform.position(), tick).map_or(pivot, |d| {
            [pivot[0] + d[0], pivot[1] + d[1], pivot[2] + d[2]]
        });
        Self {
            pivot,
            translation,
            rotation: sample_quat(&transform.rotation(), tick).unwrap_or(IDENTITY_ROTATION),
            scale: sample_vec3(&transform.scale(), tick).unwrap_or(IDENTITY_SCALE),
        }
    }

    /// The transform's own contribution:
    /// `T(translation) · R(rotation) · S(scale) · T(−pivot)`.
    ///
    /// Composed in that order, each factor post-multiplying. The pivot is the
    /// **fixed point** of the
    /// result, which is what makes the order checkable rather than a matter of
    /// taste.
    #[must_use]
    pub fn local_matrix(&self) -> PoseMatrix {
        PoseMatrix::from_rotation_translation(self.rotation, self.translation)
            .scale(self.scale)
            .translate([-self.pivot[0], -self.pivot[1], -self.pivot[2]])
    }
}

/// What can go wrong composing a pose.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PoseError {
    /// The skeleton's hierarchy bytes do not read as a tree under the
    /// encoding [`Skeleton::hierarchy_encoding`] selects.
    ///
    /// Always a [`SkeletonError::NotAParentTree`] or
    /// [`SkeletonError::NotAPopCountWalk`] from [`Skeleton::parents`], which
    /// names the byte that contradicts the reading. **No retail skeleton takes
    /// either path**, so this is what a corrupt or hostile chunk gets, not a
    /// shape the archive contains.
    #[error("skeleton hierarchy: {0}")]
    Hierarchy(#[from] SkeletonError),

    /// [`Pose::from_samples`] was handed a number of samples that is not the
    /// skeleton's transform count.
    #[error("expected {expected} samples, one per transform, but got {found}")]
    SampleCountMismatch {
        /// The skeleton's transform count.
        expected: usize,
        /// What the caller passed.
        found: usize,
    },

    /// A transform's parent does not precede it, so its world matrix is not
    /// yet known when the forward pass reaches it.
    ///
    /// **Unreachable through this module's public constructors**, and kept
    /// rather than papered over with an identity: both of
    /// [`Skeleton::parents`]' branches yield a parent that precedes its child
    /// — the parent-index branch requires `byte[i] - 1 < i`, and the pop-count
    /// branch takes the parent off a stack of already-visited indices. This is
    /// defence in depth against that guarantee changing, and it is the honest
    /// alternative to reading an uninitialised slot.
    #[error("transform {index} names parent {parent}, which does not precede it")]
    ParentNotBeforeChild {
        /// The child transform's index.
        index: usize,
        /// The parent index it named.
        parent: usize,
    },
}

/// An evaluated pose: every transform's world matrix, and the compacted
/// palette a [`TransformId`] indexes.
///
/// **Model space.** Root transforms are composed against the identity, so
/// these are the matrices before the model's own
/// world transform is applied. A caller placing the model multiplies on the
/// **left**: `model_world * pose.matrix(id)`.
#[derive(Clone, PartialEq, Debug)]
pub struct Pose {
    world: Vec<PoseMatrix>,
    palette: Vec<PoseMatrix>,
    billboard_slots: Vec<u32>,
    billboard_transforms: usize,
    billboards_applied: bool,
}

impl Pose {
    /// The rest pose: every track sampled at its first key.
    ///
    /// **This is what a static placed object needs, and it is all it needs.**
    /// For a skeleton with no keyframes at all ([`Skeleton::is_bind_pose`])
    /// every matrix here is exactly the identity, so the geoset's vertex
    /// positions are already in the right place and the palette is a
    /// formality.
    ///
    /// For a skeleton that does have keys this is the `t = 0` output rather
    /// than an approximation of it: the key search early-outs at
    /// `time <= times[0]` and returns key `[0]` with weight `0.0`, so
    /// `rest(s) == at_tick(s, i32::MIN)` by construction — and the
    /// `the_rest_pose_is_the_earliest_tick` test asserts the two agree.
    ///
    /// # Errors
    ///
    /// [`PoseError::Hierarchy`] if the hierarchy bytes do not read as a tree.
    pub fn rest(skeleton: &Skeleton<'_>) -> Result<Self, PoseError> {
        Self::at_tick(skeleton, i32::MIN)
    }

    /// The pose at `tick`, in units of 1/100000 s, clamped at both ends of
    /// every track.
    ///
    /// # Errors
    ///
    /// [`PoseError::Hierarchy`] if the hierarchy bytes do not read as a tree.
    pub fn at_tick(skeleton: &Skeleton<'_>, tick: i32) -> Result<Self, PoseError> {
        let samples: Vec<LocalSample> = skeleton
            .transforms()
            .iter()
            .map(|t| LocalSample::at_tick(t, tick))
            .collect();
        Self::from_samples(skeleton, &samples)
    }

    /// The pose implied by a caller-supplied sample per transform.
    ///
    /// The seam an interpolator, a two-clip blend or a retargeting layer plugs
    /// into: this function owns the hierarchy walk and the bit-28 compaction
    /// and nothing else. **The samples' own [`LocalSample::pivot`] values are
    /// used**, not the skeleton's, so a caller building samples by hand is
    /// responsible for keeping them consistent with the file.
    ///
    /// # Errors
    ///
    /// [`PoseError::SampleCountMismatch`] if `samples` is not one per
    /// transform, [`PoseError::Hierarchy`] if the hierarchy bytes do not read
    /// as a tree, and [`PoseError::ParentNotBeforeChild`] if a parent does not
    /// precede its child.
    pub fn from_samples(
        skeleton: &Skeleton<'_>,
        samples: &[LocalSample],
    ) -> Result<Self, PoseError> {
        Self::compose(skeleton, samples, None, None)
    }

    /// [`Pose::from_samples`] in world space under `root`, billboards turned
    /// to `view`, as [`Pose::at_tick_viewed`] composes its own samples.
    ///
    /// # Errors
    ///
    /// As [`Pose::from_samples`].
    pub fn from_samples_viewed(
        skeleton: &Skeleton<'_>,
        samples: &[LocalSample],
        root: PoseMatrix,
        view: Option<&ViewBases>,
    ) -> Result<Self, PoseError> {
        Self::compose(skeleton, samples, Some(root), view)
    }

    /// The pose at `tick` **in world space**, under the instance placement
    /// `root`, with every billboard transform turned to `view`.
    ///
    /// The billboard bases are built in world space, so a camera-facing node
    /// can only be posed with the root included ([`super::billboard`]). Every
    /// matrix here is therefore `root · (model-space matrix)` for ordinary
    /// nodes, and for a node with bit 30/31 set (and its descendants) the
    /// substitution:
    /// `[diag(|rows of root · parent · T(acc) · R|) · B | t] · S · T(−pivot)`.
    ///
    /// `view: None` substitutes nothing — ordinary composition under `root`,
    /// with [`Pose::billboard_slots`] still naming the nodes a view would have
    /// turned.
    ///
    /// # Errors
    ///
    /// As [`Pose::at_tick`].
    pub fn at_tick_viewed(
        skeleton: &Skeleton<'_>,
        tick: i32,
        root: PoseMatrix,
        view: Option<&ViewBases>,
    ) -> Result<Self, PoseError> {
        let samples: Vec<LocalSample> = skeleton
            .transforms()
            .iter()
            .map(|t| LocalSample::at_tick(t, tick))
            .collect();
        Self::compose(skeleton, &samples, Some(root), view)
    }

    /// Whether this pose's billboard transforms were turned to a camera
    /// ([`Pose::at_tick_viewed`] with a view). When `false`, the slots in
    /// [`Pose::billboard_slots`] still carry the nodes' own rotation.
    #[must_use]
    pub fn billboards_applied(&self) -> bool {
        self.billboards_applied
    }

    /// The hierarchy walk. `root: None` composes root transforms against
    /// nothing (bit-identical to the model-space pose this module always
    /// produced); `view: None` substitutes no billboard.
    fn compose(
        skeleton: &Skeleton<'_>,
        samples: &[LocalSample],
        root: Option<PoseMatrix>,
        view: Option<&ViewBases>,
    ) -> Result<Self, PoseError> {
        let transforms = skeleton.transforms();
        if samples.len() != transforms.len() {
            return Err(PoseError::SampleCountMismatch {
                expected: transforms.len(),
                found: samples.len(),
            });
        }
        // The table decoded at parse, lent.
        let parents = skeleton.parents_ref()?;

        let mut world: Vec<PoseMatrix> = Vec::with_capacity(transforms.len());
        let mut palette: Vec<PoseMatrix> = Vec::with_capacity(transforms.len());
        let mut billboard_slots: Vec<u32> = Vec::new();
        let mut billboard_transforms: usize = 0;

        for (index, sample) in samples.iter().enumerate() {
            let transform = transforms.get(index);
            let parent = match parents.get(index).copied().flatten() {
                None => root,
                Some(p) => {
                    let p = usize::try_from(p).unwrap_or(usize::MAX);
                    let Some(&parent) = world.get(p) else {
                        return Err(PoseError::ParentNotBeforeChild { index, parent: p });
                    };
                    Some(parent)
                }
            };
            let turn = transform
                .and_then(|t| BillboardMode::from_flags(t.flags()))
                .zip(view);
            // `Mul` here is the 3x4 float compose, not integer arithmetic:
            // there is no overflow path for the lint to protect, and
            // `PoseMatrix`'s docs fix what the operator means.
            #[allow(clippy::arithmetic_side_effects)]
            let matrix = match turn {
                None => {
                    let local = sample.local_matrix();
                    parent.map_or(local, |p| p * local)
                }
                // The order: translate+rotate,
                // then the billboard block, then scale and `T(-pivot)`.
                Some((mode, bases)) => {
                    let moved =
                        PoseMatrix::from_rotation_translation(sample.rotation, sample.translation);
                    let moved = parent.map_or(moved, |p| p * moved);
                    PoseMatrix {
                        rows: billboard::substitute(moved.rows, mode, bases),
                    }
                    .scale(sample.scale)
                    .translate([
                        -sample.pivot[0],
                        -sample.pivot[1],
                        -sample.pivot[2],
                    ])
                }
            };
            world.push(matrix);

            // The palette slot is the running count of transforms with bit 28
            // clear.
            let billboard = transform.is_some_and(Transform::is_billboard);
            if billboard {
                billboard_transforms = billboard_transforms.saturating_add(1);
            }
            if !transform.is_some_and(Transform::is_ancestor_only) {
                if billboard {
                    billboard_slots.push(u32::try_from(palette.len()).unwrap_or(u32::MAX));
                }
                palette.push(matrix);
            }
        }

        Ok(Self {
            world,
            palette,
            billboard_slots,
            billboard_transforms,
            billboards_applied: view.is_some() && billboard_transforms > 0,
        })
    }

    /// Every transform's world matrix, indexed by **transform index** —
    /// ancestor-only transforms included.
    ///
    /// Use this when you need a bone the palette skips, such as a pure
    /// ancestor or a node an action point hangs off. For anything a geoset
    /// names use [`Pose::matrix`]: a [`TransformId`] is not an index into this
    /// array.
    #[must_use]
    pub fn world_matrices(&self) -> &[PoseMatrix] {
        &self.world
    }

    /// The compacted palette: one matrix per transform with bit 28 clear, in
    /// transform order.
    ///
    /// This is the array a [`TransformId`] indexes and the array a renderer
    /// uploads. Its length is [`Skeleton::palette_len`].
    #[must_use]
    pub fn palette(&self) -> &[PoseMatrix] {
        &self.palette
    }

    /// The matrix a geoset's [`TransformId`] names, or `None` when the id is
    /// past the end of the palette.
    ///
    /// A `None` here is a real signal, not a missing default: it means the
    /// geometry chunk references a palette slot the skeleton chunk does not
    /// produce, which is either the wrong skeleton for this model or a wrong
    /// bit-28 compaction. `tests/real_model_pose.rs` checks it across the
    /// retail archive.
    #[must_use]
    pub fn matrix(&self, id: TransformId) -> Option<PoseMatrix> {
        let index = usize::try_from(id.0).ok()?;
        self.palette.get(index).copied()
    }

    /// Palette slots whose transform sets a billboard bit, and whose matrix a
    /// view therefore **replaces** with a camera-derived basis.
    ///
    /// Empty for almost every model. A caller that renders a pose with a
    /// non-empty list and does not substitute is drawing those nodes with the
    /// wrong rotation; the module docs say why the substitution cannot happen
    /// here.
    #[must_use]
    pub fn billboard_slots(&self) -> &[u32] {
        &self.billboard_slots
    }

    /// How many *transforms* set a billboard bit, which is at least the length
    /// of [`Pose::billboard_slots`].
    ///
    /// The two differ exactly when a billboarded transform is also
    /// ancestor-only: it has no slot to substitute, and its effect reaches
    /// geometry only through its descendants, so a slot-level substitution
    /// cannot express it. When this exceeds `billboard_slots().len()`, a
    /// correct render needs the substitution during composition rather than
    /// afterwards.
    #[must_use]
    pub fn billboard_count(&self) -> usize {
        self.billboard_transforms
    }
}

/// Sequence flag `0x1` — begin at [`Sequence::end`] instead of
/// [`Sequence::start`].
///
/// Paired with the backward wrap in [`SequencePlayback::advance`] it is reverse
/// playback, which is supported by construction.
pub const SEQUENCE_FLAG_START_AT_END: u32 = 0x1;

/// Sequence flag `0x2` — install without a cross-fade.
///
/// The outgoing clip is not faded out. **Not acted on here** — this module
/// evaluates one clip, and the cross-fade is the caller's.
pub const SEQUENCE_FLAG_NO_CROSSFADE: u32 = 0x2;

/// Sequence flag `0x4` — one-shot: clamp at [`Sequence::end`] rather than
/// looping.
///
/// This bit is authored **per animation state** and not per sequence — which is why it is a
/// parameter here and is never derived from a [`Sequence`].
pub const SEQUENCE_FLAG_ONE_SHOT: u32 = 0x4;

/// Sequence flag `0x8` — frozen: time does not advance at all.
///
/// Authored per animation state,
/// like [`SEQUENCE_FLAG_ONE_SHOT`].
pub const SEQUENCE_FLAG_FROZEN: u32 = 0x8;

/// A sequence being played: the current time, and the rule for advancing it.
///
/// This is the join between a `sequence_index` and a tick
/// [`Pose::at_tick`] can take. It is the whole sequence clock — everything
/// above it, and the cross-fade below it, is somebody else's.
///
/// # It decides nothing; the flags do
///
/// Loop-versus-clamp is **not** a property of the sequence. It arrives beside
/// the index, so every method here takes `flags` as an argument and nothing in
/// this module reads them off a [`Sequence`]. A window says *which keys*; the
/// flags say what happens at the end of it.
///
/// # What it does not do
///
/// **It advances one clip.** A blend with an outgoing clip needs a weight this
/// module does not produce. See
/// [`Pose::from_samples`] for where a blend would attach.
///
/// **It does not follow [`Sequence::animation_file`].** A non-zero value there
/// means the keys live in another `.dat` file that Eden does not load, and
/// [`SequencePlayback::start`] refuses such a sequence rather than evaluating
/// the wrong tracks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SequencePlayback {
    time: i32,
    start: i32,
    end: i32,
    loop_point: i32,
}

impl SequencePlayback {
    /// Begins playing `sequence`, at its start — or at its end under
    /// [`SEQUENCE_FLAG_START_AT_END`].
    ///
    /// Returns `None` for a sequence this module cannot honestly play: one
    /// whose keys live in another animation file
    /// ([`Sequence::is_local`]), one whose window is empty, or one whose
    /// `loop_point` falls outside `[start, end]`. Each of those is an input
    /// the archive can contain and each would otherwise produce a plausible
    /// wrong answer rather than a failure — `real_model_sequences.rs` counts
    /// all three.
    #[must_use]
    pub fn start(sequence: &Sequence, flags: u32) -> Option<Self> {
        if !sequence.is_local() {
            return None;
        }
        Self::start_additional(sequence, flags)
    }

    /// A local one-frame sequence (`start == end`), which [`Self::start`]
    /// refuses, held at its one tick (the
    /// arrow's flight sequence; a prop's held state). [`Self::advance`]
    /// keeps it there (its zero span pins the time to `end`). `None` for any
    /// other sequence.
    #[must_use]
    pub fn hold(sequence: &Sequence) -> Option<Self> {
        if !sequence.is_local() || !sequence.is_empty() {
            return None;
        }
        let at = sequence.start();
        Some(Self {
            time: at,
            start: at,
            end: at,
            loop_point: at,
        })
    }

    /// [`Self::start`] for a sequence whose keys live in an additional
    /// animation file **the caller holds and poses with**: the window and loop
    /// checks stand, the locality one does not. The clock is the same window's.
    #[must_use]
    pub fn start_additional(sequence: &Sequence, flags: u32) -> Option<Self> {
        if sequence.is_empty() {
            return None;
        }
        let (start, end) = (sequence.start(), sequence.end());
        if end < start {
            return None;
        }
        let loop_point = sequence.loop_point();
        if loop_point < start || loop_point >= end {
            return None;
        }
        let time = if flags & SEQUENCE_FLAG_START_AT_END == 0 {
            start
        } else {
            end
        };
        Some(Self {
            time,
            start,
            end,
            loop_point,
        })
    }

    /// The window, `(start, end)` ticks (a deformer's time is placed in it).
    #[must_use]
    pub fn window(&self) -> (i32, i32) {
        (self.start, self.end)
    }

    /// The time set to `tick` as it stands, with no wrap (a deformer's clock).
    pub fn set_tick(&mut self, tick: i32) {
        self.time = tick;
    }

    /// The loop point, where a looping clip wraps back to
    /// (`[start, loop_point)` is the intro, [`SequencePlayback::advance`]).
    #[must_use]
    pub const fn loop_point(&self) -> i32 {
        self.loop_point
    }

    /// The same window with its clock at `tick`, clamped into
    /// `[start, end]` (the explorer's frozen prop, Eden's own).
    #[must_use]
    pub const fn at_time(self, tick: i32) -> Self {
        let time = if tick < self.start {
            self.start
        } else if tick > self.end {
            self.end
        } else {
            tick
        };
        Self { time, ..self }
    }

    /// The current tick, ready for [`Pose::at_tick`].
    ///
    /// It is a time on the model's **global** key timeline, not an offset into
    /// the window — which is what makes the hand-off to [`Pose::at_tick`] a
    /// plain pass-through rather than a conversion.
    #[must_use]
    pub fn tick(&self) -> i32 {
        self.time
    }

    /// Advances by `dt` ticks and reports whether a one-shot has finished.
    ///
    /// The rules:
    ///
    /// * [`SEQUENCE_FLAG_FROZEN`] returns without advancing.
    /// * Inside `[start, end)` the time simply moves.
    /// * [`SEQUENCE_FLAG_ONE_SHOT`] clamps to `end` and reports finished.
    /// * Otherwise it wraps into `[loop_point, end)`: forwards
    ///   `t = loop_point + (t - loop_point) % span`, backwards
    ///   `t = end - (end - t) % span`. **Both are relative to `loop_point`**,
    ///   so `[start, loop_point)` is an intro that plays once and is never
    ///   returned to.
    ///
    /// A negative `dt` is supported and wraps by the second rule, so reverse
    /// playback works by construction rather than by special-casing. There is
    /// no ping-pong.
    pub fn advance(&mut self, dt: i32, flags: u32) -> bool {
        if flags & SEQUENCE_FLAG_FROZEN != 0 {
            return false;
        }
        self.time = self.time.saturating_add(dt);
        if self.time < self.end && self.time >= self.start {
            return false;
        }
        if flags & SEQUENCE_FLAG_ONE_SHOT != 0 {
            self.time = self.end;
            return true;
        }
        // `span > 0` is guaranteed by `SequencePlayback::start`, which refuses
        // a `loop_point` at or past `end`.
        let span = i64::from(self.end).saturating_sub(i64::from(self.loop_point));
        if span <= 0 {
            self.time = self.end;
            return true;
        }
        // `i64` throughout so the differences cannot wrap: `end` and
        // `loop_point` can sit at opposite ends of the `i32` range, and a
        // wrapped difference is a silently wrong time rather than a failure.
        //
        // `rem_euclid` rather than `%`: both dividends are positive here -- the
        // forward branch has `t >= end > loop_point` and the backward branch
        // has `t < start <= loop_point < end` -- and the two agree on positive
        // operands. It is chosen so that a future change which broke that
        // positivity would still land inside the window instead of producing a
        // negative time.
        let t = i64::from(self.time);
        let (end, loop_point) = (i64::from(self.end), i64::from(self.loop_point));
        let wrapped = if t >= end {
            loop_point.saturating_add(t.saturating_sub(loop_point).rem_euclid(span))
        } else {
            end.saturating_sub(end.saturating_sub(t).rem_euclid(span))
        };
        self.time = i32::try_from(wrapped).unwrap_or(self.end);
        false
    }
}

impl Pose {
    /// The pose at a sequence's current time.
    ///
    /// Exactly [`Pose::at_tick`] at [`SequencePlayback::tick`]; it exists so
    /// the hand-off has a name and a doc comment rather than being a bare
    /// `at_tick(p.tick())` at every call site.
    ///
    /// # Errors
    ///
    /// [`PoseError::Hierarchy`] if the hierarchy bytes do not read as a tree.
    pub fn at_sequence(
        skeleton: &Skeleton<'_>,
        playback: &SequencePlayback,
    ) -> Result<Self, PoseError> {
        Self::at_tick(skeleton, playback.tick())
    }

    /// [`Pose::at_tick_viewed`] at [`SequencePlayback::tick`]: the world-space
    /// pose of one placed instance, billboards turned to `view`.
    ///
    /// # Errors
    ///
    /// As [`Pose::at_tick`].
    pub fn at_sequence_viewed(
        skeleton: &Skeleton<'_>,
        playback: &SequencePlayback,
        root: PoseMatrix,
        view: Option<&ViewBases>,
    ) -> Result<Self, PoseError> {
        Self::at_tick_viewed(skeleton, playback.tick(), root, view)
    }
}

/// The sequence index a placed map prop plays until the server says
/// otherwise: index 0. An
/// unset one resolves there too, to the table's first row.
pub const PROP_DEFAULT_SEQUENCE: u32 = 0;

/// The sequence flags a placed map prop plays with: `0`, i.e. looping,
/// starting at the window's start. Pass it to [`SequencePlayback::advance`]
/// as well — loop-versus-clamp is decided there, not at the start.
///
/// Assumed: only a server message writes them.
pub const PROP_DEFAULT_FLAGS: u32 = 0;

impl SequencePlayback {
    /// The clip a placed map prop plays: [`PROP_DEFAULT_SEQUENCE`] under
    /// [`PROP_DEFAULT_FLAGS`] — from its start, **looping**, with its
    /// `loopOffset` intro. `None` for a model with no playable sequence 0,
    /// which then holds its rest pose.
    #[must_use]
    pub fn default_for_prop(skeleton: &Skeleton<'_>) -> Option<Self> {
        Self::start(
            skeleton.sequence(PROP_DEFAULT_SEQUENCE)?,
            PROP_DEFAULT_FLAGS,
        )
    }
}

/// Which two keys bracket `tick`, and how far between them it falls.
///
/// Returns `None` for an empty track, which is the caller's signal to use the
/// channel default. Outside the key range both indices are the clamped end and
/// the weight is `0.0` (clamp on both ends; looping is
/// the caller's).
///
/// **Equal adjacent times cannot reach the weight, and that is a property of
/// the search rather than of the data.** Key times are not strictly increasing
/// in the retail archive ([`Skeleton::check_key_times`]), so a zero denominator
/// is the obvious hazard. It is unreachable here: the two clamps establish
/// `times[lo]
/// <= tick < times[hi]` before the loop and every step preserves it, so the
/// selected pair always has `times[lo] < times[hi]`, whatever order the times
/// are in.
///
/// **The `span <= 0` branch below is therefore dead, and it is kept
/// knowingly.** A repeated time is benign under any bracket that takes the
/// leftmost containing interval, because the interval *ending* at the repeat
/// claims the tick first. The branch survives as defence against a later change
/// to the clamps, and
/// `a_repeated_key_time_selects_a_bracket_with_a_positive_span` pins the
/// invariant that makes it unnecessary.
fn bracket<const N: usize>(track: &KeyTrack<'_, N>, tick: i32) -> Option<(u16, u16, f32)> {
    let count = track.len();
    if count == 0 {
        return None;
    }
    let last = count.saturating_sub(1);
    if tick <= track.time(0)? {
        return Some((0, 0, 0.0));
    }
    if tick >= track.time(last)? {
        return Some((last, last, 0.0));
    }

    // `times[0] < tick < times[last]`, so a bracket exists. Loop invariant:
    // `times[lo] <= tick < times[hi]`.
    let mut lo: u16 = 0;
    let mut hi: u16 = last;
    while hi.saturating_sub(lo) > 1 {
        let mid = u16::midpoint(lo, hi);
        if track.time(mid).unwrap_or(i32::MAX) <= tick {
            lo = mid;
        } else {
            hi = mid;
        }
    }

    let t0 = track.time(lo)?;
    let t1 = track.time(hi)?;
    // `i64` because `t1 - t0` overflows `i32` for times at opposite ends of
    // the range, and a wrapped span is a silently wrong weight.
    let span = i64::from(t1).saturating_sub(i64::from(t0));
    let into = i64::from(tick).saturating_sub(i64::from(t0));
    // The casts lose precision beyond 2^24 ticks (168 s of animation) and that
    // is intended: rendering transforms are on the
    // tolerance-permitted side.
    //
    // `span <= 0` is unreachable -- see this function's docs -- and is kept as
    // defence in depth rather than because a retail track reaches it.
    #[allow(clippy::cast_precision_loss)]
    let weight = if span <= 0 {
        0.0
    } else {
        (into as f32) / (span as f32)
    };
    Some((lo, hi, weight))
}

/// Componentwise LERP between the two bracketing keys, or `None` for an empty
/// track.
fn sample_vec3(track: &KeyTrack<'_, 3>, tick: i32) -> Option<[f32; 3]> {
    let (a, b, w) = bracket(track, tick)?;
    let [ax, ay, az] = track.value(a)?;
    let [bx, by, bz] = track.value(b)?;
    Some([
        (1.0 - w) * ax + w * bx,
        (1.0 - w) * ay + w * by,
        (1.0 - w) * az + w * bz,
    ])
}

/// NLERP with a shortest-arc flip between the two bracketing keys, or `None`
/// for an empty track.
fn sample_quat(track: &KeyTrack<'_, 4>, tick: i32) -> Option<[f32; 4]> {
    let (a, b, w) = bracket(track, tick)?;
    Some(nlerp_shortest(track.value(a)?, track.value(b)?, w))
}

/// NLERP `a` toward `b`, negating `b` first when the two point away from each
/// other so the blend takes the shorter arc.
///
/// Assumed: never SLERP. Public because it is the one piece of this module a
/// two-clip blend would also need, and because a test that cannot reach it
/// cannot pin the flip.
///
/// **`w` here is a key-to-key weight inside one track, and it is not the
/// cross-fade weight.** The trailing `float` on the character's animation set is a
/// requested **duration** that becomes a rate multiplier, and feeding it — or
/// anything derived from it — in here would silently turn a playback speed into a
/// rotation blend. Where the two-key interpolation's cross-fade `w` comes from is
/// not known.
#[must_use]
pub fn nlerp_shortest(a: [f32; 4], b: [f32; 4], w: f32) -> [f32; 4] {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    let s = if dot < 0.0 { -1.0 } else { 1.0 };
    normalise_quaternion([
        (1.0 - w) * a[0] + w * s * b[0],
        (1.0 - w) * a[1] + w * s * b[1],
        (1.0 - w) * a[2] + w * s * b[2],
        (1.0 - w) * a[3] + w * s * b[3],
    ])
}

/// The quaternion normalisation.
///
/// Inside [`NORMALISE_GUARD`] the reciprocal square root is the polynomial `e =
/// 3 - n; e * (12 - n*e*e) / 16`, which is exactly `1` at `n = 1`; outside it,
/// an exact `1.0 / sqrt(n)`. A plain `1/sqrt` throughout would differ in the
/// last ulp only.
///
/// A non-positive or non-finite magnitude returns [`IDENTITY_ROTATION`] rather
/// than infinities. That cannot arise from blending two unit quaternions after
/// the shortest-arc flip, but it can arise from a malformed chunk, and an
/// identity rotation is the one answer that cannot make a model vanish.
#[must_use]
pub fn normalise_quaternion(q: [f32; 4]) -> [f32; 4] {
    let n = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    if !n.is_finite() || n <= 0.0 {
        return IDENTITY_ROTATION;
    }
    let (low, high) = NORMALISE_GUARD;
    let s = if n < low || n > high {
        1.0 / n.sqrt()
    } else {
        let e = 3.0 - n;
        e * (12.0 - n * e * e) * 0.0625
    };
    [q[0] * s, q[1] * s, q[2] * s, q[3] * s]
}

#[cfg(test)]
mod tests;
