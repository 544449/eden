//! Rendering to an offscreen image and reading the pixels back.
//!
//! This is the smallest complete path through the renderer: allocator, vertex
//! and index buffers, a graphics pipeline built from checked-in SPIR-V,
//! a render pass onto an offscreen `Image`, a draw, `copy_image_to_buffer`
//! and a host read of the result.
//!
//! # Why it matters more than "hello triangle"
//!
//! It needs **no display server**, so it runs on a headless CI runner against a
//! software ICD, which a swapchain never will. And because it reads its own
//! pixels back it is where the renderer's regression harness starts: a
//! pass can be rendered offscreen and compared against a
//! recorded expectation, which is the only mechanism that makes *"behaviour
//! compatible"* checkable for the renderer.
//!
//! That is why the target is [`OffscreenTarget`], separate from the quad that
//! happens to be the first thing drawn into it. [`crate::ui`]'s pass is the
//! second, and it is tested through this same target with no window.
//!
//! # What it deliberately does not use
//!
//! Triangle list, not triangle fan; no constant-alpha blend factor; no non-zero
//! sampler mip LOD bias; no non-identity image-view swizzle; every vertex
//! attribute inside the binding stride. Each of those is a portability-subset
//! capability that [`crate::capability::CapabilityProfile::floor`] does not
//! grant, so avoiding them is what lets these passes build on the strictest
//! device Eden targets rather than only on desktop Vulkan.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferUsage, Subbuffer},
    command_buffer::{
        AutoCommandBufferBuilder, CommandBufferUsage, CopyImageToBufferInfo,
        PrimaryAutoCommandBuffer, RenderPassBeginInfo, SubpassBeginInfo, SubpassContents,
        SubpassEndInfo,
    },
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::{ClearValue, Format},
    image::{Image, ImageCreateInfo, ImageType, ImageUsage, view::ImageView},
    memory::allocator::AllocationCreateInfo,
    pipeline::{
        DynamicState, GraphicsPipeline, Pipeline, PipelineBindPoint, PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{ColorBlendAttachmentState, ColorBlendState},
            input_assembly::InputAssemblyState,
            multisample::MultisampleState,
            rasterization::RasterizationState,
            vertex_input::{Vertex, VertexDefinition},
            viewport::{Viewport, ViewportState},
        },
    },
    render_pass::{Framebuffer, FramebufferCreateInfo, Subpass},
    sync::GpuFuture,
};

use crate::{
    device::RenderDevice,
    error::RenderError,
    shaders::{QUAD_FRAG, QUAD_VERT, entry_point},
    texture::{MipChain, RGBA8_TEXEL_SIZE, linear_clamped_sampler, upload_rgba8},
    vertex::QuadVertex,
};

/// The four corners, as two triangles. Fans would need `triangleFans`.
const QUAD_VERTICES: [QuadVertex; 4] = [
    QuadVertex {
        position: [-1.0, -1.0],
        tex_coord: [0.0, 0.0],
    },
    QuadVertex {
        position: [1.0, -1.0],
        tex_coord: [1.0, 0.0],
    },
    QuadVertex {
        position: [1.0, 1.0],
        tex_coord: [1.0, 1.0],
    },
    QuadVertex {
        position: [-1.0, 1.0],
        tex_coord: [0.0, 1.0],
    },
];

/// Two triangles covering the whole target.
const QUAD_INDICES: [u32; 6] = [0, 1, 2, 2, 3, 0];

/// The offscreen target's format. `UNORM` and not `_SRGB`: see the private
/// `texture` module's docs, and [`crate::swapchain`]'s format selection.
pub const OFFSCREEN_FORMAT: Format = Format::R8G8B8A8_UNORM;

/// Where [`OffscreenTarget::finish_timed`]'s host time went.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FinishTimes {
    /// Ending the pass, recording the readback copy, and vulkano's
    /// `build()` (its tracked commands' barriers resolved and replayed).
    pub build: std::time::Duration,
    /// Submitting and waiting on the fence: the GPU's frame, less what ran
    /// while the host still recorded (nothing: the submit is last).
    pub submit_and_wait: std::time::Duration,
    /// Mapping the readback buffer and copying the texels out.
    pub read: std::time::Duration,
}

/// What [`OffscreenTarget::finish_after`] asks for what the finish of a frame
/// takes from outside its picture, between the world's pass and the finish:
/// given the world's colour and depth attachments.
type MarkersApart<'a> = &'a mut dyn FnMut(
    &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    [&Arc<ImageView>; 2],
) -> Result<crate::marker_layer::Apart, RenderError>;

/// Day and Night's finish and the bars and arrows over it.
type FinishStage = OffscreenDesat<(
    crate::render_scale::DayFinishPass,
    crate::render_scale::MarkerOverPass,
)>;

/// An offscreen colour target that can be rendered into and read back.
///
/// The regression harness. A pass is built against
/// [`OffscreenTarget::subpass`] and its draws are recorded between
/// [`OffscreenTarget::begin`] and [`OffscreenTarget::finish`].
#[derive(Debug)]
pub struct OffscreenTarget {
    device: RenderDevice,
    extent: [u32; 2],
    subpass: Subpass,
    framebuffer: Arc<Framebuffer>,
    image: Arc<Image>,
    readback: Subbuffer<[u8]>,
    /// The depth attachment's format, or `None` for a colour-only target.
    ///
    /// Present so [`OffscreenTarget::begin`] can supply the right number of
    /// clear values — a render pass takes one per attachment, in order.
    depth: Option<Format>,
    /// The client's FXAA pass from the world's image into `image`
    /// ([`OffscreenTarget::with_depth_aa`]), run when the target finishes.
    fxaa: Option<OffscreenFxaa>,
    /// An MSAA target's LOAD twin over the same attachments, where
    /// untracked runs execute ([`OffscreenTarget::untracked_phase`]).
    twin: Option<(Arc<Framebuffer>, Subpass)>,
    /// An MSAA target's only resolve
    /// ([`crate::untracked::resolve_samples`]), at the finish and before a
    /// refraction copy.
    resolve: Option<crate::untracked::SampleResolve>,
    /// The world's extent (`crate::render_scale`), `extent` at one
    /// scale.
    world_extent: [u32; 2],
    /// An MSAA target's one-sample resolve, which the twin copies
    /// for the refraction passes.
    resolved: Option<Arc<ImageView>>,
    /// [`OffscreenTarget::set_tint`]'s tint and its pass,
    /// made at the first tinted finish.
    desat: std::sync::Mutex<(Option<crate::post::PostTint>, Option<OffscreenDesat>)>,
    /// [`OffscreenTarget::set_day_finish`]'s finish and its pass, which draws
    /// the tint too.
    day_finish: std::sync::Mutex<(Option<crate::day_finish::DayFinish>, Option<FinishStage>)>,
    /// [`OffscreenTarget::set_finish_inputs`]'s.
    finish_inputs: crate::render_scale::FinishInputs,
    /// [`OffscreenTarget::set_motion_blur`]'s blur and its
    /// pass, made at the first blurred finish.
    motion_blur: std::sync::Mutex<(
        Option<crate::post::PostMotionBlur>,
        Option<crate::motion_blur::MotionBlurPass>,
    )>,
    /// [`OffscreenTarget::set_distort`]'s distortion and its pass, made at
    /// the first distorted finish.
    distort: std::sync::Mutex<(
        Option<crate::post::PostDistort>,
        Option<crate::distort::DistortPass>,
    )>,
}

/// The death tint's pass, last before the readback: the
/// read-back image copied into `copy`, then drawn back over it desaturated
/// (`DownsamplePass` at 1:1), or Day and Night's finish (`DayFinishPass`)
/// with the tint in it.
#[derive(Debug)]
struct OffscreenDesat<P = crate::render_scale::DownsamplePass> {
    copy: Arc<ImageView>,
    framebuffer: Arc<Framebuffer>,
    pass: P,
}

impl<P> OffscreenDesat<P> {
    /// The pass `make` builds, over `image` (`extent`).
    fn new(
        device: &RenderDevice,
        image: &Arc<Image>,
        extent: [u32; 2],
        make: impl FnOnce(&RenderDevice, &Subpass) -> Result<P, RenderError>,
    ) -> Result<Self, RenderError> {
        let copy = Image::new(
            device.memory_allocator(),
            ImageCreateInfo {
                image_type: ImageType::Dim2d,
                format: OFFSCREEN_FORMAT,
                extent: [extent[0], extent[1], 1],
                usage: ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .map_err(RenderError::vulkan("allocate the death tint's copy"))?;
        let copy = ImageView::new_default(copy)
            .map_err(RenderError::vulkan("view the death tint's copy"))?;
        let render_pass = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                color: {
                    format: OFFSCREEN_FORMAT,
                    samples: 1,
                    load_op: DontCare,
                    store_op: Store,
                },
            },
            pass: { color: [color], depth_stencil: {} },
        )
        .map_err(RenderError::vulkan("create the death tint pass"))?;
        let subpass = Subpass::from(Arc::clone(&render_pass), 0).ok_or(RenderError::Vulkan {
            context: "take the first subpass",
            source: "the death tint pass has no subpass 0".into(),
        })?;
        let framebuffer = Framebuffer::new(
            render_pass,
            FramebufferCreateInfo {
                attachments: vec![
                    ImageView::new_default(Arc::clone(image))
                        .map_err(RenderError::vulkan("view the read-back image"))?,
                ],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the death tint framebuffer"))?;
        Ok(Self {
            copy,
            framebuffer,
            pass: make(device, &subpass)?,
        })
    }

    /// Copies `image` and draws it back through `draw`, which records the
    /// pass from the copy.
    fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        image: &Arc<Image>,
        draw: impl FnOnce(
            &mut P,
            &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
            &Arc<ImageView>,
        ) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        builder
            .copy_image(vulkano::command_buffer::CopyImageInfo::images(
                Arc::clone(image),
                Arc::clone(self.copy.image()),
            ))
            .map_err(RenderError::vulkan("copy the frame for the death tint"))?;
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None],
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(&self.framebuffer))
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the death tint pass"))?;
        draw(&mut self.pass, builder, &self.copy)?;
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the death tint pass"))?;
        Ok(())
    }
}

/// An FXAA target's second pass: from `world` into the read-back
/// image. Under a render scale, `first` runs FXAA at
/// the world's extent from the world into `world` (here the post image), and
/// this pass is the downsample.
#[derive(Debug)]
struct OffscreenFxaa {
    pass: std::sync::Mutex<PostAa>,
    framebuffer: Arc<Framebuffer>,
    world: Arc<ImageView>,
    first: Option<Box<Self>>,
}

/// The post pass an offscreen target ends with.
#[derive(Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "one per offscreen target, made once and never moved"
)]
enum PostAa {
    /// The client's FXAA.
    Fxaa(crate::fxaa::FxaaPass),
    /// The render scale's downsample, in FXAA's place.
    Downsample(crate::render_scale::DownsamplePass),
}

impl OffscreenFxaa {
    /// The pass (after `first`), after the world's has ended, over its
    /// framebuffer's extent.
    fn record(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    ) -> Result<(), RenderError> {
        if let Some(first) = self.first.as_ref() {
            first.record(builder)?;
        }
        let extent = self.framebuffer.extent();
        let mut pass = self
            .pass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None],
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(&self.framebuffer))
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the offscreen FXAA pass"))?;
        match &mut *pass {
            PostAa::Fxaa(fxaa) => fxaa.record(builder, extent, &self.world)?,
            PostAa::Downsample(pass) => pass.record(builder, extent, &self.world)?,
        }
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the offscreen FXAA pass"))?;
        Ok(())
    }
}

impl OffscreenTarget {
    /// Allocates a target of `extent` texels in [`OFFSCREEN_FORMAT`].
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if `extent` is large enough that its
    /// readback size overflows `usize`, and [`RenderError::Vulkan`] for any
    /// allocation failure.
    pub fn new(device: &RenderDevice, extent: [u32; 2]) -> Result<Self, RenderError> {
        let render_pass = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                color: {
                    format: OFFSCREEN_FORMAT,
                    samples: 1,
                    load_op: Clear,
                    store_op: Store,
                },
            },
            pass: { color: [color], depth_stencil: {} },
        )
        .map_err(RenderError::vulkan("create the offscreen render pass"))?;

        let image = colour_image(device, extent)?;

        let view = ImageView::new_default(Arc::clone(&image))
            .map_err(RenderError::vulkan("create the offscreen target view"))?;

        let framebuffer = Framebuffer::new(
            Arc::clone(&render_pass),
            FramebufferCreateInfo {
                attachments: vec![view],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the offscreen framebuffer"))?;

        let subpass = Subpass::from(render_pass, 0).ok_or(RenderError::Vulkan {
            context: "take the first subpass",
            source: "the render pass has no subpass 0".into(),
        })?;

        let readback = readback_buffer(device, extent)?;

        Ok(Self {
            device: device.clone(),
            extent,
            subpass,
            framebuffer,
            image,
            readback,
            depth: None,
            fxaa: None,
            twin: None,
            resolve: None,
            world_extent: extent,
            resolved: None,
            desat: std::sync::Mutex::new((None, None)),
            day_finish: std::sync::Mutex::new((None, None)),
            finish_inputs: crate::render_scale::FinishInputs::default(),
            motion_blur: std::sync::Mutex::new((None, None)),
            distort: std::sync::Mutex::new((None, None)),
        })
    }

    /// A target of `extent` texels with a **depth attachment** beside the
    /// colour one.
    ///
    /// # Why this is a second constructor and not a flag on
    /// [`OffscreenTarget::new`]
    ///
    /// vulkano 0.35.2 **rejects** a pipeline whose subpass has a
    /// depth/stencil attachment while its `depth_stencil_state` is `None`
    /// (`pipeline/graphics/mod.rs`,
    /// `VUID-VkGraphicsPipelineCreateInfo-renderPass-06043`). Eight pipeline
    /// builds in this crate — [`OffscreenQuad`]'s and every
    /// [`UiPass::new`](crate::ui::UiPass::new) against an offscreen subpass —
    /// set no depth state, correctly, because their subpass has no depth
    /// attachment. Adding depth to `new`'s render pass would break all eight
    /// **at runtime, not at compile time**: eight `ValidationError`s and a
    /// failing GPU suite, on a change that looks like it only adds an
    /// attachment.
    ///
    /// A second constructor means the existing passes cannot acquire a depth
    /// attachment by accident.
    ///
    /// `store_op: Store` for depth: the OIT passes load it again.
    ///
    /// # Errors
    ///
    /// [`RenderError::NoDepthFormat`] if the device supports no depth-only
    /// format, [`RenderError::TextureSizeMismatch`] if the readback size
    /// overflows `usize`, and [`RenderError::Vulkan`] for any allocation
    /// failure.
    pub fn with_depth(device: &RenderDevice, extent: [u32; 2]) -> Result<Self, RenderError> {
        let depth_format = device.depth_format()?;

        let render_pass = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                color: {
                    format: OFFSCREEN_FORMAT,
                    samples: 1,
                    load_op: Clear,
                    store_op: Store,
                },
                depth: {
                    format: depth_format,
                    samples: 1,
                    load_op: Clear,
                    // Stored: the OIT passes (`crate::oit`) end this pass and
                    // load the depth again.
                    store_op: Store,
                },
            },
            pass: { color: [color], depth_stencil: {depth} },
        )
        .map_err(RenderError::vulkan(
            "create the offscreen depth render pass",
        ))?;

        let image = colour_image(device, extent)?;
        let colour_view = ImageView::new_default(Arc::clone(&image))
            .map_err(RenderError::vulkan("create the offscreen target view"))?;

        let depth_image = Image::new(
            device.memory_allocator(),
            ImageCreateInfo {
                image_type: ImageType::Dim2d,
                format: depth_format,
                extent: [extent[0], extent[1], 1],
                // Copied by the OIT pair pass (`crate::oit`, the depth copy).
                usage: ImageUsage::DEPTH_STENCIL_ATTACHMENT | ImageUsage::TRANSFER_SRC,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .map_err(RenderError::vulkan("allocate the depth attachment"))?;

        let depth_view = ImageView::new_default(depth_image)
            .map_err(RenderError::vulkan("create the depth attachment view"))?;

        let framebuffer = Framebuffer::new(
            Arc::clone(&render_pass),
            FramebufferCreateInfo {
                // Attachment order matters: it is the order the render pass
                // declares, and the order `begin` supplies clear values in.
                attachments: vec![colour_view, depth_view],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan(
            "create the offscreen depth framebuffer",
        ))?;

        let subpass = Subpass::from(render_pass, 0).ok_or(RenderError::Vulkan {
            context: "take the first subpass",
            source: "the render pass has no subpass 0".into(),
        })?;

        Ok(Self {
            device: device.clone(),
            extent,
            subpass,
            framebuffer,
            image,
            readback: readback_buffer(device, extent)?,
            depth: Some(depth_format),
            fxaa: None,
            twin: None,
            resolve: None,
            world_extent: extent,
            resolved: None,
            desat: std::sync::Mutex::new((None, None)),
            day_finish: std::sync::Mutex::new((None, None)),
            finish_inputs: crate::render_scale::FinishInputs::default(),
            motion_blur: std::sync::Mutex::new((None, None)),
            distort: std::sync::Mutex::new((None, None)),
        })
    }

    /// [`OffscreenTarget::with_depth`] drawn under the anti-aliasing `mode`
    /// (`crate::antialias`): MSAA renders into N samples resolved into the
    /// read-back image; FXAA renders into a sampled image the client's pass
    /// ([`crate::fxaa`]) reads into the read-back image when the target
    /// finishes. The OIT pair needs a one-sample target, so a multisampled
    /// one has none (its `OffscreenTarget::attachments` are three).
    ///
    /// # Errors
    ///
    /// As [`OffscreenTarget::with_depth`], and the FXAA pass's.
    pub fn with_depth_aa(
        device: &RenderDevice,
        extent: [u32; 2],
        mode: crate::antialias::AntiAlias,
    ) -> Result<Self, RenderError> {
        Self::with_depth_aa_scaled(device, extent, mode, crate::render_scale::RenderScale::Off)
    }

    /// [`OffscreenTarget::with_depth_aa`] whose world draws at
    /// `scale` ([`OffscreenTarget::world_extent`], `crate::render_scale`):
    /// into its own colour and depth (MSAA resolving there), boxed into the
    /// read-back image when the target finishes (after FXAA at the
    /// world's extent).
    ///
    /// # Errors
    ///
    /// As [`OffscreenTarget::with_depth_aa`].
    #[allow(
        clippy::too_many_lines,
        reason = "one target per mode and scale, in one place"
    )]
    pub fn with_depth_aa_scaled(
        device: &RenderDevice,
        extent: [u32; 2],
        mode: crate::antialias::AntiAlias,
        scale: crate::render_scale::RenderScale,
    ) -> Result<Self, RenderError> {
        use crate::antialias::{SampleOps, resolving_pass, samples_for};
        let samples = samples_for(device, mode);
        let mut target = Self::with_depth(device, extent)?;
        let world_extent = scale.world_extent(extent, device.max_texture_side());
        let scaled = world_extent != extent;
        target.world_extent = world_extent;
        let depth_format = device.depth_format()?;
        let image_view = |image: Arc<Image>| {
            ImageView::new_default(image).map_err(RenderError::vulkan("view an offscreen image"))
        };
        let attachment = |format, samples, usage| {
            Image::new(
                device.memory_allocator(),
                ImageCreateInfo {
                    image_type: ImageType::Dim2d,
                    format,
                    extent: [world_extent[0], world_extent[1], 1],
                    samples,
                    usage,
                    ..Default::default()
                },
                AllocationCreateInfo::default(),
            )
            .map_err(RenderError::vulkan("allocate an offscreen attachment"))
        };
        // The world's own one-sample colour: sampled by the post pass,
        // blitted from by the refraction's scene copy (`crate::oit`).
        let world_colour = || {
            image_view(attachment(
                OFFSCREEN_FORMAT,
                vulkano::image::SampleCount::Sample1,
                ImageUsage::COLOR_ATTACHMENT
                    | ImageUsage::SAMPLED
                    | ImageUsage::TRANSFER_SRC
                    | ImageUsage::TRANSFER_DST,
            )?)
        };
        // The pass after the world's, from its colour into `image`.
        // One pass from `world` into `image`: the downsample, else FXAA.
        let post_stage = |world: Arc<ImageView>, image: &Arc<Image>, downsample: bool| {
            let pass = vulkano::single_pass_renderpass!(
                Arc::clone(device.device()),
                attachments: {
                    color: {
                        format: OFFSCREEN_FORMAT,
                        samples: 1,
                        load_op: DontCare,
                        store_op: Store,
                    },
                },
                pass: { color: [color], depth_stencil: {} },
            )
            .map_err(RenderError::vulkan("create the offscreen FXAA pass"))?;
            let subpass = Subpass::from(Arc::clone(&pass), 0).ok_or(RenderError::Vulkan {
                context: "take the first subpass",
                source: "the FXAA pass has no subpass 0".into(),
            })?;
            let post = if downsample {
                PostAa::Downsample(crate::render_scale::DownsamplePass::new(device, &subpass)?)
            } else {
                PostAa::Fxaa(crate::fxaa::FxaaPass::new(device, &subpass)?)
            };
            let framebuffer = Framebuffer::new(
                pass,
                FramebufferCreateInfo {
                    attachments: vec![image_view(Arc::clone(image))?],
                    ..Default::default()
                },
            )
            .map_err(RenderError::vulkan("create the FXAA framebuffer"))?;
            Ok::<_, RenderError>(OffscreenFxaa {
                pass: std::sync::Mutex::new(post),
                framebuffer,
                world,
                first: None,
            })
        };
        // The passes after the world: FXAA; under a render scale the
        // downsample, after FXAA at the world's extent into a post
        // image.
        let post_pass = |world: Arc<ImageView>, image: &Arc<Image>| {
            if !scaled {
                return post_stage(world, image, false);
            }
            if !mode.post_pass() {
                return post_stage(world, image, true);
            }
            let post = world_colour()?;
            let first = post_stage(world, post.image(), false)?;
            let mut last = post_stage(post, image, true)?;
            last.first = Some(Box::new(first));
            Ok(last)
        };
        if samples != vulkano::image::SampleCount::Sample1 {
            // Kept, and a Resumed twin: the untracked runs break the pass
            // (`untracked::TwinPhase`); neither resolves, the
            // resolve pass does, once.
            let formats = (OFFSCREEN_FORMAT, depth_format);
            let pass = resolving_pass(device, formats, samples, SampleOps::Kept, None)?;
            let twin_pass = resolving_pass(device, formats, samples, SampleOps::Resumed, None)?;
            let resolve_pass =
                resolving_pass(device, formats, samples, SampleOps::Resumed, Some(false))?;
            // Scaled, the resolve is the world's own image.
            let resolved = if scaled {
                world_colour()?
            } else {
                image_view(Arc::clone(&target.image))?
            };
            // Copyable: the colour's resolve by a copy.
            let sample_colour = image_view(attachment(
                OFFSCREEN_FORMAT,
                samples,
                ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC,
            )?)?;
            // Copyable.
            let sample_depth = image_view(attachment(
                depth_format,
                samples,
                ImageUsage::DEPTH_STENCIL_ATTACHMENT | ImageUsage::TRANSFER_SRC,
            )?)?;
            target.resolve = Some(crate::untracked::SampleResolve::new(
                &resolve_pass,
                [&sample_colour, &sample_depth],
                &resolved,
                None,
            )?);
            let attachments = vec![sample_colour, sample_depth];
            if scaled {
                target.fxaa = Some(post_pass(Arc::clone(&resolved), &target.image)?);
            }
            target.resolved = Some(resolved);
            target.framebuffer = Framebuffer::new(
                Arc::clone(&pass),
                FramebufferCreateInfo {
                    attachments: attachments.clone(),
                    ..Default::default()
                },
            )
            .map_err(RenderError::vulkan("create the offscreen MSAA framebuffer"))?;
            let twin = Framebuffer::new(
                Arc::clone(&twin_pass),
                FramebufferCreateInfo {
                    attachments,
                    ..Default::default()
                },
            )
            .map_err(RenderError::vulkan("create the offscreen MSAA twin"))?;
            let twin_subpass = Subpass::from(twin_pass, 0).ok_or(RenderError::Vulkan {
                context: "take the first subpass",
                source: "the MSAA twin has no subpass 0".into(),
            })?;
            target.twin = Some((twin, twin_subpass));
            target.subpass = Subpass::from(pass, 0).ok_or(RenderError::Vulkan {
                context: "take the first subpass",
                source: "the MSAA pass has no subpass 0".into(),
            })?;
        } else if mode.post_pass() || scaled {
            // The world draws into `world`; the pass reads it into `image`.
            let world = world_colour()?;
            let mut attachments = target.framebuffer.attachments().to_vec();
            if let Some(colour) = attachments.first_mut() {
                *colour = Arc::clone(&world);
            }
            // And a depth of the world's size (copied by the OIT
            // pair).
            if scaled && let Some(depth) = attachments.get_mut(1) {
                *depth = image_view(attachment(
                    depth_format,
                    vulkano::image::SampleCount::Sample1,
                    ImageUsage::DEPTH_STENCIL_ATTACHMENT | ImageUsage::TRANSFER_SRC,
                )?)?;
            }
            target.framebuffer = Framebuffer::new(
                Arc::clone(target.subpass.render_pass()),
                FramebufferCreateInfo {
                    attachments,
                    ..Default::default()
                },
            )
            .map_err(RenderError::vulkan("create the offscreen FXAA framebuffer"))?;
            target.fxaa = Some(post_pass(world, &target.image)?);
        }
        if samples == vulkano::image::SampleCount::Sample1 {
            target.one_sample_twin(depth_format)?;
        }
        Ok(target)
    }

    /// A one-sample target's LOAD twin over its attachments, for
    /// a frame with no OIT pair (`EDEN_OIT=0`): its untracked runs execute
    /// there, and its refraction passes copy the colour attachment
    /// ([`OffscreenTarget::untracked_phase`]).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pass or framebuffer failure.
    fn one_sample_twin(&mut self, depth_format: Format) -> Result<(), RenderError> {
        let device = &self.device;
        let pass = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                color: { format: OFFSCREEN_FORMAT, samples: 1, load_op: Load, store_op: Store },
                depth: { format: depth_format, samples: 1, load_op: Load, store_op: Store },
            },
            pass: { color: [color], depth_stencil: {depth} },
        )
        .map_err(RenderError::vulkan(
            "create the offscreen one-sample twin pass",
        ))?;
        let attachments = self.framebuffer.attachments().to_vec();
        self.resolved = attachments.first().cloned();
        let twin = Framebuffer::new(
            Arc::clone(&pass),
            FramebufferCreateInfo {
                attachments,
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the offscreen one-sample twin"))?;
        let subpass = Subpass::from(pass, 0).ok_or(RenderError::Vulkan {
            context: "take the first subpass",
            source: "the one-sample twin has no subpass 0".into(),
        })?;
        self.twin = Some((twin, subpass));
        Ok(())
    }

    /// An MSAA target's untracked-run phase (its pass has no OIT
    /// pair), `None` on a one-sample target. With `scene_copy`, the refraction passes run in
    /// it over a copy of its resolve.
    pub(crate) fn untracked_phase(
        &self,
        scene_copy: Option<Arc<ImageView>>,
    ) -> Option<crate::untracked::TwinPhase> {
        self.twin
            .as_ref()
            .map(|(framebuffer, subpass)| crate::untracked::TwinPhase {
                framebuffer: Arc::clone(framebuffer),
                subpass: subpass.clone(),
                copy: self.resolved.clone().zip(scene_copy),
                resolve: self.resolve.clone(),
            })
    }

    /// The extent the world draws at (its viewport, depth and
    /// MSAA samples); [`OffscreenTarget::extent`] at one scale.
    #[must_use]
    pub fn world_extent(&self) -> [u32; 2] {
        self.world_extent
    }

    /// The depth attachment's format, or `None` for a colour-only target.
    #[must_use]
    pub fn depth_format(&self) -> Option<Format> {
        self.depth
    }

    /// The colour and (with depth) depth views, in render-pass order.
    pub(crate) fn attachments(&self) -> &[Arc<ImageView>] {
        self.framebuffer.attachments()
    }

    /// The colour attachment's format.
    pub(crate) const fn colour_format() -> Format {
        OFFSCREEN_FORMAT
    }

    /// The subpass a pass drawing into this target must be built against.
    #[must_use]
    pub fn subpass(&self) -> &Subpass {
        &self.subpass
    }

    /// The client's death tint on the next finishes
    /// ([`crate::post::PostTint`]), `None` off: drawn over the read-back
    /// image last, after any post pass.
    pub fn set_tint(&mut self, tint: Option<crate::post::PostTint>) {
        self.desat
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0 = tint;
    }

    /// Day and Night's finish on the next finishes
    /// ([`crate::day_finish::DayFinish`]), `None` off: in one draw with the
    /// tint.
    pub fn set_day_finish(&mut self, finish: Option<crate::day_finish::DayFinish>) {
        self.day_finish
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0 = finish;
    }

    /// Whether the next finish is Day and Night's.
    pub(crate) fn finishes(&self) -> bool {
        self.day_finish
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0
            .is_some()
    }

    /// The camera prepass and the glow under the next finishes' picture;
    /// without the first nothing is painted.
    pub(crate) fn set_finish_inputs(&mut self, inputs: crate::render_scale::FinishInputs) {
        self.finish_inputs = inputs;
    }

    /// The client's motion blur on the next finishes
    /// ([`crate::post::PostMotionBlur`]), `None` off: drawn over the
    /// read-back image after any post pass, before the tint.
    pub fn set_motion_blur(&mut self, blur: Option<crate::post::PostMotionBlur>) {
        self.motion_blur
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0 = blur;
    }

    /// The client's distortion on the next finishes
    /// ([`crate::post::PostDistort`]), `None` off: drawn over the read-back
    /// image after the motion blur, before the tint.
    pub fn set_distort(&mut self, distort: Option<crate::post::PostDistort>) {
        self.distort
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0 = distort;
    }

    /// The target extent, in texels.
    #[must_use]
    pub fn extent(&self) -> [u32; 2] {
        self.extent
    }

    /// Starts a one-time-submit primary command buffer for this target's queue.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the command buffer cannot be allocated.
    pub fn begin_command_buffer(
        &self,
    ) -> Result<AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>, RenderError> {
        AutoCommandBufferBuilder::primary(
            self.device.command_buffer_allocator(),
            self.device.queue().queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )
        .map_err(RenderError::vulkan("begin the command buffer"))
    }

    /// Begins the render pass, clearing to `clear`, and sets a full viewport.
    ///
    /// `clear` is straight RGBA in `0.0..=1.0`, matching the target's `UNORM`
    /// format.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the commands cannot be recorded.
    pub fn begin(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        clear: [f32; 4],
    ) -> Result<(), RenderError> {
        // One clear value per attachment, in the order the render pass
        // declares them. Depth clears to 1.0, which is the far plane under
        // this crate's `0..=1` range and `LESS_OR_EQUAL` test -- no reversed-Z
        // (`camera::perspective` states why).
        let mut clear_values = vec![Some(ClearValue::Float(clear))];
        if self.depth.is_some() {
            clear_values.push(Some(ClearValue::Depth(1.0)));
        }
        // An MSAA target's resolved colour takes no clear.
        clear_values.resize(self.framebuffer.attachments().len(), None);

        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values,
                    ..RenderPassBeginInfo::framebuffer(Arc::clone(&self.framebuffer))
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the offscreen render pass"))?
            .set_viewport(0, [self.viewport()?].into_iter().collect())
            .map_err(RenderError::vulkan("set the offscreen viewport"))?;
        Ok(())
    }

    /// Ends the render pass, submits, waits, and returns the target's texels.
    ///
    /// The result is `extent[0] * extent[1] * 4` bytes of RGBA8, row-major, top
    /// row first.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any recording, submission or mapping failure.
    pub fn finish(
        &self,
        builder: AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    ) -> Result<Vec<u8>, RenderError> {
        self.finish_timed(builder, None).map(|(pixels, _)| pixels)
    }

    /// [`OffscreenTarget::finish`], stamping the readback copy's end on
    /// `gpu` (`crate::gpu_timing`), with the host time of each step.
    ///
    /// # Errors
    ///
    /// As [`OffscreenTarget::finish`].
    pub fn finish_timed(
        &self,
        builder: AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        gpu: Option<&crate::gpu_timing::GpuTimer>,
    ) -> Result<(Vec<u8>, FinishTimes), RenderError> {
        self.finish_after(
            builder,
            gpu,
            (None, &mut |_, _| Ok(crate::marker_layer::Apart::default())),
        )
    }

    /// The client's tint and Day and Night's finish over the read-back image,
    /// after FXAA / the downsample, as the window; `apart` as its finish takes
    /// it.
    fn record_tint(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        apart: crate::marker_layer::Apart,
    ) -> Result<(), RenderError> {
        let mut desat = self
            .desat
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut day = self
            .day_finish
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(finish) = day.0 {
            if day.1.is_none() {
                day.1 = Some(OffscreenDesat::new(
                    &self.device,
                    &self.image,
                    self.extent,
                    |device, subpass| {
                        Ok((
                            crate::render_scale::DayFinishPass::new(device, subpass)?,
                            crate::render_scale::MarkerOverPass::new(device, subpass)?,
                        ))
                    },
                )?);
            }
            let at = (
                self.extent,
                crate::render_scale::px_scale(self.extent, self.world_extent),
            );
            let inputs = crate::render_scale::FinishInputs {
                kept: apart.kept.or_else(|| self.finish_inputs.kept.clone()),
                ..self.finish_inputs.clone()
            };
            if let Some(stage) = day.1.as_mut() {
                stage.record(builder, &self.image, |(pass, over), builder, copy| {
                    pass.record(builder, at, copy, (finish, desat.0), &inputs)?;
                    apart.over.as_ref().map_or(Ok(()), |markers| {
                        over.record(builder, self.extent, markers, desat.0)
                    })
                })?;
            }
        } else if let Some(tint) = desat.0 {
            if desat.1.is_none() {
                desat.1 = Some(OffscreenDesat::new(
                    &self.device,
                    &self.image,
                    self.extent,
                    crate::render_scale::DownsamplePass::new,
                )?);
            }
            if let Some(stage) = desat.1.as_mut() {
                stage.record(builder, &self.image, |pass, builder, copy| {
                    pass.set_tint(Some(tint));
                    pass.record(builder, self.extent, copy)
                })?;
            }
        }
        Ok(())
    }

    /// [`OffscreenTarget::finish_timed`] whose submission waits for `before`
    /// (the scene's queued atlas uploads, `Scene::submit_queued_atlases`),
    /// joined into it. Never a fence of its own on `before`: vulkano 0.35.2
    /// submits a fence after a semaphore future with no fence
    /// (`sync/future/fence_signal.rs` `SemaphoresWait` arm), so its wait never
    /// returns. `markers` is asked only when Day and Night finishes the frame.
    ///
    /// # Errors
    ///
    /// As [`OffscreenTarget::finish`], and what `markers` returns.
    pub(crate) fn finish_after(
        &self,
        mut builder: AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        gpu: Option<&crate::gpu_timing::GpuTimer>,
        (before, markers): (Option<Box<dyn GpuFuture + Send>>, MarkersApart<'_>),
    ) -> Result<(Vec<u8>, FinishTimes), RenderError> {
        let started = std::time::Instant::now();
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the offscreen render pass"))?;
        crate::untracked::resolve_samples(&mut builder, self.resolve.as_ref())?;
        let apart = match self.attachments() {
            [colour, depth] if self.finishes() => markers(&mut builder, [colour, depth])?,
            _ => crate::marker_layer::Apart::default(),
        };
        if let Some(fxaa) = self.fxaa.as_ref() {
            fxaa.record(&mut builder)?;
        }
        // The motion blur, before the tint (as the client).
        {
            let mut blur = self
                .motion_blur
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match blur.0 {
                Some(on) => {
                    if blur.1.is_none() {
                        blur.1 = Some(crate::motion_blur::MotionBlurPass::new(
                            &self.device,
                            OFFSCREEN_FORMAT,
                        )?);
                    }
                    if let Some(pass) = blur.1.as_mut() {
                        pass.record(&mut builder, &self.image, on)?;
                    }
                }
                None => {
                    if let Some(pass) = blur.1.as_mut() {
                        pass.rest();
                    }
                }
            }
        }
        // The distortion, after the blur and before the tint.
        {
            let mut distort = self
                .distort
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(on) = distort.0 {
                if distort.1.is_none() {
                    distort.1 = Some(crate::distort::DistortPass::new(
                        &self.device,
                        OFFSCREEN_FORMAT,
                    )?);
                }
                if let Some(pass) = distort.1.as_mut() {
                    pass.record(&mut builder, &self.image, on)?;
                }
            }
        }
        self.record_tint(&mut builder, apart)?;
        // The stamp only with the finish: without it the frame is as before.
        let finished = self
            .day_finish
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0
            .is_some();
        if finished {
            crate::gpu_timing::stamp(gpu, &mut builder, "day finish")?;
        }
        builder
            .copy_image_to_buffer(CopyImageToBufferInfo::image_buffer(
                Arc::clone(&self.image),
                self.readback.clone(),
            ))
            .map_err(RenderError::vulkan("record the readback copy"))?;
        crate::gpu_timing::stamp(gpu, &mut builder, "readback copy")?;

        let command_buffer = builder
            .build()
            .map_err(RenderError::vulkan("build the command buffer"))?;
        let build = started.elapsed();

        let started = std::time::Instant::now();
        // The frame gate's queued host writes first.
        self.device.frame_gate().apply()?;
        let submitted = before
            .unwrap_or_else(|| vulkano::sync::now(Arc::clone(self.device.device())).boxed_send())
            .then_execute(Arc::clone(self.device.queue()), command_buffer)
            .map_err(RenderError::vulkan("submit the offscreen render"))?;
        // Refused, an error, not vulkano's unwrap.
        crate::submit::Submit::fenced(submitted, "flush the offscreen render")?
            .wait(None)
            .map_err(RenderError::vulkan("wait for the offscreen render"))?;
        let submit_and_wait = started.elapsed();

        let started = std::time::Instant::now();
        let mapped = self
            .readback
            .read()
            .map_err(RenderError::vulkan("map the readback buffer"))?;
        let pixels = mapped.to_vec();
        drop(mapped);
        Ok((
            pixels,
            FinishTimes {
                build,
                submit_and_wait,
                read: started.elapsed(),
            },
        ))
    }

    /// The world pass's viewport (the world's extent).
    fn viewport(&self) -> Result<Viewport, RenderError> {
        Ok(Viewport {
            offset: [0.0, 0.0],
            extent: [
                f32::from(u16_extent(self.world_extent[0])?),
                f32::from(u16_extent(self.world_extent[1])?),
            ],
            depth_range: 0.0..=1.0,
        })
    }
}

/// The offscreen check: one textured quad filling an [`OffscreenTarget`].
///
/// Built once and rendered many times, so a harness can vary the texture
/// without rebuilding a pipeline.
#[derive(Debug)]
pub struct OffscreenQuad {
    device: RenderDevice,
    target: OffscreenTarget,
    pipeline: Arc<GraphicsPipeline>,
    vertices: Subbuffer<[QuadVertex]>,
    indices: Subbuffer<[u32]>,
}

impl OffscreenQuad {
    /// Builds the pass and its target at `extent`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any allocation, shader or pipeline failure.
    pub fn new(device: &RenderDevice, extent: [u32; 2]) -> Result<Self, RenderError> {
        let target = OffscreenTarget::new(device, extent)?;
        let pipeline = build_pipeline(device, target.subpass())?;

        let vertices = crate::host_buffer::written(
            device.memory_allocator(),
            BufferUsage::VERTEX_BUFFER,
            QUAD_VERTICES,
            "allocate the quad vertex buffer",
        )?;

        let indices = crate::host_buffer::written(
            device.memory_allocator(),
            BufferUsage::INDEX_BUFFER,
            QUAD_INDICES,
            "allocate the quad index buffer",
        )?;

        Ok(Self {
            device: device.clone(),
            target,
            pipeline,
            vertices,
            indices,
        })
    }

    /// The target extent, in texels.
    #[must_use]
    pub fn extent(&self) -> [u32; 2] {
        self.target.extent()
    }

    /// Renders `texture_rgba` onto the quad and returns the target's texels.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if the texture's pixels do not match
    /// its extent, and [`RenderError::Vulkan`] for any GPU failure.
    pub fn render(
        &self,
        texture_extent: [u32; 2],
        texture_rgba: &[u8],
    ) -> Result<Vec<u8>, RenderError> {
        let mut builder = self.target.begin_command_buffer()?;

        let descriptor_set =
            self.upload_and_bind_texture(&mut builder, texture_extent, texture_rgba)?;

        self.target.begin(&mut builder, [0.0, 0.0, 0.0, 1.0])?;

        builder
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the quad pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(self.pipeline.layout()),
                0,
                descriptor_set,
            )
            .map_err(RenderError::vulkan("bind the quad descriptor set"))?
            .bind_vertex_buffers(0, self.vertices.clone())
            .map_err(RenderError::vulkan("bind the quad vertex buffer"))?
            .bind_index_buffer(self.indices.clone())
            .map_err(RenderError::vulkan("bind the quad index buffer"))?;

        // SAFETY: `draw_indexed` requires that every index in the bound index
        // buffer be a valid vertex number for the bound vertex buffer, and be
        // no greater than `max_draw_indexed_index_value`. Both hold by
        // construction and not by runtime input: the index buffer is
        // `QUAD_INDICES`, whose maximum is 3, and the vertex buffer is
        // `QUAD_VERTICES`, which has 4 entries -- asserted by the
        // `every_index_addresses_a_vertex` test below, so an edit to either
        // constant fails there rather than in a driver. `QUAD_INDICES.len()` is
        // 6 and fits `u32`. The shader safety requirements hold for the reason
        // given in `shaders::entry_point`, and the pipeline's one descriptor --
        // set 0 binding 0, a combined image sampler -- is bound immediately
        // above.
        unsafe { builder.draw_indexed(quad_index_count(), 1, 0, 0, 0) }
            .map_err(RenderError::vulkan("record the quad draw"))?;

        self.target.finish(builder)
    }

    /// Records the texture upload and builds the descriptor set that samples it.
    ///
    /// Split out of [`OffscreenQuad::render`] only for length; it has no meaning
    /// on its own and is not part of the crate's surface.
    fn upload_and_bind_texture(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        texture_extent: [u32; 2],
        texture_rgba: &[u8],
    ) -> Result<Arc<DescriptorSet>, RenderError> {
        // `Single`, and it is a decision rather than a default: the quad
        // magnifies a small texture across a whole target, and its assertions
        // are on exact byte values. A mip chain here would be levels nothing
        // samples, and any LOD above 0 would replace those bytes with an
        // average of them.
        let texture = upload_rgba8(
            &self.device,
            builder,
            texture_extent[0],
            texture_extent[1],
            texture_rgba,
            MipChain::Single,
        )?;
        let sampler = linear_clamped_sampler(&self.device)?;

        let layout = self
            .pipeline
            .layout()
            .set_layouts()
            .first()
            .ok_or(RenderError::Vulkan {
                context: "take the pipeline's descriptor set layout",
                source: "the quad pipeline layout has no set 0".into(),
            })?;

        DescriptorSet::new(
            self.device.descriptor_set_allocator(),
            Arc::clone(layout),
            [WriteDescriptorSet::image_view_sampler(0, texture, sampler)],
            [],
        )
        .map_err(RenderError::vulkan("create the quad descriptor set"))
    }
}

/// `QUAD_INDICES.len()` as a `u32`, without a runtime fallible conversion.
const fn quad_index_count() -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a 6-element const array, checked by `the_quad_is_two_triangles`"
    )]
    {
        QUAD_INDICES.len() as u32
    }
}

/// The colour attachment both constructors allocate.
fn colour_image(device: &RenderDevice, extent: [u32; 2]) -> Result<Arc<Image>, RenderError> {
    Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: OFFSCREEN_FORMAT,
            extent: [extent[0], extent[1], 1],
            // Written by MSAA's resolve by a copy too.
            usage: ImageUsage::COLOR_ATTACHMENT
                | ImageUsage::TRANSFER_SRC
                | ImageUsage::TRANSFER_DST,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate the offscreen target"))
}

/// The host-visible buffer `finish` copies the colour attachment into.
fn readback_buffer(
    device: &RenderDevice,
    extent: [u32; 2],
) -> Result<Subbuffer<[u8]>, RenderError> {
    crate::host_buffer::read_back_of(
        device.memory_allocator(),
        std::iter::repeat_n(0u8, readback_len(extent)?),
        "allocate the readback buffer",
    )
}

/// Bytes an RGBA8 image of `extent` occupies.
fn readback_len(extent: [u32; 2]) -> Result<usize, RenderError> {
    usize::try_from(extent[0])
        .ok()
        .zip(usize::try_from(extent[1]).ok())
        .and_then(|(w, h)| w.checked_mul(h))
        .and_then(|texels| texels.checked_mul(RGBA8_TEXEL_SIZE))
        .ok_or(RenderError::TextureSizeMismatch {
            width: extent[0],
            height: extent[1],
            expected: usize::MAX,
            actual: 0,
        })
}

/// Narrows an extent to something a viewport can hold exactly as an `f32`.
///
/// `u16` rather than `u32` because every `u16` converts to `f32` losslessly via
/// `From`, so no `as` cast and no `cast_precision_loss` allow is needed.
/// Vulkan's `maxViewportDimensions` floor is 4096, so this rejects nothing real.
fn u16_extent(value: u32) -> Result<u16, RenderError> {
    u16::try_from(value).map_err(|_| RenderError::Vulkan {
        context: "narrow the viewport extent",
        source: format!("extent {value} exceeds any supported viewport dimension").into(),
    })
}

fn build_pipeline(
    device: &RenderDevice,
    subpass: &Subpass,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let vk = device.device();
    let vertex = entry_point(vk, "quad.vert", QUAD_VERT)?;
    let fragment = entry_point(vk, "quad.frag", QUAD_FRAG)?;

    let vertex_input_state = QuadVertex::per_vertex()
        .definition(&vertex)
        .map_err(RenderError::vulkan("match the quad vertex layout"))?;

    let stages = [
        PipelineShaderStageCreateInfo::new(vertex),
        PipelineShaderStageCreateInfo::new(fragment),
    ];

    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        [
            "derive the quad pipeline layout",
            "create the quad pipeline layout",
        ],
    )?;

    GraphicsPipeline::new(
        Arc::clone(vk),
        crate::pipeline_cache::of(vk),
        GraphicsPipelineCreateInfo {
            stages: stages.into_iter().collect(),
            vertex_input_state: Some(vertex_input_state),
            input_assembly_state: Some(InputAssemblyState::default()),
            viewport_state: Some(ViewportState::default()),
            rasterization_state: Some(RasterizationState::default()),
            multisample_state: Some(MultisampleState::default()),
            color_blend_state: Some(ColorBlendState::with_attachment_states(
                subpass.num_color_attachments(),
                ColorBlendAttachmentState::default(),
            )),
            dynamic_state: [DynamicState::Viewport].into_iter().collect(),
            subpass: Some(subpass.clone().into()),
            ..GraphicsPipelineCreateInfo::layout(layout)
        },
    )
    .map_err(RenderError::vulkan("create the quad pipeline"))
}

#[cfg(test)]
mod tests {
    use super::{QUAD_INDICES, QUAD_VERTICES, quad_index_count, readback_len, u16_extent};

    #[test]
    fn every_index_addresses_a_vertex() {
        // The invariant the `draw_indexed` SAFETY comment rests on. If someone
        // edits either constant, this fails before the driver does something
        // undefined.
        let vertex_count = u32::try_from(QUAD_VERTICES.len()).expect("4 fits u32");
        for index in QUAD_INDICES {
            assert!(index < vertex_count, "index {index} is out of range");
        }
    }

    #[test]
    fn the_quad_is_two_triangles() {
        assert_eq!(QUAD_INDICES.len() % 3, 0);
        assert_eq!(quad_index_count(), 6);
    }

    #[test]
    fn readback_len_is_four_bytes_a_texel_and_an_overflow_is_refused() {
        assert_eq!(readback_len([3, 5]).expect("small extent"), 60);
        assert!(readback_len([u32::MAX, u32::MAX]).is_err());
        assert!(u16_extent(u32::from(u16::MAX) + 1).is_err());
    }
}
