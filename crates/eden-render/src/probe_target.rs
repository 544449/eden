//! The environment probe's cube and its face recording: terrain and opaque props.
//!
//! **OURS** (see [`crate::env_probe`] for
//! the faces, the placement and the schedule). Off unless [`PROBE_SWITCH`] is
//! `1` (the Options row "Reflection probe (Eden)"). **Off is nothing at all**:
//! [`record_frame`] drops the cube and records no pass, so the frame is the
//! frame without the probe.
//!
//! # What a frame does while on
//!
//! [`Schedule::plan`] picks the faces (all five drawn faces on the first
//! capture or a teleport, one at a time once the probe has moved, one every
//! `idle_frames` standing still; never +Z, the game's down, whose layer is cleared
//! "uncovered" once). Each face is one render pass into one layer of an `RGBA8`
//! cube (the scene's own 8-bit colour format, 256 a face): the terrain from the face camera (camera-relative, at the
//! probe's eye), then the opaque props through the face's own spare
//! ([`crate::Scene::record_probe_face`]), as the water reflection records them
//! (`crate::water::reflect`). The faces' pass has the world pass's sample
//! count, resolving into the layer, so the world's pipelines draw in it. The
//! sun shadow and the terrain environment are the frame's. After the last
//! face, the mips are rebuilt by blits (`crate::texture::record_mip_chain`).
//!
//! # Two cubes: the capture and the shown (OURS)
//!
//! The faces render into the capture cube; the consumers sample the shown
//! cube, an `RGBA8` cube of the capture's level-1 size, with its own mips.
//! Each frame a face is fading ([`crate::env_probe::Fade`]), `probe_fade.comp`
//! moves the shown faces toward the capture's level 1 by their weights and
//! the shown mips are rebuilt; a settled frame does neither. A full capture
//! (first, map load, teleport) replaces the shown faces at once. Settled, the
//! shown cube holds the capture's levels 1 and below, which is what the
//! consumers sampled before (for the mips: the same texels through the same
//! blits; level 0 is exact by the fade's last weight, 1). Mid-fade each step
//! rounds to 8 bits, so a texel strays a few levels off the straight line
//! (measured at most 7.5 of a 255 step) and still lands exactly. A face written
//! straight into the sampled cube shows every refresh as a step.
//!
//! # No sky in the faces: a coverage mask
//!
//! A face is cleared to transparent black and the sky is not drawn, so its
//! alpha is coverage: 1 where the terrain (`terrain.frag` writes 1) or an
//! opaque prop drew (its material alpha, at least its alpha-test threshold), 0
//! where nothing did. The colour is premultiplied by construction (the
//! uncovered texels are black), and the blit mips average both, so a blurred
//! level carries fractional coverage at silhouettes. The consumer composites
//! `colour + (1 − α) · sky` with the live analytic sky, so the reflected sky
//! follows the weather and the time however rarely a face is refreshed:
//! geometry in the probe, live sky at lookup.
//!
//! # The anchor
//!
//! The scene pose's target: the map explorer's orbit focus. Assumed: the live
//! client's camera looks at the controlled character, so its target is the
//! character too; no separate agent position is read here.
//!
//! # A new schedule on a map load or a target rebuild
//!
//! The hosts drop the probe on a map load
//! ([`crate::offscreen_map::OffscreenMap::load_terrain`] and the window's). A
//! change of format, sample count or size rebuilds it. Either way the next
//! frame is a first capture.
//!
//! # The log
//!
//! With `RUST_LOG=eden_render::probe_target=info`: each full capture's draws
//! per face, and the faces drawn every 60 frames.
//!
//! # The side faces are not upright as stored, and that is correct
//!
//! The cube is world-space in the game's −Z-up world with D3D's face table, which
//! assumes a Y-up world. So only ±Y have world up along the image's vertical
//! (+Y at its top, −Y at its bottom); ±X have it along the horizontal (+X at
//! its right, −X at its left: right = up × forward). That is the layout
//! `textureLod(samplerCube, dir)` reads for a world `dir` (proven against the
//! Vulkan table in [`crate::env_probe`]); turning a face to look upright
//! would break the sampling.
//!
//! The pass structure follows `water::reflect`'s.

use std::sync::Arc;

use vulkano::{
    command_buffer::{
        AutoCommandBufferBuilder, ClearColorImageInfo, PrimaryAutoCommandBuffer,
        RenderPassBeginInfo, SubpassBeginInfo, SubpassContents, SubpassEndInfo,
    },
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::{ClearColorValue, ClearValue, Format, FormatFeatures},
    image::{
        Image, ImageAspects, ImageCreateFlags, ImageCreateInfo, ImageSubresourceRange, ImageType,
        ImageUsage, SampleCount,
        sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo},
        view::{ImageView, ImageViewCreateInfo, ImageViewType},
    },
    memory::allocator::AllocationCreateInfo,
    pipeline::{
        ComputePipeline, Pipeline, PipelineBindPoint, PipelineShaderStageCreateInfo,
        compute::ComputePipelineCreateInfo,
    },
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
};

use crate::{
    ScenePose,
    device::RenderDevice,
    env_probe::{
        CubeFace, DEFAULT_IDLE_FRAMES, DRAWN_FACES, FACE_COUNT, Fade, PROBE_FADE_SECONDS,
        PROBE_FAR, SKIPPED_FACE, Schedule, face_camera,
    },
    error::RenderError,
    light::TerrainEnv,
    terrain::pass::{CameraRelative, TerrainScene},
};

/// `EDEN_PROBE=1` turns the probe on (the Options row
/// `EdenReflectionProbe`); anything else, or unset, is off.
pub(crate) const PROBE_SWITCH: &str = "EDEN_PROBE";

/// A face's side.
const SIZE: u32 = 256;
/// The faces' clear: transparent black, so alpha is coverage (module docs).
const CLEAR: [f32; 4] = [0.0; 4];
/// The shown cube's format: storage, blits and linear filtering are all
/// required of it by Vulkan, whatever the capture's (the scene's) format.
const SHOWN_FORMAT: Format = Format::R8G8B8A8_UNORM;
/// `probe_fade.comp`'s workgroup side.
const FADE_GROUP: u32 = 8;
/// How many frames the info log sums the faces drawn over.
const LOG_FRAMES: u32 = 60;

/// Whether the probe is on ([`PROBE_SWITCH`]).
#[must_use]
pub(crate) fn enabled() -> bool {
    crate::switches::var(PROBE_SWITCH).is_some_and(|v| v.trim() == "1")
}

/// What the faces draw this frame.
pub(crate) struct ProbeScene<'a> {
    /// The terrain with the frame's options and environment.
    pub(crate) terrain: Option<(&'a TerrainScene, [f32; 4], TerrainEnv)>,
    /// The scene pose: its target is the anchor.
    pub(crate) pose: Option<ScenePose>,
    /// The scene whose opaque props the faces draw
    /// ([`crate::Scene::record_probe_face`]); `None` draws none.
    pub(crate) props: Option<&'a mut crate::Scene>,
}

impl<'a> ProbeScene<'a> {
    /// The faces' scene.
    pub(crate) fn new(
        terrain: Option<(&'a TerrainScene, [f32; 4], TerrainEnv)>,
        pose: Option<ScenePose>,
        props: Option<&'a mut crate::Scene>,
    ) -> Self {
        Self {
            terrain,
            pose,
            props,
        }
    }
}

/// What the cube and its pass are built for; a change rebuilds them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shape {
    colour: Format,
    depth: Format,
    samples: SampleCount,
    size: u32,
}

/// The cube, the faces' framebuffers and the refresh schedule.
pub(crate) struct EnvProbe {
    shape: Shape,
    image: Arc<Image>,
    /// One per face, in layer order, under the seeding pass (colour and
    /// depth cleared and stored).
    framebuffers: Vec<Arc<Framebuffer>>,
    /// The same attachments under the LOAD twin, where the props' untracked
    /// runs resume ([`crate::untracked::TwinPhase`]).
    twins: Vec<Arc<Framebuffer>>,
    /// Under MSAA, each face's resolve of the shared
    /// samples into its layer (empty at one sample).
    resolves: Vec<crate::untracked::SampleResolve>,
    twin: Subpass,
    /// Whether the levels below 0 exist and are rebuilt by blits.
    mips: bool,
    /// The cube the consumers sample and its fade pass (module
    /// docs). `None` without mips (nothing is bound).
    shown: Option<Shown>,
    schedule: Schedule,
    /// Each face's fade toward its latest capture.
    fade: Fade,
    /// When the last frame was recorded: the fade's clock.
    last: Option<std::time::Instant>,
    /// One level of the six faces, its side and format, copied for a test
    /// to read (`tests.rs`).
    #[cfg(test)]
    readback: Option<(vulkano::buffer::Subbuffer<[u8]>, u32, Format)>,
    /// Frames recorded since the probe was made (the log); 0:
    /// [`SKIPPED_FACE`]'s layer is not cleared yet.
    frames: u32,
    /// Faces drawn in the current [`LOG_FRAMES`] window.
    window_faces: usize,
}

/// The shown cube (module docs): what the consumers sample, faded
/// toward the capture's level 1 by `probe_fade.comp`.
struct Shown {
    image: Arc<Image>,
    /// The bound view: a cube over all its levels. Its level 0 is the capture's
    /// level 1 (the mip skip), so the levels the consumers read are the ones
    /// they read before the fade, and the faces, rendering into the capture
    /// cube, can never sample what they render.
    view: Arc<ImageView>,
    pipeline: Arc<ComputePipeline>,
    /// The capture's level 1 (sampled) and the shown level 0 (storage).
    set: Arc<DescriptorSet>,
}

impl Shown {
    /// The shown cube for `capture` (whose `mip_levels` exceed 1), its views,
    /// the fade pipeline and its set.
    #[allow(clippy::too_many_lines, reason = "`new`'s steps in order, each named")]
    fn new(device: &RenderDevice, capture: &Arc<Image>) -> Result<Self, RenderError> {
        let [side, _, _] = capture.extent();
        let side = (side >> 1).max(1);
        let layers = u32::try_from(FACE_COUNT).unwrap_or(6);
        let mip_levels = capture.mip_levels().saturating_sub(1).max(1);
        // TRANSFER_SRC/DST: the mip blits, the skipped face's clear and the
        // test's readback.
        let image = Image::new(
            device.memory_allocator(),
            ImageCreateInfo {
                flags: ImageCreateFlags::CUBE_COMPATIBLE,
                image_type: ImageType::Dim2d,
                format: SHOWN_FORMAT,
                extent: [side, side, 1],
                array_layers: layers,
                mip_levels,
                usage: ImageUsage::SAMPLED
                    | ImageUsage::STORAGE
                    | ImageUsage::TRANSFER_SRC
                    | ImageUsage::TRANSFER_DST,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .map_err(RenderError::vulkan("allocate the env probe's shown cube"))?;
        let view_of = |image: &Arc<Image>, view_type, mips: std::ops::Range<u32>, what| {
            ImageView::new(
                Arc::clone(image),
                ImageViewCreateInfo {
                    view_type,
                    subresource_range: ImageSubresourceRange {
                        aspects: ImageAspects::COLOR,
                        mip_levels: mips,
                        array_layers: 0..layers,
                    },
                    ..ImageViewCreateInfo::from_image(image)
                },
            )
            .map_err(RenderError::vulkan(what))
        };
        let view = view_of(
            &image,
            ImageViewType::Cube,
            0..mip_levels,
            "create the env probe cube view",
        )?;
        let target = view_of(
            &image,
            ImageViewType::Dim2dArray,
            0..1,
            "create the env probe fade target",
        )?;
        let source = view_of(
            capture,
            ImageViewType::Dim2dArray,
            1..2,
            "create the env probe fade source",
        )?;
        let vk = device.device();
        let stage =
            PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "probe_fade.comp")?);
        let layout = crate::pipeline_util::derived_layout(
            vk,
            std::slice::from_ref(&stage),
            [
                "derive the env probe fade layout",
                "create the env probe fade layout",
            ],
        )?;
        let pipeline = ComputePipeline::new(
            Arc::clone(vk),
            crate::pipeline_cache::of(vk),
            ComputePipelineCreateInfo::stage_layout(stage, layout),
        )
        .map_err(RenderError::vulkan("create the env probe fade pipeline"))?;
        // `texelFetch` only: no filtering is ever applied.
        let sampler = Sampler::new(
            Arc::clone(vk),
            SamplerCreateInfo {
                mag_filter: Filter::Nearest,
                min_filter: Filter::Nearest,
                address_mode: [SamplerAddressMode::ClampToEdge; 3],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the env probe fade sampler"))?;
        let set_layout = pipeline
            .layout()
            .set_layouts()
            .first()
            .ok_or(RenderError::Vulkan {
                context: "take the env probe fade set layout",
                source: "probe_fade.comp declares no set 0".into(),
            })?;
        let set = DescriptorSet::new(
            device.descriptor_set_allocator(),
            Arc::clone(set_layout),
            [
                WriteDescriptorSet::image_view_sampler(0, source, sampler),
                WriteDescriptorSet::image_view(1, target),
            ],
            [],
        )
        .map_err(RenderError::vulkan("create the env probe fade set"))?;
        Ok(Self {
            image,
            view,
            pipeline,
            set,
        })
    }
}

impl std::fmt::Debug for EnvProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnvProbe")
            .field("shape", &self.shape)
            .field("mips", &self.mips)
            .finish_non_exhaustive()
    }
}

/// Records this frame's faces before the scene pass, or drops the probe
/// while it is off (and the scene's face spares with it). `world` is the
/// subpass the world's pipelines are built for. Returns how many faces were
/// drawn.
///
/// # Errors
///
/// [`RenderError::Vulkan`] for an allocation or recording failure, and
/// whatever the terrain's and the props' own draws return.
pub(crate) fn record_frame(
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    slot: &mut Option<EnvProbe>,
    (device, world): (&RenderDevice, &Subpass),
    scene: &mut ProbeScene<'_>,
    gpu: Option<&crate::gpu_timing::GpuTimer>,
) -> Result<usize, RenderError> {
    if !enabled() {
        *slot = None;
        if let Some(props) = scene.props.as_deref_mut() {
            props.drop_probe_spares();
        }
        return Ok(0);
    }
    let (Some(pose), Some((colour, depth))) = (scene.pose, formats(world)) else {
        return Ok(0);
    };
    let shape = Shape {
        colour,
        depth,
        samples: crate::antialias::subpass_samples(world),
        size: SIZE,
    };
    if slot.as_ref().is_none_or(|probe| probe.shape != shape) {
        *slot = Some(EnvProbe::new(device, shape)?);
    }
    let Some(probe) = slot.as_mut() else {
        return Ok(0);
    };
    let (drawn, prop_draws) = probe.record(builder, scene, pose)?;
    if drawn == DRAWN_FACES {
        tracing::info!(draws = ?prop_draws, "env probe: full capture, prop draws per face");
    }
    probe.window_faces = probe.window_faces.saturating_add(drawn);
    if probe.frames.is_multiple_of(LOG_FRAMES) {
        tracing::info!(
            faces = probe.window_faces,
            frames = LOG_FRAMES,
            "env probe: faces drawn"
        );
        probe.window_faces = 0;
    }
    let label = match drawn {
        0 => None,
        1 => Some("env probe: 1 face"),
        DRAWN_FACES => Some("env probe: 5 faces"),
        _ => Some("env probe: 2-5 faces"),
    };
    if let Some(label) = label {
        crate::gpu_timing::stamp(gpu, builder, label)?;
    }
    // The fade's clock: the wall clock.
    let now = std::time::Instant::now();
    let dt = probe
        .last
        .map_or(0.0, |last| now.duration_since(last).as_secs_f32());
    probe.last = Some(now);
    if probe.record_fade(builder, dt)? {
        crate::gpu_timing::stamp(gpu, builder, "env probe: fade")?;
    }
    Ok(drawn)
}

impl EnvProbe {
    #[allow(clippy::too_many_lines, reason = "`new`'s steps in order, each named")]
    fn new(device: &RenderDevice, shape: Shape) -> Result<Self, RenderError> {
        let Shape {
            colour,
            depth,
            samples,
            size,
        } = shape;
        // Its sets' pools go with it (`with_own_descriptor_sets`): made again
        // for every map.
        let device = &device.with_own_descriptor_sets();
        let mips = device
            .device()
            .physical_device()
            .format_properties(colour)
            .is_ok_and(|p| {
                p.optimal_tiling_features.contains(
                    FormatFeatures::BLIT_SRC
                        | FormatFeatures::BLIT_DST
                        | FormatFeatures::SAMPLED_IMAGE_FILTER_LINEAR,
                )
            })
            && device
                .device()
                .physical_device()
                .format_properties(SHOWN_FORMAT)
                .is_ok_and(|p| {
                    p.optimal_tiling_features.contains(
                        FormatFeatures::STORAGE_IMAGE
                            | FormatFeatures::BLIT_SRC
                            | FormatFeatures::BLIT_DST
                            | FormatFeatures::SAMPLED_IMAGE_FILTER_LINEAR,
                    )
                });
        let mip_levels = if mips {
            size.ilog2().saturating_add(1)
        } else {
            1
        };
        tracing::info!(?shape, mips, mip_levels, "env probe: made");
        // TRANSFER_DST: the blits, and the skipped face's clear.
        let usage = ImageUsage::COLOR_ATTACHMENT
            | ImageUsage::SAMPLED
            | ImageUsage::TRANSFER_SRC
            | ImageUsage::TRANSFER_DST;
        let image = Image::new(
            device.memory_allocator(),
            ImageCreateInfo {
                flags: ImageCreateFlags::CUBE_COMPATIBLE,
                image_type: ImageType::Dim2d,
                format: colour,
                extent: [size, size, 1],
                array_layers: u32::try_from(FACE_COUNT).unwrap_or(6),
                mip_levels,
                usage,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .map_err(RenderError::vulkan("allocate the env probe cube"))?;
        let attachment = |format, samples, usage, what| -> Result<Arc<ImageView>, RenderError> {
            let image = Image::new(
                device.memory_allocator(),
                ImageCreateInfo {
                    image_type: ImageType::Dim2d,
                    format,
                    extent: [size, size, 1],
                    samples,
                    usage,
                    ..Default::default()
                },
                AllocationCreateInfo::default(),
            )
            .map_err(RenderError::vulkan(what))?;
            ImageView::new_default(image).map_err(RenderError::vulkan(what))
        };
        let depth_view = attachment(
            depth,
            samples,
            ImageUsage::DEPTH_STENCIL_ATTACHMENT,
            "allocate the env probe depth",
        )?;
        let ([pass, _, twin_pass], resolve_pass) =
            crate::water::reflect::passes(device, (colour, depth), samples)?;
        let twin = Subpass::from(Arc::clone(&twin_pass), 0).ok_or(RenderError::Vulkan {
            context: "find the env probe twin subpass",
            source: "the twin pass has no first subpass".into(),
        })?;
        // Under MSAA: the N samples are shared by the faces, drawn one after
        // another, each resolved into its layer.
        let colour_samples = if samples == SampleCount::Sample1 {
            None
        } else {
            // Copyable: the colour's resolve by a copy.
            Some(attachment(
                colour,
                samples,
                ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC,
                "allocate the env probe samples",
            )?)
        };
        let mut framebuffers = Vec::with_capacity(FACE_COUNT);
        let mut twins = Vec::with_capacity(FACE_COUNT);
        let mut resolves = Vec::new();
        for face in CubeFace::ALL {
            let layer = face.layer();
            let view = ImageView::new(
                Arc::clone(&image),
                ImageViewCreateInfo {
                    view_type: ImageViewType::Dim2d,
                    subresource_range: ImageSubresourceRange {
                        aspects: ImageAspects::COLOR,
                        mip_levels: 0..1,
                        array_layers: layer..layer.saturating_add(1),
                    },
                    ..ImageViewCreateInfo::from_image(&image)
                },
            )
            .map_err(RenderError::vulkan("create an env probe face view"))?;
            let attachments = match colour_samples.as_ref() {
                None => vec![Arc::clone(&view), Arc::clone(&depth_view)],
                Some(colour_samples) => vec![Arc::clone(colour_samples), Arc::clone(&depth_view)],
            };
            let framebuffer = |pass: &Arc<RenderPass>, attachments: Vec<Arc<ImageView>>| {
                Framebuffer::new(
                    Arc::clone(pass),
                    FramebufferCreateInfo {
                        attachments,
                        ..Default::default()
                    },
                )
                .map_err(RenderError::vulkan("create an env probe face framebuffer"))
            };
            framebuffers.push(framebuffer(&pass, attachments.clone())?);
            twins.push(framebuffer(&twin_pass, attachments.clone())?);
            if let (Some(resolve_pass), Some(colour_samples)) =
                (resolve_pass.as_ref(), colour_samples.as_ref())
            {
                resolves.push(crate::untracked::SampleResolve::new(
                    resolve_pass,
                    [colour_samples, &depth_view],
                    &view,
                    None,
                )?);
            }
        }
        let shown = if mips && mip_levels > 1 {
            Some(Shown::new(device, &image)?)
        } else {
            None
        };
        Ok(Self {
            shape,
            image,
            shown,
            framebuffers,
            twins,
            resolves,
            twin,
            mips,
            schedule: Schedule::default(),
            fade: Fade::default(),
            last: None,
            #[cfg(test)]
            readback: None,
            frames: 0,
            window_faces: 0,
        })
    }

    /// Plans, draws and records this frame's faces, then rebuilds the mips.
    /// Returns the faces drawn and the prop draws of each.
    #[allow(
        clippy::too_many_lines,
        reason = "`record`'s steps in order, each named"
    )]
    fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        scene: &mut ProbeScene<'_>,
        pose: ScenePose,
    ) -> Result<(usize, [usize; FACE_COUNT]), RenderError> {
        // The down face is never drawn: its layer is "uncovered" once, at
        // every level, so a stray lookup falls to the live sky. The
        // shown cube is cleared whole (the first capture then snaps the drawn
        // faces into it), so no part of it is ever read uninitialised.
        if self.frames == 0 {
            let layer = SKIPPED_FACE.layer();
            builder
                .clear_color_image(ClearColorImageInfo {
                    clear_value: ClearColorValue::Float(CLEAR),
                    regions: [ImageSubresourceRange {
                        aspects: ImageAspects::COLOR,
                        mip_levels: 0..self.image.mip_levels(),
                        array_layers: layer..layer.saturating_add(1),
                    }]
                    .into(),
                    ..ClearColorImageInfo::image(Arc::clone(&self.image))
                })
                .map_err(RenderError::vulkan("clear the env probe's skipped face"))?;
            if let Some(shown) = self.shown.as_ref() {
                builder
                    .clear_color_image(ClearColorImageInfo {
                        clear_value: ClearColorValue::Float(CLEAR),
                        ..ClearColorImageInfo::image(Arc::clone(&shown.image))
                    })
                    .map_err(RenderError::vulkan("clear the env probe's shown cube"))?;
            }
        }
        self.frames = self.frames.saturating_add(1);
        // The map id is constant: a map load drops the probe (module docs).
        let plan = self.schedule.plan(0, pose.target, DEFAULT_IDLE_FRAMES);
        let extent = [self.shape.size; 2];
        let mut drawn = 0_usize;
        let mut per_face = [0_usize; FACE_COUNT];
        for face in plan.drawn() {
            let index = usize::try_from(face.layer()).unwrap_or(usize::MAX);
            let (Some(framebuffer), Some(twin)) =
                (self.framebuffers.get(index), self.twins.get(index))
            else {
                continue;
            };
            // The props draw in world space from the face camera at the eye.
            let camera =
                face_camera(face, plan.eye, PROBE_FAR).map_err(|_| RenderError::Vulkan {
                    context: "build an env probe face camera",
                    source: "the probe's eye gave no camera".into(),
                })?;
            // The face camera at the origin: the terrain draws camera-relative.
            let view_proj = face_camera(face, [0.0; 3], PROBE_FAR)
                .map_err(|_| RenderError::Vulkan {
                    context: "build an env probe face camera",
                    source: "the origin gave no camera".into(),
                })?
                .view_projection()
                .cols;
            let attachments = framebuffer.attachments().len();
            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values: [
                            Some(ClearValue::Float(CLEAR)),
                            Some(ClearValue::Depth(1.0)),
                        ]
                        .into_iter()
                        .chain(std::iter::repeat(None))
                        .take(attachments)
                        .collect(),
                        ..RenderPassBeginInfo::framebuffer(Arc::clone(framebuffer))
                    },
                    SubpassBeginInfo {
                        contents: SubpassContents::Inline,
                        ..SubpassBeginInfo::default()
                    },
                )
                .map_err(RenderError::vulkan("begin an env probe face"))?;
            if let Some((terrain, options, env)) = scene.terrain {
                terrain.record_face(
                    builder,
                    extent,
                    CameraRelative::new(view_proj, plan.eye),
                    (options, env),
                )?;
            }
            // No sky splice: the sky is the consumer's, live (module docs).
            if let Some(props) = scene.props.as_deref_mut() {
                let mut phase = crate::untracked::TwinPhase {
                    framebuffer: Arc::clone(twin),
                    subpass: self.twin.clone(),
                    copy: None,
                    resolve: None,
                };
                let recorded = props.record_probe_face(
                    builder,
                    (extent, index, &camera),
                    (&mut [], Some(&mut phase)),
                )?;
                if let Some(slot) = per_face.get_mut(index) {
                    *slot = recorded;
                }
            }
            builder
                .end_render_pass(SubpassEndInfo::default())
                .map_err(RenderError::vulkan("end an env probe face"))?;
            crate::untracked::resolve_samples(builder, self.resolves.get(index))?;
            self.schedule.captured(face, plan.eye);
            self.fade.captured(face, plan.reason.snaps());
            drawn = drawn.saturating_add(1);
        }
        if drawn > 0 && self.mips {
            crate::texture::record_mip_chain(builder, &self.image)?;
        }
        Ok((drawn, per_face))
    }

    /// Advances the fade by `dt` seconds and, while a face is
    /// fading, moves the shown cube's faces toward the capture and rebuilds
    /// its mips. Returns whether it recorded anything (nothing once every
    /// face has settled, or without a shown cube).
    fn record_fade(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        dt: f32,
    ) -> Result<bool, RenderError> {
        let weights = self.fade.step(dt, PROBE_FADE_SECONDS);
        let Some(shown) = self.shown.as_ref() else {
            return Ok(false);
        };
        if weights.iter().all(|w| *w <= 0.0) {
            return Ok(false);
        }
        let [w0, w1, w2, w3, w4, w5] = weights;
        let push: [f32; 8] = [w0, w1, w2, w3, w4, w5, 0.0, 0.0];
        let [side, _, _] = shown.image.extent();
        let groups = side.div_ceil(FADE_GROUP);
        builder
            .bind_pipeline_compute(Arc::clone(&shown.pipeline))
            .map_err(RenderError::vulkan("bind the env probe fade pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Compute,
                Arc::clone(shown.pipeline.layout()),
                0,
                Arc::clone(&shown.set),
            )
            .map_err(RenderError::vulkan("bind the env probe fade set"))?
            .push_constants(Arc::clone(shown.pipeline.layout()), 0, push)
            .map_err(RenderError::vulkan("push the env probe fade weights"))?;
        // SAFETY: one invocation per texel of the shown cube's level 0, one
        // workgroup layer per face; it reads the capture's level 1 and writes
        // only the shown level 0 (set 0, built against this pipeline's
        // layout; two different images). It returns for a weight of 0 and
        // for any texel outside the face, which the rounded-up group count
        // may cover.
        unsafe { builder.dispatch([groups, groups, u32::try_from(FACE_COUNT).unwrap_or(6)]) }
            .map_err(RenderError::vulkan("record the env probe fade"))?;
        crate::texture::record_mip_chain(builder, &shown.image)?;
        Ok(true)
    }

    /// The cube view the wet surfaces sample (`surface.glsl` `game_probe`), the
    /// shown cube, once the probe has a full capture; `None` before, or without
    /// mips.
    pub(crate) fn view(&self) -> Option<Arc<ImageView>> {
        self.shown
            .as_ref()
            .map(|shown| Arc::clone(&shown.view))
            .filter(|_| self.schedule.complete())
    }
}

/// The world subpass's colour and depth formats.
fn formats(world: &Subpass) -> Option<(Format, Format)> {
    let desc = world.subpass_desc();
    let attachments = world.render_pass().attachments();
    let format = |index: u32| {
        attachments
            .get(usize::try_from(index).ok()?)
            .map(|a| a.format)
    };
    let colour = desc.color_attachments.first()?.as_ref()?.attachment;
    let depth = desc.depth_stencil_attachment.as_ref()?.attachment;
    Some((format(colour)?, format(depth)?))
}

#[cfg(test)]
mod tests;
