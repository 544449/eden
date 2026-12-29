//! The water's planar reflection target: the scene seen from the camera mirrored in the sea
//! plane, drawn before the main pass and sampled by `water.frag` as `t1`.
//!
//! The target takes the sky bracket (always), the
//! terrain and the opaque props (`Scene::record_reflection`), recorded through a spare copy of the
//! mesh pass's per-record buffers (`mesh::reflect`) so the main pass's are not overwritten, with
//! the sky spliced before band 4 as in the main pass; the agents and the mip 1..4 foliage ride the
//! same record, by class (`crate::Reflected`, set from the client's gates by `eden-cli`'s
//! `map_view::upload`). The instanced mip-0 grass is not reflected (`Scene::record_reflection`
//! skips instanced parts). At Reflections detail 1 the target still takes the sky, and the terrain
//! when it is reflected, as the client's does. The pass is render-pass compatible with the scene
//! pass (same formats and, under MSAA, the same sample count, resolved into the sampled target), so
//! the sky's, the terrain's and the props' own pipelines draw in it.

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

use crate::{device::RenderDevice, error::RenderError, water::WaterPass, world_order::SkyDraw};

/// The client's target caps at reflection quality >= 1.
const MAX_WIDTH: u32 = 1024;
const MAX_HEIGHT: u32 = 512;
/// The widest aspect the client allows the target.
const MAX_ASPECT: u32 = 8;
/// A new target's colour, once: transparent black. Assumed: the client's
/// render-target texture starts zeroed.
///
/// **Not a per-frame clear.** The client's water
/// render-to-texture clears depth only. Texels no mirrored draw covers this
/// frame keep the last colour drawn there; cleared to black every frame, the
/// du/dv-perturbed lookup at the far sea read them as dark specks.
const SEED: [f32; 4] = [0.0; 4];

/// `EDEN_WATER_REFLECT=0` turns the reflection off (default ON).
#[must_use]
pub(crate) fn enabled() -> bool {
    crate::switches::on("EDEN_WATER_REFLECT")
}

/// The client's reflection target size for a `frame` extent (quality 1):
/// each side floored to a power of two and capped at 1024x512, no taller than
/// wide and no more than 8:1. `None` below 2x2, where the client makes none.
#[must_use]
pub(crate) fn client_size(frame: [u32; 2]) -> Option<[u32; 2]> {
    let [w0, h0] = frame;
    if w0 < 2 || h0 < 2 {
        return None;
    }
    let pow2_floor = |v: u32| 1_u32 << v.ilog2();
    let mut w = pow2_floor(w0).min(MAX_WIDTH);
    let mut h = pow2_floor(h0).min(MAX_HEIGHT);
    if w < h {
        h = w;
    } else if h.saturating_mul(MAX_ASPECT) < w {
        w = h.saturating_mul(MAX_ASPECT);
    }
    Some([w, h])
}

/// Records this frame's reflection (when on, with a mirrored `sky`) and binds
/// it to `water`, or unbinds it. Before the scene pass begins.
///
/// # Errors
///
/// As [`WaterReflect::record`] and [`WaterPass::set_reflection`].
pub(crate) fn record_frame(
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    frame: [u32; 2],
    reflect: Option<&mut WaterReflect>,
    water: Option<&mut WaterPass>,
    (sky, terrain, props): (
        Option<SkyDraw<'_>>,
        Option<ReflectTerrain<'_>>,
        Option<ReflectProps<'_>>,
    ),
    reflected: bool,
) -> Result<(), RenderError> {
    let Some(water) = water else {
        return Ok(());
    };
    let view = match (reflect, sky) {
        // The client renders no reflection while nothing on the map is
        // reflected: the water and whatever else samples the target (a
        // portal's technique) keep the last one. A target never drawn at this
        // size is drawn once, so nothing samples an empty one.
        (Some(reflect), Some(_))
            if enabled() && !reflected && reflect.last_view(frame).is_some() =>
        {
            reflect.last_view(frame)
        }
        (Some(reflect), Some(sky)) if enabled() => {
            reflect.record(builder, frame, Some(&sky), (terrain.as_ref(), props))?
        }
        _ => None,
    };
    water.set_reflection(view)
}

/// The props in the reflection: the scene seen from the eye and target mirrored
/// in the sea plane, drawn by [`crate::Scene::record_reflection`].
pub(crate) struct ReflectProps<'a> {
    pub(crate) scene: &'a mut crate::Scene,
    /// The mirrored eye and target.
    pub(crate) pose: crate::ScenePose,
    /// The sea plane's world z.
    pub(crate) sea: f32,
}

/// The ground in the reflection: the map's terrain seen from the mirrored eye
/// on the sky frame's rotation, with the main pass's options and environment.
#[derive(Clone, Copy)]
pub(crate) struct ReflectTerrain<'a> {
    pub(crate) scene: &'a crate::terrain::pass::TerrainScene,
    /// The mirrored eye.
    pub(crate) eye: [f32; 3],
    pub(crate) options: [f32; 4],
    pub(crate) env: crate::light::TerrainEnv,
    /// The sea's world z this frame (`None`: no clip). The
    /// client's water render-to-texture clips the
    /// reflection at `{0, 0, -1, sea + 1}`: ground under the water is not
    /// mirrored ([`SEA_CLIP_MARGIN`]).
    pub(crate) sea: Option<f32>,
}

/// The clip plane's `d`: the sea level + 1.
pub(crate) const SEA_CLIP_MARGIN: f32 = 1.0;

/// The colour target and the framebuffer over it at one size.
struct Target {
    extent: [u32; 2],
    colour: Arc<ImageView>,
    /// Under the seeding pass (colour and depth cleared): the first record.
    framebuffer: Arc<Framebuffer>,
    /// Under the per-frame pass (colour loaded, depth cleared).
    kept: Arc<Framebuffer>,
    /// The same attachments under the twin pass.
    twin: Arc<Framebuffer>,
    /// Under MSAA, the samples' resolve into `colour`.
    resolve: Option<crate::untracked::SampleResolve>,
    /// Whether a record has seeded the colour ([`SEED`]).
    seeded: bool,
}

/// The reflection pass and its target.
pub(crate) struct WaterReflect {
    device: RenderDevice,
    /// The seeding pass: a new target's first record clears its colour.
    pass: Arc<RenderPass>,
    /// The per-frame pass: the colour loaded, the depth cleared ([`SEED`]).
    kept: Arc<RenderPass>,
    /// The pass's LOAD twin: the props' untracked runs execute in it
    /// ([`crate::untracked::TwinPhase`]).
    twin: Arc<RenderPass>,
    colour_format: Format,
    depth_format: Format,
    /// The world pass's sample count (`crate::antialias`): the sky's, the
    /// terrain's and the props' pipelines are built for it, so this pass
    /// draws at it too (resolving nothing, as the world's passes),
    /// and `resolve` writes `Target::colour`.
    samples: SampleCount,
    /// Under MSAA, the resolve pass ([`crate::untracked::resolve_samples`]).
    resolve: Option<Arc<RenderPass>>,
    target: Option<Target>,
}

impl std::fmt::Debug for WaterReflect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WaterReflect").finish_non_exhaustive()
    }
}

impl WaterReflect {
    /// The pass for a scene render pass of `colour` and `depth` formats,
    /// shaped as `world`, the subpass the world's pipelines are built for.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the render pass cannot be created.
    pub(crate) fn new(
        device: &RenderDevice,
        colour: Format,
        depth_format: Format,
        world: &Subpass,
    ) -> Result<Self, RenderError> {
        let samples = crate::antialias::subpass_samples(world);
        let ([pass, kept, twin], resolve) = passes(device, (colour, depth_format), samples)?;
        Ok(Self {
            device: device.clone(),
            pass,
            kept,
            twin,
            colour_format: colour,
            depth_format,
            samples,
            resolve,
            target: None,
        })
    }

    /// This pass shaped as `world` (the world pass's new count); the target
    /// is allocated again at the next record.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a render pass cannot be created.
    pub(crate) fn set_subpass(&mut self, world: &Subpass) -> Result<(), RenderError> {
        let samples = crate::antialias::subpass_samples(world);
        if samples != self.samples {
            ([self.pass, self.kept, self.twin], self.resolve) = passes(
                &self.device,
                (self.colour_format, self.depth_format),
                samples,
            )?;
            self.samples = samples;
            self.target = None;
        }
        Ok(())
    }

    /// The reflection's seeding pass, its per-frame pass and its LOAD twin,
    /// where the world's pipelines draw.
    #[cfg(test)]
    pub(crate) fn passes(&self) -> [&Arc<RenderPass>; 3] {
        [&self.pass, &self.kept, &self.twin]
    }
}

/// The reflection's seeding pass, its per-frame pass (colour loaded, depth
/// cleared: [`SEED`]) and its LOAD twin at `samples`: one sample as before,
/// or the world's N resolving into the sampled colour (and, with
/// MSAA) resolving nothing, as the world pass, with the colour's resolve
/// pass beside them;
/// [`crate::antialias::resolving_pass`]). Under MSAA the N-sample colour is
/// stored, so it carries the last frame's texels into the next. The
/// env probe's faces draw in the seeding pass and resume in the twin.
/// The seeding, LOAD-twin and resolve-twin passes, plus the colour's resolve
/// pass under MSAA.
type Passes = ([Arc<RenderPass>; 3], Option<Arc<RenderPass>>);

pub(crate) fn passes(
    device: &RenderDevice,
    (colour, depth_format): (Format, Format),
    samples: SampleCount,
) -> Result<Passes, RenderError> {
    use crate::antialias::{SampleOps, resolving_pass};
    if samples != SampleCount::Sample1 {
        let pass =
            |ops, resolve| resolving_pass(device, (colour, depth_format), samples, ops, resolve);
        return Ok((
            [
                pass(SampleOps::Kept, None)?,
                pass(SampleOps::DepthCleared, None)?,
                pass(SampleOps::Resumed, None)?,
            ],
            Some(pass(SampleOps::Resumed, Some(false))?),
        ));
    }
    {
        let pass: Arc<RenderPass> = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                reflect_colour: { format: colour, samples: 1, load_op: Clear, store_op: Store },
                // Stored: an untracked run's twin pass loads it (`TwinPhase`).
                reflect_depth: { format: depth_format, samples: 1, load_op: Clear, store_op: Store },
            },
            pass: { color: [reflect_colour], depth_stencil: {reflect_depth} },
        )
        .map_err(RenderError::vulkan("create the water reflection pass"))?;
        let kept: Arc<RenderPass> = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                reflect_colour: { format: colour, samples: 1, load_op: Load, store_op: Store },
                reflect_depth: { format: depth_format, samples: 1, load_op: Clear, store_op: Store },
            },
            pass: { color: [reflect_colour], depth_stencil: {reflect_depth} },
        )
        .map_err(RenderError::vulkan("create the water reflection per-frame pass"))?;
        let twin: Arc<RenderPass> = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                reflect_colour: { format: colour, samples: 1, load_op: Load, store_op: Store },
                reflect_depth: { format: depth_format, samples: 1, load_op: Load, store_op: Store },
            },
            pass: { color: [reflect_colour], depth_stencil: {reflect_depth} },
        )
        .map_err(RenderError::vulkan("create the water reflection twin pass"))?;
        Ok(([pass, kept, twin], None))
    }
}

impl WaterReflect {
    /// The next frame draws its reflection anew.
    pub(crate) fn forget(&mut self) {
        self.target = None;
    }

    /// Records the mirrored sky into the target sized for `frame` and returns
    /// the view `water.frag` samples; `None` when the frame is too small.
    ///
    /// Outside any render pass: call it before the scene pass begins.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation or recording failure, and
    /// whatever the sky's own draws return.
    /// The target the last [`WaterReflect::record`] drew at `frame`'s size,
    /// unchanged; `None` before one or at another size.
    pub(crate) fn last_view(&self, frame: [u32; 2]) -> Option<Arc<ImageView>> {
        let extent = client_size(frame)?;
        self.target
            .as_ref()
            .filter(|target| target.extent == extent)
            .map(|target| Arc::clone(&target.colour))
    }

    pub(crate) fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        frame: [u32; 2],
        sky: Option<&SkyDraw<'_>>,
        (terrain, props): (Option<&ReflectTerrain<'_>>, Option<ReflectProps<'_>>),
    ) -> Result<Option<Arc<ImageView>>, RenderError> {
        let Some(extent) = client_size(frame) else {
            return Ok(None);
        };
        if self.target.as_ref().is_none_or(|t| t.extent != extent) {
            self.target = Some(self.target_at(extent)?);
        }
        let Some(target) = self.target.as_mut() else {
            return Ok(None);
        };
        // The colour is seeded once ([`SEED`]); after that only the depth
        // clears and the colour keeps the last frame's texels.
        let (framebuffer, colour_clear) = if target.seeded {
            (Arc::clone(&target.kept), None)
        } else {
            (
                Arc::clone(&target.framebuffer),
                Some(ClearValue::Float(SEED)),
            )
        };
        target.seeded = true;
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    // A resolved colour (MSAA) takes no clear.
                    clear_values: [colour_clear, Some(ClearValue::Depth(1.0))]
                        .into_iter()
                        .chain(std::iter::repeat(None))
                        .take(framebuffer.attachments().len())
                        .collect(),
                    ..RenderPassBeginInfo::framebuffer(framebuffer)
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the water reflection pass"))?;
        let subpass = Subpass::from(Arc::clone(&self.twin), 0).ok_or(RenderError::Vulkan {
            context: "find the water reflection twin subpass",
            source: "the twin pass has no first subpass".into(),
        })?;
        let mut phase = crate::untracked::TwinPhase {
            framebuffer: Arc::clone(&target.twin),
            subpass,
            copy: None,
            resolve: None,
        };
        // The terrain first (opaque, depth-written), so the sky (z == w) fills
        // only what no geometry claimed, as in the main pass. The terrain draws
        // on the sky frame's rotation, so only with a sky (a sky-less
        // reflection has no terrain either). The patches after the first
        // untracked in the twin when its breaks are cheap, as the main pass
        // draws them (`OitPhase::cheap_breaks`).
        if let (Some(ground), Some(sky)) = (terrain, sky) {
            // The client clips away the ground under the sea.
            let clip_z = ground
                .sea
                .map_or(f32::INFINITY, |sea| sea + SEA_CLIP_MARGIN);
            let camera = crate::terrain::pass::CameraRelative::new(sky.view.view_proj, ground.eye);
            let options = (ground.options, ground.env);
            if crate::oit::OitPhase::cheap_breaks(&phase) {
                ground.scene.record_untracked_clipped(
                    builder,
                    (extent, camera),
                    options,
                    clip_z,
                    &mut phase,
                )?;
            } else {
                ground
                    .scene
                    .record_clipped(builder, extent, camera, options, clip_z)?;
            }
        }
        // As in the world pass: the terrain's tracked head read the shadow
        // receiver, so the props' heads that read nothing else the GPU wrote
        // go untracked until this pass ends (`RenderDevice::receiver_read`).
        let _receiver = terrain
            .filter(|_| sky.is_some())
            .map(|ground| &ground.scene)
            .filter(|scene| scene.last_drawn() > 0)
            .map(|scene| crate::world_layer::ReceiverRead::on(scene.device()));
        // The scene's sky bracket order: the shell, then the sun on top --
        // spliced before band 4 of the props when the props draw, as in the
        // main pass. A scene with no sky pass (the pregame backdrop, whose sky
        // is a model) splices none.
        let mut splices: Vec<_> = sky
            .map(|sky| {
                let bracket = crate::world_order::SkyDraw {
                    sheet: None,
                    ..*sky
                };
                crate::world_order::sky_splice(extent, bracket)
            })
            .into_iter()
            .collect();
        match props {
            Some(props) => {
                props.scene.record_reflection(
                    builder,
                    (extent, frame),
                    (props.pose, props.sea),
                    (&mut splices, Some(&mut phase)),
                )?;
            }
            None => {
                crate::world_order::run_due(&mut splices, &mut 0, None, builder)?;
            }
        }
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the water reflection pass"))?;
        crate::untracked::resolve_samples(builder, target.resolve.as_ref())?;
        Ok(Some(Arc::clone(&target.colour)))
    }

    fn target_at(&self, extent: [u32; 2]) -> Result<Target, RenderError> {
        let view = |format, samples, usage, what| -> Result<Arc<ImageView>, RenderError> {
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
            .map_err(RenderError::vulkan(what))?;
            ImageView::new_default(image).map_err(RenderError::vulkan(what))
        };
        // Written by MSAA's resolve by a copy too.
        let colour = view(
            self.colour_format,
            SampleCount::Sample1,
            ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
            "allocate the water reflection colour",
        )?;
        let depth = view(
            self.depth_format,
            self.samples,
            ImageUsage::DEPTH_STENCIL_ATTACHMENT,
            "allocate the water reflection depth",
        )?;
        // Under MSAA the pass draws into N samples, which `resolve` writes
        // into `colour` ([`passes`]).
        let attachments = if self.samples == SampleCount::Sample1 {
            vec![Arc::clone(&colour), Arc::clone(&depth)]
        } else {
            let samples = view(
                self.colour_format,
                self.samples,
                ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC,
                "allocate the water reflection samples",
            )?;
            vec![samples, Arc::clone(&depth)]
        };
        let framebuffer_of = |pass: &Arc<RenderPass>, attachments: Vec<Arc<ImageView>>| {
            Framebuffer::new(
                Arc::clone(pass),
                FramebufferCreateInfo {
                    attachments,
                    ..Default::default()
                },
            )
            .map_err(RenderError::vulkan(
                "create the water reflection framebuffer",
            ))
        };
        let framebuffer = framebuffer_of(&self.pass, attachments.clone())?;
        let kept = framebuffer_of(&self.kept, attachments.clone())?;
        let twin = framebuffer_of(&self.twin, attachments.clone())?;
        let resolve = match (self.resolve.as_ref(), attachments.as_slice()) {
            (Some(pass), [samples, depth]) => Some(crate::untracked::SampleResolve::new(
                pass,
                [samples, depth],
                &colour,
                None,
            )?),
            _ => None,
        };
        Ok(Target {
            extent,
            colour,
            framebuffer,
            kept,
            twin,
            resolve,
            seeded: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::client_size;

    #[test]
    fn the_target_follows_the_clients_size_rule() {
        assert_eq!(client_size([1920, 1080]), Some([1024, 512]));
        assert_eq!(client_size([800, 600]), Some([512, 512]));
        assert_eq!(client_size([300, 900]), Some([256, 256]));
        assert_eq!(client_size([4096, 40]), Some([256, 32]));
        assert_eq!(client_size([1, 600]), None);
    }

    /// **The water render-to-texture clears depth only**
    /// ([`super::SEED`]): at every sample count the per-frame pass loads and
    /// stores the colour and clears the depth; the seeding pass clears both;
    /// the twin loads both. Catches the per-frame pass clearing the colour
    /// again (dark specks at the far sea) or not storing the N samples it loads
    /// next frame.
    #[test]
    fn the_per_frame_pass_keeps_the_colour_and_clears_the_depth() {
        use vulkano::render_pass::{AttachmentLoadOp as L, AttachmentStoreOp as S};

        use crate::antialias::{AntiAlias, MsaaLevel};
        use crate::{OffscreenTarget, gpu_tests::device_or_skip};

        let Some(device) = device_or_skip("the reflection's pass ops") else {
            return;
        };
        let modes = [
            AntiAlias::None,
            AntiAlias::Msaa(MsaaLevel::X2),
            AntiAlias::Msaa(MsaaLevel::X4),
            AntiAlias::Msaa(MsaaLevel::X8),
        ];
        for mode in modes {
            let target = OffscreenTarget::with_depth_aa(&device, [16, 16], mode).expect("a target");
            let depth = target.depth_format().expect("a depth format");
            let reflect = super::WaterReflect::new(
                &device,
                OffscreenTarget::colour_format(),
                depth,
                target.subpass(),
            )
            .expect("the reflection builds");
            let [seed, kept, twin] = reflect.passes();
            // Attachment 0 is the drawn colour, 1 the drawn depth.
            let ops = |pass: &super::Arc<super::RenderPass>, index: usize| {
                let a = &pass.attachments()[index];
                (a.load_op, a.store_op)
            };
            assert_eq!(ops(kept, 0), (L::Load, S::Store), "{mode:?}: kept colour");
            assert_eq!(ops(kept, 1), (L::Clear, S::Store), "{mode:?}: kept depth");
            assert_eq!(ops(seed, 0), (L::Clear, S::Store), "{mode:?}: seed colour");
            assert_eq!(ops(seed, 1), (L::Clear, S::Store), "{mode:?}: seed depth");
            assert_eq!(ops(twin, 0), (L::Load, S::Store), "{mode:?}: twin colour");
            assert_eq!(ops(twin, 1), (L::Load, S::Store), "{mode:?}: twin depth");
        }
    }
}
