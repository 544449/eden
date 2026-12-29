//! Pipeline boilerplate several passes share:
//! a vertex input from a format list, the translucent overlay
//! pipelines' create info, and the full-screen triangle pipeline.

use std::sync::Arc;

use vulkano::{
    device::Device,
    format::Format,
    pipeline::{
        DynamicState, GraphicsPipeline, PipelineLayout, PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{
                AttachmentBlend, BlendFactor, BlendOp, ColorBlendAttachmentState, ColorBlendState,
            },
            depth_stencil::{CompareOp, DepthState, DepthStencilState},
            input_assembly::InputAssemblyState,
            multisample::MultisampleState,
            rasterization::{CullMode, RasterizationState},
            vertex_input::{
                VertexInputAttributeDescription, VertexInputBindingDescription, VertexInputRate,
                VertexInputState,
            },
            viewport::ViewportState,
        },
        layout::PipelineDescriptorSetLayoutCreateInfo,
    },
    render_pass::Subpass,
};

use crate::{device::RenderDevice, error::RenderError};

/// `ONE / INV_SRC_ALPHA` on colour and alpha: a premultiplied layer over what
/// the target holds.
pub(crate) const PREMULTIPLIED: AttachmentBlend = AttachmentBlend {
    src_color_blend_factor: BlendFactor::One,
    dst_color_blend_factor: BlendFactor::OneMinusSrcAlpha,
    color_blend_op: BlendOp::Add,
    src_alpha_blend_factor: BlendFactor::One,
    dst_alpha_blend_factor: BlendFactor::OneMinusSrcAlpha,
    alpha_blend_op: BlendOp::Add,
};

/// The layout `stages`' own interface asks for. `context` names the two
/// failures: deriving it and creating it.
///
/// # Errors
///
/// [`RenderError::Vulkan`].
pub(crate) fn derived_layout(
    vk: &Arc<Device>,
    stages: &[PipelineShaderStageCreateInfo],
    context: [&'static str; 2],
) -> Result<Arc<PipelineLayout>, RenderError> {
    let info = PipelineDescriptorSetLayoutCreateInfo::from_stages(stages)
        .into_pipeline_layout_create_info(Arc::clone(vk))
        .map_err(RenderError::vulkan(context[0]))?;
    PipelineLayout::new(Arc::clone(vk), info).map_err(RenderError::vulkan(context[1]))
}

/// Binding 0 at `stride`, per vertex; `attributes[i]` (`(format, offset)`)
/// at location `i`.
pub(crate) fn vertex_input(stride: u32, attributes: &[(Format, u32)]) -> VertexInputState {
    VertexInputState::new()
        .binding(
            0,
            VertexInputBindingDescription {
                stride,
                input_rate: VertexInputRate::Vertex,
                ..Default::default()
            },
        )
        .attributes(
            (0u32..)
                .zip(attributes)
                .map(|(location, &(format, offset))| {
                    (
                        location,
                        VertexInputAttributeDescription {
                            binding: 0,
                            format,
                            offset,
                            ..Default::default()
                        },
                    )
                }),
        )
}

/// A translucent overlay drawn over the world (the shore's foam, the agent
/// markers, the selection ring, the sky's own passes): both faces (`matFlags` with neither cull
/// bit; the foam sets its own cull), depth tested `<=` against the world and
/// never written, `blend` on every colour attachment, the viewport dynamic.
pub(crate) fn blended_overlay_info(
    stages: [PipelineShaderStageCreateInfo; 2],
    vertex_input_state: VertexInputState,
    subpass: &Subpass,
    layout: &Arc<PipelineLayout>,
    blend: impl Into<Option<AttachmentBlend>>,
) -> GraphicsPipelineCreateInfo {
    GraphicsPipelineCreateInfo {
        stages: stages.into_iter().collect(),
        vertex_input_state: Some(vertex_input_state),
        input_assembly_state: Some(InputAssemblyState::default()),
        viewport_state: Some(ViewportState::default()),
        rasterization_state: Some(RasterizationState {
            cull_mode: CullMode::None,
            ..Default::default()
        }),
        multisample_state: Some(MultisampleState::default()),
        depth_stencil_state: Some(DepthStencilState {
            depth: Some(DepthState {
                write_enable: false,
                compare_op: CompareOp::LessOrEqual,
            }),
            ..Default::default()
        }),
        color_blend_state: Some(ColorBlendState::with_attachment_states(
            subpass.num_color_attachments(),
            ColorBlendAttachmentState {
                blend: blend.into(),
                ..Default::default()
            },
        )),
        dynamic_state: [DynamicState::Viewport].into_iter().collect(),
        subpass: Some(subpass.clone().into()),
        ..GraphicsPipelineCreateInfo::layout(Arc::clone(layout))
    }
}

/// A full-screen triangle pipeline from `stages` for `subpass`: no vertex
/// input, no cull, no blend (the whole target is written), a depth
/// attachment neither tested nor written, the viewport dynamic. `context`
/// names the three failures: deriving the layout, creating it, creating the
/// pipeline.
///
/// # Errors
///
/// [`RenderError::Vulkan`] for a layout or pipeline failure.
pub(crate) fn fullscreen_pipeline(
    device: &RenderDevice,
    stages: [PipelineShaderStageCreateInfo; 2],
    subpass: &Subpass,
    context: [&'static str; 3],
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    fullscreen_pipeline_blended(device, stages, (subpass, None), context)
}

/// [`fullscreen_pipeline`]; with a blend over what the target holds, and then
/// its scissor dynamic too.
///
/// # Errors
///
/// As [`fullscreen_pipeline`].
pub(crate) fn fullscreen_pipeline_blended(
    device: &RenderDevice,
    stages: [PipelineShaderStageCreateInfo; 2],
    (subpass, blend): (&Subpass, Option<AttachmentBlend>),
    context: [&'static str; 3],
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let over = blend.is_some().then_some(DynamicState::Scissor);
    fullscreen(device, stages, (subpass, blend, over), context)
}

/// [`fullscreen_pipeline`] with `blend` and the further dynamic state `over`.
///
/// # Errors
///
/// As [`fullscreen_pipeline`].
pub(crate) fn fullscreen(
    device: &RenderDevice,
    stages: [PipelineShaderStageCreateInfo; 2],
    (subpass, blend, over): (&Subpass, Option<AttachmentBlend>, Option<DynamicState>),
    context: [&'static str; 3],
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let vk = device.device();
    let layout = derived_layout(vk, &stages, [context[0], context[1]])?;
    let depth_stencil_state = subpass
        .subpass_desc()
        .depth_stencil_attachment
        .is_some()
        .then(DepthStencilState::default);
    GraphicsPipeline::new(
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
            multisample_state: Some(MultisampleState::default()),
            depth_stencil_state,
            color_blend_state: Some(ColorBlendState::with_attachment_states(
                subpass.num_color_attachments(),
                ColorBlendAttachmentState {
                    blend,
                    ..Default::default()
                },
            )),
            dynamic_state: [DynamicState::Viewport].into_iter().chain(over).collect(),
            subpass: Some(subpass.clone().into()),
            ..GraphicsPipelineCreateInfo::layout(layout)
        },
    )
    .map_err(RenderError::vulkan(context[2]))
}
