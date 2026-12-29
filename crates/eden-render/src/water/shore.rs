//! The game's shore foam ribbons, drawn right after the water disc.
//!
//! See `eden_client::map_content::shore` for the constants table.
//!
//! # The states
//!
//! * **Blend row 7**, `SRC_ALPHA / ONE_MINUS_SRC_ALPHA`, alpha test
//!   `GEQUAL 0x01` in the shader (the client's foam material).
//! * **Band 6**, after water's band 5 and the band-5 scene draws: its own
//!   `world_order` splice, [`super::WaterPass::draw_shore`].
//! * **Depth test on, write off** — the translucent band.
//! * **[`FaceCull::Ccw`].** The client culls the foam `D3DCULL_CCW`. A quad
//!   folded over at a sharp bend shows its back and is not drawn.
//! * **Sampler: U repeat, V clamp** — the client's: texFlags `0x2900` set
//!   bit 8 (`0x100`), which is CLAMP on V, not MIRROR; see `foam_address`.
//!
//! # The tint follows the light
//!
//! The client sets the shore's lighting each frame with the light the ground
//! gets, blended at the camera. [`ShorePass::set_light`] takes it; the upload's
//! tint is the map's default light.
//!
//! # The foam receives the sun shadow — OURS, not the client
//!
//! The client tints the whole shore with one flat colour (its shore
//! lighting set). Eden (default ON) scales the tint's **sun share** by `mix(1, SunShadow,
//! 0.5)`, keeping the ambient share. As with the other dynamic shadow pieces, the
//! client-accurate switch is `EDEN_SHADOWS=baked`, where the map is inactive and the tint is
//! the flat one. [`ShorePass::set_shadow`] binds the map; until then the placeholder keeps
//! the flat tint.
//!
//! No asset type is named here: the ribbons arrive as bytes and scalars in
//! [`ShoreUpload`], built by `eden-cli` from `eden_client::map_content::shore`.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferUsage, Subbuffer},
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    image::{
        sampler::{Filter, LOD_CLAMP_NONE, Sampler, SamplerAddressMode, SamplerCreateInfo},
        view::ImageView,
    },
    pipeline::{
        GraphicsPipeline, PipelineBindPoint, PipelineLayout,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{AttachmentBlend, BlendFactor, BlendOp},
            vertex_input::VertexInputState,
        },
    },
    render_pass::Subpass,
};

use crate::{
    device::RenderDevice, error::RenderError, face_cull::FaceCull, fog::volume::AirVolume,
    shadow::receiver::ShadowReceiver, texture,
};

/// Bytes per ribbon vertex: `float3` position, `D3DCOLOR`, `float2` uv
/// (the client's shore vertex, stride `0x18`).
pub const VERTEX_STRIDE: u32 = 24;

/// Floats in [`ShoreFrame::push`]: a `mat4` and two `vec4`s, 96 bytes.
pub const PUSH_FLOATS: usize = 24;

/// Floats in the uniform block: tint, fog operands, fog colour, ambient share
/// with the shadow strength.
pub const SHADING_FLOATS: usize = 16;

/// How much of the tint's sun share a full shadow removes (shadowed foam stays
/// partly visible). OURS.
pub const FOAM_SHADOW_STRENGTH: f32 = 0.5;

/// The sun shadow's bindings in set 0 (`shore.frag`'s `GW_SHADOW_*`).
const SHADOW_PARAMS_BINDING: u32 = 2;
const SHADOW_MAP_BINDING: u32 = 3;

/// The client's foam blend, row 7: straight alpha.
pub const FOAM_BLEND: AttachmentBlend = AttachmentBlend {
    src_color_blend_factor: BlendFactor::SrcAlpha,
    dst_color_blend_factor: BlendFactor::OneMinusSrcAlpha,
    color_blend_op: BlendOp::Add,
    src_alpha_blend_factor: BlendFactor::SrcAlpha,
    dst_alpha_blend_factor: BlendFactor::OneMinusSrcAlpha,
    alpha_blend_op: BlendOp::Add,
};

/// One `(chunk, chain)` geoset inside the shared buffers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoreDraw {
    /// First index in [`ShoreUpload::indices`].
    pub first_index: u32,
    /// Indices in this draw.
    pub index_count: u32,
    /// Added to every index of this draw.
    pub vertex_offset: u32,
    /// Index into [`ShoreUpload::textures`].
    pub texture: u32,
    /// Seconds per cycle; `0` is a still ribbon.
    pub period: f32,
}

/// One foam texture, level 0, RGBA8.
#[derive(Clone, Copy, Debug)]
pub struct ShoreTexture<'a> {
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// `width · height · 4` bytes.
    pub rgba: &'a [u8],
    /// The file's own block levels, uploaded unchanged
    /// when they make the full chain and the device samples blocks
    /// (`texture::upload_blocks`, as the scene's textures); `None`: `rgba`
    /// with the generated chain.
    pub blocks: Option<crate::BlockImage<'a>>,
}

/// Whether `t` uploads its own block levels (a full
/// chain on a device that samples blocks) rather than `rgba` with the
/// generated chain, the scene textures' rule (`eden-cli` `scene_texture`).
#[must_use]
pub fn uploads_blocks(t: &ShoreTexture<'_>, device_takes_blocks: bool) -> bool {
    device_takes_blocks && t.blocks.as_ref().is_some_and(crate::BlockImage::full_chain)
}

/// A map's ribbons, renderer-neutral.
#[derive(Clone, Copy, Debug)]
pub struct ShoreUpload<'a> {
    /// [`VERTEX_STRIDE`]-byte records.
    pub vertices: &'a [u8],
    /// Triangle-list indices, per draw relative to its `vertex_offset`.
    pub indices: &'a [u16],
    /// The draws.
    pub draws: &'a [ShoreDraw],
    /// The foam textures the draws name.
    pub textures: &'a [ShoreTexture<'a>],
    /// The foam colour, linear RGB.
    pub tint: [f32; 3],
    /// The ambient share of [`ShoreUpload::tint`] (the map ambient times its
    /// intensity, unfloored): what a full sun shadow leaves. Zero when the map
    /// light did not decode, so a shadow then scales the whole tint.
    pub ambient: [f32; 3],
}

/// What one frame of foam needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoreFrame {
    /// `projection * view` with the camera at the origin, as the water's.
    pub view_proj: [[f32; 4]; 4],
    /// The eye in game world space.
    pub camera: [f32; 3],
    /// The live sea level; the ribbon rides `min(sea_level, 0)`.
    pub sea_level: f32,
    /// Elapsed seconds.
    pub time: f32,
}

impl ShoreFrame {
    /// The push block both stages declare, for one draw of `period` seconds.
    #[must_use]
    pub fn push(&self, period: f32) -> [f32; PUSH_FLOATS] {
        // As the client: `z = seaLevel <= 0 ? seaLevel : 0`.
        let ride = if self.sea_level <= 0.0 {
            self.sea_level
        } else {
            0.0
        };
        let cam = [self.camera[0], self.camera[1], self.camera[2], ride];
        let anim = [self.time, period, 0.0, 0.0];
        let mut values = self.view_proj.into_iter().flatten().chain(cam).chain(anim);
        core::array::from_fn(|_| values.next().unwrap_or(0.0))
    }
}

/// The uniform block: tint, the water's fog operands and colour, then the
/// tint's ambient share with [`FOAM_SHADOW_STRENGTH`].
#[must_use]
pub fn shading_block(
    tint: [f32; 3],
    ambient: [f32; 3],
    fog_params: [f32; 4],
    fog_colour: [f32; 4],
) -> [f32; SHADING_FLOATS] {
    let tint = [tint[0], tint[1], tint[2], 0.0];
    let ambient = [ambient[0], ambient[1], ambient[2], FOAM_SHADOW_STRENGTH];
    let mut values = tint
        .into_iter()
        .chain(fog_params)
        .chain(fog_colour)
        .chain(ambient);
    core::array::from_fn(|_| values.next().unwrap_or(0.0))
}

/// The ribbons of one map, resident, with their pipeline.
#[derive(Debug)]
pub struct ShorePass {
    device: RenderDevice,
    pipeline: crate::antialias::WorldPipeline,
    layout: Arc<PipelineLayout>,
    sampler: Arc<Sampler>,
    textures: Vec<Arc<ImageView>>,
    shading: Subbuffer<[f32]>,
    sets: Vec<Arc<DescriptorSet>>,
    vertices: Subbuffer<[u8]>,
    indices: Subbuffer<[u16]>,
    draws: Vec<ShoreDraw>,
    /// The foam colour and its ambient share now ([`ShorePass::set_light`]).
    tint: [f32; 3],
    ambient: [f32; 3],
    /// The fog operands and colour now ([`ShorePass::set_fog`]).
    fog: ([f32; 4], [f32; 4]),
    /// The sun shadow; the placeholder (flat tint) until
    /// [`ShorePass::set_shadow`].
    shadow: ShadowReceiver,
    /// The froxel fog ([`ShorePass::set_air_volume`]).
    air_volume: AirVolume,
}

/// The foam's pipeline layout, and what its pipeline for `subpass` is made
/// from.
///
/// # Errors
///
/// [`RenderError::Vulkan`] for a shader or layout failure.
pub(super) fn pipeline_info(
    device: &RenderDevice,
    subpass: &Subpass,
) -> Result<(Arc<PipelineLayout>, GraphicsPipelineCreateInfo), RenderError> {
    let vk = device.device();
    let stages = [
        crate::shaders::stage!(vk, "shore.vert")?,
        crate::shaders::stage!(vk, "shore.frag")?,
    ];
    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        [
            "derive the shore pipeline layout",
            "create the shore pipeline layout",
        ],
    )?;
    let info = GraphicsPipelineCreateInfo {
        rasterization_state: Some(FaceCull::Ccw.rasterization()),
        ..crate::pipeline_util::blended_overlay_info(
            stages,
            vertex_input_state(),
            subpass,
            &layout,
            FOAM_BLEND,
        )
    };
    Ok((layout, info))
}

impl ShorePass {
    /// Builds the pipeline and uploads `upload` for `subpass`, fogged with the
    /// water's operands.
    ///
    /// # Errors
    ///
    /// [`RenderError::EmptyMesh`], [`RenderError::MeshBufferTooSmall`] or
    /// [`RenderError::MeshIndexOutOfRange`] for an upload whose parts
    /// disagree, [`RenderError::TextureSizeMismatch`] for a short texture, and
    /// [`RenderError::Vulkan`] for any device failure.
    pub fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        upload: &ShoreUpload<'_>,
        fog_params: [f32; 4],
        fog_colour: [f32; 4],
    ) -> Result<Self, RenderError> {
        validate(upload)?;
        let (layout, info) = pipeline_info(device, subpass)?;
        let pipeline = crate::antialias::WorldPipeline::new(device.device(), info)
            .map_err(RenderError::vulkan("create the shore pipeline"))?;

        let sampler = foam_sampler(device)?;
        let textures = upload
            .textures
            .iter()
            .map(|t| upload_texture(device, t))
            .collect::<Result<Vec<_>, _>>()?;
        let shading = uniform(
            device,
            shading_block(upload.tint, upload.ambient, fog_params, fog_colour),
        )?;
        let shadow = ShadowReceiver::placeholder(device)?;
        let air_volume = device.no_air_volume()?;
        let read = (&shadow, &air_volume);
        let sets = textures
            .iter()
            .map(|view| descriptor_set(device, &layout, &shading, &sampler, view, read))
            .collect::<Result<Vec<_>, _>>()?;
        let vertices = crate::host_buffer::written(
            device.memory_allocator(),
            BufferUsage::VERTEX_BUFFER,
            upload.vertices.iter().copied(),
            "allocate the shore vertex buffer",
        )?;
        let indices = crate::host_buffer::written(
            device.memory_allocator(),
            BufferUsage::INDEX_BUFFER,
            upload.indices.iter().copied(),
            "allocate the shore index buffer",
        )?;
        Ok(Self {
            device: device.clone(),
            pipeline,
            layout,
            sampler,
            textures,
            shading,
            sets,
            vertices,
            indices,
            draws: upload.draws.to_vec(),
            tint: upload.tint,
            ambient: upload.ambient,
            fog: (fog_params, fog_colour),
            shadow,
            air_volume,
        })
    }

    /// Rewrites the fog operands, keeping the tint.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation or descriptor failure.
    pub fn set_fog(
        &mut self,
        fog_params: [f32; 4],
        fog_colour: [f32; 4],
    ) -> Result<(), RenderError> {
        self.fog = (fog_params, fog_colour);
        self.rewrite_shading()
    }

    /// Rewrites the foam colour and its ambient share ([`ShoreUpload::tint`],
    /// [`ShoreUpload::ambient`]), keeping the fog. Nothing to do when neither
    /// moved.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation or descriptor failure.
    #[allow(clippy::float_cmp, reason = "whether the same values came again")]
    pub fn set_light(&mut self, tint: [f32; 3], ambient: [f32; 3]) -> Result<(), RenderError> {
        if (self.tint, self.ambient) == (tint, ambient) {
            return Ok(());
        }
        (self.tint, self.ambient) = (tint, ambient);
        self.rewrite_shading()
    }

    fn rewrite_shading(&mut self) -> Result<(), RenderError> {
        self.shading = uniform(&self.device, self.shading_values())?;
        self.rebuild_sets()
    }

    /// The uniform block as the tint and the fog stand now.
    fn shading_values(&self) -> [f32; SHADING_FLOATS] {
        shading_block(self.tint, self.ambient, self.fog.0, self.fog.1)
    }

    /// Binds a sun shadow map, replacing the placeholder: in DYNAMIC the foam's
    /// sun share then darkens in shadow (module docs); in BAKED and OFF the
    /// map is inactive and the tint stays flat.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a descriptor failure.
    pub fn set_shadow(&mut self, shadow: ShadowReceiver) -> Result<(), RenderError> {
        self.shadow = shadow;
        self.rebuild_sets()
    }

    /// The froxel fog the foam stands in ([`super::WaterPass::set_air_fog`]).
    pub(crate) fn set_air_volume(&mut self, volume: &AirVolume) -> Result<(), RenderError> {
        if Arc::ptr_eq(&volume.view, &self.air_volume.view) {
            return Ok(());
        }
        self.air_volume = volume.clone();
        self.rebuild_sets()
    }

    fn rebuild_sets(&mut self) -> Result<(), RenderError> {
        self.sets = self
            .textures
            .iter()
            .map(|view| {
                descriptor_set(
                    &self.device,
                    &self.layout,
                    &self.shading,
                    &self.sampler,
                    view,
                    (&self.shadow, &self.air_volume),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(())
    }

    /// How many geosets are resident.
    #[must_use]
    pub fn draw_count(&self) -> usize {
        self.draws.len()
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
            .map_err(RenderError::vulkan("rebuild the shore pipeline"))?;
        Ok(())
    }

    /// The air fog into the block's tail (`shore.frag`
    /// `air_*`; `super::with_air`).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the block cannot be written.
    pub(crate) fn write_air(&self, air: &[[f32; 4]; 7]) -> Result<(), RenderError> {
        super::write_air(&self.device, &self.shading, SHADING_FLOATS, air)
    }

    /// Records every ribbon. The caller has set the viewport.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any recording failure.
    pub fn draw(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        frame: &ShoreFrame,
    ) -> Result<(), RenderError> {
        builder
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the shore pipeline"))?
            .bind_vertex_buffers(0, self.vertices.clone())
            .map_err(RenderError::vulkan("bind the shore vertices"))?
            .bind_index_buffer(self.indices.clone())
            .map_err(RenderError::vulkan("bind the shore indices"))?;
        for draw in &self.draws {
            let Some(set) = usize::try_from(draw.texture)
                .ok()
                .and_then(|i| self.sets.get(i))
            else {
                continue;
            };
            let vertex_offset = i32::try_from(draw.vertex_offset).unwrap_or(i32::MAX);
            builder
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    Arc::clone(&self.layout),
                    0,
                    Arc::clone(set),
                )
                .map_err(RenderError::vulkan("bind the shore descriptor set"))?
                .push_constants(Arc::clone(&self.layout), 0, frame.push(draw.period))
                .map_err(RenderError::vulkan("push the shore constants"))?;
            // SAFETY: `validate` proved every index of this draw, plus its
            // vertex offset, is inside the vertex buffer uploaded above, and
            // the index range inside the index buffer.
            unsafe {
                builder.draw_indexed(draw.index_count, 1, draw.first_index, vertex_offset, 0)
            }
            .map_err(RenderError::vulkan("record a shore draw"))?;
        }
        Ok(())
    }
}

impl ShorePass {
    /// [`ShorePass::draw`] with every ribbon after the first in one
    /// untracked secondary that `phase` executes (one pass break). The first
    /// stays tracked: the group's head, so vulkano barriers what the frame's
    /// GPU wrote that the shore's sets read (the sun shadow) before the rest
    /// read it untracked (`crate::untracked` I4). Fewer than
    /// [`UNTRACKED_MIN_RIBBONS`] after the head draw tracked. The bound state
    /// is stale afterwards.
    ///
    /// # Errors
    ///
    /// As [`ShorePass::draw`], plus the secondary's recording.
    pub(crate) fn draw_untracked(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        frame: &ShoreFrame,
        (phase, viewport): (
            &mut dyn crate::oit::OitPhase,
            vulkano::pipeline::graphics::viewport::Viewport,
        ),
    ) -> Result<(), RenderError> {
        let drawn: Vec<(&ShoreDraw, &Arc<DescriptorSet>)> = self
            .draws
            .iter()
            .filter_map(|draw| {
                usize::try_from(draw.texture)
                    .ok()
                    .and_then(|i| self.sets.get(i))
                    .map(|set| (draw, set))
            })
            .collect();
        let Some((&(head, head_set), rest)) = drawn.split_first() else {
            return Ok(());
        };
        if rest.len() < UNTRACKED_MIN_RIBBONS {
            return self.draw(builder, frame);
        }
        // No tracked head once the world pass's terrain head
        // read the receiver: the shore's sets name it, its load-time
        // textures and its host-written block, nothing else the GPU wrote.
        if self.device.receiver_read() {
            let mut rec =
                crate::untracked::Recorder::new(&self.device, phase.untracked_subpass(), viewport)?;
            for &(draw, set) in &drawn {
                let vertices = self.vertices.clone().slice(
                    u64::from(draw.vertex_offset).saturating_mul(u64::from(VERTEX_STRIDE))..,
                );
                let indices = self.indices.clone().slice(u64::from(draw.first_index)..);
                rec.draw_sets(&crate::untracked::SetsDraw {
                    pipeline: &self.pipeline,
                    layout: &self.layout,
                    sets: std::slice::from_ref(set),
                    vertices: &vertices,
                    indices: &indices,
                    index_count: draw.index_count,
                    push: &frame.push(draw.period),
                })?;
            }
            return phase.execute_untracked(builder, rec.finish()?);
        }
        builder
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the shore pipeline"))?
            .bind_vertex_buffers(0, self.vertices.clone())
            .map_err(RenderError::vulkan("bind the shore vertices"))?
            .bind_index_buffer(self.indices.clone())
            .map_err(RenderError::vulkan("bind the shore indices"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(&self.layout),
                0,
                Arc::clone(head_set),
            )
            .map_err(RenderError::vulkan("bind the shore descriptor set"))?
            .push_constants(Arc::clone(&self.layout), 0, frame.push(head.period))
            .map_err(RenderError::vulkan("push the shore constants"))?;
        let head_offset = i32::try_from(head.vertex_offset).unwrap_or(i32::MAX);
        // SAFETY: as `ShorePass::draw`'s: `validate` proved the draw's indices
        // and vertex offset are inside the buffers bound above.
        unsafe { builder.draw_indexed(head.index_count, 1, head.first_index, head_offset, 0) }
            .map_err(RenderError::vulkan("record a shore draw"))?;
        let mut rec =
            crate::untracked::Recorder::new(&self.device, phase.untracked_subpass(), viewport)?;
        for &(draw, set) in rest {
            // The draw's vertex offset and first index as the bound slices'
            // starts (the untracked draw binds from 0): `validate` proved both
            // inside their buffers, so the slices are non-empty and in range.
            let vertices = self
                .vertices
                .clone()
                .slice(u64::from(draw.vertex_offset).saturating_mul(u64::from(VERTEX_STRIDE))..);
            let indices = self.indices.clone().slice(u64::from(draw.first_index)..);
            rec.draw_sets(&crate::untracked::SetsDraw {
                pipeline: &self.pipeline,
                layout: &self.layout,
                sets: std::slice::from_ref(set),
                vertices: &vertices,
                indices: &indices,
                index_count: draw.index_count,
                push: &frame.push(draw.period),
            })?;
        }
        phase.execute_untracked(builder, rec.finish()?)
    }
}

/// The fewest ribbons after the tracked head worth an untracked
/// secondary (its pass break), as the terrain's.
const UNTRACKED_MIN_RIBBONS: usize = 4;

/// Every draw's indices land inside the vertices, every texture it names
/// exists, and every texture is the size it claims.
fn validate(upload: &ShoreUpload<'_>) -> Result<(), RenderError> {
    let stride = VERTEX_STRIDE as usize;
    if upload.vertices.is_empty() || upload.indices.is_empty() || upload.draws.is_empty() {
        return Err(RenderError::EmptyMesh { what: "shore" });
    }
    if !upload.vertices.len().is_multiple_of(stride) {
        return Err(RenderError::MeshBufferTooSmall {
            what: "shore vertices",
            expected: upload.vertices.len().next_multiple_of(stride),
            actual: upload.vertices.len(),
        });
    }
    let vertex_count = upload
        .vertices
        .len()
        .checked_div(stride)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(u32::MAX);
    for texture in upload.textures {
        texture::check_rgba8_len(texture.width, texture.height, texture.rgba)?;
    }
    for draw in upload.draws {
        let start = usize::try_from(draw.first_index).unwrap_or(usize::MAX);
        let count = usize::try_from(draw.index_count).unwrap_or(usize::MAX);
        let Some(range) = start
            .checked_add(count)
            .and_then(|end| upload.indices.get(start..end))
        else {
            return Err(RenderError::MeshBufferTooSmall {
                what: "shore indices",
                expected: start.saturating_add(count),
                actual: upload.indices.len(),
            });
        };
        if usize::try_from(draw.texture).map_or(true, |t| t >= upload.textures.len()) {
            return Err(RenderError::EmptyMesh {
                what: "shore texture",
            });
        }
        for &index in range {
            let absolute = u32::from(index).saturating_add(draw.vertex_offset);
            if absolute >= vertex_count {
                return Err(RenderError::MeshIndexOutOfRange {
                    index: absolute,
                    vertex_count,
                });
            }
        }
    }
    Ok(())
}

/// `pos` `R32G32B32_SFLOAT` @0, `D3DCOLOR` as `B8G8R8A8_UNORM` @12, `uv`
/// `R32G32_SFLOAT` @16.
fn vertex_input_state() -> VertexInputState {
    crate::pipeline_util::vertex_input(
        VERTEX_STRIDE,
        &[
            (Format::R32G32B32_SFLOAT, 0),
            (Format::B8G8R8A8_UNORM, 12),
            (Format::R32G32_SFLOAT, 16),
        ],
    )
}

/// The foam material's texFlags: the client's foam material
/// passes `0x2900` or `0x2962`; both carry bit 8 and not bit 7.
const FOAM_TEX_FLAGS: u32 = 0x2900;

/// U and V address modes for a stage's texFlags (`crate::tex_flags`, the
/// one rule): bit 7 / 8 clamps U / V (`D3DTADDRESS_CLAMP`), not MIRROR. The
/// shift `crest * 1.0625 - 1` drives V to -1; the foam's rows 0..=8 and
/// 244..=255 are alpha 0 (texture 35826), so the clamp smears nothing and the
/// band slides in from the water edge.
#[must_use]
fn foam_address(tex_flags: u32) -> [SamplerAddressMode; 2] {
    crate::tex_flags::address(tex_flags)
}

/// [`foam_address`] of [`FOAM_TEX_FLAGS`], linear with mips.
/// Anisotropic at the device's client level, as every world sampler (the
/// `anisotropy` module).
fn foam_sampler(device: &RenderDevice) -> Result<Arc<Sampler>, RenderError> {
    let [address_u, address_v] = foam_address(FOAM_TEX_FLAGS);
    // The one world rule for the foam's texFlags.
    let stage = device.stage_sampling(FOAM_TEX_FLAGS);
    Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            mipmap_mode: stage.mipmap_mode(),
            lod: 0.0..=LOD_CLAMP_NONE,
            anisotropy: stage.anisotropy,
            address_mode: [address_u, address_v, SamplerAddressMode::ClampToEdge],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the foam sampler"))
}

fn uniform(
    device: &RenderDevice,
    block: [f32; SHADING_FLOATS],
) -> Result<Subbuffer<[f32]>, RenderError> {
    crate::host_buffer::written(
        device.memory_allocator(),
        BufferUsage::UNIFORM_BUFFER,
        super::with_air(&block),
        "allocate the shore shading buffer",
    )
}

fn descriptor_set(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    shading: &Subbuffer<[f32]>,
    sampler: &Arc<Sampler>,
    view: &Arc<ImageView>,
    (shadow, air): (&ShadowReceiver, &AirVolume),
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
        context: "find the shore descriptor set layout",
        source: "the shore pipeline declares no set 0".into(),
    })?;
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        [
            WriteDescriptorSet::buffer(0, shading.clone()),
            WriteDescriptorSet::image_view_sampler(1, Arc::clone(view), Arc::clone(sampler)),
            WriteDescriptorSet::image_view_sampler(
                super::AIR_VOLUME_BINDING,
                Arc::clone(&air.view),
                Arc::clone(&air.sampler),
            ),
            WriteDescriptorSet::buffer(SHADOW_PARAMS_BINDING, shadow.uniform.clone()),
            WriteDescriptorSet::image_view_sampler(
                SHADOW_MAP_BINDING,
                Arc::clone(&shadow.view),
                Arc::clone(&shadow.sampler),
            ),
            // The contact mask, the map binding + 1.
            WriteDescriptorSet::image_view_sampler(
                SHADOW_MAP_BINDING + 1,
                Arc::clone(&shadow.contact.0),
                Arc::clone(&shadow.contact.1),
            ),
        ],
        [],
    )
    .map_err(RenderError::vulkan("create the shore descriptor set"))
}

/// Uploads one foam texture with a generated mip chain and waits.
fn upload_texture(
    device: &RenderDevice,
    t: &ShoreTexture<'_>,
) -> Result<Arc<ImageView>, RenderError> {
    crate::submit::run_now(
        device,
        crate::submit::contexts!("the foam upload"),
        |builder| {
            Ok(match t.blocks.as_ref() {
                Some(image) if uploads_blocks(t, device.supports_bc_textures()) => {
                    texture::upload_blocks(device, builder, image)?
                }
                _ => texture::upload_rgba8(
                    device,
                    builder,
                    t.width,
                    t.height,
                    t.rgba,
                    texture::MipChain::Generated,
                )?,
            })
        },
    )
}

#[cfg(test)]
mod tests;
