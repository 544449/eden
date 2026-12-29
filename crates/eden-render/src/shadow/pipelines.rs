//! The caster pipelines: the shader stages per caster kind, the depth and
//! normal pipelines, and their preparation ahead of the frame.

use std::sync::Arc;

use vulkano::{
    format::Format,
    pipeline::{
        DynamicState, GraphicsPipeline, PipelineLayout, PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{ColorBlendAttachmentState, ColorBlendState, ColorComponents},
            depth_stencil::{DepthState, DepthStencilState},
            input_assembly::InputAssemblyState,
            multisample::MultisampleState,
            rasterization::{DepthBiasState, RasterizationState},
            vertex_input::{
                VertexInputAttributeDescription, VertexInputBindingDescription, VertexInputRate,
                VertexInputState,
            },
            viewport::ViewportState,
        },
    },
    render_pass::Subpass,
};

use crate::{device::RenderDevice, error::RenderError, terrain::pass::TerrainScene};

use super::{
    ShadowMap, caster::CasterKey, indirect, resources::caster_constant_bias,
    settings::ShadowSettings,
};

/// [`record_frame`](super::frame::record_frame)'s pipelines, built ahead of it: the terrain's
/// when there is one and every prop caster's.
///
/// # Errors
///
/// As [`ShadowMap::prepare_pipelines`].
pub(crate) fn prepare_frame_pipelines(
    shadow: &mut ShadowMap,
    terrain: Option<&TerrainScene>,
    scene: Option<&crate::scene::Scene>,
) -> Result<usize, RenderError> {
    let casters = scene.map_or_else(Vec::new, crate::scene::Scene::shadow_casters);
    let built = shadow.prepare_pipelines(terrain.is_some(), &casters)?;
    let translucent = match (scene, shadow.transmit.as_ref()) {
        (Some(scene), Some(transmit)) => {
            let layout = shadow.indirect.as_ref().map(indirect::Indirect::layout);
            transmit.prepare(&shadow.device, &scene.translucent_groups(), layout)?
        }
        _ => 0,
    };
    let depths = super::frame::prepare_depths(shadow, (terrain, scene), &casters)?;
    Ok(built.saturating_add(translucent).saturating_add(depths))
}

/// [`prepare_frame_pipelines`] for the ground alone, and the depths that the
/// scene's see-through parts are drawn into: its casters' pipelines are built
/// on workers when a record asks.
///
/// # Errors
///
/// As [`ShadowMap::prepare_pipelines`].
pub(crate) fn prepare_ground(
    shadow: &mut ShadowMap,
    (terrain, scene): (Option<&TerrainScene>, Option<&crate::scene::Scene>),
) -> Result<usize, RenderError> {
    let built = shadow.prepare_pipelines(terrain.is_some(), &[])?;
    let depths = super::frame::prepare_ground_depths(shadow, terrain, scene)?;
    Ok(built.saturating_add(depths))
}

/// `scene_side` (the scene's and the OIT
/// pair's pipelines, each batch already side by side) on this thread while
/// [`prepare_frame_pipelines`] builds the shadow casters' on a scoped worker:
/// the two groups were one after the other. The same keys are built either
/// way; the distinct-key counts add up. Both errors are kept, the scene's
/// first.
///
/// # Errors
///
/// [`RenderError::Vulkan`] if a pipeline cannot be built or the worker will
/// not start.
pub(crate) fn prepare_beside_shadow(
    shadow: Option<&mut ShadowMap>,
    terrain: Option<&TerrainScene>,
    scene: Option<&crate::scene::Scene>,
    scene_side: impl FnOnce() -> Result<usize, RenderError>,
) -> Result<usize, RenderError> {
    let Some(shadow) = shadow else {
        return scene_side();
    };
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .stack_size(crate::mesh::registry::BUILD_STACK)
            .spawn_scoped(scope, move || {
                prepare_frame_pipelines(shadow, terrain, scene)
            })
            .map_err(|error| RenderError::Vulkan {
                context: "start the shadow pipeline build thread",
                source: error.into(),
            })?;
        let asked = scene_side();
        let shadow_asked = worker
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        Ok(asked?.saturating_add(shadow_asked?))
    })
}

/// One SPIR-V artefact: its name (for errors) and its bytes.
type Spirv = (&'static str, &'static [u8]);

/// One caster shader family: the classic `shadow_*` / `prepass_nrm*` set
/// ([`CLASSIC_CASTER`]) or the indirect `shadow_indirect*` set. Both build
/// the same stage lists and vertex input ([`caster_stages`]).
pub(super) struct CasterShaders {
    /// Rigid, depth only.
    pub(super) vert: Spirv,
    /// Cut-out pair.
    pub(super) cutout_vert: Spirv,
    pub(super) cutout_frag: Spirv,
    /// Posed palette caster.
    pub(super) posed_vert: Spirv,
    /// The prepass's normal-writing variants.
    pub(super) nrm_vert: Spirv,
    pub(super) nrm_posed_vert: Spirv,
    pub(super) nrm_frag: Spirv,
    pub(super) nrm_cutout_frag: Spirv,
}

/// The classic caster family.
const CLASSIC_CASTER: CasterShaders = CasterShaders {
    vert: (
        "shadow_caster.vert",
        include_bytes!("../../shaders/shadow_caster.vert.spv"),
    ),
    cutout_vert: (
        "shadow_cutout.vert",
        include_bytes!("../../shaders/shadow_cutout.vert.spv"),
    ),
    cutout_frag: (
        "shadow_cutout.frag",
        include_bytes!("../../shaders/shadow_cutout.frag.spv"),
    ),
    posed_vert: (
        "shadow_posed.vert",
        include_bytes!("../../shaders/shadow_posed.vert.spv"),
    ),
    nrm_vert: (
        "prepass_nrm.vert",
        include_bytes!("../../shaders/prepass_nrm.vert.spv"),
    ),
    nrm_posed_vert: (
        "prepass_nrm_posed.vert",
        include_bytes!("../../shaders/prepass_nrm_posed.vert.spv"),
    ),
    nrm_frag: (
        "prepass_nrm.frag",
        include_bytes!("../../shaders/prepass_nrm.frag.spv"),
    ),
    nrm_cutout_frag: (
        "prepass_nrm_cutout.frag",
        include_bytes!("../../shaders/prepass_nrm_cutout.frag.spv"),
    ),
};

/// One shader stage from a [`CasterShaders`] artefact.
fn caster_stage(
    vk: &Arc<vulkano::device::Device>,
    (name, spirv): Spirv,
) -> Result<PipelineShaderStageCreateInfo, RenderError> {
    Ok(PipelineShaderStageCreateInfo::new(
        crate::shaders::entry_point(vk, name, spirv)?,
    ))
}

/// The caster's shader stages and vertex input for one [`CasterKey`]: rigid,
/// cut-out, or posed, from `shaders`' family (classic or indirect).
pub(super) fn caster_stages(
    vk: &Arc<vulkano::device::Device>,
    (stride, position, uv, group, normal, _): CasterKey,
    shaders: &CasterShaders,
) -> Result<(Vec<PipelineShaderStageCreateInfo>, VertexInputState), RenderError> {
    if let Some(normal) = normal {
        return normal_stages(vk, (stride, position, uv, group, normal), shaders);
    }
    let mut stages = Vec::with_capacity(2);
    let mut input = VertexInputState::new()
        .binding(
            0,
            VertexInputBindingDescription {
                stride,
                input_rate: VertexInputRate::Vertex,
                ..Default::default()
            },
        )
        .attribute(
            0,
            VertexInputAttributeDescription {
                binding: 0,
                format: Format::R32G32B32_SFLOAT,
                offset: position,
                ..Default::default()
            },
        );
    if let Some(group) = group {
        // Posed: the palette caster, UV at 1 (aliased without a cut-out)
        // and the group at 2; the cut-out stage only with a real test.
        stages.push(caster_stage(vk, shaders.posed_vert)?);
        if uv.is_some_and(|uv| uv != position) {
            stages.push(caster_stage(vk, shaders.cutout_frag)?);
        }
        input = input
            .attribute(
                1,
                VertexInputAttributeDescription {
                    binding: 0,
                    format: Format::R32G32_SFLOAT,
                    offset: uv.unwrap_or(position),
                    ..Default::default()
                },
            )
            .attribute(
                2,
                VertexInputAttributeDescription {
                    binding: 0,
                    format: Format::R32_UINT,
                    offset: group,
                    ..Default::default()
                },
            );
    } else if let Some(uv) = uv {
        stages.push(caster_stage(vk, shaders.cutout_vert)?);
        stages.push(caster_stage(vk, shaders.cutout_frag)?);
        input = input.attribute(
            1,
            VertexInputAttributeDescription {
                binding: 0,
                format: Format::R32G32_SFLOAT,
                offset: uv,
                ..Default::default()
            },
        );
    } else {
        stages.push(caster_stage(vk, shaders.vert)?);
    }
    Ok((stages, input))
}

pub(super) fn caster_pipeline(
    device: &RenderDevice,
    subpass: &Subpass,
    settings: &ShadowSettings,
    key: CasterKey,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let vk = device.device();
    let (stages, input) = caster_stages(vk, key, &CLASSIC_CASTER)?;
    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        ["derive the caster layout", "create the caster layout"],
    )?;
    depth_pipeline(
        device,
        subpass,
        settings,
        (stages, key.4.is_some(), key.5),
        input,
        layout,
    )
}

/// The prepass caster's stages: `prepass_nrm(_posed).vert` and
/// `prepass_nrm(_cutout).frag` or the
/// indirect `shadow_indirect_nrm*` set, per `shaders`; the position at 0, the
/// UV at 1 (aliasing the position without a cut-out), the group at 2 for a
/// posed caster, the normal at 3.
fn normal_stages(
    vk: &Arc<vulkano::device::Device>,
    (stride, position, uv, group, normal): (u32, u32, Option<u32>, Option<u32>, u32),
    shaders: &CasterShaders,
) -> Result<(Vec<PipelineShaderStageCreateInfo>, VertexInputState), RenderError> {
    let attribute = |format: Format, offset: u32| VertexInputAttributeDescription {
        binding: 0,
        format,
        offset,
        ..Default::default()
    };
    let mut input = VertexInputState::new()
        .binding(
            0,
            VertexInputBindingDescription {
                stride,
                input_rate: VertexInputRate::Vertex,
                ..Default::default()
            },
        )
        .attribute(0, attribute(Format::R32G32B32_SFLOAT, position))
        .attribute(1, attribute(Format::R32G32_SFLOAT, uv.unwrap_or(position)))
        .attribute(3, attribute(Format::R32G32B32_SFLOAT, normal));
    let vertex = match group {
        Some(group) => {
            input = input.attribute(2, attribute(Format::R32_UINT, group));
            caster_stage(vk, shaders.nrm_posed_vert)?
        }
        None => caster_stage(vk, shaders.nrm_vert)?,
    };
    // A posed caster's UV aliases the position without a real test (as
    // `caster_stages`): only a real one cuts.
    let fragment = if uv.is_some_and(|uv| uv != position) {
        caster_stage(vk, shaders.nrm_cutout_frag)?
    } else {
        caster_stage(vk, shaders.nrm_frag)?
    };
    Ok((vec![vertex, fragment], input))
}

/// The caster's fixed state around `stages`: `cull`, the caster bias, LESS
/// depth, a dynamic viewport, and the depth clamp under
/// [`ShadowSettings::pancake`]. The classic and indirect casters share it, so
/// both rasterize the same depths.
pub(super) fn depth_pipeline(
    device: &RenderDevice,
    subpass: &Subpass,
    settings: &ShadowSettings,
    (stages, writes_normal, cull): (Vec<PipelineShaderStageCreateInfo>, bool, crate::FaceCull),
    input: VertexInputState,
    layout: Arc<PipelineLayout>,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let vk = device.device();
    // The normal target, when the pass has one: written by a caster
    // whose fragment stage outputs the normal, masked off for any other.
    let colour = (subpass.num_color_attachments() > 0).then(|| {
        ColorBlendState::with_attachment_states(
            subpass.num_color_attachments(),
            ColorBlendAttachmentState {
                blend: None,
                color_write_mask: if writes_normal {
                    ColorComponents::all()
                } else {
                    ColorComponents::empty()
                },
                color_write_enable: true,
            },
        )
    });
    // The map's own format: the depth is the render pass's last attachment.
    // Only a device without a sampleable D32 reaches the D16 scaling here, so
    // this call site is latent on the test device; the scaling itself
    // is pinned by `the_d16_fallback_scales_the_constant_bias_to_d32s_offset`.
    let depth_format = subpass
        .render_pass()
        .attachments()
        .last()
        .map_or(Format::D32_SFLOAT, |attachment| attachment.format);
    // Enabled always and set per cascade (`begin_cascade`): each slice scales
    // the single map's constant by its texel and depth-range ratios.
    let bias = Some(DepthBiasState {
        constant_factor: caster_constant_bias(depth_format, settings.depth_bias),
        clamp: 0.0,
        slope_factor: settings.slope_bias,
    });
    GraphicsPipeline::new(
        Arc::clone(vk),
        crate::pipeline_cache::of(vk),
        GraphicsPipelineCreateInfo {
            stages: stages.into_iter().collect(),
            vertex_input_state: Some(input),
            input_assembly_state: Some(InputAssemblyState::default()),
            viewport_state: Some(ViewportState::default()),
            rasterization_state: Some(RasterizationState {
                depth_clamp_enable: settings.pancake,
                depth_bias: bias,
                ..cull.rasterization()
            }),
            multisample_state: Some(MultisampleState::default()),
            depth_stencil_state: Some(DepthStencilState {
                depth: Some(DepthState::simple()),
                ..Default::default()
            }),
            color_blend_state: colour,
            dynamic_state: [DynamicState::Viewport, DynamicState::DepthBias]
                .into_iter()
                .collect(),
            subpass: Some(subpass.clone().into()),
            ..GraphicsPipelineCreateInfo::layout(layout)
        },
    )
    .map_err(RenderError::vulkan("create a caster pipeline"))
}
