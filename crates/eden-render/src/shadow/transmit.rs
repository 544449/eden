//! OURS: TRANSLUCENT casters write a transmittance map (default ON,
//! cascades only). Per cascade tile an RGBA8 transmittance
//! (cleared white, `dst *= mix(1, tint, alpha)` by ZERO / `SRC_COLOR`) and an
//! R32F nearest translucent light depth (cleared 1, MIN). No depth test or
//! write: the product and the MIN are order-free, and a receiver behind an
//! opaque caster is already in its shadow. Receivers (`shadow_sample.glsl`
//! `game_csm_tint`): sun *= (behind the nearest translucent depth ?
//! transmittance : 1).
//!
//! It is its own render pass after the depth pass, recorded only on a frame
//! with a translucent caster in some box. There is no path term. A part's
//! kept placements are ONE instanced draw per cascade (one culled instance
//! list per model per cascade). The rigid parts' runs and their uploaded
//! matrices are kept while the cascade boxes, the eye and
//! `Scene::placement_serial` are unchanged (`PlanKey`). A posed part's
//! placements draw through the depth casters' indirect records and palette
//! (`super::indirect`'s translucent runs, `shadow_indirect_trans.frag`), after
//! the cascade's rigid runs.

use std::{collections::HashMap, sync::Arc};

use vulkano::{
    buffer::{BufferUsage, Subbuffer},
    command_buffer::{
        AutoCommandBufferBuilder, PrimaryAutoCommandBuffer, RenderPassBeginInfo, SubpassBeginInfo,
        SubpassContents, SubpassEndInfo,
    },
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::{ClearValue, Format, FormatFeatures},
    image::{
        Image, ImageCreateFlags, ImageCreateInfo, ImageType, ImageUsage, sampler::Sampler,
        view::ImageView,
    },
    memory::allocator::AllocationCreateInfo,
    pipeline::{
        DynamicState, GraphicsPipeline, Pipeline, PipelineLayout, PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{
                AttachmentBlend, BlendFactor, BlendOp, ColorBlendAttachmentState, ColorBlendState,
                ColorComponents,
            },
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
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
    shader::ShaderStage,
};

use super::{
    CutoutEntry, caster::CasterKey, caster::CasterPush, caster::MapKind, caster::ShadowCaster,
    caster::TranslucentGroup, caster::caster_key, cull::AgentCut, cull::FrameTest, cull::WideBox,
    fit::WideLight, frame::CascadePass, indirect, pipelines::caster_stages,
};
use crate::{device::RenderDevice, error::RenderError};

/// The transmittance target's format.
const TRANSMIT_FORMAT: Format = Format::R8G8B8A8_UNORM;
/// The nearest-translucent-depth target's format (MIN-blended).
const DEPTH_FORMAT: Format = Format::R32_SFLOAT;
/// Cleared white: no caster, all light through.
const CLEAR_TRANSMIT: [f32; 4] = [1.0; 4];
/// Cleared far: no translucent caster in front of anything.
const CLEAR_DEPTH: [f32; 4] = [1.0, 0.0, 0.0, 0.0];
/// By default the layer's own colour tints the light.
const COLOURED: f32 = 1.0;
/// The layer absorbs (`mix(1, 0, a)`), a character's part.
const ABSORBS: f32 = 0.0;
/// A layer's fade: the parts carry none.
const FADE: f32 = 1.0;
/// `shadow_trans.frag` for the indirect posed casters.
const TRANS_FRAG: &[u8] = include_bytes!("../../shaders/shadow_indirect_trans.frag.spv");

/// Whether the device can MIN-blend the depth target.
fn supported(device: &RenderDevice) -> bool {
    let physical = device.device().physical_device();
    physical.format_properties(DEPTH_FORMAT).is_ok_and(|p| {
        p.optimal_tiling_features
            .contains(FormatFeatures::COLOR_ATTACHMENT_BLEND | FormatFeatures::SAMPLED_IMAGE)
    })
}

/// The two atlases, their pass and the translucent caster pipelines.
#[allow(
    clippy::type_complexity,
    reason = "each field's tuple is named in its doc"
)]
pub(super) struct Transmit {
    map: Arc<ImageView>,
    depth: Arc<ImageView>,
    framebuffer: Arc<Framebuffer>,
    subpass: Subpass,
    pipelines: crate::lazy_pipelines::LazyPipelines<CasterKey>,
    /// The rigid runs' texture sets by [`set_key`]: those of the plan drawn
    /// last ([`Transmit::keep_sets_of`]).
    sets: HashMap<(usize, usize), CutoutEntry>,
    /// The rigid casters' per-instance light clip matrices, grown to the
    /// largest frame, and the set naming them (built at first use).
    instances: Option<(Subbuffer<[[[f32; 4]; 4]]>, Option<Arc<DescriptorSet>>)>,
    /// The rigid groups' per-cascade runs, the light clip rect their
    /// placements cover, and the key they were built under; their matrices
    /// are still in `instances` while it is held.
    plan: Option<(PlanKey, RigidPlan)>,
    /// Per tile, the texels an earlier frame may have left off the clear
    /// values: all of each tile until the first frame clears it.
    dirty: [Option<TexelRect>; TILES],
    /// The casters' depth clamp (`Transmit::new`).
    pancake: bool,
}

/// [`rigid_plans`]' per-cascade runs and their placements' light clip rect
/// (`None`: no placement).
type RigidPlan = (Vec<Vec<Run>>, Vec<Option<[f64; 4]>>);

/// The atlas's tiles: 2x2, one per cascade.
const TILES: usize = 4;

/// Texels a tile's drawn rect reaches past its placements' boxes, for the
/// rasterizer's rounding.
const RECT_MARGIN: u32 = 2;

/// A texel rect of the atlas, `min` inclusive, `max` exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TexelRect {
    pub(super) min: [u32; 2],
    pub(super) max: [u32; 2],
}

impl TexelRect {
    /// The smallest rect holding both.
    #[must_use]
    pub(super) fn union(self, other: Self) -> Self {
        Self {
            min: [self.min[0].min(other.min[0]), self.min[1].min(other.min[1])],
            max: [self.max[0].max(other.max[0]), self.max[1].max(other.max[1])],
        }
    }

    /// Its width and height.
    #[must_use]
    pub(super) fn extent(self) -> [u32; 2] {
        [
            self.max[0].saturating_sub(self.min[0]),
            self.max[1].saturating_sub(self.min[1]),
        ]
    }

    /// The whole of `viewport`; `None` when it holds no texel.
    #[must_use]
    pub(super) fn of_viewport(viewport: &Viewport) -> Option<Self> {
        Self::of_clip([-1.0, -1.0, 1.0, 1.0], viewport, 0)
    }

    /// The texels the light clip rect `clip` (`[x0, y0, x1, y1]`) covers in
    /// `viewport`, `margin` texels wider each side for the rasterizer's
    /// rounding, clipped to the viewport; `None` when nothing is left.
    #[must_use]
    pub(super) fn of_clip(clip: [f64; 4], viewport: &Viewport, margin: u32) -> Option<Self> {
        let [ox, oy] = viewport.offset.map(f64::from);
        let [w, h] = viewport.extent.map(f64::from);
        let texel = |ndc: f64, origin: f64, size: f64| origin + f64::midpoint(ndc, 1.0) * size;
        let lo = |v: f64, origin: f64| (v.floor() - f64::from(margin)).max(origin);
        let hi = |v: f64, end: f64| (v.ceil() + f64::from(margin)).min(end);
        let x0 = lo(texel(clip[0], ox, w), ox);
        let y0 = lo(texel(clip[1], oy, h), oy);
        let x1 = hi(texel(clip[2], ox, w), ox + w);
        let y1 = hi(texel(clip[3], oy, h), oy + h);
        if !(x1 > x0 && y1 > y0) {
            return None;
        }
        // In range: clipped to a viewport inside the atlas.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to the viewport, inside the atlas"
        )]
        let to_u32 = |v: f64| v as u32;
        Some(Self {
            min: [to_u32(x0), to_u32(y0)],
            max: [to_u32(x1), to_u32(y1)],
        })
    }
}

/// Each tile's area this frame clears and draws: what it draws now
/// (`needed`) and what an earlier frame left in it (`dirty`). Only `needed`
/// can hold anything but the clear values afterwards, so it becomes `dirty`.
pub(super) fn tile_areas(
    needed: &[Option<TexelRect>; TILES],
    dirty: &mut [Option<TexelRect>; TILES],
) -> [Option<TexelRect>; TILES] {
    let mut areas = [None; TILES];
    for ((area, now), before) in areas.iter_mut().zip(needed).zip(dirty.iter_mut()) {
        *area = match (*now, *before) {
            (Some(a), Some(b)) => Some(a.union(b)),
            (a, b) => a.or(b),
        };
        *before = *now;
    }
    areas
}

/// Tile `c`'s whole rect in an atlas `side` texels square.
fn whole_tile(c: usize, side: u32) -> Option<TexelRect> {
    let half = extent_f32(side >> 1);
    let viewport = Viewport {
        offset: super::uniform::tile_offset(c, 0.5).map(|t| if t > 0.0 { half } else { 0.0 }),
        extent: [half, half],
        depth_range: 0.0..=1.0,
    };
    TexelRect::of_viewport(&viewport)
}

/// A texel count as a viewport coordinate (exact below 2^24).
#[allow(clippy::cast_precision_loss, reason = "atlas sides are far below 2^24")]
fn extent_f32(v: u32) -> f32 {
    v as f32
}

/// What a kept plan was built for: per cascade its box (view-proj, origin,
/// radius and depth, as bits), the eye, how far agents cast
/// ([`AgentCut::bits`]), and `Scene::placement_serial`.
pub(super) type PlanKey = (Vec<[u32; 22]>, [u32; 3], Option<[u32; 4]>, u64);

/// [`PlanKey`] for `frames` where every agent casts.
pub(super) fn plan_key(
    frames: &[super::uniform::ShadowFrame],
    eye: [f32; 3],
    serial: u64,
) -> PlanKey {
    cut_plan_key(frames, (eye, None), serial)
}

/// [`PlanKey`] for this frame's cascade `frames`, the agents cut by `agents`.
pub(super) fn cut_plan_key(
    frames: &[super::uniform::ShadowFrame],
    (eye, agents): ([f32; 3], Option<AgentCut>),
    serial: u64,
) -> PlanKey {
    let boxes = frames
        .iter()
        .map(|frame| {
            let mut bits = [0_u32; 22];
            let words = frame
                .view_proj
                .iter()
                .flatten()
                .chain(&frame.origin)
                .chain(std::iter::once(&frame.radius))
                .chain(&frame.depth);
            for (slot, word) in bits.iter_mut().zip(words) {
                *slot = word.to_bits();
            }
            bits
        })
        .collect();
    (
        boxes,
        eye.map(f32::to_bits),
        agents.map(|cut| cut.bits()),
        serial,
    )
}

/// What one draw of the pass binds, owned so a kept plan outlives the
/// frame's caster list.
#[derive(Clone)]
struct RunDraw {
    vertices: Subbuffer<[u8]>,
    indices: Subbuffer<[u16]>,
    index_count: u32,
    key: CasterKey,
    texture: Arc<ImageView>,
    sampler: Arc<Sampler>,
    /// `CasterPush::cutout`: mode, reference, fade, coloured.
    cut: [f32; 4],
}

impl RunDraw {
    /// `group`'s rigid draw; `None` without a texture.
    fn of(group: &TranslucentGroup<'_>) -> Option<Self> {
        let caster = &group.caster;
        let cutout = caster.cutout.as_ref()?;
        Some(Self {
            vertices: caster.vertices.clone(),
            indices: caster.indices.clone(),
            index_count: caster.index_count,
            key: caster_key(caster, false, MapKind::default()),
            texture: Arc::clone(cutout.texture),
            sampler: Arc::clone(cutout.sampler),
            // `shadow_trans.frag`'s `clamp(a) * z`, clamped: the pass's
            // `clamp(k * a)` for a translated part.
            cut: [
                cutout.mode,
                cutout.reference,
                FADE * cutout.alpha_scale,
                if group.coloured { COLOURED } else { ABSORBS },
            ],
        })
    }
}

/// A texture set's key: its view's and sampler's addresses (the entry holds
/// both, so neither is reused while it stands).
fn set_key(texture: &Arc<ImageView>, sampler: &Arc<Sampler>) -> (usize, usize) {
    (Arc::as_ptr(texture).addr(), Arc::as_ptr(sampler).addr())
}

/// One draw of the pass: `count` rigid placements of one group as instances
/// from `base`. `order` is the group's scene order, the draw order.
#[derive(Clone)]
struct Run {
    order: usize,
    /// Shared by every run of its group, so a run costs one
    /// count, not a copy of the draw's buffers and texture.
    draw: Arc<RunDraw>,
    count: u32,
    base: u32,
}

/// A run's pipeline, layout and texture set ([`Transmit::bound_for`]).
#[derive(Clone)]
struct Bound {
    pipeline: Arc<GraphicsPipeline>,
    layout: Arc<PipelineLayout>,
    texture: Arc<DescriptorSet>,
}

/// Whether `group` draws through its palette.
pub(super) const fn posed_group(group: &TranslucentGroup<'_>) -> bool {
    group.caster.posed.is_some()
}

/// Whether `pass` keeps a placement of `caster` with world box `bounds`.
pub(super) fn keeps(
    pass: &CascadePass,
    caster: &ShadowCaster<'_>,
    (min, max): ([f32; 3], [f32; 3]),
) -> bool {
    !caster.cullable || pass.test.keeps(&super::cull::WideBox::of(min, max))
}

/// The fewest rigid placements worth waking the render workers for
/// in [`rigid_plans`].
const WORKERS_MIN_PLACES: usize = 1024;

/// The most placements one job of [`rigid_plans`] tests, so a
/// grass map's one big group spreads over the workers.
const PLACES_PER_JOB: usize = 1024;

/// Each cascade's runs of the rigid `groups` (one per group per cascade:
/// a per-model instance list) and the light clip matrices they
/// draw, in run order.
///
/// The kept matrices are computed on `workers`; the runs and the
/// matrix list are then laid out here in cascade, then group order, so the
/// plan is the same on any number of threads. Turning at map 289960: 42,587
/// matrices a frame, 2.8 ms on one thread.
///
/// One job per slice of a group's placements (at most
/// [`PLACES_PER_JOB`]), so no single group holds the workers up; each
/// placement's box widened once for every cascade ([`WideBox`]), each
/// cascade's test and light matrix once a frame ([`FrameTest`],
/// [`WideLight`]).
///
/// The kept matrices stay in their jobs' lists ([`Built`]); the
/// upload writes them straight into the instance buffer in the plan's order
/// ([`Built::rows`]), not through one concatenated copy first.
fn rigid_plans(
    passes: &[CascadePass],
    groups: &[TranslucentGroup<'_>],
    workers: Option<&crate::render_workers::RenderWorkers>,
) -> (RigidPlan, Built) {
    let rigid: Vec<(&TranslucentGroup<'_>, Arc<RunDraw>)> = groups
        .iter()
        .filter(|group| !posed_group(group))
        .filter_map(|group| RunDraw::of(group).map(|draw| (group, Arc::new(draw))))
        .collect();
    let places: usize = rigid.iter().map(|(group, _)| group.places.len()).sum();
    let workers = workers.filter(|_| places >= WORKERS_MIN_PLACES);
    let frames: Vec<(FrameTest, WideLight)> = passes
        .iter()
        .map(|pass| (FrameTest::of(&pass.frame), WideLight::of(&pass.frame)))
        .collect();
    // (group, first placement), in group order.
    let jobs: Vec<(usize, usize)> = rigid
        .iter()
        .enumerate()
        .flat_map(|(g, (group, _))| {
            (0..group.places.len())
                .step_by(PLACES_PER_JOB)
                .map(move |first| (g, first))
        })
        .collect();
    // Each job's kept matrices per cascade, and the light clip rect they
    // cover (an uncullable part's box need not bound it: the whole tile).
    let built = crate::render_workers::map_on(workers, &jobs, |&(g, first)| {
        let mut kept: Vec<Vec<[[f32; 4]; 4]>> = frames.iter().map(|_| Vec::new()).collect();
        let mut clips: Vec<Option<[f64; 4]>> = vec![None; frames.len()];
        let Some((group, _)) = rigid.get(g) else {
            return (kept, clips);
        };
        let cullable = group.caster.cullable;
        for &(model, (min, max)) in group.places.iter().skip(first).take(PLACES_PER_JOB) {
            let boxed = WideBox::of(min, max);
            for (((test, light), list), clip) in
                frames.iter().zip(kept.iter_mut()).zip(clips.iter_mut())
            {
                if !cullable || test.keeps(&boxed) {
                    list.push(light.model_matrix(model));
                    let rect = if cullable {
                        light.clip_rect(min, max)
                    } else {
                        [-1.0, -1.0, 1.0, 1.0]
                    };
                    *clip = Some(clip.map_or(rect, |c| clip_union(c, rect)));
                }
            }
        }
        (kept, clips)
    });
    let mut clips: Vec<Option<[f64; 4]>> = vec![None; passes.len()];
    for (_, job) in &built {
        for (all, clip) in clips.iter_mut().zip(job) {
            if let Some(clip) = *clip {
                *all = Some(all.map_or(clip, |a| clip_union(a, clip)));
            }
        }
    }
    let built: Vec<Vec<Vec<[[f32; 4]; 4]>>> = built.into_iter().map(|(kept, _)| kept).collect();
    let mut written = 0_usize;
    let mut plans: Vec<Vec<Run>> = Vec::with_capacity(passes.len());
    for c in 0..passes.len() {
        let mut runs = Vec::new();
        let mut at = 0;
        while let Some(&(g, _)) = jobs.get(at) {
            // A group's slices are consecutive jobs.
            let start = written;
            while let Some((&(g2, _), kept)) = jobs.get(at).zip(built.get(at)) {
                if g2 != g {
                    break;
                }
                written = written.saturating_add(kept.get(c).map_or(0, Vec::len));
                at = at.saturating_add(1);
            }
            let count = written.saturating_sub(start);
            if let (Some((group, draw)), true) = (rigid.get(g), count > 0) {
                runs.push(Run {
                    order: group.order,
                    draw: Arc::clone(draw),
                    count: u32::try_from(count).unwrap_or(u32::MAX),
                    base: u32::try_from(start).unwrap_or(u32::MAX),
                });
            }
        }
        plans.push(runs);
    }
    (
        (plans, clips),
        Built {
            jobs: built,
            cascades: passes.len(),
            total: written,
        },
    )
}

/// The smallest light clip rect holding both.
fn clip_union(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// [`rigid_plans`]' kept matrices as its jobs built them: per
/// job, per cascade.
struct Built {
    jobs: Vec<Vec<Vec<[[f32; 4]; 4]>>>,
    cascades: usize,
    /// How many matrices in all.
    total: usize,
}

impl Built {
    /// The matrices in the plan's order: cascade, then job (group, then
    /// slice) order, the order the runs' `base`s count.
    fn rows(&self) -> impl Iterator<Item = &[[f32; 4]; 4]> + '_ {
        (0..self.cascades)
            .flat_map(move |c| self.jobs.iter().filter_map(move |job| job.get(c)).flatten())
    }
}

impl std::fmt::Debug for Transmit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transmit").finish_non_exhaustive()
    }
}

impl Transmit {
    /// The atlases at the depth atlas's `side`; `None` on a device that cannot
    /// MIN-blend R32F. `pancake`: the depth map's
    /// [`ShadowSettings::pancake`](super::settings::ShadowSettings::pancake), so a
    /// translucent caster past the near plane is clamped as an opaque one is.
    pub(super) fn new(
        device: &RenderDevice,
        side: u32,
        pancake: bool,
    ) -> Result<Option<Self>, RenderError> {
        if !supported(device) {
            return Ok(None);
        }
        let image = |format, what| -> Result<Arc<ImageView>, RenderError> {
            let image = Image::new(
                device.memory_allocator(),
                ImageCreateInfo {
                    image_type: ImageType::Dim2d,
                    format,
                    extent: [side, side, 1],
                    usage: ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED,
                    // Mutable with no view format list: RADV keeps the image
                    // out of colour compression (DCC), whose cost scales with
                    // the whole atlas, not with the rects a frame clears.
                    flags: ImageCreateFlags::MUTABLE_FORMAT,
                    ..Default::default()
                },
                AllocationCreateInfo::default(),
            )
            .map_err(RenderError::vulkan(what))?;
            ImageView::new_default(image).map_err(RenderError::vulkan(what))
        };
        let map = image(TRANSMIT_FORMAT, "allocate the transmittance map")?;
        let depth = image(DEPTH_FORMAT, "allocate the translucent depth map")?;
        let pass: Arc<RenderPass> = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                transmit: { format: TRANSMIT_FORMAT, samples: 1, load_op: Clear, store_op: Store },
                nearest: { format: DEPTH_FORMAT, samples: 1, load_op: Clear, store_op: Store },
            },
            pass: { color: [transmit, nearest], depth_stencil: {} },
        )
        .map_err(RenderError::vulkan("create the transmittance pass"))?;
        let framebuffer = Framebuffer::new(
            Arc::clone(&pass),
            FramebufferCreateInfo {
                attachments: vec![Arc::clone(&map), Arc::clone(&depth)],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the transmittance framebuffer"))?;
        let subpass = Subpass::from(pass, 0).ok_or(RenderError::Vulkan {
            context: "take the transmittance subpass",
            source: "the transmittance pass has no subpass 0".into(),
        })?;
        Ok(Some(Self {
            map,
            depth,
            framebuffer,
            subpass,
            // The device's cache under this depth clamp.
            pipelines: device.shadow_pipelines().transmit(pancake),
            sets: HashMap::new(),
            instances: None,
            plan: None,
            dirty: std::array::from_fn(|c| whole_tile(c, side)),
            pancake,
        }))
    }

    /// Whether the rigid plan kept under `key` is this frame's, so only the
    /// posed groups need handing over.
    pub(super) fn reuses(&self, key: &PlanKey) -> bool {
        self.plan.as_ref().is_some_and(|(held, _)| held == key)
    }

    /// The transmittance and depth atlases the receivers read.
    pub(super) fn views(&self) -> (Arc<ImageView>, Arc<ImageView>) {
        (Arc::clone(&self.map), Arc::clone(&self.depth))
    }

    /// Builds the pipelines on a worker (the caster waits) rather than in a
    /// record.
    pub(super) fn set_background(&mut self, on: bool) {
        self.pipelines.set_background(on);
    }

    /// Builds now every pipeline `groups` can ask for; a posed one with the
    /// indirect casters' `layout` (none: not drawn).
    pub(super) fn prepare(
        &self,
        device: &RenderDevice,
        groups: &[TranslucentGroup<'_>],
        layout: Option<&Arc<PipelineLayout>>,
    ) -> Result<usize, RenderError> {
        let mut keys: Vec<CasterKey> = Vec::new();
        for caster in groups.iter().map(|group| &group.caster) {
            keys.push(caster_key(caster, false, MapKind::default()));
            if caster.posed.is_some() && layout.is_some() {
                keys.push(caster_key(caster, true, MapKind::default()));
            }
        }
        keys.sort_unstable();
        keys.dedup();
        for &key in &keys {
            self.pipeline_at(device, key, crate::mesh::registry::BuildSite::Load, layout)?;
        }
        Ok(keys.len())
    }

    fn pipeline_at(
        &self,
        device: &RenderDevice,
        key: CasterKey,
        site: crate::mesh::registry::BuildSite,
        layout: Option<&Arc<PipelineLayout>>,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        let (device_c, subpass, pancake) = (device.clone(), self.subpass.clone(), self.pancake);
        let layout = layout.cloned();
        self.pipelines.get_or_build(
            key,
            (device.mesh_pipelines_shared(), site),
            Box::new(move || transmit_pipeline(&device_c, &subpass, key, (pancake, layout))),
        )
    }

    /// Records each cascade's translucent `groups` into its tile: a rigid
    /// group's kept placements as ONE instanced draw (the grass: thousands
    /// of placements, a few templates), then the cascade's posed translucent
    /// runs `posed` (the indirect casters', their palette `rows`). Under a
    /// `reuse` key equal to the kept plan's, the rigid runs and their
    /// uploaded matrices are last frame's and `groups` need hold only the
    /// posed ones. Returns the draws recorded; the pass is skipped (and
    /// nothing cleared) when no cascade has one.
    #[allow(
        clippy::type_complexity,
        reason = "the indirect casters' runs and rows, grouped as one argument"
    )]
    pub(super) fn record(
        &mut self,
        device: &RenderDevice,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        (passes, groups, reuse): (&[CascadePass], &[TranslucentGroup<'_>], Option<PlanKey>),
        posed: Option<(
            &mut indirect::Indirect,
            &indirect::PassRuns,
            Option<&Subbuffer<[[f32; 4]]>>,
        )>,
    ) -> Result<u32, RenderError> {
        let rigid = match (reuse, self.plan.take()) {
            (Some(key), Some((held, runs))) if held == key => (Some(key), runs),
            (key, _) => {
                let (runs, built) = rigid_plans(passes, groups, device.workers());
                self.upload_instances(device, &built)?;
                self.keep_sets_of(&runs.0);
                (key, runs)
            }
        };
        let plans: Vec<Vec<&Run>> = rigid
            .1
            .0
            .iter()
            .map(|rigid| {
                let mut runs: Vec<&Run> = rigid.iter().collect();
                // Scene order, as the caster list was walked.
                runs.sort_by_key(|run| run.order);
                runs
            })
            .collect();
        let mut posed_draws = Vec::with_capacity(passes.len());
        let mut layout = None;
        if let Some((indirect, runs, rows)) = posed {
            for c in 0..passes.len() {
                posed_draws.push(indirect.trans_draws(device, runs, c, rows)?);
            }
            layout = Some(Arc::clone(indirect.layout()));
        }
        let drawn = self.record_plans(
            device,
            builder,
            passes,
            (&plans, &rigid.1.1, &posed_draws, layout.as_ref()),
        );
        drop(plans);
        self.plan = rigid.0.map(|key| (key, rigid.1));
        drawn
    }

    /// [`Transmit::record`]'s render pass over each cascade's `plans`, then
    /// its `posed` runs (drawn with the indirect casters' `layout`).
    ///
    /// One pass instance per tile, its render area the tile's
    /// [`tile_areas`]: the clear (load op) touches only those texels, not
    /// the whole atlas (512 MiB at 4096). `clips` bounds the rigid
    /// placements; a cascade with posed runs takes its whole tile.
    #[allow(
        clippy::type_complexity,
        reason = "each cascade's rigid and posed runs, grouped as one argument"
    )]
    fn record_plans(
        &mut self,
        device: &RenderDevice,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        passes: &[CascadePass],
        (plans, clips, posed, layout): (
            &[Vec<&Run>],
            &[Option<[f64; 4]>],
            &[Vec<indirect::TransDraw>],
            Option<&Arc<PipelineLayout>>,
        ),
    ) -> Result<u32, RenderError> {
        if plans.iter().all(Vec::is_empty) && posed.iter().all(Vec::is_empty) {
            return Ok(0);
        }
        // A tile's side is the first (full-size)
        // cascade's; a half-size far cascade draws into its tile's corner.
        let side = passes
            .first()
            .map_or([0.0; 2], |first| first.viewport.extent);
        let tile = |c: usize, pass: &CascadePass| {
            // The cascade passes start at the origin of their own layer;
            // The atlases stay 2x2, so cascade c draws into its tile.
            let mut viewport = pass.viewport.clone();
            let [u, v] = super::uniform::tile_offset(c, 0.5);
            viewport.offset = [
                if u > 0.0 { side[0] } else { 0.0 },
                if v > 0.0 { side[1] } else { 0.0 },
            ];
            viewport
        };
        let mut needed = [None; TILES];
        for (c, (slot, pass)) in needed.iter_mut().zip(passes).enumerate() {
            let viewport = tile(c, pass);
            let rigid = clips
                .get(c)
                .copied()
                .flatten()
                .filter(|_| plans.get(c).is_some_and(|runs| !runs.is_empty()))
                .and_then(|clip| TexelRect::of_clip(clip, &viewport, RECT_MARGIN));
            let posed = posed
                .get(c)
                .filter(|runs| !runs.is_empty())
                .and_then(|_| TexelRect::of_viewport(&viewport));
            *slot = match (rigid, posed) {
                (Some(a), Some(b)) => Some(a.union(b)),
                (a, b) => a.or(b),
            };
        }
        let areas = tile_areas(&needed, &mut self.dirty);
        let mut drawn = 0_u32;
        let mut last = None;
        // Each draw's pipeline and texture set looked up once per
        // record, keyed by the shared draw.
        let mut bound: HashMap<usize, Option<Bound>> = HashMap::new();
        for (c, area) in areas.iter().enumerate() {
            let Some(area) = area else {
                continue;
            };
            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values: vec![
                            Some(ClearValue::Float(CLEAR_TRANSMIT)),
                            Some(ClearValue::Float(CLEAR_DEPTH)),
                        ],
                        render_area_offset: area.min,
                        render_area_extent: area.extent(),
                        ..RenderPassBeginInfo::framebuffer(Arc::clone(&self.framebuffer))
                    },
                    SubpassBeginInfo {
                        contents: SubpassContents::SecondaryCommandBuffers,
                        ..SubpassBeginInfo::default()
                    },
                )
                .map_err(RenderError::vulkan("begin the transmittance pass"))?;
            // A tile only cleared (an earlier frame's casters) draws nothing.
            if let (Some(pass), Some(runs)) = (passes.get(c), plans.get(c)) {
                let viewport = tile(c, pass);
                // The runs into one untracked secondary (`crate::untracked`).
                let mut rec =
                    crate::untracked::Recorder::new(device, &self.subpass, viewport.clone())?;
                last = Some(viewport);
                drawn = drawn.saturating_add(self.record_tile(
                    device,
                    &mut rec,
                    &mut bound,
                    (runs, posed.get(c).map_or(&[][..], Vec::as_slice), layout),
                )?);
                if rec.draws() > 0 {
                    builder
                        .execute_commands(rec.finish()?)
                        .map_err(RenderError::vulkan(
                            "execute the untracked transmittance runs",
                        ))?;
                }
            }
            builder
                .end_render_pass(SubpassEndInfo::default())
                .map_err(RenderError::vulkan("end the transmittance pass"))?;
        }
        // The primary keeps the last tile's viewport, as an inline record would
        // leave it (executing a secondary resets dynamic state; later passes
        // read it, as after the cascades' untracked secondaries).
        if let Some(viewport) = last {
            builder
                .set_viewport(0, [viewport].into_iter().collect())
                .map_err(RenderError::vulkan("restore a transmittance viewport"))?;
        }
        Ok(drawn)
    }

    /// One tile's rigid `runs`, then its `posed` runs (drawn with the
    /// indirect casters' `layout`), into `rec`; the placements drawn.
    #[allow(
        clippy::type_complexity,
        reason = "the tile's rigid and posed runs, grouped as one argument"
    )]
    fn record_tile(
        &mut self,
        device: &RenderDevice,
        rec: &mut crate::untracked::Recorder,
        bound: &mut HashMap<usize, Option<Bound>>,
        (runs, posed, layout): (
            &[&Run],
            &[indirect::TransDraw],
            Option<&Arc<PipelineLayout>>,
        ),
    ) -> Result<u32, RenderError> {
        let mut drawn = 0_u32;
        for run in runs {
            let key = Arc::as_ptr(&run.draw).addr();
            let held = if let Some(held) = bound.get(&key) {
                held.clone()
            } else {
                let held = self.bound_for(device, &run.draw)?;
                bound.insert(key, held.clone());
                held
            };
            let Some(held) = held else {
                continue;
            };
            self.record_run_untracked(device, rec, run, &held)?;
            drawn = drawn.saturating_add(run.count);
        }
        for (key, geo, sets, commands, count) in posed {
            let Some(pipeline) = self.pipeline_at(
                device,
                *key,
                crate::mesh::registry::BuildSite::Record,
                layout,
            )?
            else {
                continue;
            };
            let (vertices, indices) = geo.subbuffers();
            rec.draw_indirect(crate::untracked::IndirectDraw {
                pipeline: &pipeline,
                layout: pipeline.layout(),
                sets,
                vertices: &vertices,
                indices: &indices,
                commands: commands.clone(),
            })?;
            drawn = drawn.saturating_add(*count);
        }
        Ok(drawn)
    }

    /// One run into the untracked `rec`, in the bound tile:
    /// `run.count` rigid placements of one group as instances `run.base..`.
    fn record_run_untracked(
        &mut self,
        device: &RenderDevice,
        rec: &mut crate::untracked::Recorder,
        run: &Run,
        held: &Bound,
    ) -> Result<(), RenderError> {
        let draw = &run.draw;
        let Bound {
            pipeline,
            layout,
            texture,
        } = held;
        // The instance matrices carry the light clip; `mvp` is unread.
        let instances = self.instance_set(device, pipeline)?;
        let sets = [Arc::clone(texture), instances];
        rec.draw_sets_instanced(
            &crate::untracked::SetsDraw {
                pipeline,
                layout,
                sets: &sets,
                vertices: &draw.vertices,
                indices: &draw.indices,
                index_count: draw.index_count,
                push: &CasterPush {
                    mvp: [[0.0; 4]; 4],
                    offset: [0.0; 4],
                    cutout: draw.cut,
                },
            },
            (run.count, run.base),
        )
    }

    /// `draw`'s pipeline, its layout and its texture set; `None`
    /// while a worker builds the pipeline (the draw is skipped this frame).
    fn bound_for(
        &mut self,
        device: &RenderDevice,
        draw: &RunDraw,
    ) -> Result<Option<Bound>, RenderError> {
        let Some(pipeline) = self.pipeline_at(
            device,
            draw.key,
            crate::mesh::registry::BuildSite::Record,
            None,
        )?
        else {
            return Ok(None);
        };
        let texture = self.texture_set(device, &pipeline, (&draw.texture, &draw.sampler))?;
        let layout = Arc::clone(pipeline.layout());
        Ok(Some(Bound {
            pipeline,
            layout,
            texture,
        }))
    }

    /// Writes this frame's rigid instance matrices, growing the buffer (and
    /// dropping its set) when they do not fit.
    fn upload_instances(
        &mut self,
        device: &RenderDevice,
        built: &Built,
    ) -> Result<(), RenderError> {
        if built.total == 0 {
            return Ok(());
        }
        let needed = u64::try_from(built.total).unwrap_or(u64::MAX);
        if self
            .instances
            .as_ref()
            .is_none_or(|(buffer, _)| buffer.len() < needed)
        {
            // Half again as much room as needed (the count
            // creeps up while the camera turns; each new maximum
            // reallocated). The rows past the count are never drawn: a run
            // names its own.
            let room = built.total.saturating_add(built.total >> 1);
            let buffer = crate::host_buffer::written(
                device.memory_allocator(),
                BufferUsage::STORAGE_BUFFER,
                std::iter::repeat_n([[0.0; 4]; 4], room),
                "allocate the translucent instances",
            )?;
            self.instances = Some((buffer, None));
        }
        if let Some((buffer, _)) = self.instances.as_ref() {
            // Gathered now, copied behind the frame gate.
            let rows: Vec<[[f32; 4]; 4]> = built.rows().copied().collect();
            device
                .frame_gate()
                .write_prefix(buffer, rows, "write the translucent instances")?;
        }
        Ok(())
    }

    /// Set 1 naming the instance matrices, built against `pipeline`'s layout
    /// once per buffer (every rigid transmittance pipeline declares the same
    /// set 1: one vertex-stage storage buffer).
    fn instance_set(
        &mut self,
        device: &RenderDevice,
        pipeline: &Arc<GraphicsPipeline>,
    ) -> Result<Arc<DescriptorSet>, RenderError> {
        let Some((buffer, set)) = self.instances.as_mut() else {
            return Err(RenderError::Vulkan {
                context: "bind the translucent instances",
                source: "a rigid run with no uploaded instances".into(),
            });
        };
        if let Some(set) = set.as_ref() {
            return Ok(Arc::clone(set));
        }
        let layout = pipeline
            .layout()
            .set_layouts()
            .get(1)
            .ok_or(RenderError::Vulkan {
                context: "find the translucent instances' set layout",
                source: "shadow_trans.vert declares no set 1".into(),
            })?;
        let built = DescriptorSet::new(
            device.descriptor_set_allocator(),
            Arc::clone(layout),
            [WriteDescriptorSet::buffer(0, buffer.clone())],
            [],
        )
        .map_err(RenderError::vulkan("create the translucent instance set"))?;
        *set = Some(Arc::clone(&built));
        Ok(built)
    }

    /// Drops the texture sets no run of a new plan draws: a set holds its
    /// texture, which would outlive its map. A frame in flight holds its own
    /// (`crate::untracked`).
    fn keep_sets_of(&mut self, runs: &[Vec<Run>]) {
        let drawn: std::collections::HashSet<(usize, usize)> = runs
            .iter()
            .flatten()
            .map(|run| set_key(&run.draw.texture, &run.draw.sampler))
            .collect();
        self.sets.retain(|key, _| drawn.contains(key));
    }

    /// The caster's texture set, cached per (view, sampler).
    fn texture_set(
        &mut self,
        device: &RenderDevice,
        pipeline: &Arc<GraphicsPipeline>,
        (texture, sampler): (&Arc<ImageView>, &Arc<Sampler>),
    ) -> Result<Arc<DescriptorSet>, RenderError> {
        let key = set_key(texture, sampler);
        if let Some((_, _, set)) = self.sets.get(&key) {
            return Ok(Arc::clone(set));
        }
        let layout = pipeline
            .layout()
            .set_layouts()
            .first()
            .ok_or(RenderError::Vulkan {
                context: "find the transmittance caster's set layout",
                source: "shadow_trans.frag declares no set 0".into(),
            })?;
        let set = DescriptorSet::new(
            device.descriptor_set_allocator(),
            Arc::clone(layout),
            [WriteDescriptorSet::image_view_sampler(
                0,
                Arc::clone(texture),
                Arc::clone(sampler),
            )],
            [],
        )
        .map_err(RenderError::vulkan("create a transmittance texture set"))?;
        self.sets.insert(
            key,
            (Arc::clone(texture), Arc::clone(sampler), Arc::clone(&set)),
        );
        Ok(set)
    }
}

/// `shadow_trans.frag` behind the caster's vertex stage for `key`: posed, the
/// indirect palette caster (`caster_stages`) with `shadow_indirect_trans.frag`
/// in the indirect casters' `layout`; rigid, the instanced
/// `shadow_trans.vert` with the position and the base UV.
#[allow(clippy::too_many_lines, reason = "one pipeline description, in order")]
fn transmit_pipeline(
    device: &RenderDevice,
    subpass: &Subpass,
    key: CasterKey,
    (pancake, indirect_layout): (bool, Option<Arc<PipelineLayout>>),
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let vk = device.device();
    let posed = key.3.is_some();
    let (mut stages, input) = match key {
        (_, _, _, Some(_), _, _) => caster_stages(vk, key, &indirect::SHADERS)?,
        (stride, position, uv, None, _, _) => (
            vec![PipelineShaderStageCreateInfo::new(crate::shaders::shader!(
                vk,
                "shadow_trans.vert"
            )?)],
            VertexInputState::new()
                .binding(
                    0,
                    VertexInputBindingDescription {
                        stride,
                        input_rate: VertexInputRate::Vertex,
                        ..Default::default()
                    },
                )
                .attribute(
                    0,
                    VertexInputAttributeDescription {
                        binding: 0,
                        format: Format::R32G32B32_SFLOAT,
                        offset: position,
                        ..Default::default()
                    },
                )
                .attribute(
                    1,
                    VertexInputAttributeDescription {
                        binding: 0,
                        format: Format::R32G32_SFLOAT,
                        offset: uv.unwrap_or(position),
                        ..Default::default()
                    },
                ),
        ),
    };
    stages.retain(|stage| {
        ShaderStage::from(stage.entry_point.info().execution_model) != ShaderStage::Fragment
    });
    stages.push(PipelineShaderStageCreateInfo::new(if posed {
        crate::shaders::entry_point(vk, "shadow_indirect_trans.frag", TRANS_FRAG)?
    } else {
        crate::shaders::shader!(vk, "shadow_trans.frag")?
    }));
    let layout = match indirect_layout.filter(|_| posed) {
        Some(layout) => layout,
        None if posed => {
            return Err(RenderError::Vulkan {
                context: "create a posed transmittance caster pipeline",
                source: "no indirect caster layout".into(),
            });
        }
        None => crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the transmittance caster layout",
                "create the transmittance caster layout",
            ],
        )?,
    };
    // RT0 ZERO / SRC_COLOR (alpha kept), RT1 MIN on red.
    let multiply = ColorBlendAttachmentState {
        blend: Some(AttachmentBlend {
            src_color_blend_factor: BlendFactor::Zero,
            dst_color_blend_factor: BlendFactor::SrcColor,
            color_blend_op: BlendOp::Add,
            src_alpha_blend_factor: BlendFactor::Zero,
            dst_alpha_blend_factor: BlendFactor::One,
            alpha_blend_op: BlendOp::Add,
        }),
        ..Default::default()
    };
    let nearest = ColorBlendAttachmentState {
        blend: Some(AttachmentBlend {
            src_color_blend_factor: BlendFactor::One,
            dst_color_blend_factor: BlendFactor::One,
            color_blend_op: BlendOp::Min,
            src_alpha_blend_factor: BlendFactor::One,
            dst_alpha_blend_factor: BlendFactor::One,
            alpha_blend_op: BlendOp::Min,
        }),
        color_write_mask: ColorComponents::R,
        ..Default::default()
    };
    GraphicsPipeline::new(
        Arc::clone(vk),
        crate::pipeline_cache::of(vk),
        GraphicsPipelineCreateInfo {
            stages: stages.into_iter().collect(),
            vertex_input_state: Some(input),
            input_assembly_state: Some(InputAssemblyState::default()),
            viewport_state: Some(ViewportState::default()),
            rasterization_state: Some(RasterizationState {
                depth_clamp_enable: pancake,
                cull_mode: CullMode::None,
                ..Default::default()
            }),
            multisample_state: Some(MultisampleState::default()),
            color_blend_state: Some(ColorBlendState {
                attachments: vec![multiply, nearest],
                ..Default::default()
            }),
            dynamic_state: [DynamicState::Viewport].into_iter().collect(),
            subpass: Some(subpass.clone().into()),
            ..GraphicsPipelineCreateInfo::layout(layout)
        },
    )
    .map_err(RenderError::vulkan(
        "create a transmittance caster pipeline",
    ))
}
