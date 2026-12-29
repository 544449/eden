//! Drawing textured terrain: the tile array, the pipeline, and the draw.
//!
//! [`crate::terrain::texture`] decides *which* texture each cell wants and bakes
//! that into three per-vertex UV layers; [`crate::terrain`] builds the mesh
//! that carries them. This module is the GPU end: it uploads the tile palette
//! as a `Texture2DArray`, builds the pipeline whose vertex input matches
//! [`crate::terrain::TEXTURED_VERTEX_STRIDE`], and records the draw.
//!
//! # Why this is not the mesh pass
//!
//! [`crate::mesh::MeshPass`] binds **one** atlas per draw and samples it
//! through **one** texcoord. The game's terrain composites up to **three** layers
//! from an array, so the two disagree on both counts. Teaching the mesh pass
//! three-layer blending would put terrain-shaped branching in the path every
//! prop and character takes; a separate pipeline costs a shader pair and leaves
//! that path alone.
//!
//! # The mip chain comes from the file, not from a blit
//!
//! An ATEX tile texture already carries nine levels, and
//! `eden_assets::texture` decodes every one of them. So the array is created
//! with those levels and each is copied in directly, rather than uploading
//! level 0 and blitting the rest. Two consequences worth stating: nothing here
//! needs the blit capability the `texture` module's `MipChain::Generated` checks
//! for, and the levels a sampler reads are **the publisher's own**, not a
//! resampling of them.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferUsage, Subbuffer},
    command_buffer::{
        AutoCommandBufferBuilder, BufferImageCopy, CommandBufferUsage, CopyBufferToImageInfo,
        PrimaryAutoCommandBuffer,
    },
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    image::{
        Image, ImageCreateInfo, ImageSubresourceLayers, ImageType, ImageUsage,
        sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo, SamplerMipmapMode},
        view::{ImageView, ImageViewCreateInfo, ImageViewType},
    },
    memory::allocator::AllocationCreateInfo,
    pipeline::{
        DynamicState, GraphicsPipeline, PipelineBindPoint, PipelineLayout,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{ColorBlendAttachmentState, ColorBlendState},
            depth_stencil::{DepthState, DepthStencilState},
            input_assembly::InputAssemblyState,
            multisample::MultisampleState,
            vertex_input::{
                VertexInputAttributeDescription, VertexInputBindingDescription, VertexInputRate,
                VertexInputState,
            },
            viewport::{Viewport, ViewportState},
        },
    },
    render_pass::Subpass,
};

use crate::submit::Submit as _;
use crate::{
    device::RenderDevice,
    error::RenderError,
    lazy_pipelines::LazyPipelines,
    light::{OmniLight, TerrainEnv},
    map_light::{DrawLights, MapLightGpu, select_chunk_lights},
    mesh::registry::BuildSite,
    offscreen::OffscreenTarget,
    shadow::{ShadowMap, receiver::ShadowReceiver, surface::Surfaces},
    terrain::lightmap::LightmapArray,
    terrain::pool::{Grid, PoolBindings, PoolMap},
    terrain::shiny::{ShinyBindings, TerrainShinyDesc},
    terrain::{
        LAYER_SLICES_OFFSET, NORMAL_OFFSET, POSITION_OFFSET, TEXCOORD0_OFFSET, TEXCOORD1_OFFSET,
        TEXCOORD2_OFFSET, TEXTURED_VERTEX_STRIDE,
    },
    terrain::{TerrainMesh, TerrainPatch},
};

/// The terrain materials' stage texFlags below "Terrain Quality" High: no
/// sampler bit Eden reads.
const TERRAIN_TEX_FLAGS: u32 = 0;

/// "Terrain Quality" (`crate::switches`; Low 1, Medium 2, High 3). Read when
/// the tile array is built; the map view uploads the shown map again when it
/// changes, as the client rebuilds its terrain at once.
pub const TERRAIN_QUALITY_SWITCH: &str = "EDEN_TERRAIN_QUALITY";

/// The terrain stages' texFlags at "Terrain Quality" `quality`: High
/// (past 2) adds the anisotropic request `0x2000` to every terrain material's
/// stages (normal, shiny, hi-res and lo-res alike), lower levels none; a
/// level the client does not have reads as High, its default.
const fn terrain_tex_flags(quality: u32) -> u32 {
    if quality > 2 {
        TERRAIN_TEX_FLAGS | TERRAIN_ANISOTROPIC
    } else {
        TERRAIN_TEX_FLAGS
    }
}

/// texFlags bit `0x2000`: MINFILTER anisotropic, MAXANISOTROPY 4
/// (`crate::anisotropy::STAGE_ANISOTROPY`).
const TERRAIN_ANISOTROPIC: u32 = 0x2000;

/// [`TERRAIN_QUALITY_SWITCH`]'s level; High (3) when unset or unreadable.
#[must_use]
pub fn terrain_quality() -> u32 {
    crate::switches::var(TERRAIN_QUALITY_SWITCH)
        .and_then(|v| v.trim().parse::<u32>().ok())
        .unwrap_or(3)
}

/// Texels a tile texture is on each side. Every retail tile texture is this,
/// and the array demands one extent for all slices, so a differently sized tile
/// is refused rather than stretched.
pub const TILE_EXTENT: u32 = 256;

/// One decoded tile texture: its full mip chain, level 0 first, RGBA8 or the
/// file's own `DXT3` blocks.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TileLevels {
    levels: Vec<Vec<u8>>,
    /// `levels` are `DXT3` blocks ([`TileLevels::dxt3`]).
    dxt3: bool,
}

impl TileLevels {
    /// Takes a tile's decoded levels, largest first.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if any level is not the RGBA8 size
    /// its index implies, starting from [`TILE_EXTENT`].
    pub fn new(levels: Vec<Vec<u8>>) -> Result<Self, RenderError> {
        for (index, level) in levels.iter().enumerate() {
            let side = level_extent(index);
            crate::texture::check_rgba8_len(side, side, level)?;
        }
        Ok(Self {
            levels,
            dxt3: false,
        })
    }

    /// Takes a `DXT3` tile's block levels, largest first: the array uploads
    /// them as `BC2` when every slice is one and the device samples it
    /// ([`RenderDevice::supports_bc_textures`]), and expands them to RGBA8
    /// otherwise.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if any level is not the block size
    /// its index implies (16 bytes per 4x4 block, at least one block).
    pub fn dxt3(levels: Vec<Vec<u8>>) -> Result<Self, RenderError> {
        for (index, level) in levels.iter().enumerate() {
            let side = level_extent(index);
            let expected = dxt3_len(side);
            if level.len() != expected {
                return Err(RenderError::TextureSizeMismatch {
                    width: side,
                    height: side,
                    expected,
                    actual: level.len(),
                });
            }
        }
        Ok(Self { levels, dxt3: true })
    }

    /// Level `index` as RGBA8: as given, or expanded from its blocks.
    fn rgba<'a>(&self, index: usize, level: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        if !self.dxt3 {
            return std::borrow::Cow::Borrowed(level);
        }
        let side = level_extent(index);
        let mut out = vec![0_u8; eden_assets::texture::rgba8_len(side, side).unwrap_or_default()];
        let _expanded = eden_assets::texture::expand_into(
            eden_assets::texture::TextureFormat::Dxt3,
            side,
            side,
            level,
            &mut out,
        );
        std::borrow::Cow::Owned(out)
    }

    /// How many levels this tile carries.
    #[must_use]
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }
}

/// Side of mip `level` of a tile, floored at 1.
fn level_extent(level: usize) -> u32 {
    let shift = u32::try_from(level).unwrap_or(u32::MAX);
    TILE_EXTENT.checked_shr(shift).unwrap_or(0).max(1)
}

/// Bytes of a `DXT3` level `side` texels square: 16 per 4x4 block.
fn dxt3_len(side: u32) -> usize {
    let blocks = usize::try_from(side.div_ceil(4)).unwrap_or(usize::MAX);
    blocks.saturating_mul(blocks).saturating_mul(16)
}

/// The tile palette on the GPU: one array slice per distinct tile texture.
#[derive(Clone, Debug)]
pub struct TileArray {
    view: Arc<ImageView>,
    sampler: Arc<Sampler>,
    slices: u32,
}

impl TileArray {
    /// Uploads one array slice per entry of `tiles`, with every mip level.
    ///
    /// The copy is *recorded* into `builder`, matching the `texture` module's
    /// convention, so the upload and the draw that consumes it can share one
    /// submission.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if the tiles do not agree on a
    /// level count, and [`RenderError::Vulkan`] for allocation or recording
    /// failures.
    #[allow(clippy::too_many_lines, reason = "one upload sequence")]
    pub fn upload<L>(
        device: &RenderDevice,
        builder: &mut AutoCommandBufferBuilder<L>,
        tiles: &[TileLevels],
    ) -> Result<Self, RenderError> {
        let slices = u32::try_from(tiles.len()).unwrap_or(u32::MAX).max(1);
        // Every slice must carry the same level count: an array image has one
        // `mip_levels` for all of them, so a short tile would leave a level
        // uninitialised and sample as garbage at distance rather than fail.
        let mip_levels = tiles.first().map_or(1, TileLevels::level_count);
        for (index, tile) in tiles.iter().enumerate() {
            if tile.level_count() != mip_levels {
                // Reported as a size mismatch because that is what it is: the
                // array has ONE `mip_levels` for every slice, so a short tile
                // would leave a level uninitialised and sample as garbage at
                // distance rather than fail here.
                return Err(RenderError::TextureSizeMismatch {
                    width: TILE_EXTENT,
                    height: TILE_EXTENT,
                    expected: mip_levels,
                    actual: tile.level_count(),
                });
            }
            let _ = index;
        }
        // Every level, at every "Texture Quality": the ground's tiles are
        // exempt from its level skip, so the tile art never gets blurrier.
        let extent = TILE_EXTENT;
        let mip_levels = u32::try_from(mip_levels).unwrap_or(1).max(1);
        // `BC2` only when EVERY slice is `DXT3`: an array has one format, and
        // a lone RGBA stand-in takes the whole palette back to RGBA8.
        let format = if !tiles.is_empty()
            && tiles.iter().all(|tile| tile.dxt3)
            && device.supports_bc_textures()
        {
            Format::BC2_UNORM_BLOCK
        } else {
            Format::R8G8B8A8_UNORM
        };

        // One staging buffer, slices outermost then levels, tightly packed.
        let mut staged: Vec<u8> = Vec::new();
        let mut regions: Vec<BufferImageCopy> = Vec::new();
        for (slice, tile) in tiles.iter().enumerate() {
            for (level, bytes) in tile.levels.iter().enumerate() {
                let side = level_extent(level);
                regions.push(BufferImageCopy {
                    buffer_offset: u64::try_from(staged.len()).unwrap_or(0),
                    image_subresource: ImageSubresourceLayers {
                        mip_level: u32::try_from(level).unwrap_or(0),
                        array_layers: u32::try_from(slice).unwrap_or(0)
                            ..u32::try_from(slice).unwrap_or(0).saturating_add(1),
                        ..ImageSubresourceLayers::from_parameters(format, 1)
                    },
                    image_extent: [side, side, 1],
                    ..Default::default()
                });
                if format == Format::BC2_UNORM_BLOCK {
                    staged.extend_from_slice(bytes);
                } else {
                    staged.extend_from_slice(&tile.rgba(level, bytes));
                }
            }
        }
        if staged.is_empty() {
            // A map with no tiles still needs a bindable array, or the
            // descriptor set cannot be built and the whole draw is lost.
            staged.extend_from_slice(&[0u8; 4]);
        }

        let staging = crate::host_buffer::staged(
            device.memory_allocator(),
            staged.iter().copied(),
            "allocate the tile staging buffer",
        )?;

        let image = Image::new(
            device.memory_allocator(),
            ImageCreateInfo {
                image_type: ImageType::Dim2d,
                format,
                extent: [extent, extent, 1],
                array_layers: slices,
                mip_levels,
                usage: ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .map_err(RenderError::vulkan("allocate the tile array image"))?;
        crate::texture::count_image(&image, u64::try_from(staged.len()).unwrap_or(u64::MAX));

        if !regions.is_empty() {
            builder
                .copy_buffer_to_image(CopyBufferToImageInfo {
                    regions: regions.into_iter().collect(),
                    ..CopyBufferToImageInfo::buffer_image(staging, Arc::clone(&image))
                })
                .map_err(RenderError::vulkan("record the tile array upload"))?;
        }

        let view = ImageView::new(
            Arc::clone(&image),
            ImageViewCreateInfo {
                view_type: ImageViewType::Dim2dArray,
                ..ImageViewCreateInfo::from_image(&image)
            },
        )
        .map_err(RenderError::vulkan("create the tile array view"))?;

        // REPEAT. A layer's coordinate stays inside its tile (8.5 to 247.5
        // texels), so the mode only decides what a filter footprint past the
        // tile's edge reads: the opposite edge here, the edge itself in the
        // client, which clamps. Visible only at the smallest levels.
        // The world sampler rule for the terrain
        // material's texFlags (`anisotropy` module).
        let stage = device.stage_sampling(terrain_tex_flags(terrain_quality()));
        let sampler = Sampler::new(
            Arc::clone(device.device()),
            SamplerCreateInfo {
                mag_filter: Filter::Linear,
                min_filter: Filter::Linear,
                mipmap_mode: stage.mipmap_mode(),
                anisotropy: stage.anisotropy,
                address_mode: [SamplerAddressMode::Repeat; 3],
                lod: 0.0..=f32::from(u16::try_from(mip_levels).unwrap_or(u16::MAX)),
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the tile sampler"))?;

        Ok(Self {
            view,
            sampler,
            slices,
        })
    }

    /// How many slices the array holds.
    #[must_use]
    pub const fn slice_count(&self) -> u32 {
        self.slices
    }
}

/// A rotation-only `projection * view` and the eye that was removed from it.
///
/// # One type because they are one value, and splitting them is silent
///
/// The shader computes `view_proj * (position - camera_pos)`. That is
/// algebraically the old `view_proj * position` when `view_proj` still carries
/// the translation and `camera_pos` is zero, and it is **wrong by the whole
/// camera offset** for any other mismatched pairing — a map that jumps rather
/// than a map that wobbles. Two loose parameters of plain float arrays make
/// that mismatch a thing a call site can do by accident; one value does not.
///
/// See [`TerrainDraw::camera_pos`] for why the subtraction is worth doing.
///
/// # Why the client's camera never needs this
///
/// **`0.0034 px`.** At a retail-reachable camera distance of 372
/// world units the folded matrix errs by `0.0034 px`, against `0.9760 px` at
/// the explorer's dolly limit — **287x smaller**, because `w` grows with
/// distance and divides the same clip-space error down. The client's camera
/// never leaves that regime; Eden's dollies to
/// `Tuning::min_distance`, which is `1.0`, far past anything retail permits.
///
/// **So this is a defect of Eden's free camera, not of the game's
/// coordinates.**
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraRelative {
    /// `projection * view` with the camera at the origin, column-major.
    pub view_proj: [[f32; 4]; 4],
    /// The eye in game world space, subtracted from every position.
    pub camera_pos: [f32; 3],
}

impl CameraRelative {
    /// The pair: a rotation-only matrix and the eye removed from it.
    #[must_use]
    pub const fn new(view_proj: [[f32; 4]; 4], camera_pos: [f32; 3]) -> Self {
        Self {
            view_proj,
            camera_pos,
        }
    }

    /// A **full world-to-clip matrix with the translation still folded in**,
    /// and therefore no subtraction.
    ///
    /// This is the behaviour from before camera-relative rendering existed,
    /// reproduced exactly, for comparison. It is a named constructor and not a
    /// bare `[0.0; 3]` because at a call site the zero says nothing about which
    /// matrix it belongs with.
    ///
    /// **It costs about a pixel of vertex jitter once the eye is tens of
    /// thousands of units from the world origin** — measured at `0.9760 px`
    /// against `0.0000 px` for [`CameraRelative::new`], with the eye 33,000
    /// units out on a retail map. Near the origin the two are the same to
    /// `0.0001 px`, so a test that frames a map's centre cannot tell them
    /// apart.
    #[must_use]
    pub const fn folded(view_proj: [[f32; 4]; 4]) -> Self {
        Self {
            view_proj,
            camera_pos: [0.0; 3],
        }
    }
}

/// Everything one terrain patch draw needs.
///
/// A struct rather than six arguments: `view_proj` and `options` are both
/// float blocks and the two buffers are both `Subbuffer`s, so a positional
/// call site is a transposition waiting to compile.
///
/// The camera arrives here as two fields rather than a [`CameraRelative`]
/// because this is the sink: the halves go to different offsets in the push
/// block. They travel as one value everywhere upstream of it.
#[derive(Clone, Debug)]
pub struct TerrainDraw<'a> {
    /// The target viewport.
    pub viewport: Viewport,
    /// `projection * view`, column-major, **built with the camera at the
    /// origin** — see [`TerrainDraw::camera_pos`].
    pub view_proj: [[f32; 4]; 4],
    /// The eye in game world space. Subtracted from every position before
    /// projection.
    ///
    /// # This pair is one value, and splitting it wrongly is silent
    ///
    /// `view_proj` must be the projection times a **rotation-only** view — the
    /// camera already at the origin — and this must be the eye that was
    /// removed from it. Together they are algebraically the old
    /// `projection · view · pos`, and numerically far better: a game map reaches
    /// ±36,864 world units, and folding the translation into the matrix
    /// cancels two large nearly-equal numbers *after* multiplying them, so the
    /// low bits of the result move as the camera slides. That is the wobble,
    /// and it is why it moves with the camera rather than sitting still.
    ///
    /// **Subtracting first is exact for the vertices that matter**, by
    /// Sterbenz's lemma: for floats `x`, `y` with `y/2 ≤ x ≤ 2y`, `x − y` has
    /// zero rounding error, which a vertex and a camera near it satisfy
    /// comfortably. It is *not* exact for every vertex, and measuring rather
    /// than assuming was worth it: with the eye 33,000 units out, **a third of
    /// all `position − camera_pos` components round**. Those are the distant
    /// ones, whose `w` grows with them, so the rounding stays far beneath a
    /// pixel — measured worst-case screen error over every on-screen vertex is
    /// `0.0000 px` against `0.9760 px` for the folded matrix.
    ///
    /// **Passing `[0.0; 3]` with a translated `view_proj` is the old
    /// behaviour**, exactly, kept for comparison: one code path, two inputs.
    /// Both spellings must not look alike, or the test is measuring something
    /// else.
    pub camera_pos: [f32; 3],
    /// The shader's control word. `x` selects textured over flat; **`y`
    /// selects the three-layer blend over layer 0 alone**, which tells a
    /// working blend from a plausible base layer.
    pub options: [f32; 4],
    /// The patch's vertex bytes.
    pub vertices: &'a Subbuffer<[u8]>,
    /// The patch's `u16` indices.
    pub indices: &'a Subbuffer<[u16]>,
    /// How many indices to draw.
    pub index_count: u32,
    /// The world `z` past which a fragment is discarded (the
    /// eye's push `w`); `f32::INFINITY` keeps all. The water reflection's
    /// clip plane, at `sea + 1` as the client's.
    pub clip_z: f32,
    /// Drawn into one of the probe's faces (the plain
    /// pipeline and the faces' set, which never binds the probe).
    pub face: bool,
    /// The patch's map lamps, [`DrawLights::pack`] of
    /// [`select_chunk_lights`] over its bound: `terrain.vert` adds their
    /// per-vertex term. Zero is none.
    pub lamps: [u32; 4],
}

/// The sea over a ground, for the light it throws there
/// (`water_caustics.glsl`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sea {
    /// Its surface's world z.
    pub(crate) plane_z: f32,
    /// The water's clock, seconds.
    pub(crate) time: f32,
}

/// The terrain pipeline and its descriptor set.
#[derive(Debug)]
pub struct TerrainPass {
    pipeline: crate::antialias::WorldPipeline,
    /// `pipeline` with its clip plane on ([`TerrainDraw::clip_z`]).
    clip_pipeline: crate::antialias::WorldPipeline,
    /// `pipeline` and, for `true`, `clip_pipeline` with `GAME_SURFACE` set,
    /// asked for when a shadow receiver first wants them.
    surface_pipelines: LazyPipelines<(Surfaces, bool)>,
    /// `TERRAIN_EXTRA` of the next frames' view, 0 for none.
    extra: i32,
    /// `pipeline` with `TERRAIN_EXTRA` set, and `GAME_SURFACE` where there are
    /// surfaces.
    extra_pipelines: LazyPipelines<(Option<Surfaces>, i32)>,
    /// The set the env probe's faces draw with (the receiver as
    /// [`ShadowReceiver::for_faces`] gives it).
    face_set: Arc<DescriptorSet>,
    layout: Arc<PipelineLayout>,
    set: Arc<DescriptorSet>,
    /// The map's light and fog, set 0 binding 1. Rewritten in place per frame;
    /// the descriptor set above points at it permanently.
    environment: Subbuffer<TerrainEnv>,
    /// The lightmap plates, set 0 binding 2 — one array slice per terrain
    /// chunk. Replaced wholesale by [`TerrainPass::set_lightmap`], which
    /// rebuilds the descriptor set; there is no per-frame write here.
    lightmap: Arc<ImageView>,
    lightmap_sampler: Arc<Sampler>,
    /// The sun shadow, set 0 bindings 3 and 4. A placeholder in
    /// BAKED mode until [`TerrainPass::set_shadow`]: the pre-shadow picture.
    shadow: ShadowReceiver,
    /// The terrain shiny, set 0 bindings 8-11; unarmed until
    /// [`TerrainPass::set_shiny`].
    shiny: ShinyBindings,
    /// The unarmed shiny the probe's faces bind
    /// (no reflections in the cube).
    face_shiny: ShinyBindings,
    /// The pooling map, set 0 bindings 18-19; level and
    /// flat until [`TerrainPass::set_pool`].
    pool: PoolBindings,
    /// The tile palette, kept so [`TerrainPass::set_lightmap`] can rebuild the
    /// set without the caller handing it back.
    tiles: TileArray,
    /// The map's lamp table, set 0 binding [`TERRAIN_MAP_LIGHTS_BINDING`];
    /// one empty record until [`TerrainPass::set_map_lights`].
    map_lights: Subbuffer<[MapLightGpu]>,
    device: RenderDevice,
}

/// The faces the ground discards: the ground is seen from above alone.
pub(crate) const CULL: crate::FaceCull = crate::FaceCull::Ccw;

/// Set 0: the tile array, the environment uniform, the lightmap plates and
/// the sun shadow.
///
/// One function rather than three call sites, because the bindings have to
/// agree with the shaders and with each other, and a rebuild that dropped one
/// would unbind it silently.
/// `terrain.frag`'s `GAME_SHADOW_TRANS_BINDING`.
const TERRAIN_TRANS_BINDING: u32 = 6;
/// `terrain.frag`'s `GAME_SURFACE_BINDING` (the weather block); its map at + 1.
const TERRAIN_SURFACE_BINDING: u32 = 12;
/// `terrain.vert`'s `GAME_MAP_LIGHTS_BINDING`, the map's lamp table.
const TERRAIN_MAP_LIGHTS_BINDING: u32 = 20;
/// `terrain.frag`'s `GAME_POINT_LIGHT_BINDING`, the light of fires.
const TERRAIN_POINT_LIGHT_BINDING: u32 = 21;
/// `terrain.frag`'s `GAME_SHADOW_DEPTH_BINDING`, the shadow map as plain depth.
const TERRAIN_SHADOW_DEPTH_BINDING: u32 = 22;
/// `terrain.frag`'s `TERRAIN_CLIP` specialization constant (the next free id
/// after `GAME_SURFACE`'s 21).
const TERRAIN_CLIP_CONSTANT_ID: u32 = 22;
/// `terrain.frag`'s `TERRAIN_EXTRA` specialization constant.
const TERRAIN_EXTRA_CONSTANT_ID: u32 = 24;
/// Its bit for the light patterns under water.
const EXTRA_WATER_LIGHT: i32 = 1;
/// Its bit for the glint of the weather's snow.
const EXTRA_SNOW_GLINT: i32 = 2;
/// The push block in 32-bit words: `mat4`, the options, the eye, the lamp
/// word.
const PUSH_WORDS: usize = 28;

fn terrain_descriptor_set(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    tiles: &TileArray,
    (environment, map_lights): (&Subbuffer<TerrainEnv>, &Subbuffer<[MapLightGpu]>),
    (lightmap, lightmap_sampler): (&Arc<ImageView>, &Arc<Sampler>),
    (shadow, shiny): (&ShadowReceiver, &ShinyBindings),
    pool: &PoolBindings,
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
        context: "find the terrain descriptor set layout",
        source: "the terrain pipeline declares no set 0".into(),
    })?;
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        [
            WriteDescriptorSet::image_view_sampler(
                0,
                Arc::clone(&tiles.view),
                Arc::clone(&tiles.sampler),
            ),
            WriteDescriptorSet::buffer(1, environment.clone()),
            // Binding 2, the lightmap array. A map with no bake binds the 1x1
            // fully-lit fallback, so this write is never absent and the layout
            // never has a binding with nothing in it.
            WriteDescriptorSet::image_view_sampler(
                2,
                Arc::clone(lightmap),
                Arc::clone(lightmap_sampler),
            ),
            // Bindings 3-4, the sun shadow (`shadow_sample.glsl`). Always
            // written: the placeholder is a cleared 1x1 map, inactive.
            WriteDescriptorSet::buffer(3, shadow.uniform.clone()),
            WriteDescriptorSet::image_view_sampler(
                4,
                Arc::clone(&shadow.view),
                Arc::clone(&shadow.sampler),
            ),
            // The contact mask, the map binding + 1.
            WriteDescriptorSet::image_view_sampler(
                5,
                Arc::clone(&shadow.contact.0),
                Arc::clone(&shadow.contact.1),
            ),
            // The map's lamps, read per vertex (`terrain.vert`).
            WriteDescriptorSet::buffer(TERRAIN_MAP_LIGHTS_BINDING, map_lights.clone()),
        ]
        .into_iter()
        // Bindings 6-7, the transmittance pair (`GAME_SHADOW_TRANS_BINDING`).
        .chain(shadow.transmit_writes(set_layout, TERRAIN_TRANS_BINDING))
        // Bindings 12-13, the weather block and occlusion map.
        .chain(shadow.surface_writes(set_layout, TERRAIN_SURFACE_BINDING))
        .chain(shadow.light_write(set_layout, TERRAIN_POINT_LIGHT_BINDING))
        .chain(shadow.depth_write(set_layout, TERRAIN_SHADOW_DEPTH_BINDING))
        // Bindings 8-11, the terrain shiny (`crate::terrain::shiny`).
        .chain(shiny.writes())
        // Bindings 18-19, the puddles' pooling map.
        .chain(pool.writes(set_layout)),
        [],
    )
    .map_err(RenderError::vulkan("create the terrain descriptor set"))
}

impl TileArray {
    /// [`TileArray::upload`] with its own submission, waited for, so the
    /// array is resident before any caller records a draw against it.
    ///
    /// # Errors
    ///
    /// As [`TileArray::upload`], plus the submission.
    fn upload_now(device: &RenderDevice, tiles: &[TileLevels]) -> Result<Self, RenderError> {
        use vulkano::sync::GpuFuture as _;

        let mut builder = AutoCommandBufferBuilder::primary(
            device.command_buffer_allocator(),
            device.queue().queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )
        .map_err(RenderError::vulkan("begin the tile upload command buffer"))?;
        let array = Self::upload(device, &mut builder, tiles)?;
        let command_buffer = builder
            .build()
            .map_err(RenderError::vulkan("build the tile upload command buffer"))?;
        // The frame gate's queued host writes first.
        device.frame_gate().apply()?;
        vulkano::sync::now(Arc::clone(device.device()))
            .then_execute(Arc::clone(device.queue()), command_buffer)
            .map_err(RenderError::vulkan("submit the tile upload"))?
            .finished("finish the tile upload")?;
        Ok(array)
    }
}

/// The ground's pipeline layout, and what its pipeline for `subpass` is made
/// from.
///
/// # Errors
///
/// [`RenderError::Vulkan`] for a shader or layout failure.
fn pipeline_info(
    device: &RenderDevice,
    subpass: &Subpass,
) -> Result<(Arc<PipelineLayout>, GraphicsPipelineCreateInfo), RenderError> {
    let vk = device.device();
    let stages = [
        crate::shaders::stage!(vk, "terrain.vert")?,
        crate::shaders::stage!(vk, "terrain.frag")?,
    ];
    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        [
            "derive the terrain pipeline layout",
            "create the terrain pipeline layout",
        ],
    )?;

    let info = GraphicsPipelineCreateInfo {
        stages: stages.into_iter().collect(),
        vertex_input_state: Some(vertex_input_state()),
        input_assembly_state: Some(InputAssemblyState::default()),
        viewport_state: Some(ViewportState::default()),
        rasterization_state: Some(CULL.rasterization()),
        multisample_state: Some(MultisampleState::default()),
        depth_stencil_state: Some(DepthStencilState {
            depth: Some(DepthState::simple()),
            ..Default::default()
        }),
        color_blend_state: Some(ColorBlendState::with_attachment_states(
            subpass.num_color_attachments(),
            ColorBlendAttachmentState::default(),
        )),
        dynamic_state: [DynamicState::Viewport].into_iter().collect(),
        subpass: Some(subpass.clone().into()),
        ..GraphicsPipelineCreateInfo::layout(Arc::clone(&layout))
    };
    Ok((layout, info))
}

/// What the ground's pipelines are made from, each a build of its own: the
/// base one and its clip twin, and those two with `surfaces`.
///
/// # Errors
///
/// [`RenderError::Vulkan`] for a shader or layout failure.
pub(crate) fn pipeline_infos(
    device: &RenderDevice,
    subpass: &Subpass,
    surfaces: Option<Surfaces>,
) -> Result<Vec<GraphicsPipelineCreateInfo>, RenderError> {
    use crate::antialias::specialised_info;

    let (_, base) = pipeline_info(device, subpass)?;
    let clip = specialised_info(&base, TERRAIN_CLIP_CONSTANT_ID, 1)?;
    let Some(surfaces) = surfaces else {
        return Ok(vec![base, clip]);
    };
    let id = crate::shadow::surface::SURFACE_CONSTANT_ID;
    let with = |info| specialised_info(info, id, surfaces.constant());
    let (base_with, clip_with) = (with(&base)?, with(&clip)?);
    Ok(vec![base, clip, base_with, clip_with])
}

impl TerrainPass {
    /// Builds the pipeline for `subpass` and binds `tiles`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any pipeline, layout or descriptor failure.
    pub fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        tiles: &TileArray,
    ) -> Result<Self, RenderError> {
        let (layout, info) = pipeline_info(device, subpass)?;
        let pipeline = crate::antialias::WorldPipeline::new(device.device(), info)
            .map_err(RenderError::vulkan("create the terrain pipeline"))?;
        let clip_pipeline = pipeline.specialised(TERRAIN_CLIP_CONSTANT_ID, 1)?;

        // The environment buffer is allocated ONCE and rewritten in place.
        // `HOST_SEQUENTIAL_WRITE` because that is exactly the access pattern:
        // 128 bytes written from the CPU at the top of a frame and read by the
        // GPU during it. Allocating per frame would churn, and rebuilding the
        // descriptor set per frame would churn worse -- the set below points
        // at this buffer for the pass's whole life and is never rebuilt.
        let environment = crate::host_buffer::written_one(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            TerrainEnv::UNLIT,
            "allocate the terrain environment buffer",
        )?;

        let (lightmap, lightmap_sampler) = fully_lit_lightmap(device)?;
        let shadow = ShadowReceiver::placeholder(device)?;
        let shiny = ShinyBindings::placeholder(device)?;
        let pool = PoolBindings::upload(device, &PoolMap::flat())?;
        let map_lights = crate::map_light::map_light_table(device, &[])?;
        let set = terrain_descriptor_set(
            device,
            &layout,
            tiles,
            (&environment, &map_lights),
            (&lightmap, &lightmap_sampler),
            (&shadow, &shiny),
            &pool,
        )?;

        Ok(Self {
            pipeline,
            clip_pipeline,
            surface_pipelines: LazyPipelines::named("terrain"),
            extra: 0,
            extra_pipelines: LazyPipelines::named("terrain extra"),
            layout,
            // The placeholder receiver binds no probe and no surfaces.
            face_set: Arc::clone(&set),
            set,
            environment,
            lightmap,
            lightmap_sampler,
            shadow,
            shiny,
            face_shiny: ShinyBindings::placeholder(device)?,
            pool,
            tiles: tiles.clone(),
            map_lights,
            device: device.clone(),
        })
    }

    /// Uploads the map's lamps (`LITE`, creation order) and rebuilds the
    /// sets. Per map, like [`TerrainPass::set_lightmap`]; which lamps a patch
    /// takes is its own word ([`TerrainDraw::lamps`]).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an upload or descriptor failure.
    pub fn set_map_lights(&mut self, lights: &[MapLightGpu]) -> Result<(), RenderError> {
        let map_lights = crate::map_light::map_light_table(&self.device, lights)?;
        self.set = terrain_descriptor_set(
            &self.device,
            &self.layout,
            &self.tiles,
            (&self.environment, &map_lights),
            (&self.lightmap, &self.lightmap_sampler),
            (&self.shadow, &self.shiny),
            &self.pool,
        )?;
        self.map_lights = map_lights;
        self.face_set = self.faces_set()?;
        Ok(())
    }

    /// Binds a map's baked lightmap plates, replacing the fully-lit fallback.
    ///
    /// **Per map, and it rebuilds the descriptor set** — unlike
    /// [`TerrainPass::set_environment`], which rewrites a buffer the set
    /// already points at. A new image needs a new write, and this is a
    /// load-time call, so the cost is a set allocation once per map rather
    /// than per frame.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if the array's texels do not match
    /// its own extent, and [`RenderError::Vulkan`] for any upload, view,
    /// sampler or descriptor failure.
    pub fn set_lightmap(&mut self, array: &LightmapArray) -> Result<(), RenderError> {
        let (view, sampler) = upload_lightmap(&self.device, array)?;
        self.set = terrain_descriptor_set(
            &self.device,
            &self.layout,
            &self.tiles,
            (&self.environment, &self.map_lights),
            (&view, &sampler),
            (&self.shadow, &self.shiny),
            &self.pool,
        )?;
        self.lightmap = view;
        self.lightmap_sampler = sampler;
        self.face_set = self.faces_set()?;
        Ok(())
    }

    /// Binds a new tile
    /// palette in place of the one the pass was built with (the same slices,
    /// new pictures) and rebuilds the sets, as [`TerrainPass::set_lightmap`].
    /// Frames in flight keep the old array through their command buffers.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a descriptor failure; the pass is then
    /// unchanged.
    fn set_tiles(&mut self, tiles: TileArray) -> Result<(), RenderError> {
        let set = terrain_descriptor_set(
            &self.device,
            &self.layout,
            &tiles,
            (&self.environment, &self.map_lights),
            (&self.lightmap, &self.lightmap_sampler),
            (&self.shadow, &self.shiny),
            &self.pool,
        )?;
        let before = std::mem::replace(&mut self.tiles, tiles);
        match self.faces_set() {
            Ok(face_set) => {
                self.set = set;
                self.face_set = face_set;
                Ok(())
            }
            Err(error) => {
                self.tiles = before;
                Err(error)
            }
        }
    }

    /// The env probe faces' set over this pass's current bindings;
    /// The shiny unarmed.
    fn faces_set(&self) -> Result<Arc<DescriptorSet>, RenderError> {
        terrain_descriptor_set(
            &self.device,
            &self.layout,
            &self.tiles,
            (&self.environment, &self.map_lights),
            (&self.lightmap, &self.lightmap_sampler),
            (&self.shadow.for_faces(), &self.face_shiny),
            &self.pool,
        )
    }

    /// Binds the terrain's pooling map, replacing the
    /// level, flat one. Per map, like [`TerrainPass::set_lightmap`].
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an upload or descriptor failure.
    pub fn set_pool(&mut self, pool: &PoolMap) -> Result<(), RenderError> {
        self.pool = PoolBindings::upload(&self.device, pool)?;
        self.set = terrain_descriptor_set(
            &self.device,
            &self.layout,
            &self.tiles,
            (&self.environment, &self.map_lights),
            (&self.lightmap, &self.lightmap_sampler),
            (&self.shadow, &self.shiny),
            &self.pool,
        )?;
        self.face_set = self.faces_set()?;
        Ok(())
    }

    /// Binds a sun shadow map, replacing the placeholder. Its mode
    /// word then decides the occlusion: the plate in BAKED, the map in
    /// DYNAMIC, neither in OFF. Per map, like [`TerrainPass::set_lightmap`].
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a descriptor failure.
    pub fn set_shadow(&mut self, shadow: ShadowReceiver) -> Result<(), RenderError> {
        // A new map's surface pipelines are part of its load; later ones are
        // built as a record's are, and the ground is drawn without them until
        // they are there.
        let site = if self.shadow.is_placeholder() {
            BuildSite::Load
        } else {
            BuildSite::Record
        };
        self.build_surfaces(shadow.surfaces(), site)?;
        self.set = terrain_descriptor_set(
            &self.device,
            &self.layout,
            &self.tiles,
            (&self.environment, &self.map_lights),
            (&self.lightmap, &self.lightmap_sampler),
            (&shadow, &self.shiny),
            &self.pool,
        )?;
        self.shadow = shadow;
        self.face_set = self.faces_set()?;
        Ok(())
    }

    /// Asks for the two pipelines with `surfaces` (none for `None`).
    fn build_surfaces(
        &self,
        surfaces: Option<Surfaces>,
        site: BuildSite,
    ) -> Result<(), RenderError> {
        let Some(surfaces) = surfaces else {
            return Ok(());
        };
        for (clip, base) in [(false, &self.pipeline), (true, &self.clip_pipeline)] {
            let base = base.clone();
            let build = move || {
                let id = crate::shadow::surface::SURFACE_CONSTANT_ID;
                let built = base.specialised(id, surfaces.constant())?;
                Ok(Arc::clone(built.pipeline()))
            };
            self.surface_pipelines.get_or_build(
                (surfaces, clip),
                (self.device.mesh_pipelines_shared(), site),
                Box::new(build),
            )?;
        }
        Ok(())
    }

    /// What the next frames draw on the ground beyond its own picture, in the
    /// view alone: not in the water's reflection, nor in the probe. The light
    /// patterns of `sea` (`None`: none) and, with `glint`, the
    /// flashes of the weather's snow.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pipeline or buffer failure.
    fn set_extra(&mut self, sea: Option<&Sea>, glint: bool) -> Result<(), RenderError> {
        self.extra = if glint { EXTRA_SNOW_GLINT } else { 0 };
        if let Some(sea) = sea {
            // The third is the patterns' share: all of it.
            self.pool
                .set_sea(&self.device, [sea.plane_z, sea.time, 1.0, 0.0])?;
            self.extra |= EXTRA_WATER_LIGHT;
        }
        if self.extra == 0 {
            return Ok(());
        }
        self.build_extra()
    }

    /// Asks for the pipeline with the extras and the surfaces of now.
    fn build_extra(&self) -> Result<(), RenderError> {
        let key @ (surfaces, extra) = (self.shadow.surfaces(), self.extra);
        if self.extra_pipelines.get(&key).is_some() {
            return Ok(());
        }
        let base = self.pipeline.clone();
        let build = move || {
            let base = match surfaces {
                Some(surfaces) => {
                    let id = crate::shadow::surface::SURFACE_CONSTANT_ID;
                    base.specialised(id, surfaces.constant())?
                }
                None => base,
            };
            let built = base.specialised(TERRAIN_EXTRA_CONSTANT_ID, extra)?;
            Ok(Arc::clone(built.pipeline()))
        };
        let site = (self.device.mesh_pipelines_shared(), BuildSite::Record);
        self.extra_pipelines
            .get_or_build(key, site, Box::new(build))
            .map(drop)
    }

    /// Binds a map's terrain shiny pass, replacing the unarmed placeholder. Per
    /// map, like [`TerrainPass::set_lightmap`].
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an upload or descriptor failure.
    pub fn set_shiny(&mut self, desc: &TerrainShinyDesc) -> Result<(), RenderError> {
        let shiny = ShinyBindings::upload(&self.device, desc)?;
        self.set = terrain_descriptor_set(
            &self.device,
            &self.layout,
            &self.tiles,
            (&self.environment, &self.map_lights),
            (&self.lightmap, &self.lightmap_sampler),
            (&self.shadow, &shiny),
            &self.pool,
        )?;
        self.shiny = shiny;
        self.face_set = self.faces_set()?;
        Ok(())
    }

    /// Writes the map's light and fog into the uniform this pass's descriptor
    /// set already points at.
    ///
    /// **Per frame, not per draw.** The whole point of the uniform is that a
    /// 72-patch map writes 128 bytes once instead of pushing them 72 times.
    /// [`TerrainScene::record`] calls this before its draw loop.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the buffer cannot be mapped — which on a
    /// `HOST_SEQUENTIAL_WRITE` allocation means the device is already lost or
    /// the buffer is in use by a frame that has not finished.
    pub fn set_environment(&self, env: TerrainEnv) -> Result<(), RenderError> {
        // A frame in flight may still read it (`frame_gate`;
        // Deferred past it).
        self.device.frame_gate().write_value(
            &self.environment,
            env,
            "map the terrain environment buffer",
        )
    }

    /// Records one patch draw.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any recording failure.
    pub fn draw<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        call: &TerrainDraw<'_>,
    ) -> Result<(), RenderError> {
        let (pipeline, set, push) = self.draw_state(call);
        builder
            .set_viewport(0, [call.viewport.clone()].into_iter().collect())
            .map_err(RenderError::vulkan("set the terrain viewport"))?
            .bind_pipeline_graphics(pipeline)
            .map_err(RenderError::vulkan("bind the terrain pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(&self.layout),
                0,
                Arc::clone(set),
            )
            .map_err(RenderError::vulkan("bind the terrain descriptor set"))?
            .push_constants(Arc::clone(&self.layout), 0, push)
            .map_err(RenderError::vulkan("push the terrain constants"))?
            .bind_vertex_buffers(0, call.vertices.clone())
            .map_err(RenderError::vulkan("bind the terrain vertices"))?
            .bind_index_buffer(call.indices.clone())
            .map_err(RenderError::vulkan("bind the terrain indices"))?;

        // SAFETY: the draw reads only the buffers bound above. Their lengths
        // come from the same `MeshDesc` that produced `index_count`, so the
        // index range cannot leave the vertex buffer.
        unsafe { builder.draw_indexed(call.index_count, 1, 0, 0, 0) }
            .map_err(RenderError::vulkan("record the terrain draw"))?;
        Ok(())
    }

    /// One patch draw's pipeline, set 0 and push block: what [`Self::draw`]
    /// binds, and the untracked patches too.
    fn draw_state(
        &self,
        call: &TerrainDraw<'_>,
    ) -> (
        Arc<GraphicsPipeline>,
        &Arc<DescriptorSet>,
        [u32; PUSH_WORDS],
    ) {
        // `mat4`, `vec4`, `vec4`, `uvec4`, matching the block both shader
        // stages declare. Built by iterator rather than by offset arithmetic: a
        // hand-written offset here is a silent mis-push, not a compile error.
        //
        // **112 bytes against a guaranteed `maxPushConstantsSize` of 128.** The
        // map's light and fog are NOT here: they would take the block past 128
        // and fail pipeline-layout creation on a conforming floor device, so
        // they are a uniform — see [`TerrainEnv`]. The patch's lamp word is
        // here because it changes per patch. The block is pushed as words:
        // the floats as their bits, the lamp word as it is.
        //
        // The eye is padded to a `vec4` because a `vec3` in a push block is
        // 16-byte aligned: writing three floats and letting the next field
        // slide up would mis-decode every one after it.
        let push: [u32; PUSH_WORDS] = {
            let eye = [
                call.camera_pos[0],
                call.camera_pos[1],
                call.camera_pos[2],
                call.clip_z,
            ];
            let mut values = call
                .view_proj
                .into_iter()
                .flatten()
                .chain(call.options)
                .chain(eye)
                .map(f32::to_bits)
                .chain(call.lamps);
            core::array::from_fn(|_| values.next().unwrap_or(0))
        };
        let clip = call.clip_z < f32::INFINITY;
        let surfaces = self.shadow.surfaces().filter(|_| !call.face);
        // While both together are built, the part of them that is there.
        let built = surfaces.and_then(|surfaces| {
            let held = |&surfaces: &Surfaces| self.surface_pipelines.get(&(surfaces, clip));
            held(&surfaces).or_else(|| surfaces.parts().iter().find_map(held))
        });
        // Without them while they are built.
        let extra = (self.extra != 0 && !clip && !call.face)
            .then(|| self.extra_pipelines.get(&(surfaces, self.extra)))
            .flatten();
        let pipeline = extra.or(built).unwrap_or_else(|| {
            let base = if clip {
                &self.clip_pipeline
            } else {
                &self.pipeline
            };
            Arc::clone(base.pipeline())
        });
        let set = if call.face { &self.face_set } else { &self.set };
        (pipeline, set, push)
    }

    /// The pipeline, for a caller that needs to inspect it.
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
            .map_err(RenderError::vulkan("rebuild the terrain pipeline"))?;
        self.clip_pipeline = self
            .clip_pipeline
            .rebuilt(subpass)
            .map_err(RenderError::vulkan("rebuild the terrain clip pipeline"))?;
        self.surface_pipelines = self.surface_pipelines.emptied();
        self.extra_pipelines = self.extra_pipelines.emptied();
        self.build_surfaces(self.shadow.surfaces(), BuildSite::Load)
    }
}

/// The squared distance from `eye` to the nearest point of a box; 0 inside it.
fn box_distance_squared(eye: [f32; 3], (min, max): ([f32; 3], [f32; 3])) -> f32 {
    eye.iter()
        .zip(min.iter().zip(&max))
        .map(|(e, (lo, hi))| (lo - e).max(e - hi).max(0.0).powi(2))
        .sum()
}

/// The fewest patches after the tracked head worth an untracked
/// secondary (its pass break), as the mesh record's `UNTRACKED_MIN_RUNS`.
const UNTRACKED_MIN_PATCHES: usize = 4;

/// A terrain mesh and its tiles, resident on the device and ready to draw.
///
/// # Why this exists: almost none of a frame is drawing
///
/// [`render_terrain_offscreen`] was written for a test, where one frame is the
/// whole job. On a **drag** it is the wrong shape: every call recreated the
/// render target, re-uploaded ~19 MiB of tile slices with their mip chains,
/// **recompiled the graphics pipeline**, and re-uploaded ~56 MB of vertex data
/// — to draw the same geometry from a slightly different angle.
///
/// **Everything except the draw and the readback is invariant under a camera
/// move.** `view_proj` is a *push constant* — see [`TerrainDraw`] — so nothing
/// but that matrix changes when the user drags. This type is that split: the
/// invariant half in [`new`](Self::new), the per-frame half in
/// [`record`](Self::record).
///
/// # The HOST owns the frame, and that is what makes one renderer possible
///
/// This type holds only what is invariant across frames and across hosts: the
/// pipeline, the tile array and the vertex buffers. It owns **no render target
/// and no swapchain**, and [`record`](Self::record) draws into a render pass
/// the caller has already begun.
///
/// So there are two *hosts* and one *renderer*:
/// [`crate::compose::WindowUi`] records it into a swapchain frame under the UI,
/// and [`render_terrain_offscreen`] records it into an
/// [`OffscreenTarget`] and reads the result back. Two
/// paths with the blend check on only one of them is the defect this module's
/// test removed once already, and the way to keep that impossible is for both
/// to call the same `record`.
///
/// # The extent is the HOST's, not this type's
///
/// [`record`](Self::record) takes the extent per call, because the host's
/// target is what defines it — a swapchain resizes underneath the window and a
/// caller must not have to rebuild the scene for that. **Resizing costs
/// nothing here**, which is the reverse of the offscreen-only design this
/// replaced.
pub struct TerrainScene {
    pass: TerrainPass,
    patches: Vec<PatchBuffers>,
    /// What the water reads its depth from; `None` for a mesh off the grid.
    heights: Option<Arc<Grid>>,
    /// Per-patch frustum cull on (a test turns it off to see every patch).
    cull: bool,
    /// Patches the last [`TerrainScene::record`] drew.
    drawn: std::sync::atomic::AtomicU32,
}

impl std::fmt::Debug for TerrainScene {
    /// Hand-written because none of the vulkano handles implement `Debug`, and
    /// because what is worth printing is the *shape* of the scene rather than
    /// pointer values.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerrainScene")
            .field("patches", &self.patches.len())
            .finish_non_exhaustive()
    }
}

impl TerrainScene {
    /// The pass for `subpass`'s sample count (`crate::antialias`).
    ///
    /// # Errors
    ///
    /// As [`TerrainPass::set_subpass`].
    pub(crate) fn set_subpass(&mut self, subpass: &Subpass) -> Result<(), RenderError> {
        self.pass.set_subpass(subpass)
    }

    /// Uploads the tiles and the mesh, and builds the pipeline. **The whole
    /// per-map cost lives here.**
    ///
    /// The tile upload is recorded and **submitted here**, rather than being
    /// folded into the first frame: a frame must not depend on whether it
    /// happens to be the first one, or the first frame silently costs what
    /// every frame used to.
    ///
    /// # Errors
    ///
    /// [`RenderError`] from target creation, the tile upload, pipeline
    /// creation or a buffer allocation. `RenderError::Vulkan`'s `context`
    /// names which — see [`render_terrain_offscreen`] on why that distinction
    /// matters to a caller holding a second device.
    pub fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        mesh: &TerrainMesh,
        tiles: &[TileLevels],
    ) -> Result<Self, RenderError> {
        // Its sets' pools go with it (`with_own_descriptor_sets`): made again
        // for every map.
        let device = &device.with_own_descriptor_sets();
        let array = TileArray::upload_now(device, tiles)?;

        let mut pass = TerrainPass::new(device, subpass, &array)?;
        // Where this terrain's puddles gather.
        let heights = Grid::from_mesh(mesh).map(Arc::new);
        pass.set_pool(&PoolMap::of(heights.as_deref()))?;

        let mut patches = Vec::with_capacity(mesh.patches().len());
        for patch in mesh.patches() {
            patches.push(upload_patch(device, patch)?);
        }

        Ok(Self {
            pass,
            patches,
            heights,
            cull: true,
            drawn: std::sync::atomic::AtomicU32::new(0),
        })
    }

    /// Records this scene's draws into a render pass the **caller** has begun.
    ///
    /// **The host owns the frame.** A window records this into its swapchain
    /// frame; the offscreen path records it into an [`OffscreenTarget`]. There
    /// is one set of draws and two hosts, rather than two renderers — which is
    /// the whole reason this takes a builder instead of producing an image.
    ///
    /// `options` is the shader's control word and reaches the shader unchanged
    /// — `x` selects textured over flat, **`y` selects the three-layer blend
    /// over layer 0 alone**. It is a per-call parameter rather than fixed at
    /// construction precisely so the base-only comparison stays available to every
    /// caller and not only to the test that first needed it.
    ///
    /// `camera` carries the rotation-only matrix and the eye removed from it —
    /// see [`CameraRelative`], and [`CameraRelative::folded`] for the
    /// comparison case.
    ///
    /// # `env` is the map's light AND its fog, written once per frame
    ///
    /// [`crate::light::terrain_light`] builds the two light constants and
    /// `HazeRecord::fog_params` the two fog operands; together they are
    /// [`TerrainEnv`], a 128-byte uniform this writes **before** the
    /// draw loop rather than per patch.
    ///
    /// **What the shaders draw**: `terrain.vert` builds `saturate(sun ·
    /// max(N·L, 0))` per vertex from `sun_colour` and `sun_direction`, and
    /// `terrain.frag` adds `saturate(light_ambient)` and applies `sun_colour.w`
    /// as the mod2x scale. So the block's live light fields are
    /// `light_ambient`, `sun_colour` and `sun_direction`.
    ///
    /// `light_diffuse_plus_ambient` is the two-constant lerp's second constant
    /// and is unread.
    ///
    /// `sun_colour.w` is the map's mod2x verdict;
    /// [`TerrainEnv::with_mod2x`](crate::light::TerrainEnv::with_mod2x) owns where
    /// it comes from and what it costs to get wrong.
    ///
    /// [`TerrainEnv::UNLIT`] is what a caller with no map passes — Eden's own
    /// value rather than a client one, and unfogged, so it draws exactly what
    /// it drew before fog existed.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any recording failure.
    pub fn record<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        camera: CameraRelative,
        options: [f32; 4],
        env: TerrainEnv,
    ) -> Result<(), RenderError> {
        self.record_clipped(builder, extent, camera, (options, env), f32::INFINITY)
    }

    /// [`TerrainScene::record`] with every fragment past world
    /// `z = clip_z` discarded ([`TerrainDraw::clip_z`]): the water
    /// reflection's ground.
    ///
    /// # Errors
    ///
    /// As [`TerrainScene::record`].
    pub fn record_clipped<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        camera: CameraRelative,
        (options, env): ([f32; 4], TerrainEnv),
        clip_z: f32,
    ) -> Result<(), RenderError> {
        self.record_in(builder, extent, camera, (options, env), (clip_z, false))
    }

    /// [`TerrainScene::record`] into one of the probe's
    /// faces: the plain pipeline over the faces' set, so a face draws no
    /// surface terms and never binds the probe's cube.
    ///
    /// # Errors
    ///
    /// As [`TerrainScene::record`].
    pub(crate) fn record_face<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        camera: CameraRelative,
        (options, env): ([f32; 4], TerrainEnv),
    ) -> Result<(), RenderError> {
        self.record_in(
            builder,
            extent,
            camera,
            (options, env),
            (f32::INFINITY, true),
        )
    }

    /// The patches `camera` sees, nearest box first, so near ground hides far
    /// ground before that is shaded. They are opaque and do not overlap, so the
    /// picture does not depend on the order.
    fn visible_patches(&self, camera: &CameraRelative) -> Vec<&PatchBuffers> {
        let (view_proj, eye) = (&camera.view_proj, camera.camera_pos);
        let mut visible: Vec<&PatchBuffers> = self
            .patches
            .iter()
            .filter(|patch| {
                !self.cull || crate::shadow::contact::in_view(view_proj, eye, patch.bounds)
            })
            .collect();
        visible.sort_by(|a, b| {
            box_distance_squared(eye, a.bounds).total_cmp(&box_distance_squared(eye, b.bounds))
        });
        visible
    }

    fn record_in<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        camera: CameraRelative,
        (options, env): ([f32; 4], TerrainEnv),
        (clip_z, face): (f32, bool),
    ) -> Result<(), RenderError> {
        // ONCE, ahead of the loop. Every patch reads the same environment.
        self.pass.set_environment(env)?;
        let viewport = Viewport {
            offset: [0.0, 0.0],
            extent: [extent_f32(extent[0]), extent_f32(extent[1])],
            depth_range: 0.0..=1.0,
        };
        // A chunk whose box is wholly outside the view is not drawn.
        let mut drawn = 0_u32;
        for patch in self.visible_patches(&camera) {
            drawn = drawn.saturating_add(1);
            self.pass.draw(
                builder,
                &TerrainDraw {
                    viewport: viewport.clone(),
                    view_proj: camera.view_proj,
                    camera_pos: camera.camera_pos,
                    options,
                    vertices: &patch.vertices,
                    indices: &patch.indices,
                    index_count: patch.index_count,
                    clip_z,
                    face,
                    lamps: patch.lamps,
                },
            )?;
        }
        self.drawn
            .store(drawn, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    /// [`TerrainScene::record`] with every drawn patch after the
    /// first in one untracked secondary that `phase` executes
    /// ([`crate::oit::OitPhase::execute_untracked`]: one pass break). The first
    /// stays tracked: the group's head, so vulkano barriers what the frame's
    /// GPU wrote (the shadow, contact and surface maps) before the untracked
    /// patches read it (`crate::untracked` I4). Fewer than
    /// [`UNTRACKED_MIN_PATCHES`] after the head record tracked, as `record`.
    /// The bound state is stale afterwards (the pass resumes in the late pass).
    ///
    /// # Errors
    ///
    /// As [`TerrainScene::record`], plus the secondary's recording.
    pub(crate) fn record_untracked(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        camera: CameraRelative,
        (options, env): ([f32; 4], TerrainEnv),
        phase: &mut dyn crate::oit::OitPhase,
    ) -> Result<(), RenderError> {
        self.record_untracked_clipped(
            builder,
            (extent, camera),
            (options, env),
            f32::INFINITY,
            phase,
        )
    }

    /// [`TerrainScene::record_untracked`] with every fragment past world
    /// `z = clip_z` discarded, as [`TerrainScene::record_clipped`]: the water
    /// reflection's ground, executed by the reflection's twin phase.
    ///
    /// # Errors
    ///
    /// As [`TerrainScene::record_untracked`].
    pub(crate) fn record_untracked_clipped(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        (extent, camera): ([u32; 2], CameraRelative),
        (options, env): ([f32; 4], TerrainEnv),
        clip_z: f32,
        phase: &mut dyn crate::oit::OitPhase,
    ) -> Result<(), RenderError> {
        fn call<'p>(
            patch: &'p PatchBuffers,
            viewport: &Viewport,
            camera: &CameraRelative,
            options: [f32; 4],
            clip_z: f32,
        ) -> TerrainDraw<'p> {
            TerrainDraw {
                viewport: viewport.clone(),
                view_proj: camera.view_proj,
                camera_pos: camera.camera_pos,
                options,
                vertices: &patch.vertices,
                indices: &patch.indices,
                index_count: patch.index_count,
                clip_z,
                face: false,
                lamps: patch.lamps,
            }
        }
        self.pass.set_environment(env)?;
        let viewport = Viewport {
            offset: [0.0, 0.0],
            extent: [extent_f32(extent[0]), extent_f32(extent[1])],
            depth_range: 0.0..=1.0,
        };
        let visible = self.visible_patches(&camera);
        self.drawn.store(
            u32::try_from(visible.len()).unwrap_or(u32::MAX),
            std::sync::atomic::Ordering::Relaxed,
        );
        let Some((head, rest)) = visible.split_first() else {
            return Ok(());
        };
        self.pass
            .draw(builder, &call(head, &viewport, &camera, options, clip_z))?;
        if rest.len() < UNTRACKED_MIN_PATCHES {
            for patch in rest {
                self.pass
                    .draw(builder, &call(patch, &viewport, &camera, options, clip_z))?;
            }
            return Ok(());
        }
        let mut rec = crate::untracked::Recorder::new(
            &self.pass.device,
            phase.untracked_subpass(),
            viewport.clone(),
        )?;
        for patch in rest {
            // As `TerrainPass::draw`'s SAFETY argument: the patch's index
            // count came from the same upload as its buffers; the same
            // pipeline and set as the head, its own push block (the lamp
            // word) (I1-I4: the set is kept alive by the secondary, its
            // GPU-written images were barriered for the tracked head).
            let (pipeline, set, push) = self
                .pass
                .draw_state(&call(patch, &viewport, &camera, options, clip_z));
            rec.draw_sets(&crate::untracked::SetsDraw {
                pipeline: &pipeline,
                layout: &self.pass.layout,
                sets: std::slice::from_ref(set),
                vertices: &patch.vertices,
                indices: &patch.indices,
                index_count: patch.index_count,
                push: &push,
            })?;
        }
        phase.execute_untracked(builder, rec.finish()?)
    }

    /// The ground's height at each node, if the mesh is a grid.
    pub(crate) const fn heights(&self) -> Option<&Arc<Grid>> {
        self.heights.as_ref()
    }

    /// As [`TerrainPass::set_extra`].
    pub(crate) fn set_extra(&mut self, sea: Option<&Sea>, glint: bool) -> Result<(), RenderError> {
        self.pass.set_extra(sea, glint)
    }

    /// The device the scene was built on (the world pass's
    /// receiver flag, `RenderDevice::receiver_read`).
    pub(crate) fn device(&self) -> &RenderDevice {
        &self.pass.device
    }

    /// Patches the last [`TerrainScene::record`] drew (the rest were outside
    /// its view).
    #[must_use]
    pub fn last_drawn(&self) -> u32 {
        self.drawn.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Binds the map's baked lightmap plates, replacing the fully-lit
    /// fallback the pass was built with.
    ///
    /// # Errors
    ///
    /// As [`TerrainPass::set_lightmap`].
    pub fn set_lightmap(&mut self, array: &LightmapArray) -> Result<(), RenderError> {
        self.pass.set_lightmap(array)
    }

    /// The map's lamps (`LITE`, in creation order; empty for none): each
    /// patch then takes [`select_chunk_lights`] over its bound, as the client
    /// picks a terrain chunk's lamps, and `terrain.vert` adds their per-vertex
    /// term.
    ///
    /// # Errors
    ///
    /// As [`TerrainPass::set_map_lights`]; the patch words are unchanged on
    /// an error.
    pub fn set_map_lights(&mut self, lights: &[OmniLight]) -> Result<(), RenderError> {
        let gpu: Vec<MapLightGpu> = lights.iter().map(Into::into).collect();
        self.pass.set_map_lights(&gpu)?;
        for patch in &mut self.patches {
            let (min, max) = patch.bounds;
            patch.lamps = select_chunk_lights(min, max, lights).pack();
        }
        Ok(())
    }

    /// New pictures for the terrain's tile palette without
    /// a map load: `tiles` as [`TerrainScene::new`] took them (one per slice,
    /// in the same order), uploaded whole with one waited submission.
    ///
    /// # Errors
    ///
    /// As [`TileArray::upload`] and `TerrainPass::set_tiles`; the terrain is
    /// unchanged on an error.
    pub fn set_tiles(&mut self, tiles: &[TileLevels]) -> Result<(), RenderError> {
        let array = TileArray::upload_now(&self.pass.device, tiles)?;
        self.pass.set_tiles(array)
    }

    /// The bound plate array and its sampler (the grass's cluster light
    /// texture shares them, `MeshPass::set_cluster_light`).
    pub(crate) fn plate(&self) -> (Arc<ImageView>, Arc<Sampler>) {
        (
            Arc::clone(&self.pass.lightmap),
            Arc::clone(&self.pass.lightmap_sampler),
        )
    }

    /// As [`TerrainPass::set_shiny`].
    ///
    /// # Errors
    ///
    /// As [`TerrainPass::set_shiny`].
    pub fn set_shiny(&mut self, desc: &TerrainShinyDesc) -> Result<(), RenderError> {
        self.pass.set_shiny(desc)
    }

    /// Binds `shadow` as this terrain's sun shadow. The terrain
    /// also CASTS into it: [`ShadowMap::record`] takes this scene.
    ///
    /// # Errors
    ///
    /// As [`TerrainPass::set_shadow`].
    pub fn set_shadow(&mut self, shadow: &ShadowMap) -> Result<(), RenderError> {
        self.pass.set_shadow(shadow.receiver())
    }

    /// Every patch's buffers, index count and world box, for the shadow
    /// caster pass.
    #[allow(
        clippy::type_complexity,
        reason = "the item tuple is named in the docs"
    )]
    pub(crate) fn caster_patches(
        &self,
    ) -> impl Iterator<
        Item = (
            &Subbuffer<[u8]>,
            &Subbuffer<[u16]>,
            u32,
            ([f32; 3], [f32; 3]),
        ),
    > {
        self.patches.iter().map(|patch| {
            (
                &patch.vertices,
                &patch.indices,
                patch.index_count,
                patch.bounds,
            )
        })
    }

    /// How many patches a frame submits.
    #[must_use]
    pub fn patch_count(&self) -> usize {
        self.patches.len()
    }
}

/// Renders a textured terrain mesh to an image, with no vulkano type in the
/// signature.
///
/// # Why this exists, and why an accessor could not have done it
///
/// [`TerrainPass::draw`] takes a [`TerrainDraw`], which carries a
/// `vulkano::pipeline::graphics::viewport::Viewport` and two
/// `vulkano::buffer::Subbuffer`s. The crate-boundary check enforces
/// `"vulkano": {"eden-render"}` — **this crate is the only one that may name
/// vulkano** — so `draw` is unreachable from
/// `eden-cli` *by construction*, and no amount of making things `pub` changes
/// that.
///
/// **The distinction is worth keeping:** `tests/textured_map_picture.rs` is an
/// integration test compiled against the public surface, and it does exercise
/// `TerrainPass` as an outside consumer would. But it is an integration test
/// **of this crate**, so it sits inside this crate's dependency graph. *"An
/// outside consumer exercises this surface"* and *"the crate that needs it may
/// name these types"* are different claims, and only the second is about the
/// boundary table.
///
/// Every parameter here is plain data or an `eden-render` type, so a caller
/// needs no vulkano edge.
///
/// # The camera arrives as one value, not two
///
/// [`CameraRelative::new`] takes a matrix built with the camera at the
/// **origin** plus the eye removed from it; the shader subtracts before it
/// projects. [`CameraRelative::folded`] is the old behaviour, for comparison.
/// See [`TerrainDraw::camera_pos`] for what the difference is worth, measured.
///
/// # `options` is in the signature deliberately — do not prune it
///
/// It is the shader's control word: `x` selects textured over flat, and **`y`
/// selects the three-layer blend over layer 0 alone**. That second bit
/// distinguishes a working blend from a base layer that merely looks plausible
/// — render twice, once with `y = 1` and once with `y = 0`, and require the
/// images to differ. It began as a test-only check and belongs to anything that
/// draws terrain, which is why it crosses here rather than being fixed to
/// `[1.0, 1.0, 0.0, 0.0]` internally.
///
/// # `env` is the map's own sun and fog, and it has no default here
///
/// It is a parameter rather than a constant for the same reason `options` is:
/// a caller that wants the client's terrain lighting and haze passes a
/// [`TerrainEnv`] built from the map's `Environment` chunk, and a caller that
/// has no map — a synthetic fixture — passes [`TerrainEnv::UNLIT`] and can be
/// seen to have done so.
///
/// # ⚠ One-shot: this does the whole per-map setup on every call
///
/// Target, tile array, pipeline and vertex buffers are built here and dropped
/// on return. That is right for a single frame and **wrong for a drag** —
/// build a [`TerrainScene`] once and call
/// [`TerrainScene::record`] per frame instead — or, in a window, hand the mesh
/// to `WindowUi::load_terrain`, which
/// does the same thing against the swapchain and never reads back.
///
/// # Errors
///
/// [`RenderError`] from any stage. **`RenderError::Vulkan`'s `context` names
/// the operation**, which is what tells setup apart from drawing: target and
/// pipeline creation report `"…the offscreen target…"` / `"…the terrain
/// pipeline…"`, while a failed draw reports `"record the terrain draw"`.
///
/// That distinction matters for a caller that creates a **second**
/// `RenderDevice` — a tool opening its own headless device while a window
/// already holds one. A device or allocation refusal there is an environment
/// problem, not a defect in the mesh or the tiles, and the two must not read
/// alike.
#[expect(
    clippy::too_many_arguments,
    reason = "eight, and the eighth is `env`. The docs above argue each; the \
              two that could be argued away -- `options` and `env` -- are \
              the comparison variants this path exists to keep reachable from outside a \
              test. A parameter struct is the right repair and is NOT made \
              here, because `options: [f32; 4]` and `clear: [f32; 4]` are the \
              one transposable pair and they were already transposable before \
              this argument was added: fixing that is a change to this \
              function's callers, not to the terrain environment"
)]
pub fn render_terrain_offscreen(
    device: &RenderDevice,
    extent: [u32; 2],
    mesh: &TerrainMesh,
    tiles: &[TileLevels],
    camera: CameraRelative,
    options: [f32; 4],
    env: TerrainEnv,
    clear: [f32; 4],
) -> Result<Vec<u8>, RenderError> {
    // The offscreen HOST: it owns a target and a readback, and the draws come
    // from the same `TerrainScene::record` the window uses. One renderer, two
    // hosts. A wrapper that reimplemented the draw would put the blend check on
    // one path and production on the other, which is the defect this module's
    // test removed once already.
    let target = OffscreenTarget::with_depth(device, extent)?;
    let scene = TerrainScene::new(device, target.subpass(), mesh, tiles)?;
    let mut builder = target.begin_command_buffer()?;
    target.begin(&mut builder, clear)?;
    scene.record(&mut builder, extent, camera, options, env)?;
    target.finish(builder)
}

/// One patch's buffers, on the device.
///
/// A named struct rather than a tuple: the two `Subbuffer`s differ only in
/// their element type, and a positional pair of those is a transposition that
/// compiles and draws nothing recognisable.
struct PatchBuffers {
    vertices: Subbuffer<[u8]>,
    indices: Subbuffer<[u16]>,
    index_count: u32,
    /// The patch's world box, for the frustum and light-box culls.
    bounds: ([f32; 3], [f32; 3]),
    /// The patch's lamp word ([`TerrainDraw::lamps`]); none until
    /// [`TerrainScene::set_map_lights`].
    lamps: [u32; 4],
}

/// One patch's vertex and index buffers, plus its index count.
fn upload_patch(device: &RenderDevice, patch: &TerrainPatch) -> Result<PatchBuffers, RenderError> {
    let vertices = crate::host_buffer::written(
        device.memory_allocator(),
        BufferUsage::VERTEX_BUFFER,
        patch.vertices().iter().copied(),
        "allocate a terrain patch vertex buffer",
    )?;

    // `index_width` is 2 for every terrain patch, and the bytes are little
    // endian. `chunks_exact` drops a trailing odd byte rather than reading past
    // it; the builder never emits one, and a truncated buffer draws short
    // instead of faulting.
    let indices: Vec<u16> = patch
        .indices()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|w| u16::from_le_bytes(*w))
        .collect();
    let index_count = u32::try_from(indices.len()).unwrap_or(u32::MAX);
    let indices = crate::host_buffer::written(
        device.memory_allocator(),
        BufferUsage::INDEX_BUFFER,
        indices,
        "allocate a terrain patch index buffer",
    )?;

    Ok(PatchBuffers {
        vertices,
        indices,
        index_count,
        bounds: patch.bounds(),
        lamps: DrawLights::default().pack(),
    })
}

/// A pixel extent as an `f32`. Exact: a target is at most a few thousand pixels
/// a side, far below the 2^24 an `f32` represents exactly.
fn extent_f32(pixels: u32) -> f32 {
    f32::from(u16::try_from(pixels).unwrap_or(u16::MAX))
}

/// One binding at [`TEXTURED_VERTEX_STRIDE`], and six attributes: position,
/// normal, the three layers' coordinates inside their tile (`u16` pairs,
/// normalised) and the three layers' slice words (`u16`, integer).
///
/// **No aliasing case, unlike `mesh.rs`.** A textured terrain vertex always
/// carries a normal and all three layers, so every `location` the shader
/// declares has real data behind it.
fn vertex_input_state() -> VertexInputState {
    let mut state = VertexInputState::new().binding(
        0,
        VertexInputBindingDescription {
            stride: u32::from(TEXTURED_VERTEX_STRIDE),
            input_rate: VertexInputRate::Vertex,
            ..Default::default()
        },
    );
    for (location, format, offset) in [
        (0, Format::R32G32B32_SFLOAT, POSITION_OFFSET),
        (1, Format::R32G32B32_SFLOAT, NORMAL_OFFSET),
        (2, Format::R16G16_UNORM, TEXCOORD0_OFFSET),
        (3, Format::R16G16_UNORM, TEXCOORD1_OFFSET),
        (4, Format::R16G16_UNORM, TEXCOORD2_OFFSET),
        (5, Format::R16G16B16A16_UINT, LAYER_SLICES_OFFSET),
    ] {
        state = state.attribute(
            location,
            VertexInputAttributeDescription {
                binding: 0,
                format,
                offset: u32::from(offset),
                ..Default::default()
            },
        );
    }
    state
}

/// Uploads a baked lightmap array as an `R8_UNORM` `Texture2DArray`, one slice
/// per terrain chunk.
///
/// # `R8_UNORM`
///
/// A plate is one scalar per texel. Eden does not compress it, so it rides in
/// the only channel a one-byte format has, and the shader reads `.r`.
///
/// # NO MIP CHAIN, and that is deliberate
///
/// `terrain.frag` selects a slice with `fract` on a chunk-scaled UV, exactly as
/// it selects a tile. On the tile path that made mip selection explode at every
/// tile boundary and needed hand-computed gradients. Here it cannot: one level
/// means the sampler never selects a mip, so the discontinuity in the
/// derivative has nothing to act on. A plate is one texel per 96/8 = 12 world
/// units and is smooth by construction, so there is little to win from a chain
/// and a whole class of artefact to lose.
pub(crate) fn upload_lightmap(
    device: &RenderDevice,
    array: &LightmapArray,
) -> Result<(Arc<ImageView>, Arc<Sampler>), RenderError> {
    use vulkano::sync::GpuFuture as _;

    let side = array.side().max(1);
    let slices = array.slice_count().max(1);
    let expected = (side as usize)
        .saturating_mul(side as usize)
        .saturating_mul(slices as usize);
    if array.texels().len() != expected {
        return Err(RenderError::TextureSizeMismatch {
            width: side,
            height: side,
            expected,
            actual: array.texels().len(),
        });
    }

    let mut builder = AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .map_err(RenderError::vulkan("begin the lightmap upload"))?;

    let staging = crate::host_buffer::staged(
        device.memory_allocator(),
        array.texels().iter().copied(),
        "allocate the lightmap staging buffer",
    )?;

    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: Format::R8_UNORM,
            extent: [side, side, 1],
            array_layers: slices,
            mip_levels: 1,
            usage: ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate the lightmap image"))?;

    builder
        .copy_buffer_to_image(CopyBufferToImageInfo::buffer_image(
            staging,
            Arc::clone(&image),
        ))
        .map_err(RenderError::vulkan("record the lightmap upload"))?;

    let command_buffer = builder
        .build()
        .map_err(RenderError::vulkan("build the lightmap upload"))?;
    // The frame gate's queued host writes first.
    device.frame_gate().apply()?;
    vulkano::sync::now(Arc::clone(device.device()))
        .then_execute(Arc::clone(device.queue()), command_buffer)
        .map_err(RenderError::vulkan("submit the lightmap upload"))?
        .finished("finish the lightmap upload")?;

    let view = ImageView::new(
        Arc::clone(&image),
        ImageViewCreateInfo {
            view_type: ImageViewType::Dim2dArray,
            ..ImageViewCreateInfo::from_image(&image)
        },
    )
    .map_err(RenderError::vulkan("create the lightmap view"))?;

    // CLAMP, not repeat, and unlike the tile array both halves have one
    // reason: a slice is one chunk and there is nothing outside it. Repeating
    // would wrap the far edge of a chunk onto its near edge, which is a bright
    // seam every 3,072 world units.
    let sampler = Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            mipmap_mode: SamplerMipmapMode::Nearest,
            address_mode: [SamplerAddressMode::ClampToEdge; 3],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the lightmap sampler"))?;

    Ok((view, sampler))
}

/// A 1x1 fully-lit plate: the array bound until a map supplies one.
///
/// `255` is **full intensity**, which `terrain.frag` mixes to
/// `lightDiffusePlusAmbient` — the lit end of the lerp. So a
/// terrain with no lightmap draws exactly what it drew before lightmaps
/// existed, rather than black. `0` would be *fully shadowed* and would ink the
/// whole map, which is the failure that reads as "the terrain is broken"
/// instead of "no plate is bound".
fn fully_lit_lightmap(
    device: &RenderDevice,
) -> Result<(Arc<ImageView>, Arc<Sampler>), RenderError> {
    upload_lightmap(
        device,
        &crate::terrain::lightmap::LightmapArray::fully_lit(),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use vulkano::command_buffer::{AutoCommandBufferBuilder, CommandBufferUsage};

    use super::TileArray;
    use crate::gpu_tests::device_or_skip;

    /// The terrain tile sampler takes the device's client anisotropy. Fails
    /// with the level dropped (trilinear). On a device without the feature both
    /// are `None`.
    #[test]
    fn the_tile_sampler_is_anisotropic_at_the_client_level() {
        let Some(device) = device_or_skip("inspect the tile sampler") else {
            return;
        };
        let mut builder = AutoCommandBufferBuilder::primary(
            device.command_buffer_allocator(),
            device.queue().queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )
        .expect("a builder");
        let array = TileArray::upload(&device, &mut builder, &[]).expect("an empty array");
        assert_eq!(array.sampler.anisotropy(), device.sampler_anisotropy());
    }

    /// **The patches are drawn nearest first**, whatever corner the eye is in,
    /// and all of them. Fails on the map's own order and on the farthest first.
    #[test]
    fn the_patches_are_drawn_nearest_first() {
        use super::{CameraRelative, TerrainScene, TileLevels, box_distance_squared};
        use crate::terrain::texture::{TerrainSurface, TerrainTextureLayout};
        use crate::terrain::{GridPlacement, HeightGrid, build_textured};

        let Some(device) = device_or_skip("order the terrain patches") else {
            return;
        };
        let heights = vec![0.0_f32; 97 * 97];
        let grid = HeightGrid::new(&heights, 97, 97).expect("a grid");
        let place = GridPlacement::new(
            [0.0; 3],
            [96.0, 0.0, 0.0],
            [0.0, -96.0, 0.0],
            [0.0, 0.0, 1.0],
        )
        .expect("a placement");
        let layout = TerrainTextureLayout::new(&[1], &[0]).expect("a layout");
        let cells = 96 * 96;
        let surface = TerrainSurface::new(layout, &vec![0; cells], &vec![1; cells], 96, 96)
            .expect("a surface");
        let mesh = build_textured(&grid, &place, &surface, 32).expect("a mesh");
        let levels = (0..9_u32).map(|level| vec![255; 4 << (2 * (8 - level))]);
        let tiles = [TileLevels::new(levels.collect()).expect("a tile")];
        let target = crate::OffscreenTarget::with_depth_aa(
            &device,
            [16, 16],
            crate::antialias::AntiAlias::None,
        )
        .expect("a target");
        let mut scene =
            TerrainScene::new(&device, target.subpass(), &mesh, &tiles).expect("a scene");
        scene.cull = false;
        assert_eq!(scene.patches.len(), 9);
        for eye in [[0.0, 0.0, -100.0], [9216.0, -9216.0, -100.0]] {
            let camera = CameraRelative::new([[0.0; 4]; 4], eye);
            let order: Vec<f32> = scene
                .visible_patches(&camera)
                .iter()
                .map(|patch| box_distance_squared(eye, patch.bounds))
                .collect();
            assert_eq!(order.len(), 9);
            assert!(order.is_sorted(), "{eye:?}: {order:?}");
            assert!(order.first() < order.last(), "{eye:?}: one distance only");
        }
    }

    /// **"Terrain Quality" High asks the terrain's stages for anisotropy**
    /// (texFlags `0x2000`: 4, within the device's level) with "Use best
    /// texture filtering" off; Low and Medium stay linear; with the option
    /// on every level takes the device level.
    #[test]
    fn terrain_quality_high_asks_for_anisotropy() {
        use crate::anisotropy::{StageSampling, stage_sampling};
        let tiles = |quality, best| {
            stage_sampling(super::terrain_tex_flags(quality), best, Some(16.0)).anisotropy
        };
        assert_eq!(
            [1, 2, 3].map(|q| tiles(q, false)),
            [None, None, Some(4.0)],
            "Low, Medium, High"
        );
        assert_eq!([1, 2, 3].map(|q| tiles(q, true)), [Some(16.0); 3]);
        let low = stage_sampling(super::terrain_tex_flags(1), false, Some(16.0));
        assert_eq!(low, StageSampling::LINEAR);
    }
}
