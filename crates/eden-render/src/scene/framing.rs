//! Framing: whose box a derived camera fits, the chosen pose, and the planes
//! each camera is given.

use super::{Bounds, Scene, types::ScenePose, types::Subject};
use crate::{
    camera::{Camera, camera, frame_bounding_box},
    error::RenderError,
};

impl Scene {
    /// Declares a subject's extent **without loading geometry for it**.
    ///
    /// For geometry the composition root draws into the same depth attachment
    /// through a *different* pass. The map viewer's ground is exactly that: it
    /// is drawn by [`crate::terrain::pass`] and never enters this type, so
    /// [`Scene::union_bounds`] saw the props alone and `chosen_pose_camera`
    /// fitted a near/far pair to them — a different depth mapping from the one
    /// the ground was drawn with, on one shared buffer, with both passes
    /// depth-testing against each other.
    ///
    /// On map `127484` the props lose the depth test (they are not culled) at
    /// the wheel notch where the props' box stops reaching past
    /// `distance * 1e-3` and the two `near` planes converge.
    ///
    /// **This does not weaken the camera boundary.** What crosses is a
    /// bounding box, which [`Scene::load`] already accepts, and never a depth
    /// range or a clip convention. The renderer still owns the frustum; it is
    /// merely told what is in the shot.
    ///
    /// Merges into the subject's existing box exactly as [`Scene::load`] does,
    /// and [`Scene::clear_subject`] drops it like any other bounds row.
    /// Declaring bounds loads no part, so [`Scene::is_empty`] is unaffected and
    /// nothing new is drawn.
    pub fn declare_bounds(&mut self, subject: Subject, min: [f32; 3], max: [f32; 3]) {
        match self.bounds.iter_mut().find(|(held, _)| *held == subject) {
            Some((_, held)) => merge(held, min, max),
            None => self.bounds.push((subject, (min, max))),
        }
    }

    /// Chooses whose bounding box the camera is derived from.
    ///
    /// `None` — the default — frames the **union of every subject**, which is
    /// the honest first camera when nothing is known about the layout. Naming a
    /// subject frames that one instead, and everything else still draws.
    ///
    /// This exists because the two subjects are two orders of magnitude apart:
    /// a chapter backdrop is tens of thousands of units across and a character
    /// is about a hundred and fifty, so the union frames the backdrop and
    /// renders the character as a speck. Which of those a run wants is the
    /// composition root's call, not this crate's.
    ///
    /// A subject with nothing loaded falls back to the union rather than
    /// framing nothing: a character that failed to decode must not blank a
    /// backdrop that did.
    pub fn frame_on(&mut self, subject: Option<Subject>) {
        self.frame_on = subject;
    }

    /// Replaces the vertical field of view the camera is derived with, in
    /// radians. `up` and the eye axis are untouched.
    ///
    /// # Why only this one field moves
    ///
    /// **A field of view is per chapter and a window can draw more than one.**
    /// The client has a pregame camera for Chapter 1 alone, none for Chapters 2
    /// to 4, so the composition root carries the chapter's own number where
    /// there is one and its own default where there is not — and switching
    /// chapters changes which of the two applies. Without this, the first
    /// chapter drawn would govern the frustum of every chapter after it, which
    /// is a wrong picture that reads as a decode difference between chapters.
    ///
    /// `up` and `axis` are deliberately *not* settable here. Not because they
    /// are convention constants: both already arrive from `eden-cli` as
    /// parameters to [`Scene::new`], and a `set_framing_axes(up, axis)` would
    /// not move their declaration anywhere.
    ///
    /// **The reason is that such a setter does not do what its one
    /// prospective caller needs.** A map explorer wants an elevated or
    /// overhead view of a map, and [`frame_bounding_box`] returns
    /// `ProjectionError::EyeAxisNotPerpendicular` for any `axis` off the plane
    /// perpendicular to `up` — which is every elevation that is not exactly
    /// zero. That guard stays **unchanged**: auto-framing is precisely where a
    /// silently tilted camera
    /// produces a wrong picture that reads as a decode bug. So a setter would
    /// hand the explorer a value the very next call refuses, and the refusal
    /// would arrive at [`Scene::record`] rather than at the setter.
    ///
    /// The entry point that *does* serve it is [`Scene::set_pose`], which
    /// skips
    /// [`frame_bounding_box`] entirely. Use that.
    ///
    /// This method moves one scalar the caller already owns and computes
    /// nothing.
    pub fn set_fov_y_radians(&mut self, fov_y_radians: f32) {
        self.framing.fov_y_radians = fov_y_radians;
    }

    /// Uses an explicit camera pose instead of one derived from a bounding box,
    /// or `None` to go back to deriving one.
    ///
    /// **This is the chosen-pose entry point**, and the camera boundary is its shape:
    /// the composition root supplies `eye` and `target` as `[f32; 3]` in game
    /// world space, per frame, and this crate derives `near`, `far` and
    /// `aspect` from bounds and a swapchain only it holds. Nothing about the
    /// frustum crosses back.
    ///
    /// # What this unblocks, and why the obvious alternative does not
    ///
    /// A map explorer. [`SceneCamera`](super::types::SceneCamera)'s `up`/`axis` pair is the
    /// pregame's `up = (0, 0, −1)`, `axis = (0, 1, 0)` — ground level, looking along the
    /// horizontal — so a map drawn under it is a sliver seen edge-on, and
    /// `winit` permits one event loop per process, so the map cannot be a
    /// second window with its own scene. The obvious repair is a setter for
    /// `axis`; [`Scene::set_fov_y_radians`]'s docs record why that one fails.
    /// A chosen pose does not call [`frame_bounding_box`] at all, so its
    /// perpendicularity guard — kept deliberately
    /// — never applies and never had to be weakened.
    ///
    /// # Which fields still come from [`SceneCamera`](super::types::SceneCamera)
    ///
    /// `up` and `fov_y_radians`, both of them. `up` stays the composition
    /// root's convention constant and this method must not
    /// be read as a second home for it: a pose says where the camera **is**,
    /// not which way the world's up points. `axis` is unused while a pose is
    /// set, which is why the pose is a separate type rather than three more
    /// fields — see [`ScenePose`].
    ///
    /// # `frame_on` is not overridden, it is bypassed
    ///
    /// [`Scene::frame_on`] keeps selecting the box the *derived* camera uses
    /// and takes effect again the moment this is set back to `None`. The
    /// near/far planes under a pose are fitted to the **union** of every
    /// subject rather than to `frame_on`'s box, because a chosen pose can be
    /// pointed anywhere and planes fitted to one subject would clip whatever
    /// else is in shot.
    ///
    /// # Failure
    ///
    /// A pose whose `eye` equals its `target`, or whose view direction is
    /// parallel to `up`, is refused by [`Scene::record`] with
    /// [`RenderError::Framing`] — not here. This method computes nothing and
    /// cannot fail; validating a pose against an `up` that a later
    /// `Scene::new` could not change would be a check in the wrong place, and
    /// a caller that wants the answer earlier can call
    /// [`crate::camera::camera`] itself.
    pub fn set_pose(&mut self, pose: Option<ScenePose>) {
        self.pose = pose;
    }

    /// The chosen pose's view-projection for an `extent`-pixel
    /// viewport **built with the eye at the origin** (what
    /// [`crate::water::WaterFrame::view_proj`] takes), column-major, and the
    /// eye; `None` without a pose or for a pose [`Scene::record`] refuses.
    pub(crate) fn origin_view(&self, extent: [u32; 2]) -> Option<([[f32; 4]; 4], [f32; 3])> {
        let pose = self.pose?;
        let aspect = aspect_ratio(extent)?;
        let [ex, ey, ez] = pose.eye;
        let [tx, ty, tz] = pose.target;
        let relative = ScenePose {
            eye: [0.0; 3],
            target: [tx - ex, ty - ey, tz - ez],
        };
        let camera = self.chosen_pose_camera(relative, aspect).ok()?;
        Some((camera.view_projection().cols, pose.eye))
    }

    /// The chosen pose, or `None` while the camera is derived from a bounding
    /// box. Diagnostic — the caller logs it.
    #[must_use]
    pub fn pose(&self) -> Option<ScenePose> {
        self.pose
    }

    /// The bounding box of one subject, in game world space, or `None` if it has
    /// nothing loaded. Diagnostic — the caller logs it.
    #[must_use]
    pub fn subject_bounds(&self, subject: Subject) -> Option<([f32; 3], [f32; 3])> {
        self.bounds
            .iter()
            .find(|(held, _)| *held == subject)
            .map(|(_, box_of)| *box_of)
    }

    /// How many parts one subject has loaded. Diagnostic.
    #[must_use]
    pub fn subject_len(&self, subject: Subject) -> usize {
        self.parts
            .iter()
            .filter(|part| part.subject == subject)
            .count()
    }

    /// The box the camera is framed on: the chosen subject's, or the union of
    /// every subject's when none is chosen or the chosen one is empty.
    pub(super) fn framing_bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        if let Some(subject) = self.frame_on
            && let Some(found) = self.subject_bounds(subject)
        {
            return Some(found);
        }
        self.union_bounds()
    }

    /// The union of every subject's bounding box, in game world space.
    ///
    /// `None` before anything is loaded. Public because the composition root
    /// reports it beside the per-subject boxes, and a run whose two boxes do
    /// not overlap is a finding a log line can carry.
    #[must_use]
    pub fn union_bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut held: Option<([f32; 3], [f32; 3])> = None;
        for (_, (min, max)) in &self.bounds {
            match held.as_mut() {
                Some(box_so_far) => merge(box_so_far, *min, *max),
                None => held = Some((*min, *max)),
            }
        }
        held
    }

    /// The camera a record at `extent` draws from: the chosen pose's, else the
    /// derived one. `None` with no subject or a side of 0.
    pub(super) fn record_camera(&self, extent: [u32; 2]) -> Result<Option<Camera>, RenderError> {
        let (Some((min, max)), Some(aspect)) = (self.framing_bounds(), aspect_ratio(extent)) else {
            return Ok(None);
        };
        match self.pose {
            Some(pose) => self.chosen_pose_camera(pose, aspect),
            None => self.derived_camera(min, max, aspect),
        }
        .map(Some)
    }

    /// The camera when no pose is chosen: derived from the framed subject's
    /// bounding box.
    pub(super) fn derived_camera(
        &self,
        min: [f32; 3],
        max: [f32; 3],
        aspect: f32,
    ) -> Result<Camera, RenderError> {
        let framed = frame_bounding_box(
            min,
            max,
            self.framing.up,
            self.framing.axis,
            self.framing.fov_y_radians,
            aspect,
        )
        .map_err(RenderError::Framing)?;

        // The eye and the target are the framed subject's; the FAR plane is
        // everything's. `frame_bounding_box` derives both from one box, and
        // that is right when there is one subject and wrong the moment there
        // are two: framing a 150-unit character puts `far` at a few hundred
        // units and clips a 60,000-unit backdrop out of the frame entirely.
        // The symptom is an empty background, which reads as *the environment
        // did not decode* -- exactly the false negative the failure policy is
        // there to prevent. `near` stays the framed subject's, because that is
        // what keeps the subject itself out of the near plane.
        camera(
            framed.eye(),
            framed.target(),
            self.framing.up,
            self.framing.fov_y_radians,
            aspect,
            framed.near_far()[0],
            far_plane(self.union_bounds(), framed.eye(), framed.near_far()[1]),
        )
        .map_err(RenderError::Framing)
    }

    /// The camera when the composition root has chosen a pose.
    ///
    /// `near` and `far` are decided **here**:
    /// the caller keeps the pose and the renderer keeps the frustum, so nothing
    /// about a depth range or a clip convention has to cross the boundary.
    /// The renderer owns the frustum, and does not derive one from a box: **no
    /// box is consulted at all.**
    pub(super) fn chosen_pose_camera(
        &self,
        pose: ScenePose,
        aspect: f32,
    ) -> Result<Camera, RenderError> {
        // **The client's planes, not a fit to the scene box**. The client's far
        // plane is 48,000; `camera::CLIENT_Z_NEAR` says which half of the pair
        // is Eden's invention.
        //
        // **Both passes must be given the SAME pair.** The terrain pass takes
        // its own `view_proj` from the composition root; two frusta over one
        // depth attachment are a bug, and a fit here against constants there
        // would be one.
        let near_far = crate::camera::CLIENT_NEAR_FAR;

        camera(
            pose.eye,
            pose.target,
            self.framing.up,
            self.framing.fov_y_radians,
            aspect,
            near_far[0],
            near_far[1],
        )
        .map_err(RenderError::Framing)
    }
}

/// `width / height`, or `None` for an extent no camera can be derived from.
///
/// A zero side is the minimised window, which `eden-platform` measures as
/// `0 x 0` on Windows. Returning `None` rather than clamping keeps the
/// division out of [`Scene::record`] and gives the skip one name.
pub(super) fn aspect_ratio(extent: [u32; 2]) -> Option<f32> {
    if extent[0] == 0 || extent[1] == 0 {
        return None;
    }
    // `u16` rather than `u32`: every `u16` converts to `f32` losslessly via
    // `From`, so this needs no cast and no precision-loss allow. Vulkan's
    // `maxViewportDimensions` floor is 4096, so nothing real is refused --
    // `offscreen::u16_extent` narrows the viewport on the same reasoning, and
    // an extent this rejects would have been refused there too.
    let width = f32::from(u16::try_from(extent[0]).ok()?);
    let height = f32::from(u16::try_from(extent[1]).ok()?);
    Some(width / height)
}

/// A far plane that reaches the farthest thing loaded, never nearer than
/// `floor`.
///
/// The bounding sphere of `union` measured from `eye`: centre distance plus
/// radius. A sphere and not the eight corners because it cannot
/// under-estimate, and over-estimating a far plane costs depth precision
/// rather than pixels.
///
/// `floor` is the framing camera's own far plane, so a scene with one subject
/// gets exactly what [`frame_bounding_box`] chose and this function changes
/// nothing.
///
/// A free function and not a method so it is testable **without a device**:
/// building a [`Scene`] needs a GPU, CI has no ICD, and this rule is the one
/// that decides whether a decoded backdrop is visible at all.
pub(super) fn far_plane(union: Option<Bounds>, eye: [f32; 3], floor: f32) -> f32 {
    let Some((min, max)) = union else {
        return floor;
    };
    let mut offset = [0.0_f32; 3];
    let mut extent = [0.0_f32; 3];
    for axis in 0..3 {
        let (Some(lo), Some(hi), Some(from)) = (min.get(axis), max.get(axis), eye.get(axis)) else {
            continue;
        };
        if let Some(out) = offset.get_mut(axis) {
            *out = f32::midpoint(*lo, *hi) - from;
        }
        if let Some(size) = extent.get_mut(axis) {
            *size = hi - lo;
        }
    }
    let centre_distance =
        (offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2]).sqrt();
    let radius =
        (extent[0] * extent[0] + extent[1] * extent[1] + extent[2] * extent[2]).sqrt() / 2.0;
    let reach = centre_distance + radius;
    if reach.is_finite() && reach > floor {
        reach
    } else {
        floor
    }
}

/// Grows `held` to contain the box `min`..`max`, per axis.
pub(super) fn merge(held: &mut Bounds, min: [f32; 3], max: [f32; 3]) {
    for axis in 0..3 {
        let (Some(lo), Some(hi)) = (held.0.get_mut(axis), held.1.get_mut(axis)) else {
            continue;
        };
        let (Some(part_lo), Some(part_hi)) = (min.get(axis), max.get(axis)) else {
            continue;
        };
        *lo = lo.min(*part_lo);
        *hi = hi.max(*part_hi);
    }
}
