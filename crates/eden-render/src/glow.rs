//! OURS, beyond the client: Day and Night's glow around flames and spells.
//!
//! What gives off light is drawn a second time, alone on black, into a
//! picture a quarter as wide and high as the world, behind the depth of the
//! camera prepass. Four blurs spread it, and the finish lays it over the
//! scene: `glow + scene * (1 - glow)`. It is not taken from the scene's
//! bright pixels: white stone would shine.
//!
//! While it lights the world ([`light`]), what glows leaves its depth in a
//! second picture beside its colour ([`lit_subpass`]), drawn by twins of the
//! world's pipelines.
//!
//! The pictures are made by the first [`GlowPass::record`]; a host without
//! the glow holds no [`GlowPass`].
//!
//! Source: GWToolbox++ `Windows/GwForever/Glow.cpp` and
//! `Shaders/glow_ps.hlsl` (MIT). It draws at the world's size, on the world's
//! own depth, and halves that twice; this draws at the quarter at once.

pub(crate) mod light;

use std::sync::Arc;

use vulkano::{
    buffer::BufferContents,
    command_buffer::{
        AutoCommandBufferBuilder, PrimaryAutoCommandBuffer, RenderPassBeginInfo, SubpassBeginInfo,
        SubpassContents, SubpassEndInfo,
    },
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::{ClearValue, Format},
    image::{
        Image, ImageCreateInfo, ImageType, ImageUsage, SampleCount, sampler::Sampler,
        view::ImageView,
    },
    memory::allocator::AllocationCreateInfo,
    pipeline::{
        DynamicState, GraphicsPipeline, Pipeline, PipelineBindPoint, PipelineLayout,
        PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{
                AttachmentBlend, BlendFactor as VkBlendFactor, ColorBlendAttachmentState,
                ColorBlendState, ColorComponents,
            },
            depth_stencil::{CompareOp, DepthState, DepthStencilState},
            input_assembly::InputAssemblyState,
            rasterization::RasterizationState,
            vertex_input::VertexInputState,
            viewport::{Viewport, ViewportState},
        },
    },
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
};

use crate::{
    antialias::{WorldPipeline, subpass_samples},
    device::RenderDevice,
    error::RenderError,
    mesh::{Blend, BlendFactor},
    shadow::extent_f32,
    untracked::{SampleResolve, resolve_samples},
};

/// The command buffer a frame records into.
type Builder = AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>;

/// The glow's gain at strength 1.
const GAIN: f32 = 1.6;

/// Whether a depth-tested draw gives off light: one that adds to what is
/// behind it and leaves the depth alone (`plain`: it writes none, and its own
/// is not biased), and of the `agents`' draws any that keeps all of what is
/// behind it.
pub(crate) fn gives_light(blend: Option<Blend>, plain: bool, agents: bool) -> bool {
    use BlendFactor::{InvSrcColour, One, SrcAlpha};
    blend.is_some_and(|Blend { src, dst }| {
        let adds = matches!(src, One | SrcAlpha) && matches!(dst, One | InvSrcColour);
        (adds && plain) || (agents && dst == One)
    })
}

/// The colour and depth formats `world` draws in; `None` without either.
fn formats(world: &Subpass) -> Option<(Format, Format)> {
    let (pass, attachments) = (world.subpass_desc(), world.render_pass().attachments());
    let format = |attachment: u32| {
        let at = usize::try_from(attachment).ok()?;
        attachments.get(at).map(|held| held.format)
    };
    let colour = pass.color_attachments.first()?.as_ref()?.attachment;
    let depth = pass.depth_stencil_attachment.as_ref()?.attachment;
    Some((format(colour)?, format(depth)?))
}

/// The second picture's format: how deep what glows is, times its brightness,
/// and its brightness, both added up (`glow_deep.glsl`).
const DEEP_FORMAT: Format = Format::R16G16_SFLOAT;
/// `GLOW_DEEP` in `glow_deep.glsl`: that depth is stored over it.
pub(crate) const DEEP: f32 = 256.0;

/// The pass what glows is drawn in while it lights the world: its colour, how
/// deep it is, and the depth it is tested against.
fn lit_pass(
    device: &RenderDevice,
    (colour, depth): (Format, Format),
    samples: SampleCount,
) -> Result<Arc<RenderPass>, RenderError> {
    let samples = u32::from(samples);
    vulkano::single_pass_renderpass!(
        Arc::clone(device.device()),
        attachments: {
            glow: { format: colour, samples: samples, load_op: Clear, store_op: Store },
            deep: { format: DEEP_FORMAT, samples: samples, load_op: Clear, store_op: Store },
            behind: { format: depth, samples: samples, load_op: Clear, store_op: Store },
        },
        pass: { color: [glow, deep], depth_stencil: {behind} },
    )
    .map_err(RenderError::vulkan("create the pass of a glow that lights"))
}

/// The subpass the twins of `world`'s pipelines are built for, which draw what
/// glows while it lights the world; `None` where nothing can.
///
/// # Errors
///
/// [`RenderError::Vulkan`] for a pass failure.
pub(crate) fn lit_subpass(
    device: &RenderDevice,
    world: &Subpass,
) -> Result<Option<Subpass>, RenderError> {
    formats(world)
        .filter(|_| light::supported(device))
        .map(|formats| first_subpass(&lit_pass(device, formats, subpass_samples(world))?))
        .transpose()
}

/// `own` for each colour of `subpass`; the picture of how deep what glows is
/// adds up instead, by the alpha where `own` does.
pub(crate) fn colour_blend(subpass: &Subpass, own: &ColorBlendAttachmentState) -> ColorBlendState {
    let mut state =
        ColorBlendState::with_attachment_states(subpass.num_color_attachments(), own.clone());
    let source = match own.blend.as_ref().map(|blend| blend.src_color_blend_factor) {
        Some(VkBlendFactor::SrcAlpha) => VkBlendFactor::SrcAlpha,
        _ => VkBlendFactor::One,
    };
    let formats = subpass.render_pass().attachments();
    let drawn = subpass.subpass_desc().color_attachments.iter().flatten();
    for (held, state) in drawn.zip(&mut state.attachments) {
        let format = usize::try_from(held.attachment)
            .ok()
            .and_then(|at| formats.get(at))
            .map(|attachment| attachment.format);
        if format == Some(DEEP_FORMAT) {
            state.blend = Some(AttachmentBlend {
                src_color_blend_factor: source,
                src_alpha_blend_factor: source,
                dst_color_blend_factor: VkBlendFactor::One,
                dst_alpha_blend_factor: VkBlendFactor::One,
                ..AttachmentBlend::additive()
            });
        }
    }
    state
}

/// `Push` in `glow_depth.frag`.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct DepthPush {
    under: [f32; 2],
}

/// `Push` in `glow.frag`.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct BlurPush {
    apart: [f32; 2],
    gain: f32,
}

/// One frame's glow, each to be read with a linear sampler.
#[derive(Debug, Clone)]
pub struct Glow {
    /// What glows, alone on black, not blurred.
    pub alone: Arc<ImageView>,
    /// The glow, for the finish.
    pub blurred: Arc<ImageView>,
}

/// A picture and `glow.frag`'s set over it.
struct Picture {
    view: Arc<ImageView>,
    set: Arc<DescriptorSet>,
}

/// The pictures for one extent.
struct Pictures {
    extent: [u32; 2],
    /// What glows, how deep it is while it lights the world, and the depth it
    /// is tested against, at the world's samples.
    drawn: Arc<Framebuffer>,
    /// The first and the last of them ([`GlowPass::draw_more`]).
    unlit: [Arc<ImageView>; 2],
    /// Under MSAA, those samples' resolve into `alone`.
    resolve: Option<SampleResolve>,
    alone: Picture,
    /// How deep what glows is, and its samples' resolve.
    deep: Option<(Arc<ImageView>, Option<SampleResolve>)>,
    /// The two the blurs go back and forth between.
    blurs: [(Picture, Arc<Framebuffer>); 2],
}

/// What glows is drawn, and not blurred yet ([`GlowPass::draw`]).
pub(crate) struct Drawn(Pictures);

impl Drawn {
    /// What glows, alone on black.
    pub(crate) const fn alone(&self) -> &Arc<ImageView> {
        &self.0.alone.view
    }

    /// How deep it is ([`DEEP_FORMAT`]), of a pass that lights the world.
    pub(crate) fn deep(&self) -> Option<&Arc<ImageView>> {
        self.0.deep.as_ref().map(|(view, _)| view)
    }
}

/// The glow's pictures, its depth and its blurs.
pub struct GlowPass {
    device: RenderDevice,
    /// Where what glows is drawn, shaped as the world's pass, or as `lit`.
    drawn: Arc<RenderPass>,
    /// [`lit_subpass`], while what glows lights the world.
    lit: Option<Subpass>,
    /// The same, over what is there ([`Self::draw_more`]).
    resumed: Arc<RenderPass>,
    /// Under MSAA, the pass after either.
    resolve: Option<Arc<RenderPass>>,
    /// The same for how deep what glows is.
    resolve_deep: Option<Arc<RenderPass>>,
    colour: Format,
    depth: Format,
    samples: SampleCount,
    /// `glow_depth.frag` in `drawn`.
    behind: WorldPipeline,
    /// One blur's pass.
    blurred: Arc<RenderPass>,
    /// `glow.frag` in `blurred`.
    blur: Arc<GraphicsPipeline>,
    nearest: Arc<Sampler>,
    linear: Arc<Sampler>,
    pictures: Option<Pictures>,
}

impl std::fmt::Debug for GlowPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlowPass").finish_non_exhaustive()
    }
}

impl GlowPass {
    /// The glow of a world drawn in `world`, which it lights when `lit`:
    /// `held` while it fits that, else a new one; `None` for a world without a
    /// colour or a depth.
    ///
    /// # Errors
    ///
    /// As [`GlowPass::new`].
    pub(crate) fn of_world(
        held: Option<Self>,
        device: &RenderDevice,
        world: &Subpass,
        lit: bool,
    ) -> Result<Option<Self>, RenderError> {
        let Some((colour, depth)) = formats(world) else {
            return Ok(None);
        };
        let wanted = (colour, depth, subpass_samples(world), lit);
        let fits =
            |held: &Self| (held.colour, held.depth, held.samples, held.lit.is_some()) == wanted;
        match held.filter(fits) {
            Some(held) => Ok(Some(held)),
            None => Self::new(device, colour, depth, world, lit).map(Some),
        }
    }

    /// The subpass what glows is drawn in with the twins of the world's
    /// pipelines, while it lights the world.
    pub(crate) const fn lit(&self) -> Option<&Subpass> {
        self.lit.as_ref()
    }

    /// The glow of a world pass of `colour` and `depth` formats, shaped as
    /// `world`, the subpass the world's pipelines are built for: they draw in
    /// the glow too, or, when it is `lit`, their twins do ([`lit_subpass`]).
    /// Another sample count takes another [`GlowPass`].
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pass, shader, pipeline or sampler
    /// failure.
    pub fn new(
        device: &RenderDevice,
        colour: Format,
        depth: Format,
        world: &Subpass,
        lit: bool,
    ) -> Result<Self, RenderError> {
        // Its sets' pools go with it: made again each time the glow starts.
        let device = device.with_own_descriptor_sets();
        let vk = device.device();
        let samples = subpass_samples(world);
        let ([drawn, _, resumed], resolve) =
            crate::water::reflect::passes(&device, (colour, depth), samples)?;
        let lit = if lit {
            Some(first_subpass(&lit_pass(
                &device,
                (colour, depth),
                samples,
            )?)?)
        } else {
            None
        };
        let drawn = lit
            .as_ref()
            .map_or(drawn, |lit| Arc::clone(lit.render_pass()));
        let resolve_deep = if lit.is_some() && samples != SampleCount::Sample1 {
            let resumed = crate::antialias::SampleOps::Resumed;
            let formats = (DEEP_FORMAT, depth);
            let resolve = Some(false);
            Some(crate::antialias::resolving_pass(
                &device, formats, samples, resumed, resolve,
            )?)
        } else {
            None
        };
        // Every texel is written.
        let blurred = vulkano::single_pass_renderpass!(
            Arc::clone(vk),
            attachments: {
                glow: { format: colour, samples: 1, load_op: DontCare, store_op: Store },
            },
            pass: { color: [glow], depth_stencil: {} },
        )
        .map_err(RenderError::vulkan("create the glow blur pass"))?;
        let stage = |name, spirv| {
            crate::shaders::entry_point(vk, name, spirv).map(PipelineShaderStageCreateInfo::new)
        };
        let blur = crate::pipeline_util::fullscreen_pipeline(
            &device,
            [
                stage("fxaa.vert", include_bytes!("../shaders/fxaa.vert.spv"))?,
                stage("glow.frag", include_bytes!("../shaders/glow.frag.spv"))?,
            ],
            &first_subpass(&blurred)?,
            [
                "derive the glow pipeline layout",
                "create the glow pipeline layout",
                "create the glow pipeline",
            ],
        )?;
        Ok(Self {
            behind: depth_pipeline(&device, &drawn)?,
            drawn,
            lit,
            resumed,
            resolve,
            resolve_deep,
            colour,
            depth,
            samples,
            blurred,
            blur,
            nearest: crate::texture::nearest_clamped_sampler(&device)?,
            linear: crate::texture::linear_clamped_sampler(&device)?,
            pictures: None,
            device,
        })
    }

    /// The glow of what `draw` records, for a world of `world` pixels at the
    /// setting `strength`, `0..=1`. `prepass`: the camera prepass's depth of
    /// this frame, that of the see-through parts, as large (the first again
    /// where there are none), and the extent drawn in both: the nearer of the
    /// two hides what glows. `draw` gets the extent to draw
    /// at and sets its own viewport; the world's pipelines and their depth
    /// test fit. No render pass may be open.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation, set or recording failure,
    /// and whatever `draw` returns.
    pub fn record(
        &mut self,
        builder: &mut Builder,
        (world, strength): ([u32; 2], f32),
        prepass: ([&Arc<ImageView>; 2], [f32; 2]),
        draw: impl FnOnce(&mut Builder, [u32; 2]) -> Result<(), RenderError>,
    ) -> Result<Glow, RenderError> {
        let drawn = self.draw(builder, world, prepass, draw)?;
        self.blur(builder, drawn, strength)
    }

    /// [`Self::record`]'s picture of what glows, before it is blurred.
    ///
    /// # Errors
    ///
    /// As [`Self::record`].
    pub(crate) fn draw(
        &mut self,
        builder: &mut Builder,
        world: [u32; 2],
        prepass: ([&Arc<ImageView>; 2], [f32; 2]),
        draw: impl FnOnce(&mut Builder, [u32; 2]) -> Result<(), RenderError>,
    ) -> Result<Drawn, RenderError> {
        let extent = quarter(world);
        let held = match self.pictures.take() {
            Some(held) if held.extent == extent => held,
            _ => self.pictures_at(extent)?,
        };
        self.record_depth(builder, &held, prepass)?;
        draw(builder, extent)?;
        end(builder)?;
        resolve_samples(builder, held.resolve.as_ref())?;
        if let Some((_, resolve)) = &held.deep {
            resolve_samples(builder, resolve.as_ref())?;
        }
        Ok(Drawn(held))
    }

    /// Adds what `draw` records to `drawn`, behind the same depth and with the
    /// world's own pipelines: what was read of it until here does not have
    /// that.
    ///
    /// # Errors
    ///
    /// As [`Self::record`].
    pub(crate) fn draw_more(
        &self,
        builder: &mut Builder,
        Drawn(held): &Drawn,
        draw: impl FnOnce(&mut Builder, [u32; 2]) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        let attachments = held.unlit.to_vec();
        let clears = vec![None; attachments.len()];
        begin(builder, &framebuffer(&self.resumed, attachments)?, clears)?;
        draw(builder, held.extent)?;
        end(builder)?;
        resolve_samples(builder, held.resolve.as_ref())
    }

    /// The glow of `drawn` at the setting `strength`.
    ///
    /// # Errors
    ///
    /// As [`Self::record`].
    pub(crate) fn blur(
        &mut self,
        builder: &mut Builder,
        Drawn(held): Drawn,
        strength: f32,
    ) -> Result<Glow, RenderError> {
        let extent = held.extent;
        let [(first, into_first), (second, into_second)] = &held.blurs;
        let [width, height] = extent.map(extent_f32);
        // From, into, the texels between two taps, the gain.
        for (from, into, [x, y], gain) in [
            (&held.alone, into_second, [1.5, 0.0], 1.0),
            (second, into_first, [0.0, 1.5], 1.0),
            (first, into_second, [3.0, 0.0], 1.0),
            (second, into_first, [0.0, 3.0], strength * GAIN),
        ] {
            begin(builder, into, vec![None])?;
            let push = BlurPush {
                apart: [x / width, y / height],
                gain,
            };
            full_screen(builder, &self.blur, (&from.set, push), extent)?;
            end(builder)?;
        }
        let glow = Glow {
            alone: Arc::clone(&held.alone.view),
            blurred: Arc::clone(&first.view),
        };
        self.pictures = Some(held);
        Ok(glow)
    }

    /// Begins the pass over `held.drawn`, black, with the depth of `prepass`.
    fn record_depth(
        &self,
        builder: &mut Builder,
        held: &Pictures,
        (prepass, size): ([&Arc<ImageView>; 2], [f32; 2]),
    ) -> Result<(), RenderError> {
        // Made each frame: a set kept would keep a prepass alive that its owner
        // has dropped.
        let set = self.set(self.behind.layout(), prepass, &self.nearest)?;
        let mut clears = vec![Some(ClearValue::Float([0.0; 4]))];
        clears.extend(self.lit.as_ref().map(|_| Some(ClearValue::Float([0.0; 4]))));
        clears.push(Some(ClearValue::Depth(1.0)));
        begin(builder, &held.drawn, clears)?;
        let [width, height] = held.extent.map(extent_f32);
        let push = DepthPush {
            under: [size[0] / width, size[1] / height],
        };
        full_screen(builder, &self.behind, (&set, push), held.extent)
    }

    /// The pictures of `extent` texels.
    fn pictures_at(&self, extent: [u32; 2]) -> Result<Pictures, RenderError> {
        let image = |format, samples, usage| -> Result<Arc<ImageView>, RenderError> {
            let image = Image::new(
                self.device.memory_allocator(),
                ImageCreateInfo {
                    image_type: ImageType::Dim2d,
                    format,
                    extent: [extent[0], extent[1], 1],
                    samples,
                    usage,
                    ..Default::default()
                },
                AllocationCreateInfo::default(),
            )
            .map_err(RenderError::vulkan("allocate a glow picture"))?;
            ImageView::new_default(image).map_err(RenderError::vulkan("view a glow picture"))
        };
        let picture = || -> Result<Picture, RenderError> {
            // Written by MSAA's resolve by a copy too.
            let usage =
                ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST;
            let view = image(self.colour, SampleCount::Sample1, usage)?;
            let set = self.set(self.blur.layout(), [&view], &self.linear)?;
            Ok(Picture { view, set })
        };
        let blurred = || -> Result<(Picture, Arc<Framebuffer>), RenderError> {
            let picture = picture()?;
            let framebuffer = framebuffer(&self.blurred, vec![Arc::clone(&picture.view)])?;
            Ok((picture, framebuffer))
        };
        let alone = picture()?;
        let depth = image(
            self.depth,
            self.samples,
            ImageUsage::DEPTH_STENCIL_ATTACHMENT,
        )?;
        // What is drawn into for the one-sample `view`, and the resolve into it.
        let samples = |pass: &Option<Arc<RenderPass>>, format, view: &Arc<ImageView>| {
            let Some(pass) = pass else {
                return Ok((Arc::clone(view), None));
            };
            let usage = ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC;
            let samples = image(format, self.samples, usage)?;
            let resolve = SampleResolve::new(pass, [&samples, &depth], view, None)?;
            Ok::<_, RenderError>((samples, Some(resolve)))
        };
        let (colour, resolve) = samples(&self.resolve, self.colour, &alone.view)?;
        let mut attachments = vec![Arc::clone(&colour)];
        let mut deep = None;
        if self.lit.is_some() {
            let usage =
                ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST;
            let view = image(DEEP_FORMAT, SampleCount::Sample1, usage)?;
            let (drawn, resolve) = samples(&self.resolve_deep, DEEP_FORMAT, &view)?;
            attachments.push(drawn);
            deep = Some((view, resolve));
        }
        attachments.push(Arc::clone(&depth));
        Ok(Pictures {
            extent,
            drawn: framebuffer(&self.drawn, attachments)?,
            unlit: [colour, depth],
            resolve,
            alone,
            deep,
            blurs: [blurred()?, blurred()?],
        })
    }

    /// Set 0 of `layout` over `views`, from binding 0 on.
    fn set<const N: usize>(
        &self,
        layout: &Arc<PipelineLayout>,
        views: [&Arc<ImageView>; N],
        sampler: &Arc<Sampler>,
    ) -> Result<Arc<DescriptorSet>, RenderError> {
        let layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
            context: "take the glow set layout",
            source: "the glow's shader declares no set 0".into(),
        })?;
        let writes = (0..).zip(views).map(|(binding, view)| {
            WriteDescriptorSet::image_view_sampler(binding, Arc::clone(view), Arc::clone(sampler))
        });
        DescriptorSet::new(
            self.device.descriptor_set_allocator(),
            Arc::clone(layout),
            writes,
            [],
        )
        .map_err(RenderError::vulkan("create a glow set"))
    }
}

/// The glow's extent for a world of `world` pixels.
fn quarter(world: [u32; 2]) -> [u32; 2] {
    world.map(|side| (side >> 2).max(1))
}

/// `pass`'s one subpass.
fn first_subpass(pass: &Arc<RenderPass>) -> Result<Subpass, RenderError> {
    Subpass::from(Arc::clone(pass), 0).ok_or(RenderError::Vulkan {
        context: "take the first subpass",
        source: "the glow pass has no subpass 0".into(),
    })
}

/// `glow_depth.frag` over the whole of `pass`: its depth written, its colour
/// left alone.
fn depth_pipeline(
    device: &RenderDevice,
    pass: &Arc<RenderPass>,
) -> Result<WorldPipeline, RenderError> {
    let vk = device.device();
    let stage = |name, spirv| {
        crate::shaders::entry_point(vk, name, spirv).map(PipelineShaderStageCreateInfo::new)
    };
    let stages = [
        stage("post.vert", include_bytes!("../shaders/post.vert.spv"))?,
        stage(
            "glow_depth.frag",
            include_bytes!("../shaders/glow_depth.frag.spv"),
        )?,
    ];
    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        [
            "derive the glow depth layout",
            "create the glow depth layout",
        ],
    )?;
    let subpass = first_subpass(pass)?;
    WorldPipeline::new(
        vk,
        GraphicsPipelineCreateInfo {
            stages: stages.into_iter().collect(),
            vertex_input_state: Some(VertexInputState::new()),
            input_assembly_state: Some(InputAssemblyState::default()),
            viewport_state: Some(ViewportState::default()),
            rasterization_state: Some(RasterizationState::default()),
            depth_stencil_state: Some(DepthStencilState {
                depth: Some(DepthState {
                    write_enable: true,
                    compare_op: CompareOp::Always,
                }),
                ..Default::default()
            }),
            color_blend_state: Some(ColorBlendState::with_attachment_states(
                subpass.num_color_attachments(),
                ColorBlendAttachmentState {
                    color_write_mask: ColorComponents::empty(),
                    ..Default::default()
                },
            )),
            dynamic_state: [DynamicState::Viewport].into_iter().collect(),
            subpass: Some(subpass.into()),
            ..GraphicsPipelineCreateInfo::layout(layout)
        },
    )
    .map_err(RenderError::vulkan("create the glow depth pipeline"))
}

/// The width and height of the level `view` shows.
fn level_extent(view: &ImageView) -> [u32; 2] {
    let level = view.subresource_range().mip_levels.start;
    let [width, height, _] = view.image().extent();
    [width, height].map(|side| side.checked_shr(level).unwrap_or(0).max(1))
}

/// The framebuffer of `pass` over `attachments`, as large as the smallest:
/// vulkano's own choice is the image's first level, whichever a view shows.
fn framebuffer(
    pass: &Arc<RenderPass>,
    attachments: Vec<Arc<ImageView>>,
) -> Result<Arc<Framebuffer>, RenderError> {
    let sizes = attachments.iter().map(|view| level_extent(view));
    let extent = sizes.reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1])]);
    Framebuffer::new(
        Arc::clone(pass),
        FramebufferCreateInfo {
            extent: extent.unwrap_or_default(),
            attachments,
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create a glow framebuffer"))
}

/// Begins the pass over `framebuffer`.
fn begin(
    builder: &mut Builder,
    framebuffer: &Arc<Framebuffer>,
    clear_values: Vec<Option<ClearValue>>,
) -> Result<(), RenderError> {
    builder
        .begin_render_pass(
            RenderPassBeginInfo {
                clear_values,
                ..RenderPassBeginInfo::framebuffer(Arc::clone(framebuffer))
            },
            SubpassBeginInfo {
                contents: SubpassContents::Inline,
                ..SubpassBeginInfo::default()
            },
        )
        .map(|_| ())
        .map_err(RenderError::vulkan("begin a glow pass"))
}

/// Ends the pass [`begin`] began.
fn end(builder: &mut Builder) -> Result<(), RenderError> {
    builder
        .end_render_pass(SubpassEndInfo::default())
        .map(|_| ())
        .map_err(RenderError::vulkan("end a glow pass"))
}

/// Draws `pipeline` over `extent` texels with its one set and constants.
fn full_screen(
    builder: &mut Builder,
    pipeline: &Arc<GraphicsPipeline>,
    (set, push): (&Arc<DescriptorSet>, impl BufferContents),
    extent: [u32; 2],
) -> Result<(), RenderError> {
    let viewport = Viewport {
        offset: [0.0, 0.0],
        extent: extent.map(extent_f32),
        depth_range: 0.0..=1.0,
    };
    let (layout, set) = (pipeline.layout(), Arc::clone(set));
    builder
        .set_viewport(0, [viewport].into_iter().collect())
        .map_err(RenderError::vulkan("set the glow viewport"))?
        .bind_pipeline_graphics(Arc::clone(pipeline))
        .map_err(RenderError::vulkan("bind a glow pipeline"))?
        .bind_descriptor_sets(PipelineBindPoint::Graphics, Arc::clone(layout), 0, set)
        .map_err(RenderError::vulkan("bind a glow set"))?
        .push_constants(Arc::clone(layout), 0, push)
        .map_err(RenderError::vulkan("push the glow constants"))?;
    // SAFETY: a full-screen triangle from `gl_VertexIndex` (`fxaa.vert`,
    // `post.vert`): no vertex buffer is read; none of the set's images is an
    // attachment of the open pass.
    unsafe { builder.draw(3, 1, 0, 0) }.map_err(RenderError::vulkan("record a glow draw"))?;
    Ok(())
}

#[cfg(test)]
#[path = "glow/tests.rs"]
mod tests;
