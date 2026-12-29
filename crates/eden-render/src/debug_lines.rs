//! World-space debug lines: Eden's own developer instrument for data that has
//! no pixels of its own (trapezoid boundaries, portal edges, A\* paths,
//! collision hulls, agent positions and facing). The one rule is that a line is
//! where it was asked for, so there is no lighting, no tone curve, no material
//! and no texture.
//!
//! # The seam
//!
//! [`DebugLine`] is plain `Copy` data, two world-space endpoints and a colour,
//! with no lifetime and no vulkano on its surface. It is declared here and
//! travels outward, like [`crate::mesh::Transform`] and [`crate::ScenePose`].
//!
//! # Depth
//!
//! Two modes, selected per call. [`DepthMode::Always`] is for a line drawn on
//! terrain: it is coplanar with the ground and would z-fight under a depth test.
//! [`DepthMode::Tested`] is for a line in the world, where being hidden behind a
//! hill is information.
//!
//! There is no depth bias in either: a bias is in depth-buffer units, and passes
//! sharing the depth attachment with different near/far pairs give one offset a
//! different world-space clearance. So a line that is both coplanar with the
//! ground and hidden by the hill in front of it has no mode.
//!
//! Neither mode writes depth, so the lines never change what other geometry is
//! tested against.
//!
//! # Camera
//!
//! [`DebugLinePass::record`] takes the caller's [`CameraRelative`] as it is and
//! derives no near/far pair of its own, which would put a second depth encoding
//! into a shared buffer. Positions are subtracted from the eye before
//! projection, as `terrain.vert` does, so lines do not jitter against the
//! terrain far from the origin.
//!
//! # Off
//!
//! With an empty slice [`DebugLinePass::record`] returns before it allocates,
//! binds or sets anything, so the frame is byte-identical to one without it.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferUsage, Subbuffer},
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    format::Format,
    pipeline::{
        DynamicState, GraphicsPipeline, PipelineLayout, PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{ColorBlendAttachmentState, ColorBlendState},
            depth_stencil::{CompareOp, DepthState, DepthStencilState},
            input_assembly::{InputAssemblyState, PrimitiveTopology},
            multisample::MultisampleState,
            rasterization::RasterizationState,
            vertex_input::{
                VertexInputAttributeDescription, VertexInputBindingDescription, VertexInputRate,
                VertexInputState,
            },
            viewport::{Viewport, ViewportState},
        },
    },
    render_pass::Subpass,
};

use crate::{device::RenderDevice, error::RenderError, terrain::pass::CameraRelative};

/// Byte offset of a line vertex's position: three `f32`.
const POSITION_OFFSET: u32 = 0;

/// Byte offset of a line vertex's colour: four `f32`, straight RGBA.
const COLOUR_OFFSET: u32 = 12;

/// Bytes one line vertex occupies. Position then colour, tightly packed.
///
/// **No padding, and the test asserts the sum rather than the literal**, so a
/// silently introduced pad byte is a failing test rather than a shader that
/// reads every vertex but the first at the wrong address.
const LINE_VERTEX_STRIDE: u32 = 28;

/// Vertices one [`DebugLine`] contributes: its two endpoints.
const VERTICES_PER_LINE: usize = 2;

/// One world-space line segment and the colour it is drawn in.
///
/// Plain `Copy` data: no lifetime, no vulkano, nothing borrowed from an asset
/// buffer — the seam's contract for anything crossing a crate
/// boundary near the renderer.
///
/// Positions are **game world space, exactly as stored** — no basis change, no
/// unit scaling, no `Y` flip — the same rule `mesh.vert` and `terrain.vert`
/// state. World up is `−Z`, so a vertical line is one that varies
/// in `z`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DebugLine {
    /// The first endpoint, in game world space.
    pub from: [f32; 3],
    /// The second endpoint, in game world space.
    pub to: [f32; 3],
    /// Straight RGBA in `0.0..=1.0`, written to the framebuffer **unchanged**.
    ///
    /// No lighting, no tone curve, no sRGB encode: every target in this crate
    /// is a non-sRGB `UNORM` format and no fragment shader here applies a gamma
    /// encode, so `1.0` lands as `255`. That is what lets a developer read a
    /// colour back out of a screenshot and know which line they are looking at.
    pub colour: [f32; 4],
}

/// How a batch of debug lines interacts with the depth attachment.
///
/// **Neither variant writes depth.** See this module's docs for why there is no
/// depth-bias variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DepthMode {
    /// `LESS_OR_EQUAL` against whatever the earlier passes left, so the line is
    /// hidden by geometry in front of it.
    ///
    /// For lines that live **in** the world — an agent's facing ray, a hull
    /// edge — where occlusion is information.
    Tested,
    /// `CompareOp::Always`: no depth comparison at all.
    ///
    /// For lines drawn **on** a surface — trapezoid boundaries, portal edges, a
    /// path across the ground — which are coplanar with it by construction and
    /// would otherwise z-fight. It is also the mode to reach for when the
    /// question is *"where is this thing?"* rather than *"can I see it?"*.
    Always,
}

/// The debug-line pipelines: one per [`DepthMode`], sharing one layout.
///
/// Both are built in [`DebugLinePass::new`] rather than lazily. Two pipelines
/// is the whole cache, so a key type and a map would be more machinery than
/// subject.
#[derive(Debug)]
pub struct DebugLinePass {
    tested: Arc<GraphicsPipeline>,
    always: Arc<GraphicsPipeline>,
    layout: Arc<PipelineLayout>,
}

impl DebugLinePass {
    /// Builds both pipelines for `subpass`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if `subpass` has **no depth attachment**, and
    /// for any shader-module, layout or pipeline failure.
    ///
    /// # The depth-attachment guard
    ///
    /// Vulkan would refuse the pipeline anyway
    /// (`VUID-VkGraphicsPipelineCreateInfo-renderPass-06043`); the guard makes
    /// the error name [`DepthMode`] and
    /// [`OffscreenTarget::with_depth`](crate::offscreen::OffscreenTarget::with_depth).
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        if subpass.subpass_desc().depth_stencil_attachment.is_none() {
            return Err(RenderError::Vulkan {
                context: "build the debug-line pipelines",
                source: "the subpass has no depth attachment, so `DepthMode` would decide \
                         nothing; build this pass against a target created with \
                         `OffscreenTarget::with_depth`"
                    .into(),
            });
        }

        let vk = device.device();
        let stages = [
            crate::shaders::stage!(vk, "line.vert")?,
            crate::shaders::stage!(vk, "line.frag")?,
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the debug-line pipeline layout",
                "create the debug-line pipeline layout",
            ],
        )?;

        let tested = build_pipeline(
            device,
            subpass,
            &stages,
            &layout,
            CompareOp::LessOrEqual,
            "create the depth-tested debug-line pipeline",
        )?;
        let always = build_pipeline(
            device,
            subpass,
            &stages,
            &layout,
            CompareOp::Always,
            "create the always-drawn debug-line pipeline",
        )?;

        Ok(Self {
            tested,
            always,
            layout,
        })
    }

    /// Records one batch of lines into a render pass the **caller** has begun.
    ///
    /// The host owns the frame, matching
    /// [`TerrainScene::record`](crate::terrain::pass::TerrainScene::record): a
    /// window records this into its swapchain frame and a test records it into
    /// an [`OffscreenTarget`](crate::offscreen::OffscreenTarget). There is one
    /// renderer and two hosts.
    ///
    /// `camera` is taken **verbatim**. This pass derives no near/far pair of its
    /// own — see this module's docs for
    /// what happens when a pass sharing a depth attachment picks its own.
    ///
    /// Call it once per [`DepthMode`] you need; a single call is one mode, which
    /// is what keeps the mode visible at the call site rather than baked into a
    /// per-line field nobody sets deliberately.
    ///
    /// **An empty `lines` returns immediately, before allocating or binding
    /// anything.** That is what makes a frame with the instrument off
    /// byte-identical to a frame from before it existed.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for the vertex-buffer allocation or any
    /// recording failure.
    pub fn record(
        &self,
        device: &RenderDevice,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        camera: CameraRelative,
        mode: DepthMode,
        lines: &[DebugLine],
    ) -> Result<(), RenderError> {
        // Before anything else. See the method docs and
        // `no_lines_is_byte_identical_to_never_recording_the_pass`.
        if lines.is_empty() {
            return Ok(());
        }

        let vertex_count = lines
            .len()
            .checked_mul(VERTICES_PER_LINE)
            .and_then(|count| u32::try_from(count).ok())
            .ok_or_else(|| RenderError::Vulkan {
                context: "count the debug-line vertices",
                source: "more debug lines than a draw can address".into(),
            })?;

        let vertices: Subbuffer<[u8]> = crate::host_buffer::written(
            device.memory_allocator(),
            BufferUsage::VERTEX_BUFFER,
            vertex_bytes(lines),
            "allocate the debug-line vertex buffer",
        )?;

        // `mat4` then `vec4`, matching the block `line.vert` declares. Built by
        // iterator rather than by offset arithmetic: a hand-written offset here
        // is a silent mis-push, not a compile error.
        //
        // 80 bytes against a guaranteed `maxPushConstantsSize` of 128, so this
        // fits a conforming floor device with room to spare. The eye is padded
        // to a `vec4` because a `vec3` in a push block is 16-byte aligned.
        let push: [f32; 20] = {
            let eye = [
                camera.camera_pos[0],
                camera.camera_pos[1],
                camera.camera_pos[2],
                0.0,
            ];
            let mut values = camera.view_proj.into_iter().flatten().chain(eye);
            core::array::from_fn(|_| values.next().unwrap_or(0.0))
        };

        let pipeline = match mode {
            DepthMode::Tested => &self.tested,
            DepthMode::Always => &self.always,
        };

        builder
            .set_viewport(0, [viewport(extent)].into_iter().collect())
            .map_err(RenderError::vulkan("set the debug-line viewport"))?
            .bind_pipeline_graphics(Arc::clone(pipeline))
            .map_err(RenderError::vulkan("bind the debug-line pipeline"))?
            .push_constants(Arc::clone(&self.layout), 0, push)
            .map_err(RenderError::vulkan("push the debug-line constants"))?
            .bind_vertex_buffers(0, vertices)
            .map_err(RenderError::vulkan("bind the debug-line vertices"))?;

        // SAFETY: the draw reads only the vertex buffer bound above, and
        // `vertex_count` is `2 * lines.len()` — exactly the number of vertices
        // `vertex_bytes` wrote into that buffer, computed from the same slice.
        // There is no index buffer, so no index can leave the vertex range.
        unsafe { builder.draw(vertex_count, 1, 0, 0) }
            .map_err(RenderError::vulkan("record the debug-line draw"))?;
        Ok(())
    }
}

/// One pipeline, differing from its sibling only in the depth compare op, so
/// that topology, vertex input and blending cannot drift apart between the two
/// [`DepthMode`]s.
fn build_pipeline(
    device: &RenderDevice,
    subpass: &Subpass,
    stages: &[PipelineShaderStageCreateInfo; 2],
    layout: &Arc<PipelineLayout>,
    compare_op: CompareOp,
    context: &'static str,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    GraphicsPipeline::new(
        Arc::clone(device.device()),
        crate::pipeline_cache::of(device.device()),
        GraphicsPipelineCreateInfo {
            stages: stages.iter().cloned().collect(),
            vertex_input_state: Some(vertex_input_state()),
            input_assembly_state: Some(InputAssemblyState {
                // A line list: a triangle-list assembler would take the vertices
                // in threes and lose lines.
                topology: PrimitiveTopology::LineList,
                ..Default::default()
            }),
            viewport_state: Some(ViewportState::default()),
            // `line_width` stays at the default 1.0. Anything else needs the
            // `wideLines` device feature, which Eden does not request and the
            // portability capability profile does not guarantee; a 1-pixel line
            // is what a debug instrument needs and it costs no feature.
            rasterization_state: Some(RasterizationState::default()),
            multisample_state: Some(MultisampleState::default()),
            depth_stencil_state: Some(DepthStencilState {
                depth: Some(DepthState {
                    // Off in both modes: a line that wrote depth would occlude
                    // geometry drawn after it.
                    write_enable: false,
                    compare_op,
                }),
                depth_bounds: None,
                stencil: None,
                ..Default::default()
            }),
            color_blend_state: Some(ColorBlendState::with_attachment_states(
                subpass.num_color_attachments(),
                // No blending. A debug line is opaque and its colour is the
                // thing being read back; blending would make the read-back a
                // function of what happened to be underneath.
                ColorBlendAttachmentState::default(),
            )),
            dynamic_state: [DynamicState::Viewport].into_iter().collect(),
            subpass: Some(subpass.clone().into()),
            ..GraphicsPipelineCreateInfo::layout(Arc::clone(layout))
        },
    )
    .map_err(RenderError::vulkan(context))
}

/// One binding at [`LINE_VERTEX_STRIDE`], and two attributes.
fn vertex_input_state() -> VertexInputState {
    let mut state = VertexInputState::new().binding(
        0,
        VertexInputBindingDescription {
            stride: LINE_VERTEX_STRIDE,
            input_rate: VertexInputRate::Vertex,
            ..Default::default()
        },
    );
    for (location, format, offset) in [
        (0, Format::R32G32B32_SFLOAT, POSITION_OFFSET),
        (1, Format::R32G32B32A32_SFLOAT, COLOUR_OFFSET),
    ] {
        state = state.attribute(
            location,
            VertexInputAttributeDescription {
                binding: 0,
                format,
                offset,
                ..Default::default()
            },
        );
    }
    state
}

/// Packs `lines` into the vertex buffer the pipeline expects.
///
/// Two vertices per line, `from` first, each `[position: vec3, colour: vec4]`
/// little-endian and tightly packed. Split out from [`DebugLinePass::record`]
/// so the packing is testable on a machine with no GPU: the CPU tests below
/// pin the endpoint order, the component order and the channel order, none of
/// which a picture can distinguish (a straight segment renders identically
/// with its endpoints swapped).
fn vertex_bytes(lines: &[DebugLine]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(
        lines
            .len()
            .saturating_mul(VERTICES_PER_LINE)
            .saturating_mul(usize::try_from(LINE_VERTEX_STRIDE).unwrap_or(usize::MAX)),
    );
    for line in lines {
        for endpoint in [line.from, line.to] {
            for component in endpoint {
                bytes.extend_from_slice(&component.to_le_bytes());
            }
            for channel in line.colour {
                bytes.extend_from_slice(&channel.to_le_bytes());
            }
        }
    }
    bytes
}

/// The full-target viewport, with this crate's `0..=1` depth range.
fn viewport(extent: [u32; 2]) -> Viewport {
    Viewport {
        offset: [0.0, 0.0],
        // Exact: a target is at most a few thousand pixels a side, far below
        // the 2^24 an `f32` represents exactly.
        extent: [
            f32::from(u16::try_from(extent[0]).unwrap_or(u16::MAX)),
            f32::from(u16::try_from(extent[1]).unwrap_or(u16::MAX)),
        ],
        depth_range: 0.0..=1.0,
    }
}

#[cfg(test)]
mod tests;
