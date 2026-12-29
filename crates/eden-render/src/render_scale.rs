//! OURS, beyond the client: the world drawn at a render scale.
//!
//! The client draws the world at the back buffer's size. Under Eden's
//! [`RENDER_SCALE_SWITCH`] (a percent: 100 off, 150, 200; read per frame) the
//! world draws at the scaled extent into its own colour and depth, MSAA
//! resolving there, and [`DownsamplePass`] boxes it into the frame where the
//! client's FXAA would draw (FXAA runs first, at the world's extent);
//! the UI
//! stays at the frame's size. Everything that sizes itself from the world's
//! extent follows it: the contact shadows' and the AO's prepass (capped at
//! [`crate::shadow::contact::CONTACT_SIDE`]), the water reflection, the OIT
//! pair. The markers, rings, footprints and ribbons are world-space
//! geometry, so the scale changes their sharpness, not their size; the AO's
//! far fade is in frame pixels (`ShadowMap::set_render_scale`).
//! [`crate::depth_pick::DepthPick`] reads the scaled texel under a frame
//! pixel ([`world_pixel`]).

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    image::{sampler::Sampler, view::ImageView},
    pipeline::{
        GraphicsPipeline, Pipeline, PipelineBindPoint, PipelineShaderStageCreateInfo,
        graphics::{color_blend::AttachmentBlend, viewport::Viewport},
    },
    render_pass::Subpass,
};

use crate::{
    day_finish::air::{AirUniform, AirView},
    device::RenderDevice,
    error::RenderError,
    point_lights::PointLightUniform,
};

/// The render scale in percent of the frame (`100`, `150`, `200`; anything
/// else is 100), read every frame (`crate::switches`).
pub const RENDER_SCALE_SWITCH: &str = "EDEN_RENDER_SCALE";

/// The scales Eden draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderScale {
    /// The frame's own size (the client's).
    #[default]
    Off,
    /// 50 % (Android: a quarter of the pixels, bilinear up to the frame).
    X50,
    /// 75 % (Android).
    X75,
    /// 150 %.
    X150,
    /// 200 % (4 world pixels a frame pixel).
    X200,
}

/// The percents [`RenderScale::from_percent`] reads.
mod percent {
    pub(super) const OFF: u32 = 100;
    pub(super) const X50: u32 = 50;
    pub(super) const X75: u32 = 75;
    pub(super) const X150: u32 = 150;
    pub(super) const X200: u32 = 200;
}

impl RenderScale {
    /// The scale for `value` percent; one Eden does not draw is off.
    #[must_use]
    pub const fn from_percent(value: u32) -> Self {
        match value {
            percent::X50 => Self::X50,
            percent::X75 => Self::X75,
            percent::X150 => Self::X150,
            percent::X200 => Self::X200,
            _ => Self::Off,
        }
    }

    /// Its percent of the frame.
    #[must_use]
    pub const fn percent(self) -> u32 {
        match self {
            Self::Off => percent::OFF,
            Self::X50 => percent::X50,
            Self::X75 => percent::X75,
            Self::X150 => percent::X150,
            Self::X200 => percent::X200,
        }
    }

    /// [`RENDER_SCALE_SWITCH`]'s scale, off when unset or unreadable.
    #[must_use]
    pub fn requested() -> Self {
        crate::switches::var(RENDER_SCALE_SWITCH)
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map_or(Self::Off, Self::from_percent)
    }

    /// The world's extent for a frame of `frame` pixels: each side scaled
    /// and rounded. The frame's own when a side would pass `max_side` (the
    /// device's largest image side, and every viewport's `u16`).
    #[must_use]
    pub fn world_extent(self, frame: [u32; 2], max_side: u32) -> [u32; 2] {
        let p = u64::from(self.percent());
        let side = |v: u32| {
            // Rounded to the nearest texel.
            let half = u64::from(percent::OFF >> 1);
            let scaled = u64::from(v)
                .checked_mul(p)?
                .checked_add(half)?
                .checked_div(u64::from(percent::OFF))?;
            u32::try_from(scaled).ok()
        };
        let limit = max_side.min(u32::from(u16::MAX));
        match (side(frame[0]), side(frame[1])) {
            (Some(w), Some(h)) if w <= limit && h <= limit => [w, h],
            _ => frame,
        }
    }
}

/// The world texel under frame pixel `pixel` (its centre's), for a world of
/// `world` texels drawn over a frame of `frame` pixels; the pixel itself at
/// one scale. Clamped into the world.
#[must_use]
pub fn world_pixel(pixel: [u32; 2], frame: [u32; 2], world: [u32; 2]) -> [u32; 2] {
    let axis = |pixel: u32, frame: u32, world: u32| {
        let (p, f, w) = (u64::from(pixel), u64::from(frame.max(1)), u64::from(world));
        // (2p + 1) · w / 2f: the centre's texel.
        let texel = p
            .saturating_mul(2)
            .saturating_add(1)
            .saturating_mul(w)
            .checked_div(f.saturating_mul(2))
            .unwrap_or(0);
        u32::try_from(texel.min(w.saturating_sub(1))).unwrap_or(0)
    };
    [
        axis(pixel[0], frame[0], world[0]),
        axis(pixel[1], frame[1], world[1]),
    ]
}

/// World pixels per frame pixel, vertically (1 at one scale).
#[must_use]
pub fn px_scale(frame: [u32; 2], world: [u32; 2]) -> f32 {
    if frame[1] == 0 || frame == world {
        return 1.0;
    }
    #[allow(
        clippy::cast_precision_loss,
        reason = "image sides are under 2^16, exact in f32"
    )]
    let ratio = world[1] as f32 / frame[1] as f32;
    ratio
}

/// `Push` in `downsample.frag`.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct DownsamplePush {
    tap: [f32; 2],
    /// The post saturation; 1 (with `tint` A 0) leaves
    /// the colour.
    saturation: f32,
    pad: f32,
    /// The post tint colour (A 0: desaturation alone).
    tint: [f32; 4],
}

impl DownsamplePush {
    /// The taps over a `frame`-pixel target from a source of its size
    /// (`copy`) or another, and the client's tint.
    fn new(frame: [f32; 2], copy: bool, tint: Option<crate::post::PostTint>) -> Self {
        Self {
            tap: if copy {
                [0.0, 0.0]
            } else {
                frame.map(|side| QUARTER / side)
            },
            saturation: tint.map_or(1.0, |t| t.saturation),
            pad: 0.0,
            tint: tint.map_or([0.0; 4], |t| t.colour),
        }
    }
}

/// `Push` in `day_finish.frag`: `downsample.frag`'s, then its own.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct FinishPush {
    scene: DownsamplePush,
    grade: [f32; 4],
    /// One frame pixel in uv, the sharpening, 1 to grade.
    detail: [f32; 4],
}

/// `Push` in `marker_layer.frag`: `downsample.frag`'s, then its own.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct MarkerOverPush {
    scene: DownsamplePush,
    /// What the client's post grey multiplies by, then nothing.
    shade: [f32; 4],
}

/// The camera prepass as the finish reads it: its depth, a sampler and the
/// pixels drawn, from its first corner, and what the frame was drawn through.
#[derive(Debug, Clone)]
pub(crate) struct FinishDepth {
    pub(crate) view: Arc<ImageView>,
    /// The see-through parts' own, as large; `None`: none is in view.
    pub(crate) cloth: Option<Arc<ImageView>>,
    pub(crate) sampler: Arc<Sampler>,
    pub(crate) size: [f32; 2],
    pub(crate) seen: AirView,
}

/// What the finish reads of a frame besides its colour.
#[derive(Debug, Clone, Default)]
pub(crate) struct FinishInputs {
    /// `None`: no camera prepass was drawn.
    pub(crate) depth: Option<FinishDepth>,
    /// The glow of its flames ([`crate::glow::Glow::blurred`]); `None`:
    /// nothing glows.
    pub(crate) glow: Option<Arc<ImageView>>,
    /// The light it throws on the surfaces ([`crate::glow::light`]), and what
    /// glows itself ([`crate::glow::Glow::alone`]), which takes none; `None`:
    /// none is drawn.
    pub(crate) light: Option<[Arc<ImageView>; 2]>,
    /// The listed lights, and the mask of their shadows
    /// ([`crate::shadow::ShadowMap::lit_by`]); `None`: there are none.
    pub(crate) fires: Option<Fires>,
    /// What keeps the colour it was drawn in, drawn after the world
    /// ([`crate::world_layer::WorldLayer::record_apart`]); `None`: nothing.
    pub(crate) kept: Option<crate::marker_layer::KeptColours>,
}

/// The block of the listed lights, and the mask of what their shadows leave.
type Fires = (Subbuffer<PointLightUniform>, Option<Arc<ImageView>>);

impl FinishInputs {
    /// `world`'s of this frame.
    pub(crate) fn of(world: &crate::world_layer::WorldLayer) -> Self {
        let world_glow = world.glow.as_ref();
        let glow = world_glow.and_then(|glow| glow.frame.as_ref());
        Self {
            depth: FinishDepth::of(world),
            glow: glow.map(|glow| Arc::clone(&glow.blurred)),
            light: world_glow
                .and_then(|glow| glow.light.clone())
                .zip(glow)
                .map(|(light, glow)| [light, Arc::clone(&glow.alone)]),
            fires: (world.shadow.as_ref()).and_then(crate::shadow::ShadowMap::lit_by),
            kept: None,
        }
    }
}

impl FinishDepth {
    /// `world`'s prepass of this frame; `None` when none was drawn.
    fn of(world: &crate::world_layer::WorldLayer) -> Option<Self> {
        let shadow = world.shadow.as_ref()?;
        let depth = shadow.fog_depth()?;
        let env = &world.terrain_view.env;
        Some(Self {
            view: depth.view,
            cloth: shadow.cloth_depth(),
            sampler: depth.sampler,
            size: depth.size,
            seen: AirView {
                camera: world.terrain_view.camera,
                map_fog: [env.fog_params, env.fog_colour],
                air_fog: world.fog.as_ref().and_then(crate::fog::FogPass::air_terms),
            },
        })
    }
}

/// The source, the two depths, the glow, its light, what glows, the mask and
/// what keeps its colour a set was made over, the block of the listed lights, and the set.
type SourceSet = (
    [Option<Arc<ImageView>>; 8],
    Option<Subbuffer<PointLightUniform>>,
    Arc<DescriptorSet>,
);

/// What the finish's stage reads besides its source: the image and the
/// sampler at binding 1, the block at binding 2, the images at bindings 3 to
/// 5, 8 and 9, the lights' block at 6 and their mask at 7; the images at 4 and 7
/// under the depth's sampler.
struct Second {
    depth: (Arc<ImageView>, Arc<Sampler>),
    air: Subbuffer<AirUniform>,
    glow: Arc<ImageView>,
    cloth: Arc<ImageView>,
    light: [Arc<ImageView>; 2],
    fires: (Subbuffer<PointLightUniform>, Arc<ImageView>),
    kept: Arc<ImageView>,
}

/// One draw that fills the frame from a source image: a pipeline whose
/// fragment stage includes `downsample_body.glsl`, and the set over its
/// source.
struct FramePass {
    device: RenderDevice,
    pipeline: Arc<GraphicsPipeline>,
    sampler: Arc<Sampler>,
    source: Option<SourceSet>,
}

/// The render scale's downsample for one subpass.
pub struct DownsamplePass {
    pass: FramePass,
    /// [`DownsamplePass::set_tint`]'s.
    tint: Option<crate::post::PostTint>,
}

/// Day and Night's finish for one subpass, drawn in the downsample's place
/// ([`crate::day_finish`]).
pub(crate) struct DayFinishPass {
    pass: FramePass,
    /// Written in each frame.
    air: Subbuffer<AirUniform>,
    /// No light, never written.
    no_fires: Subbuffer<PointLightUniform>,
}

/// The agents' bars and arrows laid over the finished frame for one subpass
/// (`crate::marker_layer`).
pub(crate) struct MarkerOverPass(FramePass);

impl std::fmt::Debug for MarkerOverPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MarkerOverPass").finish_non_exhaustive()
    }
}

impl MarkerOverPass {
    /// As [`DownsamplePass::new`].
    ///
    /// # Errors
    ///
    /// As [`DownsamplePass::new`].
    pub(crate) fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        Self::with(device, Self::pipeline(device, subpass)?)
    }

    /// The pass's pipeline for `subpass`: blended by the picture's alpha.
    ///
    /// # Errors
    ///
    /// As [`DownsamplePass::pipeline`].
    pub(crate) fn pipeline(
        device: &RenderDevice,
        subpass: &Subpass,
    ) -> Result<Arc<GraphicsPipeline>, RenderError> {
        FramePass::pipeline(
            device,
            (subpass, Some(crate::agent_markers::MARKER_BLEND)),
            "marker_layer.frag",
            include_bytes!("../shaders/marker_layer.frag.spv"),
        )
    }

    /// The pass over its built [`Self::pipeline`].
    ///
    /// # Errors
    ///
    /// As [`DownsamplePass::with`].
    pub(crate) fn with(
        device: &RenderDevice,
        pipeline: Arc<GraphicsPipeline>,
    ) -> Result<Self, RenderError> {
        FramePass::with(device, pipeline).map(Self)
    }

    /// As [`DownsamplePass::record`], over what the target holds, through the
    /// post grey and `tint` as the frame below.
    ///
    /// # Errors
    ///
    /// As [`DownsamplePass::record`].
    pub(crate) fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        frame: [u32; 2],
        markers: &crate::marker_layer::LaidMarkers,
        tint: Option<crate::post::PostTint>,
    ) -> Result<(), RenderError> {
        // A scissor can be set only under a pipeline that leaves it open.
        builder
            .bind_pipeline_graphics(Arc::clone(&self.0.pipeline))
            .map_err(RenderError::vulkan("bind the markers' pipeline"))?;
        builder
            .set_scissor(0, [markers.over(frame)].into_iter().collect())
            .map_err(RenderError::vulkan("set the markers' scissor"))?;
        self.0
            .record(builder, frame, (&markers.view, None), |frame, copy| {
                MarkerOverPush {
                    scene: DownsamplePush::new(frame, copy, tint),
                    shade: [markers.shade, 0.0, 0.0, 0.0],
                }
            })
    }
}

impl std::fmt::Debug for DownsamplePass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownsamplePass").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for DayFinishPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DayFinishPass").finish_non_exhaustive()
    }
}

impl DayFinishPass {
    /// As [`DownsamplePass::new`].
    ///
    /// # Errors
    ///
    /// As [`DownsamplePass::new`].
    pub(crate) fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        Self::with(device, Self::pipeline(device, subpass)?)
    }

    /// The pass's pipeline for `subpass`.
    ///
    /// # Errors
    ///
    /// As [`DownsamplePass::pipeline`].
    pub(crate) fn pipeline(
        device: &RenderDevice,
        subpass: &Subpass,
    ) -> Result<Arc<GraphicsPipeline>, RenderError> {
        FramePass::pipeline(
            device,
            (subpass, None),
            "day_finish.frag",
            include_bytes!("../shaders/day_finish.frag.spv"),
        )
    }

    /// The pass over its built [`Self::pipeline`].
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a sampler or buffer failure.
    pub(crate) fn with(
        device: &RenderDevice,
        pipeline: Arc<GraphicsPipeline>,
    ) -> Result<Self, RenderError> {
        let pass = FramePass::with(device, pipeline)?;
        let air = crate::host_buffer::written_sized::<AirUniform>(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            "allocate the finish's air",
        )?;
        let no_fires = crate::point_lights::no_lights(device)?;
        Ok(Self {
            pass,
            air,
            no_fires,
        })
    }

    /// As [`DownsamplePass::record`], through `finish` and then `tint`.
    /// `scale`: world pixels per frame pixel; the pixels of a world drawn
    /// smaller are stretched, and are sharpened as much less. Without a depth
    /// in `inputs` nothing is painted, and the sky is sharpened too.
    ///
    /// # Errors
    ///
    /// As [`DownsamplePass::record`].
    pub(crate) fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        (frame, scale): ([u32; 2], f32),
        source: &Arc<ImageView>,
        (finish, tint): (crate::day_finish::DayFinish, Option<crate::post::PostTint>),
        inputs: &FinishInputs,
    ) -> Result<(), RenderError> {
        self.pass.device.frame_gate().write_value(
            &self.air,
            AirUniform::of(&finish, inputs),
            "write the finish's air",
        )?;
        // Every binding must hold an image: with no depth, no glow, no light, no
        // shadows of fires or nothing that keeps its colour, one that is not
        // read.
        let depth = inputs.depth.as_ref();
        let (view, sampler) = depth.map_or((source, &self.pass.sampler), |d| (&d.view, &d.sampler));
        // Without cloth the solid world's depth again: the nearer of the two.
        let cloth = depth.and_then(|d| d.cloth.as_ref()).unwrap_or(view);
        let (fires, left) = inputs
            .fires
            .as_ref()
            .map_or((&self.no_fires, None), |(block, left)| {
                (block, left.as_ref())
            });
        let second = Second {
            depth: (Arc::clone(view), Arc::clone(sampler)),
            air: self.air.clone(),
            glow: Arc::clone(inputs.glow.as_ref().unwrap_or(source)),
            cloth: Arc::clone(cloth),
            light: inputs
                .light
                .clone()
                .unwrap_or_else(|| [source, source].map(Arc::clone)),
            fires: (fires.clone(), Arc::clone(left.unwrap_or(source))),
            kept: Arc::clone(inputs.kept.as_ref().map_or(source, |kept| &kept.view)),
        };
        self.pass
            .record(builder, frame, (source, Some(second)), |[w, h], copy| {
                FinishPush {
                    scene: DownsamplePush::new([w, h], copy, tint),
                    grade: finish.grade.unwrap_or_default(),
                    detail: [
                        w.recip(),
                        h.recip(),
                        finish.sharpen * scale.min(1.0),
                        f32::from(u8::from(finish.grade.is_some())),
                    ],
                }
            })
    }
}

impl DownsamplePass {
    /// The pass for `subpass` (one colour attachment; a depth attachment is
    /// neither tested nor written).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a shader, layout, pipeline or sampler
    /// failure.
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        Self::with(device, Self::pipeline(device, subpass)?)
    }

    /// The pass's pipeline for `subpass`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a shader, layout or pipeline failure.
    pub(crate) fn pipeline(
        device: &RenderDevice,
        subpass: &Subpass,
    ) -> Result<Arc<GraphicsPipeline>, RenderError> {
        FramePass::pipeline(
            device,
            (subpass, None),
            "downsample.frag",
            include_bytes!("../shaders/downsample.frag.spv"),
        )
    }

    /// The pass over its built [`Self::pipeline`].
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a sampler failure.
    pub(crate) fn with(
        device: &RenderDevice,
        pipeline: Arc<GraphicsPipeline>,
    ) -> Result<Self, RenderError> {
        let pass = FramePass::with(device, pipeline)?;
        Ok(Self { pass, tint: None })
    }

    /// The next records also draw the client's tint combine
    /// ([`crate::post::PostTint`]); `None` leaves the colour.
    pub fn set_tint(&mut self, tint: Option<crate::post::PostTint>) {
        self.tint = tint;
    }

    /// Records the downsample from `source` over a `frame`-pixel target,
    /// inside the render pass the pipeline was built for; a source of the
    /// frame's size is copied. `source` needs `SAMPLED` usage and its pass
    /// has ended.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a set or recording failure.
    pub fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        frame: [u32; 2],
        source: &Arc<ImageView>,
    ) -> Result<(), RenderError> {
        let tint = self.tint;
        self.pass
            .record(builder, frame, (source, None), |frame, copy| {
                DownsamplePush::new(frame, copy, tint)
            })
    }
}

impl FramePass {
    /// The pipeline of the fragment stage `name` for a subpass; with no blend
    /// the whole frame is written.
    fn pipeline(
        device: &RenderDevice,
        over: (&Subpass, Option<AttachmentBlend>),
        name: &'static str,
        fragment: &[u8],
    ) -> Result<Arc<GraphicsPipeline>, RenderError> {
        let vk = device.device();
        let stages = [
            PipelineShaderStageCreateInfo::new(crate::shaders::shader!(vk, "fxaa.vert")?),
            PipelineShaderStageCreateInfo::new(crate::shaders::entry_point(vk, name, fragment)?),
        ];
        crate::pipeline_util::fullscreen_pipeline_blended(
            device,
            stages,
            over,
            [
                "derive the downsample pipeline layout",
                "create the downsample pipeline layout",
                "create the downsample pipeline",
            ],
        )
    }

    /// The pass over its built pipeline.
    fn with(device: &RenderDevice, pipeline: Arc<GraphicsPipeline>) -> Result<Self, RenderError> {
        Ok(Self {
            device: device.clone(),
            pipeline,
            sampler: crate::texture::linear_clamped_sampler(device)?,
            source: None,
        })
    }

    /// [`DownsamplePass::record`] with the constants `push` makes of the
    /// frame's sides and whether `source` has its size; `second` is for a
    /// fragment stage that has its bindings, the block always the same.
    fn record<P: BufferContents>(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        frame: [u32; 2],
        (source, second): (&Arc<ImageView>, Option<Second>),
        push: impl FnOnce([f32; 2], bool) -> P,
    ) -> Result<(), RenderError> {
        let views = [
            Some(Arc::clone(source)),
            second.as_ref().map(|second| Arc::clone(&second.depth.0)),
            second.as_ref().map(|second| Arc::clone(&second.glow)),
            second.as_ref().map(|second| Arc::clone(&second.cloth)),
            second.as_ref().map(|second| Arc::clone(&second.light[0])),
            second.as_ref().map(|second| Arc::clone(&second.light[1])),
            second.as_ref().map(|second| Arc::clone(&second.fires.1)),
            second.as_ref().map(|second| Arc::clone(&second.kept)),
        ];
        let lights = second.as_ref().map(|second| second.fires.0.clone());
        let set =
            match self.source.as_ref() {
                Some((held, by, set)) if *held == views && *by == lights => Arc::clone(set),
                _ => {
                    let layout = self.pipeline.layout().set_layouts().first().ok_or(
                        RenderError::Vulkan {
                            context: "take the downsample set layout",
                            source: "the fragment stage declares no set 0".into(),
                        },
                    )?;
                    let mut writes = vec![WriteDescriptorSet::image_view_sampler(
                        0,
                        Arc::clone(source),
                        Arc::clone(&self.sampler),
                    )];
                    if let Some(Second {
                        depth,
                        air,
                        glow,
                        cloth,
                        light: [light, glowing],
                        fires: (block, left),
                        kept,
                    }) = second
                    {
                        let (view, sampler) = depth;
                        for (binding, view) in [(1, view), (4, cloth), (7, left)] {
                            let same = Arc::clone(&sampler);
                            writes
                                .push(WriteDescriptorSet::image_view_sampler(binding, view, same));
                        }
                        writes.push(WriteDescriptorSet::buffer(2, air));
                        writes.push(WriteDescriptorSet::buffer(6, block));
                        for (binding, view) in [(3, glow), (5, light), (8, glowing), (9, kept)] {
                            let linear = Arc::clone(&self.sampler);
                            writes.push(WriteDescriptorSet::image_view_sampler(
                                binding, view, linear,
                            ));
                        }
                    }
                    let set = DescriptorSet::new(
                        self.device.descriptor_set_allocator(),
                        Arc::clone(layout),
                        writes,
                        [],
                    )
                    .map_err(RenderError::vulkan("create the downsample set"))?;
                    self.source = Some((views, lights, Arc::clone(&set)));
                    set
                }
            };
        let [w, h] = [dim(frame[0])?, dim(frame[1])?];
        let copy = source.image().extent()[..2] == frame;
        let push = push([w, h], copy);
        builder
            .set_viewport(
                0,
                [Viewport {
                    offset: [0.0, 0.0],
                    extent: [w, h],
                    depth_range: 0.0..=1.0,
                }]
                .into_iter()
                .collect(),
            )
            .map_err(RenderError::vulkan("set the downsample viewport"))?
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the downsample pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(self.pipeline.layout()),
                0,
                set,
            )
            .map_err(RenderError::vulkan("bind the downsample set"))?
            .push_constants(Arc::clone(self.pipeline.layout()), 0, push)
            .map_err(RenderError::vulkan("push the downsample taps"))?;
        // SAFETY: a full-screen triangle from `gl_VertexIndex` (`fxaa.vert`):
        // no vertex buffer is read; the set's images are `source` and
        // `second`'s, whose passes have ended, and its uniform blocks, where it
        // has them, are written through the frame gate before the submit.
        unsafe { builder.draw(3, 1, 0, 0) }
            .map_err(RenderError::vulkan("record the downsample"))?;
        Ok(())
    }
}

/// A quarter of a frame pixel: each tap's offset from the pixel's centre.
const QUARTER: f32 = 0.25;

/// `value` as a viewport side, losslessly.
fn dim(value: u32) -> Result<f32, RenderError> {
    u16::try_from(value.max(1))
        .map(f32::from)
        .map_err(|_| RenderError::Vulkan {
            context: "size the downsample",
            source: format!("extent {value} exceeds any supported viewport dimension").into(),
        })
}

#[cfg(test)]
mod tests {
    use super::{RenderScale, px_scale, world_pixel};

    /// The three scales round each side, and one that would pass the
    /// device's largest side draws at the frame's. Catches a truncating scale
    /// (1.5 x 1365 = 2047.5 -> 2047), or no limit.
    #[test]
    fn each_scale_sizes_the_world_and_stays_under_the_limit() {
        let max = 16_384;
        assert_eq!(
            RenderScale::Off.world_extent([1920, 1080], max),
            [1920, 1080]
        );
        assert_eq!(
            RenderScale::X150.world_extent([1920, 1080], max),
            [2880, 1620]
        );
        assert_eq!(
            RenderScale::X200.world_extent([1920, 1080], max),
            [3840, 2160]
        );
        assert_eq!(
            RenderScale::X150.world_extent([1365, 767], max),
            [2048, 1151]
        );
        assert_eq!(
            RenderScale::X200.world_extent([3840, 2160], 4096),
            [3840, 2160]
        );
        assert_eq!(RenderScale::from_percent(150), RenderScale::X150);
        assert_eq!(RenderScale::from_percent(175), RenderScale::Off);
        assert_eq!(RenderScale::X200.percent(), 200);
        assert!((px_scale([1920, 1080], [3840, 2160]) - 2.0).abs() < f32::EPSILON);
        assert!((px_scale([1920, 1080], [1920, 1080]) - 1.0).abs() < f32::EPSILON);
    }

    /// The texel under a frame pixel is the one its centre covers: every
    /// pixel at one scale, the 2x2 block's lower-right of the centre at 2x
    /// (the centre is the block's corner), the last pixel inside the world.
    /// Catches scaling the corner (`p * w / f`: the first texel of each block,
    /// a half texel off at 1.5x) or no clamp.
    #[test]
    fn a_frame_pixel_reads_the_world_texel_under_its_centre() {
        let frame = [1920, 1080];
        for pixel in [[0, 0], [959, 540], [1919, 1079]] {
            assert_eq!(world_pixel(pixel, frame, frame), pixel);
        }
        assert_eq!(world_pixel([0, 0], frame, [3840, 2160]), [1, 1]);
        assert_eq!(world_pixel([1919, 1079], frame, [3840, 2160]), [3839, 2159]);
        // 1.5x: pixel 1's centre 1.5 * 1.5 = 2.25 -> texel 2.
        assert_eq!(world_pixel([1, 1], frame, [2880, 1620]), [2, 2]);
        assert_eq!(world_pixel([1919, 1079], frame, [2880, 1620]), [2879, 1619]);
    }
}
