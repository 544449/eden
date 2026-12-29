//! The casters a host hands the map, the caster statistics, and the push
//! blocks and pipeline keys the caster pass records with.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, Subbuffer},
    image::{sampler::Sampler, view::ImageView},
};

use super::indirect;

/// One rigid caster draw. The caller decides what casts (the module docs list
/// the rules); this records it.
#[derive(Debug, Clone)]
pub struct ShadowCaster<'a> {
    /// The vertex bytes (a slice, bound as-is).
    pub vertices: &'a Subbuffer<[u8]>,
    /// The `u16` indices.
    pub indices: &'a Subbuffer<[u16]>,
    /// Indices to draw.
    pub index_count: u32,
    /// Vertex stride, bytes.
    pub stride: u32,
    /// Offset of the `vec3` position, bytes.
    pub position_offset: u32,
    /// Model to world, column-major.
    pub model: [[f32; 4]; 4],
    /// World box, for culling against the light box.
    pub bounds: ([f32; 3], [f32; 3]),
    /// `false` for a posed part whose box does not follow its palette: never
    /// culled, as the colour pass never culls it.
    pub cullable: bool,
    /// The part's alpha test, when it cuts a silhouette.
    pub cutout: Option<ShadowCutout<'a>>,
    /// The colour pass's palette, for a posed part; `model` is then
    /// unused.
    pub posed: Option<ShadowPalette<'a>>,
    /// Offset of the `vec3` vertex normal, bytes, when the geoset carries
    /// one: the prepass writes it to its normal target.
    pub normal_offset: Option<u32>,
    /// A living agent's part (the cut applies).
    pub agent: bool,
    /// The faces the colour pass discards: the camera's prepasses
    /// ([`MapKind::culls`]) discard them too, the sun's maps none.
    pub cull: crate::FaceCull,
    /// The model's `.dat` file id, when the scene knows it;
    /// debug builds only.
    #[cfg(debug_assertions)]
    pub model_file: Option<u32>,
}

/// The maps that take a gathered caster: bit `c` the sun's `c`th box,
/// [`IN_VIEW`] the camera's prepass.
pub(crate) type Takers = u8;

/// [`Takers`]' bit for the camera's prepass, past every box's.
pub(crate) const IN_VIEW: Takers = 1 << 7;
const _: () = assert!(
    super::fit::MAX_CASCADES < 8,
    "a box's bit would be the camera's"
);

/// The bit of the sun's `c`th box.
pub(crate) fn box_bit(c: usize) -> Takers {
    1_u8.unbounded_shl(u32::try_from(c).unwrap_or(u32::MAX)) & !IN_VIEW
}

/// What one walk over the scene's casters gathered (`Scene::gather_casters`).
#[derive(Debug, Default)]
pub(crate) struct Gathered<'a> {
    /// In part order.
    pub(crate) casters: Vec<ShadowCaster<'a>>,
    /// Who takes each of them, one to a caster.
    pub(crate) takers: Vec<Takers>,
    /// The placements no box of the sun took, rigid and posed.
    pub(crate) culled: [u32; 2],
}

impl<'a> Gathered<'a> {
    /// Adds `more` after what is here.
    pub(crate) fn extend(&mut self, more: Gathered<'a>) {
        self.casters.extend(more.casters);
        self.takers.extend(more.takers);
        for (total, n) in self.culled.iter_mut().zip(more.culled) {
            *total = total.saturating_add(n);
        }
    }

    /// The casters with their takers, as a map records them.
    pub(crate) fn taken(&self) -> TakenCasters<'_> {
        (&self.casters, &self.takers)
    }
}

/// Casters and, one to each, who takes it.
pub(crate) type TakenCasters<'a> = (&'a [ShadowCaster<'a>], &'a [Takers]);

/// The camera prepass's half of a gather.
#[derive(Clone, Copy)]
pub(crate) struct ViewWalk<'a> {
    /// The prepass kept its rigid casters' plan: the posed ones alone.
    pub(crate) posed_only: bool,
    /// Whether a world box can be in view.
    pub(crate) seen: &'a (dyn Fn(([f32; 3], [f32; 3])) -> bool + Sync),
}

/// The sun's half of a gather.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SunWalk<'a> {
    /// The map kept its rigid casters' lists: the posed ones alone.
    pub(crate) posed_only: bool,
    pub(crate) frames: &'a [super::uniform::ShadowFrame],
    /// How far living agents cast (`None`: everywhere).
    pub(crate) agents: Option<super::cull::AgentCut>,
}

/// The translucent casters of one part (`Scene::translucent_groups`):
/// the caster once, every placement a cascade may keep as an instance.
#[derive(Debug, Clone)]
#[allow(
    clippy::type_complexity,
    reason = "matrix and box per placement, as documented"
)]
pub(crate) struct TranslucentGroup<'a> {
    /// The part's index in the scene: the draw order across groups.
    pub(crate) order: usize,
    /// The part as a caster; `model` and `bounds` are its first placement's.
    pub(crate) caster: ShadowCaster<'a>,
    /// Model to world (column-major) and world box of each placement.
    pub(crate) places: Vec<([[f32; 4]; 4], ([f32; 3], [f32; 3]))>,
    /// The coloured tint; `false` absorbs (`1 - a`): a
    /// character's parts, whose client shadow is coverage, not colour.
    pub(crate) coloured: bool,
}

/// A posed caster's palette: `mesh.vert`'s palette branch, in the caster.
#[derive(Debug, Clone, Copy)]
pub struct ShadowPalette<'a> {
    /// Its window: one matrix per vertex group, the colour pass's own.
    pub window: crate::mesh::PaletteWindow<'a>,
    /// Offset of the `u32` group index, or `None` when the geoset has none
    /// (every vertex then takes group 0, as in `mesh.vert`).
    pub group_offset: Option<u32>,
}

/// An alpha-tested caster's test: the colour pass's own texture and rule.
#[derive(Debug, Clone)]
pub struct ShadowCutout<'a> {
    /// The base texture.
    pub texture: &'a Arc<ImageView>,
    /// Its sampler.
    pub sampler: &'a Arc<Sampler>,
    /// Offset of the `vec2` base UV, bytes.
    pub uv_offset: u32,
    /// `> 0.5` keeps alpha >= reference, `< -0.5` keeps alpha <= reference
    /// (`mesh.frag`'s `texture_flag.y`).
    pub mode: f32,
    /// The reference, `0..=1`.
    pub reference: f32,
    /// The colour pass's alpha over the texel's: `clamp(alpha_scale * a)`,
    /// what a translucent caster's transmittance takes (1 on the stage path;
    /// a translated pass's program, `dx9s::caster`).
    pub alpha_scale: f32,
    /// The texture is settled: uploaded by its own waited submission and
    /// never written by a frame (`MeshPass::atlas_settled`). The indirect
    /// path's array then leaves it out of vulkano's tracking
    /// (`shadow::indirect::caster_set`). `false` keeps it tracked.
    pub settled: bool,
}

/// What one [`ShadowMap::record`](super::ShadowMap::record) drew.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShadowStats {
    /// Terrain patches drawn.
    pub terrain_patches: u32,
    /// Rigid casters drawn, each once however many cascades it reaches.
    pub casters: u32,
    /// Of those, alpha-tested.
    pub cutouts: u32,
    /// Of those, posed through their palette.
    pub posed: u32,
    /// Casters outside the light box, skipped.
    pub culled: u32,
    /// Draw commands recorded for the casters: one per run
    /// (`shadow::indirect`, the only caster path).
    pub commands: u32,
    /// The indirect runs' sub-draws (`DrawIndexedIndirectCommand`s), over
    /// every cascade.
    pub sub_draws: u32,
    /// The casters the contact prepass gathered this frame:
    /// every one its camera sees, or only the posed ones on a frame that
    /// kept its rigid plan (a still camera).
    pub contact_gathered: u32,
}

/// Sets `stats`' caster counts per caster, not per cascade it reaches:
/// A caster is drawn into every cascade box it meets (`commands` counts
/// those), and `culled` already counts against the same `union`.
pub(super) fn count_casters(
    stats: &mut ShadowStats,
    union_refs: &[&ShadowCaster<'_>],
    union: &[usize],
    window_of: &[indirect::Window],
) {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    stats.casters = count(union_refs.len());
    stats.cutouts = count(union_refs.iter().filter(|c| c.cutout.is_some()).count());
    stats.posed = count(
        union
            .iter()
            .filter(|&&at| window_of.get(at).copied().flatten().is_some())
            .count(),
    );
}

/// `CasterPush` in the caster shaders, 96 bytes.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
pub(super) struct CasterPush {
    pub(super) mvp: [[f32; 4]; 4],
    pub(super) offset: [f32; 4],
    pub(super) cutout: [f32; 4],
}

/// Pipeline key: stride, position offset, the UV offset for a cut-out, the
/// group offset for a posed caster (`Some(position)` aliases a geoset with no
/// group field, as `mesh.rs` does), the normal offset for a caster into
/// the prepass's normal target (`None` everywhere else), and the faces
/// discarded (`None` outside the camera's prepasses).
pub(super) type CasterKey = (
    u32,
    u32,
    Option<u32>,
    Option<u32>,
    Option<u32>,
    crate::FaceCull,
);

/// What of a caster a map takes beside its depth.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct MapKind {
    /// Its normal: the map has the prepass's normal target.
    pub(super) normals: bool,
    /// Its colour pass's face cull: the map is a picture's own depth, so a
    /// face the picture does not draw must not be in it.
    pub(super) culls: bool,
}

impl MapKind {
    /// What a map of this kind discards of what the colour pass draws by
    /// `cull`.
    fn cull(self, cull: crate::FaceCull) -> crate::FaceCull {
        if self.culls {
            cull
        } else {
            crate::FaceCull::None
        }
    }
}

/// `NrmPush` in `prepass_nrm.vert`, 112 bytes: [`CasterPush`] plus the model's
/// rotation as a unit quaternion (xyz vector, w scalar), which turns the
/// normal while `mvp` places the position.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
pub(super) struct NrmPush {
    pub(super) mvp: [[f32; 4]; 4],
    pub(super) offset: [f32; 4],
    pub(super) cutout: [f32; 4],
    pub(super) rot: [f32; 4],
}

/// The identity rotation.
pub(super) const NO_ROTATION: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// The caster pipeline `ShadowMap::record_caster` binds for `caster`: posed
/// when it has a palette window this frame (`posed`), rigid otherwise. One
/// function, so the key prepared at load is the key the record asks for.
///
/// A posed caster with no cut-out aliases its UV on the position (the
/// attribute must exist; nothing reads it without a fragment stage).
pub(super) fn caster_key(caster: &ShadowCaster<'_>, posed: bool, kind: MapKind) -> CasterKey {
    let uv = caster.cutout.as_ref().map(|c| c.uv_offset);
    let normal = caster.normal_offset.filter(|_| kind.normals);
    let cull = kind.cull(caster.cull);
    match caster.posed.as_ref().filter(|_| posed) {
        Some(palette) => (
            caster.stride,
            caster.position_offset,
            Some(uv.unwrap_or(caster.position_offset)),
            Some(palette.group_offset.unwrap_or(caster.position_offset)),
            normal,
            cull,
        ),
        None => (
            caster.stride,
            caster.position_offset,
            uv,
            None,
            normal,
            cull,
        ),
    }
}

/// The terrain caster's key: world positions, and its normal into the
/// prepass's target.
pub(super) fn terrain_key(kind: MapKind) -> CasterKey {
    (
        u32::from(crate::terrain::TEXTURED_VERTEX_STRIDE),
        u32::from(crate::terrain::POSITION_OFFSET),
        None,
        None,
        kind.normals
            .then_some(u32::from(crate::terrain::NORMAL_OFFSET)),
        kind.cull(crate::terrain::pass::CULL),
    )
}
