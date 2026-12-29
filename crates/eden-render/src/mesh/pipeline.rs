//! Pipeline construction: one pipeline per [`PipelineKey`], and the vertex
//! input a key describes.

use std::sync::Arc;

use eden_assets::model::MeshDesc;
use vulkano::{
    device::Device,
    format::Format,
    pipeline::{
        DynamicState, GraphicsPipeline, PipelineLayout, PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{
                AttachmentBlend, BlendFactor as VkBlendFactor, BlendOp, ColorBlendAttachmentState,
                ColorBlendState, ColorComponents,
            },
            depth_stencil::{CompareOp, DepthState, DepthStencilState},
            input_assembly::InputAssemblyState,
            multisample::MultisampleState,
            vertex_input::{
                VertexInputAttributeDescription, VertexInputBindingDescription, VertexInputRate,
                VertexInputState,
            },
            viewport::ViewportState,
        },
    },
    render_pass::Subpass,
    shader::EntryPoint,
};

use super::{BlendFactor, DepthFunc, DepthRule, PipelineKey};
use crate::error::RenderError;

/// One mesh pipeline: `key`'s vertex layout and blend over `shaders` and
/// `layout`.
pub(super) fn build_pipeline(
    device: &Arc<Device>,
    subpass: &Subpass,
    key: PipelineKey,
    shaders: [&EntryPoint; 2],
    layout: &Arc<PipelineLayout>,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    build_pipeline_with_input(
        device,
        subpass,
        key,
        shaders,
        layout,
        vertex_input_state(key),
    )
}

/// [`build_pipeline`] with the caller's vertex input.
fn build_pipeline_with_input(
    device: &Arc<Device>,
    subpass: &Subpass,
    key: PipelineKey,
    shaders: [&EntryPoint; 2],
    layout: &Arc<PipelineLayout>,
    vertex_input: VertexInputState,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let colour = draw_blend_state(subpass, key);
    build_with(
        device,
        subpass,
        key,
        shaders,
        layout,
        (vertex_input, colour),
    )
}

/// The OIT pass's pipeline for `key` (`mesh::oit`): its vertex layout, cull
/// and depth test, with the fixed pair blend in place of the draw's own.
pub(super) fn build_oit_pipeline(
    device: &Arc<Device>,
    subpass: &Subpass,
    key: PipelineKey,
    shaders: [&EntryPoint; 2],
    layout: &Arc<PipelineLayout>,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let colour = crate::oit::pair_blend_state();
    build_with(
        device,
        subpass,
        key,
        shaders,
        layout,
        (vertex_input_state(key), colour),
    )
}

/// The draw's own blend (`key.blend`) on every colour attachment
/// ([`crate::glow::colour_blend`]).
fn draw_blend_state(subpass: &Subpass, key: PipelineKey) -> ColorBlendState {
    crate::glow::colour_blend(
        subpass,
        &ColorBlendAttachmentState {
            // `None` is op 0, the client's only disable rule.
            //
            // The SAME factor pair goes into the colour and alpha
            // slots. That is D3D9's semantics -- one pair for all
            // four channels -- and Vulkan reproduces it directly,
            // resolving a colour factor in an alpha slot to that
            // source's alpha component by definition. D3D11 does
            // not, and needs an alpha-twin mapping, a workaround
            // for a constraint this API does not have.
            blend: key.blend.map(|blend| AttachmentBlend {
                src_color_blend_factor: factor(blend.src),
                dst_color_blend_factor: factor(blend.dst),
                color_blend_op: BlendOp::Add,
                src_alpha_blend_factor: factor(blend.src),
                dst_alpha_blend_factor: factor(blend.dst),
                alpha_blend_op: BlendOp::Add,
            }),
            // The client never masks. OURS masks the draw that writes depth
            // only: with no colour written the driver drops the shading of it.
            color_write_mask: if key.blend == Some(super::Blend::DEPTH_ONLY) {
                ColorComponents::empty()
            } else {
                ColorComponents::all()
            },
            color_write_enable: true,
        },
    )
}

/// One pipeline from its parts: `key`'s cull and depth rule, the given
/// vertex input and colour blend.
fn build_with(
    device: &Arc<Device>,
    subpass: &Subpass,
    key: PipelineKey,
    shaders: [&EntryPoint; 2],
    layout: &Arc<PipelineLayout>,
    (vertex_input, colour): (VertexInputState, ColorBlendState),
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    {
        // OURS (`crate::antialias`): a depth-writing pipeline, opaque or a
        // leaf's SRCALPHA/INVSRCALPHA, in an MSAA subpass, whose fragment
        // stage turns its alpha test into coverage (`ALPHA_COVERAGE` in
        // `mesh.frag`), samples by its alpha. Any other over row blends as
        // the client's: half an alpha as coverage is a grid of dots on a
        // surface that is see-through as a whole.
        let multisampled =
            crate::antialias::subpass_samples(subpass) != vulkano::image::SampleCount::Sample1;
        let coverage = match key.blend {
            None => Some(COVERAGE_OPAQUE),
            Some(b)
                if key.leaf
                    && b.src == BlendFactor::SrcAlpha
                    && b.dst == BlendFactor::InvSrcAlpha =>
            {
                Some(COVERAGE_BLENDED)
            }
            Some(_) => None,
        }
        .filter(|_| key.depth.write && multisampled);
        let without_air = without_air(shaders[1], key)?;
        let fragment = without_air.as_ref().unwrap_or(shaders[1]);
        let covered = match coverage {
            Some(kind) => specialised(fragment, ALPHA_COVERAGE_ID, kind)?,
            None => None,
        };
        // OURS: a fragment stage with no `ALPHA_COVERAGE` to
        // set runs per sample instead, so its cut-out is tested at each
        // sample's texel.
        let per_sample = coverage.is_some()
            && covered.is_none()
            && device.enabled_features().sample_rate_shading;
        // A blended coverage pipeline writes no blend: its whole alpha is the
        // coverage, so overlapping leaves draw order-independently. Their depth
        // writes made a blended split depend on which of them drew first, and
        // that order flips as the camera moves.
        let blended_coverage = covered.is_some() && coverage == Some(COVERAGE_BLENDED);
        let mut colour = colour;
        if blended_coverage {
            for attachment in &mut colour.attachments {
                attachment.blend = None;
            }
        }
        let coverage = covered.is_some();
        let fragment = covered.unwrap_or_else(|| fragment.clone());
        let stages = [
            PipelineShaderStageCreateInfo::new(shaders[0].clone()),
            PipelineShaderStageCreateInfo::new(fragment),
        ];

        let pipeline = GraphicsPipeline::new(
            Arc::clone(device),
            crate::pipeline_cache::of(device),
            GraphicsPipelineCreateInfo {
                stages: stages.into_iter().collect(),
                vertex_input_state: Some(vertex_input),
                input_assembly_state: Some(InputAssemblyState::default()),
                viewport_state: Some(ViewportState::default()),
                // The draw's material cull (`face_cull.rs`: D3D9's clockwise
                // front, proven by `terrain::gpu_tests`).
                rasterization_state: Some(key.cull.rasterization()),
                depth_stencil_state: Some(DepthStencilState {
                    // The caller's `DepthRule`: the game's per-draw rule.
                    // `ZWRITEENABLE` is written per draw item from the shader's
                    // flags word. LESS_OR_EQUAL rather than LESS keeps coplanar
                    // seams between composited parts; no reversed-Z
                    // (`camera::perspective`), clears to 1.0.
                    depth: key.depth.test.then_some(DepthState {
                        write_enable: key.depth.write,
                        compare_op: match key.depth.func {
                            DepthFunc::LessOrEqual => CompareOp::LessOrEqual,
                            DepthFunc::Equal => CompareOp::Equal,
                        },
                    }),
                    depth_bounds: None,
                    stencil: None,
                    ..Default::default()
                }),
                multisample_state: Some(MultisampleState {
                    sample_shading: per_sample.then_some(1.0),
                    ..crate::antialias::multisample(subpass, coverage)
                }),
                color_blend_state: Some(colour),
                dynamic_state: [DynamicState::Viewport].into_iter().collect(),
                subpass: Some(subpass.clone().into()),
                ..GraphicsPipelineCreateInfo::layout(Arc::clone(layout))
            },
        )
        .map_err(RenderError::vulkan("create the mesh pipeline"))?;
        Ok(pipeline)
    }
}

/// `mesh.frag`'s and `mesh_bindless.frag`'s `ALPHA_COVERAGE` constant (and
/// a translated DX9S program's, `dx9s::emit`).
pub(crate) const ALPHA_COVERAGE_ID: u32 = 20;
/// `mesh_bindless.frag`'s `AIR_DRAW` constant (and a translated DX9S
/// program's): 0 leaves the froxel volume's read out.
pub(crate) const AIR_DRAW_ID: u32 = 23;
/// [`ALPHA_COVERAGE_ID`]'s value for an opaque pipeline.
pub(crate) const COVERAGE_OPAQUE: i32 = 1;
/// Its value for a `SRCALPHA/INVSRCALPHA` one.
pub(crate) const COVERAGE_BLENDED: i32 = 2;

/// `fragment` without the froxel volume's read, for a draw before the air
/// fog's apply (OURS: it cost every opaque pixel); `None` where it stays or
/// there is none.
fn without_air(fragment: &EntryPoint, key: PipelineKey) -> Result<Option<EntryPoint>, RenderError> {
    if key.air {
        return Ok(None);
    }
    specialised(fragment, AIR_DRAW_ID, 0)
}

/// `fragment` with its constant `id` at `value`, or `None` for a stage that
/// does not declare it (with no `ALPHA_COVERAGE` the alpha is not a coverage,
/// so it gets no alpha-to-coverage).
fn specialised(
    fragment: &EntryPoint,
    id: u32,
    value: i32,
) -> Result<Option<EntryPoint>, RenderError> {
    let base = fragment.module().base_module();
    if !base.specialization_constants().contains_key(&id) {
        return Ok(None);
    }
    let mut info = fragment.module().specialization_info().clone();
    info.insert(id, vulkano::shader::SpecializationConstant::I32(value));
    let specialised = base.specialize(info).map_err(|error| RenderError::Vulkan {
        context: "specialise a mesh fragment stage",
        source: error.to_string().into(),
    })?;
    Ok(specialised.entry_point(fragment.info().name.as_str()))
}

/// This crate's blend factor to vulkano's.
///
/// **1:1 on every value**, which is the whole of the D3D9-to-Vulkan mapping
/// for blending — the two enums name the same set. Written out rather than
/// derived so that a value added on either side fails to compile instead of
/// silently mapping to something adjacent.
const fn factor(f: BlendFactor) -> VkBlendFactor {
    match f {
        BlendFactor::Zero => VkBlendFactor::Zero,
        BlendFactor::One => VkBlendFactor::One,
        BlendFactor::SrcColour => VkBlendFactor::SrcColor,
        BlendFactor::InvSrcColour => VkBlendFactor::OneMinusSrcColor,
        BlendFactor::SrcAlpha => VkBlendFactor::SrcAlpha,
        BlendFactor::InvSrcAlpha => VkBlendFactor::OneMinusSrcAlpha,
        BlendFactor::DestColour => VkBlendFactor::DstColor,
        BlendFactor::InvDestColour => VkBlendFactor::OneMinusDstColor,
    }
}

/// The cache key a descriptor maps to.
pub(super) fn pipeline_key(desc: MeshDesc) -> PipelineKey {
    PipelineKey {
        stride: desc.stride.get(),
        position_offset: desc.position_offset,
        group_offset: desc.group_offset.map_or(0, std::num::NonZeroU16::get),
        normal_offset: desc.normal_offset.map_or(0, std::num::NonZeroU16::get),
        texcoord0_offset: desc.texcoord0_offset.map_or(0, std::num::NonZeroU16::get),
        texcoord_sets: [
            desc.texcoord1_offset,
            desc.texcoord2_offset,
            desc.texcoord3_offset,
            desc.texcoord4_offset,
            desc.texcoord5_offset,
        ]
        .map(|o| o.map_or(0, std::num::NonZeroU16::get)),
        tangent_frame: [desc.tangent_offset, desc.bitangent_offset]
            .map(|o| o.map_or(0, std::num::NonZeroU16::get)),
        // The layout half of the key is all a `MeshDesc` can say. The blend
        // equation is per DRAW, not per mesh -- one uploaded mesh may
        // legitimately be drawn under different materials -- so it is filled
        // in at record time by `PipelineKey::with_blend` and defaults to the
        // unblended case here.
        blend: None,
        depth: DepthRule::OPAQUE,
        cull: crate::FaceCull::None,
        leaf: false,
        air: true,
    }
}

/// One binding at the stride, and **four** attributes.
///
/// Attributes 1, 2 and 3 **alias the position** when the geoset carries no
/// normal, no texcoord or no group index respectively. Vulkan requires every
/// shader input `Location` to have a matching attribute, so a `None` normal
/// with a shader declaring `location = 1` is invalid; the two ways out are a
/// second shader pair or a second pipeline variant, and both are refused for
/// one `map_or`. Two attributes may legally share an offset, and the fragment
/// shader ignores the value entirely when the corresponding flag is clear.
///
/// **Attribute 3, the group index, is bound before any shader reads it, and
/// that is deliberate.** `mesh.vert` declares locations 0, 1 and 2 only;
/// Vulkan permits a vertex attribute the shader does not consume.
///
/// All three aliases are guaranteed in bounds by the `position_offset + 12 <=
/// stride` check: attribute 1 reads the same twelve bytes, attribute 2 is
/// `R32G32_SFLOAT` so it reads the position's first eight, and attribute 3 is
/// `R32_UINT` so it reads the first four — `8 < 12` and `4 < 12`.
///
/// **The group's alias is sound and not merely in bounds**, which is a
/// separate claim and the one that matters once a shader does read it: the
/// client requires the group FVF bit whenever there is more than one group, so a
/// geoset with no group attribute has exactly **one** group. Whatever the
/// aliased position bytes reinterpret to, a clamp against the uploaded palette
/// count sends every such vertex to group 0.
///
/// `vertexAttributeAccessBeyondStride` is therefore never needed — which
/// matters because `CapabilityProfile::floor` does not grant it.
pub(super) fn vertex_input_state(key: PipelineKey) -> VertexInputState {
    let normal_offset = if key.normal_offset == 0 {
        key.position_offset
    } else {
        key.normal_offset
    };
    let texcoord0_offset = if key.texcoord0_offset == 0 {
        key.position_offset
    } else {
        key.texcoord0_offset
    };
    let group_offset = if key.group_offset == 0 {
        key.position_offset
    } else {
        key.group_offset
    };
    // Sets 1-3 at locations 4-6, aliasing the position when absent (as
    // attribute 2 does); a stage never samples an absent set, the caller
    // refuses that program.
    let [uv1, uv2, uv3, uv4, uv5] = key
        .texcoord_sets
        .map(|o| if o == 0 { key.position_offset } else { o });
    // The tangent frame at locations 7-8 (`dx9s.vert`), aliasing the
    // position when absent like the normal: `dx9s::vertex::stage_keys`
    // refuses a tangent-space key on a mesh without the frame.
    let [tangent, bitangent] = key
        .tangent_frame
        .map(|o| if o == 0 { key.position_offset } else { o });
    let vec3 = |offset: u16| VertexInputAttributeDescription {
        binding: 0,
        format: Format::R32G32B32_SFLOAT,
        offset: u32::from(offset),
        ..Default::default()
    };
    let uv = |offset: u16| VertexInputAttributeDescription {
        binding: 0,
        format: Format::R32G32_SFLOAT,
        offset: u32::from(offset),
        ..Default::default()
    };

    VertexInputState::new()
        .binding(
            0,
            VertexInputBindingDescription {
                stride: u32::from(key.stride),
                input_rate: VertexInputRate::Vertex,
                ..Default::default()
            },
        )
        .attribute(
            0,
            VertexInputAttributeDescription {
                binding: 0,
                format: Format::R32G32B32_SFLOAT,
                offset: u32::from(key.position_offset),
                ..Default::default()
            },
        )
        .attribute(
            1,
            VertexInputAttributeDescription {
                binding: 0,
                format: Format::R32G32B32_SFLOAT,
                offset: u32::from(normal_offset),
                ..Default::default()
            },
        )
        .attribute(
            2,
            VertexInputAttributeDescription {
                binding: 0,
                format: Format::R32G32_SFLOAT,
                offset: u32::from(texcoord0_offset),
                ..Default::default()
            },
        )
        .attribute(
            3,
            VertexInputAttributeDescription {
                binding: 0,
                format: Format::R32_UINT,
                offset: u32::from(group_offset),
                ..Default::default()
            },
        )
        .attribute(4, uv(uv1))
        .attribute(5, uv(uv2))
        .attribute(6, uv(uv3))
        .attribute(7, vec3(tangent))
        .attribute(8, vec3(bitangent))
        // Sets 4-5 at locations 9-10, for an authored vertex program
        // (`dx9s::vs`); aliasing the position when absent, as sets 1-3 do.
        .attribute(9, uv(uv4))
        .attribute(10, uv(uv5))
}

#[cfg(test)]
mod coverage_tests {
    use std::num::NonZeroU16;

    use eden_assets::model::MeshDesc;

    use super::{
        AIR_DRAW_ID, ColorComponents, PipelineKey, build_pipeline, draw_blend_state, pipeline_key,
        without_air,
    };
    use crate::antialias::{AntiAlias, MsaaLevel};
    use crate::gpu_tests::device_or_skip;
    use crate::mesh::registry::Program;
    use crate::{Blend, BlendFactor, OffscreenTarget};

    fn position_only() -> MeshDesc {
        MeshDesc::bare(3, NonZeroU16::new(12).unwrap_or(NonZeroU16::MAX), 3)
    }

    /// OURS (`crate::antialias`): alpha-to-coverage on a depth-writing
    /// opaque mesh pipeline and a leaf's SRCALPHA/INVSRCALPHA one in an MSAA
    /// subpass, never on another over row (a ghost would be dots), an
    /// additive row or at one sample. Fails if `build_with`'s `coverage` is
    /// `None`, so the MSAA cut-outs lose it, or if its `key.leaf` is dropped.
    #[test]
    fn alpha_to_coverage_is_on_for_cut_outs_under_msaa_only() {
        let Some(device) = device_or_skip("alpha-to-coverage") else {
            return;
        };
        let msaa = OffscreenTarget::with_depth_aa(&device, [8, 8], AntiAlias::Msaa(MsaaLevel::X4))
            .expect("a 4x target");
        let one = OffscreenTarget::with_depth(&device, [8, 8]).expect("a one-sample target");
        let program = device
            .mesh_pipelines()
            .program(Program::Bindless)
            .expect("the bindless program");
        let key = pipeline_key(position_only());
        let leaf = PipelineKey { leaf: true, ..key };
        let blend = |src, dst| Some(Blend { src, dst });
        let coverage = |target: &OffscreenTarget, key: PipelineKey, blend| {
            build_pipeline(
                device.device(),
                target.subpass(),
                key.with_blend(blend),
                [&program.vertex, &program.fragment],
                &program.layout,
            )
            .expect("the pipeline builds")
            .multisample_state()
            .is_some_and(|state| state.alpha_to_coverage_enable)
        };
        let over = blend(BlendFactor::SrcAlpha, BlendFactor::InvSrcAlpha);
        let additive = blend(BlendFactor::SrcAlpha, BlendFactor::One);
        assert!(coverage(&msaa, key, None), "an opaque cut-out at 4x");
        assert!(coverage(&msaa, leaf, over), "an OVER leaf at 4x");
        assert!(!coverage(&msaa, key, over), "any other OVER row never");
        assert!(!coverage(&msaa, leaf, additive), "an additive row never");
        assert!(!coverage(&one, leaf, over), "one sample never");
        assert!(!coverage(&one, key, None), "one sample never");
    }

    /// A draw before the air fog's apply has no froxel volume read in its
    /// program, surfaces and all; one after it keeps it, and the glow's stage
    /// has none to leave out.
    ///
    /// Fails when `without_air` answers `None`.
    #[test]
    fn a_draw_before_the_fogs_apply_has_no_froxel_read() {
        use crate::shadow::surface::{SURFACE_CONSTANT_ID, Surfaces};
        use vulkano::shader::SpecializationConstant::I32;
        let Some(device) = device_or_skip("a pipeline without the froxel read") else {
            return;
        };
        let after = pipeline_key(position_only());
        let before = PipelineKey {
            air: false,
            ..after
        };
        let stage = |program, key| {
            let held = device.mesh_pipelines().program(program).expect("a program");
            without_air(&held.fragment, key).expect("it specialises")
        };
        for program in [Program::Bindless, Program::BindlessSurface(Surfaces::Both)] {
            assert!(stage(program, after).is_none(), "{program:?}");
            let stage = stage(program, before).expect("the stage without it");
            let info = stage.module().specialization_info();
            assert_eq!(info.get(&AIR_DRAW_ID), Some(&I32(0)), "{program:?}");
            let surfaces = matches!(program, Program::BindlessSurface(_));
            assert_eq!(
                info.get(&SURFACE_CONSTANT_ID) == Some(&I32(Surfaces::Both.constant())),
                surfaces,
                "{program:?}"
            );
        }
        assert!(stage(Program::BindlessGlow, before).is_none());
    }

    /// A leaf's OVER pipeline under alpha-to-coverage blends nothing (its alpha
    /// is all coverage, so overlapping foliage parts draw the same picture in
    /// either order); at one sample, and on a part that is no leaf, the row
    /// keeps its blend. Fails when the blend is kept.
    #[test]
    fn an_over_coverage_pipeline_blends_nothing() {
        let Some(device) = device_or_skip("coverage blend") else {
            return;
        };
        let msaa = OffscreenTarget::with_depth_aa(&device, [8, 8], AntiAlias::Msaa(MsaaLevel::X4))
            .expect("a 4x target");
        let one = OffscreenTarget::with_depth(&device, [8, 8]).expect("a one-sample target");
        let program = device
            .mesh_pipelines()
            .program(Program::Bindless)
            .expect("the bindless program");
        let over = Some(Blend {
            src: BlendFactor::SrcAlpha,
            dst: BlendFactor::InvSrcAlpha,
        });
        let key = pipeline_key(position_only()).with_blend(over);
        let leaf = PipelineKey { leaf: true, ..key };
        let blends = |target: &OffscreenTarget, key: PipelineKey| {
            build_pipeline(
                device.device(),
                target.subpass(),
                key,
                [&program.vertex, &program.fragment],
                &program.layout,
            )
            .expect("the pipeline builds")
            .color_blend_state()
            .is_some_and(|state| state.attachments.iter().any(|a| a.blend.is_some()))
        };
        assert!(!blends(&msaa, leaf), "4x: coverage only");
        assert!(blends(&msaa, key), "4x, no leaf: the blend");
        assert!(blends(&one, leaf), "one sample: the blend");
    }

    /// A draw that writes depth only has no colour to write, so the driver need
    /// not shade it; any other row writes all of it. Fails when the mask is
    /// dropped.
    #[test]
    fn a_depth_only_pipeline_writes_no_colour() {
        let Some(device) = device_or_skip("a depth only pipeline") else {
            return;
        };
        let target = OffscreenTarget::with_depth(&device, [8, 8]).expect("a target");
        let mask = |blend| {
            let key = pipeline_key(position_only()).with_blend(Some(blend));
            draw_blend_state(target.subpass(), key).attachments[0].color_write_mask
        };
        assert_eq!(mask(Blend::DEPTH_ONLY), ColorComponents::empty());
        let add = Blend {
            src: BlendFactor::One,
            dst: BlendFactor::One,
        };
        assert_eq!(mask(add), ColorComponents::all());
    }

    /// A stage with two specialization constants (the weather's surfaces
    /// under MSAA) is one pipeline to the driver whatever order their map
    /// iterates in: built again from fresh maps, it adds nothing to the
    /// pipeline cache.
    ///
    /// Fails on: the vendored vulkano without its sort by constant id
    /// (`EDEN PATCH 5` there). A driver whose cache data does
    /// not hold pipelines (`SwiftShader`) cannot fail it.
    #[test]
    fn two_constants_in_any_order_are_one_cached_pipeline() {
        use vulkano::shader::SpecializationConstant::I32;
        let Some(device) = device_or_skip("two constants, one cached pipeline") else {
            return;
        };
        let msaa = OffscreenTarget::with_depth_aa(&device, [8, 8], AntiAlias::Msaa(MsaaLevel::X4))
            .expect("a 4x target");
        let program = device
            .mesh_pipelines()
            .program(Program::Bindless)
            .expect("the bindless program");
        let cached = || {
            let surface = [(crate::shadow::surface::SURFACE_CONSTANT_ID, I32(1))];
            let fragment = program
                .fragment
                .module()
                .base_module()
                .specialize(surface.into_iter().collect())
                .expect("it specialises")
                .entry_point("main")
                .expect("its entry point");
            let _built = build_pipeline(
                device.device(),
                msaa.subpass(),
                pipeline_key(position_only()),
                [&program.vertex, &fragment],
                &program.layout,
            )
            .expect("the pipeline builds");
            crate::pipeline_cache::of(device.device())
                .expect("the device's cache")
                .get_data()
                .expect("its data")
                .len()
        };
        let first = cached();
        for round in 0..16 {
            assert_eq!(cached(), first, "round {round}");
        }
    }
}
