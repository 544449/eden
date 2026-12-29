//! Eden's own (the client has none, GWToolbox draws a shadow cube for a light): shadows in the
//! light of fires and glowing things ([`crate::point_lights`]), found in the camera prepass
//! (`light_shadow.frag`). The passes that take the lights keep them exact; the contact mask's `.w`
//! says how much of them is left at a pixel.
//!
//! Only what the picture shows casts, and each thing is taken to be
//! [`THICKNESS`] deep. A ray for each of the four lights that give a pixel
//! most, at half the prepass's sides; then a mean of the same surface's texels,
//! and the widening into the mask. No frame before is asked: nothing trails.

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
        GraphicsPipeline, Pipeline, PipelineBindPoint, graphics::color_blend::ColorComponents,
        graphics::viewport::Viewport,
    },
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
};

use super::{MASK_FORMAT, full_screen_pipeline};
use crate::{
    device::RenderDevice, error::RenderError, lazy_pipelines::LazyPipelines,
    mesh::registry::BuildSite, point_lights::PointLightUniform, terrain::pass::CameraRelative,
};

/// Steps along a ray.
const STEPS: f32 = 16.0;
/// How deep what casts is taken to be: a person, a post.
const THICKNESS: f32 = 40.0;
/// Nothing this near a light that is carried casts in it, from the hand to the
/// feet and the head.
const CARRIED_CLEAR: f32 = 64.0;
/// What is this close to the picture's edge casts less, uv.
const EDGE_FADE: f32 = 0.05;
/// (what is left, view depth).
const LEFT_FORMAT: Format = Format::R16G16_SFLOAT;

/// `Fires` in `light_shadow.frag` and `light_shadow_smooth.frag`, std140.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct FiresUniform {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    size: [f32; 4],
    march: [f32; 4],
}

/// `Smooth` in `light_shadow_smooth.frag`.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct SmoothPush {
    widen: i32,
}

/// What the pass reads and writes.
pub(super) struct Inputs<'a> {
    pub(super) depth: &'a Arc<ImageView>,
    pub(super) normals: &'a Arc<ImageView>,
    pub(super) sampler: &'a Arc<Sampler>,
    /// The lights as the receivers have them.
    pub(super) lights: &'a Subbuffer<PointLightUniform>,
    /// The contact mask, whose `.w` is written.
    pub(super) mask: &'a Arc<ImageView>,
}

/// One full-screen draw.
struct Step {
    pipeline: Arc<GraphicsPipeline>,
    set: Arc<DescriptorSet>,
    into: Arc<Framebuffer>,
    /// The smoothing's push, of its two draws.
    push: Option<SmoothPush>,
    /// Half the prepass's sides.
    half: bool,
}

/// The three draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Draw {
    March,
    Smooth,
    /// Into the mask.
    Widen,
}

/// What the passes are before the prepass's size and the lights are known:
/// their render passes and pipelines.
#[derive(Debug)]
pub(super) struct FirePasses {
    own: Arc<RenderPass>,
    mask: Arc<RenderPass>,
    pipelines: LazyPipelines<Draw>,
}

impl FirePasses {
    /// The render passes; no pipeline yet.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a failed render pass.
    pub(super) fn new(device: &RenderDevice) -> Result<Self, RenderError> {
        let own = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                left: { format: LEFT_FORMAT, samples: 1, load_op: DontCare, store_op: Store },
            },
            pass: { color: [left], depth_stencil: {} },
        )
        .map_err(RenderError::vulkan("create the fires' shadow pass"))?;
        let mask = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                mask: { format: MASK_FORMAT, samples: 1, load_op: Load, store_op: Store },
            },
            pass: { color: [mask], depth_stencil: {} },
        )
        .map_err(RenderError::vulkan("create the fires' shadow mask pass"))?;
        Ok(Self {
            own,
            mask,
            pipelines: LazyPipelines::named("fires' shadows"),
        })
    }

    /// As [`super::ShadowMap::set_async_pipelines`].
    pub(super) const fn set_background(&mut self, on: bool) {
        self.pipelines.set_background(on);
    }

    /// Has a worker build the pipelines, so they are there when the first fire
    /// comes into view; nothing where a record builds its own.
    ///
    /// # Errors
    ///
    /// As [`Self::ready`].
    pub(super) fn ahead(&self, device: &RenderDevice) -> Result<(), RenderError> {
        let shared = device.mesh_pipelines_shared();
        let background = self.pipelines.background();
        if background.unwrap_or_else(|| shared.records_off_thread()) {
            self.ready(device)?;
        }
        Ok(())
    }

    /// The pipelines, in the order they draw; `None` while a worker builds
    /// one.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pipeline built here.
    pub(super) fn ready(
        &self,
        device: &RenderDevice,
    ) -> Result<Option<[Arc<GraphicsPipeline>; 3]>, RenderError> {
        let [march, smooth, widen] =
            [Draw::March, Draw::Smooth, Draw::Widen].map(|draw| self.pipeline(device, draw));
        let (march, smooth, widen) = (march?, smooth?, widen?);
        Ok(march
            .zip(smooth)
            .zip(widen)
            .map(|((march, smooth), widen)| [march, smooth, widen]))
    }

    /// Whether all are built; asks for none.
    #[cfg(test)]
    pub(super) fn built(&self) -> bool {
        [Draw::March, Draw::Smooth, Draw::Widen]
            .iter()
            .all(|draw| self.pipelines.get(draw).is_some())
    }

    fn pipeline(
        &self,
        device: &RenderDevice,
        draw: Draw,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        let (pass, channels) = match draw {
            Draw::March | Draw::Smooth => (&self.own, ColorComponents::all()),
            Draw::Widen => (&self.mask, ColorComponents::A),
        };
        let shader = match draw {
            Draw::March => (
                "light_shadow.frag",
                &include_bytes!("../../../shaders/light_shadow.frag.spv")[..],
            ),
            Draw::Smooth | Draw::Widen => (
                "light_shadow_smooth.frag",
                &include_bytes!("../../../shaders/light_shadow_smooth.frag.spv")[..],
            ),
        };
        let (on, pass) = (device.clone(), Arc::clone(pass));
        let build = move || {
            let subpass = Subpass::from(pass, 0).ok_or(RenderError::Vulkan {
                context: "take a fires' shadow subpass",
                source: "the render pass has no subpass 0".into(),
            })?;
            full_screen_pipeline(&on, subpass, shader, channels)
        };
        let counter = (device.mesh_pipelines_shared(), BuildSite::Record);
        self.pipelines.get_or_build(draw, counter, Box::new(build))
    }
}

/// The passes and their pictures, for a prepass `size`d so.
pub(super) struct FireShadows {
    gate: Arc<crate::frame_gate::FrameGate>,
    uniform: Subbuffer<FiresUniform>,
    steps: [Step; 3],
    size: [u32; 2],
}

impl std::fmt::Debug for FireShadows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FireShadows")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl FireShadows {
    /// The passes over `inputs`, of which `size` texels are drawn, by
    /// `passes`' pipelines ([`FirePasses::ready`]).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a failed allocation.
    pub(super) fn new(
        device: &RenderDevice,
        inputs: &Inputs<'_>,
        size: [u32; 2],
        passes: &FirePasses,
        [march, smoothing, widening]: [Arc<GraphicsPipeline>; 3],
    ) -> Result<Self, RenderError> {
        let half = size.map(half_of);
        let marched = picture(device, half)?;
        let smooth = picture(device, half)?;
        let uniform = super::super::resources::host_uniform(device, inactive())?;
        let image = |binding, view: &Arc<ImageView>| {
            WriteDescriptorSet::image_view_sampler(
                binding,
                Arc::clone(view),
                Arc::clone(inputs.sampler),
            )
        };
        let block = || WriteDescriptorSet::buffer(0, uniform.clone());
        let step = |(pass, view): (&Arc<RenderPass>, &Arc<ImageView>),
                    pipeline,
                    (writes, push, half): (_, Option<SmoothPush>, bool)| {
            let set = set_of(device, &pipeline, writes)?;
            let into = Framebuffer::new(
                Arc::clone(pass),
                FramebufferCreateInfo {
                    attachments: vec![Arc::clone(view)],
                    ..Default::default()
                },
            )
            .map_err(RenderError::vulkan("create a fires' shadow framebuffer"))?;
            Ok::<_, RenderError>(Step {
                pipeline,
                set,
                into,
                push,
                half,
            })
        };
        let marching = vec![
            block(),
            image(1, inputs.depth),
            image(2, inputs.normals),
            WriteDescriptorSet::buffer(3, inputs.lights.clone()),
        ];
        let reads = |left: &Arc<ImageView>| {
            vec![
                block(),
                image(1, left),
                image(2, inputs.normals),
                image(3, inputs.depth),
            ]
        };
        let widen = |widen| Some(SmoothPush { widen });
        let steps = [
            step((&passes.own, &marched), march, (marching, None, true))?,
            step(
                (&passes.own, &smooth),
                smoothing,
                (reads(&marched), widen(0), true),
            )?,
            step(
                (&passes.mask, inputs.mask),
                widening,
                (reads(&smooth), widen(1), false),
            )?,
        ];
        Ok(Self {
            gate: Arc::clone(device.frame_gate()),
            uniform,
            steps,
            size,
        })
    }

    /// The prepass's extent these pictures are for.
    pub(super) const fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Records the passes for what `camera` sees, `inverse` its matrix's
    /// inverse. The lights' block must be written before the frame is
    /// submitted.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a command cannot be recorded.
    pub(super) fn record(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        camera: &CameraRelative,
        inverse: [[f32; 4]; 4],
        gpu: Option<&crate::gpu_timing::GpuTimer>,
    ) -> Result<(), RenderError> {
        let [width, height] = self.size.map(super::super::resources::extent_f32);
        let [x, y, z] = camera.camera_pos;
        let value = FiresUniform {
            view_proj: camera.view_proj,
            inv_view_proj: inverse,
            eye: [x, y, z, THICKNESS],
            size: [width, height, width.recip(), height.recip()],
            march: [STEPS, CARRIED_CLEAR, EDGE_FADE, 0.0],
        };
        self.gate
            .write_value(&self.uniform, value, "write the fires' shadow block")?;
        for step in &self.steps {
            let area = if step.half {
                self.size.map(half_of)
            } else {
                self.size
            };
            let layout = step.pipeline.layout();
            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values: vec![None],
                        render_area_extent: area,
                        ..RenderPassBeginInfo::framebuffer(Arc::clone(&step.into))
                    },
                    SubpassBeginInfo {
                        contents: SubpassContents::Inline,
                        ..SubpassBeginInfo::default()
                    },
                )
                .map_err(RenderError::vulkan("begin a fires' shadow pass"))?
                .set_viewport(
                    0,
                    [Viewport {
                        offset: [0.0, 0.0],
                        extent: area.map(super::super::resources::extent_f32),
                        depth_range: 0.0..=1.0,
                    }]
                    .into_iter()
                    .collect(),
                )
                .map_err(RenderError::vulkan("set the fires' shadow viewport"))?
                // Dynamic in `full_screen_pipeline`, and inert.
                .set_depth_bias(0.0, 0.0, 0.0)
                .map_err(RenderError::vulkan("set the fires' shadow depth bias"))?
                .bind_pipeline_graphics(Arc::clone(&step.pipeline))
                .map_err(RenderError::vulkan("bind the fires' shadow pipeline"))?
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    Arc::clone(layout),
                    0,
                    Arc::clone(&step.set),
                )
                .map_err(RenderError::vulkan("bind the fires' shadow set"))?;
            if let Some(push) = step.push {
                builder
                    .push_constants(Arc::clone(layout), 0, push)
                    .map_err(RenderError::vulkan("push the fires' shadow step"))?;
            }
            // SAFETY: a full-screen triangle from `gl_VertexIndex`
            // (`post.vert`): no vertex buffer is read.
            unsafe { builder.draw(3, 1, 0, 0) }
                .map_err(RenderError::vulkan("record a fires' shadow pass"))?;
            builder
                .end_render_pass(SubpassEndInfo::default())
                .map_err(RenderError::vulkan("end a fires' shadow pass"))?;
        }
        crate::gpu_timing::stamp(gpu, builder, "fires' shadows")
    }
}

/// Half of `side`, its last texel included.
const fn half_of(side: u32) -> u32 {
    side.div_ceil(2)
}

fn set_of(
    device: &RenderDevice,
    pipeline: &Arc<GraphicsPipeline>,
    writes: Vec<WriteDescriptorSet>,
) -> Result<Arc<DescriptorSet>, RenderError> {
    let layouts = pipeline.layout().set_layouts();
    let layout = layouts.first().ok_or(RenderError::Vulkan {
        context: "take the fires' shadow set layout",
        source: "the shader declares no set 0".into(),
    })?;
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(layout),
        writes,
        [],
    )
    .map_err(RenderError::vulkan("create a fires' shadow set"))
}

fn picture(
    device: &RenderDevice,
    [width, height]: [u32; 2],
) -> Result<Arc<ImageView>, RenderError> {
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: LEFT_FORMAT,
            extent: [width.max(1), height.max(1), 1],
            usage: ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate a fires' shadow picture"))?;
    ImageView::new_default(image).map_err(RenderError::vulkan("view a fires' shadow picture"))
}

/// The block before the first frame: nothing drawn reads it.
const fn inactive() -> FiresUniform {
    FiresUniform {
        view_proj: [[0.0; 4]; 4],
        inv_view_proj: [[0.0; 4]; 4],
        eye: [0.0; 4],
        size: [1.0; 4],
        march: [0.0; 4],
    }
}

#[cfg(test)]
pub(super) mod tests;
