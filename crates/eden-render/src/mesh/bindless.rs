//! **The bindless prop path** -- the only mesh record (the features below are
//! the device floor). vulkano's `AutoCommandBufferBuilder::build` costs ~11 us
//! per RECORDED draw, and this collapses a pipeline's draws into one
//! `draw_indexed_indirect` per geometry page.
//!
//! # The four pieces
//!
//! 1. **Textures**: set 2 is `sampler` + an unsized, partially bound,
//!    variable-count `texture2D[]` holding the white texel at 0 and, from 1,
//!    the atlases the scene's live parts and the frame's draws name
//!    (`MeshPass::refresh_bindless_textures`), not every upload. A draw
//!    carries its index in `pal.z`. A frame naming more atlases than the
//!    device's array holds splits them over several set-2 arrays
//!    (`crate::texture_registry`); each draw's array rides with its page
//!    ordinal, so a run binds one.
//! 2. **Per-draw data**: one [`DrawData`]
//!    per draw in a storage buffer at set 0 binding 3, read at
//!    `gl_InstanceIndex`. With `instanceCount == 1`,
//!    `gl_InstanceIndex == firstInstance`, so the draw's slot rides in the
//!    indirect command and `shaderDrawParameters` is not needed.
//! 3. **Geometry**: every [`super::GpuMesh`] is sub-allocated from a shared page
//!    ([`MeshPass::upload_mesh`]); this path binds the page whole and
//!    addresses a mesh by its first index and base vertex. The shadow caster
//!    layout reads the same bytes as slices, so there is ONE copy of the
//!    geometry.
//! 4. **Indirect**: draws packed by band ([`super::DrawBand`]), opaque buckets
//!    grouped by (pipeline, page), painter-sorted buckets in the caller's
//!    order, then one `draw_indexed_indirect` per contiguous run.
//!
//! # Ordering, stated because `mesh_picture_tests` proves the depth buffer by it
//!
//! Draws in an opaque bucket (bands 1-3, 12-14) are **reordered** by
//! (pipeline, page). That is safe only for draws that write depth: a blended
//! draw that writes none makes order visible. Such draws belong in the
//! painter-sorted bands (4-11, 15, 16), which keep the caller's far-to-near
//! order here (`scene::queue_order`). Since `.amat` parts take their `GRMT`
//! band no binary part is a no-write draw in an opaque bucket; 16 layered
//! retail parts are (`mf 0x40`,
//! `geometry::tests::the_retail_binary_draw_order_census`).
//!
//! # Features (for the `MoltenVK` check)
//!
//! Vulkan 1.2 `runtimeDescriptorArray`, `descriptorBindingPartiallyBound`,
//! `descriptorBindingVariableDescriptorCount`,
//! `shaderSampledImageArrayNonUniformIndexing`; core-optional
//! `multiDrawIndirect` and `drawIndirectFirstInstance`: all six are the
//! device floor (`device::floor_features`).

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    command_buffer::{
        AutoCommandBufferBuilder, DrawIndexedIndirectCommand, PrimaryAutoCommandBuffer,
    },
    descriptor_set::{
        DescriptorSet, InvalidateDescriptorSet, WriteDescriptorSet, layout::DescriptorBindingFlags,
    },
    device::Device,
    pipeline::{
        GraphicsPipeline, PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
        layout::PipelineDescriptorSetLayoutCreateInfo,
    },
};

use super::registry::{MeshProgram, Program};
use super::{
    AtlasId, Camera, DrawBand, DrawPhase, MeshDraw, MeshPass, Page, PipelineKey, RecordStats,
};
use crate::texture_registry::{self, TextureArray, TextureRegistry};
use crate::{error::RenderError, shaders::entry_point};

const BINDLESS_VERT: &[u8] = include_bytes!("../../shaders/mesh_bindless.vert.spv");
const BINDLESS_FRAG: &[u8] = include_bytes!("../../shaders/mesh_bindless.frag.spv");

/// The texture array's declared capacity. The variable count actually
/// allocated is `1 + atlases`; this is only the layout's ceiling.
const TEXTURE_CAPACITY: u32 = 16_384;

/// Set 2's texture array binding (`mesh_bindless.frag` `atlases[]`).
const TEXTURE_ARRAY_BINDING: u32 = 1;

/// One draw's record in the per-draw storage buffer: the model matrix, colour
/// and flags, with the texture index in `pal[2]` and the stage-table record in
/// `pal[3]`, then the seven slot textures' array indices, then `extra` (`x` =
/// the opacity). 160 bytes, `std430`-compatible as laid out (a `mat4` then six
/// 16-byte vectors); `mesh_bindless.vert` declares it too.
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub(super) struct DrawData {
    model: [f32; 16],
    base_and_flag: [f32; 4],
    texture_flag: [f32; 4],
    pal: [u32; 4],
    textures: [u32; 8],
    extra: [f32; 4],
}

/// Where one mesh sits: which of this frame's pages (an ordinal), and its
/// first index and base vertex in that page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Slot {
    arena: usize,
    first_index: u32,
    base_vertex: u32,
}

/// The bindless state, owned by [`MeshPass::bindless`] once built.
#[derive(Debug)]
pub(super) struct Bindless {
    /// The device's bindless layout (`registry::MeshProgram`); the pipelines
    /// are the device's too, asked for per frame by key.
    layout: Arc<PipelineLayout>,
    /// Set 0: rig, camera, per-draw storage. Rebuilt when `draws` grows.
    set0: Arc<DescriptorSet>,
    draws: Subbuffer<[DrawData]>,
    commands: Subbuffer<[DrawIndexedIndirectCommand]>,
    /// Set 2, one per array of `registry`: sampler + the white texel, then
    /// that array's views.
    textures: Vec<Arc<DescriptorSet>>,
    /// The atlases the caller's live parts and this
    /// frame's draws name, never every upload
    /// ([`MeshPass::refresh_bindless_textures`]), keyed by view (a replaced
    /// atlas's new view rebuilds the sets), each settled or not
    /// (`MeshPass::atlas_settled`: a settled element leaves vulkano's
    /// per-draw tracking).
    registry: TextureRegistry,
    /// Per array, a draw's texture word (`1 + atlas`, `0` = white) to its
    /// set 2 index.
    slot_of: Vec<Vec<u32>>,
    /// Each of this frame's draws' array (caller order); empty: all array 0.
    draw_array: Vec<usize>,
}

/// A second camera's bindless per-record state (the
/// water reflection's and each probe face's, `mesh::reflect`): set 0 over
/// the spare's camera and its own draw and indirect buffers. The layout and
/// the texture array stay the main state's.
#[derive(Debug)]
pub(crate) struct BindlessSpare {
    set0: Arc<DescriptorSet>,
    draws: Subbuffer<[DrawData]>,
    commands: Subbuffer<[DrawIndexedIndirectCommand]>,
}

impl MeshPass {
    /// Builds the bindless state if it is not yet (over the camera buffer in
    /// place now).
    ///
    /// # Errors
    ///
    /// As the state's build.
    pub(super) fn bindless_ready(&mut self) -> Result<(), RenderError> {
        self.bindless_state().map(|_| ())
    }

    /// With the spare's camera buffer swapped in (`MeshPass::swap_reflect`):
    /// exchanges the bindless state's set 0 and draw and indirect buffers
    /// with `spare`'s, building `spare` on its first use. Twice is the
    /// identity.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the state or a buffer cannot be built.
    pub(super) fn swap_bindless_spare(
        &mut self,
        spare: &mut Option<BindlessSpare>,
    ) -> Result<(), RenderError> {
        if spare.is_none() {
            let layout = Arc::clone(&self.bindless_state()?.layout);
            let draws = crate::host_buffer::written_defaults(
                self.device.memory_allocator(),
                BufferUsage::STORAGE_BUFFER,
                1,
                "allocate the spare draw buffer",
            )?;
            let commands = crate::host_buffer::written_defaults(
                self.device.memory_allocator(),
                BufferUsage::INDIRECT_BUFFER,
                1,
                "allocate the spare indirect buffer",
            )?;
            let set0 = self.bindless_set0(&layout, &draws)?;
            *spare = Some(BindlessSpare {
                set0,
                draws,
                commands,
            });
        }
        let (Some(spare), Some(state)) = (spare.as_mut(), self.bindless.as_deref_mut()) else {
            return Ok(());
        };
        std::mem::swap(&mut state.set0, &mut spare.set0);
        std::mem::swap(&mut state.draws, &mut spare.draws);
        std::mem::swap(&mut state.commands, &mut spare.commands);
        Ok(())
    }
}

/// One contiguous run of draws sharing a pipeline and a page: one indirect
/// call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Run {
    pipeline: usize,
    arena: usize,
    phase: DrawPhase,
    start: usize,
    end: usize,
}

/// The pipeline ordinal of a draw whose pipeline a worker is still building
/// (`MeshPipelines::ready_or_build`): its runs are skipped.
const NOT_READY: usize = usize::MAX;

/// The fewest indirect runs after a tracked head worth an untracked
/// secondary: the group's two render-pass breaks against ~45 us of
/// `build()` per tracked command (Gadd's).
const UNTRACKED_MIN_RUNS: usize = 4;

/// One group's commands for one untracked secondary, owned, so
/// the plan can hand it to whichever thread records it (today the frame thread,
/// [`record_segments`]).
struct Segment {
    /// Executed in the OIT pair pass (else the scene or late pass).
    in_pair: bool,
    subpass: vulkano::render_pass::Subpass,
    cmds: Vec<crate::untracked::Cmd>,
}

const _: fn() = || {
    fn sendable<T: Send>() {}
    sendable::<Segment>();
};

/// A group the run loop executes after its tracked head.
#[derive(Debug, Clone, Copy)]
struct PlannedGroup {
    head: usize,
    /// One past the group's last member.
    end: usize,
    /// Its [`FramePlan::segments`] entry; `None`, every member still building.
    segment: Option<usize>,
}

/// A frame's untracked groups, planned before the run loop.
#[derive(Default)]
struct FramePlan {
    segments: Vec<Segment>,
    /// By head in `runs`, ascending.
    groups: Vec<PlannedGroup>,
}

/// The planned group whose head is `head`.
fn planned_at(list: &[PlannedGroup], head: usize) -> Option<PlannedGroup> {
    list.binary_search_by_key(&head, |group| group.head)
        .ok()
        .and_then(|at| list.get(at))
        .copied()
}

/// The untracked groups of `runs`, `(head, end)`: what the run loop's walk
/// meets: a run still building is passed over, any other is a
/// tracked head whose group ([`untracked_group_end`], not past a splice inside
/// the band) goes untracked when it is long enough.
fn group_spans(
    runs: &[Run],
    bands: &[DrawBand],
    cut: &[bool],
    (pair, min_runs): (bool, usize),
) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut head = 0_usize;
    while let Some(run) = runs.get(head) {
        if run.pipeline == NOT_READY {
            head = head.saturating_add(1);
            continue;
        }
        let end = untracked_group_end(runs, bands, head, pair);
        // And not past a splice inside the band.
        let end = (head.saturating_add(1)..end)
            .find(|&q| {
                runs.get(q)
                    .is_some_and(|run| cut.get(run.start).copied().unwrap_or(false))
            })
            .unwrap_or(end);
        if end.saturating_sub(head) > min_runs {
            spans.push((head, end));
            head = end;
        } else {
            head = head.saturating_add(1);
        }
    }
    spans
}

/// Plans the frame's untracked groups (the frame thread, after
/// every host write of the frame): the scene / late / pair groups. Nothing
/// here records.
fn plan_segments(
    (runs, bands, cut): (&[Run], &[DrawBand], &[bool]),
    (pipelines, pages): (&[Arc<GraphicsPipeline>], &[Arc<Page>]),
    (bindless, palette_set): (&BindlessFrame, &Arc<DescriptorSet>),
    (phase, headless): (Option<&(dyn crate::oit::OitPhase + '_)>, bool),
) -> Result<FramePlan, RenderError> {
    let mut plan = FramePlan::default();
    let Some(phase) = phase else {
        return Ok(plan);
    };
    let pair = phase.pair_untracked_subpass().is_some();
    // Per page ordinal: its draws' texture array (`BindlessFrame::textures`).
    let sets: Vec<Arc<[Arc<DescriptorSet>]>> = bindless
        .textures
        .iter()
        .map(|textures| -> Arc<[Arc<DescriptorSet>]> {
            Arc::new([
                Arc::clone(&bindless.set0),
                Arc::clone(palette_set),
                Arc::clone(textures),
            ])
        })
        .collect();
    let cmd = |pipeline: &Arc<GraphicsPipeline>, page: &Arc<Page>, member: &Run| {
        let sets = sets.get(member.arena)?;
        Some(crate::untracked::Cmd::Indirect(
            crate::untracked::OwnedIndirect {
                pipeline: Arc::clone(pipeline),
                layout: Arc::clone(&bindless.layout),
                sets: Arc::clone(sets),
                vertices: page.vertices.clone(),
                indices: page.indices.clone(),
                commands: bindless
                    .commands
                    .clone()
                    .slice(member.start as u64..member.end as u64),
            },
        ))
    };
    let pair_subpass = || {
        phase
            .pair_untracked_subpass()
            .cloned()
            .ok_or(RenderError::Vulkan {
                context: "plan the OIT pair's untracked runs",
                source: "the phase cannot resume its pair pass".into(),
            })
    };
    // A one-sample twin's break is cheap (`OitPhase::cheap_breaks`): every
    // stretch goes untracked there, the head alone included.
    let min_runs = if !pair && phase.cheap_breaks() {
        0
    } else {
        UNTRACKED_MIN_RUNS
    };
    for (head, end) in group_spans(runs, bands, cut, (pair, min_runs)) {
        // Headless, the head is the segment's first member.
        let first = if headless {
            head
        } else {
            head.saturating_add(1)
        };
        let cmds: Vec<_> = runs
            .get(first..end)
            .unwrap_or_default()
            .iter()
            .filter_map(|member| {
                pipelines
                    .get(member.pipeline)
                    .zip(pages.get(member.arena))
                    .and_then(|(pipeline, page)| cmd(pipeline, page, member))
            })
            .collect();
        let in_pair = runs
            .get(head)
            .is_some_and(|run| run.phase == DrawPhase::Oit);
        let segment = if cmds.is_empty() {
            None
        } else {
            plan.segments.push(Segment {
                in_pair,
                subpass: if in_pair {
                    pair_subpass()?
                } else {
                    phase.untracked_subpass().clone()
                },
                cmds,
            });
            Some(plan.segments.len().saturating_sub(1))
        };
        plan.groups.push(PlannedGroup { head, end, segment });
    }
    Ok(plan)
}

/// One secondary per segment, in order: last frame's when nothing
/// it names changed ([`crate::untracked::Reuse`]), else recorded
/// here. The one place a worker pool replaces.
fn record_segments(
    segments: &[Segment],
    waited: crate::frame_gate::Waited,
    device: &crate::device::RenderDevice,
    viewport: &vulkano::pipeline::graphics::viewport::Viewport,
    reuse: &mut crate::untracked::Reuse,
) -> Result<Vec<Arc<crate::untracked::UntrackedSecondary>>, RenderError> {
    let record = |segment: &Segment| {
        let mut out = crate::untracked::Recorder::with_waited(
            waited,
            device,
            &segment.subpass,
            viewport.clone(),
            true,
        )?;
        for cmd in &segment.cmds {
            out.record(cmd)?;
        }
        out.finish()
    };
    let mut secondaries = Vec::with_capacity(segments.len());
    for segment in segments {
        let mut key = crate::untracked::Key::new(&segment.subpass, viewport);
        for cmd in &segment.cmds {
            key.cmd(cmd);
        }
        let secondary = if let Some(kept) = reuse.take(&key) {
            kept
        } else {
            let recorded = record(segment)?;
            reuse.keep(key, &recorded);
            recorded
        };
        secondaries.push(secondary);
    }
    Ok(secondaries)
}

/// One past the last run of the untracked group `head` opens: the runs after
/// it in its band and phase. The OIT pair pass groups only when `pair` (the
/// phase can resume it, [`crate::oit::OitPhase::execute_untracked_pair`]);
/// otherwise each of its runs stays tracked. A run still building
/// (`NOT_READY`) stays in the group and records nothing.
fn untracked_group_end(runs: &[Run], bands: &[DrawBand], head: usize, pair: bool) -> usize {
    let Some(first) = runs.get(head) else {
        return head;
    };
    if first.phase == DrawPhase::Oit && !pair {
        return head.saturating_add(1);
    }
    let band = bands.get(first.start).copied();
    let rest = runs
        .get(head.saturating_add(1)..)
        .unwrap_or_default()
        .iter()
        .take_while(|run| run.phase == first.phase && bands.get(run.start).copied() == band)
        .count();
    head.saturating_add(1).saturating_add(rest)
}

/// `upload_bindless_frame`'s draw order, palettes and stage records.
type UploadTables<'a> = (
    &'a [usize],
    &'a [super::palette::Pal],
    &'a [([u32; super::MAX_TSS_STAGES], u32)],
);

/// [`MeshPass::resolve_bindless_draws`]' answer: the bindless pipelines, the
/// pages, each page ordinal's texture array and each draw's [`Packable`].
type ResolvedDraws = (
    Vec<Arc<GraphicsPipeline>>,
    Vec<Arc<Page>>,
    Vec<usize>,
    Vec<Packable>,
);

/// The bindless handles a frame's runs bind, cloned out of [`Bindless`].
struct BindlessFrame {
    layout: Arc<PipelineLayout>,
    set0: Arc<DescriptorSet>,
    /// Set 2 per page ordinal: the texture array its draws index.
    textures: Vec<Arc<DescriptorSet>>,
    commands: Subbuffer<[DrawIndexedIndirectCommand]>,
}

/// One draw as [`pack`] sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Packable {
    /// Its pipeline ordinal.
    pub(super) pipeline: usize,
    /// Its render-queue bucket.
    pub(super) band: DrawBand,
    /// Its material pass ([`MeshDraw::pass`]).
    pub(super) pass: u8,
    /// Where its geometry sits.
    pub(super) slot: Slot,
    /// Its index count.
    pub(super) index_count: u32,
    /// Its pass of the frame ([`DrawPhase`]): the first sort key.
    pub(super) phase: DrawPhase,
    /// How many instances it draws (1, or an instanced draw's count): its
    /// command's `instanceCount`, and as many consecutive draw records.
    pub(super) instances: u32,
    /// The input whose draw records this one reads, writing none of its own
    /// ([`record_owner`]): one of an earlier phase, so packed before it.
    pub(super) records_of: Option<usize>,
}

/// The packing, free of any GPU object so it is unit-testable: each input is
/// a [`Packable`] in caller order. Returns the draw order (indices into the
/// input), the indirect commands in that order (`firstInstance` = the draw's
/// position in that order), and the runs.
///
/// Order: by the band's frame phase, then the band (the
/// bucket is the primary key and nothing sorts across buckets); inside a
/// painter-sorted bucket the caller's order (`Scene::record` hands them back
/// to front), inside any other bucket by material pass and then grouped by
/// (pipeline, page) — every pass 0 before any later pass, so a later pass's
/// `EQUAL` test always finds its own pass 0's depth. The sort is stable, so
/// ties keep the caller's order.
pub(super) fn pack(draws: &[Packable]) -> (Vec<usize>, Vec<DrawIndexedIndirectCommand>, Vec<Run>) {
    pack_in(draws, true)
}

/// [`pack`]; without `sort`, the caller's order (the direct-record reference,
/// [`MeshPass::set_direct_record`]).
fn pack_in(
    draws: &[Packable],
    sort: bool,
) -> (Vec<usize>, Vec<DrawIndexedIndirectCommand>, Vec<Run>) {
    let mut order: Vec<(usize, Packable)> = draws.iter().copied().enumerate().collect();
    order.sort_by_key(|&(i, draw)| {
        if !sort {
            // Stable: every key equal keeps the caller's order.
            return None;
        }
        Some(if draw.band.sorted_by_distance() {
            (draw.phase, draw.band.phase(), draw.band, 0, 0, 0, i)
        } else {
            (
                draw.phase,
                draw.band.phase(),
                draw.band,
                draw.pass,
                draw.pipeline,
                draw.slot.arena,
                0,
            )
        })
    });
    let mut commands = Vec::with_capacity(order.len());
    let mut runs: Vec<Run> = Vec::new();
    // The draw records are laid out in this order, an instanced draw's one per
    // instance: `firstInstance` is the draw's first record.
    let mut record = 0_u32;
    let mut first_records = vec![0_u32; draws.len()];
    for (position, &(i, draw)) in order.iter().enumerate() {
        let Packable {
            pipeline,
            slot,
            index_count,
            phase,
            instances,
            records_of,
            ..
        } = draw;
        let first_instance = records_of
            .and_then(|owner| first_records.get(owner).copied())
            .unwrap_or(record);
        if let Some(first) = first_records.get_mut(i) {
            *first = first_instance;
        }
        commands.push(DrawIndexedIndirectCommand {
            index_count,
            instance_count: instances,
            first_index: slot.first_index,
            vertex_offset: slot.base_vertex,
            first_instance,
        });
        if records_of.is_none() {
            record = record.saturating_add(instances);
        }
        let end = position.saturating_add(1);
        match runs.last_mut() {
            Some(run)
                if run.pipeline == pipeline && run.arena == slot.arena && run.phase == phase =>
            {
                run.end = end;
            }
            _ => runs.push(Run {
                pipeline,
                arena: slot.arena,
                phase,
                start: position,
                end,
            }),
        }
    }
    (order.into_iter().map(|(i, _)| i).collect(), commands, runs)
}

/// `runs` cut wherever a `cuts` band starts inside one, so a splice
/// (`world_order`) lands between two runs. `bands` is each packed position's
/// band, ascending; a run spanning bands 3 → 11 over a cut at 4 becomes two.
/// The keys may be [`crate::world_order::QueueAt`]s, so a splice
/// inside a band cuts there too.
pub(super) fn cut_runs<K: Ord + Copy>(runs: Vec<Run>, bands: &[K], cuts: &[K]) -> Vec<Run> {
    if cuts.is_empty() {
        return runs;
    }
    let crosses = |p: usize| {
        let (Some(&before), Some(&at)) = (bands.get(p.wrapping_sub(1)), bands.get(p)) else {
            return false;
        };
        cuts.iter().any(|&cut| before < cut && cut <= at)
    };
    let mut out = Vec::with_capacity(runs.len());
    for run in runs {
        let mut start = run.start;
        for p in run.start.saturating_add(1)..run.end {
            if crosses(p) {
                out.push(Run {
                    start,
                    end: p,
                    ..run
                });
                start = p;
            }
        }
        out.push(Run { start, ..run });
    }
    out
}

impl Default for DrawData {
    fn default() -> Self {
        Self {
            model: [0.0; 16],
            base_and_flag: [0.0; 4],
            texture_flag: [0.0; 4],
            pal: [0; 4],
            textures: [0; 8],
            extra: [0.0; 4],
        }
    }
}

/// The bindless program's stages and layout: built once per device by
/// `registry::MeshPipelines::program`. Set 2's texture array is widened to
/// [`TEXTURE_CAPACITY`], partially bound, with a variable count.
pub(super) fn bindless_program(vk: &Arc<Device>) -> Result<MeshProgram, RenderError> {
    let vertex = entry_point(vk, "mesh_bindless.vert", BINDLESS_VERT)?;
    let fragment = entry_point(vk, "mesh_bindless.frag", BINDLESS_FRAG)?;
    let stages = [
        PipelineShaderStageCreateInfo::new(vertex.clone()),
        PipelineShaderStageCreateInfo::new(fragment.clone()),
    ];
    let mut info = PipelineDescriptorSetLayoutCreateInfo::from_stages(&stages);
    let array = info
        .set_layouts
        .get_mut(2)
        .and_then(|set| set.bindings.get_mut(&1))
        .ok_or(RenderError::Vulkan {
            context: "derive the bindless layout",
            source: "mesh_bindless.frag must declare the texture array at set 2 binding 1".into(),
        })?;
    array.binding_flags |=
        DescriptorBindingFlags::PARTIALLY_BOUND | DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT;
    // The declared count counts against the device's sampled-image limits
    // (the set is not update-after-bind): a device below `TEXTURE_CAPACITY`
    // gets the array it can hold, and a frame naming more fails its record
    // as one past `TEXTURE_CAPACITY` always did.
    let capacity = TEXTURE_CAPACITY.min(crate::descriptor_budget::array_budget(vk, &info, (2, 1)));
    if let Some(array) = info
        .set_layouts
        .get_mut(2)
        .and_then(|set| set.bindings.get_mut(&1))
    {
        array.descriptor_count = capacity;
    }
    let layout = PipelineLayout::new(
        Arc::clone(vk),
        info.into_pipeline_layout_create_info(Arc::clone(vk))
            .map_err(RenderError::vulkan("derive the bindless pipeline layout"))?,
    )
    .map_err(RenderError::vulkan("create the bindless pipeline layout"))?;
    Ok(MeshProgram {
        vertex,
        fragment,
        layout,
    })
}

impl MeshPass {
    /// How many textures the bindless array holds on this device, the white
    /// texel included: [`TEXTURE_CAPACITY`], or what the device's descriptor
    /// limits leave (`bindless_program` clamps it; `SwiftShader` and small
    /// GPUs hold ~200). `0` without the program.
    pub(crate) fn bindless_capacity(&self) -> u32 {
        self.device
            .mesh_pipelines()
            .program(Program::Bindless)
            .ok()
            .and_then(|program| {
                program
                    .layout
                    .set_layouts()
                    .get(2)
                    .and_then(|set| set.bindings().get(&1))
                    .map(|array| array.descriptor_count)
            })
            .unwrap_or(0)
    }

    /// For tests: hold at most `capacity` textures,
    /// the white texel included, per texture array (never more than
    /// [`MeshPass::bindless_capacity`]), so a small scene splits over several
    /// arrays as an over-capacity one does on a small device. `None`: the
    /// device's.
    #[doc(hidden)]
    pub const fn set_texture_capacity(&mut self, capacity: Option<u32>) {
        self.texture_cap = capacity;
    }

    fn bindless_state(&mut self) -> Result<&mut Bindless, RenderError> {
        if self.bindless.is_none() {
            let built = self.build_bindless()?;
            self.bindless = Some(Box::new(built));
        }
        self.bindless.as_deref_mut().ok_or(RenderError::Vulkan {
            context: "the bindless state",
            source: "built above".into(),
        })
    }

    fn build_bindless(&self) -> Result<Bindless, RenderError> {
        let layout = Arc::clone(
            &self
                .device
                .mesh_pipelines()
                .program(Program::Bindless)?
                .layout,
        );

        let draws = crate::host_buffer::written_defaults(
            self.device.memory_allocator(),
            BufferUsage::STORAGE_BUFFER,
            1,
            "allocate the draw buffer",
        )?;
        let commands = crate::host_buffer::written_defaults(
            self.device.memory_allocator(),
            BufferUsage::INDIRECT_BUFFER,
            1,
            "allocate the indirect buffer",
        )?;
        let set0 = self.bindless_set0(&layout, &draws)?;
        let textures = self.bindless_textures(&layout, &TextureArray::default())?;
        Ok(Bindless {
            layout,
            set0,
            draws,
            commands,
            textures: vec![textures],
            registry: TextureRegistry::default(),
            slot_of: vec![vec![0]],
            draw_array: Vec::new(),
        })
    }

    fn bindless_set0(
        &self,
        layout: &Arc<PipelineLayout>,
        draws: &Subbuffer<[DrawData]>,
    ) -> Result<Arc<DescriptorSet>, RenderError> {
        let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
            context: "take the bindless set 0 layout",
            source: "no set 0".into(),
        })?;
        DescriptorSet::new(
            self.device.descriptor_set_allocator(),
            Arc::clone(set_layout),
            [
                WriteDescriptorSet::buffer(0, self.rig_buffer.clone()),
                WriteDescriptorSet::buffer(2, self.camera_buffer.clone()),
                WriteDescriptorSet::buffer(3, draws.clone()),
            ],
            [],
        )
        .map_err(RenderError::vulkan("create the bindless set 0"))
    }

    /// Set 2 over the white texel and `array`. Every
    /// settled element (`MeshPass::atlas_settled`; the white texel is) is
    /// invalidated in vulkano's tracking after the write: the GPU still reads
    /// it, but no draw names it as a used resource. vulkano gathered every
    /// array element per tracked draw and again in `build()`: ~0.33 us each,
    /// 261 elements x 15 runs at Gadd's.
    /// `crate::untracked` I1-I4 hold for a settled element: the pass keeps its
    /// view (I1), it is never written again (I2, I4), and its own waited
    /// submission left it in the layout the descriptor names (I3).
    fn bindless_textures(
        &self,
        layout: &Arc<PipelineLayout>,
        array: &TextureArray,
    ) -> Result<Arc<DescriptorSet>, RenderError> {
        let set_layout = layout.set_layouts().get(2).ok_or(RenderError::Vulkan {
            context: "take the bindless texture set layout",
            source: "no set 2".into(),
        })?;
        let views: Vec<_> = std::iter::once(&self.white_view)
            .chain(array.views())
            .cloned()
            .collect();
        let settled: Vec<bool> = std::iter::once(true)
            .chain(array.settled().iter().copied())
            .collect();
        let count = u32::try_from(views.len()).unwrap_or(u32::MAX);
        let capacity = set_layout
            .bindings()
            .get(&TEXTURE_ARRAY_BINDING)
            .map_or(0, |array| array.descriptor_count);
        if count > capacity {
            return Err(RenderError::Vulkan {
                context: "fill the bindless texture array",
                source: format!("{count} textures exceed the array's {capacity}").into(),
            });
        }
        let set = DescriptorSet::new_variable(
            self.device.descriptor_set_allocator(),
            Arc::clone(set_layout),
            count,
            [
                WriteDescriptorSet::sampler_array(0, 0, self.addressed.iter().cloned()),
                WriteDescriptorSet::image_view_array(TEXTURE_ARRAY_BINDING, 0, views),
            ],
            [],
        )
        .map_err(RenderError::vulkan("create the bindless texture set"))?;
        let invalidates: Vec<_> = texture_registry::true_ranges(&settled)
            .into_iter()
            .map(|(first, count)| {
                InvalidateDescriptorSet::invalidate_array(TEXTURE_ARRAY_BINDING, first, count)
            })
            .collect();
        set.invalidate(&invalidates)
            .map_err(RenderError::vulkan("untrack the settled bindless textures"))?;
        Ok(set)
    }

    /// [`MeshPass::record`], through the bindless path: the same draws, the
    /// same picture up to the ordering the module docs state, recorded as one
    /// `draw_indexed_indirect` per (pipeline, page) run.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::record`].
    pub fn record_bindless(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        camera: &Camera,
        draws: &[MeshDraw<'_>],
    ) -> Result<(), RenderError> {
        self.record_bindless_spliced(
            builder,
            (extent, camera),
            (draws, &[]),
            std::iter::empty(),
            (&mut [], None),
        )
    }

    /// The direct-record reference, for tests: while on, the bindless path records the draws
    /// in the caller's order (no packing sort, no untracked groups), one
    /// `draw_indexed` per draw from the same commands, pipelines, sets and
    /// pages. A picture drawn both ways proves the packing and the indirect
    /// calls; drawn in reverse, the depth buffer.
    #[doc(hidden)]
    pub const fn set_direct_record(&mut self, on: bool) {
        self.direct = on;
    }

    /// [`MeshPass::record_bindless`] with other passes recorded between bands
    /// (`world_order`), each run cut where a splice falls inside it. `live` is
    /// every atlas the caller's parts name, culled or not, so the texture
    /// array changes when the scene does rather than when the camera turns.
    #[allow(
        clippy::too_many_lines,
        clippy::similar_names,
        reason = "the run loop and its SAFETY argument read as one; the OIT phases took it past 100"
    )]
    pub(crate) fn record_bindless_spliced(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        (extent, camera): ([u32; 2], &Camera),
        (draws, instances): (&[MeshDraw<'_>], &[Option<&[super::DrawInstance]>]),
        live: impl IntoIterator<Item = AtlasId>,
        (splices, mut oit): (
            &mut [crate::world_order::Splice<'_>],
            Option<&mut (dyn crate::oit::OitPhase + '_)>,
        ),
    ) -> Result<(), RenderError> {
        let started = std::time::Instant::now();
        // Last frame's untracked runs, out of `self` while
        // the runs below read it; put back after the frame.
        let mut reuse = std::mem::take(&mut self.reuse);
        reuse.begin_frame();
        let pal = self.prepare_frame(camera, draws)?;
        let records = self.upload_stage_table(draws)?;
        self.upload_light_words(draws)?;
        self.refresh_bindless_textures(live, &records)?;
        let pair = oit
            .as_deref()
            .filter(|o| o.has_pair())
            .map(|o| o.subpass().clone());
        let (pipelines, pages, page_arrays, mut inputs) =
            self.resolve_bindless_draws(draws, pair.as_ref())?;
        // An instanced draw: one command, one record per instance.
        for (input, list) in inputs.iter_mut().zip(instances) {
            if let Some(list) = list {
                input.instances = u32::try_from(list.len()).unwrap_or(u32::MAX);
            }
        }
        if pair.is_some() {
            let arrays = &self.bindless_state()?.draw_array;
            let owner = |i| record_owner((draws, instances), (&pal, &records, arrays), i);
            for (i, input) in inputs.iter_mut().enumerate() {
                input.records_of = owner(i);
            }
        }
        // A late draw needs the late pass too: the late splices keep their band
        // order among such draws.
        let any_after_scene = draws
            .iter()
            .any(|draw| draw.alpha.phase != super::DrawPhase::Scene);
        // No such draw: a refraction splice still takes the late order and the
        // copy, without an empty pair pass (`PhaseTrack::finish`), unless a
        // splice reads the scene depth copy the pair pass writes (soft weather).
        let mut phases = crate::oit::PhaseTrack::new(
            pair.is_some()
                && (any_after_scene || splices.iter().any(crate::world_order::Splice::needs_copy)),
            !any_after_scene && !splices.iter().any(crate::world_order::Splice::reads_depth),
        );
        let direct = self.direct;
        let (order, commands, runs) = if direct {
            pack_in(&inputs, false)
        } else {
            pack(&inputs)
        };
        let (bands, keys, cut, runs) = queue_runs(runs, &order, &inputs, splices);
        // The draws that write records, in the order `pack` counted them.
        let writes: Vec<usize> = order
            .into_iter()
            .filter(|&i| inputs.get(i).is_none_or(|input| input.records_of.is_none()))
            .collect();
        let instance_records =
            self.upload_bindless_frame((draws, instances), (&writes, &pal, &records), &commands)?;

        let mut stats = RecordStats {
            draws: draws.len(),
            recorded: draws.len(),
            instances: instance_records,
            textures: self
                .bindless_state()?
                .registry
                .arrays()
                .iter()
                .map(|array| array.views().len().saturating_add(1))
                .sum(),
            ..RecordStats::default()
        };
        let frame_viewport = self.viewport_at(extent)?;
        builder
            .set_viewport(0, [frame_viewport.clone()].into_iter().collect())
            .map_err(RenderError::vulkan("set the mesh viewport"))?;
        let palette_set = Arc::clone(&self.palette_set);
        // Held apart from `self`.
        let bindless = {
            let state = self.bindless_state()?;
            BindlessFrame {
                layout: Arc::clone(&state.layout),
                set0: Arc::clone(&state.set0),
                textures: page_arrays
                    .iter()
                    .filter_map(|&array| state.textures.get(array).cloned())
                    .collect(),
                commands: state.commands.clone(),
            }
        };
        let mut bound_pipeline = None;
        let mut bound_arena = None;
        // Every host write of the frame is done: the groups are
        // planned as owned segments and recorded here, before the run loop,
        // which only executes them (I4's tracked heads stay in the loop).
        let waited = self.device.frame_gate().waited()?;
        // No tracked head when the world pass's terrain head
        // already read the receiver (set 1's only GPU-written images) and
        // every texture array is settled (no element this frame may have
        // copied into): the groups' sets then name nothing else a barrier
        // must cover (`crate::untracked` I4).
        let headless = self.device.receiver_read() && self.bindless_state()?.registry.all_settled();
        let plan = plan_segments(
            (&runs, &bands, &cut),
            (&pipelines, &pages),
            (&bindless, &palette_set),
            (oit.as_deref().filter(|_| !direct), headless),
        )?;
        let secondaries = record_segments(
            &plan.segments,
            waited,
            &self.device,
            &frame_viewport,
            &mut reuse,
        )?;
        // The runs an untracked group below already recorded.
        let mut recorded_to = 0_usize;
        for (r, run) in runs.iter().enumerate() {
            if r < recorded_to {
                continue;
            }
            let moved = phases.advance(run.phase, oit.as_deref_mut(), splices, builder)?;
            let due = keys.get(run.start).copied();
            // Also right after a move: the first draw of the late pass has
            // splices due before it like any other.
            let ran = phases.run_due(splices, due, (builder, oit.as_deref_mut()))?;
            if moved || ran {
                // Another pass bound its own pipeline, sets, buffers and
                // viewport: clear both trackers so this run rebinds them.
                builder
                    .set_viewport(0, [frame_viewport.clone()].into_iter().collect())
                    .map_err(RenderError::vulkan("set the mesh viewport"))?;
                bound_pipeline = None;
                bound_arena = None;
            }
            // A headless group runs whole in its secondary.
            if headless
                && let Some(group) = planned_at(&plan.groups, r)
                && let Some(phase) = oit.as_deref_mut()
            {
                execute_group(
                    builder,
                    group,
                    (&plan, &secondaries),
                    phase,
                    &frame_viewport,
                    &mut stats,
                )?;
                bound_pipeline = None;
                bound_arena = None;
                recorded_to = group.end;
                continue;
            }
            if run.pipeline == NOT_READY {
                continue;
            }
            bind_run(
                builder,
                run,
                (&pipelines, &pages),
                (&bindless, &palette_set),
                (&mut bound_pipeline, &mut bound_arena),
                &mut stats,
            )?;
            // SAFETY: `draw_indexed_indirect` requires every command to address
            // indices inside the bound index buffer and vertices inside the
            // bound vertex buffer, and `firstInstance` to address the per-draw
            // buffer. Each command was packed from the draw's OWN `GpuMesh`:
            // `upload_mesh` wrote exactly that mesh's indices at
            // `first_index..first_index + index_count` of its page's index
            // buffer and its vertices from `base_vertex * stride` of the page's
            // vertex buffer (`place` puts the start on a stride multiple, so
            // `base_vertex` is exact), and `validate_mesh` bounded every index
            // against the mesh's `vertex_count` -- so index + base_vertex never
            // leaves the mesh's own slice. The mesh holds an `Arc` of its page,
            // so the page outlives the draw. The run's page is the one bound,
            // because runs split on page change and the page ordinal maps to
            // the draw's own `Arc<Page>` (`resolve_bindless_draws`).
            // `firstInstance` is the command's position in `data`, which was
            // uploaded whole into `draws` (grown to fit) before recording. The
            // pipeline's descriptors -- set 0 (rig, camera, draws), set 1
            // (palette) and set 2 (sampler + `1 + atlas_count` textures, the
            // shader indexing only `0..=atlas_count`) -- are bound with the
            // pipeline. Palette reads are bounded as in `MeshPass::record`.
            // The direct reference records the same commands one by one.
            let (range, host) = (run.start..run.end, direct.then_some(commands.as_slice()));
            // SAFETY: as above.
            let recorded = unsafe { draw_run(builder, &bindless.commands, range, host) }?;
            stats.commands = stats.commands.saturating_add(recorded);
            // The rest of this band's indirect runs in its phase go into one
            // untracked secondary (an outpost crowd's parts split
            // into ~40 runs by material, each tracked command ~45 us of
            // `build()`). This tracked run is the group's head, so vulkano
            // barriers what the frame wrote before the rest read it
            // (`crate::untracked` I4); it ends at a splice inside the band.
            if let Some(group) = planned_at(&plan.groups, r)
                && let Some(phase) = oit.as_deref_mut()
            {
                execute_group(
                    builder,
                    group,
                    (&plan, &secondaries),
                    phase,
                    &frame_viewport,
                    &mut stats,
                )?;
                bound_pipeline = None;
                bound_arena = None;
                recorded_to = group.end;
            }
        }
        phases.finish(oit, splices, builder)?;
        stats.cpu = started.elapsed();
        stats.runs_kept = reuse.hits;
        stats.runs_recorded = reuse.misses;
        self.stats = stats;
        self.reuse = reuse;
        Ok(())
    }

    /// Rebuilds set 2 when the atlases `live` and this frame's `records` name
    /// differ from what it holds. Every atlas not released stays uploaded,
    /// but only the named ones go in the array: vulkano tracks every element on
    /// every indirect draw and at `build`, which took map 34270
    /// to 242 ms of record for 242 draws once map switches had piled up
    /// atlases. Atlases are only renumbered, so every draw
    /// samples the same view as before.
    fn refresh_bindless_textures(
        &mut self,
        live: impl IntoIterator<Item = AtlasId>,
        records: &[([u32; super::MAX_TSS_STAGES], u32)],
    ) -> Result<(), RenderError> {
        let limit = self.atlas_views.len();
        let atlas = |word: &u32| {
            usize::try_from(word.checked_sub(1)?)
                .ok()
                .filter(|&i| i < limit)
        };
        let mut named = vec![false; limit];
        let lives = live.into_iter().filter_map(|id| self.atlas_index(id));
        for index in records
            .iter()
            .flat_map(|(slots, _)| slots.iter().filter_map(atlas))
            .chain(lives)
        {
            if let Some(flag) = named.get_mut(index) {
                *flag = true;
            }
        }
        // More than one array holds (the white texel
        // takes a place in each) splits this frame's draws' atlases by the
        // registry's first fit; one array keeps the ascending atlas order.
        let capacity = self.bindless_capacity();
        let capacity = self.texture_cap.map_or(capacity, |cap| cap.min(capacity));
        let room = capacity.saturating_sub(1);
        let mut registry = TextureRegistry::default();
        let mut slot_of: Vec<Vec<u32>> = Vec::new();
        let mut place = |registry: &mut TextureRegistry, named: &[usize]| -> Option<usize> {
            let views: Vec<_> = named
                .iter()
                .filter_map(|&i| self.atlas_views.get(i))
                .collect();
            let keys: Vec<_> = views
                .iter()
                .map(|view| texture_registry::key(view, None))
                .collect();
            let (array, _) = registry.array_for(&keys, room);
            slot_of.resize_with(registry.arrays().len(), || vec![0; limit.saturating_add(1)]);
            for (&index, view) in named.iter().zip(views) {
                let settled = self.atlas_settled.get(index).copied().unwrap_or(false);
                let (at, _) = registry.texture(array, (view, None), None, settled)?;
                if let Some(slot) = slot_of
                    .get_mut(array)
                    .and_then(|s| s.get_mut(index.saturating_add(1)))
                {
                    *slot = at.saturating_add(1);
                }
            }
            Some(array)
        };
        let members: Vec<usize> = (0..limit)
            .filter(|&i| named.get(i) == Some(&true))
            .collect();
        let mut draw_array = Vec::new();
        if members.len() <= usize::try_from(room).unwrap_or(usize::MAX) {
            place(&mut registry, &members);
        } else {
            for (slots, _) in records {
                let mut named: Vec<usize> = slots.iter().filter_map(atlas).collect();
                named.sort_unstable();
                named.dedup();
                if named.len() > usize::try_from(room).unwrap_or(usize::MAX) {
                    return Err(RenderError::Vulkan {
                        context: "split the bindless texture arrays",
                        source: format!("a draw names more textures than an array's {room}").into(),
                    });
                }
                draw_array.push(place(&mut registry, &named).unwrap_or(0));
            }
        }
        let state = self.bindless_state()?;
        state.draw_array = draw_array;
        // Unchanged arrays (views and settled flags): the sets stand.
        if state.registry.same_elements(&registry) {
            return Ok(());
        }
        let layout = Arc::clone(&state.layout);
        let textures = registry
            .arrays()
            .iter()
            .map(|array| self.bindless_textures(&layout, array))
            .collect::<Result<Vec<_>, _>>()?;
        let state = self.bindless_state()?;
        state.textures = textures;
        state.registry = registry;
        state.slot_of = slot_of;
        Ok(())
    }

    /// Each draw's pipeline ordinal, band, pass and page slot, in caller
    /// order, with the pipelines and pages those ordinals name.
    #[allow(
        clippy::type_complexity,
        reason = "a private triple of the vectors `pack` and the loop consume"
    )]
    fn resolve_bindless_draws(
        &mut self,
        draws: &[MeshDraw<'_>],
        oit: Option<&vulkano::render_pass::Subpass>,
    ) -> Result<ResolvedDraws, RenderError> {
        // Hashed per draw: the fast hasher.
        let mut ordinals: crate::fast_hash::FastMap<(bool, PipelineKey), usize> =
            crate::fast_hash::FastMap::default();
        let mut pipelines: Vec<Arc<GraphicsPipeline>> = Vec::new();
        // A page ordinal is a (page, texture array) pair, so runs split where
        // either changes (a split frame); one array: one ordinal a page.
        let draw_array = self.bindless_state()?.draw_array.clone();
        let mut page_ordinals: crate::fast_hash::FastMap<(*const Page, usize), usize> =
            crate::fast_hash::FastMap::default();
        let mut pages: Vec<Arc<Page>> = Vec::new();
        let mut page_arrays: Vec<usize> = Vec::new();
        let mut inputs = Vec::with_capacity(draws.len());
        for (i, draw) in draws.iter().enumerate() {
            let key = draw.mesh.key.for_draw(draw);
            // An OIT-phase draw takes the pair pass's pipeline (`crate::oit`).
            let pair = oit.filter(|_| draw.alpha.phase == DrawPhase::Oit);
            let ordinal = if let Some(&ordinal) = ordinals.get(&(pair.is_some(), key)) {
                ordinal
            } else {
                let pipeline = match pair {
                    Some(subpass) => self.oit_pipeline_for(Program::Bindless, key, subpass)?,
                    None => match self.glow.clone() {
                        Some(subpass) => self.glow_pipeline_for(key, &subpass)?,
                        None => self.pipeline_for(Program::Bindless, key)?,
                    },
                };
                // Still building on a worker: its draws wait in a skipped run.
                let ordinal = pipeline.map_or(NOT_READY, |pipeline| {
                    pipelines.push(pipeline);
                    pipelines.len().saturating_sub(1)
                });
                ordinals.insert((pair.is_some(), key), ordinal);
                ordinal
            };
            let array = draw_array.get(i).copied().unwrap_or(0);
            let page = *page_ordinals
                .entry((Arc::as_ptr(&draw.mesh.page), array))
                .or_insert_with(|| {
                    pages.push(Arc::clone(&draw.mesh.page));
                    page_arrays.push(array);
                    pages.len().saturating_sub(1)
                });
            let slot = Slot {
                arena: page,
                first_index: draw.mesh.first_index,
                base_vertex: draw.mesh.base_vertex,
            };
            inputs.push(Packable {
                pipeline: ordinal,
                band: draw.band,
                pass: draw.pass,
                slot,
                index_count: draw.mesh.index_count,
                phase: if oit.is_some() {
                    draw.alpha.phase
                } else {
                    DrawPhase::Scene
                },
                instances: 1,
                records_of: None,
            });
        }
        Ok((pipelines, pages, page_arrays, inputs))
    }

    /// The per-draw records of `positions` (a stretch of the packed order), in
    /// that order, into `out`, exactly [`draw_record_count`]'s total long, with
    /// the texture's array index (`slot_of` of `1 + atlas`, `0` = the white
    /// texel) in `pal[2]`. An instanced draw's records are one per instance,
    /// consecutive (`pack`'s `firstInstance`).
    fn fill_draw_data(
        &DrawInputs {
            draws,
            instances,
            pals,
            records,
            slot_of,
            draw_array,
        }: &DrawInputs<'_, '_>,
        positions: &[usize],
        out: &mut [DrawData],
    ) {
        let datum = |draw: &MeshDraw<'_>,
                     i: usize,
                     mut pal: super::palette::Pal,
                     slots: [u32; super::MAX_TSS_STAGES],
                     record: u32| {
            // Draw `i`'s texture array (a split frame's).
            let table = slot_of
                .get(draw_array.get(i).copied().unwrap_or(0))
                .map_or(&[][..], Vec::as_slice);
            let slot = |word: u32| {
                usize::try_from(word)
                    .ok()
                    .and_then(|word| table.get(word))
                    .copied()
                    .unwrap_or(0)
            };
            let [s0, s1, s2, s3, s4, s5, s6] = slots.map(slot);
            pal[1] |= super::air_draw_bit(draw.band);
            pal[2] = s0;
            pal[3] = record;
            DrawData {
                model: draw.transform.to_col_major_array(),
                base_and_flag: [
                    draw.base_colour[0],
                    draw.base_colour[1],
                    draw.base_colour[2],
                    draw.mesh.flag_word(),
                ],
                texture_flag: [
                    if s0 != 0 { 1.0 } else { 0.0 },
                    match draw.alpha_test {
                        None => 0.0,
                        Some(test) if test.greater_equal => 1.0,
                        Some(_) => -1.0,
                    },
                    draw.alpha_test.map_or(0.0, |test| test.reference),
                    super::FogTarget::draw_word(draw.blend, draw.mesh.unhazed()),
                ],
                pal,
                textures: [s0, s1, s2, s3, s4, s5, s6, 0],
                extra: super::extra_of(draw, i),
            }
        };
        let mut slots_out = out.iter_mut();
        for &i in positions {
            let (Some(draw), Some(&(slots, record))) = (draws.get(i), records.get(i)) else {
                continue;
            };
            let pal = pals.get(i).copied().unwrap_or([0; 4]);
            match instances.get(i).copied().flatten() {
                Some(list) => {
                    for (instance, target) in list.iter().zip(slots_out.by_ref()) {
                        *target = datum(
                            &super::record::placed_one(draw, instance),
                            i,
                            pal,
                            slots,
                            record,
                        );
                    }
                }
                None => {
                    if let Some(target) = slots_out.next() {
                        *target = datum(draw, i, pal, slots, record);
                    }
                }
            }
        }
    }

    /// Writes the frame's per-draw records straight into the mapped draw buffer
    /// and the indirect commands; grows either buffer first. Returns the
    /// record count. `crate::untracked` I2: this runs inside the render, after
    /// its gate wait (`WindowUi::render`'s `wait_in_flight`; the offscreen
    /// target waits every frame).
    fn upload_bindless_frame(
        &mut self,
        (draws, instances): (&[MeshDraw<'_>], &[Option<&[super::DrawInstance]>]),
        (order, pals, records): UploadTables<'_>,
        commands: &[DrawIndexedIndirectCommand],
    ) -> Result<usize, RenderError> {
        let total: usize = order
            .iter()
            .map(|&i| draw_record_count(draws, instances, records, i))
            .sum();
        let need_draws = u64::try_from(total).unwrap_or(u64::MAX);
        if need_draws > self.bindless_state()?.draws.len() {
            let draws = crate::host_buffer::written_defaults(
                self.device.memory_allocator(),
                BufferUsage::STORAGE_BUFFER,
                total,
                "grow the draw buffer",
            )?;
            let layout = Arc::clone(&self.bindless_state()?.layout);
            let set0 = self.bindless_set0(&layout, &draws)?;
            let state = self.bindless_state()?;
            state.draws = draws;
            state.set0 = set0;
        }
        let need_commands = u64::try_from(commands.len()).unwrap_or(u64::MAX);
        if need_commands > self.bindless_state()?.commands.len() {
            let grown = crate::host_buffer::written_defaults(
                self.device.memory_allocator(),
                BufferUsage::INDIRECT_BUFFER,
                commands.len(),
                "grow the indirect buffer",
            )?;
            self.bindless_state()?.commands = grown;
        }
        let gate = Arc::clone(self.device.frame_gate());
        let state: &Bindless = self.bindless_state()?;
        let inputs = DrawInputs {
            draws,
            instances,
            pals,
            records,
            slot_of: &state.slot_of,
            draw_array: &state.draw_array,
        };
        if total > usize::try_from(state.draws.len()).unwrap_or(usize::MAX) {
            return Err(RenderError::Vulkan {
                context: "write the draw buffer",
                source: "the buffer is shorter than the frame's records".into(),
            });
        }
        if gate.deferred() {
            // Filled now, copied behind the frame gate.
            let mut rows = vec![DrawData::default(); total];
            Self::fill_draw_data(&inputs, order, &mut rows);
            gate.write_prefix(&state.draws, rows, "write the draw buffer")?;
        } else {
            gate.wait()?;
            let mut held = state
                .draws
                .write()
                .map_err(RenderError::vulkan("write the draw buffer"))?;
            let all = held.get_mut(..total).ok_or(RenderError::Vulkan {
                context: "write the draw buffer",
                source: "the buffer is shorter than the frame's records".into(),
            })?;
            Self::fill_draw_data(&inputs, order, all);
        }
        gate.write_prefix(
            &state.commands,
            commands.to_vec(),
            "write the indirect buffer",
        )?;
        Ok(total)
    }
}

/// [`MeshPass::record_bindless_spliced`]'s queue: each packed position's
/// band and queue place, where a splice falls inside a band, and the runs
/// cut there.
fn queue_runs(
    runs: Vec<Run>,
    order: &[usize],
    inputs: &[Packable],
    splices: &[crate::world_order::Splice<'_>],
) -> (
    Vec<DrawBand>,
    Vec<crate::world_order::QueueAt>,
    Vec<bool>,
    Vec<Run>,
) {
    let bands: Vec<DrawBand> = order
        .iter()
        .map(|&i| inputs.get(i).map_or(DrawBand::OPAQUE, |input| input.band))
        .collect();
    // Each packed position's place in the queue (a
    // painter-sorted band keeps the caller's order, so its ranks are the
    // caller's), and where a splice falls inside a band.
    let ranks = crate::world_order::queue_ranks(
        order
            .iter()
            .map(|&i| inputs.get(i).map(|input| (input.phase, input.band))),
    );
    let keys: Vec<crate::world_order::QueueAt> = bands
        .iter()
        .zip(&ranks)
        .map(|(&band, &rank)| crate::world_order::QueueAt { band, rank })
        .collect();
    let cuts: Vec<crate::world_order::QueueAt> =
        splices.iter().map(crate::world_order::Splice::at).collect();
    let cut = crate::world_order::cut_points(splices, keys.iter().copied());
    let runs = cut_runs(runs, &keys, &cuts);
    (bands, keys, cut, runs)
}

/// The run `range` of `commands` as one indirect call,
/// or, given their host copy (`host`: the test-only direct-record reference,
/// [`MeshPass::set_direct_record`], `shadow::indirect`'s), one `draw_indexed`
/// per command, in order. Returns the commands recorded.
///
/// # Safety
///
/// As `draw_indexed_indirect` over `range`: each command addresses indices,
/// vertices and draw records inside the page, sets and pipeline the caller
/// bound for the run.
pub(crate) unsafe fn draw_run<L>(
    builder: &mut AutoCommandBufferBuilder<L>,
    commands: &Subbuffer<[DrawIndexedIndirectCommand]>,
    range: std::ops::Range<usize>,
    host: Option<&[DrawIndexedIndirectCommand]>,
) -> Result<usize, RenderError> {
    let Some(host) = host else {
        let slice = commands.clone().slice(range.start as u64..range.end as u64);
        // SAFETY: the caller's contract.
        unsafe { builder.draw_indexed_indirect(slice) }
            .map_err(RenderError::vulkan("record an indirect draw"))?;
        return Ok(1);
    };
    let commands = host.get(range).unwrap_or(&[]);
    for command in commands {
        let vertex_offset =
            i32::try_from(command.vertex_offset).map_err(|_| RenderError::Vulkan {
                context: "record a direct draw",
                source: "a base vertex past i32::MAX".into(),
            })?;
        // SAFETY: the caller's contract; the same five words the indirect
        // command carries.
        unsafe {
            builder.draw_indexed(
                command.index_count,
                command.instance_count,
                command.first_index,
                vertex_offset,
                command.first_instance,
            )
        }
        .map_err(RenderError::vulkan("record a direct draw"))?;
    }
    Ok(commands.len())
}

/// Binds `run`'s pipeline and sets, and its page, where they are not the
/// ones bound (`bound_pipeline`, `bound_arena`), counting the binds.
fn bind_run(
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    run: &Run,
    (pipelines, pages): (&[Arc<GraphicsPipeline>], &[Arc<Page>]),
    (bindless, palette_set): (&BindlessFrame, &Arc<DescriptorSet>),
    (bound_pipeline, bound_arena): (&mut Option<usize>, &mut Option<usize>),
    stats: &mut RecordStats,
) -> Result<(), RenderError> {
    let textures = bindless
        .textures
        .get(run.arena)
        .ok_or(RenderError::Vulkan {
            context: "record a bindless run",
            source: "a run names a page ordinal without a texture array".into(),
        })?;
    // The bound page's texture array, when it is not
    // this run's (only a split frame has two).
    let other_textures = bound_arena.is_none_or(|bound| {
        bindless
            .textures
            .get(bound)
            .is_none_or(|held| !Arc::ptr_eq(held, textures))
    });
    if *bound_pipeline != Some(run.pipeline) {
        let pipeline = pipelines.get(run.pipeline).ok_or(RenderError::Vulkan {
            context: "record a bindless run",
            source: "a run names a pipeline ordinal that was never resolved".into(),
        })?;
        builder
            .bind_pipeline_graphics(Arc::clone(pipeline))
            .map_err(RenderError::vulkan("bind the bindless pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(&bindless.layout),
                0,
                (
                    Arc::clone(&bindless.set0),
                    Arc::clone(palette_set),
                    Arc::clone(textures),
                ),
            )
            .map_err(RenderError::vulkan("bind the bindless descriptor sets"))?;
        *bound_pipeline = Some(run.pipeline);
        stats.pipeline_binds = stats.pipeline_binds.saturating_add(1);
        stats.set_binds = stats.set_binds.saturating_add(1);
    } else if other_textures {
        builder
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(&bindless.layout),
                2,
                Arc::clone(textures),
            )
            .map_err(RenderError::vulkan("bind a bindless texture array"))?;
        stats.set_binds = stats.set_binds.saturating_add(1);
    }
    if *bound_arena != Some(run.arena) {
        let page = pages.get(run.arena).ok_or(RenderError::Vulkan {
            context: "record a bindless run",
            source: "a run names a page ordinal that was never resolved".into(),
        })?;
        builder
            .bind_vertex_buffers(0, page.vertices.clone())
            .map_err(RenderError::vulkan("bind a vertex page"))?
            .bind_index_buffer(page.indices.clone())
            .map_err(RenderError::vulkan("bind an index page"))?;
        *bound_arena = Some(run.arena);
        stats.buffer_binds = stats.buffer_binds.saturating_add(1);
    }
    Ok(())
}

/// Executes a planned untracked group's secondary after its tracked head,
/// in the pair pass or the scene / late pass, and restores the viewport.
fn execute_group(
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    group: PlannedGroup,
    (plan, secondaries): (&FramePlan, &[Arc<crate::untracked::UntrackedSecondary>]),
    phase: &mut (dyn crate::oit::OitPhase + '_),
    frame_viewport: &vulkano::pipeline::graphics::viewport::Viewport,
    stats: &mut RecordStats,
) -> Result<(), RenderError> {
    if let Some((segment, secondary)) = group
        .segment
        .and_then(|s| plan.segments.get(s).zip(secondaries.get(s)))
    {
        if segment.in_pair {
            phase.execute_untracked_pair(builder, Arc::clone(secondary))?;
        } else {
            phase.execute_untracked(builder, Arc::clone(secondary))?;
        }
        stats.commands = stats.commands.saturating_add(1);
        builder
            .set_viewport(0, [frame_viewport.clone()].into_iter().collect())
            .map_err(RenderError::vulkan("set the mesh viewport"))?;
    }
    Ok(())
}

/// What every per-draw record is computed from.
#[derive(Clone, Copy)]
struct DrawInputs<'d, 'm> {
    draws: &'d [MeshDraw<'m>],
    instances: &'d [Option<&'d [super::DrawInstance]>],
    pals: &'d [super::palette::Pal],
    records: &'d [([u32; super::MAX_TSS_STAGES], u32)],
    slot_of: &'d [Vec<u32>],
    draw_array: &'d [usize],
}

/// A draw's slot textures and its record in the stage table.
type StageRecords = ([u32; super::MAX_TSS_STAGES], u32);

/// The pair draw whose records instanced draw `i` reads instead of writing its
/// own: the rim it is the depth of (`scene::record::order_around_wholes`). A
/// field of grass is thousands of records. The two differ in their blend, and
/// what the blend sets in a record only colours: it moves no vertex and
/// discards no fragment.
fn record_owner(
    (draws, instances): (&[MeshDraw<'_>], &[Option<&[super::DrawInstance]>]),
    (pals, records, arrays): (&[super::palette::Pal], &[StageRecords], &[usize]),
    i: usize,
) -> Option<usize> {
    let depth = draws
        .get(i)
        .filter(|draw| draw.blend == Some(super::Blend::DEPTH_ONLY))?;
    let list = instances.get(i).copied().flatten()?;
    let in_pair = super::DrawAlpha {
        phase: DrawPhase::Oit,
        ..depth.alpha
    };
    draws
        .iter()
        .zip(instances)
        .enumerate()
        .position(|(j, (rim, places))| {
            rim.alpha == in_pair
                && places.is_some_and(|places| std::ptr::eq(places, list))
                && std::ptr::eq(rim.mesh, depth.mesh)
                && rim.alpha_test == depth.alpha_test
                && rim.band == depth.band
                && pals.get(j) == pals.get(i)
                && records.get(j) == records.get(i)
                && arrays.get(j) == arrays.get(i)
        })
}

/// The records draw `i` writes: one per instance, one without a list, none
/// when it has no draw or stage record.
fn draw_record_count(
    draws: &[MeshDraw<'_>],
    instances: &[Option<&[super::DrawInstance]>],
    records: &[([u32; super::MAX_TSS_STAGES], u32)],
    i: usize,
) -> usize {
    if draws.get(i).is_none() || records.get(i).is_none() {
        return 0;
    }
    instances.get(i).copied().flatten().map_or(1, <[_]>::len)
}

#[cfg(test)]
mod tests {
    use super::{DrawBand, Packable, Slot, pack};

    const fn slot(arena: usize, first_index: u32, base_vertex: u32) -> Slot {
        Slot {
            arena,
            first_index,
            base_vertex,
        }
    }

    fn band(n: u8) -> DrawBand {
        DrawBand::new(n).expect("a stored band")
    }

    /// A pass-0 draw: `(pipeline, band, slot, index_count)`.
    const fn input(pipeline: usize, band: DrawBand, slot: Slot, index_count: u32) -> Packable {
        Packable {
            pipeline,
            band,
            pass: 0,
            slot,
            index_count,
            phase: super::super::DrawPhase::Scene,
            instances: 1,
            records_of: None,
        }
    }

    /// `draw` as pass `pass` of its material.
    const fn pass(pass: u8, draw: Packable) -> Packable {
        Packable { pass, ..draw }
    }

    /// Fails on: a command whose `firstInstance` is not its position (the
    /// shader would read another draw's data); buckets out of band order (band
    /// 1 after 2, 4 after 11); an opaque bucket not grouped by (pipeline,
    /// page); a painter-sorted bucket reordered (its caller order is back to
    /// front); a run spanning two pages or two pipelines; a lost draw.
    #[test]
    fn packing_orders_by_band_groups_opaque_and_keeps_painter_order() {
        // (pipeline, band, slot, index_count), caller order.
        let draws = [
            input(1, band(2), slot(0, 0, 0), 6),    // 0
            input(0, band(11), slot(1, 12, 40), 3), // 1 painter
            input(0, band(2), slot(1, 6, 4), 9),    // 2
            input(1, band(2), slot(0, 30, 16), 6),  // 3 same run as 0
            input(0, band(11), slot(0, 3, 8), 3),   // 4 painter, after 1
            input(0, band(2), slot(0, 42, 20), 12), // 5 pipeline 0, page 0
            input(1, band(1), slot(0, 60, 30), 3),  // 6 band 1: first of all
            input(0, band(4), slot(0, 70, 31), 3),  // 7 band 4: before band 11
        ];
        let (order, commands, runs) = pack(&draws);
        // Band 1 {6}; band 2 by (pipeline, page): p0a0 {5}, p0a1 {2},
        // p1a0 {0, 3}; band 4 {7}; band 11 in caller order {1, 4}.
        assert_eq!(order, vec![6, 5, 2, 0, 3, 7, 1, 4]);
        for (position, command) in commands.iter().enumerate() {
            assert_eq!(command.first_instance as usize, position, "firstInstance");
            assert_eq!(command.instance_count, 1);
            let Packable {
                slot: s,
                index_count: count,
                ..
            } = draws[order[position]];
            assert_eq!(
                (
                    command.first_index,
                    command.vertex_offset,
                    command.index_count
                ),
                (s.first_index, s.base_vertex, count)
            );
        }
        let spans: Vec<(usize, usize, usize, usize)> = runs
            .iter()
            .map(|r| (r.pipeline, r.arena, r.start, r.end))
            .collect();
        assert_eq!(
            spans,
            vec![
                (1, 0, 0, 1),
                (0, 0, 1, 2),
                (0, 1, 2, 3),
                (1, 0, 3, 5),
                (0, 0, 5, 6),
                (0, 1, 6, 7),
                (0, 0, 7, 8),
            ]
        );
        assert_eq!(pack(&[]).0, []);
    }

    /// **A draw that reads another's records takes its `firstInstance`, and the
    /// draws after it count on without it.** Fails on: the shared records
    /// counted twice, so every later draw reads another draw's.
    #[test]
    fn a_draw_on_anothers_records_takes_none_of_its_own() {
        use super::super::DrawPhase::{Late, Oit};
        let many = |phase, instances, records_of| Packable {
            phase,
            instances,
            records_of,
            ..input(0, band(10), slot(0, 0, 0), 6)
        };
        let draws = [
            many(Late, 5, Some(2)),
            many(Oit, 3, None),
            many(Oit, 5, None),
            many(Late, 2, None),
        ];
        let (order, commands, _) = pack(&draws);
        assert_eq!(order, [1, 2, 0, 3]);
        let spans: Vec<_> = commands
            .iter()
            .map(|c| (c.first_instance, c.instance_count))
            .collect();
        assert_eq!(spans, [(0, 3), (3, 5), (3, 5), (8, 2)]);
    }

    /// **A later pass never runs before its own pass 0**: caller order A0 (P1),
    /// A1 (Q), B0 (P2), B1 (Q) once packed as A0, A1, B1, B0, so B's `EQUAL`
    /// pass found no depth. Inside an
    /// opaque bucket every pass 0 now comes first. A painter-sorted bucket
    /// keeps the caller's order (a later pass follows its pass 0 there).
    /// Fails when the pass is dropped from the opaque key.
    #[test]
    fn a_later_pass_packs_after_every_pass_zero_of_its_bucket() {
        let draws = [
            input(0, band(2), slot(0, 0, 0), 6),            // A0, P1
            pass(1, input(1, band(2), slot(0, 0, 0), 6)),   // A1, Q
            input(2, band(2), slot(0, 6, 4), 6),            // B0, P2
            pass(1, input(1, band(2), slot(0, 6, 4), 6)),   // B1, Q
            input(0, band(11), slot(0, 12, 8), 6),          // C0 painter
            pass(1, input(1, band(11), slot(0, 12, 8), 6)), // C1 painter
        ];
        let (order, _, _) = pack(&draws);
        assert_eq!(order, vec![0, 2, 1, 3, 4, 5]);
    }

    /// **The untracked array elements are exactly the flagged ones**, as
    /// contiguous ranges: an unsettled element (the scene copy, an upload
    /// still in the caller's builder) inside an invalidated range would be
    /// read without vulkano's barrier. Fails on: a range spanning an unflagged
    /// element; a lost or extra element; an empty range.
    #[test]
    fn untracked_ranges_cover_exactly_the_flagged_elements() {
        use crate::texture_registry::true_ranges;
        let flags = [true, true, false, true, false, false, true, true, true];
        assert_eq!(true_ranges(&flags), vec![(0, 2), (3, 1), (6, 3)]);
        assert_eq!(true_ranges(&[false, false]), vec![]);
        assert_eq!(true_ranges(&[]), vec![]);
        assert_eq!(true_ranges(&[true]), vec![(0, 1)]);
    }

    /// Fails on: a run crossing a splice band left whole (the sky lands after
    /// band-11 draws); a cut where no cut band starts; a lost draw.
    #[test]
    fn a_run_is_cut_where_a_splice_band_starts_inside_it() {
        // One pipeline, one page, bands 2 2 3 11 11 15: pack makes one run.
        let draws: Vec<_> = [2, 2, 3, 11, 11, 15]
            .into_iter()
            .map(|b| input(0, band(b), slot(0, 0, 0), 3))
            .collect();
        let (order, _, runs) = pack(&draws);
        assert_eq!(runs.len(), 1);
        let bands: Vec<DrawBand> = order.iter().map(|&i| draws[i].band).collect();
        let spans = |runs: Vec<super::Run>| -> Vec<(usize, usize)> {
            runs.iter().map(|r| (r.start, r.end)).collect()
        };
        // Sky before 4 and water before 5: both fall between 3 and 11.
        let cut = super::cut_runs(runs.clone(), &bands, &[band(4), band(5)]);
        assert_eq!(spans(cut), vec![(0, 3), (3, 6)]);
        // A cut at 11 starts ON position 3; one at 16 is past the end.
        let cut = super::cut_runs(runs.clone(), &bands, &[band(11), band(16)]);
        assert_eq!(spans(cut), vec![(0, 3), (3, 6)]);
        let cut = super::cut_runs(runs.clone(), &bands, &[band(3), band(15)]);
        assert_eq!(spans(cut), vec![(0, 2), (2, 5), (5, 6)]);
        assert_eq!(spans(super::cut_runs(runs, &bands, &[])), vec![(0, 6)]);
    }

    /// Fails on: an untracked group running past its band (a splice could fall due inside it), into
    /// another phase, or opened in the OIT pair pass (kept tracked); a still-building run dropping
    /// out of it.
    #[test]
    fn an_untracked_group_keeps_to_its_band_and_phase() {
        use super::{DrawPhase, NOT_READY, Run, untracked_group_end};
        let run = |pipeline: usize, phase: DrawPhase, start: usize| Run {
            pipeline,
            arena: 0,
            phase,
            start,
            end: start.saturating_add(1),
        };
        // One draw per run; the bands by draw position.
        let bands = [2, 2, 2, 2, 2, 2, 11, 11, 11, 11, 11].map(band);
        let runs = [
            run(0, DrawPhase::Scene, 0),
            run(1, DrawPhase::Scene, 1),
            run(NOT_READY, DrawPhase::Scene, 2),
            run(2, DrawPhase::Scene, 3),
            run(9, DrawPhase::Scene, 4),
            run(3, DrawPhase::Scene, 5),
            run(4, DrawPhase::Scene, 6),
            run(5, DrawPhase::Scene, 7),
            run(6, DrawPhase::Late, 8),
            run(7, DrawPhase::Oit, 9),
            run(8, DrawPhase::Oit, 10),
        ];
        assert_eq!(
            untracked_group_end(&runs, &bands, 0, false),
            6,
            "a building run stays in; stops at band 11"
        );
        assert_eq!(
            untracked_group_end(&runs, &bands, 5, false),
            6,
            "stops at band 11"
        );
        assert_eq!(
            untracked_group_end(&runs, &bands, 6, false),
            8,
            "stops at the late phase"
        );
        assert_eq!(
            untracked_group_end(&runs, &bands, 9, false),
            10,
            "a phase that cannot resume the pair pass: alone"
        );
        assert_eq!(
            untracked_group_end(&runs, &bands, 9, true),
            11,
            "a phase that can: the pair pass's runs group"
        );
        assert_eq!(
            untracked_group_end(&runs, &bands, 11, false),
            11,
            "past the end"
        );
    }

    /// The plan meets the groups the run loop's walk met: a run
    /// still building opens none, a short group stays tracked, and
    /// a group's members are not visited again as heads. **Fails if** a span
    /// differs from what the loop's own conditions gave.
    #[test]
    fn the_plan_groups_what_the_run_loop_grouped() {
        use super::{DrawPhase, NOT_READY, Run, UNTRACKED_MIN_RUNS, group_spans};
        let min = UNTRACKED_MIN_RUNS;
        let run = |pipeline: usize, phase: DrawPhase, start: usize| Run {
            pipeline,
            arena: 0,
            phase,
            start,
            end: start.saturating_add(1),
        };
        // Two building, then a head with six followers, then a short group
        // in the next band.
        let mut runs = vec![
            run(NOT_READY, DrawPhase::Scene, 0),
            run(NOT_READY, DrawPhase::Scene, 1),
        ];
        runs.extend((2..9).map(|s| run(s, DrawPhase::Scene, s)));
        runs.extend((9..12).map(|s| run(s, DrawPhase::Scene, s)));
        let mut labels = vec![2; 9];
        labels.extend([11, 11, 11]);
        let bands = labels.into_iter().map(band).collect::<Vec<_>>();
        let cut = vec![false; 12];
        assert_eq!(group_spans(&runs, &bands, &cut, (false, min)), vec![(2, 9)]);
        // A splice inside the band ends the group where it falls: too short.
        let mut split = cut.clone();
        split[5] = true;
        assert_eq!(group_spans(&runs, &bands, &split, (false, min)), Vec::new());
        // Where breaks are cheap (a one-sample twin) every stretch groups,
        // a lone head too.
        assert_eq!(
            group_spans(&runs, &bands, &split, (false, 0)),
            vec![(2, 5), (5, 9), (9, 12)]
        );
        // The pair pass's runs group only when the phase can resume it.
        let oit: Vec<Run> = (0..7).map(|s| run(s, DrawPhase::Oit, s)).collect();
        let oit_bands = vec![band(11); 7];
        let no_cut = vec![false; 7];
        assert_eq!(
            group_spans(&oit, &oit_bands, &no_cut, (false, min)),
            Vec::new()
        );
        assert_eq!(
            group_spans(&oit, &oit_bands, &no_cut, (true, min)),
            vec![(0, 7)]
        );
    }

    /// A released slot reused by a new texture rebuilds the texture set (a new
    /// set object), so a kept draw list keyed on the old set's handle
    /// (`untracked::Key`) is not reused with the old texture; an unchanged live
    /// set keeps its set. **Fails if** the rebuild is keyed on slot indices
    /// alone (the reused index would keep the released texture's set).
    #[test]
    fn a_reused_atlas_slot_rebuilds_the_texture_set() {
        const TEXEL: [u8; 4] = [255, 255, 255, 255];
        let Some(device) = crate::gpu_tests::device_or_skip("a reused slot's texture set") else {
            return;
        };
        let target = crate::OffscreenTarget::with_depth(&device, [8, 8]).expect("a target");
        let mut pass = crate::MeshPass::new(&device, target.subpass()).expect("a mesh pass");
        let set = |pass: &mut crate::MeshPass| {
            let state = pass.bindless_state().expect("bindless state");
            std::sync::Arc::clone(state.textures.first().expect("set 2"))
        };
        let old = pass.upload_atlas_now(1, 1, &TEXEL).expect("old");
        pass.refresh_bindless_textures([old], &[]).expect("refresh");
        let first = set(&mut pass);
        pass.refresh_bindless_textures([old], &[]).expect("refresh");
        assert!(
            std::sync::Arc::ptr_eq(&first, &set(&mut pass)),
            "unchanged: kept"
        );
        pass.release_atlases([old]);
        let new = pass.upload_atlas_now(1, 1, &TEXEL).expect("new");
        assert_eq!(
            pass.atlas_index(new),
            Some(0),
            "the released slot is reused"
        );
        pass.refresh_bindless_textures([new], &[]).expect("refresh");
        assert!(
            !std::sync::Arc::ptr_eq(&first, &set(&mut pass)),
            "the reused slot's new texture is a new set"
        );
    }
}
