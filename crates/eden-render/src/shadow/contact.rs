//! Eden's **screen-space contact shadows** (beyond the client; default ON at
//! its tuned values): a depth PREPASS of the camera view (the role: the
//! casters' own depth-only pipelines, drawn with the camera's matrix by a
//! second [`ShadowMap`]), then a full-screen march toward the sun over it
//! (`contact.frag`) into a `(lit, view depth)` mask the receivers fold into the
//! sun term by `min` (`shadow_sample.glsl` `game_screen_masks`).
//!
//! The march runs at full resolution (measured: terrain prepass + march +
//! GTAO together ~0.4 ms on 218847, and the mask's `.z` carries the
//! full-resolution AO, so a half-resolution march would need its own receiver
//! binding — not taken), the prepass is its own depth, and the mask and the
//! prepass are fixed [`CONTACT_SIDE`]²
//! images drawn at the frame's extent (a larger frame is drawn squeezed to that
//! side, and read through its clip space). It holds terrain, opaque props, cut-outs and
//! foliage, each culled to the camera.
//!
//! The ambient occlusion on the same prepass is GTAO (`gtao`).

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, Subbuffer},
    command_buffer::{
        AutoCommandBufferBuilder, PrimaryAutoCommandBuffer, RenderPassBeginInfo, SubpassBeginInfo,
        SubpassContents, SubpassEndInfo,
    },
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    image::{Image, ImageCreateInfo, ImageType, ImageUsage, sampler::Sampler, view::ImageView},
    memory::allocator::AllocationCreateInfo,
    pipeline::{
        DynamicState, GraphicsPipeline, Pipeline, PipelineBindPoint, PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{ColorBlendAttachmentState, ColorBlendState, ColorComponents},
            input_assembly::InputAssemblyState,
            multisample::MultisampleState,
            rasterization::{DepthBiasState, RasterizationState},
            vertex_input::VertexInputState,
            viewport::{Viewport, ViewportState},
        },
    },
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
};

use super::{
    ShadowMap,
    caster::{ShadowCaster, TakenCasters},
    math::{invert, narrow, normalize, widen, widen_matrix},
    settings::ShadowMode,
    settings::ShadowSettings,
    uniform::ShadowFrame,
};
use crate::{
    device::RenderDevice, error::RenderError, terrain::pass::CameraRelative,
    terrain::pass::TerrainScene,
};

// Shadows in the light of fires.
mod fires;
// GTAO, Eden's AO.
mod gtao;

/// The prepass and mask side, texels.
pub const CONTACT_SIDE: u32 = 4096;
/// Steps along the sun ray (tuned to 4).
const STEPS: f32 = 4.0;
/// The ray's length, world units.
const MAX_DIST: f32 = 5.0;
/// How deep an occluder is assumed behind its front face.
const THICKNESS: f32 = 5.0;
/// How much of the sun a hit removes.
const STRENGTH: f32 = 0.76;
/// The view depth where the mask has faded to lit.
const FADE_DIST: f32 = 500.0;
/// The fade covers the last quarter of [`FADE_DIST`].
const FADE_SPAN_FRAC: f32 = 0.25;
/// A hit this close to the screen edge fades toward lit, uv.
const EDGE_FADE_UV: f32 = 0.05;
/// The gap a ray must pass behind the depth by, relative.
const Z_BIAS_REL: f32 = 0.001;
/// ... and absolute, world units.
const Z_BIAS_ABS: f32 = 0.5;
/// A ray point nearer the eye than this has left the frustum.
const NEAR_Z: f32 = 1.0;
/// The mask's format: (contact lit, prepass view depth, AO, what is left of the
/// light of fires).
const MASK_FORMAT: Format = Format::R16G16B16A16_SFLOAT;
/// `EDEN_AO=0` skips the ambient occlusion (default ON).
///
/// Public, as the map view rebuilds the shadow map when it flips
/// (a map holds the prepass in every mode only while it is on).
pub fn ao_enabled() -> bool {
    crate::switches::on("EDEN_AO")
}

/// A setting (default on): `EDEN_AO_HALF=1` (the Options row `EdenAoHalf`) runs
/// the AO (GTAO and its horizontal blur) at half resolution, a quarter of the
/// pixels, and the last pass widens the result back into the full-resolution
/// mask, by each pixel's own depth. Read when the contact pass is built: the
/// map view rebuilds the shadow map when it moves, as it does for the shadow
/// size.
pub const AO_HALF_SWITCH: &str = "EDEN_AO_HALF";

/// The AO's downscale: 2 under [`AO_HALF_SWITCH`] `1`, else 1.
#[must_use]
pub fn ao_scale_from_text(text: Option<&str>) -> u32 {
    if text.map(str::trim) == Some("1") {
        2
    } else {
        1
    }
}

/// The AO extent for a prepass extent `size` at downscale `scale`, rounded
/// up so the last row and column of the frame have an AO texel.
#[must_use]
pub fn ao_extent(size: [u32; 2], scale: u32) -> [u32; 2] {
    let s = scale.max(1);
    [size[0].div_ceil(s), size[1].div_ceil(s)]
}

/// The receivers' prepass depth match, relative.
pub const Z_TOL_REL: f32 = 0.01;
/// ... and absolute, world units.
pub const Z_TOL_ABS: f32 = 4.0;

/// What a recorded mask tells the receivers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactFrame {
    /// The prepass's clip from `world - eye`, column-major.
    pub view_proj: [[f32; 4]; 4],
    /// The extent drawn, texels.
    pub extent: [f32; 2],
    /// The same, whole.
    pub(crate) size: [u32; 2],
    /// Whether that is less than the frame's: a texel is not a pixel.
    pub squeezed: bool,
    /// Whether the mask's `.z` carries this frame's ambient occlusion.
    pub ao: bool,
}

/// `ContactMarch` in `contact.frag`, std140: two `mat4`s and five `vec4`s.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct MarchUniform {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    sun: [f32; 4],
    ray: [f32; 4],
    fade: [f32; 4],
    bias: [f32; 4],
    size: [f32; 4],
}

impl MarchUniform {
    /// The march toward the sun (`toward`, unit) over a prepass of `wh` texels
    /// drawn with `view_proj`, `inv` its inverse.
    fn new(
        [view_proj, inv_view_proj]: [[[f32; 4]; 4]; 2],
        toward: [f32; 3],
        wh: [f32; 2],
        (steps, strength): (f32, f32),
    ) -> Self {
        let span = (FADE_DIST * FADE_SPAN_FRAC).max(1.0);
        Self {
            view_proj,
            inv_view_proj,
            sun: [toward[0], toward[1], toward[2], MAX_DIST],
            ray: [steps, THICKNESS, strength, 0.0],
            fade: [FADE_DIST - span, 1.0 / span, EDGE_FADE_UV, 0.0],
            bias: [Z_BIAS_REL, Z_BIAS_ABS, NEAR_Z, 0.0],
            size: [wh[0], wh[1], 1.0 / wh[0], 1.0 / wh[1]],
        }
    }
}

/// The prepass, the mask and the march.
pub(super) struct Contact {
    prepass: ShadowMap,
    mask: Arc<ImageView>,
    sampler: Arc<Sampler>,
    framebuffer: Arc<Framebuffer>,
    pipeline: Arc<GraphicsPipeline>,
    uniform: Subbuffer<MarchUniform>,
    set: Arc<DescriptorSet>,
    /// GTAO, into the mask's `.z`.
    ao: gtao::Gtao,
    /// The shadows in the light of fires, into the mask's `.w`; held while
    /// they are asked for.
    fires: Option<fires::FireShadows>,
    /// Their render passes and pipelines, kept once built.
    fire_passes: fires::FirePasses,
    /// Prepass pixels per frame pixel (the render scale): the AO's
    /// far fade is in frame pixels.
    pub(super) px_scale: f32,
}

impl std::fmt::Debug for Contact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Contact").finish_non_exhaustive()
    }
}

impl Contact {
    /// The prepass's caster pipelines (its
    /// own normal-writing family), built with the main map's at the load:
    /// they were built inside its first record (27 at Gadd's).
    ///
    /// # Errors
    ///
    /// As [`ShadowMap::prepare_pipelines`].
    pub(super) fn prepare_pipelines(
        &mut self,
        terrain: bool,
        casters: &[ShadowCaster<'_>],
    ) -> Result<usize, RenderError> {
        self.prepass.prepare_pipelines(terrain, casters)
    }

    /// Allocates the prepass, the mask and the march pipeline.
    pub(super) fn new(device: &RenderDevice) -> Result<Self, RenderError> {
        let prepass = prepass_map(device, true)?;
        let (mask, framebuffer, subpass) =
            mask_target(device, [CONTACT_SIDE; 2], ImageUsage::SAMPLED)?;
        let pipeline = march_pipeline(device, subpass)?;
        let layout = Arc::clone(pipeline.layout());
        let sampler = super::resources::plain_sampler(device)?;
        let uniform = super::resources::host_uniform(device, march_inactive())?;
        let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
            context: "take the contact set layout",
            source: "contact.frag declares no set 0".into(),
        })?;
        let set = DescriptorSet::new(
            device.descriptor_set_allocator(),
            Arc::clone(set_layout),
            [
                WriteDescriptorSet::buffer(0, uniform.clone()),
                WriteDescriptorSet::image_view_sampler(
                    1,
                    Arc::clone(&prepass.receiver.view),
                    Arc::clone(&sampler),
                ),
            ],
            [],
        )
        .map_err(RenderError::vulkan("create the contact set"))?;
        let normals = prepass.normal_view().ok_or(RenderError::Vulkan {
            context: "take the prepass normal target",
            source: "the contact prepass was built without one".into(),
        })?;
        let scale = ao_scale_from_text(crate::switches::var(AO_HALF_SWITCH).as_deref());
        let inputs = (&prepass.receiver.view, normals);
        let ao = gtao::Gtao::new(device, inputs, &mask, &sampler, scale)?;
        Ok(Self {
            prepass,
            mask,
            sampler,
            framebuffer,
            pipeline,
            uniform,
            set,
            ao,
            fires: None,
            fire_passes: fires::FirePasses::new(device)?,
            px_scale: 1.0,
        })
    }

    /// The shadows of the `lights` a frame's receivers bind, behind this
    /// frame's prepass and mask, into the mask's `.w`. False when `camera` has
    /// no inverse, and while a worker builds their pipelines: the lights then
    /// have no shadows.
    pub(super) fn record_fires(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        camera: &CameraRelative,
        frame: &ContactFrame,
        lights: &Subbuffer<crate::point_lights::PointLightUniform>,
        gpu: Option<&crate::gpu_timing::GpuTimer>,
    ) -> Result<bool, RenderError> {
        let Some(inverse) = invert(widen_matrix(camera.view_proj)) else {
            return Ok(false);
        };
        let size = frame.size;
        let held = self.fires.take().filter(|held| held.size() == size);
        let fires = if let Some(held) = held {
            held
        } else {
            let device = &self.prepass.device;
            let Some(pipelines) = self.fire_passes.ready(device)? else {
                return Ok(false);
            };
            let normals = self.prepass.normal_view().ok_or(RenderError::Vulkan {
                context: "take the prepass normal target",
                source: "the contact prepass was built without one".into(),
            })?;
            let inputs = fires::Inputs {
                depth: &self.prepass.receiver.view,
                normals,
                sampler: &self.sampler,
                lights,
                mask: &self.mask,
            };
            fires::FireShadows::new(device, &inputs, size, &self.fire_passes, pipelines)?
        };
        let inverse = inverse.map(|column| column.map(narrow));
        fires.record(builder, camera, inverse, gpu)?;
        self.fires = Some(fires);
        Ok(true)
    }

    /// [`fires::FirePasses::ahead`].
    pub(super) fn fires_ahead(&self) -> Result<(), RenderError> {
        self.fire_passes.ahead(&self.prepass.device)
    }

    /// As [`ShadowMap::set_async_pipelines`], for the shadows in the light of
    /// fires.
    pub(super) const fn set_async_fires(&mut self, on: bool) {
        self.fire_passes.set_background(on);
    }

    /// Whether their pipelines are built.
    #[cfg(test)]
    pub(super) fn built_fires(&self) -> bool {
        self.fire_passes.built()
    }

    /// Whether [`Self::record_fires`] holds anything.
    #[cfg(test)]
    pub(super) const fn holds_fires(&self) -> bool {
        self.fires.is_some()
    }

    /// Lets go of what [`Self::record_fires`] holds.
    pub(super) fn drop_fires(&mut self) {
        self.fires = None;
    }

    /// The prepass's depth and its plain sampler (the air's
    /// fog reads it, `crate::fog`).
    pub(super) fn prepass_depth(&self) -> (Arc<ImageView>, Arc<Sampler>) {
        (
            Arc::clone(&self.prepass.receiver.view),
            Arc::clone(&self.sampler),
        )
    }

    /// The mask and the sampler the receivers read it with.
    pub(super) fn mask(&self) -> (Arc<ImageView>, Arc<Sampler>) {
        (Arc::clone(&self.mask), Arc::clone(&self.sampler))
    }

    /// Whether the prepass kept its rigid casters' plan under
    /// `key` ([`super::transmit::plan_key`] of [`view_frame`]): a frame
    /// repeating it gathers only the posed casters, as the cascades do.
    pub(super) fn kept(&self, key: &super::transmit::PlanKey) -> bool {
        self.prepass
            .indirect
            .as_ref()
            .is_some_and(|held| held.kept_counts(key).is_some())
    }

    /// Records the prepass of `terrain` and `casters` from `camera`, then the
    /// march toward the sun (`sun_travel`, the sun's direction of travel).
    /// `gpu` stamps the end of each (`EDEN_FRAME_TIMING`). `key` keeps the
    /// rigid casters' plan across frames (`None` rebuilds it).
    ///
    /// `shadows: false` records the prepass and the AO
    /// alone (the AO needs the prepass by itself, no
    /// contact shadows asked): the march still runs, one step at strength 0,
    /// so the mask holds the prepass's view depth the receivers match the AO
    /// by, and lit everywhere; no sun is needed.
    #[allow(
        clippy::too_many_arguments,
        reason = "the frame's inputs, as before, and the key"
    )]
    #[allow(
        clippy::too_many_lines,
        reason = "`record`'s steps in order, each named"
    )]
    pub(super) fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        camera: &CameraRelative,
        sun_travel: [f32; 3],
        extent: [u32; 2],
        (terrain, casters): (Option<&TerrainScene>, TakenCasters<'_>),
        (key, shadows): (Option<super::transmit::PlanKey>, bool),
        gpu: Option<&crate::gpu_timing::GpuTimer>,
    ) -> Result<Option<ContactFrame>, RenderError> {
        let toward = match (toward_sun(sun_travel), shadows) {
            (Some(toward), _) => toward,
            // The depth-only march casts nothing: any direction will do.
            (None, false) => DEPTH_ONLY_SUN,
            (None, true) => return Ok(None),
        };
        let (steps, strength) = if shadows {
            (STEPS, STRENGTH)
        } else {
            (1.0, 0.0)
        };
        let Some(inverse) = invert(widen_matrix(camera.view_proj)) else {
            return Ok(None);
        };
        let size = [extent[0].min(CONTACT_SIDE), extent[1].min(CONTACT_SIDE)];
        if size[0] == 0 || size[1] == 0 {
            return Ok(None);
        }
        let frame = view_frame(camera);
        // Terrain patches and casters alike culled to the camera (the
        // prepass replays the terrain's and the props' frustum culls).
        self.prepass
            .record_view(builder, &frame, size, terrain, (casters, key), |bounds| {
                in_view(&camera.view_proj, camera.camera_pos, bounds)
            })?;
        crate::gpu_timing::stamp(gpu, builder, "shadow contact prepass")?;

        let wh = [
            super::resources::extent_f32(size[0]),
            super::resources::extent_f32(size[1]),
        ];
        let mut inv = [[0.0_f32; 4]; 4];
        for (dst, src) in inv.iter_mut().zip(inverse) {
            for (d, s) in dst.iter_mut().zip(src) {
                *d = narrow(s);
            }
        }
        {
            // Behind the frame gate.
            let value = MarchUniform::new([camera.view_proj, inv], toward, wh, (steps, strength));
            self.prepass.device.frame_gate().write_value(
                &self.uniform,
                value,
                "write the contact uniform",
            )?;
        }
        march(
            builder,
            &self.framebuffer,
            &self.pipeline,
            &self.set,
            (size, wh),
        )?;
        // The march alone, then each AO pass its own stamp.
        crate::gpu_timing::stamp(gpu, builder, "shadow contact march")?;
        // GTAO on the same prepass, into `.z`.
        let inputs = gtao::FrameInputs {
            inv_view_proj: inv,
            size,
            px_scale: self.px_scale,
        };
        let ao = ao_enabled() && self.ao.record(builder, camera, inputs, gpu)?;
        Ok(Some(ContactFrame {
            view_proj: camera.view_proj,
            extent: wh,
            size,
            squeezed: size != extent,
            ao,
        }))
    }
}

/// The camera depth prepass alone, for the air's fog when the contact pass
/// did not draw one (shadows baked or off, `EDEN_CONTACT=0`, no sun). The
/// fog (`crate::fog`, analytic and volume alike) reads only the prepass
/// depth; without one it drew nothing at all. Built as [`Contact`]'s own
/// prepass is (the same caster set, cull and camera) but without the normal
/// target, so its depth is the one the dynamic mode's fog reads.
///
/// A second one holds the see-through parts alone
/// ([`ShadowMap::cloth_depth`]).
pub(super) struct FogPrepass {
    prepass: ShadowMap,
    /// The prepass's one depth layer as a 2-D view (the map's own view is
    /// the layered one the receivers sample).
    depth: Arc<ImageView>,
    sampler: Arc<Sampler>,
}

impl std::fmt::Debug for FogPrepass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FogPrepass").finish_non_exhaustive()
    }
}

impl FogPrepass {
    /// Allocates the prepass ([`Contact::new`]'s settings), without the
    /// normal target: the fog reads only the depth.
    pub(super) fn new(device: &RenderDevice) -> Result<Self, RenderError> {
        let prepass = prepass_map(device, false)?;
        let depth = prepass
            .framebuffers
            .first()
            .and_then(|framebuffer| framebuffer.attachments().last().cloned())
            .ok_or(RenderError::Vulkan {
                context: "take the fog prepass's depth",
                source: "the prepass has no framebuffer".into(),
            })?;
        Ok(Self {
            prepass,
            depth,
            sampler: super::resources::plain_sampler(device)?,
        })
    }

    /// The prepass's depth and its plain sampler.
    pub(super) fn depth(&self) -> (Arc<ImageView>, Arc<Sampler>) {
        (Arc::clone(&self.depth), Arc::clone(&self.sampler))
    }

    /// As [`ShadowMap::set_async_pipelines`].
    pub(super) fn set_async_pipelines(&mut self, on: bool) {
        self.prepass.set_async_pipelines(on);
    }

    /// As [`Contact::prepare_pipelines`].
    pub(super) fn prepare_pipelines(
        &mut self,
        terrain: bool,
        casters: &[ShadowCaster<'_>],
    ) -> Result<usize, RenderError> {
        self.prepass.prepare_pipelines(terrain, casters)
    }

    /// As [`Contact::kept`].
    pub(super) fn kept(&self, key: &super::transmit::PlanKey) -> bool {
        self.prepass
            .indirect
            .as_ref()
            .is_some_and(|held| held.kept_counts(key).is_some())
    }

    /// Records the prepass of `terrain` and `casters` from `camera` at
    /// `extent` (capped at [`CONTACT_SIDE`]); the extent drawn, `None` for
    /// an empty one. `gpu` stamps it with its label (`EDEN_FRAME_TIMING`).
    pub(super) fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        camera: &CameraRelative,
        extent: [u32; 2],
        casters: (Option<&TerrainScene>, TakenCasters<'_>),
        key: Option<super::transmit::PlanKey>,
        (gpu, label): (Option<&crate::gpu_timing::GpuTimer>, &'static str),
    ) -> Result<Option<[f32; 2]>, RenderError> {
        let size = [extent[0].min(CONTACT_SIDE), extent[1].min(CONTACT_SIDE)];
        if size[0] == 0 || size[1] == 0 {
            return Ok(None);
        }
        let (terrain, casters) = casters;
        self.prepass.record_view(
            builder,
            &view_frame(camera),
            size,
            terrain,
            (casters, key),
            |bounds| in_view(&camera.view_proj, camera.camera_pos, bounds),
        )?;
        crate::gpu_timing::stamp(gpu, builder, label)?;
        Ok(Some([
            super::resources::extent_f32(size[0]),
            super::resources::extent_f32(size[1]),
        ]))
    }
}

/// The camera prepass's map: [`CONTACT_SIDE`]², one layer, no bias, without
/// the faces that the colour passes discard, with
/// the normal target when `normals` (the contact march and the AO read it;
/// the fog does not).
fn prepass_map(device: &RenderDevice, normals: bool) -> Result<ShadowMap, RenderError> {
    let mut map = ShadowMap::new_inner(
        device,
        ShadowMode::Dynamic,
        ShadowSettings {
            size: CONTACT_SIDE,
            cascades: 1,
            depth_bias: 0.0,
            slope_bias: 0.0,
            // What the near plane cuts from the picture is not in its depth.
            pancake: false,
            ..ShadowSettings::SHIPPED
        },
        false,
        normals,
        false,
    )?;
    map.culls = true;
    Ok(map)
}

/// `post.vert` and `fragment` into `subpass`'s one attachment under `mask`.
fn full_screen_pipeline(
    device: &RenderDevice,
    subpass: Subpass,
    (name, spv): (&'static str, &[u8]),
    mask: ColorComponents,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let vk = device.device();
    let stages = vec![
        PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "post.vert")?),
        PipelineShaderStageCreateInfo::new(crate::shaders::entry_point(vk, name, spv)?),
    ];
    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        ["derive a full-screen layout", "create a full-screen layout"],
    )?;
    GraphicsPipeline::new(
        Arc::clone(vk),
        crate::pipeline_cache::of(vk),
        GraphicsPipelineCreateInfo {
            stages: stages.into_iter().collect(),
            vertex_input_state: Some(VertexInputState::default()),
            input_assembly_state: Some(InputAssemblyState::default()),
            viewport_state: Some(ViewportState::default()),
            // Depth bias dynamic (and inert), as the march's: the caster
            // passes after may set theirs while this is still bound.
            rasterization_state: Some(RasterizationState {
                depth_bias: Some(DepthBiasState::default()),
                ..Default::default()
            }),
            multisample_state: Some(MultisampleState::default()),
            color_blend_state: Some(ColorBlendState::with_attachment_states(
                1,
                ColorBlendAttachmentState {
                    color_write_mask: mask,
                    ..Default::default()
                },
            )),
            dynamic_state: [DynamicState::Viewport, DynamicState::DepthBias]
                .into_iter()
                .collect(),
            subpass: Some(subpass.into()),
            ..GraphicsPipelineCreateInfo::layout(layout)
        },
    )
    .map_err(RenderError::vulkan("create a full-screen pipeline"))
}

/// Records the march over `size` texels (`wh`, the same) of `framebuffer`.
fn march(
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    framebuffer: &Arc<Framebuffer>,
    pipeline: &Arc<GraphicsPipeline>,
    set: &Arc<DescriptorSet>,
    (size, wh): ([u32; 2], [f32; 2]),
) -> Result<(), RenderError> {
    builder
        .begin_render_pass(
            RenderPassBeginInfo {
                clear_values: vec![None],
                render_area_extent: size,
                ..RenderPassBeginInfo::framebuffer(Arc::clone(framebuffer))
            },
            SubpassBeginInfo {
                contents: SubpassContents::Inline,
                ..SubpassBeginInfo::default()
            },
        )
        .map_err(RenderError::vulkan("begin the contact march"))?
        .set_viewport(
            0,
            [Viewport {
                offset: [0.0, 0.0],
                extent: wh,
                depth_range: 0.0..=1.0,
            }]
            .into_iter()
            .collect(),
        )
        .map_err(RenderError::vulkan("set the contact viewport"))?
        .bind_pipeline_graphics(Arc::clone(pipeline))
        .map_err(RenderError::vulkan("bind the contact march"))?
        .bind_descriptor_sets(
            PipelineBindPoint::Graphics,
            Arc::clone(pipeline.layout()),
            0,
            Arc::clone(set),
        )
        .map_err(RenderError::vulkan("bind the contact set"))?;
    // SAFETY: a full-screen triangle from `gl_VertexIndex` (`post.vert`):
    // no vertex buffer is read.
    unsafe { builder.draw(3, 1, 0, 0) }.map_err(RenderError::vulkan("record the contact march"))?;
    builder
        .end_render_pass(SubpassEndInfo::default())
        .map_err(RenderError::vulkan("end the contact march"))?;
    Ok(())
}

/// The mask image, drawn and used as `usage` says, its framebuffer and the
/// march's subpass.
fn mask_target(
    device: &RenderDevice,
    [width, height]: [u32; 2],
    usage: ImageUsage,
) -> Result<(Arc<ImageView>, Arc<Framebuffer>, Subpass), RenderError> {
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: MASK_FORMAT,
            extent: [width, height, 1],
            usage: ImageUsage::COLOR_ATTACHMENT | usage,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate the contact mask"))?;
    let mask =
        ImageView::new_default(image).map_err(RenderError::vulkan("view the contact mask"))?;
    let render_pass: Arc<RenderPass> = vulkano::single_pass_renderpass!(
        Arc::clone(device.device()),
        attachments: {
            mask: {
                format: MASK_FORMAT,
                samples: 1,
                load_op: DontCare,
                store_op: Store,
            },
        },
        pass: { color: [mask], depth_stencil: {} },
    )
    .map_err(RenderError::vulkan("create the contact render pass"))?;
    let framebuffer = Framebuffer::new(
        Arc::clone(&render_pass),
        FramebufferCreateInfo {
            attachments: vec![Arc::clone(&mask)],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the contact framebuffer"))?;
    let subpass = Subpass::from(render_pass, 0).ok_or(RenderError::Vulkan {
        context: "take the contact subpass",
        source: "the contact render pass has no subpass 0".into(),
    })?;
    Ok((mask, framebuffer, subpass))
}

/// The march: a full-screen triangle (`post.vert`) and `contact.frag`.
fn march_pipeline(
    device: &RenderDevice,
    subpass: Subpass,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let vk = device.device();
    let stages = vec![
        PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "post.vert")?),
        PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "contact.frag")?),
    ];
    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        ["derive the contact layout", "create the contact layout"],
    )?;
    GraphicsPipeline::new(
        Arc::clone(vk),
        crate::pipeline_cache::of(vk),
        GraphicsPipelineCreateInfo {
            stages: stages.into_iter().collect(),
            vertex_input_state: Some(VertexInputState::default()),
            input_assembly_state: Some(InputAssemblyState::default()),
            viewport_state: Some(ViewportState::default()),
            // Depth bias dynamic (and inert: no depth attachment) only so the
            // caster passes recorded after this one may set theirs while it
            // is still the bound pipeline (`begin_cascade`).
            rasterization_state: Some(RasterizationState {
                depth_bias: Some(DepthBiasState::default()),
                ..Default::default()
            }),
            multisample_state: Some(MultisampleState::default()),
            // (lit, depth) only: `.z` is the AO's, written after.
            color_blend_state: Some(ColorBlendState::with_attachment_states(
                1,
                ColorBlendAttachmentState {
                    color_write_mask: ColorComponents::R | ColorComponents::G,
                    ..Default::default()
                },
            )),
            dynamic_state: [DynamicState::Viewport, DynamicState::DepthBias]
                .into_iter()
                .collect(),
            subpass: Some(subpass.into()),
            ..GraphicsPipelineCreateInfo::layout(layout)
        },
    )
    .map_err(RenderError::vulkan("create the contact pipeline"))
}

/// The prepass's box: the camera itself (no light box to fit).
pub(super) const fn view_frame(camera: &CameraRelative) -> ShadowFrame {
    ShadowFrame {
        view_proj: camera.view_proj,
        origin: camera.camera_pos,
        radius: 0.0,
        texel_world: 0.0,
        axes: [[0.0; 3]; 3],
        depth: [0.0, 0.0],
        pancake: false,
        seen: None,
    }
}

/// Whether the world box `bounds` can be in the camera's view: not wholly
/// outside one side plane, nor wholly behind the eye (`view_proj` takes points
/// relative to `eye`). Conservative, as the scene's own frustum cull.
///
/// FMA behind a runtime check only: on a CPU
/// with FMA the body runs compiled for it, so its `mul_add`s are single
/// instructions instead of the C runtime's `fma` / `fmaf` calls. A fused
/// multiply-add is exact either way, so both give the same answer.
pub(crate) fn in_view(
    view_proj: &[[f32; 4]; 4],
    eye: [f32; 3],
    bounds: ([f32; 3], [f32; 3]),
) -> bool {
    #[cfg(target_arch = "x86_64")]
    if fma_on() {
        // SAFETY: `fma_on` checked that this CPU has FMA, the only feature
        // `in_view_fma` is compiled for.
        return unsafe { in_view_fma(view_proj, eye, bounds) };
    }
    in_view_body(view_proj, eye, bounds)
}

/// Whether this CPU has FMA, detected once: the one check every
/// runtime-dispatched FMA body in the crate asks.
#[cfg(target_arch = "x86_64")]
pub(crate) fn fma_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::arch::is_x86_feature_detected!("fma"))
}

/// [`in_view_body`] compiled with FMA.
///
/// # Safety
///
/// The CPU must have FMA ([`fma_on`]).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "fma")]
unsafe fn in_view_fma(
    view_proj: &[[f32; 4]; 4],
    eye: [f32; 3],
    bounds: ([f32; 3], [f32; 3]),
) -> bool {
    in_view_body(view_proj, eye, bounds)
}

/// [`in_view`]'s test.
#[allow(
    clippy::inline_always,
    reason = "inlined into the FMA-enabled caller, so the body is compiled with FMA"
)]
#[inline(always)]
fn in_view_body(
    view_proj: &[[f32; 4]; 4],
    eye: [f32; 3],
    (min, max): ([f32; 3], [f32; 3]),
) -> bool {
    let mut outside = [true; 5];
    for corner in 0..8_u8 {
        let p = [
            if corner & 1 == 0 { min[0] } else { max[0] } - eye[0],
            if corner & 2 == 0 { min[1] } else { max[1] } - eye[1],
            if corner & 4 == 0 { min[2] } else { max[2] } - eye[2],
        ];
        let [c0, c1, c2, c3] = *view_proj;
        let row =
            |a: f32, b: f32, c: f32, d: f32| a.mul_add(p[0], b.mul_add(p[1], c.mul_add(p[2], d)));
        let x = row(c0[0], c1[0], c2[0], c3[0]);
        let y = row(c0[1], c1[1], c2[1], c3[1]);
        let w = row(c0[3], c1[3], c2[3], c3[3]);
        for (slot, out) in outside
            .iter_mut()
            .zip([x < -w, x > w, y < -w, y > w, w <= 0.0])
        {
            *slot &= out;
        }
    }
    !outside.iter().any(|&o| o)
}

/// The unit direction toward the sun from its direction of travel (flipped
/// to travel downward first, as `fit_sun_box` does).
fn toward_sun(sun_travel: [f32; 3]) -> Option<[f32; 3]> {
    let travel = normalize(widen(sun_travel))?;
    let up = if travel[2] < 0.0 {
        travel
    } else {
        [-travel[0], -travel[1], -travel[2]]
    };
    Some([narrow(up[0]), narrow(up[1]), narrow(up[2])])
}

/// The depth-only march's direction (straight up, game `-Z`); its
/// strength is 0, so it shades nothing.
const DEPTH_ONLY_SUN: [f32; 3] = [0.0, 0.0, -1.0];

/// The march's block before the first frame: nothing drawn reads it.
const fn march_inactive() -> MarchUniform {
    MarchUniform {
        view_proj: [[0.0; 4]; 4],
        inv_view_proj: [[0.0; 4]; 4],
        sun: [0.0; 4],
        ray: [0.0; 4],
        fade: [0.0; 4],
        bias: [0.0; 4],
        size: [1.0, 1.0, 1.0, 1.0],
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, target_arch = "x86_64"))]
mod fma_tests {
    use super::{fma_on, in_view_body, in_view_fma};

    /// **The FMA-compiled `in_view` answers as the plain body
    /// does** (whose `mul_add`s are the C runtime's `fmaf`) over 20,000
    /// random view matrices, eyes and boxes at three scales, so many land
    /// near a plane. **Skipped (passes without testing) on a CPU without
    /// FMA**, where only the plain body can run.
    ///
    /// Fails on an FMA body that is not the plain body's arithmetic (a
    /// reordered sum, a split multiply-add). A fused multiply-add is correctly
    /// rounded in both, so every intermediate is the same bits.
    #[test]
    fn the_fma_view_test_answers_as_the_plain_one() {
        if !fma_on() {
            return;
        }
        let mut seed = 0x1F_A5EE_u64;
        let mut next = move || {
            seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = seed;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            #[expect(clippy::cast_precision_loss, reason = "a test's random fraction")]
            let unit = ((z ^ (z >> 31)) >> 11) as f32 / (1_u64 << 53) as f32;
            unit * 2.0 - 1.0
        };
        let mut kept = 0_u32;
        for at in 0..20_000_u32 {
            let scale = [1.0_f32, 100.0, 10_000.0][usize::try_from(at % 3).expect("small")];
            let view_proj: [[f32; 4]; 4] =
                std::array::from_fn(|_| std::array::from_fn(|_| next() * 2.0));
            let eye: [f32; 3] = std::array::from_fn(|_| next() * scale);
            let a: [f32; 3] = std::array::from_fn(|_| next() * scale);
            let b: [f32; 3] = std::array::from_fn(|_| next() * scale);
            let min = std::array::from_fn(|k| a[k].min(b[k]));
            let max = std::array::from_fn(|k| a[k].max(b[k]));
            let plain = in_view_body(&view_proj, eye, (min, max));
            // SAFETY: `fma_on` returned true above.
            let fused = unsafe { in_view_fma(&view_proj, eye, (min, max)) };
            assert_eq!(fused, plain, "{view_proj:?} {eye:?} {min:?} {max:?}");
            kept += u32::from(plain);
        }
        assert!(
            kept > 1_000 && kept < 19_000,
            "both answers exercised: {kept}"
        );
    }
}

#[cfg(test)]
mod prepass_tests {
    use super::{FogPrepass, prepass_map};
    use crate::gpu_tests::device_or_skip;

    /// **The fog's prepass carries no normal target** (the fog reads only the
    /// depth; the target is a `CONTACT_SIDE`² RGBA8 image, 64 MiB), and its
    /// depth is still a 2-D view the fog's `sampler2D` takes; the contact's
    /// own prepass keeps its normals. **Fails if** the fog prepass is built as
    /// the contact's, normals and all.
    #[test]
    fn the_fog_prepass_allocates_no_normal_target() {
        let Some(device) = device_or_skip("the fog prepass's targets") else {
            return;
        };
        let fog = FogPrepass::new(&device).expect("the fog prepass");
        assert!(fog.prepass.normal_view().is_none(), "no normal target");
        assert_eq!(
            fog.depth().0.view_type(),
            vulkano::image::view::ImageViewType::Dim2d
        );
        let contact = prepass_map(&device, true).expect("the contact prepass");
        assert!(contact.normal_view().is_some());
    }
}
