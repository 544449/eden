//! The game's ground footprints, drawn as the client's high tier draws them: the
//! game's own world-space geometry (Eden's `eden_client:: footprints`), the normal
//! map, blend `DESTCOLOR/SRCCOLOR` (MODULATE2X), depth tested, never written. Band
//! 4, ahead of the selection ring (`crate::world_order`).
//!
//! Not hazed.

use std::sync::Arc;

use vulkano::{
    buffer::BufferUsage,
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    image::sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo, SamplerMipmapMode},
    pipeline::{
        PipelineBindPoint, PipelineLayout,
        graphics::{
            color_blend::{AttachmentBlend, BlendFactor, BlendOp},
            vertex_input::VertexInputState,
            viewport::Viewport,
        },
    },
    render_pass::Subpass,
};

use crate::{device::RenderDevice, error::RenderError, terrain::pass::CameraRelative};

type Builder = vulkano::command_buffer::AutoCommandBufferBuilder<
    vulkano::command_buffer::PrimaryAutoCommandBuffer,
>;

/// Bytes per vertex: FVF `0x135` — position, normal, tangent, binormal, uv —
/// then Eden's per-agent style layer and relief
/// (`eden_client::footprints::FootprintStyle`).
pub const VERTEX_STRIDE: u32 = 64;
/// The attributes' byte offsets.
const NORMAL_OFFSET: u32 = 12;
const TANGENT_OFFSET: u32 = 24;
const BINORMAL_OFFSET: u32 = 36;
const UV_OFFSET: u32 = 48;
const LAYER_OFFSET: u32 = 56;
const STRENGTH_OFFSET: u32 = 60;

/// The footprint material's blend: `DESTCOLOR / SRCCOLOR`, `dst = 2 src dst`.
const MODULATE2X: AttachmentBlend = AttachmentBlend {
    src_color_blend_factor: BlendFactor::DstColor,
    dst_color_blend_factor: BlendFactor::SrcColor,
    color_blend_op: BlendOp::Add,
    src_alpha_blend_factor: BlendFactor::DstAlpha,
    dst_alpha_blend_factor: BlendFactor::SrcAlpha,
    alpha_blend_op: BlendOp::Add,
};

/// A generated print's sole darkens by `SHADE x shade x relief` (the shade
/// its layer carries in alpha: the cavity), so the walls and tread read
/// at any sun angle where the client's bump alone loses the edges parallel to
/// the light. OURS; the client's own print (layer 0) is
/// never shaded.
pub const SHADE: f32 = 0.35;

/// This frame's footprints: the vertices (`VERTEX_STRIDE` bytes each), their
/// triangles, and the view.
#[derive(Debug, Clone, Copy)]
pub struct FootprintFrame<'a> {
    /// The vertices, [`VERTEX_STRIDE`] bytes each.
    pub vertices: &'a [u8],
    /// Their triangles.
    pub indices: &'a [u32],
    /// The terrain's camera.
    pub camera: CameraRelative,
    /// The sun's direction of travel (`TerrainEnv::sun_direction`).
    pub sun_direction: [f32; 3],
}

/// The footprint pipeline and its normal map.
#[derive(Debug)]
pub struct FootprintPass {
    device: RenderDevice,
    pipeline: crate::antialias::WorldPipeline,
    layout: Arc<PipelineLayout>,
    sampler: Arc<Sampler>,
    set: Option<Arc<DescriptorSet>>,
}

impl FootprintPass {
    /// The pass on `subpass`, without its normal map yet (draws nothing).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a module, layout, pipeline or sampler.
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        let vk = device.device();
        let stages = [
            crate::shaders::stage!(vk, "footprint.vert")?,
            crate::shaders::stage!(vk, "footprint.frag")?,
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the footprint pipeline layout",
                "create the footprint pipeline layout",
            ],
        )?;
        // Tested, never written: a decal must not occlude the world.
        let pipeline = crate::antialias::WorldPipeline::new(
            vk,
            crate::pipeline_util::blended_overlay_info(
                stages,
                vertex_input_state(),
                subpass,
                &layout,
                MODULATE2X,
            ),
        )
        .map_err(RenderError::vulkan("create the footprint pipeline"))?;
        let sampler = Sampler::new(
            Arc::clone(vk),
            SamplerCreateInfo {
                mag_filter: Filter::Linear,
                min_filter: Filter::Linear,
                mipmap_mode: SamplerMipmapMode::Nearest,
                address_mode: [SamplerAddressMode::ClampToEdge; 3],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the footprint sampler"))?;
        Ok(Self {
            device: device.clone(),
            pipeline,
            layout,
            sampler,
            set: None,
        })
    }

    /// The pipeline for `subpass`'s sample count (`crate::antialias`).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if it will not build.
    pub(crate) fn set_subpass(&mut self, subpass: &Subpass) -> Result<(), RenderError> {
        self.pipeline = self
            .pipeline
            .rebuilt(subpass)
            .map_err(RenderError::vulkan("rebuild the footprint pipeline"))?;
        Ok(())
    }

    /// Uploads the print normal maps, one texture-array layer each (RGBA8,
    /// one extent; layer 0 the client's `.dat 191423`): a style names its
    /// layer, so prints of every style draw in the one draw.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] when a layer is not
    /// `width x height`, or [`RenderError::Vulkan`].
    pub fn set_normal_maps(
        &mut self,
        width: u32,
        height: u32,
        layers: &[&[u8]],
    ) -> Result<(), RenderError> {
        let texels: Vec<u8> = layers.concat();
        let count = u32::try_from(layers.len()).unwrap_or(0);
        let view = crate::terrain::shiny::upload_array_extent(
            &self.device,
            [width, height],
            count,
            &texels,
        )?;
        let set_layout = self
            .layout
            .set_layouts()
            .first()
            .ok_or(RenderError::Vulkan {
                context: "find the footprint descriptor set layout",
                source: "the footprint pipeline declares no set 0".into(),
            })?;
        self.set = Some(
            DescriptorSet::new(
                self.device.descriptor_set_allocator(),
                Arc::clone(set_layout),
                [WriteDescriptorSet::image_view_sampler(
                    0,
                    view,
                    Arc::clone(&self.sampler),
                )],
                [],
            )
            .map_err(RenderError::vulkan("create the footprint descriptor set"))?,
        );
        Ok(())
    }

    /// Records `frame`'s footprints; nothing without a normal map or prints.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation or recording failure.
    pub fn draw(
        &self,
        builder: &mut Builder,
        extent: [u32; 2],
        frame: &FootprintFrame<'_>,
    ) -> Result<(), RenderError> {
        let Some(set) = self.set.as_ref() else {
            return Ok(());
        };
        let stride = usize::try_from(VERTEX_STRIDE).unwrap_or(usize::MAX);
        let vertex_count = frame.vertices.len().checked_div(stride).unwrap_or(0);
        if frame.indices.is_empty()
            || frame
                .indices
                .iter()
                .any(|&i| usize::try_from(i).map_or(true, |i| i >= vertex_count))
        {
            return Ok(());
        }
        let vertices = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::VERTEX_BUFFER,
            frame.vertices.iter().copied(),
            "allocate the footprint vertices",
        )?;
        let indices = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::INDEX_BUFFER,
            frame.indices.iter().copied(),
            "allocate the footprint indices",
        )?;
        let [ex, ey, ez] = frame.camera.camera_pos;
        let [sx, sy, sz] = frame.sun_direction;
        let push: [f32; 24] = {
            let mut values = frame
                .camera
                .view_proj
                .into_iter()
                .flatten()
                .chain([ex, ey, ez, 0.0, sx, sy, sz, SHADE]);
            core::array::from_fn(|_| values.next().unwrap_or(0.0))
        };
        let side = |v: u32| u16::try_from(v).map_or(f32::from(u16::MAX), f32::from);
        let index_count = u32::try_from(frame.indices.len()).unwrap_or(u32::MAX);
        builder
            .set_viewport(
                0,
                [Viewport {
                    offset: [0.0, 0.0],
                    extent: [side(extent[0]), side(extent[1])],
                    depth_range: 0.0..=1.0,
                }]
                .into_iter()
                .collect(),
            )
            .map_err(RenderError::vulkan("set the footprint viewport"))?
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the footprint pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(&self.layout),
                0,
                Arc::clone(set),
            )
            .map_err(RenderError::vulkan("bind the footprint set"))?
            .push_constants(Arc::clone(&self.layout), 0, push)
            .map_err(RenderError::vulkan("push the footprint constants"))?
            .bind_vertex_buffers(0, vertices)
            .map_err(RenderError::vulkan("bind the footprint vertices"))?
            .bind_index_buffer(indices)
            .map_err(RenderError::vulkan("bind the footprint indices"))?;
        // SAFETY: every index was checked above against the vertex count of
        // the buffer bound for this draw, and the pipeline reads binding 0 at
        // `VERTEX_STRIDE` only.
        unsafe { builder.draw_indexed(index_count, 1, 0, 0, 0) }
            .map_err(RenderError::vulkan("record the footprint draw"))?;
        Ok(())
    }
}

/// Binding 0 at [`VERTEX_STRIDE`]: the five FVF `0x135` fields.
fn vertex_input_state() -> VertexInputState {
    crate::pipeline_util::vertex_input(
        VERTEX_STRIDE,
        &[
            (Format::R32G32B32_SFLOAT, 0),
            (Format::R32G32B32_SFLOAT, NORMAL_OFFSET),
            (Format::R32G32B32_SFLOAT, TANGENT_OFFSET),
            (Format::R32G32B32_SFLOAT, BINORMAL_OFFSET),
            (Format::R32G32_SFLOAT, UV_OFFSET),
            (Format::R32_SFLOAT, LAYER_OFFSET),
            (Format::R32_SFLOAT, STRENGTH_OFFSET),
        ],
    )
}
