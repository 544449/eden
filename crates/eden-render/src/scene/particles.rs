//! Particle sprites: a cloud's live particles, placed as
//! the client cloud's quad and triangle geometry output
//! place them against this frame's
//! camera (by `particle.vert`, from one record per sprite), drawn through the cloud
//! material's stage program
//! (`particle.{vert,frag}`, `stage_program.glsl`) with DIFFUSE = the ramp
//! colour, and spliced after their band's scene draws, as the translated
//! `DX9S` draws are (`scene::dx9s`). Painter-sorted far to near within a
//! blended batch (the cloud output's sort) and, in a
//! painter-sorted band, batch by batch.
//!
//! The caller builds the sprites (renderer-neutral: position, size, colour,
//! texcoords, corner rule) or ready-placed triangles (a lightning's
//! ribbons, the lightning's geometry output) and hands one
//! [`ParticleBatch`] per cloud or lightning each frame
//! ([`super::Scene::set_particles`]).
//!
//! Each draw takes its material's alpha test and fogs as `mesh.frag` does:
//! the world fog factor under the mesh pass's camera uniform, toward its
//! blend row's fog colour ([`FogTarget`]; particle fog on, additive rows
//! extinguished).
//!
//! Not yet: face culling, a material's no-fog flag (`0x100`).
//!
//! A weather batch may be soft, fading where it meets the scene
//! (`soft`; OURS).

mod soft;

pub use soft::SOFT_FADE;
pub(crate) use soft::SoftDepth;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use eden_math::v3::{dot, sub};
use vulkano::{
    buffer::{
        BufferUsage, Subbuffer,
        allocator::{SubbufferAllocator, SubbufferAllocatorCreateInfo},
    },
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    image::sampler::{Sampler, SamplerAddressMode},
    memory::allocator::MemoryTypeFilter,
    pipeline::{
        DynamicState, GraphicsPipeline, PipelineBindPoint, PipelineLayout,
        PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{
                AttachmentBlend, BlendFactor as VkBlendFactor, BlendOp, ColorBlendAttachmentState,
            },
            depth_stencil::{CompareOp, DepthState, DepthStencilState},
            input_assembly::InputAssemblyState,
            rasterization::{CullMode, RasterizationState},
            vertex_input::{
                VertexInputAttributeDescription, VertexInputBindingDescription, VertexInputRate,
                VertexInputState,
            },
            viewport::{Viewport, ViewportState},
        },
    },
    render_pass::Subpass,
};

use crate::{
    camera::Camera,
    device::RenderDevice,
    error::RenderError,
    mesh::{
        AlphaTest, AtlasId, Blend, BlendFactor, DrawBand, FogTarget, MAX_TSS_STAGES, MeshPass,
        StageClamp, StageMaterial, registry::BuildSite,
    },
    world_order::{QueueAt, Splice, fogs_itself},
};

/// Bytes per record, one per sprite, read per instance and placed
/// by `particle.vert` (six vertices each, the client's quad output's `0 1 3, 3 1
/// 2`, or a triangle and nothing): fifteen floats (a sprite's centre, size
/// and four UVs; or a ready-placed triangle's three positions and UVs), the
/// shape word, three RGBA8 colours. The CPU placed every vertex, 24 bytes
/// each: 144 bytes a quad.
const RECORD_STRIDE: u32 = 76;
/// One record as it is written: its nineteen words.
type Record = [[u8; 4]; 19];
const _: () = assert!(size_of::<Record>() == RECORD_STRIDE as usize);
/// First arena size of the records (862 of them); an arena grows to twice a
/// larger request.
const RECORDS_ARENA_BYTES: u64 = 1 << 16;
/// The shape word's offset: [`SpriteShape`]'s rule in the low byte, a ground
/// sprite's step in the next.
const SHAPE_OFFSET: u32 = 60;
/// The first colour's offset; the other two follow.
const COLOUR_OFFSET: u32 = 64;
/// The shape words (`particle.vert`).
const SHAPE_BILLBOARD: u32 = 0;
const SHAPE_GROUND: u32 = 1;
const SHAPE_TRIANGLE: u32 = 2;
/// Three ready-placed vertices.
const SHAPE_PLACED: u32 = 3;
/// A streak along its axis.
const SHAPE_STREAK: u32 = 4;
/// Vertices per record: a quad's two triangles.
const RECORD_VERTICES: u32 = 6;
/// The ground sprite's rotation table: 16 `(x, y)` steps of half a unit at
/// 22.5° increments, as `f32` bits. A corner `k` of `0..4` takes step
/// `particle's + 4k`.
///
/// The client's own words, kept bit for bit: most are not the correctly
/// rounded `0.5 * (cos, sin)` (step 1's x is `0x3EEC8366` where the rounded
/// value is `0x3EEC835E`), step 14's x and y differ in the low bits, and
/// step 4's x is `-0`.
///
/// The one source: `shaders/ground_table.glsl`, which `particle.vert`
/// includes, is generated from it ([`ground_table_glsl`], kept equal by a
/// test).
#[cfg(test)]
#[rustfmt::skip]
const GROUND_TABLE: [[u32; 2]; 16] = [
    [0x3F00_0000, 0x0000_0000], [0x3EEC_8366, 0xBE43_EF28],
    [0x3EB5_04E6, 0xBEB5_04E6], [0x3E43_EF28, 0xBEEC_8366],
    [0x8000_0000, 0xBF00_0000], [0xBE43_EF28, 0xBEEC_8366],
    [0xBEB5_04E6, 0xBEB5_04E6], [0xBEEC_8366, 0xBE43_EF28],
    [0xBF00_0000, 0x0000_0000], [0xBEEC_8366, 0x3E43_EF28],
    [0xBEB5_04E6, 0x3EB5_04E6], [0xBE43_EF28, 0x3EEC_8366],
    [0x0000_0000, 0x3F00_0000], [0x3E43_EF28, 0x3EEC_8366],
    [0x3EB5_0508, 0x3EB5_04E6], [0x3EEC_8366, 0x3E43_EF28],
];

/// `shaders/ground_table.glsl`'s text, generated from [`GROUND_TABLE`].
#[cfg(test)]
fn ground_table_glsl() -> String {
    use std::fmt::Write as _;
    let mut out = String::from(
        "// Generated from `scene::particles::GROUND_TABLE` by \
         `ground_table_glsl`; do not edit.\n\
         const uint GROUND_TABLE[32] = uint[32](\n",
    );
    for (i, [x, y]) in GROUND_TABLE.iter().enumerate() {
        let last = GROUND_TABLE.len().checked_sub(1) == Some(i);
        let end = if last { ");" } else { "," };
        let _ = writeln!(out, "    {x:#010x}u, {y:#010x}u{end}");
    }
    out
}

/// How a sprite's corners are placed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpriteShape {
    /// A camera-facing quad of side `size`.
    Billboard,
    /// A quad in the world's XY plane, rotated by table step `0..16`.
    Ground(u8),
    /// One camera-facing triangle around the unit quad.
    Triangle,
    /// OURS: a quad `size` wide and twice this half-length
    /// axis (world units) long, along the axis and turned about it to face
    /// the eye: a rain streak along its fall.
    Streak([f32; 3]),
}

/// One particle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sprite {
    /// World position.
    pub centre: [f32; 3],
    /// The ramp's scale.
    pub size: f32,
    /// The ramp's colour, RGBA.
    pub colour: [u8; 4],
    /// A quad's four texcoords.
    pub uvs: [[f32; 2]; 4],
    /// The corner rule.
    pub shape: SpriteShape,
}

/// Which texture slots' samplers clamp, bit `k` = slot `k`: the stage
/// sampling the slot carries texFlags `0x80` (U) / `0x100` (V), which
/// the stage translation turns into
/// `D3DSAMP_ADDRESSU` / `ADDRESSV` = 3 (`D3DTADDRESS_CLAMP`); a clear bit
/// keeps the device default, WRAP. A triangle sprite's texcoords run to
/// `-1` and `1.5`: wrapped, the sprite's texture repeats above and beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SlotClamp {
    /// Slots whose U clamps.
    pub u: u8,
    /// Slots whose V clamps.
    pub v: u8,
    /// Slots whose texture is read at level 0 alone, as one without a mip
    /// chain: the client loads a cloud's textures so. In the last levels of a
    /// round sprite's chain the clear border is gone, and a triangle sprite's
    /// clamped texcoords would paint the whole triangle with what is left.
    pub one_level: u8,
}

impl SlotClamp {
    /// Every slot wraps.
    pub const WRAP: Self = Self {
        u: 0,
        v: 0,
        one_level: 0,
    };

    /// Whether `mask` holds slot `k`.
    fn holds(mask: u8, k: usize) -> bool {
        u32::try_from(k)
            .ok()
            .and_then(|k| 1_u8.checked_shl(k))
            .is_some_and(|bit| mask & bit != 0)
    }

    /// Slot `k`'s address modes, `[u, v]`.
    fn modes(self, k: usize) -> [SamplerAddressMode; 2] {
        [self.u, self.v].map(|mask| {
            if Self::holds(mask, k) {
                SamplerAddressMode::ClampToEdge
            } else {
                SamplerAddressMode::Repeat
            }
        })
    }
}

/// One cloud's sprites and its material's draw.
#[derive(Debug, Clone)]
pub struct ParticleBatch {
    /// The material's stage program and textures.
    pub material: StageMaterial,
    /// Its slots' address modes.
    pub clamp: SlotClamp,
    /// The framebuffer equation; `None` draws unblended.
    pub blend: Option<Blend>,
    /// Whether the material writes depth.
    pub depth_write: bool,
    /// Whether it is depth tested (`LESS_OR_EQUAL`); `false`
    /// draws over the world (`D3DRS_ZENABLE FALSE`, GWToolbox's quest line
    /// with `occlude_behind_terrain` off). Every client material: `true`.
    pub depth_test: bool,
    /// The material's alpha test.
    pub alpha_test: Option<AlphaTest>,
    /// The queue band.
    pub band: DrawBand,
    /// The particles.
    pub sprites: Vec<Sprite>,
    /// Ready-placed world triangles (a lightning's ribbons), drawn after the
    /// sprites in order.
    pub triangles: Vec<ParticleVertex>,
    /// (OURS): the scene parts whose light it stands in: it is drawn before
    /// the first of them, if that is earlier than after its band. `None`: in
    /// none.
    pub under: Option<Arc<[super::PartId]>>,
}

/// One ready-placed vertex.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticleVertex {
    /// World position.
    pub position: [f32; 3],
    /// RGBA.
    pub colour: [u8; 4],
    /// Texcoord.
    pub uv: [f32; 2],
}

/// A pipeline's state: the blend and the depth write.
/// The blend, the depth write and the depth test; and whether it
/// is a soft weather pipeline ([`soft`]).
type PipelineKey = (Option<Blend>, bool, bool, bool);

/// The pipeline of `batch` where it is not a soft one.
const fn kind_of(batch: &ParticleBatch) -> PipelineKey {
    (batch.blend, batch.depth_write, batch.depth_test, false)
}

/// One prepared draw: its band, pipeline, set, stage record and vertex run.
#[derive(Debug, Clone)]
struct Prepared {
    band: DrawBand,
    /// [`ParticleBatch::under`].
    under: Option<Arc<[super::PartId]>>,
    /// A blend that writes no depth: after the OIT composite while the frame
    /// has the pair (`Splice::late`).
    late: bool,
    /// A soft weather draw ([`soft`]): its pipeline is the soft
    /// layout's, and it binds the soft depth's set 1.
    soft: bool,
    /// Drawn in Day and Night's glow too ([`crate::glow::gives_light`]).
    glows: bool,
    key: PipelineKey,
    pipeline: Arc<GraphicsPipeline>,
    set: Arc<DescriptorSet>,
    record: [u32; RECORD_WORDS],
    /// `particle.frag`'s `cut_fog`.
    cut_fog: [f32; 4],
    first: u32,
    count: u32,
}

impl Prepared {
    /// Whether `next` draws with this draw's band, pipeline, set, stage
    /// record and fog words and starts where this one ends.
    fn continued_by(&self, next: &Self) -> bool {
        self.band == next.band
            && self.under == next.under
            && self.late == next.late
            && self.soft == next.soft
            && self.glows == next.glows
            && Arc::ptr_eq(&self.pipeline, &next.pipeline)
            && Arc::ptr_eq(&self.set, &next.set)
            && self.record == next.record
            && self.cut_fog.map(f32::to_bits) == next.cut_fog.map(f32::to_bits)
            && self.first.checked_add(self.count) == Some(next.first)
    }
}

/// A batch in view, before the order: its band and mean depth, and its run of
/// the sprites' [`far_first`] keys (empty for one drawn as given).
struct Listed {
    index: usize,
    band: DrawBand,
    depth: f32,
    keys: std::ops::Range<usize>,
}

/// The records being written, first to last.
struct Records<'a> {
    left: std::slice::IterMut<'a, Record>,
    written: u32,
}

impl Records<'_> {
    fn push(&mut self, record: Record) {
        if let Some(place) = self.left.next() {
            *place = record;
            self.written = self.written.saturating_add(1);
        }
    }
}

/// The stage record's words (`StageProgram::words`).
const RECORD_WORDS: usize = 12;

/// One material's resolved draw state in [`ParticlePass::prepare`].
struct Resolved {
    material: StageMaterial,
    clamp: SlotClamp,
    key: PipelineKey,
    set: Arc<DescriptorSet>,
    pipeline: Arc<GraphicsPipeline>,
    record: [u32; RECORD_WORDS],
}

/// One particle pipeline: `key`'s blend and depth write over `stages`.
fn particle_pipeline(
    device: &RenderDevice,
    subpass: &Subpass,
    stages: [PipelineShaderStageCreateInfo; 2],
    layout: &Arc<PipelineLayout>,
    (blend, depth_write, depth_test, _): PipelineKey,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    GraphicsPipeline::new(
        Arc::clone(device.device()),
        crate::pipeline_cache::of(device.device()),
        GraphicsPipelineCreateInfo {
            stages: stages.into_iter().collect(),
            vertex_input_state: Some(vertex_input_state()),
            input_assembly_state: Some(InputAssemblyState::default()),
            viewport_state: Some(ViewportState::default()),
            rasterization_state: Some(RasterizationState {
                cull_mode: CullMode::None,
                ..Default::default()
            }),
            multisample_state: Some(crate::antialias::multisample(subpass, false)),
            depth_stencil_state: Some(DepthStencilState {
                depth: Some(DepthState {
                    write_enable: depth_write,
                    compare_op: if depth_test {
                        CompareOp::LessOrEqual
                    } else {
                        CompareOp::Always
                    },
                }),
                ..Default::default()
            }),
            // One factor pair for all four channels (`draw_state::Blend`).
            color_blend_state: Some(crate::glow::colour_blend(
                subpass,
                &ColorBlendAttachmentState {
                    blend: blend.map(|blend| AttachmentBlend {
                        src_color_blend_factor: factor(blend.src),
                        dst_color_blend_factor: factor(blend.dst),
                        color_blend_op: BlendOp::Add,
                        src_alpha_blend_factor: factor(blend.src),
                        dst_alpha_blend_factor: factor(blend.dst),
                        alpha_blend_op: BlendOp::Add,
                    }),
                    ..Default::default()
                },
            )),
            dynamic_state: [DynamicState::Viewport].into_iter().collect(),
            subpass: Some(subpass.clone().into()),
            ..GraphicsPipelineCreateInfo::layout(Arc::clone(layout))
        },
    )
    .map_err(RenderError::vulkan("create a particle pipeline"))
}

/// What a prepare depends on beside the batches: the camera's matrix and
/// eye, `soft_on` and `atlas_generation`.
type PreparedFor = ([u32; 16], [u32; 3], bool, u64);

/// The particle pipelines and this frame's batches.
#[derive(Debug)]
pub struct ParticlePass {
    device: RenderDevice,
    subpass: Subpass,
    layout: Arc<PipelineLayout>,
    stages: [PipelineShaderStageCreateInfo; 2],
    pipelines: crate::lazy_pipelines::LazyPipelines<PipelineKey>,
    /// The kinds a load builds ahead ([`ParticlePass::set_kinds`]).
    kinds: Vec<PipelineKey>,
    /// `stages` in a glow that lights the world, whose pass is another
    /// ([`crate::glow::lit_subpass`]), and its pipelines.
    glow_stages: [PipelineShaderStageCreateInfo; 2],
    glow_pipelines: crate::lazy_pipelines::LazyPipelines<PipelineKey>,
    sets: HashMap<([Option<AtlasId>; MAX_TSS_STAGES], SlotClamp), Arc<DescriptorSet>>,
    /// `MeshPass::particle_generation` when `sets` was built;
    /// a replaced atlas or fog volume drops them at the next prepare.
    atlas_generation: u64,
    /// The samplers by `[u, v]` clamp and whether they read level 0 alone,
    /// built on first use; a slot that wraps and reads its chain takes the
    /// mesh pass's sampler.
    samplers: HashMap<([bool; 2], bool), Arc<Sampler>>,
    clamp: StageClamp,
    /// The agents' batches, then the map props' ([`ParticlePass::batch`]).
    batches: Vec<ParticleBatch>,
    props: Vec<ParticleBatch>,
    /// OURS: the weather's batches, after the props', their
    /// sprites drawn in the order given (unsorted, as GWToolbox draws its
    /// weather): [`ParticlePass::set_weather_batches`].
    weather: Vec<ParticleBatch>,
    /// Which of `weather` are soft ([`ParticlePass::set_weather_soft`]).
    weather_soft: Vec<bool>,
    /// The soft pipelines' stages and layout ([`soft`]).
    soft_stages: [PipelineShaderStageCreateInfo; 2],
    soft_layout: Arc<PipelineLayout>,
    /// The soft depth's sets, kept across frames; and whether this
    /// record has a soft depth ([`ParticlePass::set_soft_depth`]).
    soft_sets: Option<soft::SoftSets>,
    soft_on: bool,
    /// The last prepare's draws and the vertex buffer they read.
    frame: Vec<Prepared>,
    /// What `frame` was prepared for ahead of its record
    /// ([`ParticlePass::prepare_glow`]): that record takes it as it is.
    ahead: Option<PreparedFor>,
    vertices: Option<Subbuffer<[u8]>>,
    /// Where each prepare writes its records: an arena comes back once every
    /// frame that draws from it has ended and let go of its slice.
    /// In a mutex for [`Sync`] alone: only a prepare, which has it to itself,
    /// takes from it.
    records: Mutex<SubbufferAllocator<crate::device_memory::DeviceMemoryAllocator>>,
    /// Batches the last prepare could not draw (no texture view).
    refused: usize,
}

impl ParticlePass {
    /// Builds the layout for `subpass`; pipelines are built per blend on
    /// first use.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a shader or layout failure.
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        let vk = device.device();
        let vertex = crate::shaders::shader!(vk, "particle.vert")?;
        let fragment = crate::shaders::shader!(vk, "particle.frag")?;
        let soft_fragment = crate::shaders::shader!(vk, "particle_soft.frag")?;
        let glow_fragment = crate::shaders::shader!(vk, "particle_glow.frag")?;
        let stages = [
            PipelineShaderStageCreateInfo::new(vertex.clone()),
            PipelineShaderStageCreateInfo::new(fragment),
        ];
        let glow_stages = [
            PipelineShaderStageCreateInfo::new(vertex.clone()),
            PipelineShaderStageCreateInfo::new(glow_fragment),
        ];
        let soft_stages = [
            PipelineShaderStageCreateInfo::new(vertex),
            PipelineShaderStageCreateInfo::new(soft_fragment),
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the particle pipeline layout",
                "create the particle pipeline layout",
            ],
        )?;
        let soft_layout = soft::layout(device, &layout, &soft_stages)?;
        Ok(Self {
            device: device.clone(),
            subpass: subpass.clone(),
            layout,
            stages,
            pipelines: crate::lazy_pipelines::LazyPipelines::named("particles"),
            kinds: Vec::new(),
            glow_stages,
            glow_pipelines: crate::lazy_pipelines::LazyPipelines::named("glowing particles"),
            sets: HashMap::new(),
            atlas_generation: 0,
            samplers: HashMap::new(),
            clamp: StageClamp::from_env(),
            batches: Vec::new(),
            props: Vec::new(),
            weather: Vec::new(),
            weather_soft: Vec::new(),
            soft_stages,
            soft_layout,
            soft_sets: None,
            soft_on: false,
            frame: Vec::new(),
            ahead: None,
            vertices: None,
            records: Mutex::new(SubbufferAllocator::new(
                device.sized_memory_allocator(),
                SubbufferAllocatorCreateInfo {
                    arena_size: RECORDS_ARENA_BYTES,
                    buffer_usage: BufferUsage::VERTEX_BUFFER,
                    memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                        | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                    ..Default::default()
                },
            )),
            refused: 0,
        })
    }

    /// Replaces the batches the next records draw.
    pub fn set_batches(&mut self, batches: Vec<ParticleBatch>) {
        self.batches = batches;
        self.ahead = None;
    }

    /// Replaces the map props' batches the next records draw.
    pub fn set_prop_batches(&mut self, batches: Vec<ParticleBatch>) {
        self.props = batches;
        self.ahead = None;
    }

    /// The props' batches, taken back (empty after), for the feed to
    /// refill without allocating their lists again.
    pub fn take_prop_batches(&mut self) -> Vec<ParticleBatch> {
        std::mem::take(&mut self.props)
    }

    /// Replaces the weather's batches the next records draw.
    /// Their sprites are drawn in the order given, never painter-sorted (a
    /// rain field is thousands of thin sprites; GWToolbox draws it
    /// unsorted). Empty (the default): nothing is drawn or written for them.
    pub fn set_weather_batches(&mut self, batches: Vec<ParticleBatch>) {
        self.weather = batches;
        self.weather_soft.clear();
        self.ahead = None;
    }

    /// Which of the weather's batches are soft, one flag per batch in
    /// [`ParticlePass::set_weather_batches`]' order (a missing flag: hard).
    /// A soft batch fades where it meets the scene while the record has a
    /// soft depth (`ParticlePass::set_soft_depth`); otherwise it draws as
    /// a hard one.
    pub fn set_weather_soft(&mut self, soft: Vec<bool>) {
        self.weather_soft = soft;
        self.ahead = None;
    }

    /// The depth the next records' soft weather batches read (`None`:
    /// they draw hard). The host hands it around its main record only.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the block cannot be written or a set built.
    pub(crate) fn set_soft_depth(&mut self, depth: Option<&SoftDepth>) -> Result<(), RenderError> {
        self.soft_on = depth.is_some();
        if let Some(depth) = depth {
            self.soft_sets = Some(soft::SoftSets::update(
                self.soft_sets.as_ref(),
                &self.device,
                &self.soft_layout,
                depth,
            )?);
        }
        Ok(())
    }

    /// Whether any weather batch asks to be soft (the host then
    /// finds the frame's depth for it).
    pub(crate) fn wants_soft_depth(&self) -> bool {
        self.weather_soft.iter().any(|&soft| soft)
    }

    /// Batches the last record could not draw.
    #[must_use]
    pub const fn refused(&self) -> usize {
        self.refused
    }

    /// The kinds of particles to come, as `batches` that need hold none.
    fn set_kinds<'a>(&mut self, batches: impl Iterator<Item = &'a ParticleBatch>) {
        self.kinds = batches.map(kind_of).collect();
        let mut seen = std::collections::HashSet::new();
        self.kinds.retain(|&kind| seen.insert(kind));
    }

    /// Builds now the pipelines of the kinds to come, so that no record does;
    /// returns how many kinds there are.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if one cannot be built.
    pub(super) fn prepare_pipelines(&self) -> Result<usize, RenderError> {
        crate::mesh::registry::build_side_by_side(&self.kinds, |&kind| {
            self.pipeline(kind, BuildSite::Load).map(drop)
        })?;
        Ok(self.kinds.len())
    }

    /// [`ParticlePass::prepare_pipelines`] on workers, for a window: a batch
    /// waits for its own.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if one cannot be asked for.
    pub(super) fn queue_pipelines(&self) -> Result<usize, RenderError> {
        for &kind in &self.kinds {
            let _ = self.pipeline(kind, BuildSite::Record)?;
        }
        Ok(self.kinds.len())
    }

    /// [`ParticlePass::prepare_pipelines`] of those that glow, for a glow that
    /// lights the world, whose pass is `subpass`, asked for at `site`: at a
    /// record those it draws too. Returns also whether workers still build
    /// some.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if one cannot be built.
    pub(super) fn prepare_glow_pipelines(
        &self,
        subpass: &Subpass,
        site: BuildSite,
    ) -> Result<(usize, bool), RenderError> {
        let glows = |agents| {
            move |&(blend, writes, tests, _): &PipelineKey| {
                tests && crate::glow::gives_light(blend, !writes, agents)
            }
        };
        let mut glowing: Vec<PipelineKey> =
            self.kinds.iter().copied().filter(glows(false)).collect();
        if site != BuildSite::Load {
            glowing.extend(self.batches.iter().map(kind_of).filter(glows(true)));
            glowing.extend(self.props.iter().map(kind_of).filter(glows(false)));
        }
        let mut seen = std::collections::HashSet::new();
        glowing.retain(|&kind| seen.insert(kind));
        let waits = crate::mesh::registry::ask_all(&glowing, site, |kind| {
            let held = self.glow_pipeline(*kind, subpass, site)?;
            Ok(held.is_none() && self.glow_pipelines.builds(kind))
        })?;
        Ok((glowing.len(), waits))
    }

    /// [`ParticlePass::pipeline`] in a glow that lights the world, whose pass
    /// is `subpass`.
    fn glow_pipeline(
        &self,
        key: PipelineKey,
        subpass: &Subpass,
        site: BuildSite,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        if let Some(pipeline) = self.glow_pipelines.get(&key) {
            return Ok(Some(pipeline));
        }
        let (device, subpass, stages, layout) = (
            self.device.clone(),
            subpass.clone(),
            self.glow_stages.clone(),
            Arc::clone(&self.layout),
        );
        self.glow_pipelines.get_or_build(
            key,
            (self.device.mesh_pipelines_shared(), site),
            Box::new(move || particle_pipeline(&device, &subpass, stages, &layout, key)),
        )
    }

    /// `key`'s pipeline, asked for at `site`; `None` while a worker builds it
    /// ([`ParticlePass::set_async_pipelines`]): the batch waits.
    fn pipeline(
        &self,
        key: PipelineKey,
        site: BuildSite,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        // A built one first: the build closure below clones the stages (and
        // their specialisation maps), asked once per batch per frame.
        if let Some(pipeline) = self.pipelines.get(&key) {
            return Ok(Some(pipeline));
        }
        let (stages, layout) = if key.3 {
            (&self.soft_stages, &self.soft_layout)
        } else {
            (&self.stages, &self.layout)
        };
        let (device, subpass, stages, layout) = (
            self.device.clone(),
            self.subpass.clone(),
            stages.clone(),
            Arc::clone(layout),
        );
        self.pipelines.get_or_build(
            key,
            (self.device.mesh_pipelines_shared(), site),
            Box::new(move || particle_pipeline(&device, &subpass, stages, &layout, key)),
        )
    }

    /// Builds a record's missing pipelines on a worker, the batch waiting
    /// (the window).
    pub(crate) const fn set_async_pipelines(&mut self, on: bool) {
        self.pipelines.set_background(on);
        self.glow_pipelines.set_background(on);
    }

    /// Draws into `subpass` (another sample count, `crate::antialias`) from
    /// here on: its pipelines are built again on first use.
    pub(crate) fn set_subpass(&mut self, subpass: &Subpass) {
        self.subpass = subpass.clone();
        self.pipelines = self.pipelines.emptied();
        self.glow_pipelines = self.glow_pipelines.emptied();
        self.frame.clear();
        self.ahead = None;
    }

    /// `material`'s stage record over the textures `mesh` has views for.
    fn stage_words(&self, mesh: &MeshPass, material: &StageMaterial) -> [u32; RECORD_WORDS] {
        let present = material
            .textures
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.and_then(|atlas| mesh.atlas_view(atlas)).is_some())
            .fold(0_u8, |bits, (k, _)| {
                bits | u32::try_from(k)
                    .ok()
                    .and_then(|k| 1_u8.checked_shl(k))
                    .unwrap_or(0)
            });
        material
            .program
            .words(present, material.tfactor, self.clamp)
    }

    /// The set binding `textures`' views (an empty slot repeats the first
    /// view: its present bit is off, so it is never sampled); `None` when no
    /// slot resolves.
    fn set(
        &mut self,
        mesh: &MeshPass,
        textures: [Option<AtlasId>; MAX_TSS_STAGES],
        clamp: SlotClamp,
    ) -> Result<Option<Arc<DescriptorSet>>, RenderError> {
        if let Some(set) = self.sets.get(&(textures, clamp)) {
            return Ok(Some(Arc::clone(set)));
        }
        let mut views = Vec::with_capacity(textures.len());
        for (k, slot) in textures.iter().enumerate() {
            let Some((view, wrap)) = slot.and_then(|atlas| mesh.atlas_view(atlas)) else {
                views.push(None);
                continue;
            };
            let modes = clamp.modes(k);
            let one_level = SlotClamp::holds(clamp.one_level, k);
            let sampler = if modes == [SamplerAddressMode::Repeat; 2] && !one_level {
                Arc::clone(wrap)
            } else {
                let clamps = modes.map(|m| m == SamplerAddressMode::ClampToEdge);
                let key = (clamps, one_level);
                if let Some(sampler) = self.samplers.get(&key) {
                    Arc::clone(sampler)
                } else {
                    let sampler = if one_level {
                        crate::texture::top_level_sampler(&self.device, modes)?
                    } else {
                        crate::texture::linear_addressed_sampler(&self.device, modes)?
                    };
                    self.samplers.insert(key, Arc::clone(&sampler));
                    sampler
                }
            };
            views.push(Some((view, sampler)));
        }
        let Some((first, sampler)) = views.iter().flatten().next().cloned() else {
            return Ok(None);
        };
        let set_layout = self
            .layout
            .set_layouts()
            .first()
            .ok_or(RenderError::Vulkan {
                context: "find the particle descriptor set layout",
                source: "the particle pipeline declares no set 0".into(),
            })?;
        let set = DescriptorSet::new(
            self.device.descriptor_set_allocator(),
            Arc::clone(set_layout),
            [
                WriteDescriptorSet::image_view_sampler_array(
                    0,
                    0,
                    views.iter().map(|view| {
                        let (view, sampler) = match view {
                            Some((view, sampler)) => (*view, sampler),
                            None => (first, &sampler),
                        };
                        (Arc::clone(view), Arc::clone(sampler))
                    }),
                ),
                mesh.camera_descriptor(CAMERA_BINDING),
                mesh.air_volume_descriptor(AIR_VOLUME_BINDING),
            ],
            [],
        )
        .map_err(RenderError::vulkan("create a particle descriptor set"))?;
        self.sets.insert((textures, clamp), Arc::clone(&set));
        Ok(Some(set))
    }

    /// Places every batch's sprites against `camera` into one vertex buffer
    /// and readies each batch's pipeline and set; call before
    /// [`ParticlePass::splices`].
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pipeline, set or buffer failure.
    pub(crate) fn prepare(&mut self, mesh: &MeshPass, camera: &Camera) -> Result<(), RenderError> {
        let ahead = self.ahead.take();
        if ahead.is_some_and(|ahead| ahead == self.prepared_for(mesh, camera)) {
            return Ok(());
        }
        if self.atlas_generation != mesh.particle_generation() {
            self.atlas_generation = mesh.particle_generation();
            self.sets.clear();
        }
        // The batches are read while `self` builds sets and pipelines; taken
        // out rather than cloned per batch (the clones of every sprite
        // list were most of this pass at map 287493).
        let (batches, props, weather) = (
            std::mem::take(&mut self.batches),
            std::mem::take(&mut self.props),
            std::mem::take(&mut self.weather),
        );
        let prepared = self.prepare_from(mesh, camera, (&batches, &props, &weather));
        (self.batches, self.props, self.weather) = (batches, props, weather);
        prepared
    }

    /// The [`PreparedFor`] of a prepare now.
    fn prepared_for(&self, mesh: &MeshPass, camera: &Camera) -> PreparedFor {
        (
            camera.to_col_major_array().map(f32::to_bits),
            camera.eye().map(f32::to_bits),
            self.soft_on,
            mesh.particle_generation(),
        )
    }

    /// Prepares the record that follows, from `camera` and with a soft depth
    /// or not as `soft` says, ahead of it for the glow
    /// ([`ParticlePass::record_glow`]). Returns whether anything glows.
    ///
    /// # Errors
    ///
    /// As [`ParticlePass::prepare`].
    pub(super) fn prepare_glow(
        &mut self,
        mesh: &MeshPass,
        camera: &Camera,
        soft: bool,
    ) -> Result<bool, RenderError> {
        self.ahead = None;
        self.soft_on = soft;
        self.prepare(mesh, camera)?;
        self.ahead = Some(self.prepared_for(mesh, camera));
        Ok(self.frame.iter().any(|draw| draw.glows))
    }

    /// The prepared draws that glow, over `extent` pixels of the glow's pass:
    /// with `lit` that subpass, by the pipelines' twins for it.
    pub(super) fn record_glow(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        camera: &Camera,
        lit: Option<&Subpass>,
    ) -> Result<(), RenderError> {
        let Some(vertices) = self.vertices.as_ref() else {
            return Ok(());
        };
        let view = (([0.0; 2], extent), camera.to_col_major_array());
        if let Some(subpass) = lit {
            let mut draws = Vec::new();
            for draw in self.frame.iter().filter(|draw| draw.glows) {
                // Still building on a worker: it waits a frame or two.
                if let Some(pipeline) = self.glow_pipeline(draw.key, subpass, BuildSite::Record)? {
                    draws.push(Prepared {
                        pipeline,
                        ..draw.clone()
                    });
                }
            }
            return self.record(builder, view, vertices, &draws, None);
        }
        self.frame
            .chunk_by(|a, b| a.glows == b.glows)
            .filter(|run| run.first().is_some_and(|draw| draw.glows))
            .try_for_each(|run| self.record(builder, view, vertices, run, None))
    }

    /// [`ParticlePass::prepare`] over the agents' `batches`, the props', then
    /// the weather's (drawn unsorted).
    #[allow(clippy::too_many_lines, reason = "one prepare pass over every emitter")]
    fn prepare_from(
        &mut self,
        mesh: &MeshPass,
        camera: &Camera,
        (batches, props, weather): (&[ParticleBatch], &[ParticleBatch], &[ParticleBatch]),
    ) -> Result<(), RenderError> {
        self.frame.clear();
        self.vertices = None;
        self.refused = 0;
        let rows = camera.view_rows();
        let eye = camera.eye();
        // The corners face `right` and `up` in `particle.vert` (the camera
        // uniform's rows, written for this camera: `MeshPass::record`).
        let [_, _, forward] = rows.map(|[x, y, z, _]| [x, y, z]);
        let depth = |p: [f32; 3]| dot(forward, sub(p, eye));
        // Batch `index` of the agents', then the props', then the weather's.
        let unsorted_from = batches.len().saturating_add(props.len());
        let batch_at = |index: usize| match index.checked_sub(batches.len()) {
            None => batches.get(index),
            Some(prop) => match prop.checked_sub(props.len()) {
                None => props.get(prop),
                Some(at) => weather.get(at),
            },
        };
        // A batch wholly outside the view writes no vertex (the
        // rain scatter's emitters were all built every frame, ~0.6-1.2 ms at
        // map 287493). Conservative: every corner lies within
        // [`SPRITE_REACH`] sizes of its centre.
        let view_proj = camera.to_col_major_array();
        // The batches in view and how many records they hold. Their depths are
        // taken once: the mean and, for a blended one the painter sorts, its
        // sprites as [`far_first`] keys.
        let mut records = 0_usize;
        let mut keys: Vec<u64> = Vec::new();
        let mut order: Vec<Listed> =
            Vec::with_capacity(unsorted_from.saturating_add(weather.len()));
        for (index, batch) in batches.iter().chain(props).chain(weather).enumerate() {
            if batch_bounds(batch)
                .is_none_or(|(lo, hi)| super::record::outside_frustum(&view_proj, lo, hi))
            {
                continue;
            }
            let from = keys.len();
            let depths = batch.sprites.iter().map(|sprite| depth(sprite.centre));
            let sum: f32 = if batch.blend.is_some() && index < unsorted_from {
                keys.reserve(batch.sprites.len());
                depths
                    .enumerate()
                    .map(|(at, depth)| {
                        keys.push(far_first(depth, at));
                        depth
                    })
                    .sum()
            } else {
                depths.sum()
            };
            #[expect(clippy::cast_precision_loss, reason = "a particle count")]
            let count = batch.sprites.len().max(1) as f32;
            records = records
                .saturating_add(batch.sprites.len())
                .saturating_add(batch.triangles.as_chunks::<3>().0.len());
            order.push(Listed {
                index,
                band: batch.band,
                depth: sum / count,
                keys: from..keys.len(),
            });
        }
        // Band order, then far to near inside a painter-sorted band.
        order.sort_by(|a, b| {
            a.band.cmp(&b.band).then_with(|| {
                if a.band.sorted_by_distance() {
                    b.depth.total_cmp(&a.depth)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
        });
        if records == 0 {
            return Ok(());
        }
        // The records go straight into the memory the draws read, each written
        // once, in order, and never read back (it may be write-combined). A
        // batch left out below leaves the end unwritten, which no draw reads.
        let size = u64::try_from(records)
            .unwrap_or(u64::MAX)
            .saturating_mul(u64::from(RECORD_STRIDE));
        let vertices = self
            .records
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .allocate_slice::<u8>(size)
            .map_err(RenderError::vulkan("allocate the particle records"))?;
        let mut mapped = vertices
            .write()
            .map_err(RenderError::vulkan("write the particle records"))?;
        let mut out = Records {
            left: mapped.as_chunks_mut().0.as_chunks_mut().0.iter_mut(),
            written: 0,
        };
        // The previous drawn batch's material and what it resolved to: a run
        // of batches with one material (map 287493: 1145 batches, 485 draws)
        // asks the set and pipeline maps and the stage words once.
        let mut last: Option<Resolved> = None;
        for Listed {
            index, keys: own, ..
        } in order
        {
            let Some(batch) = batch_at(index) else {
                continue;
            };
            // A weather batch marked soft, blended, while the record
            // has a soft depth.
            let soft = self.soft_on
                && batch.blend.is_some_and(|blend| !blend.is_identity())
                && index
                    .checked_sub(unsorted_from)
                    .is_some_and(|at| self.weather_soft.get(at).copied().unwrap_or(false));
            let key = (batch.blend, batch.depth_write, batch.depth_test, soft);
            let resolved = match last.take() {
                Some(held)
                    if held.material == batch.material
                        && held.clamp == batch.clamp
                        && held.key == key =>
                {
                    held
                }
                _ => {
                    let Some(set) = self.set(mesh, batch.material.textures, batch.clamp)? else {
                        self.refused = self.refused.saturating_add(1);
                        continue;
                    };
                    // Still building on a worker: this batch waits a frame or two.
                    let Some(pipeline) = self.pipeline(key, BuildSite::Record)? else {
                        continue;
                    };
                    Resolved {
                        material: batch.material,
                        clamp: batch.clamp,
                        key,
                        set,
                        pipeline,
                        record: self.stage_words(mesh, &batch.material),
                    }
                }
            };
            let first = out.written;
            if batch.blend.is_some() && index < unsorted_from {
                let own = keys.get_mut(own).unwrap_or_default();
                own.sort_unstable();
                for sprite in own
                    .iter()
                    .filter_map(|&key| batch.sprites.get(sorted_index(key)))
                {
                    out.push(sprite_record(sprite));
                }
            } else {
                for sprite in &batch.sprites {
                    out.push(sprite_record(sprite));
                }
            }
            // A run's vertices past its last whole triangle were drawn by
            // no triangle (a draw of `count` vertices) and are left out.
            for triangle in batch.triangles.as_chunks::<3>().0 {
                out.push(placed_record(triangle));
            }
            let count = out.written.saturating_sub(first);
            let (mode, reference) = batch.alpha_test.map_or((0.0, 0.0), |test| {
                (if test.greater_equal { 1.0 } else { -1.0 }, test.reference)
            });
            let prepared = Prepared {
                band: batch.band,
                under: batch.under.clone(),
                late: batch.blend.is_some_and(|blend| !blend.is_identity()) && !batch.depth_write,
                soft,
                glows: batch.depth_test
                    && index < unsorted_from
                    && crate::glow::gives_light(
                        batch.blend,
                        !batch.depth_write,
                        index < batches.len(),
                    ),
                key,
                pipeline: Arc::clone(&resolved.pipeline),
                set: Arc::clone(&resolved.set),
                record: resolved.record,
                cut_fog: [
                    mode,
                    reference,
                    FogTarget::for_blend(batch.blend).shader_word(),
                    // 2 on a batch after the air fog's apply, which fogs
                    // itself (`particle.vert`).
                    if fogs_itself(batch.band) { 2.0 } else { 0.0 },
                ],
                first,
                count,
            };
            // A batch drawn with the previous one's state, right after it in
            // the buffer and in the order, extends its draw: the same
            // triangles in the same order, one draw (thousands of scattered
            // rain emitters share two materials; each draw is a bind and a
            // tracked command, map 287493).
            match self.frame.last_mut() {
                Some(previous) if previous.continued_by(&prepared) => {
                    previous.count = previous.count.saturating_add(prepared.count);
                }
                _ => self.frame.push(prepared),
            }
            last = Some(resolved);
        }
        drop(mapped);
        self.vertices = (!self.frame.is_empty()).then_some(vertices);
        Ok(())
    }

    /// One splice per run of a band's prepared draws that are late or not
    /// ([`Splice::late`]), recorded right after that band's scene draws, under
    /// `camera` over an `extent` viewport at `origin` (the mesh pass's: a UI
    /// slot's corner; at the target's corner,
    /// a doll's sprites would draw off the doll, onto the window's title bar).
    /// `light` is where the first of a run's [`ParticleBatch::under`] is
    /// drawn, if one is: the run goes before it instead when that is earlier.
    pub(crate) fn splices<'a>(
        &'a self,
        camera: &'a Camera,
        (origin, extent): ([f32; 2], [u32; 2]),
        light: &dyn Fn(&[super::PartId]) -> Option<QueueAt>,
    ) -> Vec<Splice<'a>> {
        let Some(vertices) = self.vertices.as_ref() else {
            return Vec::new();
        };
        let view_proj = camera.to_col_major_array();
        let mut out = Vec::new();
        let mut rest = self.frame.as_slice();
        while let Some(head) = rest.first() {
            let (band, late, soft) = (head.band, head.late, head.soft);
            let under = &head.under;
            let run = rest
                .iter()
                .take_while(|draw| {
                    (draw.band, draw.late, draw.soft) == (band, late, soft) && draw.under == *under
                })
                .count();
            let (here, after) = rest.split_at(run);
            rest = after;
            let next = band
                .get()
                .checked_add(1)
                .and_then(DrawBand::new)
                .unwrap_or(band);
            let next = QueueAt {
                band: next,
                rank: 0,
            };
            // A light before the air fog is left: the run fogs itself after.
            let next = under
                .as_deref()
                .and_then(light)
                .filter(|at| fogs_itself(at.band) == fogs_itself(band))
                .map_or(next, |at| at.min(next));
            // A soft run binds the soft depth's set 1: the prepass's
            // with no phase to ask, else the one the phase says was written.
            let set1 = move |copied: bool| {
                self.soft_sets
                    .as_ref()
                    .filter(|_| soft)
                    .map(|sets| sets.set(copied))
            };
            let record = move |builder: &mut _| {
                self.record(
                    builder,
                    ((origin, extent), view_proj),
                    vertices,
                    here,
                    set1(false),
                )
            };
            let splice = if late {
                Splice::late(next.band, record)
            } else {
                Splice::new(next.band, record)
            }
            .with_rank(next.rank);
            if soft {
                // Tracked: its depth was written this frame, which an
                // untracked secondary may not read (`crate::untracked` I4).
                out.push(splice.with_phase(move |builder, phase| {
                    let copied = phase.scene_depth_copied();
                    self.record(
                        builder,
                        ((origin, extent), view_proj),
                        vertices,
                        here,
                        set1(copied),
                    )
                }));
                continue;
            }
            // While the frame has a phase to execute it in, the run goes into
            // an untracked secondary (`crate::untracked`): vulkano tracked
            // each draw's set and resolved it again in `build()` (map 287493's
            // scattered rain: ~1500 draws, `build()` ~150 ms of the frame).
            out.push(splice.with_untracked(move |builder, phase| {
                self.record_untracked(
                    builder,
                    phase,
                    ((origin, extent), view_proj),
                    vertices,
                    here,
                )
            }));
        }
        out
    }

    /// `draws` over `vertices`; with `soft` under the soft layout,
    /// that set 1 bound beside each draw's set 0.
    fn record<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        (extent, view_proj): (([f32; 2], [u32; 2]), [f32; 16]),
        vertices: &Subbuffer<[u8]>,
        draws: &[Prepared],
        soft: Option<&Arc<DescriptorSet>>,
    ) -> Result<(), RenderError> {
        let layout = if soft.is_some() {
            &self.soft_layout
        } else {
            &self.layout
        };
        builder
            .set_viewport(0, [viewport(extent)?].into_iter().collect())
            .map_err(RenderError::vulkan("set the particle viewport"))?
            .bind_vertex_buffers(0, vertices.clone())
            .map_err(RenderError::vulkan("bind the particle vertices"))?;
        for draw in draws {
            let push = push_words(view_proj, draw);
            let mut sets = vec![Arc::clone(&draw.set)];
            sets.extend(soft.cloned());
            builder
                .bind_pipeline_graphics(Arc::clone(&draw.pipeline))
                .map_err(RenderError::vulkan("bind a particle pipeline"))?
                .bind_descriptor_sets(PipelineBindPoint::Graphics, Arc::clone(layout), 0, sets)
                .map_err(RenderError::vulkan("bind a particle descriptor set"))?
                .push_constants(Arc::clone(layout), 0, push)
                .map_err(RenderError::vulkan("push the particle constants"))?;
            // SAFETY: records `first..first + count` were written to the
            // buffer bound above for this draw, and the pipeline reads only
            // binding 0, per instance at `RECORD_STRIDE`; the shader reads
            // its record and the camera uniform only.
            unsafe { builder.draw(RECORD_VERTICES, draw.count, 0, draw.first) }
                .map_err(RenderError::vulkan("record a particle draw"))?;
        }
        Ok(())
    }
}

impl ParticlePass {
    /// [`ParticlePass::record`]'s draws into an untracked secondary that
    /// `phase` executes. The draws read load-time textures, the camera
    /// uniform, the froxel fog's volume (`crate::untracked` I4) and this
    /// frame's host-written vertex buffer.
    fn record_untracked(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        phase: &mut dyn crate::oit::OitPhase,
        (extent, view_proj): (([f32; 2], [u32; 2]), [f32; 16]),
        vertices: &Subbuffer<[u8]>,
        draws: &[Prepared],
    ) -> Result<(), RenderError> {
        let mut out = crate::untracked::Recorder::new(
            &self.device,
            phase.untracked_subpass(),
            viewport(extent)?,
        )?;
        for draw in draws {
            let push = push_words(view_proj, draw);
            out.draw_vertices(&crate::untracked::VerticesDraw {
                pipeline: &draw.pipeline,
                layout: &self.layout,
                set: &draw.set,
                vertices,
                first: draw.first,
                count: draw.count,
                instance_vertices: RECORD_VERTICES,
                push: &push,
            })?;
        }
        if out.draws() > 0 {
            phase.execute_untracked(builder, out.finish()?)?;
        }
        Ok(())
    }
}

/// A draw's push block: the view-projection, the stage record, `cut_fog`.
fn push_words(view_proj: [f32; 16], draw: &Prepared) -> [u32; PUSH_WORDS] {
    let mut push = [0_u32; PUSH_WORDS];
    for (word, value) in push.iter_mut().zip(
        view_proj
            .iter()
            .map(|f| f.to_bits())
            .chain(draw.record.iter().copied())
            .chain(draw.cut_fog.iter().map(|f| f.to_bits())),
    ) {
        *word = value;
    }
    push
}

impl super::Scene {
    /// Replaces the particle batches the next records draw (every cloud's
    /// sprites this frame).
    pub fn set_particles(&mut self, batches: Vec<ParticleBatch>) {
        self.particles.set_batches(batches);
    }

    /// Replaces the map props' particle and lightning batches the next
    /// records draw, beside [`Self::set_particles`]' agents'.
    pub fn set_prop_particles(&mut self, batches: Vec<ParticleBatch>) {
        self.particles.set_prop_batches(batches);
    }

    /// The batches `Scene::set_prop_particles` last handed over,
    /// taken back for reuse; the scene holds none until the next set.
    pub fn take_prop_particles(&mut self) -> Vec<ParticleBatch> {
        self.particles.take_prop_batches()
    }

    /// Names the kinds of particles that will come, by batches that need hold
    /// none: [`Self::prepare_pipelines`] builds their pipelines.
    pub fn set_particle_kinds<'a>(&mut self, batches: impl Iterator<Item = &'a ParticleBatch>) {
        self.particles.set_kinds(batches);
    }

    /// Replaces the weather's particle batches (rain, snow,
    /// splashes, settled flakes) the next records draw, beside the agents'
    /// and the props', unsorted ([`ParticlePass::set_weather_batches`]).
    ///
    /// `soft` marks the batches that fade where they meet the scene
    /// (one flag per batch; [`ParticlePass::set_weather_soft`]).
    pub fn set_weather_particles(&mut self, batches: Vec<ParticleBatch>, soft: Vec<bool>) {
        self.particles.set_weather_batches(batches);
        self.particles.set_weather_soft(soft);
    }

    /// The frame's depth for the soft weather batches, handed by the
    /// host around its main record (`None` after it).
    ///
    /// # Errors
    ///
    /// As [`ParticlePass::set_soft_depth`].
    pub(crate) fn set_soft_depth(&mut self, depth: Option<&SoftDepth>) -> Result<(), RenderError> {
        self.particles.set_soft_depth(depth)
    }

    /// Whether a soft weather batch is set ([`Self::set_soft_depth`]
    /// is then worth a depth).
    pub(crate) fn wants_soft_depth(&self) -> bool {
        self.particles.wants_soft_depth()
    }
}

/// The push block: the view-projection's 16 floats, the stage record, then
/// `cut_fog` (128 bytes, Vulkan's guaranteed minimum).
const PUSH_WORDS: usize = 16 + RECORD_WORDS + 4;

/// The mesh pass's camera uniform in the particle set (`particle.vert`).
const CAMERA_BINDING: u32 = 1;
/// The froxel fog's volume in the same set.
const AIR_VOLUME_BINDING: u32 = 2;

/// `sprite`'s record: its centre, size, UVs and corner rule (`particle.vert`
/// places the corners).
fn sprite_record(sprite: &Sprite) -> Record {
    let [x, y, z] = sprite.centre;
    let [[u0, v0], [u1, v1], [u2, v2], [u3, v3]] = sprite.uvs;
    let shape = match sprite.shape {
        SpriteShape::Billboard => SHAPE_BILLBOARD,
        SpriteShape::Ground(step) => SHAPE_GROUND | u32::from(step) << 8,
        SpriteShape::Triangle => SHAPE_TRIANGLE,
        SpriteShape::Streak(_) => SHAPE_STREAK,
    };
    let [ax, ay, az] = match sprite.shape {
        SpriteShape::Streak(axis) => axis,
        _ => [0.0; 3],
    };
    record(
        [
            x,
            y,
            z,
            sprite.size,
            u0,
            v0,
            u1,
            v1,
            u2,
            v2,
            u3,
            v3,
            ax,
            ay,
            az,
        ],
        shape,
        [sprite.colour, [0; 4], [0; 4]],
    )
}

/// A ready-placed triangle's record: each corner's position and UV, and its
/// colour.
fn placed_record(triangle: &[ParticleVertex; 3]) -> Record {
    let corner = |vertex: &ParticleVertex| {
        let ([px, py, pz], [tu, tv]) = (vertex.position, vertex.uv);
        [px, py, pz, tu, tv]
    };
    let [first, second, third] = triangle.each_ref().map(corner);
    let ([a0, a1, a2, a3, a4], [b0, b1, b2, b3, b4], [c0, c1, c2, c3, c4]) = (first, second, third);
    record(
        [a0, a1, a2, a3, a4, b0, b1, b2, b3, b4, c0, c1, c2, c3, c4],
        SHAPE_PLACED,
        triangle.each_ref().map(|vertex| vertex.colour),
    )
}

/// The words in the order `vertex_input_state` names them.
fn record(floats: [f32; 15], shape: u32, [c0, c1, c2]: [[u8; 4]; 3]) -> Record {
    let [
        f0,
        f1,
        f2,
        f3,
        f4,
        f5,
        f6,
        f7,
        f8,
        f9,
        f10,
        f11,
        f12,
        f13,
        f14,
    ] = floats.map(f32::to_le_bytes);
    let shape = shape.to_le_bytes();
    [
        f0, f1, f2, f3, f4, f5, f6, f7, f8, f9, f10, f11, f12, f13, f14, shape, c0, c1, c2,
    ]
}

/// A sprite's farthest corner from its centre, in sizes: the triangle's apex
/// (the client's triangle output's, 1.5); the billboard's reach 0.71, the ground's 0.5.
const SPRITE_REACH: f32 = 1.5;

/// The box every vertex of `batch` lies in (its sprites' centres widened by
/// [`SPRITE_REACH`] sizes, its triangles), `None` for an empty batch.
fn batch_bounds(batch: &ParticleBatch) -> Option<([f32; 3], [f32; 3])> {
    let sprites = batch.sprites.iter().map(|s| {
        let r = match s.shape {
            // A streak reaches its axis's end plus half its width.
            SpriteShape::Streak([x, y, z]) => {
                z.mul_add(z, x.mul_add(x, y * y)).sqrt() + 0.5 * s.size.abs()
            }
            _ => SPRITE_REACH * s.size.abs(),
        };
        (s.centre.map(|v| v - r), s.centre.map(|v| v + r))
    });
    let triangles = batch.triangles.iter().map(|v| (v.position, v.position));
    sprites.chain(triangles).reduce(|(lo, hi), (a, b)| {
        (
            [lo[0].min(a[0]), lo[1].min(a[1]), lo[2].min(a[2])],
            [hi[0].max(b[0]), hi[1].max(b[1]), hi[2].max(b[2])],
        )
    })
}

/// The key of the sprite `at` this `depth`: ascending keys run far to near
/// ([`f32::total_cmp`]'s order), equal depths in the cloud's own order. One
/// integer, so a sort compares it in one step.
fn far_first(depth: f32, at: usize) -> u64 {
    let bits = depth.to_bits();
    // `total_cmp`'s order as an unsigned number: a negative's bits turned
    // over, a positive's above them.
    let near_first = if bits >> 31 == 0 {
        bits | 1 << 31
    } else {
        !bits
    };
    u64::from(!near_first) << 32 | u64::from(u32::try_from(at).unwrap_or(u32::MAX))
}

/// The index in a [`far_first`] key.
fn sorted_index(key: u64) -> usize {
    usize::try_from(key & u64::from(u32::MAX)).unwrap_or(usize::MAX)
}

/// This crate's blend factor to vulkano's (as `mesh::pipeline`).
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

/// An `extent` viewport at `origin` (framebuffer pixels).
fn viewport((origin, extent): ([f32; 2], [u32; 2])) -> Result<Viewport, RenderError> {
    let side = |value: u32| {
        u16::try_from(value)
            .map(f32::from)
            .map_err(|_| RenderError::Vulkan {
                context: "narrow the particle viewport extent",
                source: format!("extent {value} exceeds any supported viewport dimension").into(),
            })
    };
    let [width, height] = extent;
    Ok(Viewport {
        offset: origin,
        extent: [side(width)?, side(height)?],
        depth_range: 0.0..=1.0,
    })
}

/// One record per instance ([`RECORD_STRIDE`]): floats @0..60, the shape
/// word @60, three RGBA8 colours @64.
fn vertex_input_state() -> VertexInputState {
    let attribute = |location: u32, format: Format, offset: u32| {
        (
            location,
            VertexInputAttributeDescription {
                binding: 0,
                format,
                offset,
                ..Default::default()
            },
        )
    };
    VertexInputState::new()
        .binding(
            0,
            VertexInputBindingDescription {
                stride: RECORD_STRIDE,
                input_rate: VertexInputRate::Instance { divisor: 1 },
                ..Default::default()
            },
        )
        .attributes([
            attribute(0, Format::R32G32B32A32_SFLOAT, 0),
            attribute(1, Format::R32G32B32A32_SFLOAT, 16),
            attribute(2, Format::R32G32B32A32_SFLOAT, 32),
            attribute(3, Format::R32G32B32_SFLOAT, 48),
            attribute(4, Format::R32_UINT, SHAPE_OFFSET),
            attribute(5, Format::R8G8B8A8_UNORM, COLOUR_OFFSET),
            attribute(6, Format::R8G8B8A8_UNORM, COLOUR_OFFSET + 4),
            attribute(7, Format::R8G8B8A8_UNORM, COLOUR_OFFSET + 8),
        ])
}

#[cfg(test)]
mod tests;
