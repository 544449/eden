//! **The indirect caster path**: a [`ShadowMap::record`](super::ShadowMap::record)'s
//! rigid casters drawn as one `draw_indexed_indirect` per run of (vertex
//! layout, geometry buffers), the way `mesh::bindless` draws props. It is
//! the only caster path: a caster whose geometry is
//! not page-addressable ([`geometry`]) casts nothing and warns once. A frame's distinct cut-out textures past the
//! array's room split over several set 0s (as the mesh textures
//! are split); a run never spans two. The test-only direct
//! record ([`Indirect::set_direct`]) draws the same commands one
//! `draw_indexed` each: the picture tests' reference.
//!
//! Why: vulkano's `AutoCommandBufferBuilder::build` costs per RECORDED
//! command. Map 34270 recorded 672 caster draws a frame (587 cut-out trees),
//! ~10 ms of `build`.
//!
//! # The map stays the same, byte for byte
//!
//! The pass is depth-only with `LESS`: a texel ends at the minimum biased
//! depth of the fragments that pass their own alpha test, so draw order
//! cannot change it and the runs are free to reorder. Each caster's
//! [`CasterData`] is the classic push block's values, and the shaders keep the
//! classic expressions (`shadow_indirect*.vert` / `.frag`).
//!
//! # Geometry
//!
//! Read off the caster's own slices: the whole buffers are bound, the first
//! index is the index slice's offset over 2 and the base vertex the vertex
//! slice's offset over the stride (exact for `MeshPass::upload_mesh`'s
//! pages, which place a mesh on a stride multiple). A caster whose slice is
//! not on a stride multiple draws classic, and so does the terrain.
//!
//! # Posed casters
//!
//! A posed caster goes indirect too: its record carries `PosedPush`'s
//! values (the light matrix, the box origin) and its palette window (first
//! row triple, group count) in `tex.y` / `tex.z`, and
//! `shadow_indirect_posed.vert` reads the posed parts' palette rows
//! (`mesh::PaletteRows`) at set 1. Its key adds the group offset,
//! so posed and rigid casters never share a run.

use std::sync::Arc;

use vulkano::{
    buffer::{Buffer, BufferContents, BufferUsage, Subbuffer},
    command_buffer::{
        AutoCommandBufferBuilder, DrawIndexedIndirectCommand, PrimaryAutoCommandBuffer,
    },
    descriptor_set::{
        DescriptorSet, InvalidateDescriptorSet, WriteDescriptorSet, layout::DescriptorBindingFlags,
    },
    pipeline::{
        GraphicsPipeline, PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
        layout::PipelineDescriptorSetLayoutCreateInfo,
    },
    render_pass::Subpass,
};

use super::{
    caster::MapKind, caster::ShadowCaster, caster::ShadowStats, fit::WideLight,
    pipelines::CasterShaders, settings::ShadowSettings, transmit::PlanKey, uniform::ShadowFrame,
};
use crate::texture_registry::{self, TextureArray, TextureRegistry};
use crate::{device::RenderDevice, error::RenderError, shaders::entry_point};

const VERT: &[u8] = include_bytes!("../../shaders/shadow_indirect.vert.spv");
const CUTOUT_VERT: &[u8] = include_bytes!("../../shaders/shadow_indirect_cutout.vert.spv");
const CUTOUT_FRAG: &[u8] = include_bytes!("../../shaders/shadow_indirect_cutout.frag.spv");
const POSED_VERT: &[u8] = include_bytes!("../../shaders/shadow_indirect_posed.vert.spv");
/// The prepass's normal-writing variants (`shadow_indirect_nrm.*`).
const NRM_VERT: &[u8] = include_bytes!("../../shaders/shadow_indirect_nrm.vert.spv");
const NRM_POSED_VERT: &[u8] = include_bytes!("../../shaders/shadow_indirect_nrm_posed.vert.spv");
const NRM_FRAG: &[u8] = include_bytes!("../../shaders/shadow_indirect_nrm.frag.spv");
const NRM_CUTOUT_FRAG: &[u8] = include_bytes!("../../shaders/shadow_indirect_nrm_cutout.frag.spv");
/// The indirect caster family (`super::pipelines::caster_stages`); the posed
/// transmittance casters take its posed vertex stage (`super::transmit`).
pub(super) const SHADERS: CasterShaders = CasterShaders {
    vert: ("shadow_indirect.vert", VERT),
    cutout_vert: ("shadow_indirect_cutout.vert", CUTOUT_VERT),
    cutout_frag: ("shadow_indirect_cutout.frag", CUTOUT_FRAG),
    posed_vert: ("shadow_indirect_posed.vert", POSED_VERT),
    nrm_vert: ("shadow_indirect_nrm.vert", NRM_VERT),
    nrm_posed_vert: ("shadow_indirect_nrm_posed.vert", NRM_POSED_VERT),
    nrm_frag: ("shadow_indirect_nrm.frag", NRM_FRAG),
    nrm_cutout_frag: ("shadow_indirect_nrm_cutout.frag", NRM_CUTOUT_FRAG),
};

/// The cut-out array's declared ceiling; the variable count allocated is
/// each set 0's share of this frame's distinct cut-out textures. A frame with
/// more splits them over several set 0s (`Indirect::sets`).
pub(super) const TEXTURE_CAPACITY: u32 = 4096;

/// Set 0's bindings: the per-draw records, then the cut-out array.
const CASTERS_BINDING: u32 = 0;
const CUTOUTS_BINDING: u32 = 1;
/// Set 1: the posed casters' palette rows (`shadow_indirect_posed.vert`).
const PALETTE_SET: u32 = 1;

/// `CasterData` in the indirect caster shaders, 128 bytes (`std430`): the
/// classic `CasterPush`, then `tex[0]`, the cut-out's array index, and for a
/// posed caster `tex[1]` / `tex[2]`, its palette window, and `tex[3]`, 1 for a
/// living agent's (the prepass marks it); then `rot`, a rigid
/// caster's `NrmPush` rotation for the prepass (identity elsewhere).
#[derive(Debug, Clone, Copy, Default, PartialEq, BufferContents)]
#[repr(C)]
pub(super) struct CasterData {
    mvp: [[f32; 4]; 4],
    offset: [f32; 4],
    cutout: [f32; 4],
    tex: [u32; 4],
    rot: [f32; 4],
}

/// Pipeline key: stride, position offset, the UV offset for a cut-out (a
/// posed caster's aliases the position without one), a posed caster's group
/// offset, the normal offset into the prepass's target and the faces
/// discarded: `ShadowMap`'s own.
pub(super) type IndirectKey = super::caster::CasterKey;

/// A posed caster's palette window this frame: first row triple, group count.
pub(super) type Window = Option<[u32; 2]>;

/// Where a caster's mesh sits in the buffers its slices come from.
#[derive(Debug, Clone)]
pub(super) struct Geometry {
    vertices: Arc<Buffer>,
    indices: Arc<Buffer>,
    first_index: u32,
    base_vertex: u32,
}

impl Geometry {
    /// The whole vertex and index buffers, as bound.
    pub(super) fn subbuffers(&self) -> (Subbuffer<[u8]>, Subbuffer<[u16]>) {
        (
            Subbuffer::new(Arc::clone(&self.vertices)),
            Subbuffer::new(Arc::clone(&self.indices)).reinterpret::<[u16]>(),
        )
    }
}

/// `caster`'s whole buffers and its place in them, or `None` when its vertex
/// slice does not start on a stride multiple (it then draws classic).
pub(super) fn geometry(caster: &ShadowCaster<'_>) -> Option<Geometry> {
    const INDEX_BYTES: u64 = 2;
    let stride = u64::from(caster.stride);
    let at = caster.vertices.offset();
    if stride == 0
        || !at.is_multiple_of(stride)
        || !caster.indices.buffer().size().is_multiple_of(INDEX_BYTES)
    {
        return None;
    }
    Some(Geometry {
        vertices: Arc::clone(caster.vertices.buffer()),
        indices: Arc::clone(caster.indices.buffer()),
        first_index: u32::try_from(caster.indices.offset().checked_div(INDEX_BYTES)?).ok()?,
        base_vertex: u32::try_from(at.checked_div(stride)?).ok()?,
    })
}

/// What a pipeline build needs from the owning [`super::ShadowMap`].
pub(super) struct Target<'a> {
    pub(super) device: &'a RenderDevice,
    pub(super) subpass: &'a Subpass,
    pub(super) settings: &'a ShadowSettings,
    /// What the map takes of its casters.
    pub(super) kind: MapKind,
}

/// The indirect path's state, owned by the [`super::ShadowMap`] that uses it.
pub(super) struct Indirect {
    /// The cut-out array's declared count: [`TEXTURE_CAPACITY`], or less on a
    /// device whose sampler limits are lower
    /// ([`crate::descriptor_budget::array_budget`]), or a test's
    /// [`Indirect::set_texture_capacity`]. Each set 0 holds this many
    /// members at most.
    capacity: u32,
    /// The test-only direct record ([`Indirect::set_direct`]).
    direct: bool,
    /// One layout for every indirect pipeline, so set 0 survives a pipeline
    /// switch.
    layout: Arc<PipelineLayout>,
    pipelines: crate::lazy_pipelines::LazyPipelines<IndirectKey>,
    data: Subbuffer<[CasterData]>,
    commands: Subbuffer<[DrawIndexedIndirectCommand]>,
    /// The set 0s: each `data`, then one of `textures`' arrays; at least
    /// one.
    sets: Vec<Arc<DescriptorSet>>,
    /// The cut-out textures the set 0s hold, keyed by
    /// (view, sampler), split past `capacity` by the registry's first fit;
    /// the `Arc`s keep the keys unique.
    textures: TextureRegistry,
    /// Set 1 over the palette rows it was built for (the buffer's address
    /// and length): rebuilt when `ShadowMap` grows them.
    palette: Option<((usize, u64), Arc<DescriptorSet>)>,
    /// The rigid casters' runs, records and commands kept under a
    /// [`PlanKey`] (`Indirect::record`); they fill the front of `data` and
    /// `commands` while held.
    kept: Option<Kept>,
    /// The posed records' and commands' lists, emptied and kept
    /// from frame to frame: filled from empty each frame they grew through
    /// every size (the 100-player crowd: ~6k records, ~0.7 MB).
    spare: (Vec<CasterData>, Vec<DrawIndexedIndirectCommand>),
    /// The members changed on a frame that uploaded nothing: the next
    /// upload rebuilds set 0 ([`set_rebuild`]).
    sets_stale: bool,
}

/// Whether `cutout`'s array element is left out of vulkano's tracking: a
/// settled texture ([`ShadowCutout::settled`](super::caster::ShadowCutout))
/// (`crate::untracked` I1-I4, as the bindless props' array, `mesh::bindless`).
fn member_untracked(cutout: &super::caster::ShadowCutout<'_>) -> bool {
    cutout.settled
}

/// One indirect draw: its pipeline key, its geometry buffers, its command
/// range in `Indirect::commands`, and its set 0 (`Indirect::sets`).
type Run = (IndirectKey, Geometry, usize, usize, usize);

/// Per pass, the rigid runs, the posed runs and the posed translucent runs
/// ([`Indirect::prepare`]; the last draw in `super::transmit`'s pass).
pub(super) type PassRuns = (Vec<Vec<Run>>, Vec<Vec<Run>>, Vec<Vec<Run>>);

/// The posed translucent placements ([`Indirect::prepare`]):
/// each group's caster with its geometry and palette window, whether its
/// layer tints, and per pass the entries it keeps (one per kept
/// placement, scene order).
pub(super) type Translucent<'t, 'c> = (
    &'t [(&'t ShadowCaster<'c>, Geometry, Window)],
    &'t [bool],
    &'t [Vec<usize>],
);

/// One posed translucent run as the transmittance pass
/// binds it ([`Indirect::trans_draws`]): its pipeline key, geometry, sets and
/// commands, and the placements it draws.
pub(super) type TransDraw = (
    IndirectKey,
    Geometry,
    [Arc<DescriptorSet>; 2],
    Subbuffer<[DrawIndexedIndirectCommand]>,
    u32,
);

/// The rigid casters of a frame whose key a later frame repeats.
struct Kept {
    key: PlanKey,
    /// Per cascade, the rigid runs.
    runs: Vec<Vec<Run>>,
    /// Their records and commands as uploaded (the buffers' front), for a
    /// buffer that has to grow.
    data: Vec<CasterData>,
    commands: Vec<DrawIndexedIndirectCommand>,
    /// `ShadowStats`' rigid share: casters, cut-outs, culled.
    counts: [u32; 3],
}

impl Indirect {
    /// The layout and empty buffers, and the device's pipeline cache for
    /// `family`. `None` on a device whose descriptor limits
    /// leave no room for the cut-out array.
    pub(super) fn new(
        device: &RenderDevice,
        family: super::store::Family,
    ) -> Result<Option<Self>, RenderError> {
        let vk = device.device();
        // The posed vertex stage and the cut-out fragment stage declare every
        // binding any indirect caster uses: one layout for all of them.
        let stages = [
            PipelineShaderStageCreateInfo::new(entry_point(
                vk,
                "shadow_indirect_posed.vert",
                POSED_VERT,
            )?),
            PipelineShaderStageCreateInfo::new(entry_point(
                vk,
                "shadow_indirect_cutout.frag",
                CUTOUT_FRAG,
            )?),
        ];
        let mut info = PipelineDescriptorSetLayoutCreateInfo::from_stages(&stages);
        let array = info
            .set_layouts
            .first_mut()
            .and_then(|set| set.bindings.get_mut(&CUTOUTS_BINDING))
            .ok_or(RenderError::Vulkan {
                context: "derive the indirect caster layout",
                source: "shadow_indirect_cutout.frag must declare its array at set 0 binding 1"
                    .into(),
            })?;
        array.binding_flags |= DescriptorBindingFlags::PARTIALLY_BOUND
            | DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT;
        // The declared count counts against the device's sampler limits (the
        // set is not update-after-bind): a device below `TEXTURE_CAPACITY`
        // gets a smaller array, and its cut-outs split over more set 0s.
        let capacity = TEXTURE_CAPACITY.min(crate::descriptor_budget::array_budget(
            vk,
            &info,
            (0, CUTOUTS_BINDING),
        ));
        if capacity == 0 {
            return Ok(None);
        }
        if let Some(array) = info
            .set_layouts
            .first_mut()
            .and_then(|set| set.bindings.get_mut(&CUTOUTS_BINDING))
        {
            array.descriptor_count = capacity;
        }
        let layout = PipelineLayout::new(
            Arc::clone(vk),
            info.into_pipeline_layout_create_info(Arc::clone(vk))
                .map_err(RenderError::vulkan("derive the indirect caster layout"))?,
        )
        .map_err(RenderError::vulkan("create the indirect caster layout"))?;
        let data = crate::host_buffer::written_defaults(
            device.memory_allocator(),
            BufferUsage::STORAGE_BUFFER,
            1,
            "the caster records",
        )?;
        let commands = crate::host_buffer::written_defaults(
            device.memory_allocator(),
            BufferUsage::INDIRECT_BUFFER,
            1,
            "the caster commands",
        )?;
        let set = caster_set(device, &layout, &data, &TextureArray::default(), capacity)?;
        Ok(Some(Self {
            capacity,
            direct: false,
            layout,
            // The device's cache for this family.
            pipelines: device.shadow_pipelines().indirect(family),
            data,
            commands,
            sets: vec![set],
            textures: TextureRegistry::default(),
            palette: None,
            kept: None,
            spare: (Vec::new(), Vec::new()),
            sets_stale: false,
        }))
    }

    /// The rigid share of `ShadowStats` (casters, cut-outs, culled) kept
    /// under `key`, when this frame repeats it: the caller then hands over
    /// only the posed casters.
    pub(super) fn kept_counts(&self, key: &PlanKey) -> Option<[u32; 3]> {
        self.kept
            .as_ref()
            .filter(|kept| kept.key == *key)
            .map(|kept| kept.counts)
    }

    /// Test-only: at most `capacity` (at least 1, at most the declared
    /// count) cut-out textures a set 0, so a small frame splits as one past
    /// [`TEXTURE_CAPACITY`] does. Drops the kept lists and members.
    pub(super) fn set_texture_capacity(&mut self, capacity: u32) {
        self.capacity = capacity.clamp(1, self.capacity);
        self.textures = TextureRegistry::default();
        self.kept = None;
    }

    /// Test-only: draws each run's commands as `draw_indexed` calls from
    /// their host copy (the reference for the indirect record).
    pub(super) const fn set_direct(&mut self, on: bool) {
        self.direct = on;
    }

    /// Whether [`Indirect::set_direct`] is on (the cascades then record
    /// inline, never into the untracked secondary).
    pub(super) const fn direct(&self) -> bool {
        self.direct
    }

    /// The pipeline for `key`, built once; `site` feeds the build counter as
    /// the terrain caster's does. `None`: a worker is building it
    /// ([`Indirect::set_async_pipelines`]).
    pub(super) fn pipeline_at(
        &mut self,
        target: &Target<'_>,
        key: IndirectKey,
        site: crate::mesh::registry::BuildSite,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        let (device, subpass, settings, layout) = (
            target.device.clone(),
            target.subpass.clone(),
            *target.settings,
            Arc::clone(&self.layout),
        );
        self.pipelines.get_or_build(
            key,
            (target.device.mesh_pipelines_shared(), site),
            Box::new(move || {
                let (stages, input) =
                    super::pipelines::caster_stages(device.device(), key, &SHADERS)?;
                super::pipelines::depth_pipeline(
                    &device,
                    &subpass,
                    &settings,
                    (stages, key.4.is_some(), key.5),
                    input,
                    layout,
                )
            }),
        )
    }

    /// [`super::ShadowMap::set_async_pipelines`] for the indirect casters.
    pub(super) const fn set_async_pipelines(&mut self, on: bool) {
        self.pipelines.set_background(on);
    }

    /// Sorts `batch` (each caster with its [`geometry`] and, for a posed
    /// one, its palette [`Window`]) into each pass's runs and uploads their
    /// records and commands, before any pass begins; each pass then draws its
    /// own with [`Indirect::record_pass`]. `None`: no pass has a run. Adds to
    /// `stats`.
    ///
    /// The rigid casters' records and commands go first, then the posed
    /// ones (the pass is order-free, module docs). With `keep`, the rigid
    /// share is kept under it with `counts` (`ShadowStats`' rigid casters,
    /// cut-outs, culled), and a frame repeating it hands over only the
    /// posed casters: the kept runs draw from the buffers' front, unwritten.
    #[allow(
        clippy::too_many_lines,
        reason = "the rigid then posed record steps, in order"
    )]
    pub(super) fn prepare(
        &mut self,
        target: &Target<'_>,
        (batch, trans): (
            &[(&ShadowCaster<'_>, Geometry, Window)],
            Translucent<'_, '_>,
        ),
        (passes, per_pass): (&[super::frame::CascadePass], &[Vec<usize>]),
        (stats, keep): (&mut ShadowStats, Option<(PlanKey, [u32; 3])>),
    ) -> Result<Option<PassRuns>, RenderError> {
        let (kept, stale) = match (keep.as_ref(), self.kept.take()) {
            (Some((key, _)), Some(kept)) if kept.key == *key => (Some(kept), None),
            (_, stale) => (None, stale),
        };
        if batch.is_empty() && kept.is_none() && trans.0.is_empty() {
            return Ok(None);
        }
        let resized = if kept.is_some() {
            self.add_members(batch, trans.0)
        } else {
            self.refresh_members(batch, trans.0)
        };
        // Per cascade: (key, vertex buffer, index buffer) per caster, sorted
        // into runs; every cascade's records and commands go up in ONE upload,
        // each cascade drawing its own command ranges. A run's consecutive
        // casters of one mesh are one instanced command (`merge`), so the
        // records and the commands each have their own base.
        let base = kept
            .as_ref()
            .map_or([0, 0], |kept| [kept.data.len(), kept.commands.len()]);
        // A replaced plan's lists, emptied, hold this frame's
        // rigid records and commands (no regrowth through every size).
        let (mut data, mut commands) = stale.map_or_else(
            || (Vec::new(), Vec::new()),
            |stale| (stale.data, stale.commands),
        );
        data.clear();
        commands.clear();
        // The batch sorted once a frame ([`ranked`]); each pass
        // takes its own casters in that order ([`in_pass`]), the order its
        // list sorted alone had (one sort a pass before). Near to far along
        // the first pass's frame: the cascades share the sun's axis.
        let near_frame = passes.first().map(|pass| &pass.frame);
        let mut member = vec![false; batch.len()];
        let rigid: Vec<Vec<Run>> = if let Some(kept) = kept.as_ref() {
            kept.runs.clone()
        } else {
            let ranked = ranked(batch, false, target.kind, near_frame);
            passes
                .iter()
                .zip(per_pass)
                .map(|(pass, list)| {
                    let order = in_pass(&mut member, list, &ranked);
                    let into = (base, &mut data, &mut commands);
                    self.append(target, (&pass.frame, batch, &order), into, stats)
                })
                .collect()
        };
        let reused = kept.is_some();
        // A new plan takes this frame's rigid records and
        // commands (moved, not copied); the upload reads them from it.
        let kept = kept.or_else(|| {
            keep.map(|(key, counts)| Kept {
                key,
                runs: rigid.clone(),
                data: std::mem::take(&mut data),
                commands: std::mem::take(&mut commands),
                counts,
            })
        });
        // The posed records follow the rigid ones: this frame's, or the kept.
        let base = kept.as_ref().map_or([data.len(), commands.len()], |kept| {
            [kept.data.len(), kept.commands.len()]
        });
        let posed_ranked = ranked(batch, true, target.kind, near_frame);
        let (mut posed_data, mut posed_commands) = std::mem::take(&mut self.spare);
        posed_data.clear();
        posed_commands.clear();
        let posed: Vec<Vec<Run>> = passes
            .iter()
            .zip(per_pass)
            .map(|(pass, list)| {
                let order = in_pass(&mut member, list, &posed_ranked);
                let into = (base, &mut posed_data, &mut posed_commands);
                self.append(target, (&pass.frame, batch, &order), into, stats)
            })
            .collect();
        // The posed translucent placements after them,
        // their records' cut also carrying the fade and the tint
        // (`shadow_indirect_trans.frag`). Not counted in the depth's stats.
        let (tr_batch, coloured, tr_per_pass) = trans;
        let mut tr_stats = ShadowStats::default();
        let tr_runs: Vec<Vec<Run>> = passes
            .iter()
            .zip(tr_per_pass)
            .map(|(pass, list)| {
                let order: Vec<Ranked> = list
                    .iter()
                    .filter_map(|&i| {
                        let (caster, geo, _) = tr_batch.get(i)?;
                        let key = indirect_key(caster, true, MapKind::default());
                        let vertices = Arc::as_ptr(&geo.vertices).addr();
                        Some((key, vertices, Arc::as_ptr(&geo.indices).addr(), i))
                    })
                    .collect();
                let first = posed_data.len();
                let into = (base, &mut posed_data, &mut posed_commands);
                let runs =
                    self.append(target, (&pass.frame, tr_batch, &order), into, &mut tr_stats);
                for (record, entry) in posed_data.iter_mut().skip(first).zip(&order) {
                    let cut = tr_batch
                        .get(entry.3)
                        .and_then(|(c, _, _)| c.cutout.as_ref());
                    record.cutout[2] = cut.map_or(1.0, |cut| cut.alpha_scale);
                    record.cutout[3] = f32::from(u8::from(coloured.get(entry.3) == Some(&true)));
                }
                runs
            })
            .collect();
        let drawn = rigid
            .iter()
            .chain(&posed)
            .chain(&tr_runs)
            .any(|runs| !runs.is_empty());
        if let Some(rebuild) = set_rebuild(&mut self.sets_stale, resized, drawn) {
            let front = match kept.as_ref() {
                Some(kept) => (&kept.data[..], &kept.commands[..]),
                None => (&data[..], &commands[..]),
            };
            // A repeated frame writes only the posed tail (the kept front
            // again only into a grown buffer).
            let from = if reused { base } else { [0, 0] };
            self.upload(
                target.device,
                (front, (&posed_data, &posed_commands)),
                (from, rebuild),
            )
            // A failed upload leaves the rebuild pending.
            .inspect_err(|_| self.sets_stale |= rebuild)?;
        }
        self.kept = kept;
        self.spare = (posed_data, posed_commands);
        Ok(drawn.then_some((rigid, posed, tr_runs)))
    }

    /// The casters of `order` (a pass's [`in_pass`] list, posed or rigid) in
    /// `frame`'s cascade, sorted into runs: their records and commands pushed onto `data` and
    /// `commands`, which start at `base` (records, commands) in the uploaded
    /// buffers. Within a run, a caster of the previous command's mesh at the
    /// next record position widens that command ([`merge`]): one instanced
    /// sub-draw per mesh in place of one per caster.
    #[allow(
        clippy::type_complexity,
        reason = "the batch tuples are named in the docs"
    )]
    fn append(
        &self,
        target: &Target<'_>,
        (frame, batch, order): (
            &ShadowFrame,
            &[(&ShadowCaster<'_>, Geometry, Window)],
            &[Ranked],
        ),
        ([base, command_base], data, commands): (
            [usize; 2],
            &mut Vec<CasterData>,
            &mut Vec<DrawIndexedIndirectCommand>,
        ),
        stats: &mut ShadowStats,
    ) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        // The cascade's light matrix widened once, not per caster.
        let light = WideLight::of(frame);
        let mut last_member = None;
        for &(key, vertices, indices, i) in order {
            let Some((caster, geo, window)) = batch.get(i) else {
                continue;
            };
            let position = base.saturating_add(data.len());
            let (record, array) = self.record_of(
                (frame, &light),
                caster,
                (*window, &mut last_member),
                target.kind.normals,
            );
            data.push(record);
            if window.is_some() {
                stats.posed = stats.posed.saturating_add(1);
            }
            if caster.cutout.is_some() {
                stats.cutouts = stats.cutouts.saturating_add(1);
            }
            stats.casters = stats.casters.saturating_add(1);
            // A run also splits on its set 0.
            let same_run = runs.last().is_some_and(|run| {
                (
                    run.0,
                    Arc::as_ptr(&run.1.vertices).addr(),
                    Arc::as_ptr(&run.1.indices).addr(),
                    run.4,
                ) == (key, vertices, indices, array)
            });
            let command = DrawIndexedIndirectCommand {
                index_count: caster.index_count,
                instance_count: 1,
                first_index: geo.first_index,
                vertex_offset: geo.base_vertex,
                first_instance: u32::try_from(position).unwrap_or(u32::MAX),
            };
            // Only into this run's own last command: the one before a run
            // (another cascade's, another pipeline's) never widens.
            let merged = same_run
                && commands
                    .last_mut()
                    .is_some_and(|last| merge(last, &command));
            if !merged {
                commands.push(command);
            }
            let end = command_base.saturating_add(commands.len());
            match runs.last_mut() {
                Some(run) if same_run => run.3 = end,
                _ => runs.push((key, geo.clone(), end.saturating_sub(1), end, array)),
            }
        }
        runs
    }

    /// Pass `c`'s rigid and posed runs ([`Indirect::prepare`]'s `runs`),
    /// inside its render pass: binds the sets (`palette`: the frame's posed
    /// rows) and the pass's viewport and bias, then draws them.
    #[allow(
        clippy::type_complexity,
        reason = "the pass's batch and palette, grouped as one argument"
    )]
    pub(super) fn record_pass(
        &mut self,
        target: &Target<'_>,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        (batch, palette): (
            &[(&ShadowCaster<'_>, Geometry, Window)],
            Option<&Subbuffer<[[f32; 4]]>>,
        ),
        (c, pass): (usize, &super::frame::CascadePass),
        (rigid, posed, _): &PassRuns,
        stats: &mut ShadowStats,
    ) -> Result<(), RenderError> {
        let (Some(rigid), Some(posed)) = (rigid.get(c), posed.get(c)) else {
            return Ok(());
        };
        if rigid.is_empty() && posed.is_empty() {
            return Ok(());
        }
        // Set 0 is bound per run (`record_runs`): a split frame has several.
        if batch.iter().any(|(_, _, window)| window.is_some()) {
            let rows = palette.ok_or(RenderError::Vulkan {
                context: "bind the indirect posed casters' palette",
                source: "a posed window with no uploaded rows".into(),
            })?;
            let set = self.palette_set(target.device, rows)?;
            builder
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    Arc::clone(&self.layout),
                    PALETTE_SET,
                    set,
                )
                .map_err(RenderError::vulkan(
                    "bind the indirect posed casters' palette",
                ))?;
        }
        super::frame::begin_cascade(builder, pass)?;
        self.record_runs(target, builder, rigid.iter().chain(posed), stats)
    }

    /// [`Indirect::record_pass`] into an untracked secondary
    /// (`crate::untracked`), for a cascade whose casters all draw indirect.
    /// The same sets, runs and commands in the same order; the cascade's
    /// viewport and bias are the recorder's (set by the caller). I4 holds:
    /// the caster records, commands and posed rows are host-written before
    /// submission, the cut-out textures are load-time, and the depth target
    /// is the render pass's own.
    #[allow(
        clippy::type_complexity,
        reason = "the pass's batch and palette, grouped as one argument"
    )]
    pub(super) fn record_pass_untracked(
        &mut self,
        target: &Target<'_>,
        rec: &mut crate::untracked::Recorder,
        (batch, palette): (
            &[(&ShadowCaster<'_>, Geometry, Window)],
            Option<&Subbuffer<[[f32; 4]]>>,
        ),
        c: usize,
        (rigid, posed, _): &PassRuns,
        stats: &mut ShadowStats,
    ) -> Result<(), RenderError> {
        let (Some(rigid), Some(posed)) = (rigid.get(c), posed.get(c)) else {
            return Ok(());
        };
        if rigid.is_empty() && posed.is_empty() {
            return Ok(());
        }
        let mut sets = vec![set_zero(&self.sets, 0)?];
        if batch.iter().any(|(_, _, window)| window.is_some()) {
            let rows = palette.ok_or(RenderError::Vulkan {
                context: "bind the indirect posed casters' palette",
                source: "a posed window with no uploaded rows".into(),
            })?;
            debug_assert_eq!(PALETTE_SET, 1, "the sets go from 0 in order");
            sets.push(self.palette_set(target.device, rows)?);
        }
        let layout = Arc::clone(&self.layout);
        for (key, geo, from, to, array) in rigid.iter().chain(posed) {
            let Some(pipeline) =
                self.pipeline_at(target, *key, crate::mesh::registry::BuildSite::Record)?
            else {
                continue;
            };
            if let Some(zero) = sets.first_mut() {
                *zero = set_zero(&self.sets, *array)?;
            }
            let vertices = Subbuffer::new(Arc::clone(&geo.vertices));
            let indices = Subbuffer::new(Arc::clone(&geo.indices)).reinterpret::<[u16]>();
            // As `record_runs`' SAFETY argument: each command addresses its
            // own caster's slices of the buffers bound with it.
            rec.draw_indirect(crate::untracked::IndirectDraw {
                pipeline: &pipeline,
                layout: &layout,
                sets: &sets,
                vertices: &vertices,
                indices: &indices,
                commands: self.commands.clone().slice(*from as u64..*to as u64),
            })?;
            stats.commands = stats.commands.saturating_add(1);
            stats.sub_draws = stats
                .sub_draws
                .saturating_add(u32::try_from(to.saturating_sub(*from)).unwrap_or(u32::MAX));
        }
        Ok(())
    }

    /// One cascade's runs, each its command range in the uploaded buffer.
    fn record_runs<'r>(
        &mut self,
        target: &Target<'_>,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        runs: impl Iterator<Item = &'r Run>,
        stats: &mut ShadowStats,
    ) -> Result<(), RenderError> {
        // The test-only reference draws the same commands read back, the queued
        // ones written first (it drains the frame in flight).
        let host = if self.direct {
            target.device.frame_gate().apply()?;
            let held = self.commands.read();
            Some(
                held.map_err(RenderError::vulkan("read the caster commands back"))?
                    .to_vec(),
            )
        } else {
            None
        };
        let mut bound = None;
        for (key, geo, from, to, array) in runs {
            // Still building on a worker: this run casts from a later frame.
            let Some(pipeline) =
                self.pipeline_at(target, *key, crate::mesh::registry::BuildSite::Record)?
            else {
                continue;
            };
            // Set 0 when it is not this run's (a split frame has several).
            if bound != Some(*array) {
                builder
                    .bind_descriptor_sets(
                        PipelineBindPoint::Graphics,
                        Arc::clone(&self.layout),
                        0,
                        set_zero(&self.sets, *array)?,
                    )
                    .map_err(RenderError::vulkan("bind the indirect caster set"))?;
                bound = Some(*array);
            }
            let index_bytes = Subbuffer::new(Arc::clone(&geo.indices)).reinterpret::<[u16]>();
            builder
                .bind_pipeline_graphics(pipeline)
                .map_err(RenderError::vulkan("bind an indirect caster pipeline"))?
                .bind_vertex_buffers(0, Subbuffer::new(Arc::clone(&geo.vertices)))
                .map_err(RenderError::vulkan("bind an indirect caster page"))?
                .bind_index_buffer(index_bytes)
                .map_err(RenderError::vulkan("bind an indirect caster index page"))?;
            // SAFETY: every command was built from its caster's own slices
            // (`geometry`): `first_index` and `base_vertex` place the caster's
            // index and vertex slices inside the whole buffers bound here (the
            // run splits on either buffer), and the caller's index count and
            // indices address its vertex slice. `firstInstance` is the command's position in `data`,
            // uploaded (grown to fit) above, this frame or, for a kept rigid
            // run, by the frame that built it — only a rebuild or a grown
            // buffer writes the front; set 0 holds `data` and every cut-out
            // texture a record names (`refresh_members`, `add_members` only
            // appends). A posed record's window is one of the rows set 1
            // names (`mesh::PaletteRows`), and the shader clamps its group read
            // to the window's count.
            let drawn = unsafe {
                crate::mesh::bindless::draw_run(
                    builder,
                    &self.commands,
                    *from..*to,
                    host.as_deref(),
                )
            }?;
            stats.commands = stats
                .commands
                .saturating_add(u32::try_from(drawn).unwrap_or(u32::MAX));
            if host.is_none() {
                let subs = u32::try_from(to.saturating_sub(*from)).unwrap_or(u32::MAX);
                stats.sub_draws = stats.sub_draws.saturating_add(subs);
            }
        }
        Ok(())
    }

    /// Pass `c`'s posed translucent runs
    /// ([`Indirect::prepare`]) with their set 0 and the palette set over
    /// `rows`, for `super::transmit`'s pass.
    ///
    /// # Errors
    ///
    /// A run naming a set 0 past the split, posed runs with no `rows`, or the
    /// palette set failing.
    pub(super) fn trans_draws(
        &mut self,
        device: &RenderDevice,
        runs: &PassRuns,
        c: usize,
        rows: Option<&Subbuffer<[[f32; 4]]>>,
    ) -> Result<Vec<TransDraw>, RenderError> {
        let Some(list) = runs.2.get(c).filter(|list| !list.is_empty()) else {
            return Ok(Vec::new());
        };
        let rows = rows.ok_or(RenderError::Vulkan {
            context: "bind the posed translucent casters' palette",
            source: "a posed window with no uploaded rows".into(),
        })?;
        let palette = self.palette_set(device, rows)?;
        list.iter()
            .map(|(key, geo, from, to, array)| {
                let commands = self.commands.clone().slice(*from as u64..*to as u64);
                let count = u32::try_from(to.saturating_sub(*from)).unwrap_or(u32::MAX);
                let sets = [set_zero(&self.sets, *array)?, Arc::clone(&palette)];
                Ok((*key, geo.clone(), sets, commands, count))
            })
            .collect()
    }

    /// The layout every indirect pipeline shares (the posed transmittance
    /// casters' too).
    pub(super) const fn layout(&self) -> &Arc<PipelineLayout> {
        &self.layout
    }

    /// Adds `batch`'s cut-out textures `textures` does not hold yet (a
    /// frame repeating the kept rigid list: the kept records' indices stay).
    /// Returns whether any were added (set 0 must be rebuilt).
    fn add_members(
        &mut self,
        batch: &[(&ShadowCaster<'_>, Geometry, Window)],
        trans: &[(&ShadowCaster<'_>, Geometry, Window)],
    ) -> bool {
        let added = place_members(&mut self.textures, batch, self.capacity);
        place_members(&mut self.textures, trans, self.capacity) || added
    }

    /// Sets `textures` to `batch`'s distinct cut-out textures, first-seen
    /// order. Returns whether they changed (set 0 must be rebuilt).
    fn refresh_members(
        &mut self,
        batch: &[(&ShadowCaster<'_>, Geometry, Window)],
        trans: &[(&ShadowCaster<'_>, Geometry, Window)],
    ) -> bool {
        let mut textures = TextureRegistry::default();
        place_members(&mut textures, batch, self.capacity);
        place_members(&mut textures, trans, self.capacity);
        let same = textures.same_elements(&self.textures);
        if !same {
            self.textures = textures;
        }
        !same
    }

    /// Writes this frame's records and commands — `front` then `tail` — from
    /// positions `from` (records, commands; all of them into a grown buffer),
    /// growing either
    /// buffer and rebuilding set 0 when it grew or `members` changed.
    #[allow(
        clippy::type_complexity,
        reason = "the two halves of both buffers, side by side"
    )]
    fn upload(
        &mut self,
        device: &RenderDevice,
        (front, tail): (
            (&[CasterData], &[DrawIndexedIndirectCommand]),
            (&[CasterData], &[DrawIndexedIndirectCommand]),
        ),
        ([data_from, commands_from], mut rebuild): ([usize; 2], bool),
    ) -> Result<(), RenderError> {
        let len = |n: usize, m: usize| u64::try_from(n.saturating_add(m)).unwrap_or(u64::MAX);
        let mut data_from = data_from;
        // A buffer grows with half again as much room, not to
        // the exact count: turning, the counts creep up and every new
        // maximum reallocated (~300 of 600 uploads at map 289960) and
        // rebuilt set 0. Past the count nothing is read: the draws name
        // their records and commands by range.
        let roomy = |n: usize| n.saturating_add(n >> 1);
        if len(front.0.len(), tail.0.len()) > self.data.len() {
            self.data = crate::host_buffer::written_defaults(
                device.memory_allocator(),
                BufferUsage::STORAGE_BUFFER,
                roomy(front.0.len().saturating_add(tail.0.len())),
                "grow the caster records",
            )?;
            rebuild = true;
            data_from = 0;
        }
        let mut commands_from = commands_from;
        if len(front.1.len(), tail.1.len()) > self.commands.len() {
            self.commands = crate::host_buffer::written_defaults(
                device.memory_allocator(),
                BufferUsage::INDIRECT_BUFFER,
                roomy(front.1.len().saturating_add(tail.1.len())),
                "grow the caster commands",
            )?;
            commands_from = 0;
        }
        if rebuild {
            // One set 0 per array of `textures`, at least one.
            let empty = [TextureArray::default()];
            let arrays = match self.textures.arrays() {
                [] => &empty[..],
                arrays => arrays,
            };
            self.sets = arrays
                .iter()
                .map(|array| caster_set(device, &self.layout, &self.data, array, self.capacity))
                .collect::<Result<_, _>>()?;
        }
        // Gathered now, copied behind the frame gate.
        let gate = device.frame_gate();
        let values: Vec<CasterData> = front
            .0
            .iter()
            .chain(tail.0)
            .skip(data_from)
            .copied()
            .collect();
        gate.write_with(&self.data, "write the caster records", move |held| {
            for (slot, value) in held.iter_mut().skip(data_from).zip(values) {
                *slot = value;
            }
        })?;
        let values: Vec<DrawIndexedIndirectCommand> = front
            .1
            .iter()
            .chain(tail.1)
            .skip(commands_from)
            .copied()
            .collect();
        gate.write_with(&self.commands, "write the caster commands", move |held| {
            for (slot, value) in held.iter_mut().skip(commands_from).zip(values) {
                *slot = value;
            }
        })
    }

    /// `caster`'s record: its cut-out rule and array index, and the classic
    /// push block's values — `CasterPush` for a rigid caster (`NrmPush` with
    /// its rotation when it writes `normals`), `PosedPush` (light matrix, box
    /// origin, palette `window`) for a posed one; and the set 0 its cut-out
    /// is in (0 without one).
    #[allow(
        clippy::type_complexity,
        reason = "the caster's window and its last run, grouped"
    )]
    fn record_of(
        &self,
        (frame, light): (&ShadowFrame, &WideLight),
        caster: &ShadowCaster<'_>,
        (window, last): (Window, &mut Option<((usize, usize), (usize, u32))>),
        normals: bool,
    ) -> (CasterData, usize) {
        let (cutout, (array, tex)) = caster.cutout.as_ref().map_or(([0.0; 4], (0, 0)), |cutout| {
            let key = texture_registry::key(cutout.texture, Some(cutout.sampler));
            // The previous caster's element first (a part's
            // placements share one cut-out).
            let at = match *last {
                Some((seen, at)) if seen == key => at,
                _ => {
                    let at = self.textures.find(key).unwrap_or((0, 0));
                    *last = Some((key, at));
                    at
                }
            };
            ([cutout.mode, cutout.reference, 0.0, 0.0], at)
        });
        let agent = u32::from(caster.agent);
        let record = match window {
            Some([base, count]) => CasterData {
                mvp: frame.view_proj,
                offset: [frame.origin[0], frame.origin[1], frame.origin[2], 0.0],
                cutout,
                tex: [tex, base, count, agent],
                rot: super::caster::NO_ROTATION,
            },
            None => CasterData {
                mvp: light.model_matrix(caster.model),
                offset: [0.0; 4],
                cutout,
                tex: [tex, 0, 0, agent],
                rot: if normals && caster.normal_offset.is_some() {
                    super::math::rotation_quaternion(caster.model)
                } else {
                    super::caster::NO_ROTATION
                },
            },
        };
        (record, array)
    }

    /// Set 1 over `rows`, rebuilt when they are in another buffer.
    fn palette_set(
        &mut self,
        device: &RenderDevice,
        rows: &Subbuffer<[[f32; 4]]>,
    ) -> Result<Arc<DescriptorSet>, RenderError> {
        let key = (Arc::as_ptr(rows.buffer()).addr(), rows.len());
        if let Some((held, set)) = self.palette.as_ref()
            && *held == key
        {
            return Ok(Arc::clone(set));
        }
        let layout = self
            .layout
            .set_layouts()
            .get(usize::try_from(PALETTE_SET).unwrap_or(usize::MAX))
            .ok_or(RenderError::Vulkan {
                context: "take the indirect palette set layout",
                source: "shadow_indirect_posed.vert declares no set 1".into(),
            })?;
        let set = DescriptorSet::new(
            device.descriptor_set_allocator(),
            Arc::clone(layout),
            [WriteDescriptorSet::buffer(0, rows.clone())],
            [],
        )
        .map_err(RenderError::vulkan("create the indirect palette set"))?;
        self.palette = Some((key, Arc::clone(&set)));
        Ok(set)
    }
}

/// Widens `last` by `next`'s instances when `next` draws the same mesh range
/// (`index_count`, `first_index`, `vertex_offset`) from the record position
/// right after `last`'s: the instanced command then draws exactly the
/// (mesh, record) pairs the two did (`gl_InstanceIndex` runs from
/// `first_instance`). Returns whether it did.
fn merge(last: &mut DrawIndexedIndirectCommand, next: &DrawIndexedIndirectCommand) -> bool {
    let follows = last
        .first_instance
        .checked_add(last.instance_count)
        .is_some_and(|end| end == next.first_instance);
    let same_mesh = (last.index_count, last.first_index, last.vertex_offset)
        == (next.index_count, next.first_index, next.vertex_offset);
    let Some(count) = last.instance_count.checked_add(next.instance_count) else {
        return false;
    };
    if !(follows && same_mesh) {
        return false;
    }
    last.instance_count = count;
    true
}

/// The pipeline key [`Indirect::record`] asks for `caster`: posed when it
/// has a palette window this frame (`posed`), rigid otherwise, writing its
/// normal and discarding faces as the map's `kind` says — the classic
/// `caster_key`, field for field.
pub(super) fn indirect_key(caster: &ShadowCaster<'_>, posed: bool, kind: MapKind) -> IndirectKey {
    super::caster::caster_key(caster, posed, kind)
}

/// A batch entry's sort key: its pipeline key, its mesh's vertex and index
/// buffers, its batch index (unique: no two entries tie).
type Ranked = (IndirectKey, usize, usize, usize);

/// A row's place before its [`Ranked`] fields: cut-out after opaque, so
/// opaque casters lay depth first and cut-out fragments behind them die at
/// the early depth test; and its rank near to far ([`near_to_far`]) in
/// place of the batch index, so a run's sub-draws go nearest first. The
/// maps are depth-only `LESS`: any order gives the same bytes.
type Place = (bool, u32);

/// `batch`'s posed (`posed`) or rigid entries, opaque runs first, each
/// run's casters near to far along `frame` (the first pass's: every
/// cascade looks along the one sun axis); batch order without a frame.
fn ranked(
    batch: &[(&ShadowCaster<'_>, Geometry, Window)],
    posed: bool,
    kind: MapKind,
    frame: Option<&ShadowFrame>,
) -> Vec<Ranked> {
    let mut rows: Vec<Ranked> = Vec::with_capacity(batch.len());
    let mut cut: Vec<bool> = Vec::with_capacity(batch.len());
    let mut depth: Vec<f32> = Vec::with_capacity(batch.len());
    for (i, (caster, geo, window)) in batch
        .iter()
        .enumerate()
        .filter(|(_, (_, _, window))| window.is_some() == posed)
    {
        rows.push((
            indirect_key(caster, window.is_some(), kind),
            Arc::as_ptr(&geo.vertices).addr(),
            Arc::as_ptr(&geo.indices).addr(),
            i,
        ));
        cut.push(caster.cutout.is_some());
        depth.push(frame.map_or(0.0, |frame| view_depth(frame, caster.bounds)));
    }
    let near = near_to_far(&depth);
    let places: Vec<Place> = cut.into_iter().zip(near).collect();
    packed_order(&rows, &places).unwrap_or_else(|| {
        let mut order: Vec<(Place, Ranked)> = places.into_iter().zip(rows).collect();
        order.sort_unstable_by_key(|&((cut, near), (key, v, i, _))| (cut, key, v, i, near));
        order.into_iter().map(|(_, row)| row).collect()
    })
}

/// The depth `frame` gives the centre of the world box `bounds`: clip z
/// over w, smaller nearer (the maps test `LESS`); behind the eye (w not
/// positive) nearest of all.
fn view_depth(frame: &ShadowFrame, (lo, hi): ([f32; 3], [f32; 3])) -> f32 {
    // The centre relative to the frame's origin, then 1.
    let p = lo
        .iter()
        .zip(&hi)
        .zip(&frame.origin)
        .map(|((l, h), o)| (l + h) * 0.5 - o)
        .chain([1.0]);
    let row = |r: usize| {
        frame
            .view_proj
            .iter()
            .zip(p.clone())
            .map(|(column, x)| column.get(r).copied().unwrap_or(0.0) * x)
            .sum::<f32>()
    };
    let (z, w) = (row(2), row(3));
    if w > f32::EPSILON {
        z / w
    } else {
        f32::NEG_INFINITY
    }
}

/// Each depth's rank, ascending, ties (and NaN) in index order: a
/// permutation of `0..depth.len()`.
fn near_to_far(depth: &[f32]) -> Vec<u32> {
    let mut by: Vec<usize> = (0..depth.len()).collect();
    by.sort_by(|&a, &b| {
        let at = |i: usize| depth.get(i).copied().unwrap_or(0.0);
        at(a).total_cmp(&at(b)).then(a.cmp(&b))
    });
    let mut rank = vec![0_u32; depth.len()];
    for (r, &i) in by.iter().enumerate() {
        if let Some(cell) = rank.get_mut(i) {
            *cell = u32::try_from(r).unwrap_or(u32::MAX);
        }
    }
    rank
}

/// `rows` in (cut, key, mesh, near) order ([`Place`]) through one `u64`
/// sort. A frame's rows hold a handful of distinct keys and meshes (a mesh
/// is its page's buffers), so each row finds its key and mesh in two short
/// lists; the lists are then sorted, and the row's cut bit, key rank and
/// mesh rank are packed above its near rank. Ranks keep the order and the
/// near rank is unique, so this is the order sorting by those fields gives.
/// `None` (the caller sorts) past [`PACKED_MAX_DISTINCT`] keys or meshes, or
/// a near rank past the packing.
fn packed_order(rows: &[Ranked], places: &[Place]) -> Option<Vec<Ranked>> {
    const INDEX_BITS: u32 = 32;
    const RANK_BITS: u32 = 15;
    const CUT_BIT: u32 = INDEX_BITS + 2 * RANK_BITS;
    let mut keys: Vec<IndirectKey> = Vec::new();
    let mut meshes: Vec<(usize, usize)> = Vec::new();
    // Each row's (key slot, mesh slot) in first-seen order.
    let mut slots: Vec<(usize, usize)> = Vec::with_capacity(rows.len());
    for &(key, vertices, indices, _) in rows {
        let k = match keys.iter().position(|&seen| seen == key) {
            Some(k) => k,
            None if keys.len() < PACKED_MAX_DISTINCT => {
                keys.push(key);
                keys.len().saturating_sub(1)
            }
            None => return None,
        };
        let m = match meshes.iter().position(|&seen| seen == (vertices, indices)) {
            Some(m) => m,
            None if meshes.len() < PACKED_MAX_DISTINCT => {
                meshes.push((vertices, indices));
                meshes.len().saturating_sub(1)
            }
            None => return None,
        };
        slots.push((k, m));
    }
    // Slot -> rank in sorted order.
    let ranks = |n: usize, less: &dyn Fn(usize, usize) -> std::cmp::Ordering| {
        let mut by: Vec<usize> = (0..n).collect();
        by.sort_unstable_by(|&a, &b| less(a, b));
        let mut rank = vec![0_u64; n];
        for (r, &slot) in by.iter().enumerate() {
            if let Some(cell) = rank.get_mut(slot) {
                *cell = u64::try_from(r).unwrap_or(u64::MAX);
            }
        }
        rank
    };
    let key_rank = ranks(keys.len(), &|a, b| keys.get(a).cmp(&keys.get(b)));
    let mesh_rank = ranks(meshes.len(), &|a, b| meshes.get(a).cmp(&meshes.get(b)));
    let mut packed: Vec<u64> = Vec::with_capacity(rows.len());
    // Near rank -> row.
    let mut row_at: Vec<Option<usize>> = vec![None; rows.len()];
    for (n, (&(k, m), &(cut, near))) in slots.iter().zip(places).enumerate() {
        *row_at.get_mut(usize::try_from(near).ok()?)? = Some(n);
        let k = *key_rank.get(k)?;
        let m = *mesh_rank.get(m)?;
        packed.push(
            (u64::from(cut) << CUT_BIT)
                | (k << (INDEX_BITS + RANK_BITS))
                | (m << INDEX_BITS)
                | u64::from(near),
        );
    }
    packed.sort_unstable();
    let mask = (1_u64 << INDEX_BITS) - 1;
    packed
        .into_iter()
        .map(|p| {
            rows.get((*row_at.get(usize::try_from(p & mask).ok()?)?)?)
                .copied()
        })
        .collect()
}

/// The most distinct keys or meshes [`packed_order`] looks up in its short
/// lists (each fits its 15-bit rank).
const PACKED_MAX_DISTINCT: usize = 64;

/// The entries of `ranked` whose batch index is in `list`, in `ranked`'s
/// order: what sorting `list`'s own entries gives, as the keys are unique.
/// `member` is scratch, one flag per batch entry.
fn in_pass(member: &mut [bool], list: &[usize], ranked: &[Ranked]) -> Vec<Ranked> {
    member.fill(false);
    for &i in list {
        if let Some(flag) = member.get_mut(i) {
            *flag = true;
        }
    }
    ranked
        .iter()
        .copied()
        .filter(|entry| member.get(entry.3).copied().unwrap_or(false))
        .collect()
}

/// Places `batch`'s cut-out textures in `textures` (the
/// registry's first fit under `room`), each element settled as its cut-out
/// ([`member_untracked`]). Whether any was added or changed settled.
fn place_members(
    textures: &mut TextureRegistry,
    batch: &[(&ShadowCaster<'_>, Geometry, Window)],
    room: u32,
) -> bool {
    let mut changed = false;
    let mut last = None;
    for cutout in batch
        .iter()
        .filter_map(|(caster, _, _)| caster.cutout.as_ref())
    {
        let key = texture_registry::key(cutout.texture, Some(cutout.sampler));
        let untracked = member_untracked(cutout);
        // A run of one part's placements shares its cut-out.
        if last == Some((key, untracked)) {
            continue;
        }
        last = Some((key, untracked));
        // A held texture that settled since it was added (a
        // queued atlas settles a frame after its upload) leaves vulkano's
        // per-draw tracking: the set is rebuilt, its indices unchanged.
        if let Some((array, at)) = textures.find(key) {
            changed |= textures.set_settled(array, at, untracked);
            continue;
        }
        let (array, _) = textures.array_for(&[key], room.max(1));
        let added = textures.texture(
            array,
            (cutout.texture, Some(cutout.sampler)),
            None,
            untracked,
        );
        changed |= added.is_some_and(|(_, new)| new);
    }
    changed
}

/// The set 0 rebuild this frame's upload makes, or `None` when no run is
/// drawn (no upload). A member change (`resized`) on a frame without an
/// upload waits in `stale` for the next one, drawn or not this frame.
const fn set_rebuild(stale: &mut bool, resized: bool, drawn: bool) -> Option<bool> {
    *stale |= resized;
    if drawn {
        Some(std::mem::replace(stale, false))
    } else {
        None
    }
}

/// Set 0 number `array` of `sets` (a run's, `Indirect::sets`).
fn set_zero(sets: &[Arc<DescriptorSet>], array: usize) -> Result<Arc<DescriptorSet>, RenderError> {
    sets.get(array).cloned().ok_or(RenderError::Vulkan {
        context: "bind the indirect caster set",
        source: "a run names a set 0 past the split".into(),
    })
}

/// Set 0: the records, and `members`' textures as the variable-count array.
fn caster_set(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    data: &Subbuffer<[CasterData]>,
    members: &TextureArray,
    capacity: u32,
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
        context: "take the indirect caster set layout",
        source: "no set 0".into(),
    })?;
    // Never 0: vulkano 0.35 frees a variable-count set allocated at count 0
    // as a fixed one and spins forever on the drop. Element 0 is then left
    // unwritten (`PARTIALLY_BOUND`) and no record names it.
    let count = u32::try_from(members.views().len().max(1)).unwrap_or(u32::MAX);
    if count > capacity {
        return Err(RenderError::Vulkan {
            context: "fill the cut-out caster array",
            source: format!("{count} textures exceed the array's {capacity}").into(),
        });
    }
    let mut writes = vec![WriteDescriptorSet::buffer(CASTERS_BINDING, data.clone())];
    if !members.views().is_empty() {
        let pairs = members
            .views()
            .iter()
            .zip(members.samplers())
            .map(|(view, sampler)| Some((Arc::clone(view), Arc::clone(sampler.as_ref()?))))
            .collect::<Option<Vec<_>>>()
            .ok_or(RenderError::Vulkan {
                context: "fill the cut-out caster array",
                source: "a cut-out texture with no sampler".into(),
            })?;
        writes.push(WriteDescriptorSet::image_view_sampler_array(
            CUTOUTS_BINDING,
            0,
            pairs,
        ));
    }
    let set = DescriptorSet::new_variable(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        count,
        writes,
        [],
    )
    .map_err(RenderError::vulkan("create the indirect caster set"))?;
    // The untracked members leave vulkano's tracking after the write: it
    // gathered every element per tracked run and again in `build()` (build
    // cost: ~40-60 per run, ~45 runs at Gadd's).
    let invalidates: Vec<_> = crate::texture_registry::true_ranges(members.settled())
        .into_iter()
        .map(|(first, count)| {
            InvalidateDescriptorSet::invalidate_array(CUTOUTS_BINDING, first, count)
        })
        .collect();
    if !invalidates.is_empty() {
        set.invalidate(&invalidates)
            .map_err(RenderError::vulkan("untrack the settled cut-out textures"))?;
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::{
        PACKED_MAX_DISTINCT, Place, Ranked, ShadowFrame, in_pass, merge, packed_order, set_rebuild,
    };
    use vulkano::command_buffer::DrawIndexedIndirectCommand;

    /// **A member change on a frame that draws no run rebuilds set 0 at the
    /// next upload**: a frame whose only casters are a posed translucent group
    /// no cascade keeps replaces the members and uploads nothing; the next
    /// frame, members unchanged, draws and must rebuild; the one after must
    /// not.
    ///
    /// Fails on the change dropped with the skipped upload (the next frame's
    /// records index the old set 0), or kept pending forever.
    #[test]
    fn a_member_change_on_an_undrawn_frame_waits_for_the_next_upload() {
        // (resized, drawn) per frame, then the upload's rebuild.
        let frames = [
            ((true, false), None),
            ((false, true), Some(true)),
            ((false, true), Some(false)),
            ((true, true), Some(true)),
        ];
        let mut stale = false;
        for (at, ((resized, drawn), rebuild)) in frames.into_iter().enumerate() {
            assert_eq!(
                set_rebuild(&mut stale, resized, drawn),
                rebuild,
                "frame {at}"
            );
        }
    }

    /// **A pass's [`in_pass`] list is the order sorting its own
    /// entries gave** (`Indirect::append` sorted each pass's list before):
    /// 600 batch entries of a few keys and meshes (ties on everything but
    /// the index), a third of them the other kind (left out of `ranked`, as
    /// `append` filtered them), five random pass lists.
    ///
    /// Fails on `in_pass` taking the list's own order, an entry outside the
    /// list or of the other kind kept, or one dropped.
    #[test]
    fn a_pass_takes_its_entries_in_its_own_sorted_order() {
        let mut seed = 0x5EED_u64;
        let mut next = move |bound: u64| {
            seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = seed;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            (z ^ (z >> 31)) % bound
        };
        let entries: Vec<(Ranked, bool)> = (0..600)
            .map(|i| {
                let key = (
                    u32::try_from(next(2)).expect("small") * 12 + 20,
                    0,
                    (next(2) == 0).then_some(12),
                    Some(16),
                    None,
                    crate::FaceCull::None,
                );
                let mesh = usize::try_from(next(5)).expect("small");
                let kind = next(3) != 0;
                ((key, 0x1000 + mesh, 0x2000 + mesh % 2, i), kind)
            })
            .collect();
        let mut ranked: Vec<Ranked> = entries
            .iter()
            .filter(|(_, kind)| *kind)
            .map(|(entry, _)| *entry)
            .collect();
        ranked.sort_unstable();
        let mut member = vec![false; entries.len()];
        for _ in 0..5 {
            let list: Vec<usize> = (0..entries.len()).filter(|_| next(2) == 0).collect();
            let mut expected: Vec<Ranked> = list
                .iter()
                .filter_map(|&i| entries.get(i))
                .filter(|(_, kind)| *kind)
                .map(|(entry, _)| *entry)
                .collect();
            expected.sort_unstable();
            assert_eq!(in_pass(&mut member, &list, &ranked), expected);
        }
    }

    /// **`packed_order` gives the order sorting by (cut, key, mesh, near
    /// rank) gives**: 2,000 rows of a few keys (one an absent option) and a
    /// few meshes in random batch order, a random cut bit and a random near
    /// rank each; and past `PACKED_MAX_DISTINCT` meshes it declines
    /// (`ranked` then sorts the rows).
    ///
    /// Fails on a cut-out row before an opaque one, a rank that does not follow
    /// its key's or mesh's order, the near rank packed above the ranks, a row
    /// dropped or doubled. The expected order is the full tuples'
    /// `sort_unstable`.
    #[test]
    fn the_packed_order_puts_opaque_first_and_runs_near_to_far() {
        let mut seed = 0x00C0_FFEE_u64;
        let mut next = move |bound: u64| {
            seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = seed;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            (z ^ (z >> 31)) % bound
        };
        let mut batch: Vec<usize> = (0..2000).collect();
        for at in (1..batch.len()).rev() {
            let other =
                usize::try_from(next(u64::try_from(at).expect("small") + 1)).expect("small");
            batch.swap(at, other);
        }
        let rows: Vec<Ranked> = batch
            .iter()
            .map(|&i| {
                let key = (
                    u32::try_from(next(3)).expect("small") * 12 + 20,
                    4,
                    (next(2) == 0).then_some(12),
                    Some(16),
                    (next(4) == 0).then_some(28),
                    crate::FaceCull::None,
                );
                let mesh = usize::try_from(next(4)).expect("small");
                (key, 0x9000 - 0x100 * mesh, 0x2000 + mesh % 2, i)
            })
            .collect();
        // A random permutation for the near ranks, a random cut bit.
        let mut near: Vec<u32> = (0..2000).collect();
        for at in (1..near.len()).rev() {
            let other =
                usize::try_from(next(u64::try_from(at).expect("small") + 1)).expect("small");
            near.swap(at, other);
        }
        let places: Vec<Place> = near.iter().map(|&n| (next(2) == 0, n)).collect();
        let mut expected: Vec<(Place, Ranked)> =
            places.iter().copied().zip(rows.iter().copied()).collect();
        expected.sort_unstable_by_key(|&((cut, near), (key, v, i, _))| (cut, key, v, i, near));
        let expected: Vec<Ranked> = expected.into_iter().map(|(_, row)| row).collect();
        assert_eq!(packed_order(&rows, &places), Some(expected));
        let many: Vec<Ranked> = (0..=PACKED_MAX_DISTINCT)
            .map(|i| {
                (
                    (20, 4, None, None, None, crate::FaceCull::None),
                    0x1000 + i,
                    0x2000,
                    i,
                )
            })
            .collect();
        let many_places: Vec<Place> = (0..many.len())
            .map(|n| (false, u32::try_from(n).expect("small")))
            .collect();
        assert_eq!(packed_order(&many, &many_places), None);
    }

    /// **Near to far along the frame**: under an orthographic frame (w 1)
    /// the depth is the box centre's clip z less the origin; a box behind a
    /// perspective eye (w not positive) is nearest; ties keep index order.
    /// Fails if the centre, the origin or the divide is dropped, or the ranks
    /// are reversed.
    #[test]
    fn casters_rank_near_to_far_by_clip_depth() {
        use super::{near_to_far, view_depth};
        let ortho = ShadowFrame {
            view_proj: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 0.5, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            origin: [0.0, 0.0, 10.0],
            radius: 1.0,
            texel_world: 1.0,
            axes: [[0.0; 3]; 3],
            depth: [0.0, 1.0],
            pancake: false,
            seen: None,
        };
        let at = |z: f32| ([0.0, 0.0, z - 1.0], [2.0, 2.0, z + 1.0]);
        assert!((view_depth(&ortho, at(14.0)) - 2.0).abs() < 1e-6);
        let depths: Vec<f32> = [16.0, 12.0, 14.0, 12.0]
            .map(|z| view_depth(&ortho, at(z)))
            .to_vec();
        assert_eq!(near_to_far(&depths), vec![3, 0, 2, 1]);
        // A perspective w row (w = view z): a box behind the eye is nearest.
        let mut persp = ortho;
        persp.view_proj[2][3] = 1.0;
        persp.view_proj[3][3] = 0.0;
        assert_eq!(view_depth(&persp, at(4.0)), f32::NEG_INFINITY);
        assert!(view_depth(&persp, at(14.0)).is_finite());
    }

    /// A one-instance command of mesh `(index_count, first_index,
    /// vertex_offset)` for the record at `position`, as `append` builds it.
    fn one(mesh: (u32, u32, u32), position: u32) -> DrawIndexedIndirectCommand {
        DrawIndexedIndirectCommand {
            index_count: mesh.0,
            instance_count: 1,
            first_index: mesh.1,
            vertex_offset: mesh.2,
            first_instance: position,
        }
    }

    /// Every (mesh, record) pair `commands` draw, in order.
    fn drawn(commands: &[DrawIndexedIndirectCommand]) -> Vec<((u32, u32, u32), u32)> {
        commands
            .iter()
            .flat_map(|c| {
                let mesh = (c.index_count, c.first_index, c.vertex_offset);
                let end = c
                    .first_instance
                    .checked_add(c.instance_count)
                    .expect("a record range inside u32");
                (c.first_instance..end).map(move |at| (mesh, at))
            })
            .collect()
    }

    /// **The merged commands draw exactly the casters' (mesh, record) pairs,
    /// one sub-draw per mesh stretch**: A at 0..3 is one
    /// command of 3; the record after a gap, a mesh change (B), and A again
    /// after B each start their own; a mesh differing only in its vertex
    /// offset or its first index is another mesh. **Adversarial:** an
    /// instance count at `u32::MAX` never wraps into a merge.
    ///
    /// Fails on merging across a mesh change (B drawn as A, the pair set
    /// differs); merging across a position gap (A at 4 joins 0..3, so record 3
    /// is drawn and 4 is not); a mesh compared on `index_count` alone; a
    /// wrapping count.
    #[test]
    fn merged_commands_draw_the_same_mesh_record_pairs() {
        let a = (6, 0, 0);
        let b = (6, 6, 4);
        let a_moved = (6, 0, 4);
        let a_later = (6, 6, 0);
        let casters = [
            one(a, 0),
            one(a, 1),
            one(a, 2),
            one(a, 4),
            one(b, 5),
            one(a, 6),
            one(a_moved, 7),
            one(a_later, 8),
        ];
        let mut commands: Vec<DrawIndexedIndirectCommand> = Vec::new();
        for command in casters {
            if !commands
                .last_mut()
                .is_some_and(|last| merge(last, &command))
            {
                commands.push(command);
            }
        }
        assert_eq!(drawn(&commands), drawn(&casters));
        let shape: Vec<(u32, u32)> = commands
            .iter()
            .map(|c| (c.first_instance, c.instance_count))
            .collect();
        assert_eq!(shape, [(0, 3), (4, 1), (5, 1), (6, 1), (7, 1), (8, 1)]);

        let mut full = one(a, 0);
        full.instance_count = u32::MAX;
        let next = one(a, u32::MAX);
        assert!(!merge(&mut full, &next), "a count that would wrap");
        assert_eq!(full.instance_count, u32::MAX);
    }
}
