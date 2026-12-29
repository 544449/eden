//! The camera and the projection: **the one conversion in Eden**, and its
//! tests.
//!
//! Eden performs exactly one coordinate conversion —
//! Game world space to Vulkan clip space — and that it lives here, in the crate
//! that owns the target. This module is the whole of it.
//!
//! # It is realised by `projection · view`, and there is NO basis matrix
//!
//! `eden_math::look_at` takes `up` as a **parameter**, so handing it the game's
//! `(0, 0, −1)` puts the game's up along view `+Y`. **The frame change and the view
//! rotation are one object, not two composed ones.**
//!
//! **And `(x, y, z) → (x, −z, y)` is not a fixed matrix at all** — it is the
//! *value* of the view map for **one camera pose**, measured against the
//! shipped `look_at`: a level camera looking north reproduces it exactly, a
//! level camera looking **east** gives a different map, and a tilted camera
//! does not send world up to view `+Y` at all. What survives across poses is
//! a **sign**, not a matrix, which is why the assertion below tests a sign.
//! **So there is nothing to construct, and constructing it is the defect.**
//!
//! There is no basis-change matrix anywhere in Eden and there must not be
//! one: applying that map *as well*, for the pose it happens to describe,
//! composes to `(x, −y, −z)` — upside down
//! and facing away, `det = +1`, and green on every proportion assertion a
//! silhouette can carry, because an inverted standing humanoid has the same
//! outline. It also cancels against a wrong NDC-Y flip, so two wrong
//! conventions produce a correct picture and neither is ever found.
//!
//! [`game_world_up_maps_to_negative_clip_y_as_a_direction`] is the assertion
//! that catches it, and it is the reason that test uses a **direction**
//! (`w = 0`) rather than a point: neither matrix's own tests can see a double
//! flip, because each matrix is correct in both worlds.
//!
//! [`game_world_up_maps_to_negative_clip_y_as_a_direction`]: #
//!
//! # What the projection carries, and what it does not
//!
//! Exactly two things: the clip-space `y` direction (Vulkan's NDC `+Y` is
//! **down**, so the `y` row is negated once, here) and the `0..=1` depth
//! range. It owes nothing to the game's up axis — that datum arrived through
//! `look_at`'s `up` argument and is already spent.
//!
//! **The view direction is `+Z`.** `look_at` maps `target − eye` to view `+Z`,
//! so the perspective row is `(0, 0, 1, 0)` and `w = +z_view`. A projection
//! written for a `−Z` view direction puts the entire scene behind the camera,
//! and the symptom is an **empty frame** rather than a wrong one — which reads
//! as *"nothing decoded"* and sends the reader into the parser.
//!
//! # Every frustum number is a parameter
//!
//! No FOV, near or far is a constant in this module. [`frame_bounding_box`]
//! derives its planes from the box, not from the client's.
//!
//! # Why this is its own module
//!
//! It is pure `f32` arithmetic and needs no Vulkan device, so its tests run in
//! CI on every push. Everything in [`crate::mesh`] needs a device and is
//! behind the skip gate — and being the one conversion makes this the single
//! highest-consequence function in the 3D path, so it is the one that must run
//! everywhere.

use eden_math::v3::cross;
use eden_math::{Mat4, Vec3, look_at};

/// Why a camera or projection could not be built.
///
/// Every variant means the arguments do not describe a camera. Returning them
/// is what keeps a `NaN` matrix out of a vertex shader, where the symptom
/// would be an empty frame with no diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ProjectionError {
    /// A frustum argument is not finite, is not positive, or `near >= far`.
    ///
    /// `what` names the argument, not the caller.
    #[error("the frustum argument `{what}` is not usable")]
    Frustum {
        /// Which argument: `"fov_y_radians"`, `"aspect"`, `"near"` or
        /// `"far"`.
        what: &'static str,
    },
    /// `eye` and `target` coincide, or `up` is parallel to the view
    /// direction. Reported by `eden_math::look_at`.
    #[error("eye, target and up do not describe a view")]
    NoView,
    /// The eye axis is not perpendicular to `up`.
    ///
    /// Refused rather than accepted because a camera looking down the up axis
    /// makes a correctly decoded standing figure **wider than tall** on
    /// screen, which would redden a silhouette assertion on a correct decode.
    #[error("the eye axis is not perpendicular to `up` (|cos| = {cosine})")]
    EyeAxisNotPerpendicular {
        /// `|dot(normalize(axis), normalize(up))|`, for the diagnostic.
        cosine: f32,
    },
    /// The bounding box is empty, not finite, or `min` is not below `max`.
    #[error("the bounding box does not describe a subject to frame")]
    EmptyBoundingBox,
}

/// A view and a projection, already multiplied.
///
/// Built by [`camera`] or [`frame_bounding_box`]. It carries the derived
/// frustum beside the matrix because a picture harness has to report how it
/// framed the subject — a number that says *"the camera was here"* is what
/// turns a wrong picture into a bisectable one.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    view_projection: Mat4,
    /// `look_at`'s view matrix alone: the left-handed camera space the game's
    /// generated texcoords are computed in.
    view: Mat4,
    eye: [f32; 3],
    target: [f32; 3],
    near: f32,
    far: f32,
}

impl Camera {
    /// `projection · view`: game world space to Vulkan clip space.
    #[must_use]
    pub fn view_projection(&self) -> Mat4 {
        self.view_projection
    }

    /// The view matrix's three rows (right, up, forward; `w` = the eye
    /// offset): world -> camera space is `(dot(r.xyz, p) + r.w)` per row.
    #[must_use]
    pub fn view_rows(&self) -> [[f32; 4]; 3] {
        let c = self.view.cols;
        let row = |i: usize| {
            [
                c[0].get(i).copied().unwrap_or(0.0),
                c[1].get(i).copied().unwrap_or(0.0),
                c[2].get(i).copied().unwrap_or(0.0),
                c[3].get(i).copied().unwrap_or(0.0),
            ]
        };
        [row(0), row(1), row(2)]
    }

    /// The sixteen elements a `mat4` push constant expects, column-major.
    #[must_use]
    pub fn to_col_major_array(&self) -> [f32; 16] {
        self.view_projection.to_col_major_array()
    }

    /// Where the camera is, in game world space.
    #[must_use]
    pub fn eye(&self) -> [f32; 3] {
        self.eye
    }

    /// What it is aimed at, in game world space.
    #[must_use]
    pub fn target(&self) -> [f32; 3] {
        self.target
    }

    /// The near and far plane distances actually used.
    #[must_use]
    pub fn near_far(&self) -> [f32; 2] {
        [self.near, self.far]
    }

    /// This camera with its near plane replaced by the world plane
    /// `plane` (`a·x + b·y + c·z + d >= 0` is kept), Lengyel's oblique near
    /// plane, for the water reflection's clip plane `{0, 0, -1, sea + 1}`: the
    /// projection's depth row becomes `k · plane`, so every draw through this
    /// camera clips there without a shader change; `w` (the view depth the
    /// fog reads) is untouched.
    ///
    /// Closed form (no general inverse, `PickView`'s rule): the view is
    /// rigid, so the plane in view space is `(R·n, d − (R·n)·t)` from
    /// [`Camera::view_rows`]; the projection's focal terms are the lengths of
    /// the view-projection's first two rows' `xyz` (`focal/aspect · right`,
    /// `−focal · up`). `k` maps the far clip corner on the plane's side,
    /// view-space `(sx·aspect/focal, sy/focal, 1, 1/far)`, to depth 1.
    /// `None` when the eye is not behind the plane or the frustum is
    /// degenerate (the caller keeps the unclipped camera).
    #[must_use]
    pub fn with_clip_plane(&self, plane: [f32; 4]) -> Option<Self> {
        let [n0, n1, n2, d] = plane;
        let rows = self.view_rows();
        let rn = rows.map(|r| r[0] * n0 + r[1] * n1 + r[2] * n2);
        let dv = d - (rn[0] * rows[0][3] + rn[1] * rows[1][3] + rn[2] * rows[2][3]);
        // The eye (view-space origin) must be on the clipped side.
        // NaN fails too, as `!(dv < 0.0)` did.
        if dv.partial_cmp(&0.0) != Some(std::cmp::Ordering::Less) {
            return None;
        }
        let c = self.view_projection.cols;
        let at = |k: usize, r: usize| c.get(k).and_then(|col| col.get(r)).copied().unwrap_or(0.0);
        let row_len = |r: usize| (at(0, r).powi(2) + at(1, r).powi(2) + at(2, r).powi(2)).sqrt();
        let (fx, fy) = (row_len(0), row_len(1));
        if !(fx > 0.0 && fy > 0.0 && self.far > 0.0) {
            return None;
        }
        let q = [
            rn[0].signum() / fx,
            rn[1].signum() / fy,
            1.0,
            1.0 / self.far,
        ];
        let dot = rn[0] * q[0] + rn[1] * q[1] + rn[2] * q[2] + dv * q[3];
        if !(dot.is_finite() && dot.abs() > f32::EPSILON) {
            return None;
        }
        let k = 1.0 / dot;
        let mut view_projection = self.view_projection;
        for (col, value) in view_projection.cols.iter_mut().zip(plane) {
            col[2] = k * value;
        }
        view_projection
            .cols
            .iter()
            .flatten()
            .all(|v| v.is_finite())
            .then_some(Self {
                view_projection,
                ..*self
            })
    }
}

/// The client's far plane: **48,000 world units**.
///
/// **It is a constant and it does not move.** Fog does not shorten the far
/// plane: the client's far plane stays at 48,000, and the environment's view
/// distance shrinks the **prop keep-radius** instead. **So nothing may ever
/// drive this from fog** — a far plane clamped to `[4000, 48000]` from fog
/// diverges from the client.
///
/// Assumed: every world draw takes the game view's value.
pub const CLIENT_Z_FAR: f32 = 48_000.0;

/// The near plane: **`48000 / 1024`. Eden's choice, not the client's near
/// plane.** Vulkan requires one; see [`perspective_typed`] for how Eden's depth
/// differs from the client's.
///
/// # What depends on the number: precision, and nothing else
///
/// `far/near` is `1024`, so the depth buffer resolves the whole map. What it
/// replaces is [`crate::controls::Orbit::near_far_containing`]'s
/// `distance · 1e−3` floor — a fraction of **camera distance**, which reached
/// ratios of 35,860 at a distance of 416 and 14,497,425 at the dolly limit.
/// That made water and props wiggle and clip where they meet the terrain: a
/// fitted near plane makes depth resolution a function
/// of where the camera is standing, so the artefact moves when the camera does.
pub const CLIENT_Z_NEAR: f32 = CLIENT_Z_FAR / 1024.0;

/// The near/far pair every pass drawing the game world must be given.
///
/// **A pair rather than two constants read at two call sites**, because the
/// terrain pass and the prop pass must get the *same* one: two frusta over one
/// depth attachment makes props sink into the ground over a band of camera
/// distances.
pub const CLIENT_NEAR_FAR: [f32; 2] = [CLIENT_Z_NEAR, CLIENT_Z_FAR];

/// How a field of view and an aspect ratio become the frustum's half-extents,
/// as in the client.
///
/// # The game's projection
///
/// The **far-plane half-extents** are:
///
/// ```text
/// h = zFar * tan(fov / 2) / k        w = aspect * h
///
///   k = sqrt(min(aspect, 16/9)^2 + 1)   for FitDiagonal
///   k = aspect                          for FitWidth
///   k = 1                               for FitHeight
/// ```
///
/// A Vulkan projection wants the reciprocal of those as focal lengths, so `k`
/// enters this module as a **multiplier on the vertical focal length** and
/// nothing else changes. That equivalence is asserted rather than asserted-to:
/// see `the_projection_reproduces_the_clients_far_plane_half_extents`.
///
/// # Which one the game actually runs
///
/// Ordinary play (no `-oldfov` switch, no cutscene) runs
/// [`FitHeight`](Self::FitHeight), otherwise the game view takes
/// [`FitDiagonal`](Self::FitDiagonal). The angle is the options slider,
/// converted from a 4:3 diagonal before this mapping sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PerspectiveType {
    /// `k = sqrt(min(aspect, 16/9)² + 1)`.
    ///
    /// **It clamps the aspect ratio at 16:9**, so beyond that the frustum stops
    /// widening. An ultrawide display gains field of view under
    /// [`FitHeight`](Self::FitHeight) and gains none here.
    FitDiagonal,
    /// `k = aspect`. The game never uses it.
    FitWidth,
    /// `k = 1`: the vertical field of view is the parameter and the horizontal
    /// follows the aspect ratio. The ordinary gameplay path.
    ///
    /// **This is the shape Eden already had**, which is why the picture has
    /// looked acceptable — see [`perspective`]'s note on how that happened.
    #[default]
    FitHeight,
}

impl PerspectiveType {
    /// The divisor `k` above, for an aspect ratio.
    ///
    /// Returns `None` for an aspect that does not give a finite positive `k`.
    #[must_use]
    pub fn focal_scale(self, aspect: f32) -> Option<f32> {
        if !aspect.is_finite() || aspect <= 0.0 {
            return None;
        }
        let k = match self {
            // `min(aspect, 16/9)`, the client's 1.777778.
            Self::FitDiagonal => {
                let clamped = aspect.min(16.0 / 9.0);
                (clamped * clamped + 1.0).sqrt()
            }
            Self::FitWidth => aspect,
            Self::FitHeight => 1.0,
        };
        (k.is_finite() && k > 0.0).then_some(k)
    }
}

/// The Vulkan clip-space projection at the client's default
/// [`PerspectiveType::FitHeight`].
///
/// **Kept as the plain entry point because it is not a simplification**: the
/// game runs `FitHeight`, so this *is* the client's mapping for ordinary play.
/// [`perspective_typed`] is the general form.
///
/// # Errors
///
/// [`ProjectionError::Frustum`] for a non-finite or non-positive argument, or
/// `near >= far`.
pub fn perspective(
    fov_y_radians: f32,
    aspect: f32,
    near: f32,
    far: f32,
) -> Result<Mat4, ProjectionError> {
    perspective_typed(fov_y_radians, aspect, near, far, PerspectiveType::FitHeight)
}

/// The Vulkan clip-space projection, paired with `eden_math::look_at`.
///
/// Depth maps `near → 0` and `far → 1`; the `y` row is negated for Vulkan's
/// NDC; the perspective row is `(0, 0, 1, 0)`, which is what pairs with
/// `look_at`'s `+Z` view direction.
///
/// **No reversed-Z**: it is three coordinated changes (swapped near/far,
/// `GREATER`, clear `0.0`), each invisible when wrong on its own.
///
/// # Depth
///
/// Eden uses a standard near/far divide, with the planes supplied by the
/// caller. The **x and y mapping is exact** ([`PerspectiveType`]); it decides
/// where a vertex lands on screen. Depth is a matter of *precision*: keeping
/// the far/near ratio small (`1024` for the world) is what holds it.
///
/// # Errors
///
/// [`ProjectionError::Frustum`] for a non-finite or non-positive argument, or
/// `near >= far`.
pub fn perspective_typed(
    fov_y_radians: f32,
    aspect: f32,
    near: f32,
    far: f32,
    perspective_type: PerspectiveType,
) -> Result<Mat4, ProjectionError> {
    for (what, value) in [
        ("fov_y_radians", fov_y_radians),
        ("aspect", aspect),
        ("near", near),
        ("far", far),
    ] {
        if !value.is_finite() || value <= 0.0 {
            return Err(ProjectionError::Frustum { what });
        }
    }
    if fov_y_radians >= std::f32::consts::PI {
        return Err(ProjectionError::Frustum {
            what: "fov_y_radians",
        });
    }
    if near >= far {
        return Err(ProjectionError::Frustum { what: "near" });
    }

    // `k` divides the far-plane half-height, so it MULTIPLIES the focal length
    // here — the focal length being that half-extent's reciprocal.
    // `FitHeight` gives `k = 1`.
    let scale = perspective_type
        .focal_scale(aspect)
        .ok_or(ProjectionError::Frustum { what: "aspect" })?;
    let focal = scale / (fov_y_radians / 2.0).tan();
    let depth = far - near;
    if !focal.is_finite() || depth <= 0.0 {
        return Err(ProjectionError::Frustum {
            what: "fov_y_radians",
        });
    }

    Ok(Mat4 {
        cols: [
            [focal / aspect, 0.0, 0.0, 0.0],
            // The Y negation, once, here. Vulkan's NDC `+Y` is down and view
            // space is `+Y` up, so exactly one flip is owed and this is it.
            // The shaders perform none, so no future shader can inherit half
            // a convention.
            [0.0, -focal, 0.0, 0.0],
            [0.0, 0.0, far / depth, 1.0],
            [0.0, 0.0, -(near * far) / depth, 0.0],
        ],
    })
}

/// A camera from primitives — **every parameter is an `[f32; 3]` or an `f32`**.
///
/// The composition root supplies `up = (0, 0, −1)` as *data about the game's world*
/// so no caller needs an `eden-math` edge to name a vector
/// type. The conversion to `eden-math`'s types happens on the inside, where
/// the one conversion already lives.
///
/// # Errors
///
/// [`ProjectionError::NoView`] if `eye`, `target` and `up` do not describe a
/// view; [`ProjectionError::Frustum`] for an unusable frustum.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "`Mat4 * Mat4` is sixteen f32 dot products; the lint's subject is               integer overflow and there is no integer arithmetic here"
)]
pub fn camera(
    eye: [f32; 3],
    target: [f32; 3],
    up: [f32; 3],
    fov_y_radians: f32,
    aspect: f32,
    near: f32,
    far: f32,
) -> Result<Camera, ProjectionError> {
    let view = look_at(vec3(eye), vec3(target), vec3(up)).map_err(|_| ProjectionError::NoView)?;
    let projection = perspective(fov_y_radians, aspect, near, far)?;
    Ok(Camera {
        // Game world -> clip, in one product. The view half carries the game's up
        // datum; the projection half carries Vulkan's two conventions. There
        // is no third matrix.
        view_projection: projection * view,
        view,
        eye,
        target,
        near,
        far,
    })
}

/// How far back a camera must sit to frame a sphere of `radius` at
/// `fov_y_radians`, **with the 20 % margin** — `radius / tan(fov/2) * 1.2`.
///
/// This is the one copy of that derivation. [`frame_bounding_box`] calls it and
/// so does [`crate::controls::Orbit::framing`], which is the reason it is a
/// function rather than three lines inlined twice: the margin is a number a
/// reader would otherwise find in two places and change in one.
///
/// The margin covers the difference between the *sphere* this fits and the
/// *box* a caller actually has — a box's corner is its furthest point, and the
/// bounding sphere of a box already contains it, so 20 % is headroom rather
/// than a correction.
///
/// Returns `None` exactly when the arguments do not give a finite positive
/// distance; it does **not** validate `fov_y_radians` as a frustum argument,
/// which is [`perspective`]'s job and is reported with its own error.
#[must_use]
pub fn framing_distance(radius: f32, fov_y_radians: f32) -> Option<f32> {
    let distance = radius / (fov_y_radians / 2.0).tan() * 1.2;
    (distance.is_finite() && distance > 0.0).then_some(distance)
}

/// Frames a decoded bounding box: the camera is **derived, never chosen**.
///
/// `axis` is the direction from the subject's centre toward the eye and
/// **must be perpendicular to `up`** — not a detail, and refused rather than
/// documented: a top-down camera makes a correctly decoded person *wider than
/// tall* on screen, which would redden a silhouette assertion on a correct
/// decode. The constraint is what makes those assertions safe, so it is
/// enforced where the camera is built.
///
/// The derivation, with a 20 % margin:
///
/// ```text
/// centre   = (min + max) / 2
/// radius   = |max - min| / 2
/// distance = radius / tan(fov_y / 2) * 1.2
/// eye      = centre + distance * normalize(axis)
/// near     = max(distance - 2*radius, distance * 1e-3)   // strictly > 0
/// far      = distance + 2*radius
/// ```
///
/// # Errors
///
/// [`ProjectionError::EmptyBoundingBox`] for a box that is empty or not
/// finite, [`ProjectionError::EyeAxisNotPerpendicular`] if `axis` is not
/// perpendicular to `up`, and [`ProjectionError::Frustum`] for an unusable
/// `fov_y_radians` or `aspect`.
pub fn frame_bounding_box(
    min: [f32; 3],
    max: [f32; 3],
    up: [f32; 3],
    axis: [f32; 3],
    fov_y_radians: f32,
    aspect: f32,
) -> Result<Camera, ProjectionError> {
    if !min.iter().chain(&max).all(|v| v.is_finite()) {
        return Err(ProjectionError::EmptyBoundingBox);
    }
    let extent = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    if extent.iter().any(|v| *v < 0.0) || extent.iter().all(|v| *v <= 0.0) {
        return Err(ProjectionError::EmptyBoundingBox);
    }

    let unit_axis = unit(axis).ok_or(ProjectionError::EmptyBoundingBox)?;
    let unit_up = unit(up).ok_or(ProjectionError::NoView)?;
    let cosine =
        (unit_axis[0] * unit_up[0] + unit_axis[1] * unit_up[1] + unit_axis[2] * unit_up[2]).abs();
    // 1e-3 rad ~ 0.06 degrees: tight enough that a chosen-but-wrong axis is
    // refused, loose enough that a caller normalising in f32 is not.
    if cosine > 1e-3 {
        return Err(ProjectionError::EyeAxisNotPerpendicular { cosine });
    }

    let centre = [
        f32::midpoint(min[0], max[0]),
        f32::midpoint(min[1], max[1]),
        f32::midpoint(min[2], max[2]),
    ];
    let radius =
        (extent[0] * extent[0] + extent[1] * extent[1] + extent[2] * extent[2]).sqrt() / 2.0;

    if !(fov_y_radians.is_finite() && fov_y_radians > 0.0 && fov_y_radians < std::f32::consts::PI) {
        return Err(ProjectionError::Frustum {
            what: "fov_y_radians",
        });
    }
    let distance =
        framing_distance(radius, fov_y_radians).ok_or(ProjectionError::EmptyBoundingBox)?;

    let eye = [
        centre[0] + distance * unit_axis[0],
        centre[1] + distance * unit_axis[1],
        centre[2] + distance * unit_axis[2],
    ];
    let near = (distance - 2.0 * radius).max(distance * 1e-3);
    let far = distance + 2.0 * radius;

    camera(eye, centre, up, fov_y_radians, aspect, near, far)
}

fn vec3(v: [f32; 3]) -> Vec3 {
    Vec3 {
        x: v[0],
        y: v[1],
        z: v[2],
    }
}

/// `None` exactly when the result would not be a finite unit vector.
///
/// `pub(crate)` for [`crate::controls`], which needs the same predicate and
/// must not carry a second copy of it.
pub(crate) fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let len_sq = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if !len_sq.is_finite() || len_sq <= 0.0 {
        return None;
    }
    let len = len_sq.sqrt();
    Some([v[0] / len, v[1] / len, v[2] / len])
}

/// What a depth pick is unprojected through: exactly the arguments [`camera`]
/// was given, at [`PerspectiveType::FitHeight`] — the map window's camera.
///
/// # An explorer camera aid, NOT picking
///
/// This inverts EDEN's projection so a developer can double-click the ground in
/// the map explorer. It is kept off every gameplay seam for that reason.
///
/// # Closed form, and no inverse
///
/// `Mat4` must not gain an inverse (a general inverse inverts a
/// mirror as happily as a correct matrix). Both factors have closed forms: the
/// view is [`eden_math::look_at`]'s orthonormal basis, rebuilt here, and the
/// projection is [`perspective_typed`]'s focal length and near/far divide.
/// `the_unprojection_returns_the_point_the_camera_projected` pins the two
/// copies to each other through the forward matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickView {
    /// The eye, game world space.
    pub eye: [f32; 3],
    /// What the camera is aimed at, game world space.
    pub target: [f32; 3],
    /// World up, `(0, 0, -1)` for the game.
    pub up: [f32; 3],
    /// Vertical field of view, radians.
    pub fov_y_radians: f32,
    /// Width over height.
    pub aspect: f32,
    /// The near plane the frame was drawn with.
    pub near: f32,
    /// The far plane the frame was drawn with.
    pub far: f32,
}

/// The view basis `(right, up_view, forward)` [`eden_math::look_at`] builds,
/// or `None` where it would refuse.
fn view_basis(view: &PickView) -> Option<[[f32; 3]; 3]> {
    let forward = unit([
        view.target[0] - view.eye[0],
        view.target[1] - view.eye[1],
        view.target[2] - view.eye[2],
    ])?;
    let right = unit(cross(view.up, forward))?;
    let up_view = cross(forward, right);
    Some([right, up_view, forward])
}

/// View-space `x/z` and `y/z` of a pixel's centre: the NDC position undone
/// through the focal length. `pixel` is a texel index, origin top-left.
fn view_slope(view: &PickView, pixel: [f32; 2], extent: [f32; 2]) -> Option<[f32; 2]> {
    if !(extent[0] > 0.0 && extent[1] > 0.0 && view.aspect > 0.0) {
        return None;
    }
    let focal = 1.0 / (view.fov_y_radians / 2.0).tan();
    let ndc_x = (pixel[0] + 0.5) / extent[0] * 2.0 - 1.0;
    let ndc_y = (pixel[1] + 0.5) / extent[1] * 2.0 - 1.0;
    // `clip.x = focal/aspect * x`, `clip.y = -focal * y`, `clip.w = z`
    // (`perspective_typed`'s columns, the `y` negation included).
    let slope = [ndc_x * view.aspect / focal, -ndc_y / focal];
    slope.iter().all(|s| s.is_finite()).then_some(slope)
}

/// The world-space ray through a pixel's centre: `(eye, unit direction)`.
///
/// `None` for a degenerate view or extent.
#[must_use]
pub fn view_ray(
    view: &PickView,
    pixel: [f32; 2],
    extent: [f32; 2],
) -> Option<([f32; 3], [f32; 3])> {
    let [right, up_view, forward] = view_basis(view)?;
    let [sx, sy] = view_slope(view, pixel, extent)?;
    let direction = unit([
        right[0] * sx + up_view[0] * sy + forward[0],
        right[1] * sx + up_view[1] * sy + forward[1],
        right[2] * sx + up_view[2] * sy + forward[2],
    ])?;
    Some((view.eye, direction))
}

/// The world point a depth sample at `pixel` lies on.
///
/// `depth` is normalised device depth, `0` at `near` and `1` at `far` — no
/// reversed-Z ([`perspective_typed`]). **`None` for `depth >= 1`**: the buffer
/// clears to `1.0`, so that is where nothing wrote depth (the sky, and water,
/// which writes none). Also `None` for a negative or non-finite depth and a
/// degenerate view.
///
/// View-space `z` from the near/far divide, solved in closed form:
/// `d = f/(f-n) - n·f/((f-n)·z)`  ⇒  `z = n·f / (f - d·(f-n))`.
#[must_use]
pub fn unproject_depth(
    view: &PickView,
    pixel: [f32; 2],
    extent: [f32; 2],
    depth: f32,
) -> Option<[f32; 3]> {
    if !depth.is_finite() || !(0.0..1.0).contains(&depth) {
        return None;
    }
    let [right, up_view, forward] = view_basis(view)?;
    let [sx, sy] = view_slope(view, pixel, extent)?;
    let (near, far) = (view.near, view.far);
    let z = near * far / (far - depth * (far - near));
    if !z.is_finite() || z <= 0.0 {
        return None;
    }
    let (x, y) = (sx * z, sy * z);
    let point = [
        view.eye[0] + right[0] * x + up_view[0] * y + forward[0] * z,
        view.eye[1] + right[1] * x + up_view[1] * y + forward[1] * z,
        view.eye[2] + right[2] * x + up_view[2] * y + forward[2] * z,
    ];
    point.iter().all(|v| v.is_finite()).then_some(point)
}

#[cfg(test)]
mod tests;
