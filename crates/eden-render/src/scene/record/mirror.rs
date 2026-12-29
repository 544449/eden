//! The records of a second camera: the water reflection and the probe's cube faces.

use super::bindless_live;
use super::cull::{out_of_view, within_keep};
use super::fade::{keep_opacity, model_opacity};
use super::painter::{Sight, painter_keys, queue_distance};
use super::passes::stage_draw;
use super::queue::{Queued, queue_order};
use crate::error::RenderError;
use crate::mesh::MeshDraw;
use crate::scene::Scene;
use crate::scene::framing::aspect_ratio;
use vulkano::command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer};

impl Scene {
    /// Records the placed props into the water reflection's target from the
    /// eye `pose` mirrored in the sea plane at world z `sea` (the props
    /// re-drawn from the mirrored camera), with `splices` (the mirrored sky bracket) between
    /// its bands as the main pass has them. Every splice runs, drawn or not.
    /// Returns the draws recorded. `extent` is the target's, `frame` the main
    /// pass's (the projection's aspect).
    ///
    /// What it draws, each restriction stated:
    /// * the [`crate::scene::types::ReflectClass`]es [`crate::scene::Scene::set_reflected`]
    ///   names;
    /// * [`Subject::Props`](crate::scene::types::Subject::Props) and
    ///   [`Subject::Agents`](crate::scene::types::Subject::Agents) parts, by the program the
    ///   main pass draws them with -- the prop program or the stage
    ///   program; a part the main pass draws by its translated `DX9S` passes
    ///   takes its stage draw here (the translated pass keeps per-record state
    ///   this does not double);
    /// * opaque parts only, in band order with
    ///   the sky spliced before band 4 as in the main pass;
    /// * pass 0 only, no instanced parts (the blended grass), no OIT split;
    ///   no prop or agent fading
    ///   at its keep radius, while a [`crate::scene::types::ReflectClass::Foliage`] plant
    ///   draws unfaded anywhere inside it (the client's 2-D keep radius
    ///   about the mirrored eye, no fade);
    /// * not a part wholly under the sea: the client clips the target at
    ///   the plane and Eden has neither, so a submerged coral would draw in
    ///   front of the mirrored sky. Assumed: a part crossing the plane (a hull)
    ///   still draws its submerged half.
    ///
    /// # Errors
    ///
    /// [`RenderError::Framing`] for a pose that is not a camera,
    /// [`RenderError::Vulkan`] for a recording failure, and whatever a
    /// splice's own recording returns.
    pub(crate) fn record_reflection(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        (extent, frame): ([u32; 2], [u32; 2]),
        (pose, sea): (crate::scene::types::ScenePose, f32),
        (splices, phase): (
            &mut [crate::world_order::Splice<'_>],
            Option<&mut (dyn crate::oit::OitPhase + '_)>,
        ),
    ) -> Result<usize, RenderError> {
        // The MAIN frame's aspect, not the target's. `water.frag`
        // samples the target at the pixel's screen position, so the mirrored
        // camera must keep the main projection; the target's own 1024x512 / 512x512
        // aspect widened or narrowed the props' image about the centre.
        let Some(aspect) = aspect_ratio(frame) else {
            return crate::world_order::run_due(splices, &mut 0, None, builder).map(|_| 0);
        };
        let camera = self.chosen_pose_camera(pose, aspect)?;
        // The client's reflection clip plane `{0, 0, -1, sea + 1}`
        // as an oblique near plane: what is under the water is not reflected,
        // on every program the props draw with (stage, cut-out), as the
        // terrain's `clip_z` discard does for the ground.
        let camera = camera
            .with_clip_plane([0.0, 0.0, -1.0, sea + crate::water::reflect::SEA_CLIP_MARGIN])
            .unwrap_or(camera);
        let view_proj = camera.to_col_major_array();
        let eye = camera.eye();
        let live = bindless_live(&mut self.live_atlases, &self.parts);
        let map_lights = self.map_lights.as_slice();
        let poses = self.poses.frame(self.pass.device(), &self.parts)?;
        let cull = self.cull;
        let reflected = self.reflected;
        let every_subject = self.reflect_every_subject;
        let vis = self.vis.as_ref();
        let parts = self.parts.iter().filter(|part| {
            reflected.draws(part.reflect)
                && (every_subject
                    || matches!(
                        part.subject,
                        crate::scene::types::Subject::Props | crate::scene::types::Subject::Agents
                    ))
                // The game's up is -Z: a box whose top is below the sea.
                && part.bounds.0[2] <= sea
                // The horizon cull's reflected plane (`scene::vis`).
                && crate::scene::vis::shows(vis, part.vis_cells, crate::scene::VisPlane::Reflected)
                && mirrors(part, (&view_proj, eye), cull)
        });
        let draws = opaque_mirror_draws(parts, (map_lights, poses), eye, &view_proj);
        self.pass.record_reflection(
            builder,
            (extent, &camera),
            (&draws, &live),
            (splices, &mut self.reflect_spare, phase),
        )
    }

    /// The opaque props seen from cube face `face`'s
    /// `camera`, into a face pass the caller has begun, through that face's
    /// own spare ([`Scene::record_reflection`]'s mechanism, one spare a face).
    /// The parts are [`Scene::record_reflection`]'s less its water terms (the
    /// reflected classes, the sea, the horizon cull's reflected plane): every
    /// shown, non-instanced prop part with no blend, culled against the face's
    /// frustum and faded by its distance from the probe. No agents, no
    /// instanced grass, none the probe's size and distance
    /// cut drops ([`crate::env_probe::probe_draws_part`]). Returns the draws
    /// recorded.
    ///
    /// # Errors
    ///
    /// As [`Scene::record_reflection`].
    pub(crate) fn record_probe_face(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        (extent, face, camera): ([u32; 2], usize, &crate::camera::Camera),
        (splices, phase): (
            &mut [crate::world_order::Splice<'_>],
            Option<&mut (dyn crate::oit::OitPhase + '_)>,
        ),
    ) -> Result<usize, RenderError> {
        let view_proj = camera.to_col_major_array();
        let eye = camera.eye();
        let live = bindless_live(&mut self.live_atlases, &self.parts);
        let map_lights = self.map_lights.as_slice();
        let poses = self.poses.frame(self.pass.device(), &self.parts)?;
        let cull = self.cull;
        let parts = self.parts.iter().filter(|part| {
            part.subject == crate::scene::types::Subject::Props
                && crate::env_probe::probe_draws_part(eye, part.bounds)
                && mirrors(part, (&view_proj, eye), cull)
        });
        let draws = opaque_mirror_draws(parts, (map_lights, poses), eye, &view_proj);
        // The translated draws of a face bind the faces'
        // set 1 too, the main view's the probe itself.
        if let Some(dx9s) = self.dx9s.as_ref() {
            dx9s.set_faces(true);
        }
        let Some(spare) = self.probe_spares.get_mut(face) else {
            let ran = crate::world_order::run_due(splices, &mut 0, None, builder).map(|_| 0);
            if let Some(dx9s) = self.dx9s.as_ref() {
                dx9s.set_faces(false);
            }
            return ran;
        };
        // The face's spare set 1 over the faces' receiver (no
        // surface pipelines, the placeholder in the probe's slot), so a face
        // never binds the cube it renders into; the main one back after.
        let faces = self.pass.receiver().for_faces();
        let main = self.pass.swap_receiver(faces);
        let recorded = self.pass.record_reflection(
            builder,
            (extent, camera),
            (&draws, &live),
            (splices, spare, phase),
        );
        self.pass.swap_receiver(main);
        if let Some(dx9s) = self.dx9s.as_ref() {
            dx9s.set_faces(false);
        }
        recorded
    }

    /// Drops the probe faces' spares (the probe is off).
    pub(crate) fn drop_probe_spares(&mut self) {
        self.probe_spares = std::array::from_fn(|_| None);
    }
}

/// What both mirrored passes ask of a part: shown, not instanced, not waiting
/// for its pipelines, not faded past what its class reflects, inside its keep
/// radius and, with `cull`, on screen.
fn mirrors(
    part: &crate::scene::SubjectPart,
    (view_proj, eye): (&[f32; 16], [f32; 3]),
    cull: bool,
) -> bool {
    let shown = |opacity: f32| part.reflect.reflects_at(opacity);
    !part.hidden
        && part.instances.is_empty()
        && !part.waits()
        && shown(model_opacity(eye, part))
        && (part.prop_fade.is_some() || within_keep(eye, part.keep_radius, part.bounds))
        && shown(keep_opacity(
            eye,
            part.keep_radius,
            part.keep_fade,
            part.bounds,
        ))
        && !(cull && out_of_view(view_proj, part))
}

/// The mirrored passes' draw list ([`Scene::record_reflection`],
/// [`Scene::record_probe_face`]): each of `parts` with no blend (or an
/// identity one) as an opaque pass-0 [`MeshDraw`], in [`queue_order`] from
/// `eye`.
pub(super) fn opaque_mirror_draws<'a>(
    parts: impl Iterator<Item = &'a crate::scene::SubjectPart>,
    (map_lights, poses): (
        &[crate::light::OmniLight],
        &'a crate::scene::poses::PoseFrame,
    ),
    eye: [f32; 3],
    view_proj: &[f32; 16],
) -> Vec<MeshDraw<'a>> {
    // No blended part draws here, so no haze ties.
    let sight = Sight {
        eye,
        view_proj,
        hazes: &[],
    };
    let queued: Vec<Queued<'a>> = parts
        .filter_map(|part| {
            if part.appearance.blend.is_some_and(|b| !b.is_identity()) {
                return None;
            }
            let draw = stage_draw(part, (map_lights, poses));
            let distance = queue_distance((eye, view_proj), part.band, part);
            let (distance, print) = painter_keys(
                (part.band.sorted_by_distance(), sight),
                part,
                (distance, part.bounds, 0.0),
            );
            Some((draw, distance, print, None))
        })
        .collect();
    queue_order(&queued, None)
        .into_iter()
        .map(|(draw, _)| draw)
        .collect()
}
