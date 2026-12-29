//! The 3D pass: depth on, one camera, N·L against the game's own light rig,
//! and one composite atlas per draw.
//!
//! A draw binds either an uploaded atlas or the untextured white texel, and
//! *which* one is the caller's decision throughout — see [`MeshDraw::atlas`]
//! and [`AtlasId`]. Nothing here derives a slot.
//!
//! # What crosses into this module, and what does not
//!
//! [`MeshDesc`](eden_assets::model::MeshDesc) and two byte slices. **Not** a `Geoset`, and not a
//! `VertexLayout`: the vertex input state below is built from the
//! descriptor's *scalars* — a binding at [`MeshDesc::stride`](eden_assets::model::MeshDesc::stride)
//! and attributes
//! at [`MeshDesc::position_offset`](eden_assets::model::MeshDesc::position_offset) and
//! [`MeshDesc::normal_offset`](eden_assets::model::MeshDesc::normal_offset). That is
//! the declared seam, and `mesh.rs`'s own module docs in
//! `eden-assets` carry the argument for it.
//!
//! Every entry point here is an **inherent method or a free function, never a
//! trait method**. A trait must be in scope to be called, and bringing
//! `eden_assets`'s traits into scope requires the composition root to *name*
//! `eden-assets`, which the crate-boundary check does not grant it.
//!
//! # The bytes are bound raw
//!
//! Eden does **not** repack vertices on the CPU. Binding the archive's own
//! bytes makes the GPU's read of the FVF independent of Eden's.
//!
//! # No inverse transpose, and the REASON rather than the rule
//!
//! A normal transformed by a matrix needs that matrix's inverse transpose
//! **when the transform can shear or scale non-uniformly**. The game's
//! transforms here are **rigid**. **If Eden ever introduces a non-uniform scale
//! this justification lapses** and the normal matrix has to appear with it.
//!
//! # Where these tests run
//!
//! The validation and the vertex-input construction are pure functions with
//! CPU tests that **run in CI**. Everything that needs a device is in
//! `gpu_tests.rs` behind the skip gate, and CI has no Vulkan ICD — so those
//! run on a workstation and nowhere else.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use vulkano::{
    buffer::{BufferContents, Subbuffer},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    image::{sampler::Sampler, view::ImageView},
    pipeline::{GraphicsPipeline, PipelineLayout},
    render_pass::Subpass,
    shader::EntryPoint,
};

pub(crate) mod bindless;
mod buffers;
mod draw_state;
mod fog_target;
pub(crate) mod palette;
mod pipeline;
pub(crate) mod prepare;
mod record;
mod reflect;
pub(crate) mod registry;
mod stage_program;
mod transform;
mod upload;
mod validate;

use buffers::{
    legacy_record, palette_buffer, palette_descriptor_set, stage_buffer, uniform_buffer,
    white_texel, words_rows,
};
pub use draw_state::{AlphaTest, Blend, BlendFactor, DepthFunc, DepthRule, DrawBand};
pub(crate) use pipeline::{AIR_DRAW_ID, ALPHA_COVERAGE_ID, COVERAGE_BLENDED, COVERAGE_OPAQUE};
use pipeline::{build_pipeline, pipeline_key};
pub use transform::Transform;
pub(crate) use validate::u16_mesh_buffers;
use validate::{validate_mesh, vertex_bytes_used};

pub use registry::PipelineStats;
use registry::Program;

pub use fog_target::FogTarget;
// `NO_LIGHTS` is defined below, beside `MeshDraw::lights`.
pub use palette::{PaletteMatrix, PaletteRows, PaletteWindow};
pub(crate) use reflect::ReflectSpare;
use stage_program::RECORD_WORDS;
use stage_program::{ADDRESS_CODES, address_code};
pub use stage_program::{
    MAX_TSS_STAGES, STAGE_CLAMP_ENV, StageAxes, StageClamp, StageDesc, StageMaterial, StageProgram,
    StageRefusal, StageTexCoord, TssArg, TssArgRef, TssChannel, TssOp, UvAffine,
};

use crate::{
    camera::Camera,
    device::RenderDevice,
    error::RenderError,
    light::{LightRig, rig_uniform},
    shadow::receiver::ShadowReceiver,
    texture::linear_addressed_sampler,
};

/// One mesh sampler per [`address_code`] (index = code): the repeat
/// sampler's filters with U / V clamped to the edge where the code's bit is
/// set. Code 0 is
/// `texture::linear_repeat_sampler`.
///
/// # Errors
///
/// [`RenderError::Vulkan`] if a sampler cannot be created.
fn addressed_samplers(device: &RenderDevice) -> Result<[Arc<Sampler>; ADDRESS_CODES], RenderError> {
    use vulkano::image::sampler::SamplerAddressMode;
    let make = |code: u8| {
        let mode = |axis: u8| {
            if code & axis == 0 {
                SamplerAddressMode::Repeat
            } else {
                SamplerAddressMode::ClampToEdge
            }
        };
        linear_addressed_sampler(
            device,
            [
                mode(address_code(true, false)),
                mode(address_code(false, true)),
            ],
        )
    };
    Ok([make(0)?, make(1)?, make(2)?, make(3)?])
}

/// Bytes of a three-`f32` attribute. Attributes 0 and 1 are
/// `R32G32B32_SFLOAT`.
const VEC3_BYTES: u16 = 12;

/// Bytes of a two-`f32` attribute. Attribute 2 is `R32G32_SFLOAT`.
const VEC2_BYTES: u16 = 8;

/// Bytes of a one-`u32` attribute. Attribute 3, the vertex group index, is
/// `R32_UINT` — `gr_fvf`'s `GROUP` field is a `u32` palette index and not a
/// number to interpolate.
const U32_BYTES: u16 = 4;

/// The per-frame block at set 0, binding 2: the camera, and nothing else.
///
/// # Why the projection is not a push constant
///
/// The guaranteed `maxPushConstantsSize` is **128**, and
/// `view_proj 64 + model 64 + base 16 + texture 16` is 160. One of the two
/// matrices has to live elsewhere, and the one that does not vary per draw is
/// the one
/// that moves.
///
/// The push block therefore stays at **96 bytes with its offsets unchanged**:
/// `mesh.frag` still reads `base_and_flag` at 64 and `texture_flag` at 80,
/// and the first 64 bytes it declares and never reads simply mean something
/// else.
/// A 4×4 identity, column-major — the same array either way round, which is
/// why it is safe to use as a placeholder for a matrix whose convention is
/// still being decided at the call site.
const IDENTITY_MAT4: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

/// Fog off: `f = z_view * 0 + 1 == 1` everywhere, so the blend is a no-op.
///
/// **Not a sentinel.** A map with no haze has a fog factor of 1.0, so there is
/// no branch to write and nothing to test for. The same pair
/// `crate::light::TerrainEnv::unfogged` uses.
const NO_FOG: [f32; 4] = [0.0, 1.0, 0.0, 0.0];

#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct CameraUniform {
    /// `projection · view`, column-major, exactly as
    /// [`Camera::to_col_major_array`] produces it.
    view_proj: [f32; 16],
    /// The game's haze operands: `f = z_view * x + y`, clamped to `0..=1`, `1` = clear;
    /// `zw` the height haze, `z == 0` when not armed (`mesh.vert` has the rule).
    ///
    /// **The same four `crate::light::TerrainEnv::fog_params` carries**, and
    /// `[0, 1, 0, 0]` is fog off — not a sentinel, so a caller that never sets
    /// it draws unfogged with no branch anywhere.
    ///
    /// It rides in the CAMERA uniform and not in the rig because the factor is a
    /// function of the camera: `mesh.vert` takes it from `clip.w`, which is the
    /// view-space depth this very matrix produces. Putting it beside the light
    /// would separate the two halves of one expression.
    fog_params: [f32; 4],
    /// The haze colour in `rgb`, `w` the horizon it goes over to
    /// ([`crate::light::horizon_word`]).
    ///
    /// **This must be the same colour the terrain fogs to, and far away the sky
    /// shell's rim.** All three come from one `MapSky::haze_color`; the game's
    /// horizon is continuous by construction, so a second source is a visible
    /// seam — and for props specifically it reads as a halo around distant ones.
    fog_colour: [f32; 4],
    /// The view matrix's rows (`Camera::view_rows`): camera space for the
    /// generated texcoords (`StageTexCoord`).
    view_rows: [[f32; 4]; 3],
    /// The mip-0 cluster sway (the cluster material): `x` the amplitude (0
    /// off), `y` the seed scale, `w` the phase. Last, so a shader declaring the
    /// block without it reads the rest unchanged.
    sway: [f32; 4],
    /// OURS: the air's fog for the world's vertex stages
    /// (`air_fog.glsl` `air_vertex`): the eye (`w` 1 while on), then
    /// `fog.frag`'s `air`, `colour`, `sun_dir`, `sun` and `wind`. After
    /// `sway`, so the shorter declarations read the rest unchanged.
    /// [`AIR_FOG_OFF`] (all zero) is off: every vertex `(1, 0)`.
    air: [[f32; 4]; 6],
    /// OURS: [`crate::fog::volume::AirVolume::at`], for the fragment stage.
    air_volume: [f32; 4],
}

/// The push block's `pal.y` bit (`air_fog.glsl`
/// `AIR_DRAW_BIT`) on a draw recorded after the air fog's apply, which fogs
/// itself (`crate::world_order::fogs_itself`); a group count never reaches it.
const AIR_DRAW_BIT: u32 = 0x8000_0000;

/// [`AIR_DRAW_BIT`] for a draw of `band`, else 0.
const fn air_draw_bit(band: DrawBand) -> u32 {
    if crate::world_order::fogs_itself(band) {
        AIR_DRAW_BIT
    } else {
        0
    }
}

/// [`CameraUniform::air`] while the air has no fog.
const AIR_FOG_OFF: [[f32; 4]; 6] = [[0.0; 4]; 6];

/// [`GpuMesh::page_layout`]'s answer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PageLayout<'a> {
    pub(crate) vertices: &'a Subbuffer<[u8]>,
    pub(crate) indices: &'a Subbuffer<[u16]>,
    pub(crate) first_index: u32,
    pub(crate) base_vertex: u32,
}

/// [`GpuMesh::caster_layout`]'s answer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CasterLayout<'a> {
    pub(crate) vertices: &'a Subbuffer<[u8]>,
    pub(crate) indices: &'a Subbuffer<[u16]>,
    pub(crate) index_count: u32,
    pub(crate) stride: u32,
    pub(crate) position_offset: u32,
    pub(crate) group: Option<u32>,
    /// The vertex normal's offset, when the geoset carries one.
    pub(crate) normal: Option<u32>,
}

/// One geoset LOD, uploaded and validated, ready to draw.
///
/// Holding one does **not** borrow the archive: the bytes were copied into
/// device-visible buffers at upload, which is the whole point of
/// [`MeshDesc`](eden_assets::model::MeshDesc) being lifetime-free.
#[derive(Debug, Clone)]
pub struct GpuMesh {
    /// This mesh's vertex bytes: a slice of [`GpuMesh::page`]'s vertex buffer,
    /// exactly `vertex_bytes_used` long ([`GpuMesh::caster_layout`]).
    vertices: Subbuffer<[u8]>,
    /// This mesh's indices: a slice of the page's index buffer.
    indices: Subbuffer<[u16]>,
    /// The shared buffers the two slices above live in. The bindless path
    /// binds the page whole and addresses the mesh by `first_index` and
    /// `base_vertex`; the shadow caster layout reads the slices. **One copy
    /// of the geometry serves both**.
    page: Arc<Page>,
    /// Where [`GpuMesh::indices`] starts in the page's index buffer.
    first_index: u32,
    /// Where [`GpuMesh::vertices`] starts in the page's vertex buffer, in
    /// vertices of this mesh's stride. Exact: the slice starts on a stride
    /// multiple ([`place`]).
    base_vertex: u32,
    key: PipelineKey,
    index_count: u32,
    has_normal: bool,
    has_texcoord: bool,
    /// The mip-0 cluster sway runs on this mesh (`mesh.vert`; set by
    /// [`crate::Scene::set_sway`]).
    pub(crate) sways: bool,
    /// [`FLAG_CHARACTER`] (and [`FLAG_DOUBLED`]) when lit as a character
    /// (`mesh.frag`: wrapped sun + the zone-0 fill, light x2; set by
    /// [`crate::Scene::set_character_light`]), else 0.
    character_light: u8,
    /// [`FLAG_ZONE`] (and [`FLAG_DOUBLED`]) when lit by the pregame
    /// character's own light zone (`mesh.frag`; set by
    /// [`crate::Scene::set_character_zone`]), else 0.
    character_zone: u16,
    /// [`FLAG_OUTSIDE_PREPASS`] when the camera prepass does not draw the
    /// mesh's part (set by the scene, `Scene::mark_prepass`), else 0.
    outside_prepass: u16,
    /// [`FLAG_WRAP`] when the draw's directional light takes the wrap (set
    /// by [`crate::Scene::set_wrap_light`]), else 0.
    wrap: u16,
    /// [`FLAG_TWO_SIDED`] when lit two-sided (`|N.L|`; set by
    /// [`crate::Scene::set_two_sided_light`]), else 0.
    two_sided: u8,
    /// [`FLAG_LIGHT_AFTER`] (and [`FLAG_DOUBLED`] on a mod2x map) when the
    /// light multiplies the finished layer chain (set by
    /// [`crate::Scene::set_light_after_chain`]), else 0.
    light_after: u8,
    /// [`FLAG_NO_DIRECTIONAL`] when the draw takes no directional light (set
    /// by [`crate::Scene::set_no_directional_light`]), else 0.
    no_directional: u8,
    /// [`FLAG_BAKED_SHADE`] when the terrain bake shades the draw (set by
    /// [`crate::Scene::set_baked_shade`]), else 0.
    baked_shade: u16,
    /// [`FLAG_PAINTED`] when the daylight is painted into the draw's textures
    /// (set by [`crate::Scene::set_painted_light`]), else 0.
    painted: u16,
    /// [`FLAG_LAYERED`] when the part's passes are multiplied with each other
    /// (set by [`crate::Scene::set_later_passes`]), else 0.
    layered: u16,
    /// [`FLAG_CLUSTER_LIT`] for the mip-0 grass (set by
    /// [`crate::Scene::set_cluster_lit`]), else 0.
    pub(crate) cluster_lit: u8,
    /// `1` when the draw takes no haze (set by [`crate::Scene::set_unhazed`]):
    /// its fog factor is held at 1 (`FogTarget::draw_word`, `dx9s.vert`).
    /// A `u8` beside the other draw flags rather than a fifth `bool`.
    unhazed: u8,
    /// `1` for one leaf among many ([`crate::SoftAlpha::Leaf`]), whatever its
    /// blend: it does not fold over itself.
    scattered: u8,
}

/// `base_and_flag.w` bits: lit (a normal), swaying, character light, the
/// character's light doubled, and two-sided light.
const FLAG_LIT: u8 = 1;
const FLAG_SWAY: u8 = 2;
const FLAG_CHARACTER: u8 = 4;
const FLAG_DOUBLED: u8 = 8;
const FLAG_TWO_SIDED: u8 = 16;
/// The light multiplies the layer chain's result instead of feeding it as
/// DIFFUSE (`mesh.frag`).
const FLAG_LIGHT_AFTER: u8 = 32;
/// No directional light reaches the draw, ambient and omnis still do: the
/// material flag `0x1000`.
const FLAG_NO_DIRECTIONAL: u8 = 64;
/// The sun times the terrain bake's intensity at the pixel while the shadow
/// mode is BAKED (`mesh.frag` `game_cluster_light`): the mip-0 grass. It goes
/// from the atlas lit by ambient plus diffuse (`t0.a` 0) to the atlas lit by
/// ambient alone (`t0.a` 1), `t0` the chunk's light texture mapped over its
/// 3072-unit block.
const FLAG_CLUSTER_LIT: u8 = 128;
/// The draw is lit by the rig's character-zone block alone (`LightRig::
/// zone_key_dir` on): the pregame character's own light zone, which skips
/// the scene's lights (`light.rs`).
const FLAG_ZONE: u16 = 256;
/// The camera prepass (the contact
/// and AO masks' depth) did not draw the part: on a character draw the
/// masks at its pixels are the surface's behind it, so the shaders read
/// neither (`shadow_sample.glsl` `game_reads_screen_masks`, the
/// no-GTAO rule for a skinned part outside the prepass).
const FLAG_OUTSIDE_PREPASS: u16 = 512;
/// The per-draw wrapped-Lambert verdict (from the flags,
/// `eden_client::part_stages::MaterialStages::wrap_lambert`): the draw's
/// directional light takes the wrap-and-square (`map_light.glsl`
/// `game_lambert`), as a character's sun does.
const FLAG_WRAP: u16 = 1024;
/// OURS: no light reaches the draw's stages, its daylight is painted into its
/// textures: its colour is scaled by [`crate::light::LightRig::painted_light`].
const FLAG_PAINTED: u16 = 2048;
/// OURS: the part's passes are multiplied with each other, so none of them is
/// the colour that is seen and a fire's light does not roll off toward white
/// in them.
const FLAG_LAYERED: u16 = 4096;
/// The draw takes no directional light while the shadow mode is BAKED: a
/// scattered plant the terrain bake shades. OURS: with moving shadows the
/// ground drops that bake, so the plant takes the sun and its shadow too.
const FLAG_BAKED_SHADE: u16 = 8192;

impl GpuMesh {
    /// The mesh's whole index slice and where it starts in the page: what
    /// [`GpuMesh::set_index_window`] narrows.
    pub(crate) fn index_block(&self) -> (Subbuffer<[u16]>, u32) {
        (self.indices.clone(), self.first_index)
    }

    /// Draws `count` indices of `block` (from [`GpuMesh::index_block`]) from
    /// `start` on: one geoset LOD's range of an index block uploaded whole;
    /// `count` 0 draws nothing (a geoset hidden at that LOD). `false`, the
    /// mesh unchanged, when the window leaves the block.
    pub(crate) fn set_index_window(
        &mut self,
        (block, block_first): &(Subbuffer<[u16]>, u32),
        (start, count): (u32, u32),
    ) -> bool {
        let Some(end) = start.checked_add(count) else {
            return false;
        };
        if u64::from(end) > block.len() {
            return false;
        }
        let Some(first) = block_first.checked_add(start) else {
            return false;
        };
        // An empty slice is not a buffer: the last one stays, unread.
        if count > 0 {
            self.indices = block.clone().slice(u64::from(start)..u64::from(end));
        }
        self.first_index = first;
        self.index_count = count;
        true
    }

    /// Marks the mesh as one leaf among many.
    pub(crate) fn set_scattered(&mut self, on: bool) {
        self.scattered = u8::from(on);
    }

    /// [`GpuMesh::set_scattered`]'s value.
    pub(crate) const fn is_scattered(&self) -> bool {
        self.scattered != 0
    }

    /// Marks the mesh as taking no haze (any mesh, lit or not).
    pub(crate) fn set_unhazed(&mut self, on: bool) {
        self.unhazed = u8::from(on);
    }

    /// Whether the mesh takes no haze ([`GpuMesh::set_unhazed`]).
    pub(crate) const fn unhazed(&self) -> bool {
        self.unhazed != 0
    }

    /// Marks the mesh as taking no directional light; refused without a
    /// normal (an unlit mesh takes none anyway).
    pub(crate) fn set_no_directional(&mut self, on: bool) {
        self.no_directional = if on && self.has_normal {
            FLAG_NO_DIRECTIONAL
        } else {
            0
        };
    }

    /// Marks the mesh as taking no directional light in BAKED mode; refused
    /// without a normal.
    pub(crate) fn set_baked_shade(&mut self, on: bool) {
        self.baked_shade = if on && self.has_normal {
            FLAG_BAKED_SHADE
        } else {
            0
        };
    }

    /// Marks the mesh as lit through the cluster light texture (BAKED mode:
    /// its sun times the bake at the pixel); refused without a normal.
    pub(crate) fn set_cluster_lit(&mut self, on: bool) {
        self.cluster_lit = if on && self.has_normal {
            FLAG_CLUSTER_LIT
        } else {
            0
        };
    }

    /// Marks the mesh as lit after its layer chain, the light `doubled` on a
    /// mod2x map; refused without a normal.
    pub(crate) fn set_light_after(&mut self, on: bool, doubled: bool) {
        self.light_after = match (on && self.has_normal, doubled) {
            (false, _) => 0,
            (true, false) => FLAG_LIGHT_AFTER,
            (true, true) => FLAG_LIGHT_AFTER | FLAG_DOUBLED,
        };
    }

    /// Marks the mesh as swaying; refused (left still) without a normal,
    /// whose flag word could not carry it.
    pub(crate) fn set_sways(&mut self, on: bool) {
        self.sways = on && self.has_normal;
    }

    /// Marks its depth-writing over draws as leaves: alpha-to-coverage under
    /// MSAA ([`crate::SoftAlpha::Leaf`]).
    pub(crate) const fn set_leaf(&mut self, on: bool) {
        self.key.leaf = on;
    }

    /// [`GpuMesh::set_leaf`]'s value.
    pub(crate) const fn is_leaf(&self) -> bool {
        self.key.leaf
    }

    /// Marks the mesh as lit two-sided; refused without a normal.
    pub(crate) fn set_two_sided(&mut self, on: bool) {
        self.two_sided = if on && self.has_normal {
            FLAG_TWO_SIDED
        } else {
            0
        };
    }

    /// Marks the mesh as lit like a character, its light `doubled` or not;
    /// refused without a normal.
    pub(crate) fn set_character_light(&mut self, on: bool, doubled: bool) {
        self.character_light = match (on && self.has_normal, doubled) {
            (false, _) => 0,
            (true, false) => FLAG_CHARACTER,
            (true, true) => FLAG_CHARACTER | FLAG_DOUBLED,
        };
    }

    /// Marks the mesh's directional light as wrapped ([`FLAG_WRAP`]); refused
    /// without a normal.
    pub(crate) fn set_wrap(&mut self, on: bool) {
        self.wrap = if on && self.has_normal { FLAG_WRAP } else { 0 };
    }

    /// Marks the mesh's daylight as painted into its textures
    /// ([`FLAG_PAINTED`]); refused without a normal.
    pub(crate) fn set_painted(&mut self, on: bool) {
        self.painted = if on && self.has_normal {
            FLAG_PAINTED
        } else {
            0
        };
    }

    /// Marks the mesh's passes as multiplied with each other
    /// ([`FLAG_LAYERED`]).
    pub(crate) fn set_layered(&mut self, on: bool) {
        self.layered = if on { FLAG_LAYERED } else { 0 };
    }

    /// Marks the mesh's part as one the camera prepass does not draw
    /// ([`FLAG_OUTSIDE_PREPASS`]).
    pub(crate) fn set_outside_prepass(&mut self, on: bool) {
        self.outside_prepass = if on { FLAG_OUTSIDE_PREPASS } else { 0 };
    }

    /// Whether [`GpuMesh::set_outside_prepass`] marked the mesh.
    #[cfg(test)]
    pub(crate) const fn outside_prepass(&self) -> bool {
        self.outside_prepass != 0
    }

    /// Marks the mesh as lit by the character's own light zone, its light
    /// `doubled` (a mod2x scene) or not; refused without a normal.
    pub(crate) fn set_character_zone(&mut self, on: bool, doubled: bool) {
        self.character_zone = match (on && self.has_normal, doubled) {
            (false, _) => 0,
            (true, false) => FLAG_ZONE,
            (true, true) => FLAG_ZONE | u16::from(FLAG_DOUBLED),
        };
    }

    /// Whether this mesh takes the character zone
    /// ([`GpuMesh::set_character_zone`]).
    pub(crate) const fn character_zone(&self) -> bool {
        self.character_zone != 0
    }

    /// `base_and_flag.w`: bit 1 with a normal, plus bit 2 when it sways, bit
    /// 4 for character light and bit 8 for its doubling, 16 two-sided, 32
    /// light after the chain, 64 no directional light, 128 the sun through
    /// the cluster light texture in BAKED mode, 256 the character zone, 512
    /// outside the camera prepass, 1024 the wrapped directional light, 2048
    /// painted daylight, 4096 passes that are multiplied, 8192 no
    /// directional light in BAKED mode (0 without a normal).
    pub(crate) fn flag_word(&self) -> f32 {
        if !self.has_normal {
            return 0.0;
        }
        let sway = if self.sways { FLAG_SWAY } else { 0 };
        f32::from(
            self.character_zone
                | self.outside_prepass
                | self.wrap
                | self.painted
                | self.layered
                | self.baked_shade
                | u16::from(
                    FLAG_LIT
                        | sway
                        | self.character_light
                        | self.two_sided
                        | self.light_after
                        | self.no_directional
                        | self.cluster_lit,
                ),
        )
    }

    /// Mesh UV set `set`'s offset, bytes (`None` when the geoset has none):
    /// what a stage names, a translated pass's by its key (`dx9s::caster`).
    pub(crate) fn texcoord_offset(&self, set: u32) -> Option<u32> {
        let offset = match set.checked_sub(1) {
            None => self.has_texcoord.then_some(self.key.texcoord0_offset)?,
            Some(at) => *self.key.texcoord_sets.get(usize::try_from(at).ok()?)?,
        };
        (offset != 0).then_some(u32::from(offset))
    }

    /// The shadow caster's view of this mesh: vertex and index slices, index
    /// count, stride, position offset, and group and normal offsets
    /// (`None` when the geoset has none).
    pub(crate) fn caster_layout(&self) -> CasterLayout<'_> {
        CasterLayout {
            vertices: &self.vertices,
            indices: &self.indices,
            index_count: self.index_count,
            stride: u32::from(self.key.stride),
            position_offset: u32::from(self.key.position_offset),
            group: (self.key.group_offset != 0).then_some(u32::from(self.key.group_offset)),
            normal: self.has_normal.then_some(u32::from(self.key.normal_offset)),
        }
    }

    /// This mesh's whole page and where the mesh starts in it
    /// (an indirect run binds the page; `dx9s::draw`).
    pub(crate) fn page_layout(&self) -> PageLayout<'_> {
        PageLayout {
            vertices: &self.page.vertices,
            indices: &self.page.indices,
            first_index: self.first_index,
            base_vertex: self.base_vertex,
        }
    }

    /// Whether the geoset carried a normal attribute.
    ///
    /// `false` means the fragment shader draws this mesh at **flat full
    /// colour, a fixed shade of 1.0**, which is
    /// brighter than anything the lit path can produce. Reported by the
    /// picture harness so a legitimate format case is legible in the image
    /// rather than inferred from its absence.
    #[must_use]
    pub fn has_normal(&self) -> bool {
        self.has_normal
    }

    /// Whether the geoset carried a texcoord set 0.
    ///
    /// `false` means the draw takes the untextured path **whatever atlas the
    /// caller names**: attribute 2 aliases the position, so sampling would
    /// read positions as UVs. Reported for the same reason
    /// [`GpuMesh::has_normal`] is — so a legitimate format case is legible in
    /// the picture instead of being inferred from it.
    #[must_use]
    pub fn has_texcoord(&self) -> bool {
        self.has_texcoord
    }

    /// Indices in the draw, after the LOD dedup rule.
    #[must_use]
    pub fn index_count(&self) -> u32 {
        self.index_count
    }

    /// A pipeline drawing this mesh with another stage pair: `build_pipeline`
    /// over this mesh's vertex layout at `state` (blend, depth, cull, and
    /// whether it is drawn after the air fog's apply), running
    /// `shaders` under `layout` — the DX9S translator's draw (`dx9s::draw`).
    /// Not the device's registry: the caller keeps what it builds.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the pipeline cannot be created.
    pub(crate) fn pipeline_with(
        &self,
        device: &RenderDevice,
        subpass: &Subpass,
        shaders: [&EntryPoint; 2],
        layout: &Arc<PipelineLayout>,
        state: (Option<Blend>, DepthRule, crate::FaceCull, bool),
    ) -> Result<Arc<GraphicsPipeline>, RenderError> {
        let (blend, depth, cull, air) = state;
        build_pipeline(
            device.device(),
            subpass,
            self.key.for_state(blend, depth, cull, air),
            shaders,
            layout,
        )
    }

    /// [`GpuMesh::pipeline_with`]'s key for `state`: two meshes with equal
    /// keys get equal pipelines over the same stages and layout.
    pub(crate) const fn pipeline_key_with(
        &self,
        (blend, depth, cull, air): (Option<Blend>, DepthRule, crate::FaceCull, bool),
    ) -> PipelineKey {
        self.key.for_state(blend, depth, cull, air)
    }
}

/// One instance of an instanced draw (`Scene::add_instance`, the foliage's
/// grass): its model matrix, and the opacity its keep fade gives it (scaling
/// the draw's own).
#[derive(Debug, Clone, Copy)]
pub struct DrawInstance {
    /// Model to world, replacing [`MeshDraw::transform`].
    pub transform: Transform,
    /// Multiplies [`DrawAlpha::opacity`].
    pub opacity: f32,
}

/// One part of one draw: a mesh, the atlas it samples, and the colour it
/// falls back to.
#[derive(Debug, Clone, Copy)]
pub struct MeshDraw<'a> {
    /// The uploaded geometry.
    pub mesh: &'a GpuMesh,
    /// Where this draw puts that geometry: its model→world transform.
    ///
    /// **Required, and [`Transform::IDENTITY`] has to be written.** There is no
    /// `Default` on [`Transform`] and none may be added: a forgotten transform
    /// draws every instance of a model **stacked at the origin**, which reads
    /// as *"the props did not load"* — a missing parameter wearing the costume
    /// of a decode failure. That is strictly worse than the defaulted light rig
    /// [`MeshPass::with_rig`] was hardened against, because a wrong rig at
    /// least draws something wrong in a way a viewer can see is wrong.
    ///
    /// One [`GpuMesh`] may be drawn many times with different transforms, and
    /// that is the point: 3,776 prop instances of 336 models are 337 uploads
    /// and 3,776 draws rather than 129.2 MB of baked vertices.
    pub transform: Transform,
    /// Straight RGB in `0.0..=1.0`, used when [`MeshDraw::atlas`] is `None`
    /// or the mesh has no texcoord. Distinct colours per part are what give
    /// the reverse-draw-order assertion teeth: with one flat colour, two
    /// overlapping parts produce identical images whether the depth buffer
    /// works or not.
    pub base_colour: [f32; 3],
    /// Which uploaded atlas this draw samples, or `None` to draw flat.
    ///
    /// **The caller decides this, and the renderer must not.** Which atlas a
    /// sub-model samples is authored **per material layer** in the model
    /// file: `mtl[0][layer] & 0x1F` selects one of the model's six blit-texture
    /// slots, and `eden_assets::composite::blit_slot_for` is the whole of the
    /// mapping. Nothing in `MeshDesc` carries it, nothing should, and a
    /// renderer that guessed would produce a picture in which every part is
    /// still drawn, still shaded and still correctly placed with the **wrong
    /// texels on it** — the one defect class the image cannot show.
    pub atlas: Option<AtlasId>,
    /// The framebuffer blend equation, or `None` to write the fragment
    /// unblended.
    ///
    /// **The caller decides this, and the renderer must not** — the same rule,
    /// and the same reason, as [`MeshDraw::atlas`]. It is
    /// `eden_assets::material::blend(ops[0])` for a single-pass material,
    /// mapped into this crate's own factors; nothing in `MeshDesc` carries it
    /// and nothing here can derive it.
    ///
    /// `None` is **op 0 and only op 0**. That is the whole disable rule: there
    /// is no enable bit and no material flag.
    pub blend: Option<Blend>,
    /// The alpha test to apply in the fragment shader, or `None` for no test.
    ///
    /// Vulkan has no fixed-function alpha test, so this is lowered into
    /// `mesh.frag` as a `discard` — which is what DXVK does with D3D9's, and
    /// is the one state here that does not map cleanly.
    ///
    /// **It rides in a push constant rather than in the pipeline cache key**,
    /// so the seven reachable references cost no extra pipelines. Only the
    /// blend equation is baked.
    pub alpha_test: Option<AlphaTest>,
    /// The depth state, resolved by the caller from the material
    /// ([`DepthRule`]). [`DepthRule::OPAQUE`] is the pre-rule behaviour.
    pub depth: DepthRule,
    /// Which render-queue bucket the draw sorts into ([`DrawBand`]). Read by
    /// `Scene::record`'s sort and by the bindless packer; the classic
    /// [`MeshPass::record`] draws in the order it is handed.
    pub band: DrawBand,
    /// This part's transform palette: **one matrix per vertex group, in group
    /// order, densely**, or `None` to place the whole part with
    /// [`MeshDraw::transform`] instead.
    ///
    /// `None` is what every unskinned subject passes — terrain, the sky shell,
    /// the props, every synthetic fixture. **That is what makes the palette
    /// additive**: a draw with no palette takes the `pc.model` branch it always
    /// took, and the pipeline, the cache key and the descriptor sets are
    /// unchanged.
    ///
    /// # `None` is a SAFE default here, unlike [`MeshDraw::transform`]'s
    ///
    /// [`Transform`] deliberately has no `Default`, because a forgotten
    /// transform stacks every instance at the origin and reads as a decode
    /// failure. A forgotten *palette* is not that: the part draws at its model
    /// transform. So this field is `Option` and the argument for the required
    /// one does not transfer — stated here so nobody "fixes" the asymmetry in
    /// either direction.
    ///
    /// # What it is indexed by
    ///
    /// The geoset's per-vertex **group index** at
    /// [`MeshDesc::group_offset`](eden_assets::model::MeshDesc::group_offset),
    /// relative to this draw's own window. **Not a bone id and not a
    /// `TransformId`** — see `mesh::palette`'s module docs for what
    /// a bone-indexed palette does to the picture.
    ///
    /// The caller composes it: `eden-client` collapses the geoset's
    /// `GroupTable` against a `Pose` through `eden_assets::model::combine` and
    /// hands [`crate::Scene::set_palette`] the slice of `core` arrays; the
    /// draw names where its rows are ([`PaletteRows`]), as every other pass
    /// that draws the part does. One record's draws share one buffer.
    ///
    /// A palette **shorter** than the geoset's group count is not refused
    /// here: the vertex stage clamps against the count actually uploaded, so
    /// the surplus groups draw at the last slot rather than reading another
    /// draw's rows. An **empty** one has no window.
    pub palette: Option<PaletteWindow<'a>>,
    /// The texture-stage program and its textures ([`StageMaterial`]), or
    /// `None` for [`StageProgram::LEGACY`] on [`MeshDraw::atlas`] -- what every
    /// draw did before. With `Some`, `atlas` is not read.
    pub stages: Option<&'a StageMaterial>,
    /// The face-cull mode, resolved by the caller from the material
    /// ([`crate::FaceCull`]); in the pipeline key.
    pub cull: crate::FaceCull,
    /// Which pass of its material this draw is: 0, or `k >= 1` for a later
    /// pass (`Scene::set_later_passes`). The bindless packer orders an opaque
    /// bucket by it before the pipeline, so a later pass never runs before its
    /// own pass 0 has written the depth its `EQUAL` test needs.
    pub pass: u8,
    /// The draw's opacity and cut half ([`DrawAlpha::FULL`]: drawn as
    /// before).
    pub alpha: DrawAlpha,
    /// The map lamps this draw takes: `crate::map_light::DrawLights::pack`
    /// ([`NO_LIGHTS`]: none).
    pub lights: [u32; 4],
}

/// A draw's light word with no lamp in it.
pub const NO_LIGHTS: [u32; 4] = [0; 4];

/// What a draw does to its alpha after the alpha test.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawAlpha {
    /// Scales the emitted alpha: below `1.0` fades a blended draw out (the
    /// cluster fade, `Scene::set_keep_fade`). NEGATIVE: the alpha
    /// is replaced by `|opacity|` before the tests (`Scene::set_opacity` on
    /// an unblended, untested part; `mesh.frag`).
    pub opacity: f32,
    /// The cut split (OURS): `0` keeps every
    /// fragment, `+t` only alpha `>= t` (the depth-writing solid half), `-t`
    /// only alpha `< t` (the OIT edge half).
    pub cut: f32,
    /// Which pass of the frame draws it (`crate::oit`).
    pub phase: DrawPhase,
}

impl DrawAlpha {
    /// Full opacity, no cut, the scene pass.
    pub const FULL: Self = Self {
        opacity: 1.0,
        cut: 0.0,
        phase: DrawPhase::Scene,
    };

    /// This alpha in [`DrawPhase::Late`] when `late`.
    #[must_use]
    pub const fn late_if(self, late: bool) -> Self {
        if late {
            Self {
                phase: DrawPhase::Late,
                ..self
            }
        } else {
            self
        }
    }
}

/// The frame's three passes around the OIT pair (`crate::oit`); a
/// record keeps them in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DrawPhase {
    /// The scene pass: opaque draws, the solid halves, the splices.
    Scene,
    /// The pair pass: edge halves.
    Oit,
    /// After the composite: every other translucent, in band order.
    Late,
}

/// The push block's / draw record's `extra` for `draw`, the `index`th of the
/// frame's draws: `x` opacity, `y` cut, `z` = 1 when its row is
/// `ONE / INVSRCALPHA` (premultiplied: the OIT pass does not scale its colour
/// by alpha again), `w` = `index`, its row in the light words (set 1
/// binding 6).
fn extra_of(draw: &MeshDraw<'_>, index: usize) -> [f32; 4] {
    let premultiplied = draw
        .blend
        .is_some_and(|b| b.src == BlendFactor::One && b.dst == BlendFactor::InvSrcAlpha);
    #[allow(
        clippy::cast_precision_loss,
        reason = "a frame's draw count is far below 2^24, exact in f32"
    )]
    let row = index as f32;
    [
        draw.alpha.opacity,
        draw.alpha.cut,
        if premultiplied { 1.0 } else { 0.0 },
        row,
    ]
}

/// A handle to an atlas uploaded through [`MeshPass::upload_atlas`].
///
/// Opaque: a caller cannot construct one, and it names an atlas **of the pass
/// that minted it**. Both halves are enforced — the index is private, and
/// `AtlasId::pass` is compared before it is used, so a handle from another
/// [`MeshPass`] resolves to no atlas rather than to that pass's atlas at the
/// same index.
///
/// Unforgeable alone means only that the index came from *some* pass: two
/// passes both start their `atlas_sets` at 0, so without the pass tag an
/// `AtlasId` handed to the wrong one would index cleanly into a **different**
/// atlas — a valid-looking handle naming the wrong texture, with correct
/// geometry and correct shading.
///
/// What it still does not promise: pass ids are minted per process and never
/// reused, so a handle outliving its pass is refused rather than resolved —
/// but nothing tells the holder *why* the part it names now draws flat.
///
/// A released slot is reused by a later upload under a new generation, so a
/// handle kept past its release names no atlas (`MeshPass::atlas_index`)
/// rather than the texture that took its slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AtlasId {
    /// Which [`MeshPass`] minted this, matched against [`MeshPass::id`].
    pass: u64,
    /// The index into that pass's atlas slots.
    index: usize,
    /// The slot's generation when this handle was minted.
    generation: u32,
}

impl AtlasId {
    /// The index this handle names inside the pass tagged `pass`, or `None`
    /// when it was minted by a different one.
    ///
    /// A free predicate rather than a method on [`MeshPass`] so it is
    /// testable with no device: the mismatch this exists to catch is
    /// arithmetic on two integers, and CI has no Vulkan ICD.
    const fn index_in(self, pass: u64) -> Option<usize> {
        if self.pass == pass {
            Some(self.index)
        } else {
            None
        }
    }
}

/// Mints the tag every [`MeshPass`] carries, so two passes in one process
/// never agree on an [`AtlasId`].
///
/// Monotonic and never reused: a recycled tag would revive exactly the
/// cross-pass confusion this exists to refuse, in the same way a released
/// atlas slot is reused only under a new generation.
static NEXT_PASS_ID: AtomicU64 = AtomicU64::new(0);

/// The pipeline cache key: everything the vertex input state depends on.
///
/// Keyed on all three and not on the stride alone. `position_offset` is `0`
/// for every layout the format can express — but the descriptor carries it as
/// a field *precisely so the renderer does not derive it from silence*, and a
/// cache keyed on less than the pipeline depends on returns the wrong
/// pipeline the day the assumption stops holding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct PipelineKey {
    stride: u16,
    position_offset: u16,
    /// `0` means "no group index": the aliasing case, by the same argument as
    /// `normal_offset` below — `Position` is pushed first at 12 bytes and
    /// `Group` immediately after it, so a real group offset is never `0`.
    ///
    /// **It is in the key because the vertex input state depends on it**, and
    /// that is the whole rule this type states. Two geosets differing only
    /// here would otherwise share a pipeline, and the second would select
    /// every vertex's bone matrix from the first one's four bytes — placed,
    /// shaded and wrong, which is the defect class an image cannot show.
    group_offset: u16,
    /// `0` means "no normal": the aliasing case. A real normal offset is
    /// never `0`, because `Position` is pushed first at 12 bytes.
    normal_offset: u16,
    /// `0` means "no texcoord set 0", by the same argument.
    texcoord0_offset: u16,
    /// Sets 1-3, `0` = absent: bound at locations 4-6 and sampled by a
    /// material stage's `texArray`, so the key and the vertex input widen together
    /// (`the_mesh_pass_keys_and_binds_texcoord_sets_1_to_3_together`).
    texcoord_sets: [u16; 5],
    /// The authored tangent and bitangent, `0` = absent: bound at locations
    /// 7-8 for the DX9S translator's tangent-space stage keys
    /// (`shaders/dx9s.vert`); `mesh.vert` does not read them.
    tangent_frame: [u16; 2],
    /// From [`MeshDraw::blend`], not from the mesh.
    ///
    /// **It is in the key because the pipeline bakes it.**
    /// `ColorBlendAttachmentState` is not dynamic state here — only the
    /// viewport is — so two draws differing only in their blend equation need
    /// two pipelines. A key that omitted it would hand the second draw the
    /// first one's pipeline and **silently ignore the equation**, which is the
    /// exact failure this type's own doc comment warns about one paragraph up.
    ///
    /// The alpha test is deliberately **not** here: it rides in a push
    /// constant, so its seven reachable references cost no pipelines.
    blend: Option<Blend>,
    /// From [`MeshDraw::depth`], for the reason `blend` is here: depth test,
    /// write and compare are baked into the pipeline.
    depth: DepthRule,
    /// From [`MeshDraw::cull`]: the rasterization state is baked too.
    cull: crate::FaceCull,
    /// [`GpuMesh::set_leaf`]: a depth-writing over row takes its alpha as
    /// sample coverage under MSAA; any other blends.
    leaf: bool,
    /// The draw comes after the air fog's apply
    /// (`crate::world_order::fogs_itself`) and may read the froxel volume;
    /// off, that code is not in the pipeline (`AIR_DRAW`). On for the pair
    /// and the glow whatever the band.
    air: bool,
}

impl PipelineKey {
    /// One key's size in a per-map key log
    /// ([`Self::to_log`]).
    pub(crate) const LOG_BYTES: usize = 30;

    /// The key as [`Self::LOG_BYTES`] bytes: the twelve offsets (`u16` LE),
    /// the blend's two `D3DBLEND` values (`0, 0` for none), the depth rule
    /// (test, write with [`Self::leaf`] as bit 1 and [`Self::air`] off as
    /// bit 2, compare) and the cull mode.
    pub(crate) fn to_log(self) -> [u8; Self::LOG_BYTES] {
        let mut out = [0_u8; Self::LOG_BYTES];
        let words = [
            self.stride,
            self.position_offset,
            self.group_offset,
            self.normal_offset,
            self.texcoord0_offset,
        ]
        .into_iter()
        .chain(self.texcoord_sets)
        .chain(self.tangent_frame);
        for (dst, w) in out.as_chunks_mut::<2>().0.iter_mut().zip(words) {
            *dst = w.to_le_bytes();
        }
        if let Some(b) = self.blend {
            out[24] = u8::try_from(b.src.d3d_value()).unwrap_or(0);
            out[25] = u8::try_from(b.dst.d3d_value()).unwrap_or(0);
        }
        out[26] = u8::from(self.depth.test);
        out[27] =
            u8::from(self.depth.write) | (u8::from(self.leaf) << 1) | (u8::from(!self.air) << 2);
        out[28] = match self.depth.func {
            DepthFunc::LessOrEqual => 0,
            DepthFunc::Equal => 1,
        };
        out[29] = match self.cull {
            crate::FaceCull::None => 0,
            crate::FaceCull::Ccw => 1,
            crate::FaceCull::Cw => 2,
        };
        out
    }

    /// [`Self::to_log`]'s inverse; `None` for bytes no key writes.
    pub(crate) fn from_log(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; Self::LOG_BYTES] = bytes.try_into().ok()?;
        let pairs = bytes.as_chunks::<2>().0;
        let w = |i: usize| pairs.get(i).map_or(0, |&p| u16::from_le_bytes(p));
        let blend = match (bytes[24], bytes[25]) {
            (0, 0) => None,
            (src, dst) => Some(Blend::from_d3d(u32::from(src), u32::from(dst))?),
        };
        let flag = |b: u8| match b {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        };
        let depth = DepthRule {
            test: flag(bytes[26])?,
            write: bytes[27] & 1 != 0,
            func: match bytes[28] {
                0 => DepthFunc::LessOrEqual,
                1 => DepthFunc::Equal,
                _ => return None,
            },
        };
        let leaf = bytes[27] & 2 != 0;
        let air = !flag(bytes[27] >> 2)?;
        let cull = match bytes[29] {
            0 => crate::FaceCull::None,
            1 => crate::FaceCull::Ccw,
            2 => crate::FaceCull::Cw,
            _ => return None,
        };
        Some(Self {
            stride: w(0),
            position_offset: w(1),
            group_offset: w(2),
            normal_offset: w(3),
            texcoord0_offset: w(4),
            texcoord_sets: [w(5), w(6), w(7), w(8), w(9)],
            tangent_frame: [w(10), w(11)],
            blend,
            depth,
            cull,
            leaf,
            air,
        })
    }

    /// This key for a draw that is no leaf (one that fades as a whole).
    pub(crate) const fn without_leaf(self) -> Self {
        Self {
            leaf: false,
            ..self
        }
    }

    /// The same vertex layout, at the caller's blend equation.
    ///
    /// The layout half comes from the mesh and is fixed when it is uploaded;
    /// this half is per draw, because one uploaded mesh may legitimately be
    /// drawn with different materials.
    #[cfg(test)]
    const fn with_blend(self, blend: Option<Blend>) -> Self {
        Self { blend, ..self }
    }

    /// The same key at a draw's blend, depth AND cull: the whole per-draw half.
    /// A leaf that fades blends: coverage would draw it as dots.
    const fn for_draw(self, draw: &MeshDraw<'_>) -> Self {
        let air = crate::world_order::fogs_itself(draw.band);
        let key = self.for_state(draw.blend, draw.depth, draw.cull, air);
        if draw.alpha.opacity >= 1.0 {
            key
        } else {
            key.without_leaf()
        }
    }
}

/// Shared geometry storage every [`GpuMesh`] is sub-allocated from.
///
/// Freed when its last mesh drops: each mesh holds an `Arc` of its page (and
/// its slices hold the buffers), so a cleared subject gives its pages back
/// without bookkeeping. Only the page currently being filled
/// ([`MeshPass::open_page`]) is held by the pass itself.
#[derive(Debug)]
pub(crate) struct Page {
    vertices: Subbuffer<[u8]>,
    indices: Subbuffer<[u16]>,
}

/// The page [`MeshPass::upload_mesh`] is currently filling, and how much of it
/// is used.
#[derive(Debug)]
struct OpenPage {
    page: Arc<Page>,
    vertex_used: u64,
    index_used: u64,
}

/// The 3D pass: one pipeline per vertex layout, one uniform buffer per frame.
#[derive(Debug)]
pub struct MeshPass {
    /// This pass's tag, minted from [`NEXT_PASS_ID`]. Every [`AtlasId`] it
    /// hands out carries it, and [`AtlasId::index_in`] refuses the ones that
    /// do not.
    id: u64,
    device: RenderDevice,
    subpass: Subpass,
    /// `subpass`'s compatibility class in the device's
    /// [`registry::MeshPipelines`]: part of every pipeline this pass asks for.
    class: usize,
    /// The keys [`MeshPass::prepare_pipelines`]
    /// asked for since [`MeshPass::clear_pipeline_log`], in first-ask order.
    asked: std::sync::Mutex<Vec<(Program, PipelineKey)>>,
    /// The device's bindless program's layout (`registry::MeshProgram`),
    /// shared with every other pass so any pass's pipeline binds this pass's
    /// set 1 (the classic layout is gone).
    layout: Arc<PipelineLayout>,
    /// [`MeshPass::set_async_builds`]; `None`: as the device says
    /// (`MeshPipelines::records_off_thread`).
    async_builds: Option<bool>,
    /// Where the record under way draws what glows and lights the world
    /// ([`MeshPass::record_glow`]).
    glow: Option<Subpass>,
    /// The rig buffer, kept so a descriptor set can be built per atlas
    /// without re-uploading it. Set 0 carries the rig **and** the atlas, so
    /// there is one set per atlas and they share this binding.
    rig_buffer: Subbuffer<LightRig>,
    /// The camera buffer at set 0 binding 2, shared by every descriptor set
    /// exactly as `rig_buffer` is, and rewritten once per [`MeshPass::record`].
    ///
    /// One buffer and not a ring: a frame still on the GPU may read it (two
    /// frames in flight), so every write goes through
    /// `RenderDevice::frame_gate` (`write_with` / `write_value`), which waits
    /// for the held frame or defers the write past it (`crate::frame_gate`).
    /// A direct `Subbuffer::write` here would meet an access conflict, as
    /// [`MeshPass::set_rig`]'s would.
    camera_buffer: Subbuffer<CameraUniform>,
    /// [`CameraUniform::sway`], written with the camera each frame.
    sway: [f32; 4],
    /// [`CameraUniform::air`], written with the camera
    /// each frame ([`MeshPass::set_air_fog`]).
    air: [[f32; 4]; 6],
    /// The froxel volume beside it, in set 1.
    air_volume: crate::fog::volume::AirVolume,
    /// Counts the volumes bound ([`MeshPass::particle_generation`]).
    air_generation: u64,
    /// The haze [`MeshPass::set_fog`] last wrote (operands, colour), for a
    /// reflection spare's camera uniform (`mesh::reflect`).
    fog: ([f32; 4], [f32; 4]),
    sampler: Arc<Sampler>,
    /// [`addressed_samplers`]: `[0]` is `sampler`. The bindless set holds
    /// all four (a stage picks by its address code).
    addressed: [Arc<Sampler>; ADDRESS_CODES],
    /// The opaque white 1x1 an untextured slot samples: element 0 of every
    /// bindless texture array (`mesh::bindless`), the atlases after it.
    white_view: Arc<vulkano::image::view::ImageView>,
    /// The mesh viewport's top-left, framebuffer pixels: `[0, 0]` except while
    /// a UI viewport slot records (`ui_viewport`).
    viewport_origin: [f32; 2],
    atlas_views: Vec<Arc<vulkano::image::view::ImageView>>,
    /// Per atlas, beside `atlas_views`: whether its image is **settled** —
    /// uploaded by its own submission that was waited for, and never written
    /// by a frame. The bindless array tracks only the unsettled ones
    /// (`mesh::bindless`, `crate::untracked` I1-I4).
    atlas_settled: Vec<bool>,
    /// Per atlas slot, beside `atlas_views`: bumped when the slot is released,
    /// so the handles minted before no longer resolve.
    atlas_generations: Vec<u32>,
    /// Released atlas slots, reused by the next uploads.
    free_atlases: Vec<usize>,
    /// Bumped by each `MeshPass::replace_atlas_now`
    /// (`upload`): the holders of atlas views compare it.
    atlas_generation: u64,
    /// New images uploaded for atlases (by index) and not
    /// yet their views (`MeshPass::commit_prepared_atlases`, `upload`).
    prepared_atlases: Vec<(usize, Arc<vulkano::image::view::ImageView>)>,
    /// Atlases made but not uploaded yet ([`MeshPass::queue_atlas`]): the
    /// next frame's start submits their copies (`upload`).
    queued_atlases: Vec<(AtlasId, crate::texture::StagedImage)>,
    /// Queued atlases submitted: settled at the next submit, after that
    /// frame's fence (`upload`).
    submitted_atlases: Vec<AtlasId>,
    /// The bindless record's state, built on first use.
    bindless: Option<Box<bindless::Bindless>>,
    /// **Set 1 binding 0: every draw's transform palette in the frame, packed
    /// end to end.** One buffer for the whole pass, not one per draw — each
    /// draw names its own window with a base and a count in
    /// its draw record's `pal` (`mesh::bindless` `DrawData`), so set 1 is a *constant* of the pass
    /// rather
    /// than a per-draw descriptor.
    ///
    /// Vulkan does require every set the pipeline declares to be bound on every
    /// draw, and this **is** a valid set 1 for the no-palette draws too. They
    /// bind the same complete set and select `pc.model` with `pal.x == 0`.
    ///
    /// The draws' own buffer ([`PaletteRows`]), [`MeshPass::palette_set`]
    /// rebuilt when it is another one, so the bound is the **device's**
    /// rather than a literal in the shader.
    palette_buffer: Subbuffer<[[f32; 4]]>,
    /// The descriptor set naming [`MeshPass::palette_buffer`] at set 1
    /// binding 0 and [`MeshPass::stage_buffer`] at binding 1. Rebuilt when
    /// either grows, and bound on **every** draw.
    palette_set: Arc<DescriptorSet>,
    /// Bumped when a set 1 input both records share changes (the map lamps,
    /// the shadow, the cluster light): the water reflection's spare rebuilds
    /// its set 1 only then (`ReflectSpare`).
    shared_set_one: u64,
    /// **Set 1 binding 1: the frame's stage programs**,
    /// two `uvec4` per record ([`StageProgram::words`]); record 0 is
    /// [`StageProgram::LEGACY`]'s and a draw names its record in `pal.w`.
    stage_buffer: Subbuffer<[[u32; 4]]>,
    /// **Set 1 binding 5: the map's lamps** ([`MeshPass::set_map_lights`]).
    map_lights: Subbuffer<[crate::map_light::MapLightGpu]>,
    /// **Set 1 binding 6: each draw's lamp word** this frame
    /// ([`MeshDraw::lights`]), indexed by `extra.w`.
    light_words: Subbuffer<[[u32; 4]]>,
    /// The bindless world pass's kept untracked runs
    /// (`crate::untracked::Reuse`).
    reuse: crate::untracked::Reuse,
    /// The direct-record reference ([`MeshPass::set_direct_record`]): the
    /// bindless path in caller order, one `draw_indexed` per draw.
    direct: bool,
    /// A test's lower texture-array capacity
    /// ([`MeshPass::set_texture_capacity`]); `None`, the device's.
    texture_cap: Option<u32>,
    /// Whether the stage records ask for the per-stage 0-1 clamp: read from
    /// [`STAGE_CLAMP_ENV`] at construction, [`MeshPass::set_stage_clamp`].
    stage_clamp: StageClamp,
    /// **Set 1 bindings 2-3: the sun shadow**. A BAKED-mode
    /// placeholder until [`MeshPass::set_shadow`]: the pre-shadow picture.
    shadow: ShadowReceiver,
    /// **Set 1 bindings 9-10: the grass's cluster light texture** (the map's
    /// terrain bake and its texgen; [`MeshPass::set_cluster_light`]). The
    /// fully-lit 1x1 until a map supplies one.
    cluster: buffers::ClusterLight,
    /// The pipelines this pass has used, by program and key: a memo of the
    /// device's ([`registry::MeshPipelines`]), so a frame does not take the
    /// registry's lock per key. A test pass (`shared == false`) builds its own
    /// here instead.
    pipelines: HashMap<(Program, PipelineKey), Arc<GraphicsPipeline>>,
    /// What the last [`MeshPass::record`] did. See [`RecordStats`].
    stats: RecordStats,
    /// The geometry page [`MeshPass::upload_mesh`] is filling. A `Mutex`
    /// because `upload_mesh` takes `&self`; nothing holds it across a call.
    open_page: std::sync::Mutex<Option<OpenPage>>,
}

/// What one [`MeshPass::record`] did: the draws it was handed, the ones it
/// recorded, the state binds they cost, and the CPU time the call took.
///
/// A measurement, not behaviour: it exists so a frame-time report can say
/// where the time went (`EDEN_BENCH`, `eden-cli`'s `map_shot`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecordStats {
    /// Draws the caller handed in.
    pub draws: usize,
    /// Draws actually recorded.
    pub recorded: usize,
    /// Parts `Scene::record` culled before handing the draws over. `0` from
    /// `MeshPass` itself, which draws what it is given.
    pub culled: usize,
    /// `bind_pipeline_graphics` calls.
    pub pipeline_binds: usize,
    /// `bind_descriptor_sets` calls.
    pub set_binds: usize,
    /// `bind_vertex_buffers` + `bind_index_buffer` pairs.
    pub buffer_binds: usize,
    /// Draw COMMANDS recorded: one per `draw_indexed_indirect` call
    /// ([`MeshPass::record_bindless`]), whatever the draws each carries; an
    /// untracked secondary (`crate::untracked`) counts as one.
    pub commands: usize,
    /// The bindless texture array's length (the white texel + atlases).
    /// vulkano tracks every element on every indirect
    /// draw and again at `build`, so record time scales with it.
    pub textures: usize,
    /// Wall time of the whole call, CPU side.
    pub cpu: std::time::Duration,
    /// Untracked runs executed from the last frame's
    /// lists (`crate::untracked::Reuse`).
    pub runs_kept: usize,
    /// Untracked runs recorded this frame.
    pub runs_recorded: usize,
    /// Per-draw records written on the bindless path
    /// (one per instance of an instanced draw).
    pub instances: usize,
}

/// `CameraUniform::view_rows` before the first camera: the identity.
const IDENTITY_VIEW_ROWS: [[f32; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

impl MeshPass {
    /// Builds the pass for `subpass`, which **must have a depth attachment**
    /// — use [`OffscreenTarget::with_depth`](crate::OffscreenTarget::with_depth).
    ///
    /// The light rig is written once here, into a uniform buffer at set 0
    /// binding 0. It is game data (`light.rs`), already normalised and
    /// sense-resolved in Rust.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any shader, layout, allocation or
    /// descriptor failure.
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        Self::with_rig(device, subpass, rig_uniform())
    }

    /// The same pass with a caller-supplied rig: a test can render the same
    /// frame twice with the light direction negated, without a second pipeline.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::new`].
    pub fn with_rig(
        device: &RenderDevice,
        subpass: &Subpass,
        rig: LightRig,
    ) -> Result<Self, RenderError> {
        let pipelines = device.mesh_pipelines();
        let layout = Arc::clone(&pipelines.program(Program::Bindless)?.layout);

        let rig_buffer = uniform_buffer(device, rig, "light rig")?;
        // Allocated with an identity view-projection rather than left
        // uninitialised. A pass that has never recorded still has a valid
        // descriptor, and if a caller ever bound one without recording, an
        // identity draws the model in clip space -- visibly wrong -- rather
        // than reading whatever the allocator handed over.
        let camera_buffer = uniform_buffer(
            device,
            CameraUniform {
                view_proj: IDENTITY_MAT4,
                // Fog OFF, and it is the identity rather than a plausible haze:
                // `f == 1` everywhere makes the blend a no-op, so a pass nobody
                // fogs draws exactly what it drew before fog existed.
                fog_params: NO_FOG,
                // Black, and unread while `fog_params` is `NO_FOG`. Black rather
                // than something plausible so that a colour which IS read —
                // because the params were set and this was not — shows up as
                // props going dark in the distance rather than as slightly wrong
                // ones.
                fog_colour: [0.0; 4],
                view_rows: IDENTITY_VIEW_ROWS,
                sway: [0.0; 4],
                air: AIR_FOG_OFF,
                air_volume: [0.0; 4],
            },
            "camera",
        )?;

        // The untextured slot's texture: one opaque white texel. Uploaded
        // here, with its own one-shot submit, because a `MeshPass` must be
        // able to record a draw the moment it exists and Vulkan will not let
        // an undefined descriptor be bound. One 4-byte copy at construction.
        let addressed = addressed_samplers(device)?;
        let [sampler, ..] = addressed.clone();
        let white_view = white_texel(device)?;

        // One row, never read: a pass that has never recorded still needs a
        // complete set 1, and every draw in a frame with no skinned part
        // carries `pal.x == 0`. `record` grows this the first time a palette
        // arrives.
        let palette = palette_buffer(device, &[[0.0; 4]])?;
        let stage_clamp = StageClamp::from_env();
        let stage_table = stage_buffer(device, &legacy_record(stage_clamp))?;
        let shadow = ShadowReceiver::placeholder(device)?;
        let map_lights = crate::map_light::map_light_table(device, &[])?;
        let light_words = stage_buffer(device, &[NO_LIGHTS])?;
        let cluster = buffers::ClusterLight::fully_lit(device)?;
        let air_volume = device.no_air_volume()?;
        let palette_set = palette_descriptor_set(
            device,
            &layout,
            (&palette, &stage_table),
            (&map_lights, &light_words),
            (&shadow, &cluster, &air_volume),
        )?;

        Ok(Self {
            id: NEXT_PASS_ID.fetch_add(1, Ordering::Relaxed),
            device: device.clone(),
            subpass: subpass.clone(),
            class: pipelines.class_of(subpass),
            layout,
            async_builds: None,
            glow: None,
            asked: std::sync::Mutex::new(Vec::new()),
            rig_buffer,
            camera_buffer,
            sway: [0.0; 4],
            air: AIR_FOG_OFF,
            air_volume,
            air_generation: 0,
            fog: (NO_FOG, [0.0; 4]),
            sampler,
            addressed,
            white_view,
            viewport_origin: [0.0, 0.0],
            atlas_views: Vec::new(),
            atlas_settled: Vec::new(),
            atlas_generations: Vec::new(),
            free_atlases: Vec::new(),
            atlas_generation: 0,
            prepared_atlases: Vec::new(),
            queued_atlases: Vec::new(),
            submitted_atlases: Vec::new(),
            bindless: None,
            palette_buffer: palette,
            palette_set,
            shared_set_one: 0,
            stage_buffer: stage_table,
            map_lights,
            light_words,
            reuse: crate::untracked::Reuse::default(),
            direct: false,
            texture_cap: None,
            stage_clamp,
            shadow,
            cluster,
            pipelines: HashMap::new(),
            stats: RecordStats::default(),
            open_page: std::sync::Mutex::new(None),
        })
    }

    /// The subpass this pass draws in.
    pub(crate) const fn subpass(&self) -> &Subpass {
        &self.subpass
    }

    /// Where this pass's viewport sits on its target
    /// (`MeshPass::set_viewport_origin`).
    pub(crate) const fn viewport_origin(&self) -> [f32; 2] {
        self.viewport_origin
    }

    /// Draws into `subpass` (another sample count, `crate::antialias`) from
    /// here on: its compatibility class is looked up again and every
    /// pipeline is asked of the registry anew.
    pub(crate) fn set_subpass(&mut self, subpass: &Subpass) {
        self.class = self.device.mesh_pipelines().class_of(subpass);
        self.subpass = subpass.clone();
        self.pipelines.clear();
    }

    /// Sets the per-stage clamp the next [`MeshPass::record`] packs into the
    /// stage records (default [`StageClamp::from_env`]).
    pub const fn set_stage_clamp(&mut self, clamp: StageClamp) {
        self.stage_clamp = clamp;
    }

    /// The per-stage clamp the stage records carry.
    #[must_use]
    pub const fn stage_clamp(&self) -> StageClamp {
        self.stage_clamp
    }

    /// Overwrites the light rig **in the uniform buffer the pass already
    /// holds**, leaving the pass, its pipelines, its descriptor sets and every
    /// [`AtlasId`] it has handed out valid.
    ///
    /// # An UPDATE is not a DEFAULT, and the distinction is the whole reason
    /// this is a second method rather than a relaxation of the first
    ///
    /// [`MeshPass::with_rig`]'s `rig` stays **required**, and so does
    /// [`Scene::new`](crate::Scene::new)'s. The defect those parameters exist
    /// to prevent is a rig **nobody supplied**: [`MeshPass::new`] delegates to
    /// [`rig_uniform`], which is the pregame character doll's two directionals
    /// over [`DIAGNOSTIC_AMBIENT`](crate::light::DIAGNOSTIC_AMBIENT) with no
    /// omni lights, and every window drew under it while the scene-lit path
    /// sat built and tested one call away. **That defect is invisibility at a
    /// call site**, and this method cannot reintroduce it: a caller that never
    /// calls it keeps the rig it was obliged to pass, never one this crate
    /// chose. A default answers *"what if nobody said?"*; this answers *"what
    /// if the answer changed?"* — and the second question is real, because one
    /// window can draw two chapters and each has its own ambient and its own
    /// omni lights.
    ///
    /// # Why the buffer is rewritten rather than the pass rebuilt
    ///
    /// A rebuilt pass mints a new tag from `NEXT_PASS_ID`, so every [`AtlasId`]
    /// already issued would resolve to nothing and **every textured part would
    /// silently draw flat** — the environment's 22 textures and the character's
    /// 2 composite atlases at once. The rig is 224 bytes in a host-visible
    /// buffer that the untextured set and every atlas set share by clone, so
    /// writing it through changes what every existing descriptor already points
    /// at and invalidates nothing.
    ///
    /// # It fails rather than races
    ///
    /// A frame still on the GPU may read the rig (two frames in flight), and
    /// vulkano's `Subbuffer::write` refuses while it does. So the write goes
    /// through `RenderDevice::frame_gate`, which waits for the held frame or
    /// defers the write past it (`crate::frame_gate`); it never tears a
    /// uniform under a frame in flight.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the uniform buffer cannot be written —
    /// unmappable memory, or an access conflict with work still in flight.
    pub fn set_rig(&mut self, rig: LightRig) -> Result<(), RenderError> {
        // A frame in flight may still read it (`frame_gate`;
        // Deferred past it).
        self.device.frame_gate().write_value(
            &self.rig_buffer,
            rig,
            "write the light rig uniform buffer",
        )
    }

    /// Swaps in `shadow` as this pass's receiver without
    /// rebuilding the main set 1, returning the one it held: the probe's
    /// faces record through their spares with [`ShadowReceiver::for_faces`]
    /// and swap the main one back.
    pub(crate) fn swap_receiver(&mut self, shadow: ShadowReceiver) -> ShadowReceiver {
        std::mem::replace(&mut self.shadow, shadow)
    }

    /// The receiver this pass binds.
    pub(crate) const fn receiver(&self) -> &ShadowReceiver {
        &self.shadow
    }

    /// Binds a sun shadow map, rebuilding set 1. Both paths bind
    /// that one set, so nothing else changes.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the set cannot be built.
    pub fn set_shadow(&mut self, shadow: ShadowReceiver) -> Result<(), RenderError> {
        self.shadow = shadow;
        self.shared_set_one = self.shared_set_one.wrapping_add(1);
        self.rebuild_set_one()
    }

    /// Uploads the map's lamps (set 1 binding 5) and rebuilds set 1.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the table or the set cannot be built.
    pub fn set_map_lights(
        &mut self,
        lights: &[crate::map_light::MapLightGpu],
    ) -> Result<(), RenderError> {
        self.map_lights = crate::map_light::map_light_table(&self.device, lights)?;
        self.shared_set_one = self.shared_set_one.wrapping_add(1);
        self.rebuild_set_one()
    }

    /// Set 1 over the pass's current buffers and shadow.
    fn rebuild_set_one(&mut self) -> Result<(), RenderError> {
        self.palette_set = palette_descriptor_set(
            &self.device,
            &self.layout,
            (&self.palette_buffer, &self.stage_buffer),
            (&self.map_lights, &self.light_words),
            (&self.shadow, &self.cluster, &self.air_volume),
        )?;
        Ok(())
    }

    /// Binds the map's terrain bake as the grass's cluster light texture
    /// (set 1 bindings 9-10): `plate` the terrain's own plate array and
    /// sampler, `placement` / `grid` its `TerrainEnv::lightmap_placement` /
    /// `lightmap_grid`, and rebuilds set 1.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the texgen uniform or the set cannot be built.
    pub fn set_cluster_light(
        &mut self,
        plate: (Arc<ImageView>, Arc<Sampler>),
        (placement, grid): ([f32; 4], [f32; 4]),
    ) -> Result<(), RenderError> {
        self.cluster = buffers::ClusterLight::new(&self.device, plate, (placement, grid))?;
        self.shared_set_one = self.shared_set_one.wrapping_add(1);
        self.rebuild_set_one()
    }

    /// Writes this frame's lamp words, one per draw in `draws`' order,
    /// growing the buffer (and set 1) when the frame needs more.
    fn upload_light_words(&mut self, draws: &[MeshDraw<'_>]) -> Result<(), RenderError> {
        let words: Vec<[u32; 4]> = draws.iter().map(|draw| draw.lights).collect();
        if words.is_empty() {
            return Ok(());
        }
        let needed = u64::try_from(words.len()).unwrap_or(u64::MAX);
        if needed > self.light_words.len() {
            self.light_words = stage_buffer(&self.device, &words)?;
            return self.rebuild_set_one();
        }
        // Behind the frame gate.
        self.device.frame_gate().write_prefix(
            &self.light_words,
            words,
            "write the draw light words",
        )
    }

    /// Slot `atlas`'s view and the pass sampler, for the shadow caster's
    /// cut-out test. `None` for a handle from another pass.
    pub(crate) fn atlas_view(&self, atlas: AtlasId) -> Option<(&Arc<ImageView>, &Arc<Sampler>)> {
        let index = self.atlas_index(atlas)?;
        self.atlas_views
            .get(index)
            .map(|view| (view, &self.sampler))
    }

    /// The white texel's view: what a released atlas's element holds.
    pub(crate) const fn white_view(&self) -> &Arc<ImageView> {
        &self.white_view
    }

    /// Whether `atlas`'s image is settled (`MeshPass::atlas_settled`);
    /// `false` for a handle from another pass.
    pub(crate) fn atlas_settled(&self, atlas: AtlasId) -> bool {
        self.atlas_index(atlas)
            .and_then(|index| self.atlas_settled.get(index))
            .copied()
            .unwrap_or(false)
    }

    /// The camera uniform (fog operands and colour included) at `binding`,
    /// for a pass that fogs as this one does (`scene::particles`).
    pub(crate) fn camera_descriptor(&self, binding: u32) -> WriteDescriptorSet {
        WriteDescriptorSet::buffer(binding, self.camera_buffer.clone())
    }

    /// The froxel volume that uniform's draws read, at `binding`.
    pub(crate) fn air_volume_descriptor(&self, binding: u32) -> WriteDescriptorSet {
        WriteDescriptorSet::image_view_sampler(
            binding,
            Arc::clone(&self.air_volume.view),
            Arc::clone(&self.air_volume.sampler),
        )
    }

    /// Changes with whatever the particles' sets hold: an atlas, the volume.
    pub(crate) const fn particle_generation(&self) -> u64 {
        self.atlas_generation.wrapping_add(self.air_generation)
    }

    /// Sets the map's **haze**: the two `MAD` operands and the colour.
    ///
    /// `fog_params` is `HazeRecord::fog_params`' four — `xy` the depth `MAD`,
    /// `f = z_view * x + y`, clamped, `1` = clear; `zw` the height haze — and
    /// `[0, 1, 0, 0]` turns fog off and is not a sentinel. Both as plain
    /// primitives, because `eden-assets`'
    /// `HazeRecord` may not be named here.
    ///
    /// **Hand this the SAME pair and the SAME colour the terrain gets.** The game's
    /// sky, ground and props all fog to one map haze colour and the horizon
    /// is continuous by construction; sourcing a prop's haze separately from the
    /// ground's shows up as a halo around distant props. `eden_cli::map_frame`
    /// is the one place that pair is chosen.
    ///
    /// **Per map, not per frame** — the same rate as [`MeshPass::set_rig`], and
    /// unlike the view-projection, which `record` rewrites. Both live in the
    /// camera uniform and `record` assigns only its matrix field, so a fog set
    /// once survives every later frame.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the uniform buffer cannot be written.
    pub fn set_fog(
        &mut self,
        fog_params: [f32; 4],
        fog_colour: [f32; 4],
    ) -> Result<(), RenderError> {
        // A frame in flight may still read it (`frame_gate`;
        // Deferred past it).
        self.fog = (fog_params, fog_colour);
        self.device.frame_gate().write_with(
            &self.camera_buffer,
            "write the camera uniform buffer",
            move |held| {
                held.fog_params = fog_params;
                held.fog_colour = fog_colour;
            },
        )
    }

    /// The fog [`MeshPass::set_fog`] last set: `(params, colour RGBA)`.
    #[must_use]
    pub fn fog(&self) -> ([f32; 4], [f32; 4]) {
        self.fog
    }

    /// The next frame's air fog for the draws that fog
    /// themselves (`crate::fog::FogPass::air_terms`); `None` is off.
    /// `volume`: the froxel volume they read instead while there is one.
    pub(crate) fn set_air_fog(
        &mut self,
        air: Option<[[f32; 4]; 6]>,
        volume: Option<crate::fog::volume::AirVolume>,
    ) -> Result<(), RenderError> {
        self.air = air.unwrap_or(AIR_FOG_OFF);
        let volume = match volume {
            Some(volume) => volume,
            None => self.device.no_air_volume()?,
        };
        let same = Arc::ptr_eq(&volume.view, &self.air_volume.view);
        self.air_volume = volume;
        if same {
            return Ok(());
        }
        self.air_generation = self.air_generation.wrapping_add(1);
        self.shared_set_one = self.shared_set_one.wrapping_add(1);
        self.rebuild_set_one()
    }

    /// The next frame's cluster sway constants (`CameraUniform::sway`).
    pub fn set_sway(&mut self, sway: [f32; 4]) {
        self.sway = sway;
    }
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "the `Transform` cases below compare arrays of f32 EXACTLY, on \
              purpose: every input is a small integer or an exact power of \
              two, so each result is representable and a tolerance would let \
              a transposed or mis-scaled matrix pass. `scene.rs`'s test module \
              takes the same grant for the same reason"
)]
mod tests;
