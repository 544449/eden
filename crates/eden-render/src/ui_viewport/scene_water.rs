//! A UI viewport scene's water. The character-select backdrop of Chapters 2 and
//! 3 has a client water (`eden_client::scene::water`); this draws it with the
//! world's own pass ([`WaterPass`]) between the scene's bands, at the world's
//! place (`world_order`'s water band), on the scene's camera and in whichever
//! subpass the scene draws in this frame (the UI pass, or its offscreen slot).
//!
//! **The planar reflection** (every frame): the scene's own models, every
//! subject (the environment, the character), seen from the eye mirrored in the
//! plane, through the world's reflection target (`crate::water::reflect`) with
//! no sky splice (the backdrop's sky is a model). Recorded before the slot's
//! pass begins (`SceneWater::record_reflection`). `EDEN_WATER_REFLECT=0` turns
//! it off, as for the world. Assumed: the reflection's screen lookup assumes
//! the slot starts at the target's origin (true of the full-screen backdrop and
//! of every offscreen slot).
//!
//! Eden-original glue over `eden_render::water`.

use std::sync::Arc;

use vulkano::{
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    format::Format,
    render_pass::Subpass,
};

use crate::{
    Scene, ScenePose,
    device::RenderDevice,
    error::RenderError,
    water::disc::WaterDisc,
    water::reflect::{ReflectProps, WaterReflect},
    water::{WaterFrame, WaterMesh, WaterPass, WaterShading},
    world_order::Splice,
};

/// The per-frame scalars of a scene's water: [`WaterFrame`] without the
/// camera and the clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneWaterParams {
    /// As [`WaterFrame::plane_z`].
    pub plane_z: f32,
    /// As [`WaterFrame::flow`].
    pub flow: [f32; 2],
    /// As [`WaterFrame::pattern_scroll_speed`].
    pub pattern_scroll_speed: f32,
    /// As [`WaterFrame::pattern_uv_scale`].
    pub pattern_uv_scale: f32,
    /// As [`WaterFrame::fresnel_const`].
    pub fresnel_const: f32,
    /// As [`WaterFrame::perturb_uv_scale`].
    pub perturb_uv_scale: f32,
    /// As [`WaterFrame::perturb_scroll_speed`].
    pub perturb_scroll_speed: f32,
    /// As [`WaterFrame::bump_env_scale`].
    pub bump_env_scale: f32,
    /// As [`WaterFrame::technique`].
    pub technique: f32,
}

/// What a scene's water is built from.
#[derive(Clone, Copy, Debug)]
pub struct SceneWaterDesc<'a> {
    /// The disc (`crate::water::disc::build_water_disc`).
    pub disc: &'a WaterDisc,
    /// The two colours (and no fog).
    pub shading: WaterShading,
    /// The pattern texture, RGBA8, when it decoded.
    pub pattern: Option<(u32, u32, &'a [u8])>,
    /// The perturbation texture, RGBA8 offset-binary du/dv, when it decoded.
    pub perturb: Option<(u32, u32, &'a [u8])>,
    /// The frame scalars.
    pub params: SceneWaterParams,
}

/// A scene's water: the pass (rebuilt for the scene's subpass when that
/// changes), the disc, the scalars and the clock.
pub(crate) struct SceneWater {
    device: RenderDevice,
    pass: WaterPass,
    mesh: WaterMesh,
    params: SceneWaterParams,
    time: f32,
    /// The reflection target and the subpass its passes match.
    reflect: Option<(WaterReflect, Subpass)>,
}

impl std::fmt::Debug for SceneWater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneWater")
            .field("params", &self.params)
            .field("time", &self.time)
            .finish_non_exhaustive()
    }
}

impl SceneWater {
    /// The water for a scene drawing in `subpass`.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::new`], [`WaterPass::upload`] and its texture setters.
    pub(crate) fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        desc: &SceneWaterDesc<'_>,
    ) -> Result<Self, RenderError> {
        // Its sets' pools go with it: made again with each backdrop.
        let device = &device.with_own_descriptor_sets();
        let mut pass = WaterPass::new(device, subpass, desc.disc.desc())?;
        let mesh = pass.upload(desc.disc.vertices(), desc.disc.indices())?;
        pass.set_shading(desc.shading)?;
        if let Some((width, height, rgba)) = desc.pattern {
            pass.set_pattern(width, height, rgba)?;
        }
        pass.set_perturb(desc.perturb)?;
        Ok(Self {
            device: device.clone(),
            pass,
            mesh,
            params: desc.params,
            time: 0.0,
            reflect: None,
        })
    }

    /// Records this frame's reflection of `scene` for a `frame`-pixel slot
    /// and binds it to the pass (or unbinds it: switched off, no pose, no
    /// target for the subpass). Before the slot's render pass begins, with
    /// the scene in the subpass it will draw in.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pass, target or recording failure, and
    /// as [`Scene::record_reflection`].
    pub(crate) fn record_reflection(
        &mut self,
        scene: &mut Scene,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        frame: [u32; 2],
    ) -> Result<(), RenderError> {
        let pose = scene.pose().filter(|_| crate::water::reflect::enabled());
        let (Some(pose), Some((colour, depth))) = (pose, formats(scene.subpass())) else {
            return self.pass.set_reflection(None);
        };
        let subpass = scene.subpass().clone();
        let stale = self.reflect.as_ref().is_none_or(|(_, held)| {
            !Arc::ptr_eq(held.render_pass(), subpass.render_pass())
                || held.index() != subpass.index()
        });
        if stale {
            self.reflect = Some((
                WaterReflect::new(&self.device, colour, depth, &subpass)?,
                subpass,
            ));
        }
        let Some((reflect, _)) = self.reflect.as_mut() else {
            return self.pass.set_reflection(None);
        };
        // The mirrored frustum: the eye and the target mirrored in the plane
        // (the game's up is -Z, the plane `z = plane_z`).
        let sea = self.params.plane_z;
        let mirror = |p: [f32; 3]| [p[0], p[1], 2.0 * sea - p[2]];
        let mirrored = ScenePose {
            eye: mirror(pose.eye),
            target: mirror(pose.target),
        };
        scene.set_reflect_every_subject(true);
        let view = reflect.record(
            builder,
            frame,
            None,
            (
                None,
                Some(ReflectProps {
                    scene,
                    pose: mirrored,
                    sea,
                }),
            ),
        )?;
        self.pass.set_reflection(view)
    }

    /// The water's clock, seconds (the scrolling layers').
    pub(crate) const fn set_time(&mut self, seconds: f32) {
        self.time = seconds;
    }

    /// The splice that draws this water in `scene`'s record at `origin`
    /// over `extent` pixels, the pass first rebuilt for the scene's subpass
    /// if it moved; `None` while the scene has no pose (no camera to draw
    /// it from).
    ///
    /// # Errors
    ///
    /// As [`WaterPass::set_subpass`].
    pub(crate) fn splice<'a>(
        &'a mut self,
        scene: &Scene,
        (origin, extent): ([f32; 2], [u32; 2]),
    ) -> Result<Option<Splice<'a>>, RenderError> {
        let target = scene.subpass();
        let current = self.pass.subpass();
        if !Arc::ptr_eq(current.render_pass(), target.render_pass())
            || current.index() != target.index()
        {
            self.pass.set_subpass(target)?;
        }
        let Some((view_proj, camera)) = scene.origin_view(extent) else {
            return Ok(None);
        };
        let p = self.params;
        let frame = WaterFrame {
            view_proj,
            camera,
            plane_z: p.plane_z,
            flow: p.flow,
            time: self.time,
            pattern_scroll_speed: p.pattern_scroll_speed,
            pattern_uv_scale: p.pattern_uv_scale,
            fresnel_const: p.fresnel_const,
            perturb_uv_scale: p.perturb_uv_scale,
            perturb_scroll_speed: p.perturb_scroll_speed,
            bump_env_scale: p.bump_env_scale,
            technique: p.technique,
            noise_frame: None,
        };
        let (pass, mesh) = (&self.pass, &self.mesh);
        Ok(Some(crate::world_order::water_splice(
            move |builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>| {
                pass.draw_at(builder, (origin, extent), mesh, &frame)
            },
        )))
    }
}

/// `subpass`'s colour and depth formats.
fn formats(subpass: &Subpass) -> Option<(Format, Format)> {
    let desc = subpass.subpass_desc();
    let attachments = subpass.render_pass().attachments();
    let format = |index: u32| {
        attachments
            .get(usize::try_from(index).ok()?)
            .map(|a| a.format)
    };
    let colour = desc.color_attachments.first()?.as_ref()?.attachment;
    let depth = desc.depth_stencil_attachment.as_ref()?.attachment;
    Some((format(colour)?, format(depth)?))
}
