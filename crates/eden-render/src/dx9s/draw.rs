//! A translated pass drawn: `dx9s_record.vert` (or the pass's authored
//! vertex program, `super::vs`) and the translated fragment module, both in
//! the record form ([`super::record`]), over a mesh the mesh pass uploaded.

//!
//! The pipeline is the mesh pass's own (`GpuMesh::pipeline_with`: the same
//! vertex input, blend, depth and cull) running this pair of stages under
//! the one record layout (`records::Records`):
//!
//! * set 0 — binding 0 the light rig, binding 2 the camera;
//! * set 1 — binding 0 the transform palette (the frame's posed and skinned
//!   draws' windows, else one unused row), the sun shadow, the frame's
//!   `grTexTrans` blocks, the map's lamps and the splice's draw records;
//! * set 2 — the pass table (each pass's constants, sampler elements and
//!   vertex block) and the texture / sampler registries, one set per
//!   texture array (a post pass's arrays are its own).
//!
//! Each draw is drawn at its record (`firstInstance`), no push constants;
//! a splice's draws are recorded as indirect runs (`Dx9sPass::record_runs`).
//! The classic form (a per-pass set 2,
//! push constants) is gone.
//!
//! Textures are the mesh pass's atlases ([`AtlasId`]). Each sampler takes
//! the pass's own states ([`SamplerState`]), the client's forced anisotropy
//! included (resolved by the caller). The alpha test
//! and fog are baked into the module ([`super::Epilogue`]); a module whose
//! epilogue is not the pass state's is refused. The fog reads
//! [`Dx9sPass::set_fog`]'s haze.
//!
//! A `dcl_cube` sampler binds [`Dx9sMaterial::cubes`]' cube, else the
//! client's failed-load placeholder (`super::cube`). Not drawn yet (refused,
//! [`DrawError`]): volume samplers.
//!
//! Eden-original plumbing; the anisotropy rule is the client's (above).

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    command_buffer::{
        AutoCommandBufferBuilder, DrawIndexedIndirectCommand, PrimaryAutoCommandBuffer,
    },
    descriptor_set::{
        DescriptorSet, WriteDescriptorSet,
        layout::{DescriptorSetLayout, DescriptorSetLayoutBinding, DescriptorType},
    },
    image::{
        sampler::{
            Filter as VkFilter, LOD_CLAMP_NONE, Sampler, SamplerAddressMode, SamplerCreateInfo,
            SamplerMipmapMode,
        },
        view::ImageView,
    },
    pipeline::{
        GraphicsPipeline, PipelineBindPoint, PipelineLayout, graphics::viewport::Viewport,
        layout::PipelineDescriptorSetLayoutCreateInfo,
    },
    render_pass::Subpass,
    shader::{EntryPoint, ShaderStages},
};

use super::cube::CubeId;
use super::pass_state::{AddressMode, Filter, PassState, SamplerState};
use super::record::DrawRecord;
use super::vertex::{self, VertexUniform};
use super::{Epilogue, MAX_CONSTANTS, ModuleWords, Translated};
use crate::{
    camera::Camera,
    device::RenderDevice,
    error::RenderError,
    face_cull::FaceCull,
    light::LightRig,
    map_light::{MapLightGpu, map_light_table},
    mesh::{AtlasId, DepthRule, GpuMesh, MeshPass, PaletteWindow, Transform, palette},
    shadow::receiver::ShadowReceiver,
};

/// `dx9s.vert`'s sets 0 and 1 (`mesh.vert`'s layout).
const FRAME_SET: u32 = 0;
const PALETTE_SET: u32 = 1;
const RIG_BINDING: u32 = 0;
const CAMERA_BINDING: u32 = 2;
const PALETTE_BINDING: u32 = 0;
/// The sun shadow in [`PALETTE_SET`] (`mesh.frag`'s bindings).
const SHADOW_PARAMS_BINDING: u32 = 2;
const SHADOW_MAP_BINDING: u32 = 3;
/// The contact-shadow mask (`shadow_sample.glsl`'s map binding + 1).
const SHADOW_CONTACT_BINDING: u32 = SHADOW_MAP_BINDING + 1;
/// `dx9s.vert`'s `GAME_SURFACE_BINDING` in [`PALETTE_SET`]
/// (the block; the occlusion maps and canopies at + 1 .. + 4, the probe's
/// slot at + 5), `dx9s_surface.frag`'s too.
const SURFACE_BINDING: u32 = 11;
/// The image bindings after [`SURFACE_BINDING`]'s block.
const SURFACE_IMAGES: u32 = 5;
/// `dx9s_surface.frag`'s `GAME_POINT_LIGHT_BINDING` in [`PALETTE_SET`].
const POINT_LIGHT_BINDING: u32 = SURFACE_BINDING + SURFACE_IMAGES + 1;
const _: () = assert!(PALETTE_SET == super::AIR_VOLUME_SET);
const _: () = assert!(super::AIR_VOLUME_BINDING == POINT_LIGHT_BINDING + 1);

/// Set 1's maps are read by the translated fragment stage: the sun's shadow and
/// the screen masks ([`super::Options::ao`]), the weather's and the fires'. Every
/// set-1 layout carries them for that stage, whether or not its own fragment
/// module reads them, so the one set-1 set stays compatible with every pipeline.
pub(super) fn mask_to_fragment(info: &mut PipelineDescriptorSetLayoutCreateInfo) {
    // The rig and the camera, which the linked libraries read there.
    if let Some(layout) = info
        .set_layouts
        .get_mut(usize::try_from(FRAME_SET).unwrap_or(usize::MAX))
    {
        for at in [RIG_BINDING, CAMERA_BINDING] {
            if let Some(binding) = layout.bindings.get_mut(&at) {
                binding.stages |= ShaderStages::FRAGMENT;
            }
        }
    }
    // The weather's block and maps, for both stages,
    // whichever of them a pipeline's own modules declare (a translated
    // fragment module with `Options::surface` reads them all, `dx9s.vert`
    // the block alone).
    let Some(layout) = info
        .set_layouts
        .get_mut(usize::try_from(PALETTE_SET).unwrap_or(usize::MAX))
    else {
        return;
    };
    // The sun's shadow, for the fragment stage; its block for both.
    if let Some(block) = layout.bindings.get_mut(&SHADOW_PARAMS_BINDING) {
        block.stages |= ShaderStages::FRAGMENT;
    }
    for at in [
        SHADOW_MAP_BINDING,
        SHADOW_CONTACT_BINDING,
        SHADOW_TRANS_BINDING,
        SHADOW_TRANS_BINDING + 1,
    ] {
        layout.bindings.insert(
            at,
            DescriptorSetLayoutBinding {
                stages: ShaderStages::FRAGMENT,
                ..DescriptorSetLayoutBinding::descriptor_type(DescriptorType::CombinedImageSampler)
            },
        );
    }
    for offset in 0..=SURFACE_IMAGES {
        let ty = if offset == 0 {
            DescriptorType::UniformBuffer
        } else {
            DescriptorType::CombinedImageSampler
        };
        let binding = layout
            .bindings
            .entry(SURFACE_BINDING.saturating_add(offset))
            .or_insert_with(|| DescriptorSetLayoutBinding::descriptor_type(ty));
        binding.descriptor_count = 1;
        binding.stages |= ShaderStages::VERTEX | ShaderStages::FRAGMENT;
    }
    // The light of fires, which the same modules read.
    layout.bindings.insert(
        POINT_LIGHT_BINDING,
        DescriptorSetLayoutBinding {
            stages: ShaderStages::FRAGMENT,
            ..DescriptorSetLayoutBinding::descriptor_type(DescriptorType::UniformBuffer)
        },
    );
    // The froxel fog, which an `Options::air` module reads.
    layout.bindings.insert(
        super::AIR_VOLUME_BINDING,
        DescriptorSetLayoutBinding {
            stages: ShaderStages::FRAGMENT,
            ..DescriptorSetLayoutBinding::descriptor_type(DescriptorType::CombinedImageSampler)
        },
    );
}
/// The frame's animated `grTexTrans` blocks in [`PALETTE_SET`].
const TEX_TRANS_BINDING: u32 = SHADOW_CONTACT_BINDING + 1;
/// The transmittance map (`GAME_SHADOW_TRANS_BINDING`); its depth at + 1.
const SHADOW_TRANS_BINDING: u32 = TEX_TRANS_BINDING + 1;
/// The map's lamps (`GAME_MAP_LIGHTS_BINDING`), after the transmittance pair.
const MAP_LIGHTS_BINDING: u32 = SHADOW_TRANS_BINDING + 2;

/// A storage buffer of `vec4` rows (the palette, the texture transforms).
type Rows = Subbuffer<[[f32; 4]]>;
/// A kept splice's indirect commands ([`SpliceSlot::commands`]).
type KeptCommands = Subbuffer<[DrawIndexedIndirectCommand]>;
/// One kept run: its first draw, its sets and its `at..end` window in the
/// splice's draw order.
type KeptRun<'d, 'a> = (&'d Dx9sDraw<'a>, &'d [Arc<DescriptorSet>; 3], usize, usize);

/// `grTexTrans<0..8>`'s first two rows: one draw's block.
pub type TexTransRows = [[f32; 4]; 16];

/// `mesh.rs`'s fog off: `f = z * 0 + 1`.
const NO_FOG: [f32; 4] = [0.0, 1.0, 0.0, 0.0];

/// The constants block: `c0..c31`, one `vec4` each.
pub type Constants = [[f32; 4]; MAX_CONSTANTS as usize];

/// One translated pass, ready to prepare against a mesh.
#[derive(Debug, Clone)]
pub struct Dx9sMaterial {
    /// The fragment module ([`super::translate`]).
    pub translated: Translated,
    /// `dx9s.vert`'s block for the pass (an authored program reads its
    /// `grTexTrans` rows and uniform slots).
    pub vertex: VertexUniform,
    /// The pass's authored vertex program, translated
    /// ([`super::vs::translate_vertex`]); `None` draws `dx9s_record.vert`.
    pub authored: Option<super::vs::TranslatedVertex>,
    /// A sampler reads the scene copy (`Scene::scene_copy_atlas`, blit slot 5):
    /// drawn after the frame's OIT composite, and not at all without the pair.
    pub post: bool,
    /// `c0..c31` as the pass's named constants fill them (`def`s are baked
    /// into the module and not read from here).
    pub constants: Constants,
    /// The `c#` registers (bit `#`) that hold
    /// `grModelColor`, which [`crate::Scene::set_dx9s_model_colour`] rewrites
    /// per frame (a material's colour ramp, the sub-model's colour).
    pub model_colour: u32,
    /// What the device sets around the program.
    pub state: PassState,
    /// Sampler `s#`'s texture, by sampler number.
    pub textures: Vec<Option<AtlasId>>,
    /// Sampler `s#`'s cube ([`Dx9sPass::upload_cube`]), for a `dcl_cube`
    /// sampler; `None` there binds the client's failed-load placeholder.
    pub cubes: Vec<Option<CubeId>>,
    /// The face cull.
    pub cull: FaceCull,
    /// The depth rule.
    pub depth: DepthRule,
    /// Drawn after the air fog's apply, so its pipeline may read the froxel
    /// volume; [`crate::Scene::set_dx9s`] sets it from the part's band.
    pub air: bool,
    /// The client's pass flags: [`PASS_NO_Z_WRITE`] is applied over the part's depth
    /// rule (`Scene::set_dx9s`); the colour mask is the caller's.
    pub pass_flags: u32,
    /// The program's output alpha ([`super::caster::output_alpha`]): what
    /// the sun-shadow caster of a part drawn by this pass cuts with.
    pub output_alpha: Result<super::caster::OutputAlpha, super::caster::AlphaRefusal>,
}

/// Pass word bit: no colour write (a depth-only pass).
pub const PASS_NO_COLOUR: u32 = 0x4;
/// Pass word bit: no depth write.
pub const PASS_NO_Z_WRITE: u32 = 0x40;

/// The least alpha of a texel that counts as solid ([`Dx9sPass::solid_half`]):
/// it is blended twice there, which at this alpha cannot be seen.
const SOLID: f32 = 0.95;

/// Whether `material` blends over what is behind it and writes depth.
fn is_layer(material: &Dx9sMaterial) -> bool {
    material.depth.write
        && material
            .state
            .blend
            .is_some_and(crate::mesh::Blend::is_over)
}

/// Why a material cannot be prepared.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DrawError {
    /// A sampler the program reads has no texture, no state, or no atlas in
    /// the classic pass.
    #[error("sampler {0} has no texture or state")]
    Sampler(u16),
    /// A cube or volume sampler (`ps_2_0` `dcl_cube` / `dcl_volume`).
    #[error("sampler {0} is not 2D")]
    SamplerKind(u16),
    /// The module was translated with another alpha test or fog than the
    /// pass state asks for ([`PassState::epilogue`]).
    #[error("the module's epilogue {module:?} is not the pass state's {state:?}")]
    Epilogue {
        /// What the module bakes in.
        module: Epilogue,
        /// What the pass state asks for.
        state: Epilogue,
    },
    /// A device failure.
    #[error(transparent)]
    Render(#[from] RenderError),
}

/// One translated draw for [`Dx9sPass::record`].
#[derive(Debug, Clone, Copy)]
pub struct Dx9sDraw<'a> {
    /// The prepared pass.
    pub prepared: &'a Dx9sPrepared,
    /// The part's model matrix (read when it has no palette).
    pub transform: Transform,
    /// A posed or skinned part's palette: one world matrix per vertex group.
    pub palette: Option<PaletteWindow<'a>>,
    /// The part's flag word (`base_and_flag.w`, `GpuMesh::flag_word`):
    /// `dx9s.vert` reads bit 4, the character light.
    pub flag_word: f32,
    /// The draw takes no haze: `dx9s.vert` holds its fog factor at 1
    /// (`texture_flag.x`; `crate::Scene::set_unhazed`).
    pub unhazed: bool,
    /// The draw is recorded after the air fog's apply and
    /// fogs itself (`texture_flag.y`; `crate::world_order::fogs_itself`).
    pub air: bool,
    /// This frame's `grTexTrans` rows, replacing the pass's load-time ones
    /// ([`Dx9sPrepared::set_tex_trans`]).
    pub tex_trans: Option<&'a TexTransRows>,
    /// The map lamps the draw takes (`crate::map_light::DrawLights::pack`,
    /// [`crate::NO_LIGHTS`]: none): the point-light emit's lights, as the
    /// classic draw's `MeshDraw::lights`.
    pub lights: [u32; 4],
}

impl<'a> Dx9sDraw<'a> {
    /// An unposed, non-character draw of `prepared` at `transform`.
    #[must_use]
    pub const fn placed(prepared: &'a Dx9sPrepared, transform: Transform) -> Self {
        Self {
            prepared,
            transform,
            palette: None,
            flag_word: 1.0,
            unhazed: false,
            air: false,
            tex_trans: None,
            lights: crate::NO_LIGHTS,
        }
    }
}

/// A material prepared against one mesh: its pipeline and sets.
#[derive(Debug, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts of one draw, not a mode"
)]
pub struct Dx9sPrepared {
    pipeline: Arc<GraphicsPipeline>,
    layout: Arc<PipelineLayout>,
    /// Its row of the pass table (held while this lives), its textures in
    /// this set 2 (a registry past the array's room splits over several).
    row: Arc<super::record::RowLease>,
    array: u32,
    index_count: u32,
    /// The mesh in its page, for an indirect run.
    page: PageSlot,
    /// This part's animated `grTexTrans` rows, `None` = the pass's own.
    /// Per scene part: an instance's copy is its own.
    tex_trans: Option<TexTransRows>,
    /// A blend that writes no depth: after the OIT composite while the frame
    /// has the pair (`crate::world_order::Splice::late`).
    late: bool,
    /// An over blend that writes depth.
    layer: bool,
    /// Unblended: depth alone orders it, so a splice of such draws may be
    /// grouped by pipeline.
    opaque: bool,
    /// [`Dx9sMaterial::post`].
    post: bool,
    /// The same pass cut to its solid texels ([`Dx9sPass::solid_half`]).
    solid: Option<Box<Self>>,
}

impl Dx9sPrepared {
    /// Follows its mesh's index window ([`GpuMesh::set_index_window`]): a
    /// geoset LOD drawn from the same page.
    pub(crate) fn follow_index_window(&mut self, mesh: &GpuMesh) {
        let layout = mesh.page_layout();
        self.page.first_index = layout.first_index;
        self.index_count = mesh.caster_layout().index_count;
        if let Some(solid) = self.solid.as_deref_mut() {
            solid.follow_index_window(mesh);
        }
    }

    /// What is drawn right before it: its own solid texels
    /// ([`Dx9sPass::solid_half`]).
    pub(crate) fn solid(&self) -> Option<&Self> {
        self.solid.as_deref()
    }
}

/// A mesh's page (both buffers whole) and its place in it.
#[derive(Debug, Clone)]
struct PageSlot {
    vertices: Subbuffer<[u8]>,
    indices: Subbuffer<[u16]>,
    first_index: u32,
    base_vertex: u32,
}

impl PageSlot {
    fn of(mesh: &GpuMesh) -> Self {
        let layout = mesh.page_layout();
        Self {
            vertices: layout.vertices.clone(),
            indices: layout.indices.clone(),
            first_index: layout.first_index,
            base_vertex: layout.base_vertex,
        }
    }

    /// The page's identity: draws of one run bind the same two buffers.
    fn key(&self) -> [u64; 4] {
        [
            Arc::as_ptr(self.vertices.buffer()) as u64,
            self.vertices.offset(),
            Arc::as_ptr(self.indices.buffer()) as u64,
            self.indices.offset(),
        ]
    }
}

impl Dx9sPrepared {
    /// The same draw by `pipeline` ([`Dx9sPass::glowing`]).
    pub(crate) fn by(&self, pipeline: Arc<GraphicsPipeline>) -> Self {
        Self {
            pipeline,
            ..self.clone()
        }
    }

    /// Whether it samples the scene copy ([`Dx9sMaterial::post`]).
    #[must_use]
    pub const fn is_post(&self) -> bool {
        self.post
    }

    /// Whether this pass blends without writing depth (drawn after the OIT
    /// composite while the frame has the pair).
    #[must_use]
    pub const fn is_late(&self) -> bool {
        self.late
    }

    /// Whether this pass is an over blend that writes depth.
    #[must_use]
    pub const fn is_layer(&self) -> bool {
        self.layer
    }

    /// Whether `other` draws with the same pipeline and
    /// layout (a cached recolour is still valid for this subpass).
    #[must_use]
    pub fn same_pipeline(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.pipeline, &other.pipeline) && Arc::ptr_eq(&self.layout, &other.layout)
    }

    /// Replaces the pass's `grTexTrans` rows from the next record on
    /// (`None` restores the load-time ones).
    pub fn set_tex_trans(&mut self, rows: Option<TexTransRows>) {
        self.tex_trans = rows;
    }

    /// The rows [`Dx9sPrepared::set_tex_trans`] gave, if any.
    #[must_use]
    pub const fn tex_trans(&self) -> Option<&TexTransRows> {
        self.tex_trans.as_ref()
    }
}

/// `dx9s.vert`'s camera block (`mesh.rs` `CameraUniform`, field for field).
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct CameraBlock {
    view_proj: [f32; 16],
    fog_params: [f32; 4],
    fog_colour: [f32; 4],
    view_rows: [[f32; 4]; 3],
    /// `x`: `grTime`, seconds since the pass was made (an authored vertex
    /// program's; `dx9s.vert` declares it only for the offsets after it).
    time: [f32; 4],
    /// The air's fog for `dx9s.vert`, as
    /// `crate::mesh::CameraUniform::air` (zero: off).
    air: [[f32; 4]; 6],
    /// [`crate::fog::volume::AirVolume::at`], after them.
    air_volume: [f32; 4],
}

/// The translated modules' render-state block ([`super::record::RENDER_STATE_BINDING`]):
/// the map haze a [`crate::mesh::FogTarget::Haze`] epilogue fogs toward.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct RenderStateBlock {
    fog_colour: [f32; 4],
    /// The air fog's colour and the key light's, for a
    /// hazed epilogue's in-scatter (`air_fog.glsl` `air_light`; the air
    /// terms' `colour` and `sun`).
    air_colour: [f32; 4],
    air_sun: [f32; 4],
    /// What the haze goes over to far away ([`crate::light::far_haze`]), and
    /// the depth terms it does it by (`x`, `y` of the fog's; no fog where the
    /// haze has one colour, which leaves it exactly).
    fog_far: [f32; 4],
    fog_depth: [f32; 4],
    /// [`crate::fog::volume::AirVolume::at`].
    air_volume: [f32; 4],
}

/// The translated passes' draw: the rig, the camera, and `dx9s.vert`.
#[derive(Debug)]
pub struct Dx9sPass {
    device: RenderDevice,
    subpass: Subpass,
    rig: Subbuffer<LightRig>,
    camera: Subbuffer<CameraBlock>,
    /// One unread row, for a set 1 whose draws have no palette or transforms.
    no_rows: Rows,
    render_state: Subbuffer<RenderStateBlock>,
    /// Whether an env probe face is being recorded ([`Dx9sPass::set_faces`]).
    faces: std::sync::atomic::AtomicBool,
    /// Whether what is built now is built for a record
    /// ([`Dx9sPass::set_recording`]).
    recording: std::sync::atomic::AtomicBool,
    /// The map's lamps set 1 carries ([`Dx9sPass::set_map_lights`]).
    map_lights: Subbuffer<[MapLightGpu]>,
    /// The sun shadow set 1 carries, kept for a frame's skinned set
    /// ([`Dx9sPass::record`]).
    shadow: ShadowReceiver,
    /// Uploaded cube textures, by [`CubeId`]; `None` once released
    /// ([`Dx9sPass::release_cubes`]), an id is never used again.
    cubes: Vec<Option<Arc<ImageView>>>,
    /// [`Dx9sPass::prepare`]'s pipelines by (fragment words, mesh key).
    pipelines: Arc<std::sync::Mutex<PipelineCache>>,
    /// Keys a worker is building ([`Dx9sPass::build_later`]).
    started: Arc<std::sync::Mutex<std::collections::HashSet<CacheKey>>>,
    /// Keys whose background build failed or panicked: never started again.
    failed: Arc<std::sync::Mutex<std::collections::HashSet<CacheKey>>>,
    /// The solid half's module by the whole one's ([`Dx9sPass::solid_half`]);
    /// `None`: it has none.
    solids: std::sync::Mutex<std::collections::HashMap<ModuleWords, Option<Translated>>>,
    /// The pipelines of what glows and lights the world ([`Dx9sPass::glowing`]).
    glowing: crate::lazy_pipelines::LazyPipelines<CacheKey>,
    /// [`Dx9sPass::set_background`]; `None`: as the device says.
    background: Option<bool>,
    /// `grTime`'s origin.
    clock: std::time::Instant,
    /// `grTime` held at these seconds (a shot's `EDEN_ANIM_T`,
    /// [`Dx9sPass::hold_time`]) instead of the clock's.
    held: Option<f32>,
    /// [`Dx9sPass::freeze_time`]: `grTime` stopped at this instant.
    frozen: Option<std::time::Instant>,
    /// [`Dx9sPass::set_viewport_origin`]: a UI viewport slot's corner.
    viewport_origin: [f32; 2],
    /// [`CameraBlock::air`], written with the camera each
    /// frame ([`Dx9sPass::set_air_fog`]).
    air: [[f32; 4]; 6],
    /// The froxel volume beside it, in set 1.
    air_volume: crate::fog::volume::AirVolume,
    /// The record form (the only one).
    records: records::Records,
    /// The record-form splices' kept buffers, sets and
    /// untracked runs ([`Dx9sPass::record_runs_kept`]).
    kept: std::sync::Mutex<Kept>,
    /// Bumped when set 1's receiver or lamps change
    /// ([`Dx9sPass::set_shadow`], [`Dx9sPass::set_map_lights`]): a kept set 1
    /// built before is rebuilt.
    receiver_generation: u64,
}

/// A record-form splice's buffers and set 1,
/// kept from frame to frame and host-written each frame at the same offsets,
/// so a splice whose runs did not change executes the untracked secondary
/// it recorded last frame (`crate::untracked::Reuse`)
/// instead of recording it again: a crowd's posed parts change their
/// palettes every frame, not their commands.
#[derive(Debug, Default)]
struct SpliceSlot {
    tex_trans: Option<Subbuffer<[[f32; 4]]>>,
    records: Option<Subbuffer<[DrawRecord]>>,
    commands: Option<Subbuffer<[DrawIndexedIndirectCommand]>>,
    /// Set 1 over the two first, with the receiver generation and the
    /// palettes' buffer it was built at.
    set1: Option<(u64, Rows, Arc<DescriptorSet>)>,
}

/// The slots by the main view's splice order this frame, and the
/// runs kept.
#[derive(Debug, Default)]
struct Kept {
    slots: Vec<SpliceSlot>,
    /// The next splice's slot this frame ([`Dx9sPass::refresh_settled`]
    /// starts it at 0).
    next: usize,
    reuse: crate::untracked::Reuse,
}

/// A kept run's draw: `first`'s pipeline and page, `sets`, and
/// its slice of the slot's indirect commands.
fn kept_draw<'d>(
    first: &'d Dx9sDraw<'_>,
    sets: &'d [Arc<DescriptorSet>; 3],
    commands: Subbuffer<[DrawIndexedIndirectCommand]>,
) -> crate::untracked::IndirectDraw<'d> {
    crate::untracked::IndirectDraw {
        pipeline: &first.prepared.pipeline,
        layout: &first.prepared.layout,
        sets,
        vertices: &first.prepared.page.vertices,
        indices: &first.prepared.page.indices,
        commands,
    }
}

/// Writes `items` into `slot` from its start (a new buffer of
/// `usage`, filled with `fill`, when there is none or it is too short:
/// `true` then, the buffer's identity changed). The caller waited the frame
/// gate (`crate::untracked` I2).
fn write_kept<T: BufferContents + Copy + Send + Sync>(
    device: &RenderDevice,
    slot: &mut Option<Subbuffer<[T]>>,
    (items, fill): (&[T], T),
    usage: BufferUsage,
    what: &'static str,
) -> Result<bool, RenderError> {
    let need = items.len().max(1);
    let fits = slot
        .as_ref()
        .is_some_and(|b| usize::try_from(b.len()).is_ok_and(|len| len >= need));
    let grown = !fits;
    if grown {
        let capacity = need.next_power_of_two();
        *slot = Some(crate::host_buffer::written(
            device.memory_allocator(),
            usage,
            vec![fill; capacity],
            what,
        )?);
    }
    if let Some(buffer) = slot.as_ref()
        && !items.is_empty()
    {
        // Behind the frame gate.
        device
            .frame_gate()
            .write_prefix(buffer, items.to_vec(), what)?;
    }
    Ok(grown)
}

/// `grTime`'s wrap, seconds.
const GR_TIME_WRAP: f64 = 3600.0;

/// A draw's group key for an opaque splice: its pipeline's
/// first use among `draws` (keyed by its address, the pipeline's identity,
/// it was ordered by the address: the heap's layout, so the order and
/// coplanar pixels changed run to run). Call on the draws in order.
fn first_use<'a>(draws: &'a [Dx9sDraw<'_>]) -> impl FnMut(&(usize, [u32; 4])) -> usize + 'a {
    let mut seen: Vec<*const GraphicsPipeline> = Vec::new();
    move |&(i, _)| {
        let Some(draw) = draws.get(i) else {
            return 0;
        };
        let pipeline = Arc::as_ptr(&draw.prepared.pipeline);
        seen.iter().position(|&p| p == pipeline).unwrap_or_else(|| {
            seen.push(pipeline);
            seen.len().saturating_sub(1)
        })
    }
}

/// `grTime` in seconds: `held` when a shot holds it, else `clock`'s
/// elapsed time (up to `frozen`, if stopped); wrapped at [`GR_TIME_WRAP`].
fn gr_time(
    clock: std::time::Instant,
    held: Option<f32>,
    frozen: Option<std::time::Instant>,
) -> f64 {
    let elapsed = || {
        frozen
            .unwrap_or_else(std::time::Instant::now)
            .duration_since(clock)
            .as_secs_f64()
    };
    held.map_or_else(elapsed, f64::from) % GR_TIME_WRAP
}

/// A [`PipelineCache`] key: the fragment module, the authored vertex module
/// and the mesh key.
type CacheKey = (ModuleWords, Option<ModuleWords>, crate::mesh::PipelineKey);

/// What a [`Dx9sPass::warm`] did.
#[derive(Clone, Copy, Debug, Default)]
pub struct Warmed {
    /// For the surface twins (the weather's surfaces, the light of fires).
    pub lit: bool,
    /// The distinct pipelines asked for.
    pub asked: usize,
    /// Those that were not there.
    pub built: usize,
    /// How long the caller waited for them.
    pub building: std::time::Duration,
}

/// Built pipelines and their layouts by their key.
type PipelineCache =
    std::collections::HashMap<CacheKey, (Arc<GraphicsPipeline>, Arc<PipelineLayout>)>;

/// `material`'s pipeline over `mesh` in `subpass`: its translated module
/// with `vertex` (`dx9s_record.vert`; or its authored program)
/// under the one record layout.
fn build_pipeline(
    device: &RenderDevice,
    subpass: &Subpass,
    mesh: &GpuMesh,
    (material, (vertex, layout)): (&Dx9sMaterial, (&EntryPoint, &Arc<PipelineLayout>)),
) -> Result<(Arc<GraphicsPipeline>, Arc<PipelineLayout>), RenderError> {
    let state = pipeline_state(material);
    let fragment = material.translated.entry_point(device)?;
    let authored = material
        .authored
        .as_ref()
        .map(|program| program.entry_point(device))
        .transpose()?;
    let vertex = authored.as_ref().unwrap_or(vertex);
    let pipeline = mesh.pipeline_with(device, subpass, [vertex, &fragment], layout, state)?;
    Ok((pipeline, Arc::clone(layout)))
}

/// The draw state in `material`'s pipeline.
const fn pipeline_state(
    material: &Dx9sMaterial,
) -> (Option<crate::Blend>, DepthRule, FaceCull, bool) {
    (
        material.state.blend,
        material.depth,
        material.cull,
        material.air,
    )
}

/// `material`'s [`PipelineCache`] key over `mesh`.
fn cache_key(mesh: &GpuMesh, material: &Dx9sMaterial) -> CacheKey {
    (
        material.translated.module().clone(),
        material.authored.as_ref().map(|v| v.module().clone()),
        mesh.pipeline_key_with(pipeline_state(material)),
    )
}

impl Dx9sPass {
    /// The pass for `subpass` (with a depth attachment) under `rig`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a module or allocation failure.
    #[allow(
        clippy::large_types_passed_by_value,
        reason = "the rig is written by value into its uniform buffer"
    )]
    pub fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        rig: LightRig,
    ) -> Result<Self, RenderError> {
        let camera = CameraBlock {
            view_proj: [0.0; 16],
            fog_params: NO_FOG,
            fog_colour: [0.0; 4],
            view_rows: [[0.0; 4]; 3],
            time: [0.0; 4],
            air: [[0.0; 4]; 6],
            air_volume: [0.0; 4],
        };
        let no_rows = crate::host_buffer::written(
            device.memory_allocator(),
            BufferUsage::STORAGE_BUFFER,
            [[0.0_f32; 4]],
            "allocate the dx9s empty row",
        )?;
        let shadow = ShadowReceiver::placeholder(device)?;
        let map_lights = map_light_table(device, &[])?;
        let placeholder_cube = super::cube::upload(
            device,
            super::cube::PLACEHOLDER_SIDE,
            super::cube::PLACEHOLDER_SIDE,
            &super::cube::placeholder_faces(),
        )?;
        let rig = crate::host_buffer::written_one(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            rig,
            "allocate the dx9s rig",
        )?;
        let camera = crate::host_buffer::written_one(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            camera,
            "allocate the dx9s camera",
        )?;
        let records = records::Records::new(device, (&rig, &camera), &placeholder_cube)?;
        Ok(Self {
            device: device.clone(),
            subpass: subpass.clone(),
            faces: std::sync::atomic::AtomicBool::new(false),
            recording: std::sync::atomic::AtomicBool::new(false),
            map_lights,
            shadow,
            cubes: Vec::new(),
            pipelines: Arc::new(std::sync::Mutex::new(PipelineCache::new())),
            started: Arc::default(),
            failed: Arc::default(),
            solids: std::sync::Mutex::default(),
            glowing: crate::lazy_pipelines::LazyPipelines::named("glowing dx9s"),
            background: None,
            clock: std::time::Instant::now(),
            held: None,
            frozen: None,
            viewport_origin: [0.0, 0.0],
            air: [[0.0; 4]; 6],
            air_volume: device.no_air_volume()?,
            records,
            kept: std::sync::Mutex::default(),
            receiver_generation: 0,
            rig,
            camera,
            no_rows,
            render_state: crate::host_buffer::written_one(
                device.memory_allocator(),
                BufferUsage::UNIFORM_BUFFER,
                RenderStateBlock {
                    fog_colour: [0.0; 4],
                    air_colour: [0.0; 4],
                    air_sun: [0.0; 4],
                    fog_far: [0.0; 4],
                    fog_depth: NO_FOG,
                    air_volume: [0.0; 4],
                },
                "allocate the dx9s render state",
            )?,
        })
    }

    /// Replaces the light rig, as [`crate::mesh::MeshPass::set_rig`] does for
    /// the classic pass (every prepared set already points at this buffer).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the uniform buffer cannot be written.
    pub fn set_rig(&mut self, rig: LightRig) -> Result<(), RenderError> {
        // A frame in flight may still read it (`frame_gate`;
        // Deferred past it).
        self.device
            .frame_gate()
            .write_value(&self.rig, rig, "write the dx9s rig")
    }

    /// Binds a sun shadow map to every translated draw, as
    /// [`crate::mesh::MeshPass::set_shadow`] does for the classic pass.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the set cannot be created.
    pub fn set_shadow(&mut self, shadow: &ShadowReceiver) -> Result<(), RenderError> {
        self.shadow = shadow.clone();
        self.receiver_generation = self.receiver_generation.wrapping_add(1);
        Ok(())
    }

    /// Whether the draws recorded from now on go into one
    /// of the env probe's faces: they bind set 1 over the faces' receiver
    /// (the placeholder cube in the probe's slot), the main view's the real
    /// probe. Set around the faces' record (`Scene::record_probe_face`).
    pub(crate) fn set_faces(&self, on: bool) {
        self.faces.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Counts the pipelines built from now on as a record's
    /// ([`crate::PipelineStats::in_record`]), or again as a load's: where a part
    /// is handed over, no record waits.
    pub(crate) fn set_recording(&self, on: bool) {
        self.recording
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// The receiver set 1 is built over for the draws being recorded.
    fn receiver(&self) -> ShadowReceiver {
        if self.faces.load(std::sync::atomic::Ordering::Relaxed) {
            ShadowReceiver {
                lights: self.shadow.lights.faces(),
                ..self.shadow.for_faces()
            }
        } else {
            self.shadow.clone()
        }
    }

    /// Uploads the map's lamps, as [`crate::mesh::MeshPass::set_map_lights`]
    /// does for the classic pass: each draw's [`Dx9sDraw::lights`] indexes
    /// them.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the table or the set cannot be built.
    pub fn set_map_lights(&mut self, lights: &[MapLightGpu]) -> Result<(), RenderError> {
        self.map_lights = map_light_table(&self.device, lights)?;
        self.receiver_generation = self.receiver_generation.wrapping_add(1);
        Ok(())
    }

    /// Uploads a cube texture (six `R8G8B8A8` faces, +X -X +Y -Y +Z -Z) for
    /// `dcl_cube` samplers ([`Dx9sMaterial::cubes`]).
    ///
    /// # Errors
    ///
    /// As `cube::upload`.
    pub fn upload_cube(
        &mut self,
        width: u32,
        height: u32,
        faces: &[Vec<u8>],
    ) -> Result<CubeId, RenderError> {
        let view = super::cube::upload(&self.device, width, height, faces)?;
        self.cubes.push(Some(view));
        Ok(CubeId(self.cubes.len().saturating_sub(1)))
    }

    /// Releases `cubes` (no part names them any more): each image goes once
    /// the frame in flight has finished, and its element of `textureCube[]`
    /// is the next new cube's. A released cube's id names the placeholder.
    pub(crate) fn release_cubes(&mut self, cubes: impl IntoIterator<Item = CubeId>) {
        let released: Vec<Arc<ImageView>> = cubes
            .into_iter()
            .filter_map(|id| self.cubes.get_mut(id.0)?.take())
            .collect();
        if !released.is_empty() {
            self.records.forget_cubes(&released);
            self.device.frame_gate().retire(released);
        }
    }

    /// Every cube held ([`Dx9sPass::release_cubes`]).
    pub(crate) fn held_cubes(&self) -> Vec<CubeId> {
        (0..)
            .zip(&self.cubes)
            .filter(|(_, cube)| cube.is_some())
            .map(|(at, _)| CubeId(at))
            .collect()
    }

    /// The record form's arrays let go of the atlases `atlases` released or
    /// replaced.
    pub(crate) fn follow_atlases(&self, atlases: &MeshPass) {
        self.records.refresh_settled(atlases);
    }

    /// `id`'s view, while it is held (tests).
    #[cfg(test)]
    pub(crate) fn cube_view(&self, id: CubeId) -> Option<&Arc<ImageView>> {
        self.cubes.get(id.0)?.as_ref()
    }

    /// The light rig the translated draws take ([`Dx9sPass::set_rig`]).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the uniform buffer cannot be read.
    pub fn rig(&self) -> Result<LightRig, RenderError> {
        Ok(*self
            .rig
            .read()
            .map_err(RenderError::vulkan("read the dx9s rig"))?)
    }

    /// The next frames' air fog for the draws that fog
    /// themselves (`crate::fog::FogPass::air_terms`); `None` is off.
    /// `volume`: the froxel volume they read instead while there is one.
    pub(crate) fn set_air_fog(
        &mut self,
        air: Option<[[f32; 4]; 6]>,
        volume: Option<crate::fog::volume::AirVolume>,
    ) -> Result<(), RenderError> {
        self.air = air.unwrap_or([[0.0; 4]; 6]);
        let volume = match volume {
            Some(volume) => volume,
            None => self.device.no_air_volume()?,
        };
        if !Arc::ptr_eq(&volume.view, &self.air_volume.view) {
            self.receiver_generation = self.receiver_generation.wrapping_add(1);
        }
        self.air_volume = volume;
        Ok(())
    }

    /// Sets the map's haze, as [`crate::mesh::MeshPass::set_fog`] does for
    /// the classic pass — **hand both the same pair and colour**: `fog_params`
    /// drives `dx9s.vert`'s fog factor (`[0, 1, 0, 0]` = none), `fog_colour`
    /// is what a haze-target epilogue fogs toward.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a uniform buffer cannot be written.
    pub fn set_fog(
        &mut self,
        fog_params: [f32; 4],
        fog_colour: [f32; 4],
    ) -> Result<(), RenderError> {
        // A frame in flight may still read it (`frame_gate`;
        // Deferred past it).
        let gate = self.device.frame_gate();
        gate.write_with(&self.camera, "write the dx9s camera", move |held| {
            held.fog_params = fog_params;
        })?;
        let [r, g, b] = crate::light::far_haze(fog_colour);
        let depth = if fog_colour[3] > 0.0 {
            fog_params
        } else {
            NO_FOG
        };
        gate.write_with(
            &self.render_state,
            "write the dx9s render state",
            move |held| {
                held.fog_colour = fog_colour;
                held.fog_far = [r, g, b, 0.0];
                held.fog_depth = depth;
            },
        )
    }

    /// `material` prepared against `mesh`, its textures resolved in
    /// `atlases` (the classic pass that uploaded them).
    ///
    /// # Errors
    ///
    /// A [`DrawError`]: a refusal, or a device failure.
    pub fn prepare(
        &self,
        atlases: &MeshPass,
        mesh: &GpuMesh,
        material: &Dx9sMaterial,
    ) -> Result<Dx9sPrepared, DrawError> {
        let solid = self
            .solid_half(mesh, material)
            .map(|solid| self.prepare_one(atlases, mesh, &solid).map(Box::new))
            .transpose()?;
        Ok(Dx9sPrepared {
            solid,
            ..self.prepare_one(atlases, mesh, material)?
        })
    }

    /// `material` cut to its solid texels ([`SOLID`]), when it blends over
    /// what is behind it and writes depth; drawn before it. OURS: the client
    /// draws such a piece once, in triangle order. Where a banner folds over
    /// itself, the soft edge of the front fold then writes its depth over
    /// what is behind the banner, and the back fold is missing there. Its
    /// solid texels first, the back fold shows through that edge.
    /// Not for the scattered plants, thousands of leaves that do not fold.
    fn solid_half(&self, mesh: &GpuMesh, material: &Dx9sMaterial) -> Option<Dx9sMaterial> {
        let ordered = material.depth.test
            && material.depth.func == crate::mesh::DepthFunc::LessOrEqual
            && material.pass_flags & PASS_NO_COLOUR == 0;
        if !ordered || material.post || mesh.is_scattered() || !is_layer(material) {
            return None;
        }
        let reference = match material.state.alpha_test {
            None => SOLID,
            Some(test) if test.greater_equal => test.reference.max(SOLID),
            Some(_) => return None,
        };
        let test = crate::mesh::AlphaTest {
            greater_equal: true,
            reference,
        };
        // Translated once per module: this is asked every frame.
        let translated = self
            .solids
            .lock()
            .ok()?
            .entry(material.translated.module().clone())
            .or_insert_with(|| {
                material
                    .translated
                    .with_alpha_test(test)
                    .inspect_err(|error| tracing::warn!(%error, "dx9s: no solid half"))
                    .ok()
            })
            .clone()?;
        let mut solid = Dx9sMaterial {
            translated,
            ..material.clone()
        };
        solid.state.alpha_test = Some(test);
        Some(solid)
    }

    /// [`Self::prepare`] for one draw.
    fn prepare_one(
        &self,
        atlases: &MeshPass,
        mesh: &GpuMesh,
        material: &Dx9sMaterial,
    ) -> Result<Dx9sPrepared, DrawError> {
        let (module, state) = (material.translated.epilogue(), material.state.epilogue());
        if module != state {
            return Err(DrawError::Epilogue { module, state });
        }
        let (pipeline, layout) = self.pipeline(mesh, material)?;
        let late = material
            .state
            .blend
            .is_some_and(|blend| !blend.is_identity())
            && !material.depth.write;
        let layer = is_layer(material);
        let opaque = material
            .state
            .blend
            .is_none_or(crate::mesh::Blend::is_identity);
        let (row, array) = self
            .records
            .pass_row(&self.device, (atlases, &self.cubes), material)?;
        Ok(Dx9sPrepared {
            pipeline,
            layout,
            row,
            array,
            index_count: mesh.caster_layout().index_count,
            page: PageSlot::of(mesh),
            tex_trans: None,
            late,
            layer,
            opaque,
            post: material.post,
            solid: None,
        })
    }

    /// Builds every pipeline `asks` (meshes and the materials
    /// [`Dx9sPass::prepare`] will take over them) needs and nobody has
    /// built, side by side (`registry::build_side_by_side`): one at a time,
    /// map 289616's 35 distinct keys took 10 s of its load at ~0.3 s each.
    /// Returns what was asked for and built.
    ///
    /// # Errors
    ///
    /// The first failed build's; the others still finish, and a failed key
    /// is left unbuilt for `prepare` to try again.
    pub fn warm(&self, asks: &[(&GpuMesh, &Dx9sMaterial)]) -> Result<Warmed, RenderError> {
        let solids: Vec<(&GpuMesh, Dx9sMaterial)> = asks
            .iter()
            .filter_map(|&(mesh, material)| Some((mesh, self.solid_half(mesh, material)?)))
            .collect();
        let mut seen = std::collections::HashSet::new();
        let todo: Vec<(&GpuMesh, &Dx9sMaterial)> = {
            let built = self.cache()?;
            asks.iter()
                .copied()
                .chain(solids.iter().map(|(mesh, material)| (*mesh, material)))
                .filter(|&(mesh, material)| {
                    let key = cache_key(mesh, material);
                    let held = built.contains_key(&key);
                    seen.insert(key) && !held
                })
                .collect()
        };
        let began = std::time::Instant::now();
        crate::mesh::registry::build_side_by_side(&todo, |&(mesh, material)| {
            self.pipeline(mesh, material).map(drop)
        })?;
        Ok(Warmed {
            lit: self.surfaces_on(),
            asked: seen.len(),
            built: todo.len(),
            building: began.elapsed(),
        })
    }

    /// The pipeline cache, locked.
    fn cache(&self) -> Result<std::sync::MutexGuard<'_, PipelineCache>, RenderError> {
        self.pipelines.lock().map_err(|_| RenderError::Vulkan {
            context: "take the dx9s pipeline cache",
            source: "the lock is poisoned".into(),
        })
    }

    /// `material`'s pipeline over `mesh` and its derived layout, built once
    /// per (fragment module, mesh pipeline key): a build costs the driver
    /// ~0.2 s, and map 214476's 217 translated parts took 45 s building one
    /// each. Built outside the lock, so [`Dx9sPass::warm`]'s threads build
    /// side by side.
    fn pipeline(
        &self,
        mesh: &GpuMesh,
        material: &Dx9sMaterial,
    ) -> Result<(Arc<GraphicsPipeline>, Arc<PipelineLayout>), RenderError> {
        let key = cache_key(mesh, material);
        if let Some(held) = self.cache()?.get(&key) {
            return Ok(held.clone());
        }
        let began = std::time::Instant::now();
        let built = build_pipeline(
            &self.device,
            &self.subpass,
            mesh,
            (material, (&self.records.vertex, &self.records.layout)),
        )?;
        let site = if self.recording.load(std::sync::atomic::Ordering::Relaxed) {
            crate::mesh::registry::BuildSite::Record
        } else {
            crate::mesh::registry::BuildSite::Load
        };
        self.device
            .mesh_pipelines()
            .note_build_by(site, began.elapsed(), "dx9s");
        Ok(self.cache()?.entry(key).or_insert(built).clone())
    }

    /// Builds a record's or a spawn's missing pipelines on a worker
    /// ([`Dx9sPass::build_later`]) rather than on the render thread: the
    /// window (an agent's spawn built its DX9S pipelines
    /// inline).
    pub const fn set_background(&mut self, on: bool) {
        self.background = Some(on);
        self.glowing.set_background(on);
    }

    /// Draws into `subpass` (another sample count, `crate::antialias`) from
    /// here on: its pipelines are built again on first use (a build still
    /// running lands in the old cache).
    pub(crate) fn set_subpass(&mut self, subpass: &Subpass) {
        self.subpass = subpass.clone();
        self.pipelines = Arc::default();
        self.started = Arc::default();
        self.failed = Arc::default();
        self.glowing = self.glowing.emptied();
    }

    /// The pipeline that draws `material` over `mesh` in `subpass`, that of a
    /// glow that lights the world ([`crate::glow::lit_subpass`]), asked for at
    /// `site`; `None` while a worker builds it: the draw waits.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if it cannot be built.
    pub(crate) fn glowing(
        &self,
        (mesh, material): (&GpuMesh, &Dx9sMaterial),
        subpass: &Subpass,
        site: crate::mesh::registry::BuildSite,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        let key = cache_key(mesh, material);
        if let Some(pipeline) = self.glowing.get(&key) {
            return Ok(Some(pipeline));
        }
        let (device, subpass) = (self.device.clone(), subpass.clone());
        let (mesh, material) = (mesh.clone(), material.clone());
        let vertex = self.records.vertex.clone();
        let layout = Arc::clone(&self.records.layout);
        let build = move || {
            let translated = material
                .translated
                .with_glow()
                .map_err(RenderError::vulkan("translate a program that glows"))?;
            let material = Dx9sMaterial {
                translated,
                ..material
            };
            build_pipeline(&device, &subpass, &mesh, (&material, (&vertex, &layout)))
                .map(|(pipeline, _)| pipeline)
        };
        let builds = self.device.mesh_pipelines_shared();
        self.glowing
            .get_or_build(key, (builds, site), Box::new(build))
    }

    /// Whether a worker still builds what [`Self::glowing`] was asked for.
    pub(crate) fn builds_glowing(&self, (mesh, material): (&GpuMesh, &Dx9sMaterial)) -> bool {
        self.glowing.builds(&cache_key(mesh, material))
    }

    /// Whether the receiver the pass binds has the weather's surfaces or the
    /// light of fires on ([`Dx9sPass::set_shadow`]): one module takes both.
    #[must_use]
    pub(crate) const fn surfaces_on(&self) -> bool {
        self.shadow.surfaces_on() || self.shadow.lights.on
    }

    /// Whether [`Dx9sPass::set_background`] is on; unset, whether the device
    /// builds every record's miss on a worker (`MeshPipelines::records_off_thread`).
    #[must_use]
    pub fn background(&self) -> bool {
        self.background
            .unwrap_or_else(|| self.device.mesh_pipelines().records_off_thread())
    }

    /// Whether `material`'s pipeline over `mesh` is built (a
    /// [`Dx9sPass::prepare`] then builds nothing).
    #[must_use]
    pub fn is_ready(&self, mesh: &GpuMesh, material: &Dx9sMaterial) -> bool {
        let solid = self.solid_half(mesh, material);
        self.cache().is_ok_and(|cache| {
            let mut both = std::iter::once(material).chain(&solid);
            both.all(|material| cache.contains_key(&cache_key(mesh, material)))
        })
    }

    /// Whether a worker's build of `material`'s pipelines over `mesh` failed:
    /// it is not built again ([`Dx9sPass::build_later`]).
    pub(crate) fn failed(&self, mesh: &GpuMesh, material: &Dx9sMaterial) -> bool {
        let solid = self.solid_half(mesh, material);
        self.failed.lock().is_ok_and(|failed| {
            let mut both = std::iter::once(material).chain(&solid);
            both.any(|m| failed.contains(&cache_key(mesh, m)))
        })
    }

    /// Whether any worker's build failed ([`Dx9sPass::failed`]).
    pub(crate) fn any_failed(&self) -> bool {
        self.failed.lock().is_ok_and(|failed| !failed.is_empty())
    }

    /// A count that moves with every build that ends, failed ones too: while
    /// it stands still, no part that waits can go on.
    pub(crate) fn landed(&self) -> usize {
        let failed = self.failed.lock().map_or(0, |failed| failed.len());
        let built = self.cache().map_or(0, |cache| cache.len());
        built.saturating_add(failed)
    }

    /// Test hook: `material`'s build over `mesh` counts as failed.
    #[cfg(test)]
    pub(crate) fn fail(&self, mesh: &GpuMesh, material: &Dx9sMaterial) {
        if let Ok(mut failed) = self.failed.lock() {
            failed.insert(cache_key(mesh, material));
        }
    }

    /// Queues `material`'s pipeline over `mesh` ([`crate::build_queue`]) at
    /// `level`, once; a build that fails or panics is not queued again. A
    /// spare (speculative) build a draw then waits on is promoted to the
    /// waited builds rather than queued twice.
    ///
    /// # Errors
    ///
    /// [`RenderError`] if the pass's cache cannot be read.
    pub fn build_later(
        &self,
        mesh: &GpuMesh,
        material: &Dx9sMaterial,
        level: crate::build_queue::Level,
    ) -> Result<(), RenderError> {
        if let Some(solid) = self.solid_half(mesh, material) {
            self.build_one_later(mesh, &solid, level)?;
        }
        self.build_one_later(mesh, material, level)
    }

    /// [`Self::build_later`] for one pipeline.
    fn build_one_later(
        &self,
        mesh: &GpuMesh,
        material: &Dx9sMaterial,
        level: crate::build_queue::Level,
    ) -> Result<(), RenderError> {
        let key = cache_key(mesh, material);
        if self.cache()?.contains_key(&key) {
            return Ok(());
        }
        let (vertex, layout) = (
            self.records.vertex.clone(),
            Arc::clone(&self.records.layout),
        );
        let tag = crate::build_queue::tag("dx9s", &key);
        let failed_before = self.failed.lock().is_ok_and(|failed| failed.contains(&key));
        let fresh = !failed_before
            && self
                .started
                .lock()
                .is_ok_and(|mut started| started.insert(key.clone()));
        if !fresh {
            if level == crate::build_queue::Level::Waited {
                crate::build_queue::global().promote(tag);
            }
            return Ok(());
        }
        let (device, subpass) = (self.device.clone(), self.subpass.clone());
        let (mesh, material) = (mesh.clone(), material.clone());
        let (cache, started, failed) = (
            Arc::clone(&self.pipelines),
            Arc::clone(&self.started),
            Arc::clone(&self.failed),
        );
        let pass = match level {
            crate::build_queue::Level::Waited => "dx9s",
            crate::build_queue::Level::Spare => "dx9s warm",
        };
        let job = move || {
            let began = std::time::Instant::now();
            // A failed or panicking build marks the key failed: its
            // draws stay skipped and no worker is started for it again.
            let mark = crate::mesh::registry::BuildMark::new(key.clone(), &started, &failed);
            match build_pipeline(&device, &subpass, &mesh, (&material, (&vertex, &layout))) {
                Ok(built) => {
                    device.mesh_pipelines().note_build_by(
                        crate::mesh::registry::BuildSite::Background,
                        began.elapsed(),
                        pass,
                    );
                    if let Ok(mut cache) = cache.lock() {
                        cache.entry(key).or_insert(built);
                    }
                    mark.done();
                }
                Err(error) => tracing::warn!(
                    %error,
                    "a background dx9s pipeline build failed; it is not retried"
                ),
            }
        };
        crate::build_queue::global().push(tag, level, pass, Box::new(job));
        Ok(())
    }

    /// One frame's storage buffer of `rows` (one unread row when empty:
    /// vulkano refuses a zero-length buffer).
    fn frame_buffer(
        &self,
        mut rows: Vec<[f32; 4]>,
        what: &'static str,
    ) -> Result<Subbuffer<[[f32; 4]]>, RenderError> {
        if rows.is_empty() {
            rows.push([0.0; 4]);
        }
        crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::STORAGE_BUFFER,
            rows,
            what,
        )
    }

    /// Records `draws` into a render pass the caller has begun on this
    /// pass's subpass, under `camera`. A draw with a palette (a posed or
    /// skinned part: one world matrix per vertex group, `Scene::set_posed`)
    /// is placed by it, as `mesh.vert` places it; the palettes' buffer is
    /// bound in set 1 with the sun shadow.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a write or recording failure.
    pub fn record<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        camera: &Camera,
        draws: &[Dx9sDraw<'_>],
    ) -> Result<(), RenderError> {
        let frame = self.frame(camera, draws)?;
        let sets = self.record_sets(&frame, draws)?;
        builder
            .set_viewport(0, [self.frame_viewport(extent)].into_iter().collect())
            .map_err(RenderError::vulkan("set the dx9s viewport"))?;
        Self::record_tracked(builder, &sets, draws, &frame.order)
    }

    /// The record draws' sets 0, 1 (with the draw records, one
    /// per `order` position) and 2 (the registries); `None` when no draw is
    /// in the record form.
    fn record_sets(
        &self,
        frame: &Frame,
        draws: &[Dx9sDraw<'_>],
    ) -> Result<Vec<[Arc<DescriptorSet>; 3]>, RenderError> {
        let records = &self.records;
        let rows: Vec<DrawRecord> = frame
            .order
            .iter()
            .map(|&(i, pal)| {
                draws.get(i).map_or_else(
                    || draw_record(None, pal),
                    |draw| draw_record(Some(draw), pal),
                )
            })
            .collect();
        let set1 = records.frame_set(
            &self.device,
            (&frame.palette, &frame.tex_trans),
            (&self.map_lights, &self.receiver(), &self.air_volume),
            &rows,
        )?;
        let set2 = records.registry_set(&self.device, &self.render_state)?;
        Ok(set2
            .into_iter()
            .map(|set2| [Arc::clone(&records.set0), Arc::clone(&set1), set2])
            .collect())
    }

    /// Places the next records' viewport at `origin` (framebuffer pixels),
    /// as `MeshPass::set_viewport_origin` does for the stage draws: a UI
    /// viewport slot's (`ui_viewport`; a doll's translated cape drew at the
    /// target's corner without it). Reset to `[0, 0]` after.
    pub(crate) fn set_viewport_origin(&mut self, origin: [f32; 2]) {
        self.viewport_origin = origin;
    }

    /// Test-only: at most `capacity` textures in one
    /// record set 2, so a small registry splits. Before any prepare.
    #[cfg(test)]
    pub(crate) fn set_record_texture_capacity(&self, capacity: u32) -> Result<(), RenderError> {
        self.records.set_texture_capacity(capacity)
    }

    /// Holds `grTime` at `held` seconds (`None`: the pass's
    /// own clock), so a shot's translated programs draw one frame.
    pub(crate) const fn hold_time(&mut self, held: Option<f32>) {
        self.held = held;
    }

    /// [`crate::Scene::freeze_clocks`]: `grTime` stops at `frozen`; `pause`
    /// (the freeze just ended) moves its origin, so it resumes with no jump.
    pub(crate) fn freeze_time(
        &mut self,
        frozen: Option<std::time::Instant>,
        pause: std::time::Duration,
    ) {
        self.frozen = frozen;
        self.clock = self.clock.checked_add(pause).unwrap_or(self.clock);
    }

    /// The whole-frame viewport at `extent`, at the
    /// [`Dx9sPass::set_viewport_origin`] corner.
    fn frame_viewport(&self, extent: [u32; 2]) -> Viewport {
        Viewport {
            offset: self.viewport_origin,
            ..frame_viewport(extent)
        }
    }

    /// [`Dx9sPass::record`] with every draw after the first in an untracked
    /// secondary (`crate::untracked`) that `phase` executes: vulkano tracked
    /// each draw's three sets and resolved them again in `build()` (map
    /// 291861's cave: 3083 draws, `build()` ~150 ms of the frame, a 184 ms
    /// record). The first draw stays tracked, so vulkano
    /// syncs the images its sets name that this frame wrote (the sun shadow's,
    /// in set 1, shared by every draw) before the rest read them untracked
    /// (`crate::untracked` I4); set 2 names load-time images only (a scene
    /// copy reader, [`Dx9sMaterial::post`], is never recorded here). The
    /// caller's bound state is stale afterwards.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a write or recording failure.
    pub(crate) fn record_untracked(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        phase: &mut dyn crate::oit::OitPhase,
        (extent, camera): ([u32; 2], &Camera),
        draws: &[Dx9sDraw<'_>],
    ) -> Result<(), RenderError> {
        // The record form draws by indirect runs.
        self.record_runs(builder, phase, (extent, camera), draws)
    }

    /// Atlases that settled since the last call leave the
    /// record form's tracking. Once per record, before the splices.
    pub(crate) fn refresh_settled(&self, atlases: &MeshPass) {
        self.records.refresh_settled(atlases);
        // The main view's record starts its splices' slots again
        // (an env probe face keeps none, [`Dx9sPass::record_runs`]).
        if !self.faces.load(std::sync::atomic::Ordering::Relaxed)
            && let Ok(mut kept) = self.kept.lock()
        {
            kept.next = 0;
            kept.reuse.begin_frame();
        }
    }

    /// [`Dx9sPass::record_untracked`]'s draws: the first
    /// tracked (`crate::untracked` I4), the rest in an untracked secondary,
    /// each stretch of adjacent draws sharing a pipeline, a geometry page and
    /// a set 2 as one multi-draw indirect run. Order is `Dx9sPass::frame`'s
    /// exactly: a run only merges neighbours.
    fn record_runs(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        phase: &mut dyn crate::oit::OitPhase,
        (extent, camera): ([u32; 2], &Camera),
        draws: &[Dx9sDraw<'_>],
    ) -> Result<(), RenderError> {
        // A splice of record-form draws alone, in the main view,
        // keeps its buffers and its runs.
        if !self.faces.load(std::sync::atomic::Ordering::Relaxed) {
            return self.record_runs_kept(builder, phase, (extent, camera), draws);
        }
        let frame = self.frame(camera, draws)?;
        let sets = self.record_sets(&frame, draws)?;
        let order = frame.order;
        let viewport = self.frame_viewport(extent);
        builder
            .set_viewport(0, [viewport.clone()].into_iter().collect())
            .map_err(RenderError::vulkan("set the dx9s viewport"))?;
        let head = order.get(..order.len().min(1)).unwrap_or_default();
        Self::record_tracked(builder, &sets, draws, head)?;
        // One command per `order` position: position k reads draw record k.
        let commands: Vec<DrawIndexedIndirectCommand> = (0_u32..)
            .zip(&order)
            .map(|(slot, &(i, _))| run_command(draws.get(i), slot))
            .collect();
        let commands = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::INDIRECT_BUFFER,
            commands.iter().copied(),
            "allocate the dx9s indirect commands",
        )?;
        let keys: Vec<Option<RunKey>> = order
            .iter()
            .map(|&(i, _)| draws.get(i).map(|draw| run_key(draw.prepared)))
            .collect();
        let mut out =
            crate::untracked::Recorder::new(&self.device, phase.untracked_subpass(), viewport)?;
        let mut at = 1_usize;
        while at < order.len() {
            let end = records::run_end(&keys, at);
            if end > at {
                let (Some(first), Some(Some((_, _, array)))) =
                    (order.get(at).and_then(|&(i, _)| draws.get(i)), keys.get(at))
                else {
                    return Err(RenderError::Vulkan {
                        context: "record a dx9s run",
                        source: "a run without its key".into(),
                    });
                };
                out.draw_indirect(crate::untracked::IndirectDraw {
                    pipeline: &first.prepared.pipeline,
                    layout: &first.prepared.layout,
                    sets: record_triple(&sets, *array)?,
                    vertices: &first.prepared.page.vertices,
                    indices: &first.prepared.page.indices,
                    commands: commands.clone().slice(at as u64..end as u64),
                })?;
                at = end;
                continue;
            }
            // A draw with no prepared pass records nothing.
            at = at.saturating_add(1);
        }
        if out.draws() > 0 {
            phase.execute_untracked(builder, out.finish()?)?;
        }
        Ok(())
    }

    /// [`Dx9sPass::record_runs`] for a splice of
    /// record-form draws alone, over its slot's kept buffers (the palettes,
    /// the texture transforms, the draw records and the indirect commands,
    /// host-written at the same offsets each frame after the frame gate's
    /// wait, `crate::untracked` I2) and its kept set 1; the runs after the
    /// tracked head execute last frame's untracked secondary when every
    /// command they name is the same ([`crate::untracked::Key`]), else are
    /// recorded and kept. A splice's slot is its place in the main view's
    /// record this frame ([`Dx9sPass::refresh_settled`] starts it).
    fn record_runs_kept(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        phase: &mut dyn crate::oit::OitPhase,
        (extent, camera): ([u32; 2], &Camera),
        draws: &[Dx9sDraw<'_>],
    ) -> Result<(), RenderError> {
        let records = &self.records;
        let waited = self.device.frame_gate().waited()?;
        let (palette, tex_rows, order) = self.frame_parts(camera, draws)?;
        let mut kept = self.kept.lock().map_err(|_| RenderError::Vulkan {
            context: "take the dx9s kept splices",
            source: "the lock was poisoned".into(),
        })?;
        let at = kept.next;
        kept.next = at.saturating_add(1);
        while kept.slots.len() <= at {
            kept.slots.push(SpliceSlot::default());
        }
        let Kept { slots, reuse, .. } = &mut *kept;
        let Some(slot) = slots.get_mut(at) else {
            return Ok(());
        };
        let Some((command_buffer, set1)) =
            self.fill_kept_slot(records, slot, (palette, &tex_rows), (draws, &order))?
        else {
            return Ok(());
        };
        let sets: Vec<[Arc<DescriptorSet>; 3]> = records
            .registry_set(&self.device, &self.render_state)?
            .into_iter()
            .map(|set2| [Arc::clone(&records.set0), Arc::clone(&set1), set2])
            .collect();
        let viewport = self.frame_viewport(extent);
        builder
            .set_viewport(0, [viewport.clone()].into_iter().collect())
            .map_err(RenderError::vulkan("set the dx9s viewport"))?;
        // No tracked head once the world pass's terrain head
        // read the receiver (set 1's only GPU-written images) and set 2 is
        // all settled: set 0 and set 1's buffers are host-written
        // (`crate::untracked` I4).
        let headless = self.device.receiver_read() && records.all_settled();
        let head_len = if headless { 0 } else { order.len().min(1) };
        let head = order.get(..head_len).unwrap_or_default();
        Self::record_tracked(builder, &sets, draws, head)?;
        // The runs after the head, as the untracked secondary draws them.
        let runs = kept_runs((draws, &order), &sets, head_len)?;
        if runs.is_empty() {
            return Ok(());
        }
        let draw_of = |&(first, sets, at, end): &(_, _, usize, usize)| {
            kept_draw(
                first,
                sets,
                command_buffer.clone().slice(at as u64..end as u64),
            )
        };
        let subpass = phase.untracked_subpass().clone();
        let mut key = crate::untracked::Key::new(&subpass, &viewport);
        for run in &runs {
            key.indirect(&draw_of(run));
        }
        let secondary = if let Some(kept_run) = reuse.take(&key) {
            kept_run
        } else {
            let mut out = crate::untracked::Recorder::with_waited(
                waited,
                &self.device,
                &subpass,
                viewport,
                true,
            )?;
            for run in &runs {
                out.draw_indirect(draw_of(run))?;
            }
            let recorded = out.finish()?;
            reuse.keep(key, &recorded);
            recorded
        };
        drop(kept);
        phase.execute_untracked(builder, secondary)
    }

    /// [`Dx9sPass::record_runs_kept`]'s slot half: this frame's texture
    /// transforms, draw records and indirect commands written into `slot`'s
    /// kept buffers, and its set 1, rebuilt when a buffer was reallocated,
    /// `palette` is another buffer or the receiver generation moved. `None` while a buffer
    /// is missing.
    fn fill_kept_slot(
        &self,
        records: &records::Records,
        slot: &mut SpliceSlot,
        (palette, tex_rows): (&Rows, &[[f32; 4]]),
        (draws, order): (&[Dx9sDraw<'_>], &[(usize, [u32; 4])]),
    ) -> Result<Option<(KeptCommands, Arc<DescriptorSet>)>, RenderError> {
        let record_rows: Vec<DrawRecord> = order
            .iter()
            .map(|&(i, pal)| {
                draws.get(i).map_or_else(
                    || draw_record(None, pal),
                    |draw| draw_record(Some(draw), pal),
                )
            })
            .collect();
        let commands: Vec<DrawIndexedIndirectCommand> = (0_u32..)
            .zip(order)
            .map(|(slot, &(i, _))| run_command(draws.get(i), slot))
            .collect();
        let generation = self.receiver_generation;
        let storage = BufferUsage::STORAGE_BUFFER;
        let mut new_set = write_kept(
            &self.device,
            &mut slot.tex_trans,
            (tex_rows, [0.0; 4]),
            storage,
            "write the dx9s kept texture transforms",
        )?;
        new_set |= write_kept(
            &self.device,
            &mut slot.records,
            (&record_rows, draw_record(None, [0; 4])),
            storage,
            "write the dx9s kept draw records",
        )?;
        write_kept(
            &self.device,
            &mut slot.commands,
            (&commands, run_command(None, 0)),
            BufferUsage::INDIRECT_BUFFER,
            "write the dx9s kept indirect commands",
        )?;
        let (Some(tex_trans), Some(record_buffer), Some(command_buffer)) = (
            slot.tex_trans.clone(),
            slot.records.clone(),
            slot.commands.clone(),
        ) else {
            return Ok(None);
        };
        let set1 = match slot.set1.as_ref() {
            Some((built, rows, set)) if !new_set && *built == generation && rows == palette => {
                Arc::clone(set)
            }
            _ => {
                let set = records.frame_set_over(
                    &self.device,
                    (palette, &tex_trans),
                    (&self.map_lights, &self.receiver(), &self.air_volume),
                    &record_buffer,
                )?;
                slot.set1 = Some((generation, palette.clone(), Arc::clone(&set)));
                set
            }
        };
        Ok(Some((command_buffer, set1)))
    }

    /// The frame half of a record: the palettes' buffer and this frame's
    /// texture transforms (for set 1), the camera block written, and the draw order
    /// with each draw's `pal` window.
    fn frame(&self, camera: &Camera, draws: &[Dx9sDraw<'_>]) -> Result<Frame, RenderError> {
        let (palette, tex_rows, order) = self.frame_parts(camera, draws)?;
        let tex_trans = if tex_rows.is_empty() {
            self.no_rows.clone()
        } else {
            self.frame_buffer(tex_rows, "allocate the dx9s frame texture transforms")?
        };
        Ok(Frame {
            palette: palette.clone(),
            tex_trans,
            order,
        })
    }

    /// [`Dx9sPass::frame`] before its buffers: the palettes' buffer, the
    /// texture transform rows, the camera block written, and the draw order.
    #[allow(clippy::type_complexity, reason = "the frame's three lists")]
    fn frame_parts<'a>(
        &'a self,
        camera: &Camera,
        draws: &[Dx9sDraw<'a>],
    ) -> Result<(&'a Rows, Vec<[f32; 4]>, Vec<(usize, [u32; 4])>), RenderError> {
        let palette =
            palette::shared_rows(draws.iter().map(|draw| draw.palette))?.unwrap_or(&self.no_rows);
        let mut windows: Vec<[u32; 4]> = draws
            .iter()
            .map(|draw| {
                draw.palette
                    .map_or(palette::NO_PALETTE, |window| window.pal)
            })
            .collect();
        // Each animated draw's grTexTrans block, its index + 1 in `pal.z`.
        let mut tex_rows: Vec<[f32; 4]> = Vec::new();
        let mut block: u32 = 0;
        for (draw, window) in draws.iter().zip(windows.iter_mut()) {
            if let Some(rows) = draw.tex_trans {
                block = block.saturating_add(1);
                window[2] = block;
                tex_rows.extend_from_slice(rows);
            }
        }
        // Behind the frame gate.
        let gate = self.device.frame_gate();
        {
            let (view_proj, view_rows) = (camera.to_col_major_array(), camera.view_rows());
            // Wrapped hourly so the f32 keeps its fraction.
            let seconds = gr_time(self.clock, self.held, self.frozen);
            #[expect(
                clippy::cast_possible_truncation,
                reason = "under an hour of seconds, exact enough in f32"
            )]
            let seconds = seconds as f32;
            let (air, air_volume) = (self.air, self.air_volume.at);
            gate.write_with(&self.camera, "write the dx9s camera", move |held| {
                held.view_proj = view_proj;
                held.view_rows = view_rows;
                held.time = [seconds; 4];
                held.air = air;
                held.air_volume = air_volume;
            })?;
        }
        {
            let [_, _, colour, _, sun, _] = self.air;
            let air_volume = self.air_volume.at;
            gate.write_with(
                &self.render_state,
                "write the dx9s render state",
                move |held| {
                    held.air_colour = colour;
                    held.air_sun = sun;
                    held.air_volume = air_volume;
                },
            )?;
        }
        // An opaque splice (every draw unblended: depth orders it) is grouped
        // by pipeline, stably; any other keeps its order (painter or the
        // client's submission order).
        let mut order: Vec<(usize, [u32; 4])> = windows.into_iter().enumerate().collect();
        if draws.iter().all(|draw| draw.prepared.opaque) {
            order.sort_by_cached_key(first_use(draws));
        }
        Ok((palette, tex_rows, order))
    }

    /// Records `order`'s draws tracked, under the viewport the caller set.
    /// A record-form draw `k` of `order` reads draw record `k`
    /// ([`Dx9sPass::record_sets`]).
    #[allow(
        clippy::if_not_else,
        reason = "one recording pass; the new-pipeline arm reads first"
    )]
    fn record_tracked<L>(
        builder: &mut AutoCommandBufferBuilder<L>,
        sets: &[[Arc<DescriptorSet>; 3]],
        draws: &[Dx9sDraw<'_>],
        order: &[(usize, [u32; 4])],
    ) -> Result<(), RenderError> {
        // What the previous draw bound, skipped when this one binds the same
        // (~11 us of rebinds per prop part).
        let mut bound_pipeline: Option<*const GraphicsPipeline> = None;
        let mut bound_mesh: Option<[u64; 4]> = None;
        // Which record sets are bound, by set 2 (one layout
        // for every pipeline).
        let mut record_bound: Option<u32> = None;
        for (slot, &(i, _)) in (0_u32..).zip(order) {
            let Some(draw) = draws.get(i) else {
                continue;
            };
            let prepared = draw.prepared;
            let new_pipeline = bound_pipeline != Some(Arc::as_ptr(&prepared.pipeline));
            if new_pipeline {
                builder
                    .bind_pipeline_graphics(Arc::clone(&prepared.pipeline))
                    .map_err(RenderError::vulkan("bind the dx9s pipeline"))?;
                bound_pipeline = Some(Arc::as_ptr(&prepared.pipeline));
            }
            if record_bound != Some(prepared.array) {
                builder
                    .bind_descriptor_sets(
                        PipelineBindPoint::Graphics,
                        Arc::clone(&prepared.layout),
                        0,
                        record_triple(sets, prepared.array)?.to_vec(),
                    )
                    .map_err(RenderError::vulkan("bind the dx9s record sets"))?;
                record_bound = Some(prepared.array);
            }
            // The page whole (a slice splits vulkano's range
            // map of it, and every tracked whole-page draw then walks all the
            // pieces), the mesh placed by the draw.
            let mesh = prepared.page.key();
            if bound_mesh != Some(mesh) {
                builder
                    .bind_vertex_buffers(0, prepared.page.vertices.clone())
                    .map_err(RenderError::vulkan("bind the dx9s vertex buffer"))?
                    .bind_index_buffer(prepared.page.indices.clone())
                    .map_err(RenderError::vulkan("bind the dx9s index buffer"))?;
                bound_mesh = Some(mesh);
            }
            // The draw reads its record at `firstInstance`.
            let first_instance = slot;
            // The record form: set 0 is the rig and camera
            // (`records::Records::new`), set 1 `dx9s.vert`'s plus this
            // record's draw records, one per `order` position (`record_sets`),
            // so `firstInstance` = `slot` reads this draw's (`gl_InstanceIndex`,
            // one instance; the mesh pipeline has no instance-rate input), and
            // its pass row was written into the pass table set 2 holds before
            // `registry_set` built it (rows are only appended). All three
            // against the one record layout every record pipeline was built
            // with.
            // SAFETY: `draw_indexed` requires every index to address a vertex
            // of the bound buffer and every descriptor the pipeline declares
            // to be bound. The buffers are one `GpuMesh`'s, which
            // `MeshPass::upload_mesh` validated before they existed (every
            // index `< vertex_count`, the vertex block `>= vertex_count *
            // stride`), and the vertex input is `build_pipeline`'s over that
            // mesh's own key — the classic record's argument (`record.rs`),
            // unchanged. The three sets were built against the one record
            // layout every pipeline here has (`records::Records::new`, whose
            // set-1 layout `mask_to_fragment` widened), and are rebound when
            // this draw's set 2 differs from the last. The buffers are rebound
            // whenever the slice (buffer, offset) differs from the last draw's. `pal.x == 0` never indexes the palette;
            // a non-zero `pal` names a window of the set-1 buffer
            // (`PaletteRows`). The modules: `dx9s_record.vert` is a
            // checked-in artefact, an authored program
            // `TranslatedVertex::entry_point`'s argument, the fragment stage
            // `Translated::entry_point`'s. The first index and vertex
            // offset place the mesh in its page, bound whole, where
            // `upload_mesh` wrote it (`run_command`'s addressing).
            unsafe {
                builder.draw_indexed(
                    prepared.index_count,
                    1,
                    prepared.page.first_index,
                    i32::try_from(prepared.page.base_vertex).unwrap_or(i32::MAX),
                    first_instance,
                )
            }
            .map_err(RenderError::vulkan("record the dx9s draw"))?;
        }
        Ok(())
    }
}

/// A record's frame half ([`Dx9sPass::frame`]): the palettes' buffer and the
/// texture-transform rows, and the draw order, each draw with its `pal`
/// window.
struct Frame {
    palette: Rows,
    tex_trans: Rows,
    order: Vec<(usize, [u32; 4])>,
}

/// What one indirect run shares: the pipeline, the page
/// (both buffers) and the set 2. Every record-form
/// pipeline has the one record layout.
type RunKey = (*const GraphicsPipeline, [u64; 4], u32);

/// `prepared`'s run key.
fn run_key(prepared: &Dx9sPrepared) -> RunKey {
    (
        Arc::as_ptr(&prepared.pipeline),
        prepared.page.key(),
        prepared.array,
    )
}

/// The record sets of set 2 number `array` (a record draw's).
fn record_triple(
    record: &[[Arc<DescriptorSet>; 3]],
    array: u32,
) -> Result<&[Arc<DescriptorSet>; 3], RenderError> {
    usize::try_from(array)
        .ok()
        .and_then(|at| record.get(at))
        .ok_or(RenderError::Vulkan {
            context: "record a dx9s draw",
            source: "a record draw names a set 2 past the registry's".into(),
        })
}

/// [`Dx9sPass::record_runs_kept`]'s runs after the tracked head (the
/// first `head_len` of `order`), each with its set triple from `record`.
fn kept_runs<'d, 'a>(
    (draws, order): (&'d [Dx9sDraw<'a>], &[(usize, [u32; 4])]),
    record: &'d [[Arc<DescriptorSet>; 3]],
    head_len: usize,
) -> Result<Vec<KeptRun<'d, 'a>>, RenderError> {
    let keys: Vec<Option<RunKey>> = order
        .iter()
        .map(|&(i, _)| draws.get(i).map(|draw| run_key(draw.prepared)))
        .collect();
    let mut runs = Vec::new();
    let mut at = head_len;
    while at < order.len() {
        let end = records::run_end(&keys, at);
        if end <= at {
            // A draw with no prepared pass records nothing.
            at = at.saturating_add(1);
            continue;
        }
        let (Some(first), Some(Some((_, _, array)))) =
            (order.get(at).and_then(|&(i, _)| draws.get(i)), keys.get(at))
        else {
            return Err(RenderError::Vulkan {
                context: "record a kept dx9s run",
                source: "a record-form run without its key".into(),
            });
        };
        runs.push((first, record_triple(record, *array)?, at, end));
        at = end;
    }
    Ok(runs)
}

/// The indirect command of the draw at `slot` of a splice's order (its
/// record is row `slot`, read at `firstInstance`). SAFETY for the draw that
/// reads it (`untracked::Recorder::draw_indirect`): the indices and vertices
/// are the draw's own mesh's in its page, placed and bounded by
/// `MeshPass::upload_mesh` / `validate_mesh`, the page bound for the run is
/// this draw's (runs split on page change, [`run_key`]). A position with no
/// draw draws nothing (`instance_count` 0).
fn run_command(draw: Option<&Dx9sDraw<'_>>, slot: u32) -> DrawIndexedIndirectCommand {
    draw.map_or(
        DrawIndexedIndirectCommand {
            index_count: 0,
            instance_count: 0,
            first_index: 0,
            vertex_offset: 0,
            first_instance: slot,
        },
        |draw| DrawIndexedIndirectCommand {
            index_count: draw.prepared.index_count,
            instance_count: 1,
            first_index: draw.prepared.page.first_index,
            vertex_offset: draw.prepared.page.base_vertex,
            first_instance: slot,
        },
    )
}

/// One draw's record: its model, flags, palette window and
/// lamps, and its pass row (`None`, an empty record).
fn draw_record(draw: Option<&Dx9sDraw<'_>>, pal: [u32; 4]) -> DrawRecord {
    let Some(draw) = draw else {
        return DrawRecord {
            model: [[0.0; 4]; 4],
            base_and_flag: [0.0; 4],
            texture_flag: [0.0; 4],
            pal: [0; 4],
            lights: [0; 4],
            pass: [0; 4],
        };
    };
    DrawRecord {
        model: draw.transform.to_col_major_4x4(),
        base_and_flag: [1.0, 1.0, 1.0, draw.flag_word],
        texture_flag: [
            if draw.unhazed { 1.0 } else { 0.0 },
            if draw.air { 1.0 } else { 0.0 },
            0.0,
            0.0,
        ],
        pal,
        lights: draw.lights,
        pass: [draw.prepared.row.index(), 0, 0, 0],
    }
}

/// The whole-frame viewport at `extent`.
fn frame_viewport(extent: [u32; 2]) -> Viewport {
    let [width, height] = extent.map(f32_of);
    Viewport {
        offset: [0.0, 0.0],
        extent: [width, height],
        depth_range: 0.0..=1.0,
    }
}

/// A viewport dimension: extents are far below `f32`'s exact range.
#[allow(
    clippy::cast_precision_loss,
    reason = "a framebuffer extent is at most a few thousand pixels, exact in f32"
)]
const fn f32_of(n: u32) -> f32 {
    n as f32
}

/// Set 1: the palette rows, the frame's `grTexTrans` blocks, the map's lamps,
/// the sun shadow and the draw records
/// ([`super::record::DRAWS_BINDING`]; also the vertex GPU tests' set 1).
pub(super) fn palette_set_with(
    device: &RenderDevice,
    layout: &Arc<DescriptorSetLayout>,
    (palette, tex_trans, map_lights): (&Rows, &Rows, &Subbuffer<[MapLightGpu]>),
    (shadow, air): (&ShadowReceiver, &crate::fog::volume::AirVolume),
    records: Subbuffer<[DrawRecord]>,
) -> Result<Arc<DescriptorSet>, RenderError> {
    let records = WriteDescriptorSet::buffer(super::record::DRAWS_BINDING, records);
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(layout),
        [
            WriteDescriptorSet::buffer(PALETTE_BINDING, palette.clone()),
            WriteDescriptorSet::buffer(TEX_TRANS_BINDING, tex_trans.clone()),
            WriteDescriptorSet::buffer(MAP_LIGHTS_BINDING, map_lights.clone()),
            WriteDescriptorSet::buffer(SHADOW_PARAMS_BINDING, shadow.uniform.clone()),
            WriteDescriptorSet::image_view_sampler(
                SHADOW_MAP_BINDING,
                Arc::clone(&shadow.view),
                Arc::clone(&shadow.sampler),
            ),
            WriteDescriptorSet::image_view_sampler(
                SHADOW_CONTACT_BINDING,
                Arc::clone(&shadow.contact.0),
                Arc::clone(&shadow.contact.1),
            ),
        ]
        .into_iter()
        .chain(shadow.transmit_writes(layout, SHADOW_TRANS_BINDING))
        // The weather's block and maps, the env probe's
        // cube with them (the caller hands the faces' receiver
        // for a draw into one of the probe's own faces). The
        // props' own block, its levels at their share.
        .chain(shadow.prop_surface_writes(layout, SURFACE_BINDING))
        .chain([
            shadow.lights.prop_write(POINT_LIGHT_BINDING),
            WriteDescriptorSet::image_view_sampler(
                super::AIR_VOLUME_BINDING,
                Arc::clone(&air.view),
                Arc::clone(&air.sampler),
            ),
            records,
        ]),
        [],
    )
    .map_err(RenderError::vulkan("create the dx9s palette set"))
}

/// One sampler for `state`, anisotropic at the device's level
/// ([`RenderDevice::sampler_anisotropy`]) where the client forces it. With
/// "Use best texture filtering" off the force is not live and the block's
/// own filters stand ([`SamplerState::filters`]).
fn sampler(device: &RenderDevice, state: SamplerState) -> Result<Arc<Sampler>, RenderError> {
    let anisotropy = if state.anisotropic {
        device.sampler_anisotropy()
    } else {
        None
    };
    let (min, mip) = state.filters(anisotropy.is_some());
    let filter = |f: Filter| match f {
        Filter::Point => VkFilter::Nearest,
        Filter::Linear => VkFilter::Linear,
    };
    let address = |a: AddressMode| match a {
        AddressMode::Wrap => SamplerAddressMode::Repeat,
        AddressMode::Mirror => SamplerAddressMode::MirroredRepeat,
        AddressMode::Clamp => SamplerAddressMode::ClampToEdge,
    };
    let [u, v] = state.address.map(address);
    // `MIPFILTER NONE` reads the base level alone.
    let (mipmap_mode, lod) = match mip {
        None => (SamplerMipmapMode::Nearest, 0.0..=0.0),
        Some(Filter::Point) => (SamplerMipmapMode::Nearest, 0.0..=LOD_CLAMP_NONE),
        Some(Filter::Linear) => (SamplerMipmapMode::Linear, 0.0..=LOD_CLAMP_NONE),
    };
    Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: filter(state.mag),
            min_filter: filter(min),
            mipmap_mode,
            lod,
            anisotropy,
            address_mode: [u, v, SamplerAddressMode::Repeat],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create a dx9s sampler"))
}

mod records;

#[cfg(test)]
// `pub(crate)`: the scene's release test loads its materials.
pub(crate) mod tests;
