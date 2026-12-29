//! The game's health bar and "V" arrow over a living agent (the client's character
//! bar): the pass that draws the meshes the client
//! side builds (`eden_client::char_bar`).
//!
//! The per-pixel maths (pass 0 modulated by the submodel colour, pass 1 over
//! it, the per-pass alpha test, the fold, the haze) and the pipeline state
//! (row 7, depth tested and not written, cull none, linear sampling) follow
//! the client's two layers (texFlags `0x18a` / `0x180`).
//!
//! # Renderer-neutral in
//!
//! A marker arrives as a [`MarkerDraw`]: which image, the submodel colour, and
//! a triangle list of world-space [`MarkerVertex`]es. The caller keeps the
//! client's order (far to near, each bar then its arrow) and the pass draws in
//! it, one draw per marker, after the world; while Day and Night finishes the
//! frame, into a picture of their own (`crate::marker_layer`).

use std::sync::Arc;

use vulkano::{
    buffer::{BufferUsage, Subbuffer},
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    image::{
        sampler::{
            Filter, LOD_CLAMP_NONE, Sampler, SamplerAddressMode, SamplerCreateInfo,
            SamplerMipmapMode,
        },
        view::ImageView,
    },
    pipeline::{
        GraphicsPipeline, PipelineBindPoint, PipelineLayout,
        graphics::{
            color_blend::{AttachmentBlend, BlendFactor},
            vertex_input::VertexInputState,
            viewport::Viewport,
        },
    },
    render_pass::Subpass,
};

use crate::{
    device::RenderDevice, error::RenderError, terrain::pass::CameraRelative, texture,
    water::shore::FOAM_BLEND,
};

/// Bytes per marker vertex: `float3` position, `float2` uv0, `float2` uv1.
pub const VERTEX_STRIDE: u32 = 28;
/// Byte offset of uv0 in a vertex.
const UV0_OFFSET: u32 = 12;
/// Byte offset of uv1 in a vertex.
const UV1_OFFSET: u32 = 20;
/// Floats in the push block: a `mat4` and two `vec4`s, 96 bytes.
pub const PUSH_FLOATS: usize = 24;
/// Floats in the uniform block: the fog operands and colour.
pub const SHADING_FLOATS: usize = 8;
/// Fog operands that fog nothing: `f = 0 · depth + 1` (`TerrainEnv::unfogged`).
const UNFOGGED: [f32; 4] = [0.0, 1.0, 0.0, 0.0];
/// A byte channel's full scale.
const CHANNEL_MAX: f32 = 255.0;

/// Row 7, straight alpha. The alpha is kept as coverage: the markers' own
/// picture is laid over the frame by it.
pub(crate) const MARKER_BLEND: AttachmentBlend = AttachmentBlend {
    src_alpha_blend_factor: BlendFactor::One,
    ..FOAM_BLEND
};

/// Which image a marker samples. The caller decodes the `.dat` file named on
/// each variant and hands it to [`AgentMarkerPass::set_image`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkerTexture {
    /// `.dat` 95099 (256×128): the health bar.
    Bar,
    /// `.dat` 104587 (64×32): the "V" arrow.
    Arrow,
}

/// One vertex, world space (the game's `−Z` up).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MarkerVertex {
    /// World position.
    pub position: [f32; 3],
    /// Layer 0's texture coordinate (pass 0).
    pub uv0: [f32; 2],
    /// Layer 1's (pass 1).
    pub uv1: [f32; 2],
}

/// One marker to draw: borrowed by [`AgentMarkerPass::set_markers`], which
/// keeps a copy for the next frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkerDraw<'a> {
    /// The image.
    pub texture: MarkerTexture,
    /// The submodel colour, `0xAARRGGBB`: its RGB modulates pass 0, its
    /// alpha does not enter (layer 0 has no alpha-arg bit).
    pub argb: u32,
    /// The vertices.
    pub vertices: &'a [MarkerVertex],
    /// A triangle list into [`MarkerDraw::vertices`].
    pub indices: &'a [u16],
}

/// A kept [`MarkerDraw`].
#[derive(Clone, Debug, PartialEq)]
struct Marker {
    texture: MarkerTexture,
    argb: u32,
    vertices: Vec<MarkerVertex>,
    indices: Vec<u16>,
}

/// What one frame of markers is seen with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkerFrame {
    /// The terrain's camera.
    pub camera: CameraRelative,
    /// The terrain's fog operands (`TerrainEnv::fog_params`).
    pub fog_params: [f32; 4],
    /// The terrain's fog colour (`TerrainEnv::fog_colour`).
    pub fog_colour: [f32; 4],
}

impl MarkerFrame {
    /// Seen with `camera`, fogged as the terrain under `env`.
    #[must_use]
    pub const fn new(camera: CameraRelative, env: &crate::light::TerrainEnv) -> Self {
        Self {
            camera,
            fog_params: env.fog_params,
            fog_colour: env.fog_colour,
        }
    }
}

/// What the last [`AgentMarkerPass::draw`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkerStats {
    /// Markers drawn.
    pub drawn: usize,
    /// Their image was never set.
    pub no_image: usize,
    /// No whole triangle, or an index past the vertices.
    pub malformed: usize,
}

/// The submodel colour as the push block's `vec4`, 0..=1 per channel.
#[must_use]
pub fn colour_vec4(argb: u32) -> [f32; 4] {
    let [a, r, g, b] = argb.to_be_bytes();
    [r, g, b, a].map(|c| f32::from(c) / CHANNEL_MAX)
}

/// The push block both stages declare, for one marker.
#[must_use]
pub fn push_block(argb: u32, frame: &MarkerFrame) -> [f32; PUSH_FLOATS] {
    let [ex, ey, ez] = frame.camera.camera_pos;
    let mut values = frame
        .camera
        .view_proj
        .into_iter()
        .flatten()
        .chain([ex, ey, ez, 0.0])
        .chain(colour_vec4(argb));
    core::array::from_fn(|_| values.next().unwrap_or(0.0))
}

/// The marker pipeline, its two images and the markers the next frame draws.
#[derive(Debug)]
pub struct AgentMarkerPass {
    device: RenderDevice,
    pipeline: crate::antialias::WorldPipeline,
    layout: Arc<PipelineLayout>,
    sampler: Arc<Sampler>,
    shading: Subbuffer<[f32]>,
    /// What `shading` holds.
    fog: [f32; SHADING_FLOATS],
    bar: Option<(Arc<ImageView>, Arc<DescriptorSet>)>,
    arrow: Option<(Arc<ImageView>, Arc<DescriptorSet>)>,
    markers: Vec<Marker>,
    stats: MarkerStats,
}

impl AgentMarkerPass {
    /// Builds the pipeline for `subpass`, unfogged, with no image and no
    /// marker.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any device failure.
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        let vk = device.device();
        let stages = [
            crate::shaders::stage!(vk, "agent_markers.vert")?,
            crate::shaders::stage!(vk, "agent_markers.frag")?,
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the marker pipeline layout",
                "create the marker pipeline layout",
            ],
        )?;
        // `matFlags 0`: neither cull bit.
        // Translucent: tested against the world, never written.
        // Row 7 (`texOps 7` on both layers): the shore's and the
        // ring's equation.
        let pipeline = crate::antialias::WorldPipeline::new(
            vk,
            crate::pipeline_util::blended_overlay_info(
                stages,
                vertex_input_state(),
                subpass,
                &layout,
                MARKER_BLEND,
            ),
        )
        .map_err(RenderError::vulkan("create the marker pipeline"))?;
        let sampler = marker_sampler(device)?;
        let fog = shading_block(UNFOGGED, [0.0; 4]);
        let shading = uniform(device, fog)?;
        Ok(Self {
            device: device.clone(),
            pipeline,
            layout,
            sampler,
            shading,
            fog,
            bar: None,
            arrow: None,
            markers: Vec::new(),
            stats: MarkerStats::default(),
        })
    }

    /// The pipeline, for state inspection.
    #[must_use]
    pub fn pipeline(&self) -> &Arc<GraphicsPipeline> {
        &self.pipeline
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
            .map_err(RenderError::vulkan("rebuild the marker pipeline"))?;
        Ok(())
    }

    /// Uploads `image` (RGBA8, level 0; mips are generated).
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] for a short buffer, and
    /// [`RenderError::Vulkan`] for any device failure.
    pub fn set_image(
        &mut self,
        image: MarkerTexture,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        texture::check_rgba8_len(width, height, rgba)?;
        let view = upload_texture(&self.device, width, height, rgba)?;
        let set = descriptor_set(
            &self.device,
            &self.layout,
            &self.shading,
            &self.sampler,
            &view,
        )?;
        *self.image_slot(image) = Some((view, set));
        Ok(())
    }

    /// The markers the **next** frame draws, in order; replaces the last
    /// frame's. Empty draws none.
    pub fn set_markers(&mut self, draws: &[MarkerDraw<'_>]) {
        self.markers.clear();
        self.markers.extend(draws.iter().map(|d| Marker {
            texture: d.texture,
            argb: d.argb,
            vertices: d.vertices.to_vec(),
            indices: d.indices.to_vec(),
        }));
    }

    /// [`area_of`] the next frame's markers.
    pub(crate) fn area(
        &self,
        camera: &CameraRelative,
        extent: [u32; 2],
    ) -> Option<crate::marker_layer::Area> {
        area_of(&self.markers, camera, extent)
    }

    /// What the last [`AgentMarkerPass::draw`] did.
    #[must_use]
    pub const fn last_stats(&self) -> MarkerStats {
        self.stats
    }

    fn image_slot(
        &mut self,
        image: MarkerTexture,
    ) -> &mut Option<(Arc<ImageView>, Arc<DescriptorSet>)> {
        match image {
            MarkerTexture::Bar => &mut self.bar,
            MarkerTexture::Arrow => &mut self.arrow,
        }
    }

    fn set_for(&self, image: MarkerTexture) -> Option<&Arc<DescriptorSet>> {
        match image {
            MarkerTexture::Bar => self.bar.as_ref(),
            MarkerTexture::Arrow => self.arrow.as_ref(),
        }
        .map(|(_, set)| set)
    }

    /// Rewrites the fog block when `frame`'s differs from the one bound: a map
    /// change, not a frame.
    fn sync_fog(&mut self, frame: &MarkerFrame) -> Result<(), RenderError> {
        let block = shading_block(frame.fog_params, frame.fog_colour);
        // Bit-exact on purpose: any change at all rebuilds the block.
        if block.map(f32::to_bits) == self.fog.map(f32::to_bits) {
            return Ok(());
        }
        self.shading = uniform(&self.device, block)?;
        self.fog = block;
        for image in [MarkerTexture::Bar, MarkerTexture::Arrow] {
            let view = self
                .image_slot(image)
                .as_ref()
                .map(|(view, _)| Arc::clone(view));
            if let Some(view) = view {
                let set = descriptor_set(
                    &self.device,
                    &self.layout,
                    &self.shading,
                    &self.sampler,
                    &view,
                )?;
                *self.image_slot(image) = Some((view, set));
            }
        }
        Ok(())
    }

    /// Records the kept markers, in order, into the render pass the caller
    /// has begun, over a full `extent` viewport; nothing is recorded when
    /// none can draw.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any allocation or recording failure, or an
    /// extent past any viewport.
    pub fn draw(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        frame: &MarkerFrame,
    ) -> Result<(), RenderError> {
        self.sync_fog(frame)?;
        let mut stats = MarkerStats::default();
        let mut vertices: Vec<u8> = Vec::new();
        // (marker, first vertex, vertex count) for each drawable marker,
        // triangles expanded so one non-indexed buffer serves every draw.
        let mut draws: Vec<(usize, u32, u32)> = Vec::new();
        for (at, marker) in self.markers.iter().enumerate() {
            if self.set_for(marker.texture).is_none() {
                stats.no_image = stats.no_image.saturating_add(1);
                continue;
            }
            // Whole triangles only: a trailing partial one is dropped.
            let corners: Option<Vec<&MarkerVertex>> = marker
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .flatten()
                .map(|&i| marker.vertices.get(usize::from(i)))
                .collect();
            let Some(corners) = corners.filter(|c| !c.is_empty()) else {
                stats.malformed = stats.malformed.saturating_add(1);
                continue;
            };
            let first = vertex_count(&vertices);
            for v in corners {
                for value in v.position.iter().chain(&v.uv0).chain(&v.uv1) {
                    vertices.extend_from_slice(&value.to_le_bytes());
                }
            }
            let count = vertex_count(&vertices).saturating_sub(first);
            draws.push((at, first, count));
            stats.drawn = stats.drawn.saturating_add(1);
        }
        self.stats = stats;
        if draws.is_empty() {
            return Ok(());
        }
        let buffer = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::VERTEX_BUFFER,
            vertices,
            "allocate the marker vertex buffer",
        )?;
        builder
            .set_viewport(0, [viewport(extent)?].into_iter().collect())
            .map_err(RenderError::vulkan("set the marker viewport"))?
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the marker pipeline"))?
            .bind_vertex_buffers(0, buffer)
            .map_err(RenderError::vulkan("bind the marker vertices"))?;
        for (at, first, count) in draws {
            let Some(marker) = self.markers.get(at) else {
                continue;
            };
            let Some(set) = self.set_for(marker.texture) else {
                continue;
            };
            builder
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    Arc::clone(&self.layout),
                    0,
                    Arc::clone(set),
                )
                .map_err(RenderError::vulkan("bind the marker descriptor set"))?
                .push_constants(Arc::clone(&self.layout), 0, push_block(marker.argb, frame))
                .map_err(RenderError::vulkan("push the marker constants"))?;
            // SAFETY: `first + count` vertices were written to the buffer
            // bound above for this marker, whole triangles each, and the
            // pipeline reads only binding 0 at `VERTEX_STRIDE`.
            unsafe { builder.draw(count, 1, first, 0) }
                .map_err(RenderError::vulkan("record a marker draw"))?;
        }
        Ok(())
    }
}

/// The pixels of a frame of `extent` that `markers` can cover, seen with
/// `camera`; `None`: none is on it.
fn area_of(
    markers: &[Marker],
    camera: &CameraRelative,
    extent: [u32; 2],
) -> Option<crate::marker_layer::Area> {
    let corners = markers
        .iter()
        .map(|marker| marker.vertices.iter().map(|vertex| vertex.position));
    crate::marker_layer::area_of(corners, camera, extent)
}

/// A full-target viewport, in the shape [`crate::offscreen`] uses.
fn viewport(extent: [u32; 2]) -> Result<Viewport, RenderError> {
    let side = |value: u32| {
        u16::try_from(value)
            .map(f32::from)
            .map_err(|_| RenderError::Vulkan {
                context: "narrow the marker viewport extent",
                source: format!("extent {value} exceeds any supported viewport dimension").into(),
            })
    };
    let [width, height] = extent;
    Ok(Viewport {
        offset: [0.0, 0.0],
        extent: [side(width)?, side(height)?],
        depth_range: 0.0..=1.0,
    })
}

/// Whole vertices in `bytes`.
fn vertex_count(bytes: &[u8]) -> u32 {
    let stride = usize::try_from(VERTEX_STRIDE).unwrap_or(usize::MAX);
    bytes
        .len()
        .checked_div(stride)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0)
}

/// The uniform block: fog operands, fog colour.
#[must_use]
pub fn shading_block(fog_params: [f32; 4], fog_colour: [f32; 4]) -> [f32; SHADING_FLOATS] {
    let mut values = fog_params.into_iter().chain(fog_colour);
    core::array::from_fn(|_| values.next().unwrap_or(0.0))
}

/// `pos` `R32G32B32_SFLOAT` @0, uv0 `R32G32_SFLOAT` @12, uv1 @20.
fn vertex_input_state() -> VertexInputState {
    crate::pipeline_util::vertex_input(
        VERTEX_STRIDE,
        &[
            (Format::R32G32B32_SFLOAT, 0),
            (Format::R32G32_SFLOAT, UV0_OFFSET),
            (Format::R32G32_SFLOAT, UV1_OFFSET),
        ],
    )
}

/// The markers' texFlags on both layers: bits 7 and 8.
const MARKER_TEX_FLAGS: u32 = 0x180;

/// Linear with mips, U and V `CLAMP_TO_EDGE`: [`MARKER_TEX_FLAGS`] through
/// the client's texFlags address rule (`crate::tex_flags`).
/// The client writes `D3DTADDRESS_CLAMP` (not MIRROR).
fn marker_sampler(device: &RenderDevice) -> Result<Arc<Sampler>, RenderError> {
    let [u, v] = crate::tex_flags::address(MARKER_TEX_FLAGS);
    Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            mipmap_mode: SamplerMipmapMode::Linear,
            lod: 0.0..=LOD_CLAMP_NONE,
            address_mode: [u, v, SamplerAddressMode::ClampToEdge],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the marker sampler"))
}

fn uniform(
    device: &RenderDevice,
    block: [f32; SHADING_FLOATS],
) -> Result<Subbuffer<[f32]>, RenderError> {
    crate::host_buffer::written(
        device.memory_allocator(),
        BufferUsage::UNIFORM_BUFFER,
        block,
        "allocate the marker shading buffer",
    )
}

fn descriptor_set(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    shading: &Subbuffer<[f32]>,
    sampler: &Arc<Sampler>,
    view: &Arc<ImageView>,
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
        context: "find the marker descriptor set layout",
        source: "the marker pipeline declares no set 0".into(),
    })?;
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        [
            WriteDescriptorSet::buffer(0, shading.clone()),
            WriteDescriptorSet::image_view_sampler(1, Arc::clone(view), Arc::clone(sampler)),
        ],
        [],
    )
    .map_err(RenderError::vulkan("create the marker descriptor set"))
}

/// Uploads one marker image with a generated mip chain and waits.
fn upload_texture(
    device: &RenderDevice,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<Arc<ImageView>, RenderError> {
    crate::submit::run_now(
        device,
        crate::submit::contexts!("the marker image upload"),
        |builder| {
            texture::upload_rgba8(
                device,
                builder,
                width,
                height,
                rgba,
                texture::MipChain::Generated,
            )
        },
    )
}

#[cfg(test)]
mod tests;
