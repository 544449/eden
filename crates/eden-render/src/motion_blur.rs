//! **The client's motion blur**.
//!
//! When the client's motion blur is on (a live override with amount `> 1/512`,
//! and the post effects on), it draws the last frame's picture over the world's
//! (`motion_blur.frag`: the history's RGB, alpha `a`, coordinates `uv · (1 −
//! 2h) + h`, `h = (b − 1) / 2`), and this frame becomes the next one's history.
//! So each frame is `mix(frame, zoomed history, a)` over its own past, a
//! feedback blur.
//!
//! Eden: [`MotionBlurPass::record`] over the world's one-sample image (the
//! window, before FXAA and the tint, as the client) or the read-back
//! image (headless, before the tint). The history is copied from the target
//! after the blend. **Eden divergence:** the client copies the frame into its
//! history every frame on this path, so the first blurred frame blends the
//! frame before it. Eden keeps no history while no blur is drawn, and seeds it
//! with the current frame on the first blurred one (that frame is drawn
//! unblurred). Assumed: the blend is SRCALPHA / INVSRCALPHA; the sampler
//! clamps.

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
        graphics::{
            color_blend::{AttachmentBlend, BlendFactor, BlendOp},
            viewport::Viewport,
        },
    },
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
};

use crate::{device::RenderDevice, error::RenderError, post::PostMotionBlur};

/// `Push` in `motion_blur.frag`.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct MotionBlurPush {
    amount: f32,
    zoom: f32,
}

/// The history kept for one target image.
struct History {
    /// The target it was made for.
    target: Arc<Image>,
    framebuffer: Arc<Framebuffer>,
    /// The frame kept for the next blend.
    image: Arc<Image>,
    set: Arc<DescriptorSet>,
    /// The history holds a frame (copied after a blend, or seeded).
    seeded: bool,
}

/// The motion blur pass over targets of one colour format.
pub struct MotionBlurPass {
    device: RenderDevice,
    pipeline: Arc<GraphicsPipeline>,
    render_pass: Arc<RenderPass>,
    sampler: Arc<Sampler>,
    history: Option<History>,
}

impl std::fmt::Debug for MotionBlurPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MotionBlurPass").finish_non_exhaustive()
    }
}

impl MotionBlurPass {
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
        .map_err(RenderError::vulkan("create the motion blur pass"))?;
        let subpass = Subpass::from(Arc::clone(&render_pass), 0).ok_or(RenderError::Vulkan {
            context: "take the first subpass",
            source: "the motion blur pass has no subpass 0".into(),
        })?;
        let stages = [
            PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "fxaa.vert")?),
            PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "motion_blur.frag")?),
        ];
        // Assumed: SRCALPHA / INVSRCALPHA (module docs).
        let blend = AttachmentBlend {
            src_color_blend_factor: BlendFactor::SrcAlpha,
            dst_color_blend_factor: BlendFactor::OneMinusSrcAlpha,
            color_blend_op: BlendOp::Add,
            src_alpha_blend_factor: BlendFactor::SrcAlpha,
            dst_alpha_blend_factor: BlendFactor::OneMinusSrcAlpha,
            alpha_blend_op: BlendOp::Add,
        };
        let pipeline = crate::pipeline_util::fullscreen(
            device,
            stages,
            (&subpass, Some(blend), None),
            [
                "derive the motion blur pipeline layout",
                "create the motion blur pipeline layout",
                "create the motion blur pipeline",
            ],
        )?;
        Ok(Self {
            device: device.clone(),
            pipeline,
            render_pass,
            sampler: crate::texture::linear_clamped_sampler(device)?,
            history: None,
        })
    }

    /// No blur this frame: the history goes stale, so the next blurred
    /// frame seeds it again.
    pub fn rest(&mut self) {
        if let Some(history) = self.history.as_mut() {
            history.seeded = false;
        }
    }

    /// Blends the history over `target` (its pass has ended; it needs
    /// `COLOR_ATTACHMENT | TRANSFER_SRC` usage and this pass's format), then
    /// copies `target` into the history.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation, set, pass or recording
    /// failure.
    pub fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        target: &Arc<Image>,
        blur: PostMotionBlur,
    ) -> Result<(), RenderError> {
        if self
            .history
            .as_ref()
            .is_none_or(|held| !Arc::ptr_eq(&held.target, target))
        {
            self.history = Some(self.history_for(target)?);
        }
        let Some(history) = self.history.as_mut() else {
            return Ok(());
        };
        let copy = |builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>| {
            builder
                .copy_image(CopyImageInfo::images(
                    Arc::clone(target),
                    Arc::clone(&history.image),
                ))
                .map(|_| ())
                .map_err(RenderError::vulkan("copy the motion blur history"))
        };
        if !history.seeded {
            copy(builder)?;
            history.seeded = true;
            return Ok(());
        }
        let [w, h, _] = target.extent();
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None],
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(&history.framebuffer))
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the motion blur pass"))?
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
            .map_err(RenderError::vulkan("set the motion blur viewport"))?
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the motion blur pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(self.pipeline.layout()),
                0,
                Arc::clone(&history.set),
            )
            .map_err(RenderError::vulkan("bind the motion blur set"))?
            .push_constants(
                Arc::clone(self.pipeline.layout()),
                0,
                MotionBlurPush {
                    amount: blur.amount,
                    zoom: blur.zoom,
                },
            )
            .map_err(RenderError::vulkan("push the motion blur constants"))?;
        // SAFETY: a full-screen triangle from `gl_VertexIndex` (`fxaa.vert`):
        // no vertex buffer is read; the set's one image is the history, which
        // no pass writes while this one runs.
        unsafe { builder.draw(3, 1, 0, 0) }
            .map_err(RenderError::vulkan("record the motion blur"))?;
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the motion blur pass"))?;
        copy(builder)
    }

    /// A history image, framebuffer and set for `target`.
    fn history_for(&self, target: &Arc<Image>) -> Result<History, RenderError> {
        let history = Image::new(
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
        .map_err(RenderError::vulkan("allocate the motion blur history"))?;
        let view = ImageView::new_default(Arc::clone(&history))
            .map_err(RenderError::vulkan("view the motion blur history"))?;
        let framebuffer = Framebuffer::new(
            Arc::clone(&self.render_pass),
            FramebufferCreateInfo {
                attachments: vec![
                    ImageView::new_default(Arc::clone(target))
                        .map_err(RenderError::vulkan("view the motion blur target"))?,
                ],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the motion blur framebuffer"))?;
        let set_layout =
            self.pipeline
                .layout()
                .set_layouts()
                .first()
                .ok_or(RenderError::Vulkan {
                    context: "take the motion blur set layout",
                    source: "motion_blur.frag declares no set 0".into(),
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
        .map_err(RenderError::vulkan("create the motion blur set"))?;
        Ok(History {
            target: Arc::clone(target),
            framebuffer,
            image: history,
            set,
            seeded: false,
        })
    }
}

/// `value` as a viewport side, losslessly.
fn side(value: u32) -> Result<f32, RenderError> {
    u16::try_from(value.max(1))
        .map(f32::from)
        .map_err(|_| RenderError::Vulkan {
            context: "size the motion blur viewport",
            source: format!("a {value}-texel side does not fit a viewport").into(),
        })
}
