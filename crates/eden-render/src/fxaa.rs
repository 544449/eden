//! The client's FXAA pass: one full-screen draw from the world's colour into
//! the frame, after the world and before the UI.
//!
//! The client runs FXAA as a post-process step between the world and the UI.
//! Its program is FXAA 3.11's PC quality path (`shaders/fxaa.frag` names every
//! constant).
//!
//! The sampler is linear and clamped (assumed: FXAA's edge search samples
//! between texels, which only a linear filter makes meaningful).

use std::sync::Arc;

use vulkano::{
    buffer::BufferContents,
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    image::{sampler::Sampler, view::ImageView},
    pipeline::{
        GraphicsPipeline, Pipeline, PipelineBindPoint, PipelineShaderStageCreateInfo,
        graphics::viewport::Viewport,
    },
    render_pass::Subpass,
};

use crate::{device::RenderDevice, error::RenderError};

/// `Push` in `fxaa.frag`: the inverse screen size.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct FxaaPush {
    rcp_frame: [f32; 2],
}

/// The FXAA pipeline for one subpass and the set over its current source.
pub struct FxaaPass {
    device: RenderDevice,
    pipeline: Arc<GraphicsPipeline>,
    sampler: Arc<Sampler>,
    /// The source the set names, and the set.
    source: Option<(Arc<ImageView>, Arc<DescriptorSet>)>,
}

impl std::fmt::Debug for FxaaPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FxaaPass").finish_non_exhaustive()
    }
}

impl FxaaPass {
    /// The pass for `subpass` (one colour attachment; a depth attachment is
    /// neither tested nor written).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a shader, layout, pipeline or sampler
    /// failure.
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        Self::with(device, Self::pipeline(device, subpass)?)
    }

    /// The pass's pipeline for `subpass`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a shader, layout or pipeline failure.
    pub(crate) fn pipeline(
        device: &RenderDevice,
        subpass: &Subpass,
    ) -> Result<Arc<GraphicsPipeline>, RenderError> {
        let vk = device.device();
        let stages = [
            PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "fxaa.vert")?),
            PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "fxaa.frag")?),
        ];
        // The pass writes the whole target: no blend.
        crate::pipeline_util::fullscreen_pipeline(
            device,
            stages,
            subpass,
            [
                "derive the FXAA pipeline layout",
                "create the FXAA pipeline layout",
                "create the FXAA pipeline",
            ],
        )
    }

    /// The pass over its built [`Self::pipeline`].
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a sampler failure.
    pub(crate) fn with(
        device: &RenderDevice,
        pipeline: Arc<GraphicsPipeline>,
    ) -> Result<Self, RenderError> {
        Ok(Self {
            device: device.clone(),
            pipeline,
            sampler: crate::texture::linear_clamped_sampler(device)?,
            source: None,
        })
    }

    /// Records the pass from `source` over an `extent`-pixel target, inside
    /// the render pass the pipeline was built for. `source` is sampled, so
    /// its image needs `SAMPLED` usage and the pass that drew it has ended.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a set or recording failure.
    pub fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        source: &Arc<ImageView>,
    ) -> Result<(), RenderError> {
        builder
            .set_viewport(
                0,
                [Viewport {
                    offset: [0.0, 0.0],
                    extent: [dim(extent[0])?, dim(extent[1])?],
                    depth_range: 0.0..=1.0,
                }]
                .into_iter()
                .collect(),
            )
            .map_err(RenderError::vulkan("set the FXAA viewport"))?;
        self.draw(builder, source)
    }

    /// [`FxaaPass::record`] under the viewport the builder holds
    /// (what a test of a pass's resumed viewport draws with).
    ///
    /// # Errors
    ///
    /// As [`FxaaPass::record`]; vulkano's when no viewport is set.
    pub(crate) fn draw(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        source: &Arc<ImageView>,
    ) -> Result<(), RenderError> {
        let set =
            match self.source.as_ref() {
                Some((held, set)) if Arc::ptr_eq(held, source) => Arc::clone(set),
                _ => {
                    let layout = self.pipeline.layout().set_layouts().first().ok_or(
                        RenderError::Vulkan {
                            context: "take the FXAA set layout",
                            source: "fxaa.frag declares no set 0".into(),
                        },
                    )?;
                    let set = DescriptorSet::new(
                        self.device.descriptor_set_allocator(),
                        Arc::clone(layout),
                        [WriteDescriptorSet::image_view_sampler(
                            0,
                            Arc::clone(source),
                            Arc::clone(&self.sampler),
                        )],
                        [],
                    )
                    .map_err(RenderError::vulkan("create the FXAA set"))?;
                    self.source = Some((Arc::clone(source), Arc::clone(&set)));
                    set
                }
            };
        let [w, h] = source.image().extent()[..2] else {
            return Ok(());
        };
        let push = FxaaPush {
            rcp_frame: [1.0 / dim(w)?, 1.0 / dim(h)?],
        };
        builder
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the FXAA pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(self.pipeline.layout()),
                0,
                set,
            )
            .map_err(RenderError::vulkan("bind the FXAA set"))?
            .push_constants(Arc::clone(self.pipeline.layout()), 0, push)
            .map_err(RenderError::vulkan("push the FXAA frame size"))?;
        // SAFETY: a full-screen triangle from `gl_VertexIndex` (`fxaa.vert`):
        // no vertex buffer is read; the set's one image is `source`, whose
        // pass has ended.
        unsafe { builder.draw(3, 1, 0, 0) }.map_err(RenderError::vulkan("record the FXAA pass"))?;
        Ok(())
    }
}

/// `value` as a viewport or reciprocal side, losslessly.
fn dim(value: u32) -> Result<f32, RenderError> {
    u16::try_from(value.max(1))
        .map(f32::from)
        .map_err(|_| RenderError::Vulkan {
            context: "size the FXAA pass",
            source: format!("extent {value} exceeds any supported viewport dimension").into(),
        })
}
