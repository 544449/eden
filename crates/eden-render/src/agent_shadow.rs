//! The client's character shadows, drawn when Eden's
//! dynamic sun shadow is off: what `eden_client::agent_shadow` decides, put
//! on the ground.
//!
//! # Two draws, one machinery
//!
//! Both kinds are a map overlay, the selection ring's: the ground's own
//! triangles under the shadow (`select_ring::RingGround`), lifted by the
//! client's `−0.5`, drawn with one texture layer of flags `0x0a` — texop
//! `(0x0a & 8) | 7 = 15`, so blend row 15 `ZERO / INVSRCCOLOR` (the ground
//! keeps `1 − texel · colour`), MODULATE stage, sort band 4 — before the
//! rings (Assumed: a ring lies over its own shadow.)
//!
//! - **Blob**: `.dat` 9087 over a
//!   circle (a map overlay of radius `radius` with texture 9087), facing `(0, 1)`.
//! - **Accurate** (the client's accurate shadow render): the agent's posed
//!   models rendered from a sun at
//!   `(−cos e · 12500, 0, −sin e · 12500)` (azimuth fixed, light travelling
//!   `+X`), orthographic over the agent's radius and height, into a 256²
//!   surface with the viewport inset to `0.01..0.99`, cleared black; copied
//!   into the pooled texture and laid over the rectangle `{−R, −R, R + H·cot e,
//!   R}` (the overlay size: `sx = 1/w`, `sy = −1/h`). Eden draws the posed
//!   parts straight into a tile of one atlas with the oblique matrix that is
//!   the same mapping ([`silhouette_matrix`]): coverage `1` where a part lands.
//!
//! **OURS** (differences): the silhouette is written at the pool's size
//! directly (the client renders 256² and copies, so a 128² texture is a
//! filtered downsample there); the parts drawn are the agent's own, blended
//! ones included (`Scene::shadow_casters_of`; the client fogs every pass to
//! white under its own blend), not every linked model (the client adds weapons
//! and auras; assumed: pieces may be missing, none are extra); a part's alpha
//! test is not applied.

use std::{collections::HashMap, sync::Arc};

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    command_buffer::{
        AutoCommandBufferBuilder, RenderPassBeginInfo, SubpassBeginInfo, SubpassContents,
        SubpassEndInfo,
    },
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::{ClearValue, Format},
    image::{
        Image, ImageCreateInfo, ImageType, ImageUsage,
        sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo, SamplerMipmapMode},
        view::ImageView,
    },
    memory::allocator::AllocationCreateInfo,
    pipeline::{
        DynamicState, GraphicsPipeline, Pipeline, PipelineBindPoint, PipelineLayout,
        PipelineShaderStageCreateInfo,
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
            viewport::{Viewport, ViewportState},
        },
    },
    render_pass::{Framebuffer, FramebufferCreateInfo, Subpass},
};

use crate::{
    PartId, Scene,
    device::RenderDevice,
    error::RenderError,
    mesh::palette,
    select_ring::{CLIENT_Z_TRANSLATE, PUSH_FLOATS, RingFrame, RingGround, SHADING_FLOATS},
    shadow::caster::ShadowCaster,
};

/// Blend row 15: `ZERO / INVSRCCOLOR`.
pub const DARKEN_BLEND: AttachmentBlend = AttachmentBlend {
    src_color_blend_factor: BlendFactor::Zero,
    dst_color_blend_factor: BlendFactor::OneMinusSrcColor,
    color_blend_op: BlendOp::Add,
    src_alpha_blend_factor: BlendFactor::Zero,
    dst_alpha_blend_factor: BlendFactor::One,
    alpha_blend_op: BlendOp::Add,
};

/// The silhouette atlas: wide enough for Ultra's 32 tiles of 256².
pub const ATLAS_SIZE: [u32; 2] = [2048, 1024];
/// The atlas's format: one coverage channel.
const ATLAS_FORMAT: Format = Format::R8_UNORM;
/// The accurate shadow's viewport inset (0.01 to 0.99 of the surface).
const SURFACE_INSET: f32 = 0.01;
/// The inset viewport's span, `0.99 − 0.01`.
const SURFACE_SPAN: f32 = 0.98;
/// The image centre in uv.
const UV_CENTRE: f32 = 0.5;
/// The silhouette's clip depth: no depth test, inside the volume.
const SILHOUETTE_DEPTH: f32 = 0.5;
/// `extent.z` of a rectangle in the push block.
const RECT_MODE: f32 = 1.0;

/// What one shadow draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AgentShadowShape {
    /// `.dat` 9087 over a circle of this radius about the feet.
    Blob {
        /// World units.
        radius: f32,
    },
    /// The silhouette of atlas tile `tile` over `rect` (`[x0, y0, x1, y1]`
    /// about the feet).
    Accurate {
        /// `eden_client`'s `accurate_rect`.
        rect: [f32; 4],
        /// The atlas tile ([`tile_origin`]).
        tile: u32,
    },
}

/// One shadow for the next frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AgentShadow {
    /// The agent's feet, world xy.
    pub centre: [f32; 2],
    /// Its path plane: `0` the terrain, else that prop plane alone.
    pub plane: u32,
    /// The opacity update's colour, R, G, B.
    pub colour: [u8; 3],
    /// Blob or accurate.
    pub shape: AgentShadowShape,
}

/// One accurate shadow's silhouette for the next frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Silhouette {
    /// The atlas tile it fills.
    pub tile: u32,
    /// The agent's parts (`AgentLayer::parts_of`).
    pub parts: Vec<PartId>,
    /// The feet, world.
    pub feet: [f32; 3],
    /// The overlay's rectangle about the feet, as the shadow's.
    pub rect: [f32; 4],
    /// The sun's `cot e` (`eden_client`'s `SunSlant`).
    pub cot: f32,
}

/// The atlas tile `tile` of side `side`: its texel origin, `None` past the
/// atlas.
#[must_use]
pub fn tile_origin(tile: u32, side: u32) -> Option<[u32; 2]> {
    let [width, height] = ATLAS_SIZE;
    let columns = width.checked_div(side)?;
    let x = tile.checked_rem(columns)?.checked_mul(side)?;
    let y = tile.checked_div(columns)?.checked_mul(side)?;
    (x.checked_add(side)? <= width && y.checked_add(side)? <= height).then_some([x, y])
}

/// The silhouette's matrix on `world − feet`: the oblique projection along
/// the accurate shadow's sun (a point `dz` below the feet — up is `−Z` — lands
/// `−dz · cot` further along `+X`), mapped so the rectangle fills the inset
/// viewport `0.01..0.99`, `v` running toward `−Y` as the overlay's `sy`.
/// Column-major.
#[must_use]
pub fn silhouette_matrix(rect: [f32; 4], cot: f32) -> [[f32; 4]; 4] {
    let [x0, y0, x1, y1] = rect;
    let width = (x1 - x0).max(f32::MIN_POSITIVE);
    let height = (y1 - y0).max(f32::MIN_POSITIVE);
    let yc = f32::midpoint(y0, y1);
    // ndc = 2 · (inset + span · box) − 1.
    let ax = 2.0 * SURFACE_SPAN / width;
    let ay = -2.0 * SURFACE_SPAN / height;
    let cx = 2.0 * SURFACE_INSET - ax * x0 - 1.0;
    let cy = 2.0 * (SURFACE_INSET + SURFACE_SPAN * UV_CENTRE) - ay * yc - 1.0;
    [
        [ax, 0.0, 0.0, 0.0],
        [0.0, ay, 0.0, 0.0],
        [-ax * cot, 0.0, 0.0, 0.0],
        [cx, cy, SILHOUETTE_DEPTH, 1.0],
    ]
}

/// What the last frame did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgentShadowStats {
    /// Blobs drawn.
    pub blobs: usize,
    /// Accurate shadows drawn.
    pub accurate: usize,
    /// Accurate shadows without a silhouette this frame (none recorded, or
    /// no part cast).
    pub no_silhouette: usize,
    /// No ground triangle under the shadow.
    pub no_ground: usize,
    /// Silhouette parts drawn.
    pub parts: usize,
}

/// `PosedPush` in `shadow_posed.vert`, 112 bytes.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct PosedPush {
    mvp: [[f32; 4]; 4],
    offset: [f32; 4],
    cutout: [f32; 4],
    pal: [u32; 4],
}

/// A silhouette pipeline's vertex layout: stride, position, group offsets.
type PartKey = (u32, u32, u32);

/// The silhouette atlas and its pass.
#[derive(Debug)]
struct Atlas {
    view: Arc<ImageView>,
    framebuffer: Arc<Framebuffer>,
    subpass: Subpass,
    pipelines: HashMap<PartKey, Arc<GraphicsPipeline>>,
    /// The overlay's set over this atlas, with the shading it was made with.
    set: Option<Arc<DescriptorSet>>,
}

/// The shadows' pipeline, images and this frame's list.
#[derive(Debug)]
pub struct AgentShadowPass {
    device: RenderDevice,
    pipeline: crate::antialias::WorldPipeline,
    layout: Arc<PipelineLayout>,
    sampler: Arc<Sampler>,
    atlas_sampler: Arc<Sampler>,
    shading: Subbuffer<[f32]>,
    fog: [f32; SHADING_FLOATS],
    blob: Option<(Arc<ImageView>, Arc<DescriptorSet>)>,
    atlas: Option<Atlas>,
    shadows: Vec<AgentShadow>,
    silhouettes: Vec<Silhouette>,
    tile_side: u32,
    /// Tiles the last record filled.
    filled: Vec<u32>,
    stats: AgentShadowStats,
}

impl AgentShadowPass {
    /// Builds the overlay pipeline for `subpass`; no image, no atlas.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any device failure.
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        let vk = device.device();
        let stages = [
            PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "select_ring.vert")?),
            PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "agent_shadow.frag")?),
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the agent shadow layout",
                "create the agent shadow layout",
            ],
        )?;
        let pipeline = crate::antialias::WorldPipeline::new(
            vk,
            GraphicsPipelineCreateInfo {
                stages: stages.into_iter().collect(),
                vertex_input_state: Some(crate::select_ring::vertex_input_state()),
                input_assembly_state: Some(InputAssemblyState::default()),
                viewport_state: Some(ViewportState::default()),
                // Every overlay's material flags `0x40`: cull CCW, as the ring.
                rasterization_state: Some(crate::select_ring::RING_CULL.rasterization()),
                multisample_state: Some(MultisampleState::default()),
                // Band 4: tested against the ground, never written.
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
                        blend: Some(DARKEN_BLEND),
                        ..Default::default()
                    },
                )),
                dynamic_state: [DynamicState::Viewport].into_iter().collect(),
                subpass: Some(subpass.clone().into()),
                ..GraphicsPipelineCreateInfo::layout(Arc::clone(&layout))
            },
        )
        .map_err(RenderError::vulkan("create the agent shadow pipeline"))?;
        let fog = crate::select_ring::shading_block([0.0, 1.0, 0.0, 0.0], [0.0; 4]);
        Ok(Self {
            device: device.clone(),
            pipeline,
            layout,
            sampler: crate::select_ring::ring_sampler(device)?,
            atlas_sampler: atlas_sampler(device)?,
            shading: crate::select_ring::uniform(device, fog)?,
            fog,
            blob: None,
            atlas: None,
            shadows: Vec::new(),
            silhouettes: Vec::new(),
            tile_side: 0,
            filled: Vec::new(),
            stats: AgentShadowStats::default(),
        })
    }

    /// The pipeline for `subpass`'s sample count.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if it will not build.
    pub(crate) fn set_subpass(&mut self, subpass: &Subpass) -> Result<(), RenderError> {
        self.pipeline = self
            .pipeline
            .rebuilt(subpass)
            .map_err(RenderError::vulkan("rebuild the agent shadow pipeline"))?;
        Ok(())
    }

    /// Uploads the blob image (`.dat` 9087), RGBA8; mips are generated.
    ///
    /// # Errors
    ///
    /// As [`crate::select_ring::SelectRingPass::set_image`].
    pub fn set_blob_image(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        crate::texture::check_rgba8_len(width, height, rgba)?;
        let view = crate::select_ring::upload_texture(&self.device, width, height, rgba)?;
        let set = self.set_over(&view, &self.sampler)?;
        self.blob = Some((view, set));
        Ok(())
    }

    /// The shadows and silhouettes the next frame draws; `tile_side` is the
    /// pool's texture side (128 or 256).
    pub fn set_shadows(
        &mut self,
        shadows: &[AgentShadow],
        silhouettes: &[Silhouette],
        tile_side: u32,
    ) {
        self.shadows.clear();
        self.shadows.extend_from_slice(shadows);
        self.silhouettes.clear();
        self.silhouettes.extend_from_slice(silhouettes);
        self.tile_side = tile_side;
    }

    /// What the last frame did.
    #[must_use]
    pub const fn last_stats(&self) -> AgentShadowStats {
        self.stats
    }

    fn set_over(
        &self,
        view: &Arc<ImageView>,
        sampler: &Arc<Sampler>,
    ) -> Result<Arc<DescriptorSet>, RenderError> {
        let set_layout = self
            .layout
            .set_layouts()
            .first()
            .ok_or(RenderError::Vulkan {
                context: "find the agent shadow set layout",
                source: "the agent shadow pipeline declares no set 0".into(),
            })?;
        DescriptorSet::new(
            self.device.descriptor_set_allocator(),
            Arc::clone(set_layout),
            [
                WriteDescriptorSet::buffer(0, self.shading.clone()),
                WriteDescriptorSet::image_view_sampler(1, Arc::clone(view), Arc::clone(sampler)),
            ],
            [],
        )
        .map_err(RenderError::vulkan("create the agent shadow set"))
    }

    /// Rewrites the fog block when `frame`'s differs (a map change, or each
    /// frame while the zone's haze blends).
    fn sync_fog(&mut self, frame: &RingFrame) -> Result<(), RenderError> {
        let block = crate::select_ring::shading_block(frame.fog_params, frame.fog_colour);
        if block.map(f32::to_bits) == self.fog.map(f32::to_bits) {
            return Ok(());
        }
        self.shading = crate::select_ring::uniform(&self.device, block)?;
        self.fog = block;
        if let Some((view, _)) = self.blob.take() {
            let set = self.set_over(&view, &self.sampler)?;
            self.blob = Some((view, set));
        }
        if let Some(atlas) = self.atlas.as_mut() {
            atlas.set = None;
        }
        Ok(())
    }

    /// Records this frame's silhouettes into the atlas, **outside** any
    /// render pass and before the main one. Nothing without an accurate
    /// shadow.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any allocation, pipeline or recording
    /// failure.
    pub fn record_silhouettes<L>(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<L>,
        scene: Option<&Scene>,
    ) -> Result<(), RenderError> {
        let Some(scene) = scene.filter(|_| !self.silhouettes.is_empty()) else {
            self.filled.clear();
            self.stats.parts = 0;
            return Ok(());
        };
        let silhouettes = std::mem::take(&mut self.silhouettes);
        let tiles: Vec<(&Silhouette, Vec<ShadowCaster<'_>>)> = silhouettes
            .iter()
            .map(|silhouette| (silhouette, scene.shadow_casters_of(&silhouette.parts)))
            .collect();
        let recorded = self.record_casters(builder, &tiles);
        drop(tiles);
        self.silhouettes = silhouettes;
        recorded
    }

    /// [`AgentShadowPass::record_silhouettes`] with each silhouette's casters
    /// in hand: the posed ones (a palette) draw into its tile.
    ///
    /// # Errors
    ///
    /// As [`AgentShadowPass::record_silhouettes`].
    #[allow(
        clippy::too_many_lines,
        reason = "`record_casters`'s steps in order, each named"
    )]
    pub fn record_casters<L>(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<L>,
        tiles: &[(&Silhouette, Vec<ShadowCaster<'_>>)],
    ) -> Result<(), RenderError> {
        self.filled.clear();
        self.stats.parts = 0;
        if tiles.is_empty() {
            return Ok(());
        }
        if self.atlas.is_none() {
            self.atlas = Some(new_atlas(&self.device)?);
        }
        // Every tile's posed casters, and the buffer their palettes are in.
        let casters = tiles.iter().flat_map(|(_, casters)| casters);
        let rows =
            palette::shared_rows(casters.map(|caster| caster.posed.map(|posed| posed.window)))?;
        let mut draws = Vec::new();
        for (silhouette, casters) in tiles {
            let Some(origin) = tile_origin(silhouette.tile, self.tile_side) else {
                continue;
            };
            let mut any = false;
            for caster in casters {
                let Some(palette) = caster.posed else {
                    continue;
                };
                let key = (
                    caster.stride,
                    caster.position_offset,
                    palette.group_offset.unwrap_or(caster.position_offset),
                );
                draws.push((
                    origin,
                    silhouette_matrix(silhouette.rect, silhouette.cot),
                    silhouette.feet,
                    key,
                    palette.window.unbiased(),
                    (
                        caster.vertices.clone(),
                        caster.indices.clone(),
                        caster.index_count,
                    ),
                ));
                any = true;
            }
            if any {
                self.filled.push(silhouette.tile);
            }
        }
        let Some(atlas) = self.atlas.as_mut() else {
            return Ok(());
        };
        for draw in &draws {
            if !atlas.pipelines.contains_key(&draw.3) {
                let pipeline = silhouette_pipeline(&self.device, &atlas.subpass, draw.3)?;
                atlas.pipelines.insert(draw.3, pipeline);
            }
        }
        // One secondary for the pass. The draws read their
        // meshes and this frame's palette buffer only; the tile attachment
        // is the pass's (`crate::untracked` I4).
        let untracked = !draws.is_empty();
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![Some(ClearValue::Float([0.0; 4]))],
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(&atlas.framebuffer))
                },
                SubpassBeginInfo {
                    contents: if untracked {
                        SubpassContents::SecondaryCommandBuffers
                    } else {
                        SubpassContents::Inline
                    },
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the silhouette pass"))?;
        if let Some(rows) = rows.filter(|_| !draws.is_empty()) {
            let mut palette_set: Option<Arc<DescriptorSet>> = None;
            let first = Viewport {
                offset: [0.0, 0.0],
                extent: [tile_coordinate(self.tile_side); 2],
                depth_range: 0.0..=1.0,
            };
            let mut out = crate::untracked::Recorder::new(&self.device, &atlas.subpass, first)?;
            for (origin, mvp, feet, key, [base, count], (vertices, indices, index_count)) in draws {
                let Some(pipeline) = atlas.pipelines.get(&key) else {
                    continue;
                };
                let set = if let Some(set) = palette_set.as_ref() {
                    Arc::clone(set)
                } else {
                    let layout =
                        pipeline
                            .layout()
                            .set_layouts()
                            .get(1)
                            .ok_or(RenderError::Vulkan {
                                context: "find the silhouette palette layout",
                                source: "shadow_posed.vert declares no set 1".into(),
                            })?;
                    let set = DescriptorSet::new(
                        self.device.descriptor_set_allocator(),
                        Arc::clone(layout),
                        [WriteDescriptorSet::buffer(0, rows.clone())],
                        [],
                    )
                    .map_err(RenderError::vulkan("create the silhouette palette set"))?;
                    palette_set = Some(Arc::clone(&set));
                    set
                };
                let [x, y] = origin.map(tile_coordinate);
                let side = tile_coordinate(self.tile_side);
                out.draw_tile(&crate::untracked::TileDraw {
                    sets: crate::untracked::SetsDraw {
                        pipeline,
                        layout: pipeline.layout(),
                        sets: std::slice::from_ref(&set),
                        vertices: &vertices,
                        indices: &indices,
                        index_count,
                        push: &PosedPush {
                            mvp,
                            offset: [feet[0], feet[1], feet[2], 0.0],
                            cutout: [0.0; 4],
                            pal: [base, count, 0, 0],
                        },
                    },
                    first_set: 1,
                    viewport: Viewport {
                        offset: [x, y],
                        extent: [side, side],
                        depth_range: 0.0..=1.0,
                    },
                })?;
                self.stats.parts = self.stats.parts.saturating_add(1);
            }
            builder
                .execute_commands(out.finish()?)
                .map_err(RenderError::vulkan("execute the silhouette parts"))?;
        }
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the silhouette pass"))?;
        Ok(())
    }

    /// Records every shadow into the render pass the caller has begun, on
    /// `ground`'s triangles, over a full `extent` viewport.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any allocation or recording failure.
    #[allow(clippy::too_many_lines, reason = "`draw`'s steps in order, each named")]
    pub(crate) fn draw<L>(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        ground: &RingGround,
        frame: &RingFrame,
    ) -> Result<(), RenderError> {
        let parts = self.stats.parts;
        self.stats = AgentShadowStats {
            parts,
            ..AgentShadowStats::default()
        };
        if self.shadows.is_empty() {
            return Ok(());
        }
        self.sync_fog(frame)?;
        let atlas_set = self.atlas_set()?;
        let mut corners: Vec<[f32; 3]> = Vec::new();
        let mut vertices: Vec<u8> = Vec::new();
        let mut draws: Vec<([f32; PUSH_FLOATS], Arc<DescriptorSet>, u32, u32)> = Vec::new();
        for shadow in &self.shadows {
            let (set, centre, radius, push) = match shadow.shape {
                AgentShadowShape::Blob { radius } => {
                    let Some((_, set)) = self.blob.as_ref() else {
                        continue;
                    };
                    (
                        Arc::clone(set),
                        shadow.centre,
                        radius,
                        blob_push(shadow.centre, radius),
                    )
                }
                AgentShadowShape::Accurate { rect, tile } => {
                    let set = atlas_set.as_ref().filter(|_| self.filled.contains(&tile));
                    let (Some(set), Some(push)) = (
                        set,
                        accurate_push(shadow.centre, rect, tile, self.tile_side),
                    ) else {
                        self.stats.no_silhouette = self.stats.no_silhouette.saturating_add(1);
                        continue;
                    };
                    let [x0, y0, x1, y1] = rect;
                    let [fx, fy] = shadow.centre;
                    let centre = [fx + f32::midpoint(x0, x1), fy + f32::midpoint(y0, y1)];
                    let radius = ((x1 - x0) * 0.5).max((y1 - y0) * 0.5);
                    (Arc::clone(set), centre, radius, push)
                }
            };
            corners.clear();
            let triangles = if shadow.plane == 0 {
                ground.query(centre, radius, &mut corners)
            } else {
                ground.query_plane(shadow.plane, centre, radius, &mut corners)
            };
            if triangles == 0 {
                self.stats.no_ground = self.stats.no_ground.saturating_add(1);
                continue;
            }
            let first = crate::select_ring::vertex_count(&vertices);
            let [r, g, b] = shadow.colour;
            for [x, y, z] in &corners {
                for value in [*x, *y, z + CLIENT_Z_TRANSLATE] {
                    vertices.extend_from_slice(&value.to_le_bytes());
                }
                // `B8G8R8A8_UNORM`: B, G, R, A.
                vertices.extend_from_slice(&[b, g, r, u8::MAX]);
            }
            let count = crate::select_ring::vertex_count(&vertices).saturating_sub(first);
            draws.push((push, set, first, count));
            match shadow.shape {
                AgentShadowShape::Blob { .. } => {
                    self.stats.blobs = self.stats.blobs.saturating_add(1);
                }
                AgentShadowShape::Accurate { .. } => {
                    self.stats.accurate = self.stats.accurate.saturating_add(1);
                }
            }
        }
        if draws.is_empty() {
            return Ok(());
        }
        let buffer = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::VERTEX_BUFFER,
            vertices,
            "allocate the agent shadow vertices",
        )?;
        builder
            .set_viewport(
                0,
                [crate::select_ring::viewport(extent)?]
                    .into_iter()
                    .collect(),
            )
            .map_err(RenderError::vulkan("set the agent shadow viewport"))?
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the agent shadow pipeline"))?
            .bind_vertex_buffers(0, buffer)
            .map_err(RenderError::vulkan("bind the agent shadow vertices"))?;
        let [ex, ey, ez] = frame.camera.camera_pos;
        for (mut push, set, first, count) in draws {
            // The camera block both stages read.
            for (slot, value) in push.iter_mut().zip(
                frame
                    .camera
                    .view_proj
                    .into_iter()
                    .flatten()
                    .chain([ex, ey, ez, 1.0]),
            ) {
                *slot = value;
            }
            builder
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    Arc::clone(&self.layout),
                    0,
                    set,
                )
                .map_err(RenderError::vulkan("bind an agent shadow image"))?
                .push_constants(Arc::clone(&self.layout), 0, push)
                .map_err(RenderError::vulkan("push an agent shadow"))?;
            // SAFETY: `first + count` vertices were written for this shadow
            // to the buffer bound above, whole triangles each; the pipeline
            // reads binding 0 at the ring's stride.
            unsafe { builder.draw(count, 1, first, 0) }
                .map_err(RenderError::vulkan("record an agent shadow"))?;
        }
        Ok(())
    }

    /// The overlay's set over the atlas, made once per shading block.
    fn atlas_set(&mut self) -> Result<Option<Arc<DescriptorSet>>, RenderError> {
        let Some(view) = self.atlas.as_ref().map(|a| Arc::clone(&a.view)) else {
            return Ok(None);
        };
        if let Some(set) = self.atlas.as_ref().and_then(|a| a.set.clone()) {
            return Ok(Some(set));
        }
        let set = self.set_over(&view, &self.atlas_sampler)?;
        if let Some(atlas) = self.atlas.as_mut() {
            atlas.set = Some(Arc::clone(&set));
        }
        Ok(Some(set))
    }
}

/// A texel coordinate as a viewport float (the atlas is at most 2048 wide).
fn tile_coordinate(value: u32) -> f32 {
    u16::try_from(value).map_or(f32::MAX, f32::from)
}

/// A blob's push block (the camera rows are filled at the draw): centre,
/// `sx = sy = 0.5 / r`, the whole image.
fn blob_push(centre: [f32; 2], radius: f32) -> [f32; PUSH_FLOATS] {
    let s = UV_CENTRE / radius.max(crate::select_ring::MIN_RADIUS);
    let [cx, cy] = centre;
    let mut push = [0.0; PUSH_FLOATS];
    for (slot, value) in push.iter_mut().skip(20).zip([
        cx, cy, s, s, //
        radius, radius, 0.0, 0.0, //
        0.0, 0.0, 1.0, 1.0,
    ]) {
        *slot = value;
    }
    push
}

/// An accurate shadow's push block: the rectangle's centre, `sx = 1/w`,
/// `sy = −1/h`, its half extents, and the tile in the atlas's uv; `None`
/// for a tile past the atlas.
fn accurate_push(
    feet: [f32; 2],
    rect: [f32; 4],
    tile: u32,
    side: u32,
) -> Option<[f32; PUSH_FLOATS]> {
    let [x0, y0, x1, y1] = rect;
    let [fx, fy] = feet;
    let width = (x1 - x0).max(f32::MIN_POSITIVE);
    let height = (y1 - y0).max(f32::MIN_POSITIVE);
    let [tx, ty] = tile_origin(tile, side)?;
    let [aw, ah] = ATLAS_SIZE.map(tile_coordinate);
    let side_f = tile_coordinate(side);
    let half_texel = UV_CENTRE / side_f;
    let mut push = [0.0; PUSH_FLOATS];
    for (slot, value) in push.iter_mut().skip(20).zip([
        fx + f32::midpoint(x0, x1),
        fy + f32::midpoint(y0, y1),
        1.0 / width,
        -1.0 / height,
        width * 0.5,
        height * 0.5,
        RECT_MODE,
        half_texel,
        tile_coordinate(tx) / aw,
        tile_coordinate(ty) / ah,
        side_f / aw,
        side_f / ah,
    ]) {
        *slot = value;
    }
    Some(push)
}

/// Linear, clamped, no mips: the atlas is rewritten every frame.
fn atlas_sampler(device: &RenderDevice) -> Result<Arc<Sampler>, RenderError> {
    Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            mipmap_mode: SamplerMipmapMode::Nearest,
            address_mode: [SamplerAddressMode::ClampToEdge; 3],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the silhouette sampler"))
}

/// The atlas image, its one-attachment pass and framebuffer.
fn new_atlas(device: &RenderDevice) -> Result<Atlas, RenderError> {
    let [width, height] = ATLAS_SIZE;
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: ATLAS_FORMAT,
            extent: [width, height, 1],
            usage: ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate the silhouette atlas"))?;
    let view = ImageView::new_default(image)
        .map_err(RenderError::vulkan("create the silhouette atlas view"))?;
    let render_pass = vulkano::single_pass_renderpass!(
        Arc::clone(device.device()),
        attachments: {
            coverage: {
                format: ATLAS_FORMAT,
                samples: 1,
                load_op: Clear,
                store_op: Store,
            },
        },
        pass: { color: [coverage], depth_stencil: {} },
    )
    .map_err(RenderError::vulkan("create the silhouette pass"))?;
    let framebuffer = Framebuffer::new(
        Arc::clone(&render_pass),
        FramebufferCreateInfo {
            attachments: vec![Arc::clone(&view)],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the silhouette framebuffer"))?;
    let subpass = Subpass::from(render_pass, 0).ok_or(RenderError::Vulkan {
        context: "find the silhouette subpass",
        source: "the silhouette pass has no subpass 0".into(),
    })?;
    Ok(Atlas {
        view,
        framebuffer,
        subpass,
        pipelines: HashMap::new(),
        set: None,
    })
}

/// A posed part's silhouette pipeline: `shadow_posed.vert` (position at 0,
/// the UV aliasing it at 1, the group at 2) and `agent_silhouette.frag`,
/// cull none, no depth, a dynamic viewport (the tile).
fn silhouette_pipeline(
    device: &RenderDevice,
    subpass: &Subpass,
    (stride, position, group): PartKey,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let vk = device.device();
    let stages = [
        PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "shadow_posed.vert")?),
        PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "agent_silhouette.frag")?),
    ];
    let attribute = |format: Format, offset: u32| VertexInputAttributeDescription {
        binding: 0,
        format,
        offset,
        ..Default::default()
    };
    let input = VertexInputState::new()
        .binding(
            0,
            VertexInputBindingDescription {
                stride,
                input_rate: VertexInputRate::Vertex,
                ..Default::default()
            },
        )
        .attribute(0, attribute(Format::R32G32B32_SFLOAT, position))
        .attribute(1, attribute(Format::R32G32_SFLOAT, position))
        .attribute(2, attribute(Format::R32_UINT, group));
    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        [
            "derive the silhouette layout",
            "create the silhouette layout",
        ],
    )?;
    GraphicsPipeline::new(
        Arc::clone(vk),
        crate::pipeline_cache::of(vk),
        GraphicsPipelineCreateInfo {
            stages: stages.into_iter().collect(),
            vertex_input_state: Some(input),
            input_assembly_state: Some(InputAssemblyState::default()),
            viewport_state: Some(ViewportState::default()),
            rasterization_state: Some(RasterizationState {
                cull_mode: CullMode::None,
                ..Default::default()
            }),
            multisample_state: Some(MultisampleState::default()),
            color_blend_state: Some(ColorBlendState::with_attachment_states(
                subpass.num_color_attachments(),
                ColorBlendAttachmentState::default(),
            )),
            dynamic_state: [DynamicState::Viewport].into_iter().collect(),
            subpass: Some(subpass.clone().into()),
            ..GraphicsPipelineCreateInfo::layout(layout)
        },
    )
    .map_err(RenderError::vulkan("create a silhouette pipeline"))
}

#[cfg(test)]
mod tests;
