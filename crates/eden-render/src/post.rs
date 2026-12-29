//! The client's last full-frame draw with post effects off: the whole frame
//! times `2 * grey / 255`.
//!
//! The client draws this when post effects are disabled or unsupported and the
//! environment's bloom amount is positive: each channel becomes
//! `dst * grey/255 + grey/255 * dst`, twice the product, saturating at white.
//! The grey is `eden-client`'s
//! `map_content::sky::post_grey`; this module only draws it.
//!
//! **Recorded after the world and before any UI**, which is where the client
//! draws it, and with the same blend factors rather than a multiply by a computed
//! `k`: the blend unit then saturates exactly as the client's does.

use std::sync::Arc;

use vulkano::{
    command_buffer::AutoCommandBufferBuilder,
    pipeline::{
        DynamicState, GraphicsPipeline, PipelineLayout,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{
                AttachmentBlend, BlendFactor, BlendOp, ColorBlendAttachmentState, ColorBlendState,
            },
            depth_stencil::DepthStencilState,
            input_assembly::InputAssemblyState,
            rasterization::{CullMode, RasterizationState},
            vertex_input::VertexInputState,
            viewport::{Viewport, ViewportState},
        },
    },
    render_pass::Subpass,
};

use crate::{device::RenderDevice, error::RenderError};

/// The full-frame post quad for one subpass. See the module docs.
#[derive(Debug)]
pub struct PostPass {
    pipeline: Arc<GraphicsPipeline>,
    layout: Arc<PipelineLayout>,
}

impl PostPass {
    /// Builds the pipeline for `subpass`: no vertex input, no depth test, the
    /// client's `DST_COLOR / SRC_COLOR` blend on colour and the destination's
    /// alpha kept.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a shader, layout or pipeline failure.
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        let vk = device.device();
        let stages = [
            crate::shaders::stage!(vk, "post.vert")?,
            crate::shaders::stage!(vk, "post.frag")?,
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the post pipeline layout",
                "create the post pipeline layout",
            ],
        )?;
        let pipeline = GraphicsPipeline::new(
            Arc::clone(vk),
            crate::pipeline_cache::of(vk),
            GraphicsPipelineCreateInfo {
                stages: stages.into_iter().collect(),
                vertex_input_state: Some(VertexInputState::new()),
                input_assembly_state: Some(InputAssemblyState::default()),
                viewport_state: Some(ViewportState::default()),
                rasterization_state: Some(RasterizationState {
                    cull_mode: CullMode::None,
                    ..Default::default()
                }),
                multisample_state: Some(crate::antialias::multisample(subpass, false)),
                // Depth off: the quad covers the frame whatever is in it.
                depth_stencil_state: Some(DepthStencilState::default()),
                color_blend_state: Some(ColorBlendState::with_attachment_states(
                    subpass.num_color_attachments(),
                    ColorBlendAttachmentState {
                        blend: Some(AttachmentBlend {
                            src_color_blend_factor: BlendFactor::DstColor,
                            dst_color_blend_factor: BlendFactor::SrcColor,
                            color_blend_op: BlendOp::Add,
                            src_alpha_blend_factor: BlendFactor::Zero,
                            dst_alpha_blend_factor: BlendFactor::One,
                            alpha_blend_op: BlendOp::Add,
                        }),
                        ..Default::default()
                    },
                )),
                dynamic_state: [DynamicState::Viewport].into_iter().collect(),
                subpass: Some(subpass.clone().into()),
                ..GraphicsPipelineCreateInfo::layout(Arc::clone(&layout))
            },
        )
        .map_err(RenderError::vulkan("create the post pipeline"))?;
        Ok(Self { pipeline, layout })
    }

    /// Records the quad at `grey` (0..=255) over an `extent`-pixel frame,
    /// inside the render pass the pipeline was built for.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure.
    pub fn record<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        grey: u8,
    ) -> Result<(), RenderError> {
        self.record_at(builder, ([0.0, 0.0], extent), grey)
    }

    /// [`PostPass::record`] over the `extent`-pixel rect at `origin` (a UI
    /// viewport slot's place in the UI pass; `[0, 0]` on a target of its
    /// own).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure.
    pub fn record_at<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        (origin, extent): ([f32; 2], [u32; 2]),
        grey: u8,
    ) -> Result<(), RenderError> {
        // `grey / 255`, as a UNORM byte reads.
        let colour = f32::from(grey) / 255.0;
        builder
            .set_viewport(0, [viewport(origin, extent)].into_iter().collect())
            .map_err(RenderError::vulkan("set the post viewport"))?
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the post pipeline"))?
            .push_constants(Arc::clone(&self.layout), 0, colour)
            .map_err(RenderError::vulkan("push the post grey"))?;
        // SAFETY: the draw reads no buffer at all -- `post.vert` builds its
        // three positions from `gl_VertexIndex` -- so no vertex or index can be
        // out of range, and the push constant block is the `float` pushed
        // above, matching `post.frag`'s layout.
        unsafe { builder.draw(3, 1, 0, 0) }.map_err(RenderError::vulkan("record the post quad"))?;
        Ok(())
    }
}

/// The `extent` rect at `origin`, depth `0..=1`.
fn viewport(origin: [f32; 2], extent: [u32; 2]) -> Viewport {
    Viewport {
        offset: origin,
        // Exact: a target is at most a few thousand pixels a side, far below
        // the 2^24 an `f32` represents exactly.
        extent: [
            f32::from(u16::try_from(extent[0]).unwrap_or(u16::MAX)),
            f32::from(u16::try_from(extent[1]).unwrap_or(u16::MAX)),
        ],
        depth_range: 0.0..=1.0,
    }
}

/// The client's tint combine this frame:
/// the desaturating combine
/// when `colour[3]` (A) is 0, else the tint combine. Drawn as the
/// first draw of the UI pass from the world's own image (`compose::aa`) or
/// last over a headless target (`offscreen`), by `downsample.frag`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostTint {
    /// The post saturation: `B · 0.98 + 0.008`.
    pub saturation: f32,
    /// The post tint colour: the live colour, RGB `0..=1`, and A.
    pub colour: [f32; 4],
}

/// The client's motion blur this frame: last frame's picture, its coordinates
/// scaled about the centre by `2 − zoom`, blended over this one by `amount`
/// ([`crate::motion_blur`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostMotionBlur {
    /// The history's alpha.
    pub amount: f32,
    /// `b`; 1 leaves the history unscaled.
    pub zoom: f32,
}

/// The client's distortion this frame (amount, frequency and phase): the frame
/// drawn back over itself through a 40 × 40 vertex grid whose points move
/// ([`crate::distort`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostDistort {
    /// `A`: the sines' size, in screen widths before the grid's `1/3`.
    pub amount: f32,
    /// `F / π`: the sines' frequency.
    pub frequency: f32,
    /// `T`: the sines' phase.
    pub phase: f32,
}

#[cfg(test)]
mod tests {
    use super::PostPass;
    use crate::{
        gpu_tests::{device_or_skip, texel},
        offscreen::OffscreenTarget,
    };

    const EXTENT: [u32; 2] = [8, 8];

    /// One frame cleared to `dst` (0..=255 in every colour channel), the post
    /// quad drawn over it at `grey`, and the centre texel read back.
    fn post_over(device: &crate::device::RenderDevice, dst: u8, grey: u8) -> [u8; 4] {
        let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target");
        let pass = PostPass::new(device, target.subpass()).expect("the post pipeline");
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        let v = f32::from(dst) / 255.0;
        target
            .begin(&mut builder, [v, v, v, 1.0])
            .expect("begin the pass");
        pass.record(&mut builder, EXTENT, grey).expect("record");
        let pixels = target.finish(builder).expect("read back");
        texel(&pixels, EXTENT, 4, 4)
    }

    /// **THE WHOLE FRAME IS DOUBLED BY THE GREY, AND IT SATURATES.**
    ///
    /// The client's quad is `DST_COLOR / SRC_COLOR`: `2 * dst * grey / 255`.
    /// Lion's Arch's grey is 155 (bloom 0.4258, `map_content::sky::post_grey`), which
    /// turns 100 into 121.6 and saturates 220 (268 unclamped) at 255. Grey 128
    /// is the identity, the client's "no bloom" value in all but name.
    ///
    /// It fails on a missing `x2` (100 -> 61), a `k` applied as a divisor,
    /// alpha blended as colour, a quad that does not cover the frame, or a pass
    /// that clamps before the blend (220 -> 255 would still hold, 100 would
    /// not). The `±1` absorbs a blend unit's rounding.
    #[test]
    fn the_post_quad_doubles_the_frame_by_the_grey_and_saturates() {
        let Some(device) = device_or_skip("the post quad picture test") else {
            return;
        };
        let near = |got: u8, want: u8| got.abs_diff(want) <= 1;
        let lifted = post_over(&device, 100, 155);
        assert!(
            near(lifted[0], 122) && near(lifted[1], 122) && near(lifted[2], 122),
            "{lifted:?}"
        );
        assert_eq!(lifted[3], 255, "the destination's alpha is kept");
        let saturated = post_over(&device, 220, 155);
        assert_eq!(&saturated[..3], &[255, 255, 255], "{saturated:?}");
        let identity = post_over(&device, 100, 128);
        assert!(near(identity[0], 100), "grey 128 is x1.004: {identity:?}");
        let map_449 = post_over(&device, 150, 163);
        // 2 * 150 * 163 / 255 = 191.8 -- Kamadan's factor x1.2784.
        assert!(near(map_449[0], 192), "{map_449:?}");
    }
}
