//! [`WindowUi`]'s anti-aliasing (`crate::antialias`): the world pass's shape
//! per mode, its targets, the UI pass after it, and the in-place rebuild of
//! every world pipeline when the Options row changes.
//!
//! | mode | world pass | then |
//! |---|---|---|
//! | None | the window pass itself, world and UI in one subpass | as before |
//! | MSAA N | N-sample colour + depth resolved into the frame (depth to sample 0 for the pick) | the UI pass loads the frame |
//! | FXAA | the window pass's shape over a sampled image | the UI pass begins with the client's FXAA from it |
//!
//! Eden-original glue; the modes are the client's (`crate::antialias`).

use std::sync::Arc;

use vulkano::{
    command_buffer::{
        AutoCommandBufferBuilder, PrimaryAutoCommandBuffer, RenderPassBeginInfo, SubpassBeginInfo,
        SubpassContents, SubpassEndInfo,
    },
    format::{ClearValue, Format},
    image::{Image, ImageCreateInfo, ImageType, ImageUsage, SampleCount, view::ImageView},
    memory::allocator::AllocationCreateInfo,
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
};

use super::{WindowUi, attachments, first_subpass, viewport};
use crate::{
    antialias::{AntiAlias, SampleOps, resolves_depth, resolving_pass, samples_for},
    device::RenderDevice,
    error::RenderError,
    fxaa::FxaaPass,
    render_scale::DownsamplePass,
};

/// A world framebuffer: the framebuffer, its clears, the world view it
/// renders into.
type WorldTarget = (Arc<Framebuffer>, Vec<Option<ClearValue>>, Arc<ImageView>);

/// The command buffer a frame records into.
type Builder = AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>;

/// `pass`'s framebuffer over `attachments`, in the order `pass` declares them.
fn framebuffer(
    pass: Arc<RenderPass>,
    attachments: Vec<Arc<ImageView>>,
    context: &'static str,
) -> Result<Arc<Framebuffer>, RenderError> {
    let info = FramebufferCreateInfo {
        attachments,
        ..Default::default()
    };
    Framebuffer::new(pass, info).map_err(RenderError::vulkan(context))
}

/// The window's anti-aliasing mode, its passes and its targets.
#[derive(Debug)]
pub(super) struct WindowAa {
    /// The mode last asked for.
    requested: AntiAlias,
    /// In force: [`AntiAlias::Msaa`] only when the device draws more than
    /// one sample of it.
    mode: AntiAlias,
    samples: SampleCount,
    formats: [Format; 2],
    /// The N-sample world pass (MSAA). It keeps its samples (`Kept`): an
    /// untracked run ends it and resumes in `twin_pass`.
    world_pass: Option<Arc<RenderPass>>,
    /// MSAA's LOAD twin and the frame's framebuffer over it
    /// ([`WindowAa::untracked_phase`]).
    twin_pass: Option<Arc<RenderPass>>,
    /// The samples' only resolve, an empty pass of the
    /// world's attachments and their one-sample targets, recorded where the
    /// world ends ([`WindowAa::resolve`]) and before a refraction copy; and
    /// its framebuffer this frame (and the colour's copy, when it is one).
    resolve_pass: Option<Arc<RenderPass>>,
    resolve: Option<crate::untracked::SampleResolve>,
    /// The window pass's LOAD twin at one sample (a frame with
    /// its own world image and no OIT pair).
    one_twin_pass: Arc<RenderPass>,
    twin: Option<Arc<Framebuffer>>,
    /// The world pass resolves its depth into the pick's image.
    resolve_depth: bool,
    /// The pass after a world pass: the frame loaded, depth cleared.
    ui_pass: Arc<RenderPass>,
    targets: Option<Targets>,
    /// The pipelines of the FXAA, the downsample and the finish: they stay
    /// when their pass goes.
    post_pipelines: super::post_pipelines::PostPipelines,
    fxaa: Option<FxaaPass>,
    /// OURS: the render scale's downsample, and MSAA's copy out
    /// of its own resolve, first in the UI pass.
    downsample: Option<DownsamplePass>,
    /// This frame's world ([`WindowAa::world_framebuffer`]).
    drawn: Drawn,
    /// The death tint ([`WindowUi::set_post_tint`]),
    /// `None`: none.
    pub(super) desat: Option<crate::post::PostTint>,
    /// Day and Night's finish ([`WindowUi::set_day_finish`]), `None`: none,
    /// and its pass, drawn in the downsample's place.
    pub(super) finish: Option<crate::day_finish::DayFinish>,
    finish_pass: Option<crate::render_scale::DayFinishPass>,
    /// This frame's bars and arrows, laid over the finish, and their pass.
    markers: Option<crate::marker_layer::LaidMarkers>,
    marker_pass: Option<crate::render_scale::MarkerOverPass>,
    /// This frame's camera prepass and its glow, which the finish reads.
    pub(super) finish_inputs: crate::render_scale::FinishInputs,
    /// The motion blur
    /// ([`WindowUi::set_post_motion_blur`]), `None`: none, and its pass.
    pub(super) motion_blur: Option<crate::post::PostMotionBlur>,
    blur_pass: Option<crate::motion_blur::MotionBlurPass>,
    /// The distortion ([`WindowUi::set_post_distort`]), `None`: none, and its
    /// pass.
    pub(super) distort: Option<crate::post::PostDistort>,
    distort_pass: Option<crate::distort::DistortPass>,
}

/// What the frame's world drew into.
#[derive(Debug, Clone, Copy, Default)]
struct Drawn {
    /// The frame's extent and the world's (the render scale's).
    frame: [u32; 2],
    world: [u32; 2],
    /// The world drew into its own one-sample image (FXAA, a render scale,
    /// MSAA with refraction, the death tint, the finish), which a pass reads
    /// into the frame.
    own: bool,
    /// That pass also desaturates (`DownsamplePass`) or finishes
    /// (`DayFinishPass`), so FXAA runs before it at the world's extent.
    graded: bool,
    /// The world's own image takes the motion blur and the distortion first.
    blur: bool,
}

impl Drawn {
    /// The world drew at a render scale.
    fn scaled(self) -> bool {
        self.world != self.frame
    }
}

/// The world's own images at one extent.
#[derive(Debug)]
struct Targets {
    /// The world's extent, and the frame's.
    extent: [u32; 2],
    frame: [u32; 2],
    samples: SampleCount,
    /// MSAA's N-sample colour and depth.
    multisampled: Option<(Arc<ImageView>, Arc<ImageView>)>,
    /// FXAA's one-sample world colour, sampled by the pass.
    world: Option<Arc<ImageView>>,
    /// Under a render scale the UI pass's depth, at the frame's
    /// extent (the pick's is the world's).
    ui_depth: Option<Arc<ImageView>>,
    /// Under a render scale with FXAA, its output at
    /// the world's extent, which the downsample reads.
    post: Option<Arc<ImageView>>,
}

impl WindowAa {
    /// `mode` on `device` for a window of `[colour, depth]`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a render pass cannot be created.
    pub(super) fn new(
        device: &RenderDevice,
        formats: [Format; 2],
        mode: AntiAlias,
    ) -> Result<Self, RenderError> {
        let [colour_format, depth_format] = formats;
        let ui_pass = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                ui_colour: { format: colour_format, samples: 1, load_op: Load, store_op: Store },
                // Stored: the pick reads it when the world's was not resolved.
                ui_depth: { format: depth_format, samples: 1, load_op: Clear, store_op: Store },
            },
            pass: { color: [ui_colour], depth_stencil: {ui_depth} },
        )
        .map_err(RenderError::vulkan("create the window UI pass"))?;
        let one_twin_pass = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                twin_colour: { format: colour_format, samples: 1, load_op: Load, store_op: Store },
                twin_depth: { format: depth_format, samples: 1, load_op: Load, store_op: Store },
            },
            pass: { color: [twin_colour], depth_stencil: {twin_depth} },
        )
        .map_err(RenderError::vulkan(
            "create the window's one-sample twin pass",
        ))?;
        let mut aa = Self {
            requested: AntiAlias::None,
            mode: AntiAlias::None,
            samples: SampleCount::Sample1,
            formats,
            world_pass: None,
            twin_pass: None,
            resolve_pass: None,
            resolve: None,
            one_twin_pass,
            twin: None,
            resolve_depth: resolves_depth(device),
            ui_pass,
            targets: None,
            post_pipelines: super::post_pipelines::PostPipelines::new(),
            fxaa: None,
            downsample: None,
            drawn: Drawn::default(),
            desat: None,
            finish: None,
            finish_pass: None,
            markers: None,
            marker_pass: None,
            finish_inputs: crate::render_scale::FinishInputs::default(),
            motion_blur: None,
            blur_pass: None,
            distort: None,
            distort_pass: None,
        };
        aa.set_mode(device, mode)?;
        Ok(aa)
    }

    /// Takes `mode`: the world pass for its sample count. Returns whether the
    /// count changed (every world pipeline must then be rebuilt).
    pub(super) fn set_mode(
        &mut self,
        device: &RenderDevice,
        mode: AntiAlias,
    ) -> Result<bool, RenderError> {
        let samples = samples_for(device, mode);
        let effective = match mode {
            AntiAlias::Msaa(_) if samples == SampleCount::Sample1 => AntiAlias::None,
            other => other,
        };
        if samples == self.samples {
            self.requested = mode;
            self.mode = effective;
            return Ok(false);
        }
        // The mode is committed only once its passes exist: a failure keeps
        // the old mode with the old passes, and the next request retries.
        let pass = |ops, resolve| {
            resolving_pass(
                device,
                (self.formats[0], self.formats[1]),
                samples,
                ops,
                resolve,
            )
            .map(Some)
        };
        (self.world_pass, self.twin_pass, self.resolve_pass) = if samples == SampleCount::Sample1 {
            (None, None, None)
        } else {
            (
                pass(SampleOps::Kept, None)?,
                pass(SampleOps::Resumed, None)?,
                pass(SampleOps::Resumed, Some(self.resolve_depth))?,
            )
        };
        self.requested = mode;
        self.mode = effective;
        self.twin = None;
        self.resolve = None;
        self.samples = samples;
        self.targets = None;
        tracing::info!(mode = ?self.mode, ?samples, "anti-aliasing");
        Ok(true)
    }

    /// Clears what the last map set: its tint, finish, motion blur and
    /// distortion must not draw over the next screen.
    pub(super) fn clear_map_settings(&mut self) {
        self.desat = None;
        self.finish = None;
        self.motion_blur = None;
        self.distort = None;
    }

    /// [`WindowUi::prepare_post`], for the mode in force.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the UI pass declares no subpass 0.
    pub(super) fn prepare_post(
        &self,
        device: &RenderDevice,
        finish: bool,
    ) -> Result<(), RenderError> {
        let wanted = (self.mode == AntiAlias::Fxaa, finish);
        self.post_pipelines
            .ahead(device, &first_subpass(&self.ui_pass)?, wanted);
        Ok(())
    }

    /// The mode in force.
    pub(super) const fn mode(&self) -> AntiAlias {
        self.mode
    }

    /// The world pass's sample count.
    pub(super) const fn samples(&self) -> SampleCount {
        self.samples
    }

    /// Under MSAA, the colour and depth samples the world draws into (the
    /// OIT pair's scene); `None` otherwise.
    pub(super) fn sample_views(&self) -> Option<(&Arc<ImageView>, &Arc<ImageView>)> {
        if !matches!(self.mode, AntiAlias::Msaa(_)) {
            return None;
        }
        self.targets
            .as_ref()
            .and_then(|t| t.multisampled.as_ref())
            .map(|(colour, depth)| (colour, depth))
    }

    /// Whether MSAA's resolve pass leaves the colour to a copy
    /// (`antialias::resolves_colour_by_copy` when it was built).
    fn colour_by_copy(&self) -> bool {
        self.resolve_pass.as_ref().is_some_and(|pass| {
            pass.subpasses()
                .first()
                .is_some_and(|subpass| subpass.color_resolve_attachments.is_empty())
        })
    }

    /// The render pass the world draws in: MSAA's, else the window's.
    pub(super) fn world_pass(&self, window: &Arc<RenderPass>) -> Arc<RenderPass> {
        Arc::clone(self.world_pass.as_ref().unwrap_or(window))
    }

    /// Whether the world has its own pass and the UI one after it.
    pub(super) fn splits(&self) -> bool {
        self.mode != AntiAlias::None || self.drawn.own
    }

    /// Whether this frame's world takes Day and Night's finish: its bars and
    /// arrows are then laid over it (`crate::marker_layer`).
    pub(super) fn finishes(&self) -> bool {
        self.drawn.graded && self.finish.is_some()
    }

    /// Whether the pick reads the world's depth between the two passes (it
    /// is in the pick's image then); else after the frame, as before.
    pub(super) fn picks_between(&self) -> bool {
        match self.mode {
            AntiAlias::None => self.drawn.own,
            AntiAlias::Fxaa => true,
            AntiAlias::Msaa(_) => self.resolve_depth,
        }
    }

    /// The world's targets at the world's extent (`frame` the frame's),
    /// allocated when they are not; with `own` its one-sample colour.
    fn targets(
        &mut self,
        device: &RenderDevice,
        [frame, extent]: [[u32; 2]; 2],
        own: bool,
    ) -> Result<&Targets, RenderError> {
        // FXAA into the post image first: under a scale, or before
        // the death tint and the finish.
        let post = self.mode.post_pass() && (extent != frame || self.drawn.graded);
        let stale = self.targets.as_ref().is_none_or(|t| {
            t.extent != extent
                || t.frame != frame
                || t.samples != self.samples
                || t.world.is_some() != own
                || t.post.is_some() != post
        });
        if stale {
            let [colour, depth] = self.formats;
            let image =
                |format, samples, usage, at: [u32; 2]| -> Result<Arc<ImageView>, RenderError> {
                    let image = Image::new(
                        device.memory_allocator(),
                        ImageCreateInfo {
                            image_type: ImageType::Dim2d,
                            format,
                            extent: [at[0].max(1), at[1].max(1), 1],
                            samples,
                            usage,
                            ..Default::default()
                        },
                        AllocationCreateInfo::default(),
                    )
                    .map_err(RenderError::vulkan("allocate an anti-aliasing target"))?;
                    ImageView::new_default(image)
                        .map_err(RenderError::vulkan("view an anti-aliasing target"))
                };
            let multisampled = if self.samples == SampleCount::Sample1 {
                None
            } else {
                Some((
                    // Copyable: the colour's resolve by a copy.
                    image(
                        colour,
                        self.samples,
                        ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC,
                        extent,
                    )?,
                    // Copyable.
                    image(
                        depth,
                        self.samples,
                        ImageUsage::DEPTH_STENCIL_ATTACHMENT | ImageUsage::TRANSFER_SRC,
                        extent,
                    )?,
                ))
            };
            let world = if own {
                // Blitted from too: the refraction's scene copy (`crate::oit`);
                // written by MSAA's resolve by a copy.
                Some(image(
                    colour,
                    SampleCount::Sample1,
                    ImageUsage::COLOR_ATTACHMENT
                        | ImageUsage::SAMPLED
                        | ImageUsage::TRANSFER_SRC
                        | ImageUsage::TRANSFER_DST,
                    extent,
                )?)
            } else {
                None
            };
            let ui_depth = if extent == frame {
                None
            } else {
                Some(image(
                    depth,
                    SampleCount::Sample1,
                    ImageUsage::DEPTH_STENCIL_ATTACHMENT,
                    frame,
                )?)
            };
            let post = if post {
                Some(image(
                    colour,
                    SampleCount::Sample1,
                    ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED,
                    extent,
                )?)
            } else {
                None
            };
            self.targets = Some(Targets {
                extent,
                frame,
                samples: self.samples,
                multisampled,
                world,
                ui_depth,
                post,
            });
        }
        self.targets.as_ref().ok_or(RenderError::Vulkan {
            context: "take the anti-aliasing targets",
            source: "they were not allocated".into(),
        })
    }

    /// The world pass's framebuffer over `frame` (and `depth`, the pick's
    /// image), its clear values, and the colour the world draws into.
    /// `[frame, world]` extents (the render scale's world draws
    /// into its own image), `copy`: the scene has a refraction copy, and
    /// `paired`: the frame has the OIT pair (which makes the copy). With a
    /// copy and no pair the world draws into its own image (MSAA resolves
    /// there; one sample too), the twin blits it and a copy draw
    /// brings it into the frame.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation or framebuffer failure.
    pub(super) fn world_framebuffer(
        &mut self,
        (device, window): (&RenderDevice, &Arc<RenderPass>),
        (frame, depth): (&Arc<ImageView>, Option<&Arc<ImageView>>),
        [extent, world_extent]: [[u32; 2]; 2],
        (clear, [copy, paired]): ([f32; 4], [bool; 2]),
    ) -> Result<WorldTarget, RenderError> {
        let mut clears = vec![Some(ClearValue::Float(clear))];
        if depth.is_some() {
            clears.push(Some(ClearValue::Depth(1.0)));
        }
        if self.finish.is_none() {
            // And the pictures that its set holds.
            self.finish_pass = None;
            self.marker_pass = None;
            self.finish_inputs = crate::render_scale::FinishInputs::default();
        }
        if self.motion_blur.is_none()
            && let Some(pass) = self.blur_pass.as_mut()
        {
            // Here, not with the UI pass, which a frame without its own
            // image never begins.
            pass.rest();
        }
        let graded = depth.is_some() && (self.desat.is_some() || self.finish.is_some());
        let blur = depth.is_some() && (self.motion_blur.is_some() || self.distort.is_some());
        // An MSAA colour resolved by a copy into a frame that takes no
        // transfer resolves into the world's own image.
        let copy_unwritable =
            self.colour_by_copy() && !frame.image().usage().contains(ImageUsage::TRANSFER_DST);
        self.drawn = Drawn {
            frame: extent,
            world: world_extent,
            own: graded
                || blur
                || depth.is_some()
                    && (self.mode.post_pass()
                        || world_extent != extent
                        || (copy && !paired)
                        || copy_unwritable),
            graded,
            blur,
        };
        let own = self.drawn.own;
        let own_world = |targets: &Targets| {
            targets.world.clone().ok_or(RenderError::Vulkan {
                context: "take the world's own target",
                source: "it was not allocated".into(),
            })
        };
        let (pass, views, colour) = match (self.mode, depth) {
            (AntiAlias::Msaa(_), Some(depth)) => {
                let pass = self.world_pass(window);
                let resolve_depth = self.resolve_depth;
                let targets = self.targets(device, [extent, world_extent], own)?;
                let (samples, samples_depth) =
                    targets.multisampled.clone().ok_or(RenderError::Vulkan {
                        context: "take the MSAA targets",
                        source: "the world pass is not multisampled".into(),
                    })?;
                let resolved = if own {
                    own_world(targets)?
                } else {
                    Arc::clone(frame)
                };
                self.resolve = match self.resolve_pass.as_ref() {
                    Some(pass) => Some(crate::untracked::SampleResolve::new(
                        pass,
                        [&samples, &samples_depth],
                        &resolved,
                        resolve_depth.then_some(depth),
                    )?),
                    None => None,
                };
                let views = vec![samples, samples_depth];
                clears.resize(views.len(), None);
                (pass, views, resolved)
            }
            (_, Some(_)) if own => {
                let world = own_world(self.targets(device, [extent, world_extent], own)?)?;
                let views = attachments(&world, depth);
                (Arc::clone(window), views, world)
            }
            _ => (
                Arc::clone(window),
                attachments(frame, depth),
                Arc::clone(frame),
            ),
        };
        // MSAA's twin over the same views, for untracked runs;
        // a one-sample world of its own with no pair (`EDEN_OIT=0`) has one
        // too, so its refraction passes get their copy.
        let twin_pass = match (self.mode, self.twin_pass.as_ref()) {
            (AntiAlias::Msaa(_), Some(twin)) => Some(Arc::clone(twin)),
            (AntiAlias::Msaa(_), None) => None,
            _ if own && !paired => Some(Arc::clone(&self.one_twin_pass)),
            _ => None,
        };
        self.twin = twin_pass
            .map(|twin| framebuffer(twin, views.clone(), "create the twin framebuffer"))
            .transpose()?;
        // The clear values are in the views' order.
        let world = framebuffer(pass, views, "create the frame framebuffer")?;
        Ok((world, clears, colour))
    }

    /// The depth the UI draws over: under a render scale its own at the
    /// frame's extent, else `depth` (the pick's).
    fn ui_depth<'a>(&'a self, depth: &'a Arc<ImageView>) -> &'a Arc<ImageView> {
        match self.targets.as_ref().and_then(|t| t.ui_depth.as_ref()) {
            Some(ui_depth) if self.drawn.scaled() => ui_depth,
            _ => depth,
        }
    }

    /// The one-sample LOAD twin's framebuffer over `frame` and the UI's
    /// depth: the pass the UI resumes in after the frame before it was
    /// copied out (`WindowUi::record_scene_readback`).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the framebuffer cannot be created.
    pub(super) fn ui_twin(
        &self,
        frame: &Arc<ImageView>,
        depth: &Arc<ImageView>,
    ) -> Result<Arc<Framebuffer>, RenderError> {
        framebuffer(
            Arc::clone(&self.one_twin_pass),
            vec![Arc::clone(frame), Arc::clone(self.ui_depth(depth))],
            "create the UI's twin framebuffer",
        )
    }

    /// The UI pass's untracked-run phase, over [`WindowAa::ui_twin`].
    ///
    /// # Errors
    ///
    /// As [`WindowAa::ui_twin`].
    pub(super) fn ui_twin_phase(
        &self,
        frame: &Arc<ImageView>,
        depth: &Arc<ImageView>,
    ) -> Result<crate::untracked::TwinPhase, RenderError> {
        Ok(crate::untracked::TwinPhase {
            framebuffer: self.ui_twin(frame, depth)?,
            subpass: first_subpass(&self.one_twin_pass)?,
            copy: None,
            resolve: None,
        })
    }

    /// The MSAA world pass's untracked-run phase over this
    /// frame's twin framebuffer (`untracked::TwinPhase`), `None` at one
    /// sample. With `scene_copy` and the world's own resolve, the refraction
    /// passes run in it over a copy of that resolve.
    pub(super) fn untracked_phase(
        &self,
        scene_copy: Option<Arc<ImageView>>,
    ) -> Option<crate::untracked::TwinPhase> {
        let framebuffer = self.twin.as_ref()?;
        let subpass = first_subpass(framebuffer.render_pass()).ok()?;
        let resolved = self
            .targets
            .as_ref()
            .filter(|_| self.drawn.own)
            .and_then(|t| t.world.clone());
        Some(crate::untracked::TwinPhase {
            framebuffer: Arc::clone(framebuffer),
            subpass,
            copy: resolved.zip(scene_copy),
            resolve: self.resolve.clone(),
        })
    }

    /// Draws the motion blur over the world's own image, right after the world
    /// (before FXAA and the tint), then the distortion.
    fn blur_and_distort(
        &mut self,
        device: &RenderDevice,
        builder: &mut Builder,
        world: &Arc<ImageView>,
    ) -> Result<(), RenderError> {
        if let Some(blur) = self.motion_blur.filter(|_| self.drawn.blur) {
            if self.blur_pass.is_none() {
                self.blur_pass = Some(crate::motion_blur::MotionBlurPass::new(
                    device,
                    self.formats[0],
                )?);
            }
            if let Some(pass) = self.blur_pass.as_mut() {
                pass.record(builder, world.image(), blur)?;
            }
        }
        if let Some(distort) = self.distort.filter(|_| self.drawn.blur) {
            if self.distort_pass.is_none() {
                self.distort_pass =
                    Some(crate::distort::DistortPass::new(device, self.formats[0])?);
            }
            if let Some(pass) = self.distort_pass.as_mut() {
                pass.record(builder, world.image(), distort)?;
            }
        }
        Ok(())
    }

    /// Ends the world pass and begins the UI pass over `frame` and `depth`;
    /// under FXAA its first draw is the client's pass from `world`;
    /// under a render scale the downsample from `world` in its place
    /// (FXAA first, [`WindowAa::post_at_world`]), over the
    /// frame-sized UI depth; MSAA's
    /// own resolve is copied in. Over Day and Night's finish, the bars and
    /// arrows.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pass or recording failure.
    pub(super) fn begin_ui(
        &mut self,
        (device, builder): (&RenderDevice, &mut Builder),
        (frame, depth, world): (&Arc<ImageView>, &Arc<ImageView>, &Arc<ImageView>),
        extent: [u32; 2],
    ) -> Result<(), RenderError> {
        let scaled = self.drawn.scaled();
        self.blur_and_distort(device, builder, world)?;
        // The tint and the finish are the last pass into the frame, after
        // FXAA at the world's extent (as under a scale).
        let graded = self.drawn.graded;
        let ui_depth = self.ui_depth(depth);
        let framebuffer = Framebuffer::new(
            Arc::clone(&self.ui_pass),
            FramebufferCreateInfo {
                attachments: vec![Arc::clone(frame), Arc::clone(ui_depth)],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the UI framebuffer"))?;
        if self.mode == AntiAlias::Fxaa && self.fxaa.is_none() {
            let pipelines = &self.post_pipelines;
            let pipeline = pipelines.fxaa.get(device, &first_subpass(&self.ui_pass)?)?;
            self.fxaa = Some(FxaaPass::with(device, pipeline)?);
        }
        // Under a render scale FXAA runs first, at the
        // world's extent into the post image (a pass of the UI pass's shape
        // over the world's depth, the pick's, read already), which the
        // downsample then reads.
        let post_image = self
            .targets
            .as_ref()
            .and_then(|t| t.post.clone())
            .filter(|_| scaled || graded);
        let source = match post_image {
            Some(post_image) => {
                self.post_at_world((builder, &post_image), (depth, world))?;
                post_image
            }
            None => Arc::clone(world),
        };
        let post = if scaled || graded {
            AntiAlias::None
        } else {
            self.mode
        };
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None, Some(ClearValue::Depth(1.0))],
                    ..RenderPassBeginInfo::framebuffer(framebuffer)
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the UI pass"))?;
        if post == AntiAlias::Fxaa
            && let Some(fxaa) = self.fxaa.as_mut()
        {
            fxaa.record(builder, extent, world)?;
        }
        // The scaled world, or MSAA's own resolve (or a one-sample world of its
        // own), into the frame; with the client's desaturation, and Day and
        // Night's finish.
        let tint = self.desat.filter(|_| graded);
        if let Some(finish) = self.finish.filter(|_| graded) {
            if self.finish_pass.is_none() {
                let pipelines = &self.post_pipelines;
                let pipeline = pipelines
                    .finish
                    .get(device, &first_subpass(&self.ui_pass)?)?;
                self.finish_pass =
                    Some(crate::render_scale::DayFinishPass::with(device, pipeline)?);
            }
            let scale = crate::render_scale::px_scale(self.drawn.frame, self.drawn.world);
            if let Some(pass) = self.finish_pass.as_mut() {
                pass.record(
                    builder,
                    (extent, scale),
                    &source,
                    (finish, tint),
                    &self.finish_inputs,
                )?;
            }
            self.lay_markers((device, builder), extent, tint)?;
        } else if self.drawn.own && (scaled || graded || !self.mode.post_pass()) {
            if self.downsample.is_none() {
                let pipelines = &self.post_pipelines;
                let pipeline = pipelines
                    .downsample
                    .get(device, &first_subpass(&self.ui_pass)?)?;
                self.downsample = Some(DownsamplePass::with(device, pipeline)?);
            }
            if let Some(downsample) = self.downsample.as_mut() {
                downsample.set_tint(tint);
                downsample.record(builder, extent, &source)?;
            }
        }
        builder
            .set_viewport(0, [viewport(extent)?].into_iter().collect())
            .map_err(RenderError::vulkan("set the UI viewport"))?;
        Ok(())
    }

    /// Lays this frame's bars and arrows, when it has any, over the finish,
    /// inside the UI pass.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pass or recording failure.
    fn lay_markers(
        &mut self,
        (device, builder): (&RenderDevice, &mut Builder),
        extent: [u32; 2],
        tint: Option<crate::post::PostTint>,
    ) -> Result<(), RenderError> {
        let Some(markers) = self.markers.take() else {
            return Ok(());
        };
        if self.marker_pass.is_none() {
            let pipelines = &self.post_pipelines;
            let pipeline = pipelines
                .markers
                .get(device, &first_subpass(&self.ui_pass)?)?;
            self.marker_pass = Some(crate::render_scale::MarkerOverPass::with(device, pipeline)?);
        }
        if let Some(pass) = self.marker_pass.as_mut() {
            pass.record(builder, extent, &markers, tint)?;
        }
        Ok(())
    }

    /// FXAA from `world` into `post_image` at the
    /// world's extent, in a pass of the UI pass's shape over `depth` (the
    /// world's, which the pick has read).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pass or recording failure.
    fn post_at_world(
        &mut self,
        (builder, post_image): (&mut Builder, &Arc<ImageView>),
        (depth, world): (&Arc<ImageView>, &Arc<ImageView>),
    ) -> Result<(), RenderError> {
        let at = self.drawn.world;
        let framebuffer = Framebuffer::new(
            Arc::clone(&self.ui_pass),
            FramebufferCreateInfo {
                attachments: vec![Arc::clone(post_image), Arc::clone(depth)],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the scaled FXAA framebuffer"))?;
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None, Some(ClearValue::Depth(1.0))],
                    ..RenderPassBeginInfo::framebuffer(framebuffer)
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the scaled FXAA pass"))?;
        if self.mode == AntiAlias::Fxaa
            && let Some(fxaa) = self.fxaa.as_mut()
        {
            fxaa.record(builder, at, world)?;
        }
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the scaled FXAA pass"))?;
        Ok(())
    }
}

impl WindowUi {
    /// The subpass every world pass is built against: the MSAA world
    /// pass's, else the window's.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the render pass declares no subpass 0.
    pub(super) fn world_subpass(&self) -> Result<Subpass, RenderError> {
        match self.aa.as_ref() {
            Some(aa) => first_subpass(&aa.world_pass(&self.render_pass)),
            None => first_subpass(&self.render_pass),
        }
    }

    /// The anti-aliasing in force (the Options row's, clamped to the
    /// device; None on a window with no world).
    #[must_use]
    pub fn anti_alias(&self) -> AntiAlias {
        self.aa.as_ref().map_or(AntiAlias::None, WindowAa::mode)
    }

    /// Takes [`AntiAlias::requested`] when it changed: a new sample count
    /// rebuilds every world pipeline in place (the client recreates its post
    /// chain and device mode at once). A window with no world draws None.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a pass or pipeline will not build.
    pub(super) fn apply_anti_alias(&mut self) -> Result<(), RenderError> {
        let wanted = if self.scene.is_some() {
            AntiAlias::requested()
        } else {
            AntiAlias::None
        };
        let Some(aa) = self.aa.as_ref().filter(|aa| aa.requested != wanted) else {
            return Ok(());
        };
        // A new count: nothing in flight may still use the old pipelines.
        if samples_for(&self.device, wanted) != aa.samples() {
            self.target.wait_in_flight()?;
        }
        let rebuild = match self.aa.as_mut() {
            Some(aa) => aa.set_mode(&self.device, wanted)?,
            None => false,
        };
        if rebuild {
            self.rebuild_world_pipelines()?;
        }
        Ok(())
    }

    /// Every world pipeline built again for the world
    /// subpass in force, the translated parts prepared again
    /// (`Scene::set_subpass`): a host's recovery after a failed frame, so a
    /// pipeline left from another render pass cannot fail every frame after.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a pass or pipeline will not build.
    pub fn rebuild_world(&mut self) -> Result<(), RenderError> {
        self.target.wait_in_flight()?;
        self.rebuild_world_pipelines()
    }

    /// The world pass a hand-over builds its new world against: the mode
    /// asked for now (None without a scene), set before anything is built,
    /// so nothing is rebuilt.
    ///
    /// # Errors
    ///
    /// As [`WindowAa::new`].
    pub(super) fn hand_over_aa(
        &mut self,
        with_scene: bool,
    ) -> Result<Arc<RenderPass>, RenderError> {
        let mode = if with_scene {
            AntiAlias::requested()
        } else {
            AntiAlias::None
        };
        match self.aa.as_mut() {
            Some(aa) => {
                aa.set_mode(&self.device, mode)?;
                Ok(aa.world_pass(&self.render_pass))
            }
            None => Ok(Arc::clone(&self.render_pass)),
        }
    }

    /// Every world pass for the world subpass's sample count: the scene, the
    /// terrain, the sky, the water, the rings, prints, markers and post, the
    /// reflection's target and the OIT pair (at that count too; none without
    /// `independentBlend`).
    fn rebuild_world_pipelines(&mut self) -> Result<(), RenderError> {
        let began = std::time::Instant::now();
        let subpass = self.world_subpass()?;
        let Some(&WindowAa {
            samples,
            formats: [colour, depth],
            ..
        }) = self.aa.as_ref()
        else {
            return Ok(());
        };
        if let Some(scene) = self.scene.as_mut() {
            scene.set_subpass(&subpass);
        }
        if let Some(terrain) = self.world.terrain.as_mut() {
            terrain.set_subpass(&subpass)?;
        }
        if let Some(sky) = self.world.sky.as_mut() {
            sky.pass.set_subpass(&subpass)?;
            if let Some(sun) = sky.sun.as_mut() {
                sun.pass.set_subpass(&subpass)?;
            }
        }
        if let Some((sheet, _)) = self.world.cloud_sheet.as_mut() {
            sheet.set_subpass(&subpass)?;
        }
        if let Some(sky) = self.world.day_sky.as_mut() {
            sky.set_subpass(&subpass)?;
        }
        if let Some(ring) = self.world.ring.as_mut() {
            ring.pass.set_subpass(&subpass)?;
        }
        if let Some(prints) = self.world.footprints.as_mut() {
            prints.pass.set_subpass(&subpass)?;
        }
        if let Some(markers) = self.world.markers.as_mut() {
            markers.set_subpass(&subpass)?;
        }
        if self.world.post.is_some() {
            self.world.post = Some(crate::post::PostPass::new(&self.device, &subpass)?);
        }
        // The air's fog.
        if let Some(fog) = self.world.fog.as_mut() {
            fog.set_subpass(&subpass)?;
        }
        if let Some(reflect) = self.world.water_reflect.as_mut() {
            reflect.set_subpass(&subpass)?;
        }
        self.world.oit = if self.scene.is_some() && crate::oit::supported(&self.device, samples) {
            Some(crate::oit::Oit::new(
                &self.device,
                [colour, depth],
                samples,
            )?)
        } else {
            None
        };
        if let Some(water) = self.world.water.as_mut() {
            water.pass.set_subpass(&subpass)?;
        }
        let keys = self.prepare_pipelines()?;
        tracing::info!(
            ?samples,
            keys,
            ms = began.elapsed().as_secs_f64() * 1000.0,
            "anti-aliasing: world pipelines rebuilt"
        );
        Ok(())
    }

    /// Ends the world's own pass (MSAA, FXAA, a render scale): the pick's
    /// copy when the world's depth is in its image, then the UI pass.
    /// Returns whether it split.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure.
    pub(super) fn split_for_ui(
        &mut self,
        builder: &mut Builder,
        (frame, depth, world): (&Arc<ImageView>, Option<&Arc<ImageView>>, &Arc<ImageView>),
        extent: [u32; 2],
    ) -> Result<bool, RenderError> {
        let (Some(depth), Some(aa)) = (depth, self.aa.as_mut().filter(|aa| aa.splits())) else {
            return Ok(false);
        };
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the world pass"))?;
        crate::untracked::resolve_samples(builder, aa.resolve.as_ref())?;
        if aa.picks_between()
            && let Some(pick) = self.pick.as_mut()
        {
            pick.record_scaled(builder, [extent, aa.drawn.world])?;
        }
        // Against the world's depth, before FXAA's pass clears it.
        let apart = if aa.finishes() && !self.world_covered {
            let (colour, depth) = aa.sample_views().unwrap_or((world, depth));
            let scene = self.scene.as_mut();
            self.world
                .record_apart(&self.device, builder, scene, [colour, depth])?
        } else {
            crate::marker_layer::Apart::default()
        };
        (aa.markers, aa.finish_inputs.kept) = (apart.over, apart.kept);
        aa.begin_ui((&self.device, builder), (frame, depth, world), extent)?;
        Ok(true)
    }

    /// Whether the pick's copy is recorded after the frame (as before AA).
    pub(super) fn picks_after(&self) -> bool {
        !self.aa.as_ref().is_some_and(WindowAa::picks_between)
    }

    /// The world's extent for a frame of `frame` pixels: the
    /// render scale's (`crate::render_scale`) on a window with a world, else
    /// the frame's.
    pub(super) fn world_extent(&self, frame: [u32; 2]) -> [u32; 2] {
        if self.aa.is_some() && self.scene.is_some() {
            crate::render_scale::RenderScale::requested()
                .world_extent(frame, self.device.max_texture_side())
        } else {
            frame
        }
    }
}

/// The world pass's framebuffer, clear values and colour this frame
/// ([`WindowAa::world_framebuffer`]; a colour-only window's own). A free
/// function over the fields it takes, so the frame's other borrows stand.
///
/// # Errors
///
/// As [`WindowAa::world_framebuffer`].
pub(super) fn world_framebuffer(
    aa: Option<&mut WindowAa>,
    (device, window): (&RenderDevice, &Arc<RenderPass>),
    (frame, depth): (&Arc<ImageView>, Option<&Arc<ImageView>>),
    extents: [[u32; 2]; 2],
    clear: ([f32; 4], [bool; 2]),
) -> Result<WorldTarget, RenderError> {
    if let Some(aa) = aa {
        aa.world_framebuffer((device, window), (frame, depth), extents, clear)
    } else {
        let framebuffer = Framebuffer::new(
            Arc::clone(window),
            FramebufferCreateInfo {
                attachments: attachments(frame, depth),
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the frame framebuffer"))?;
        let mut clears = vec![Some(ClearValue::Float(clear.0))];
        if depth.is_some() {
            clears.push(Some(ClearValue::Depth(1.0)));
        }
        Ok((framebuffer, clears, Arc::clone(frame)))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vulkano::command_buffer::{RenderPassBeginInfo, SubpassBeginInfo, SubpassEndInfo};
    use vulkano::format::Format;
    use vulkano::image::view::ImageView;
    use vulkano::image::{Image, ImageCreateInfo, ImageUsage, SampleCount};
    use vulkano::memory::allocator::AllocationCreateInfo;

    use super::WindowAa;
    use crate::antialias::{AntiAlias, MsaaLevel, subpass_samples};
    use crate::compose::{WorldParts, first_subpass, scene_render_pass};
    use crate::gpu_tests::device_or_skip;
    use crate::light::{LightRig, rig_uniform};
    use crate::scene::{DepthAttachment, types::SceneCamera};

    /// As `compose::tests`: the window's first accepted format.
    const COLOUR: Format = Format::B8G8R8A8_UNORM;

    /// The window under FXAA and 4x: the UI pass after the world is render
    /// pass compatible with the window pass (the UI's and the 3D viewports'
    /// pipelines are built against that one and draw in this one), the
    /// world's passes build against the world subpass at its count, and the
    /// FXAA pass builds in the UI pass. Fails when `WindowAa::new`'s UI pass
    /// has another colour format (or 4 samples).
    #[test]
    fn the_window_passes_under_anti_aliasing_fit_together() {
        let Some(device) = device_or_skip("the window anti-aliasing passes") else {
            return;
        };
        let depth = DepthAttachment::new(&device)
            .expect("a depth format")
            .format();
        let window = scene_render_pass(&device, COLOUR, depth).expect("the window pass");
        let setup = world_setup();
        for (mode, samples) in [
            (AntiAlias::Fxaa, SampleCount::Sample1),
            (AntiAlias::Msaa(MsaaLevel::X4), SampleCount::Sample4),
        ] {
            let aa = WindowAa::new(&device, [COLOUR, depth], mode).expect("the passes build");
            assert!(
                aa.ui_pass.is_compatible_with(&window),
                "{mode:?}: the UI pass must take the window pass's pipelines"
            );
            // The UI resumes there after the frame before it is copied out.
            assert!(
                aa.one_twin_pass.is_compatible_with(&window),
                "{mode:?}: the one-sample twin must take the window pass's pipelines"
            );
            let world = first_subpass(&aa.world_pass(&window)).expect("subpass 0");
            assert_eq!(subpass_samples(&world), samples, "{mode:?}");
            let parts = WorldParts::new(&device, &world, [COLOUR, depth], &setup)
                .expect("the world builds at its count");
            assert_eq!(
                parts.oit.is_some(),
                crate::oit::supported(&device, samples),
                "{mode:?}: the OIT pair at every sample count"
            );
            crate::fxaa::FxaaPass::new(&device, &first_subpass(&aa.ui_pass).expect("subpass 0"))
                .expect("the FXAA pass builds in the UI pass");
        }
    }

    /// Without a finish the world draws straight into the frame and nothing
    /// is allocated or built. With one it draws into its own image, and the
    /// UI pass opens on the finished frame, under FXAA too. Off again, its
    /// pass is gone, and the camera prepass with it.
    ///
    /// Fails when `graded` is always true or ignores `self.finish`, or the pass
    /// is kept.
    #[test]
    fn finish_off_takes_no_own_image() {
        let Some(device) = device_or_skip("the window's finish") else {
            return;
        };
        let (window, frame, depth, depth_format) = window_targets(&device);
        let image = |format, usage| image_of(&device, [8, 8], (format, usage));
        let half = crate::day_finish::DayFinish {
            sharpen: 0.0,
            grade: Some([0.5, 0.0, 0.0, 0.0]),
            paint: None,
            air: None,
            glow: 0.0,
            light: 0.0,
        };
        let glow = crate::day_finish::DayFinish {
            grade: None,
            glow: 0.8,
            ..half
        };
        for mode in [AntiAlias::None, AntiAlias::Fxaa] {
            let mut aa =
                WindowAa::new(&device, [COLOUR, depth_format], mode).expect("the passes build");
            let view = image(COLOUR, ImageUsage::SAMPLED);
            let prepass = Arc::downgrade(view.image());
            let mut drawn = Some(crate::render_scale::FinishDepth {
                view,
                cloth: None,
                sampler: crate::texture::linear_clamped_sampler(&device).expect("a sampler"),
                size: [8.0; 2],
                seen: crate::day_finish::air::AirView {
                    camera: crate::terrain::pass::CameraRelative::folded([[0.0; 4]; 4]),
                    map_fog: [[0.0; 4]; 2],
                    air_fog: None,
                },
            });
            let mut centre = |finish: Option<crate::day_finish::DayFinish>| {
                aa.finish = finish;
                aa.finish_inputs.depth = finish.and_then(|_| drawn.take());
                let (own, pixel) =
                    empty_world(&mut aa, (&device, &window), (&frame, &depth), CLEAR);
                (own, pixel, aa.finish_pass.is_some())
            };
            let (own, pixel, built) = centre(None);
            assert_eq!(own, mode == AntiAlias::Fxaa, "{mode:?}: off");
            assert!(!built, "{mode:?}: off");
            assert_eq!(pixel, [204, 204, 102, 255], "{mode:?}: off, as drawn");
            let (own, pixel, built) = centre(Some(half));
            assert!(own && built, "{mode:?}: on");
            assert_eq!(pixel, [102, 102, 51, 255], "{mode:?}: half the exposure");
            assert!(prepass.upgrade().is_some(), "{mode:?}: it is read");
            let (own, pixel, built) = centre(Some(glow));
            assert!(own && built, "{mode:?}: the glow alone");
            assert_eq!(pixel, [204, 204, 102, 255], "{mode:?}: nothing glows");
            let (own, _, built) = centre(None);
            assert!(!own || mode == AntiAlias::Fxaa, "off again");
            assert!(!built && prepass.upgrade().is_none(), "{mode:?}: let go");
        }
    }

    /// **The window lays the bars over the finished frame** by their own
    /// alpha, once, under FXAA too: the next frame without any shows none.
    ///
    /// Fails when `begin_ui` leaves them out or does not take them.
    #[test]
    fn the_window_lays_the_bars_over_the_finish() {
        use vulkano::command_buffer::{ClearAttachment, ClearRect};
        let Some(device) = device_or_skip("the window's bars") else {
            return;
        };
        let (window, frame, depth, depth_format) = window_targets(&device);
        for mode in [AntiAlias::None, AntiAlias::Fxaa] {
            let mut aa =
                WindowAa::new(&device, [COLOUR, depth_format], mode).expect("the passes build");
            aa.finish = Some(crate::day_finish::DayFinish {
                sharpen: 0.0,
                grade: Some([0.5, 0.0, 0.0, 0.0]),
                paint: None,
                air: None,
                glow: 0.0,
                light: 0.0,
            });
            let lay = |aa: &mut WindowAa, builder: &mut super::Builder, world: [&Arc<_>; 2]| {
                assert!(aa.finishes(), "{mode:?}");
                let layer =
                    crate::marker_layer::MarkerLayer::new(&device, world, None).expect("a layer");
                // Red, half covered: its colour times its alpha.
                let bar = ClearAttachment::Color {
                    color_attachment: 0,
                    clear_value: [0.5, 0.0, 0.0, 0.5].into(),
                };
                let whole = ClearRect {
                    offset: [0, 0],
                    extent: [8, 8],
                    array_layers: 0..1,
                };
                let view = layer
                    .record(builder, [[0; 2], [8; 2]], |builder| {
                        builder
                            .clear_attachments(vec![bar].into(), vec![whole].into())
                            .expect("the bar");
                        Ok(())
                    })
                    .expect("the bars' picture");
                aa.markers = Some(crate::marker_layer::LaidMarkers {
                    view,
                    area: [[0; 2], [8; 2]],
                    shade: 1.0,
                });
            };
            let at = ((&device, &window), (&frame, &depth));
            let (_, laid) = empty_world_with(&mut aa, at.0, at.1, CLEAR, lay);
            // Blue, green, red: half the finished frame, half the red.
            for (got, want) in laid.into_iter().zip([51, 51, 153, 255]) {
                assert!(got.abs_diff(want) <= 1, "{mode:?}: {laid:?}");
            }
            let (_, next) = empty_world(&mut aa, at.0, at.1, CLEAR);
            assert_eq!(next, [102, 102, 51, 255], "{mode:?}: none in the next");
        }
    }

    /// A renderer handed to the next screen draws none of what the last map
    /// set: not its death tint, its finish, its motion blur or its
    /// distortion. The next map's first blurred frame has nothing of the
    /// last map's picture in it either.
    ///
    /// Fails when `clear_map_settings` leaves out any of the four, or a frame
    /// without its own image does not `rest` the blur.
    #[test]
    fn a_hand_over_leaves_nothing_of_the_last_map_s_picture() {
        let Some(device) = device_or_skip("the window's leftover settings") else {
            return;
        };
        let (window, frame, depth, depth_format) = window_targets(&device);
        let drawn =
            |aa: &mut WindowAa, clear| empty_world(aa, (&device, &window), (&frame, &depth), clear);
        let blur = Some(crate::post::PostMotionBlur {
            amount: 0.5,
            zoom: 1.0,
        });
        for mode in [AntiAlias::None, AntiAlias::Fxaa] {
            let mut aa =
                WindowAa::new(&device, [COLOUR, depth_format], mode).expect("the passes build");
            aa.motion_blur = blur;
            aa.distort = Some(crate::post::PostDistort {
                amount: 0.03,
                frequency: 1.0,
                phase: 0.0,
            });
            aa.desat = Some(crate::post::PostTint {
                saturation: 0.0,
                colour: [0.0; 4],
            });
            aa.finish = Some(crate::day_finish::DayFinish {
                sharpen: 0.0,
                grade: Some([0.5, 0.0, 0.0, 0.0]),
                paint: None,
                air: None,
                glow: 0.0,
                light: 0.0,
            });
            let (own, pixel) = drawn(&mut aa, CLEAR);
            assert!(own, "{mode:?}: the map's settings are drawn");
            assert_ne!(pixel, CLEARED, "{mode:?}: and seen");

            aa.clear_map_settings();
            let (own, pixel) = drawn(&mut aa, CLEAR);
            assert_eq!(own, mode == AntiAlias::Fxaa, "{mode:?}: handed over");
            assert_eq!(pixel, CLEARED, "{mode:?}: the next screen as drawn");

            aa.motion_blur = blur;
            let (_, pixel) = drawn(&mut aa, [0.0, 0.0, 0.0, 1.0]);
            assert_eq!(pixel, [0, 0, 0, 255], "{mode:?}: the next map's blur");
        }
    }

    /// **What a load prepares, no frame builds**: the FXAA and the finish of
    /// a window asked at load come from the worker, and the first frame builds
    /// neither; unasked, it builds both, by name. The worker's third is that of
    /// the bars, of which these frames have none. A finish that goes and comes
    /// back builds nothing.
    ///
    /// Fails when `prepare_post` asks for nothing, or the finish's pipeline is
    /// dropped with its pass.
    #[test]
    fn the_first_frame_builds_no_pipeline_a_load_prepared() {
        for prepared in [true, false] {
            let Some(device) = device_or_skip("the pipelines before the interface") else {
                return;
            };
            let (window, frame, depth, depth_format) = window_targets(&device);
            let mut aa = WindowAa::new(&device, [COLOUR, depth_format], AntiAlias::Fxaa)
                .expect("the passes build");
            let began = std::time::Instant::now();
            if prepared {
                aa.prepare_post(&device, true).expect("asked");
                while device.pipeline_stats().in_background < 3 {
                    assert!(began.elapsed().as_secs() < 60, "the worker built nothing");
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            let finish = Some(crate::day_finish::DayFinish {
                sharpen: 0.0,
                grade: Some([0.5, 0.0, 0.0, 0.0]),
                paint: None,
                air: None,
                glow: 0.0,
                light: 0.0,
            });
            for finish in [finish, None, finish] {
                aa.finish = finish;
                empty_world(&mut aa, (&device, &window), (&frame, &depth), CLEAR);
            }
            let stats = device.pipeline_stats();
            let built = (stats.in_background, stats.in_record, stats.last_in_record);
            let wanted = if prepared {
                (3, 0, "")
            } else {
                (0, 2, "Day and Night finish")
            };
            assert_eq!(built, wanted, "prepared: {prepared}");
        }
    }

    /// What these worlds are framed by.
    fn world_setup() -> (SceneCamera, LightRig) {
        (
            SceneCamera {
                up: [0.0, 0.0, -1.0],
                axis: [0.0, -1.0, 0.0],
                fov_y_radians: std::f32::consts::FRAC_PI_6,
            },
            rig_uniform(),
        )
    }

    /// The window pass, an 8x8 frame and depth image for it, and the depth
    /// format.
    fn window_targets(
        device: &crate::device::RenderDevice,
    ) -> (
        Arc<super::RenderPass>,
        Arc<ImageView>,
        Arc<ImageView>,
        Format,
    ) {
        let depth_format = DepthAttachment::new(device)
            .expect("a depth format")
            .format();
        let window = scene_render_pass(device, COLOUR, depth_format).expect("the window pass");
        let frame = image_of(
            device,
            [8, 8],
            (
                COLOUR,
                ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC,
            ),
        );
        let depth = image_of(
            device,
            [8, 8],
            (depth_format, ImageUsage::DEPTH_STENCIL_ATTACHMENT),
        );
        (window, frame, depth, depth_format)
    }

    /// The clear colour of [`empty_world`]'s frames, and its texel.
    const CLEAR: [f32; 4] = [0.4, 0.8, 0.8, 1.0];
    const CLEARED: [u8; 4] = [204, 204, 102, 255];

    /// One frame of `aa` with an empty world cleared to `clear`: whether the
    /// world drew into its own image, and the frame's texel (4, 4).
    fn empty_world(
        aa: &mut WindowAa,
        (device, window): (&crate::device::RenderDevice, &Arc<super::RenderPass>),
        (frame, depth): (&Arc<ImageView>, &Arc<ImageView>),
        clear: [f32; 4],
    ) -> (bool, [u8; 4]) {
        empty_world_with(aa, (device, window), (frame, depth), clear, |_, _, _| {})
    }

    /// [`empty_world`], with what `lay` records between the world and the
    /// interface, given the world's colour and depth attachments.
    fn empty_world_with(
        aa: &mut WindowAa,
        (device, window): (&crate::device::RenderDevice, &Arc<super::RenderPass>),
        (frame, depth): (&Arc<ImageView>, &Arc<ImageView>),
        clear: [f32; 4],
        lay: impl FnOnce(&mut WindowAa, &mut super::Builder, [&Arc<ImageView>; 2]),
    ) -> (bool, [u8; 4]) {
        let extent = [8, 8];
        let (framebuffer, clears, colour) = aa
            .world_framebuffer(
                (device, window),
                (frame, Some(depth)),
                [extent, extent],
                (clear, [false, false]),
            )
            .expect("the world's framebuffer");
        let own = !Arc::ptr_eq(&colour, frame);
        let mut builder = vulkano::command_buffer::AutoCommandBufferBuilder::primary(
            device.command_buffer_allocator(),
            device.queue().queue_family_index(),
            vulkano::command_buffer::CommandBufferUsage::OneTimeSubmit,
        )
        .expect("a command buffer");
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: clears,
                    ..RenderPassBeginInfo::framebuffer(framebuffer)
                },
                SubpassBeginInfo::default(),
            )
            .expect("the world pass");
        if aa.splits() {
            builder
                .end_render_pass(SubpassEndInfo::default())
                .expect("the world pass ends");
            lay(aa, &mut builder, [&colour, depth]);
            aa.begin_ui((device, &mut builder), (frame, depth, &colour), extent)
                .expect("the UI pass begins");
        }
        builder
            .end_render_pass(SubpassEndInfo::default())
            .expect("the last pass ends");
        (own, read_centre(device, builder, frame))
    }

    /// A new image of `width` by `height` pixels.
    fn image_of(
        device: &crate::device::RenderDevice,
        [width, height]: [u32; 2],
        (format, usage): (vulkano::format::Format, ImageUsage),
    ) -> Arc<ImageView> {
        let image = Image::new(
            device.memory_allocator(),
            ImageCreateInfo {
                format,
                extent: [width, height, 1],
                usage,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .expect("an image");
        ImageView::new_default(image).expect("a view")
    }

    /// Submits `builder` and reads `frame`'s texel (4, 4).
    fn read_centre(
        device: &crate::device::RenderDevice,
        mut builder: super::Builder,
        frame: &Arc<ImageView>,
    ) -> [u8; 4] {
        use vulkano::command_buffer::CopyImageToBufferInfo;

        use vulkano::sync::GpuFuture as _;
        let read =
            crate::host_buffer::read_back::<u8>(device.memory_allocator(), 8 * 8 * 4, "a buffer")
                .expect("a buffer");
        builder
            .copy_image_to_buffer(CopyImageToBufferInfo::image_buffer(
                Arc::clone(frame.image()),
                read.clone(),
            ))
            .expect("the copy");
        vulkano::sync::now(Arc::clone(device.device()))
            .then_execute(
                Arc::clone(device.queue()),
                builder.build().expect("the commands"),
            )
            .expect("the submission")
            .then_signal_fence_and_flush()
            .expect("the fence")
            .wait(None)
            .expect("the frame");
        let bytes = read.read().expect("the bytes");
        bytes
            .as_chunks::<4>()
            .0
            .get(4 * 8 + 4)
            .copied()
            .unwrap_or_default()
    }

    /// A mode whose passes cannot be built is not taken: the old mode, its
    /// sample count and its request stay, so the next request retries
    /// instead of every frame asking for an MSAA target that was never made.
    #[test]
    fn a_mode_whose_passes_fail_is_not_taken() {
        let Some(device) = device_or_skip("a failed anti-aliasing change") else {
            return;
        };
        let depth = DepthAttachment::new(&device)
            .expect("a depth format")
            .format();
        let mut aa =
            WindowAa::new(&device, [COLOUR, depth], AntiAlias::None).expect("the passes build");
        let msaa = AntiAlias::Msaa(MsaaLevel::X4);
        if crate::antialias::samples_for(&device, msaa) == SampleCount::Sample1 {
            // No multisampling on this device: nothing to fail.
            return;
        }
        // No render pass takes an undefined colour format.
        aa.formats[0] = Format::UNDEFINED;
        assert!(aa.set_mode(&device, msaa).is_err());
        assert_eq!(aa.mode(), AntiAlias::None);
        assert_eq!(aa.requested, AntiAlias::None);
        assert_eq!(aa.samples(), SampleCount::Sample1);
    }

    /// At every
    /// row of the window, and after a row change, each render pass the
    /// world's pipelines draw in -- the world pass and the water
    /// reflection's pair -- is compatible with the world pass, so the
    /// terrain's, the sky's and the props' pipelines record in all of them
    /// (`VUID-vkCmdDrawIndexed-renderPass-02684`: the window's MSAA pass
    /// resolves its depth for the pick, the reflection's did not, and
    /// vulkano counts attachments). Fails at 2x when `water::reflect::passes`
    /// takes `false` for the reflection's `resolve_depth`.
    #[test]
    fn every_pass_the_world_draws_in_fits_the_world_pass_at_each_row() {
        let Some(device) = device_or_skip("the window's world passes at each row") else {
            return;
        };
        let depth = DepthAttachment::new(&device)
            .expect("a depth format")
            .format();
        let window = scene_render_pass(&device, COLOUR, depth).expect("the window pass");
        let setup = world_setup();
        let rows = [
            AntiAlias::None,
            AntiAlias::Fxaa,
            AntiAlias::Msaa(MsaaLevel::X2),
            AntiAlias::Msaa(MsaaLevel::X4),
            AntiAlias::Msaa(MsaaLevel::X8),
        ];
        let fits = |aa: &WindowAa, parts: &WorldParts, what: &str| {
            let world = aa.world_pass(&window);
            for pass in parts.water_reflect.passes() {
                assert!(
                    pass.is_compatible_with(&world),
                    "{what}: the reflection pass must take the world's pipelines"
                );
            }
        };
        for mode in rows {
            let mut aa = WindowAa::new(&device, [COLOUR, depth], mode).expect("the passes build");
            let world = first_subpass(&aa.world_pass(&window)).expect("subpass 0");
            let mut parts = WorldParts::new(&device, &world, [COLOUR, depth], &setup)
                .expect("the world builds");
            fits(&aa, &parts, &format!("{mode:?}"));
            // The row changes to every other one mid-run (`apply_anti_alias`).
            for next in rows {
                if aa.set_mode(&device, next).expect("the new pass builds") {
                    let subpass = first_subpass(&aa.world_pass(&window)).expect("subpass 0");
                    parts
                        .water_reflect
                        .set_subpass(&subpass)
                        .expect("the reflection rebuilds");
                }
                fits(&aa, &parts, &format!("{mode:?} -> {next:?}"));
            }
        }
    }
}
