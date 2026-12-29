//! **The client's distortion** (a drink's post-process override).
//!
//! When the override's distort is live, post-processing combines the frame with
//! the distorting add/mod2 tint combine instead of the plain tint one. Its
//! pixel shader is the tint's. Its geometry is the post models' tessellated
//! geoset, a 40 × 40 vertex grid over the screen (`i / 39` on both axes, two
//! triangles a cell). Its vertex shader moves each grid point and keeps its
//! texture coordinates, so the frame is drawn back over itself warped
//! (`distort.vert`). The grid's edges stay put, so the warped frame still
//! covers the screen.
//!
//! Eden: [`DistortPass::record`] copies the target into a scratch image,
//! then draws the grid over the target sampling it. It runs after the motion
//! blur and before the tint, which is per pixel and so commutes with the
//! warp. The sampler clamps.

use std::sync::Arc;

use vulkano::{
    buffer::BufferContents,
    command_buffer::{
        AutoCommandBufferBuilder, CopyImageInfo, PrimaryAutoCommandBuffer, RenderPassBeginInfo,
        SubpassBeginInfo, SubpassContents, SubpassEndInfo,
    },
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    image::{Image, ImageCreateInfo, ImageType, ImageUsage, sampler::Sampler, view::ImageView},
    memory::allocator::AllocationCreateInfo,
    pipeline::{
        GraphicsPipeline, Pipeline, PipelineBindPoint, PipelineShaderStageCreateInfo,
        graphics::viewport::Viewport,
    },
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
};

use crate::{device::RenderDevice, error::RenderError, post::PostDistort};

/// The grid's cells a side (40 points, `i / 39`).
const CELLS: u32 = 39;
/// The grid's vertices: two triangles a cell (`distort.vert`).
const VERTICES: u32 = CELLS * CELLS * 6;

/// `Push` in `distort.vert`.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct DistortPush {
    amount: f32,
    frequency: f32,
    phase: f32,
    pad: f32,
}

/// The scratch copy kept for one target image.
struct Scratch {
    /// The target it was made for.
    target: Arc<Image>,
    framebuffer: Arc<Framebuffer>,
    /// The frame as it stood before the warp.
    image: Arc<Image>,
    set: Arc<DescriptorSet>,
}

/// The distortion pass over targets of one colour format.
pub struct DistortPass {
    device: RenderDevice,
    pipeline: Arc<GraphicsPipeline>,
    render_pass: Arc<RenderPass>,
    sampler: Arc<Sampler>,
    scratch: Option<Scratch>,
}

impl std::fmt::Debug for DistortPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DistortPass").finish_non_exhaustive()
    }
}

impl DistortPass {
    /// The pass for `format` targets: one colour attachment, loaded and
    /// stored.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pass, shader, layout, pipeline or
    /// sampler failure.
    pub fn new(device: &RenderDevice, format: Format) -> Result<Self, RenderError> {
        let vk = device.device();
        let render_pass = vulkano::single_pass_renderpass!(
            Arc::clone(vk),
            attachments: {
                color: { format: format, samples: 1, load_op: Load, store_op: Store },
            },
            pass: { color: [color], depth_stencil: {} },
        )
        .map_err(RenderError::vulkan("create the distort pass"))?;
        let subpass = Subpass::from(Arc::clone(&render_pass), 0).ok_or(RenderError::Vulkan {
            context: "take the first subpass",
            source: "the distort pass has no subpass 0".into(),
        })?;
        let stages = [
            PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "distort.vert")?),
            PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "distort.frag")?),
        ];
        let pipeline = crate::pipeline_util::fullscreen_pipeline(
            device,
            stages,
            &subpass,
            [
                "derive the distort pipeline layout",
                "create the distort pipeline layout",
                "create the distort pipeline",
            ],
        )?;
        Ok(Self {
            device: device.clone(),
            pipeline,
            render_pass,
            sampler: crate::texture::linear_clamped_sampler(device)?,
            scratch: None,
        })
    }

    /// Copies `target` (its pass has ended; it needs
    /// `COLOR_ATTACHMENT | TRANSFER_SRC` usage and this pass's format) into
    /// the scratch image, then draws it back over `target` through the
    /// moved grid.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation, set, pass or recording
    /// failure.
    pub fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        target: &Arc<Image>,
        distort: PostDistort,
    ) -> Result<(), RenderError> {
        if self
            .scratch
            .as_ref()
            .is_none_or(|held| !Arc::ptr_eq(&held.target, target))
        {
            self.scratch = Some(self.scratch_for(target)?);
        }
        let Some(scratch) = self.scratch.as_ref() else {
            return Ok(());
        };
        builder
            .copy_image(CopyImageInfo::images(
                Arc::clone(target),
                Arc::clone(&scratch.image),
            ))
            .map_err(RenderError::vulkan("copy the frame for the distortion"))?;
        let [w, h, _] = target.extent();
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None],
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(&scratch.framebuffer))
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the distort pass"))?
            .set_viewport(
                0,
                [Viewport {
                    offset: [0.0, 0.0],
                    extent: [side(w)?, side(h)?],
                    depth_range: 0.0..=1.0,
                }]
                .into_iter()
                .collect(),
            )
            .map_err(RenderError::vulkan("set the distort viewport"))?
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the distort pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(self.pipeline.layout()),
                0,
                Arc::clone(&scratch.set),
            )
            .map_err(RenderError::vulkan("bind the distort set"))?
            .push_constants(
                Arc::clone(self.pipeline.layout()),
                0,
                DistortPush {
                    amount: distort.amount,
                    frequency: distort.frequency,
                    phase: distort.phase,
                    pad: 0.0,
                },
            )
            .map_err(RenderError::vulkan("push the distort constants"))?;
        // SAFETY: the grid's vertices come from `gl_VertexIndex`
        // (`distort.vert`): no vertex buffer is read; the set's one image is
        // the scratch copy, which no pass writes while this one runs.
        unsafe { builder.draw(VERTICES, 1, 0, 0) }
            .map_err(RenderError::vulkan("record the distortion"))?;
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the distort pass"))?;
        Ok(())
    }

    /// A scratch image, framebuffer and set for `target`.
    fn scratch_for(&self, target: &Arc<Image>) -> Result<Scratch, RenderError> {
        let image = Image::new(
            self.device.memory_allocator(),
            ImageCreateInfo {
                image_type: ImageType::Dim2d,
                format: target.format(),
                extent: target.extent(),
                usage: ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .map_err(RenderError::vulkan("allocate the distort scratch image"))?;
        let view = ImageView::new_default(Arc::clone(&image))
            .map_err(RenderError::vulkan("view the distort scratch image"))?;
        let framebuffer = Framebuffer::new(
            Arc::clone(&self.render_pass),
            FramebufferCreateInfo {
                attachments: vec![
                    ImageView::new_default(Arc::clone(target))
                        .map_err(RenderError::vulkan("view the distort target"))?,
                ],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the distort framebuffer"))?;
        let set_layout =
            self.pipeline
                .layout()
                .set_layouts()
                .first()
                .ok_or(RenderError::Vulkan {
                    context: "take the distort set layout",
                    source: "distort.frag declares no set 0".into(),
                })?;
        let set = DescriptorSet::new(
            self.device.descriptor_set_allocator(),
            Arc::clone(set_layout),
            [WriteDescriptorSet::image_view_sampler(
                0,
                view,
                Arc::clone(&self.sampler),
            )],
            [],
        )
        .map_err(RenderError::vulkan("create the distort set"))?;
        Ok(Scratch {
            target: Arc::clone(target),
            framebuffer,
            image,
            set,
        })
    }
}

/// `value` as a viewport side, losslessly.
fn side(value: u32) -> Result<f32, RenderError> {
    u16::try_from(value.max(1))
        .map(f32::from)
        .map_err(|_| RenderError::Vulkan {
            context: "size the distort viewport",
            source: format!("a {value}-texel side does not fit a viewport").into(),
        })
}
