//! Eden's **weighted-blended OIT** (OURS, not the client's; default ON),
//! after `McGuire & Bavoil 2013`.
//!
//! A blended draw that writes depth is drawn in two halves:
//! alpha `>= 0.5` with the write in the scene pass, the rest into an RGBA16F
//! accumulation and an R16F revealage pair. The pair is composited
//! once right after the solid halves, and the other
//! translucents (additive and multiply rows, and over rows that write no
//! depth) draw after it in their order.
//!
//! Vulkan shape: the scene pass ends at the first OIT draw, the scene depth
//! is copied, and the pair pass (`pair_pass`: accum, revealage, the copy
//! loaded) takes the OIT draws, tested against the copy (the water surface
//! wrote its depth in the scene pass). A LOAD twin of the scene pass
//! (`late_pass`, render-pass compatible, so every pipeline built for the scene
//! pass draws in it) composites and takes the rest of the frame, the late
//! splices (translated translucents, particles) included ([`PhaseTrack`]).
//!
//! Under MSAA the pair still has one sample: its depth is the scene's
//! sample 0 (`depth_resolve`), and the composite writes every sample. What
//! blends has soft edges already, and every sample of a 16-bit float pair
//! costs a blend. The refraction copy is then the MSAA twin's
//! ([`crate::untracked::TwinPhase`]).

use std::sync::Arc;

use vulkano::{
    command_buffer::{
        AutoCommandBufferBuilder, BlitImageInfo, CopyImageInfo, PrimaryAutoCommandBuffer,
        RenderPassBeginInfo, SubpassBeginInfo, SubpassContents, SubpassEndInfo,
    },
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::{ClearValue, Format},
    image::{
        Image, ImageCreateInfo, ImageType, ImageUsage, SampleCount, sampler::Sampler,
        view::ImageView,
    },
    memory::allocator::AllocationCreateInfo,
    pipeline::{
        DynamicState, GraphicsPipeline, Pipeline, PipelineBindPoint, PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{
                AttachmentBlend, BlendFactor, BlendOp, ColorBlendAttachmentState, ColorBlendState,
                ColorComponents,
            },
            depth_stencil::DepthStencilState,
            input_assembly::InputAssemblyState,
            rasterization::RasterizationState,
            vertex_input::VertexInputState,
            viewport::{Viewport, ViewportState},
        },
    },
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
};

use crate::{device::RenderDevice, error::RenderError};

type Builder = AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>;

/// The accumulation target: premultiplied colour x weight, and alpha x weight.
const ACCUM_FORMAT: Format = Format::R16G16B16A16_SFLOAT;
/// The revealage target: the product of `1 - alpha`.
const REVEAL_FORMAT: Format = Format::R16_SFLOAT;
/// The accumulation's clear: nothing accumulated.
const ACCUM_CLEAR: [f32; 4] = [0.0; 4];
/// The revealage's clear: everything revealed.
const REVEAL_CLEAR: [f32; 4] = [1.0, 0.0, 0.0, 0.0];

const COMPOSITE_VERT: &[u8] = include_bytes!("../shaders/oit_composite.vert.spv");
const COMPOSITE_FRAG: &[u8] = include_bytes!("../shaders/oit_composite.frag.spv");

/// The pair pass's blend: accumulation `ONE/ONE`, revealage
/// colour `ZERO/INV_SRC_COLOR` (alpha `ZERO/INV_SRC_ALPHA`).
pub(crate) fn pair_blend_state() -> ColorBlendState {
    let add = |src, dst, src_a, dst_a| ColorBlendAttachmentState {
        blend: Some(AttachmentBlend {
            src_color_blend_factor: src,
            dst_color_blend_factor: dst,
            color_blend_op: BlendOp::Add,
            src_alpha_blend_factor: src_a,
            dst_alpha_blend_factor: dst_a,
            alpha_blend_op: BlendOp::Add,
        }),
        color_write_mask: ColorComponents::all(),
        color_write_enable: true,
    };
    ColorBlendState {
        attachments: vec![
            add(
                BlendFactor::One,
                BlendFactor::One,
                BlendFactor::One,
                BlendFactor::One,
            ),
            add(
                BlendFactor::Zero,
                BlendFactor::OneMinusSrcColor,
                BlendFactor::Zero,
                BlendFactor::OneMinusSrcAlpha,
            ),
        ],
        ..Default::default()
    }
}

/// The pair is ON by default; `EDEN_OIT=0` turns it off (read each frame,
/// `crate::switches`).
pub(crate) fn enabled() -> bool {
    crate::switches::on("EDEN_OIT")
}

/// Whether `device` can draw the pair over a scene of `samples`: its two
/// attachments blend differently (`independentBlend`, core-optional), and an
/// MSAA scene's depth resolves ([`crate::antialias::resolves_depth`]).
pub(crate) fn supported(device: &RenderDevice, samples: SampleCount) -> bool {
    device.device().enabled_features().independent_blend
        && (samples == SampleCount::Sample1 || crate::antialias::resolves_depth(device))
}

/// What the mesh record asks of the frame at its phase changes
/// ([`crate::DrawPhase`]).
pub(crate) trait OitPhase {
    /// Whether the frame has the OIT pair: `false` for a phase that only
    /// executes untracked secondaries ([`crate::untracked::TwinPhase`]), whose
    /// frame routes no draw to a pair.
    fn has_pair(&self) -> bool {
        true
    }
    /// Whether an untracked run's pass break is cheap beside the tracked
    /// draws it saves: with the pair, and on a one-sample twin, whose LOAD
    /// resume moves no samples. An MSAA twin's break and resume cost more
    /// GPU than a few dozen tracked draws cost `build()`.
    fn cheap_breaks(&self) -> bool {
        self.has_pair()
    }
    /// The pair pass's subpass, which the OIT pipelines are built against.
    fn subpass(&self) -> &Subpass;
    /// Ends the scene pass and begins the pair pass (cleared).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure.
    fn begin(&mut self, builder: &mut Builder) -> Result<(), RenderError>;
    /// Ends the pair pass, begins the late pass and composites the pair.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure.
    fn composite(&mut self, builder: &mut Builder) -> Result<(), RenderError>;
    /// In the late pass (or the scene pass of a frame that drew nothing into
    /// the pair): ends it, copies the scene colour into the scene copy (the
    /// frame as drawn so far), and resumes in the late pass, for the
    /// refraction splices ([`crate::world_order::Splice::post`]).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure.
    fn refresh_copy(&mut self, builder: &mut Builder) -> Result<(), RenderError>;
    /// Whether a frame with no pair still takes the refraction
    /// splices, over [`OitPhase::refresh_copy`] (a twin with a resolve
    /// target and the scene copy, [`crate::untracked::TwinPhase`]).
    fn copies(&self) -> bool {
        false
    }
    /// The subpass an untracked secondary executed by
    /// [`OitPhase::execute_untracked`] inherits: the late pass's, which is
    /// render-pass compatible with the scene pass.
    fn untracked_subpass(&self) -> &Subpass;
    /// In the scene or the late pass (never the pair pass): ends it, executes
    /// `secondary` in a LOAD twin begun for secondary contents, and resumes in
    /// the late pass (`crate::untracked`). The caller's bound state is stale
    /// afterwards.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure.
    fn execute_untracked(
        &mut self,
        builder: &mut Builder,
        secondary: Arc<crate::untracked::UntrackedSecondary>,
    ) -> Result<(), RenderError>;
    /// Whether this frame's scene depth copy was written (the pair
    /// pass began over it), so a pass recorded from now on may read it
    /// ([`Oit::depth_copy_at`]).
    fn scene_depth_copied(&self) -> bool {
        false
    }
    /// The subpass an untracked secondary executed in the pair
    /// pass inherits ([`OitPhase::execute_untracked_pair`]); `None` when this
    /// phase has no pair pass to resume.
    fn pair_untracked_subpass(&self) -> Option<&Subpass> {
        None
    }
    /// In the pair pass: ends it, executes `secondary` in a LOAD
    /// twin begun for secondary contents, and resumes inline in that twin.
    /// The caller's bound state is stale afterwards.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure, or on a phase with no
    /// pair pass.
    fn execute_untracked_pair(
        &mut self,
        _builder: &mut Builder,
        _secondary: Arc<crate::untracked::UntrackedSecondary>,
    ) -> Result<(), RenderError> {
        Err(RenderError::Vulkan {
            context: "execute untracked draws in the pair pass",
            source: "this phase has no pair pass".into(),
        })
    }
}

/// Where a mesh record is among the frame's passes, and its two splice
/// cursors. A record walks its draws in [`crate::DrawPhase`] order and calls
/// [`PhaseTrack::advance`] then [`PhaseTrack::run_due`] before each.
///
/// While the frame has the pair, a [`Splice::late`](crate::world_order::Splice::late)
/// (a translated translucent, the particles) waits for the composite and
/// keeps its band order among the late draws: the frame replays every no-depth-write translucent
/// the pair does not take after the
/// composite, so an OIT rim behind a flame is not composited over it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PhaseTrack {
    phase: crate::DrawPhase,
    /// The frame has draws for the pair, or a splice that reads the scene
    /// copy (and the pair is on).
    pair: bool,
    /// None of the draws is for the pair: [`PhaseTrack::finish`] skips the
    /// empty pair pass.
    empty: bool,
    /// The next splice to look at in the scene pass (every splice without
    /// the pair).
    next: usize,
    /// The next late splice to look at.
    next_late: usize,
}

impl PhaseTrack {
    /// A record starting in the scene pass; `pair`: whether the frame has the
    /// pair and its draws hold any [`crate::DrawPhase::Oit`] draw or a splice
    /// reads the scene copy; `empty`: whether no draw is an OIT draw.
    pub(crate) const fn new(pair: bool, empty: bool) -> Self {
        Self {
            phase: crate::DrawPhase::Scene,
            pair,
            empty,
            next: 0,
            next_late: 0,
        }
    }

    /// Records the splices due before a draw in `band` (all for `None`) that
    /// belong to the current pass. `true` when any ran: the caller's bound
    /// state is then stale.
    ///
    /// # Errors
    ///
    /// Whatever a splice returns.
    pub(crate) fn run_due(
        &mut self,
        splices: &mut [crate::world_order::Splice<'_>],
        band: Option<crate::world_order::QueueAt>,
        (builder, oit): (&mut Builder, Option<&mut (dyn OitPhase + '_)>),
    ) -> Result<bool, RenderError> {
        use crate::world_order::run_due_of;
        if !self.pair {
            return run_due_of(splices, &mut self.next, (band, None), (builder, oit));
        }
        match self.phase {
            crate::DrawPhase::Scene => {
                run_due_of(splices, &mut self.next, (band, Some(false)), (builder, oit))
            }
            crate::DrawPhase::Oit => Ok(false),
            crate::DrawPhase::Late => run_due_of(
                splices,
                &mut self.next_late,
                (band, Some(true)),
                (builder, oit),
            ),
        }
    }

    /// Moves to `next`'s pass: leaving the scene pass flushes every scene
    /// splice still due and begins the pair pass; reaching
    /// [`crate::DrawPhase::Late`] composites. Returns whether a pass changed
    /// (the caller rebinds and resets its viewport). Without `oit` nothing
    /// changes.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure.
    pub(crate) fn advance(
        &mut self,
        next: crate::DrawPhase,
        oit: Option<&mut (dyn OitPhase + '_)>,
        splices: &mut [crate::world_order::Splice<'_>],
        builder: &mut Builder,
    ) -> Result<bool, RenderError> {
        use crate::DrawPhase::{Late, Oit, Scene};
        let Some(oit) = oit else {
            return Ok(false);
        };
        if next <= self.phase {
            return Ok(false);
        }
        if self.phase == Scene {
            self.run_due(splices, None, (builder, Some(&mut *oit)))?;
            oit.begin(builder)?;
        }
        if next == Late {
            oit.composite(builder)?;
        }
        self.phase = if next == Late { Late } else { Oit };
        Ok(true)
    }

    /// Ends a record: the splices still due in its pass, a composite if it
    /// was left in the pair pass, then the late splices.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure, or whatever a splice
    /// returns.
    pub(crate) fn finish(
        &mut self,
        mut oit: Option<&mut (dyn OitPhase + '_)>,
        splices: &mut [crate::world_order::Splice<'_>],
        builder: &mut Builder,
    ) -> Result<(), RenderError> {
        self.run_due(splices, None, (builder, oit.as_deref_mut()))?;
        let Some(oit) = oit else {
            return Ok(());
        };
        // A frame with the pair but no OIT draw (only a refraction splice
        // asked for it): no empty pair pass, depth copy or composite; the
        // late splices, then the copy, from the scene pass.
        if self.pair && self.phase == crate::DrawPhase::Scene {
            if self.empty {
                self.phase = crate::DrawPhase::Late;
                self.run_due(splices, None, (builder, Some(&mut *oit)))?;
            } else {
                oit.begin(builder)?;
                self.phase = crate::DrawPhase::Oit;
            }
        }
        if self.phase == crate::DrawPhase::Oit {
            oit.composite(builder)?;
            self.phase = crate::DrawPhase::Late;
            self.run_due(splices, None, (builder, Some(&mut *oit)))?;
        }
        // The refraction splices last, as the client draws them after the frame,
        // over a copy of everything drawn before them. A twin frame (MSAA) copies
        // its resolve in place of the pair's late pass.
        let copied = self.phase == crate::DrawPhase::Late || (!oit.has_pair() && oit.copies());
        if copied && splices.iter().any(super::world_order::Splice::needs_copy) {
            oit.refresh_copy(builder)?;
            for splice in splices.iter_mut().filter(|s| s.needs_copy()) {
                splice.run(builder)?;
            }
        }
        Ok(())
    }
}

/// The pair targets at one extent, and the composite's set over them.
struct Targets {
    extent: [u32; 2],
    accum: Arc<ImageView>,
    reveal: Arc<ImageView>,
    /// The scene depth's copy the pair pass tests. Also the depth the late
    /// air fog reads ([`Oit::depth_copy_at`]).
    depth_copy: Arc<ImageView>,
    set: Arc<DescriptorSet>,
}

/// The OIT passes and targets for one scene render pass's formats.
pub(crate) struct Oit {
    device: RenderDevice,
    depth_format: Format,
    /// Under MSAA, the pass that writes the scene depth's sample 0 into the
    /// pair's depth; `None` at one sample, where it is copied.
    depth_resolve: Option<Arc<RenderPass>>,
    pair_pass: Arc<RenderPass>,
    pair_subpass: Subpass,
    /// The pair pass with every attachment loaded, render-pass
    /// compatible with it: resumes it around an untracked secondary.
    pair_load_pass: Arc<RenderPass>,
    /// Its subpass, which such a secondary inherits.
    pair_load_subpass: Subpass,
    late_pass: Arc<RenderPass>,
    /// Its subpass, which an untracked secondary inherits.
    late_subpass: Subpass,
    composite: Arc<GraphicsPipeline>,
    sampler: Arc<Sampler>,
    targets: Option<Targets>,
}

impl std::fmt::Debug for Oit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Oit").finish_non_exhaustive()
    }
}

impl Oit {
    /// The passes for a scene render pass of `colour` and `depth` formats
    /// at sample `count`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a render pass, pipeline or sampler failure.
    pub(crate) fn new(
        device: &RenderDevice,
        [colour, depth]: [Format; 2],
        count: SampleCount,
    ) -> Result<Self, RenderError> {
        let vk = device.device();
        let n = u32::from(count);
        let pair_pass: Arc<RenderPass> = vulkano::single_pass_renderpass!(
            Arc::clone(vk),
            attachments: {
                accum: { format: ACCUM_FORMAT, samples: 1, load_op: Clear, store_op: Store },
                reveal: { format: REVEAL_FORMAT, samples: 1, load_op: Clear, store_op: Store },
                scene_depth: { format: depth, samples: 1, load_op: Load, store_op: Store },
            },
            pass: { color: [accum, reveal], depth_stencil: {scene_depth} },
        )
        .map_err(RenderError::vulkan("create the OIT pair pass"))?;
        let pair_load_pass: Arc<RenderPass> = vulkano::single_pass_renderpass!(
            Arc::clone(vk),
            attachments: {
                accum: { format: ACCUM_FORMAT, samples: 1, load_op: Load, store_op: Store },
                reveal: { format: REVEAL_FORMAT, samples: 1, load_op: Load, store_op: Store },
                scene_depth: { format: depth, samples: 1, load_op: Load, store_op: Store },
            },
            pass: { color: [accum, reveal], depth_stencil: {scene_depth} },
        )
        .map_err(RenderError::vulkan("create the OIT pair load pass"))?;
        let late_pass: Arc<RenderPass> = vulkano::single_pass_renderpass!(
            Arc::clone(vk),
            attachments: {
                scene_colour: { format: colour, samples: n, load_op: Load, store_op: Store },
                scene_depth: { format: depth, samples: n, load_op: Load, store_op: Store },
            },
            pass: { color: [scene_colour], depth_stencil: {scene_depth} },
        )
        .map_err(RenderError::vulkan("create the OIT late pass"))?;
        let depth_resolve = if count == SampleCount::Sample1 {
            None
        } else {
            Some(crate::antialias::resolving_pass_copying(
                device,
                (colour, depth),
                count,
                (crate::antialias::SampleOps::Resumed, Some(true)),
                // The depth alone: no colour in the pass.
                true,
            )?)
        };
        let pair_subpass = first_subpass(&pair_pass)?;
        let pair_load_subpass = first_subpass(&pair_load_pass)?;
        let late_subpass = first_subpass(&late_pass)?;
        let composite = composite_pipeline(device, late_subpass.clone())?;
        let sampler = Sampler::new(
            Arc::clone(vk),
            vulkano::image::sampler::SamplerCreateInfo::default(),
        )
        .map_err(RenderError::vulkan("create the OIT sampler"))?;
        Ok(Self {
            device: device.clone(),
            depth_format: depth,
            depth_resolve,
            pair_pass,
            pair_subpass,
            pair_load_pass,
            pair_load_subpass,
            late_pass,
            late_subpass,
            composite,
            sampler,
            targets: None,
        })
    }

    /// The pair pass's subpass, which the pair's pipelines are built against.
    pub(crate) const fn pair_subpass(&self) -> &Subpass {
        &self.pair_subpass
    }

    /// Whether the scene pass is MSAA: the scene depth is then resolved, no
    /// later pass samples the copy, and the refraction copy is the twin's.
    pub(crate) fn multisampled(&self) -> bool {
        self.depth_resolve.is_some()
    }

    /// This frame's phase hooks over the scene's `colour` and `depth`;
    /// `twin` is an MSAA scene's ([`OitFrame::twin`]). `gpu` stamps
    /// the scene pass's end, the depth copy, the pair and the composite
    /// (`EDEN_FRAME_TIMING`).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the pair targets cannot be (re)allocated.
    pub(crate) fn frame<'a>(
        &'a mut self,
        (colour, depth): (&Arc<ImageView>, &Arc<ImageView>),
        extent: [u32; 2],
        (scene_copy, twin): (Option<Arc<ImageView>>, Option<crate::untracked::TwinPhase>),
        gpu: Option<&'a crate::gpu_timing::GpuTimer>,
    ) -> Result<OitFrame<'a>, RenderError> {
        self.ensure_targets(extent)?;
        let twin = twin.filter(|_| self.multisampled());
        Ok(OitFrame {
            oit: self,
            colour: Arc::clone(colour),
            depth: Arc::clone(depth),
            extent,
            scene_copy,
            twin,
            gpu,
            copy_written: false,
        })
    }

    /// The depth copy at `extent`, allocated now if needed, for a
    /// pass recorded later in the frame to sample (the soft weather batches'
    /// depth). It holds this frame's depth only once the pair pass copied it
    /// ([`OitPhase::scene_depth_copied`]).
    ///
    /// # Errors
    ///
    /// As [`Oit::frame`].
    pub(crate) fn depth_copy_at(
        &mut self,
        extent: [u32; 2],
    ) -> Result<Arc<ImageView>, RenderError> {
        self.ensure_targets(extent)?;
        self.targets
            .as_ref()
            .map(|t| Arc::clone(&t.depth_copy))
            .ok_or(RenderError::Vulkan {
                context: "use the OIT depth copy",
                source: "the targets were not allocated".into(),
            })
    }

    /// The pair targets at `extent`, reallocated on a change.
    fn ensure_targets(&mut self, extent: [u32; 2]) -> Result<(), RenderError> {
        if self.targets.as_ref().is_none_or(|t| t.extent != extent) {
            self.targets = Some(self.targets_at(extent)?);
        }
        Ok(())
    }

    fn targets_at(&self, extent: [u32; 2]) -> Result<Targets, RenderError> {
        let target = |format, usage, what| -> Result<Arc<ImageView>, RenderError> {
            let image = Image::new(
                self.device.memory_allocator(),
                ImageCreateInfo {
                    image_type: ImageType::Dim2d,
                    format,
                    extent: [extent[0].max(1), extent[1].max(1), 1],
                    usage,
                    ..Default::default()
                },
                AllocationCreateInfo::default(),
            )
            .map_err(RenderError::vulkan(what))?;
            ImageView::new_default(image).map_err(RenderError::vulkan(what))
        };
        let pair = ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED;
        let accum = target(ACCUM_FORMAT, pair, "allocate the OIT accumulation")?;
        let reveal = target(REVEAL_FORMAT, pair, "allocate the OIT revealage")?;
        // SAMPLED for the soft weather batches (one sample only).
        let depth_copy = target(
            self.depth_format,
            ImageUsage::DEPTH_STENCIL_ATTACHMENT
                | ImageUsage::TRANSFER_DST
                | if self.multisampled() {
                    ImageUsage::empty()
                } else {
                    ImageUsage::SAMPLED
                },
            "allocate the OIT depth copy",
        )?;
        let set_layout =
            self.composite
                .layout()
                .set_layouts()
                .first()
                .ok_or(RenderError::Vulkan {
                    context: "take the OIT composite set layout",
                    source: "oit_composite.frag declares no set 0".into(),
                })?;
        let set = DescriptorSet::new(
            self.device.descriptor_set_allocator(),
            Arc::clone(set_layout),
            [
                WriteDescriptorSet::image_view_sampler(
                    0,
                    Arc::clone(&accum),
                    Arc::clone(&self.sampler),
                ),
                WriteDescriptorSet::image_view_sampler(
                    1,
                    Arc::clone(&reveal),
                    Arc::clone(&self.sampler),
                ),
            ],
            [],
        )
        .map_err(RenderError::vulkan("create the OIT composite set"))?;
        Ok(Targets {
            extent,
            accum,
            reveal,
            depth_copy,
            set,
        })
    }
}

/// One frame's [`OitPhase`]: the scene's own attachments and the pair.
pub(crate) struct OitFrame<'a> {
    oit: &'a mut Oit,
    colour: Arc<ImageView>,
    depth: Arc<ImageView>,
    extent: [u32; 2],
    /// An MSAA scene's twin: its refraction copy resolves the samples
    /// first ([`OitPhase::refresh_copy`]).
    twin: Option<crate::untracked::TwinPhase>,
    /// The scene copy a refraction program samples (`Scene::scene_copy_atlas`),
    /// blitted from the scene colour when the scene pass ends.
    scene_copy: Option<Arc<ImageView>>,
    /// `EDEN_FRAME_TIMING`'s timer.
    gpu: Option<&'a crate::gpu_timing::GpuTimer>,
    /// The pair pass began over the depth copy this frame.
    copy_written: bool,
}

impl OitFrame<'_> {
    fn viewport(&self) -> Result<Viewport, RenderError> {
        let side = |v: u32| {
            u16::try_from(v)
                .map(f32::from)
                .map_err(|_| RenderError::Vulkan {
                    context: "size the OIT viewport",
                    source: "the extent exceeds 65535".into(),
                })
        };
        Ok(Viewport {
            offset: [0.0, 0.0],
            extent: [side(self.extent[0])?, side(self.extent[1])?],
            depth_range: 0.0..=1.0,
        })
    }

    /// The late pass over the scene's own attachments.
    fn late_framebuffer(&self) -> Result<Arc<Framebuffer>, RenderError> {
        Framebuffer::new(
            Arc::clone(&self.oit.late_pass),
            FramebufferCreateInfo {
                attachments: vec![Arc::clone(&self.colour), Arc::clone(&self.depth)],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the OIT late framebuffer"))
    }

    fn targets(&self) -> Result<&Targets, RenderError> {
        self.oit.targets.as_ref().ok_or(RenderError::Vulkan {
            context: "use the OIT targets",
            source: "the frame was made without its targets".into(),
        })
    }

    /// Whether the scene depth can be copied (under MSAA it is resolved) for
    /// the pair pass; otherwise the pair tests the scene depth itself.
    fn depth_copied(&self) -> bool {
        self.oit.multisampled()
            || self
                .depth
                .image()
                .usage()
                .intersects(ImageUsage::TRANSFER_SRC)
    }

    /// Under MSAA, the framebuffer of the pass that writes the scene depth's
    /// sample 0 into the pair's depth.
    fn resolve_framebuffer(&self) -> Result<Option<Arc<Framebuffer>>, RenderError> {
        let Some(pass) = self.oit.depth_resolve.as_ref() else {
            return Ok(None);
        };
        Framebuffer::new(
            Arc::clone(pass),
            FramebufferCreateInfo {
                attachments: vec![
                    Arc::clone(&self.depth),
                    Arc::clone(&self.targets()?.depth_copy),
                ],
                ..Default::default()
            },
        )
        .map(Some)
        .map_err(RenderError::vulkan(
            "create the OIT depth resolve framebuffer",
        ))
    }
}

impl OitPhase for OitFrame<'_> {
    /// As the twin's: an MSAA pass break moves every sample.
    fn cheap_breaks(&self) -> bool {
        !self.oit.multisampled()
    }

    fn subpass(&self) -> &Subpass {
        &self.oit.pair_subpass
    }

    fn begin(&mut self, builder: &mut Builder) -> Result<(), RenderError> {
        let targets = self.targets()?;
        // The pair pass tests a copy of the scene depth. A scene depth that
        // cannot be copied is tested itself.
        let copied = self.depth_copied();
        let pair_depth = if copied {
            &targets.depth_copy
        } else {
            &self.depth
        };
        let framebuffer = Framebuffer::new(
            Arc::clone(&self.oit.pair_pass),
            FramebufferCreateInfo {
                attachments: vec![
                    Arc::clone(&targets.accum),
                    Arc::clone(&targets.reveal),
                    Arc::clone(pair_depth),
                ],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the OIT pair framebuffer"))?;
        let copy = Arc::clone(targets.depth_copy.image());
        let resolve = self.resolve_framebuffer()?;
        let viewport = self.viewport()?;
        crate::gpu_timing::stamp(self.gpu, builder, "world scene pass, to OIT")?;
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the scene pass for OIT"))?;
        if let Some(resolve) = resolve {
            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values: vec![None, None],
                        ..RenderPassBeginInfo::framebuffer(resolve)
                    },
                    SubpassBeginInfo::default(),
                )
                .map_err(RenderError::vulkan("begin the OIT depth resolve"))?
                .end_render_pass(SubpassEndInfo::default())
                .map_err(RenderError::vulkan("end the OIT depth resolve"))?;
        } else if copied {
            builder
                .copy_image(CopyImageInfo::images(Arc::clone(self.depth.image()), copy))
                .map_err(RenderError::vulkan("copy the scene depth for OIT"))?;
        }
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![
                        Some(ClearValue::Float(ACCUM_CLEAR)),
                        Some(ClearValue::Float(REVEAL_CLEAR)),
                        None,
                    ],
                    ..RenderPassBeginInfo::framebuffer(framebuffer)
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the OIT pair pass"))?
            .set_viewport(0, [viewport].into_iter().collect())
            .map_err(RenderError::vulkan("set the OIT viewport"))?;
        crate::gpu_timing::stamp(self.gpu, builder, "OIT depth copy")?;
        self.copy_written = copied;
        Ok(())
    }

    fn refresh_copy(&mut self, builder: &mut Builder) -> Result<(), RenderError> {
        // MSAA: the twin resolves, copies and resumes over the same samples.
        if self.oit.multisampled() {
            return match self.twin.as_mut() {
                Some(twin) if twin.copies() => twin.refresh_copy(builder),
                _ => Ok(()),
            };
        }
        let Some(scene_copy) = self.scene_copy.clone() else {
            return Ok(());
        };
        if !self
            .colour
            .image()
            .usage()
            .intersects(ImageUsage::TRANSFER_SRC)
        {
            return Ok(());
        }
        let framebuffer = self.late_framebuffer()?;
        let viewport = self.viewport()?;
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the late pass for the scene copy"))?
            .blit_image(BlitImageInfo {
                filter: vulkano::image::sampler::Filter::Linear,
                ..BlitImageInfo::images(
                    Arc::clone(self.colour.image()),
                    Arc::clone(scene_copy.image()),
                )
            })
            .map_err(RenderError::vulkan("copy the scene colour for refraction"))?
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None, None],
                    ..RenderPassBeginInfo::framebuffer(framebuffer)
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("resume the late pass"))?
            .set_viewport(0, [viewport].into_iter().collect())
            .map_err(RenderError::vulkan("set the resumed late viewport"))?;
        Ok(())
    }

    fn untracked_subpass(&self) -> &Subpass {
        &self.oit.late_subpass
    }

    fn execute_untracked(
        &mut self,
        builder: &mut Builder,
        secondary: Arc<crate::untracked::UntrackedSecondary>,
    ) -> Result<(), RenderError> {
        let framebuffer = self.late_framebuffer()?;
        let viewport = self.viewport()?;
        let begin = |contents| {
            (
                RenderPassBeginInfo {
                    clear_values: vec![None, None],
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(&framebuffer))
                },
                SubpassBeginInfo {
                    contents,
                    ..SubpassBeginInfo::default()
                },
            )
        };
        let (pass, subpass) = begin(SubpassContents::SecondaryCommandBuffers);
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end a pass for untracked draws"))?
            .begin_render_pass(pass, subpass)
            .map_err(RenderError::vulkan("begin the untracked pass"))?
            .execute_commands(secondary)
            .map_err(RenderError::vulkan("execute untracked draws"))?
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the untracked pass"))?;
        let (pass, subpass) = begin(SubpassContents::Inline);
        builder
            .begin_render_pass(pass, subpass)
            .map_err(RenderError::vulkan("resume the late pass"))?
            .set_viewport(0, [viewport].into_iter().collect())
            .map_err(RenderError::vulkan("set the resumed late viewport"))?;
        Ok(())
    }

    /// Never under MSAA: the copy is then not made for a sampler.
    fn scene_depth_copied(&self) -> bool {
        self.copy_written && !self.oit.multisampled()
    }

    fn pair_untracked_subpass(&self) -> Option<&Subpass> {
        Some(&self.oit.pair_load_subpass)
    }

    fn execute_untracked_pair(
        &mut self,
        builder: &mut Builder,
        secondary: Arc<crate::untracked::UntrackedSecondary>,
    ) -> Result<(), RenderError> {
        let copied = self.depth_copied();
        let targets = self.targets()?;
        let framebuffer = Framebuffer::new(
            Arc::clone(&self.oit.pair_load_pass),
            FramebufferCreateInfo {
                attachments: vec![
                    Arc::clone(&targets.accum),
                    Arc::clone(&targets.reveal),
                    Arc::clone(if copied {
                        &targets.depth_copy
                    } else {
                        &self.depth
                    }),
                ],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the OIT pair load framebuffer"))?;
        let viewport = self.viewport()?;
        let begin = |contents| {
            (
                RenderPassBeginInfo {
                    clear_values: vec![None, None, None],
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(&framebuffer))
                },
                SubpassBeginInfo {
                    contents,
                    ..SubpassBeginInfo::default()
                },
            )
        };
        let (pass, subpass) = begin(SubpassContents::SecondaryCommandBuffers);
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the pair pass for untracked draws"))?
            .begin_render_pass(pass, subpass)
            .map_err(RenderError::vulkan("begin the untracked pair pass"))?
            .execute_commands(secondary)
            .map_err(RenderError::vulkan("execute untracked pair draws"))?
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the untracked pair pass"))?;
        let (pass, subpass) = begin(SubpassContents::Inline);
        builder
            .begin_render_pass(pass, subpass)
            .map_err(RenderError::vulkan("resume the pair pass"))?
            .set_viewport(0, [viewport].into_iter().collect())
            .map_err(RenderError::vulkan("set the resumed pair viewport"))?;
        Ok(())
    }

    fn composite(&mut self, builder: &mut Builder) -> Result<(), RenderError> {
        let framebuffer = Framebuffer::new(
            Arc::clone(&self.oit.late_pass),
            FramebufferCreateInfo {
                attachments: vec![Arc::clone(&self.colour), Arc::clone(&self.depth)],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the OIT late framebuffer"))?;
        let viewport = self.viewport()?;
        let targets = self.targets()?;
        let set = Arc::clone(&targets.set);
        crate::gpu_timing::stamp(self.gpu, builder, "OIT pair draws")?;
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the OIT pair pass"))?;
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None, None],
                    ..RenderPassBeginInfo::framebuffer(framebuffer)
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the OIT late pass"))?
            .set_viewport(0, [viewport].into_iter().collect())
            .map_err(RenderError::vulkan("set the OIT late viewport"))?
            .bind_pipeline_graphics(Arc::clone(&self.oit.composite))
            .map_err(RenderError::vulkan("bind the OIT composite"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(self.oit.composite.layout()),
                0,
                set,
            )
            .map_err(RenderError::vulkan("bind the OIT composite set"))?;
        // SAFETY: a full-screen triangle from `gl_VertexIndex`
        // (`oit_composite.vert`): no vertex buffer is read; the set's two
        // images are this frame's pair, written by the pass that just ended.
        unsafe { builder.draw(3, 1, 0, 0) }
            .map_err(RenderError::vulkan("record the OIT composite"))?;
        crate::gpu_timing::stamp(self.gpu, builder, "OIT composite")?;
        Ok(())
    }
}

/// Subpass 0 of `pass`.
fn first_subpass(pass: &Arc<RenderPass>) -> Result<Subpass, RenderError> {
    Subpass::from(Arc::clone(pass), 0).ok_or(RenderError::Vulkan {
        context: "take an OIT subpass",
        source: "an OIT render pass has no subpass 0".into(),
    })
}

/// The composite: a full-screen triangle drawn `SRCALPHA/INVSRCALPHA`,
/// no depth test.
fn composite_pipeline(
    device: &RenderDevice,
    subpass: Subpass,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let vk = device.device();
    let stages = vec![
        PipelineShaderStageCreateInfo::new(crate::shaders::entry_point(
            vk,
            "oit_composite.vert",
            COMPOSITE_VERT,
        )?),
        PipelineShaderStageCreateInfo::new(crate::shaders::entry_point(
            vk,
            "oit_composite.frag",
            COMPOSITE_FRAG,
        )?),
    ];
    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        [
            "derive the OIT composite layout",
            "create the OIT composite layout",
        ],
    )?;
    GraphicsPipeline::new(
        Arc::clone(vk),
        crate::pipeline_cache::of(vk),
        GraphicsPipelineCreateInfo {
            stages: stages.into_iter().collect(),
            vertex_input_state: Some(VertexInputState::default()),
            input_assembly_state: Some(InputAssemblyState::default()),
            viewport_state: Some(ViewportState::default()),
            rasterization_state: Some(RasterizationState::default()),
            depth_stencil_state: Some(DepthStencilState::default()),
            // Under MSAA one shade per pixel, written to every sample.
            multisample_state: Some(crate::antialias::multisample(&subpass, false)),
            color_blend_state: Some(ColorBlendState::with_attachment_states(
                1,
                ColorBlendAttachmentState {
                    blend: Some(AttachmentBlend {
                        src_color_blend_factor: BlendFactor::SrcAlpha,
                        dst_color_blend_factor: BlendFactor::OneMinusSrcAlpha,
                        color_blend_op: BlendOp::Add,
                        src_alpha_blend_factor: BlendFactor::Zero,
                        dst_alpha_blend_factor: BlendFactor::One,
                        alpha_blend_op: BlendOp::Add,
                    }),
                    color_write_mask: ColorComponents::all(),
                    color_write_enable: true,
                },
            )),
            dynamic_state: [DynamicState::Viewport].into_iter().collect(),
            subpass: Some(subpass.into()),
            ..GraphicsPipelineCreateInfo::layout(layout)
        },
    )
    .map_err(RenderError::vulkan("create the OIT composite pipeline"))
}

#[cfg(test)]
mod tests;
