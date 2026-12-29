//! The map viewer's frame, drawn **offscreen** instead of to a window.
//!
//! [`crate::WindowUi`]'s map half — terrain, the prop/foliage [`Scene`] with
//! the sky, sun and water spliced in at their bands — recorded **in the same
//! order** into an
//! [`OffscreenTarget::with_depth`] and read back as RGBA8. It exists so a map
//! can be rendered and looked at with no window: `eden-cli`'s `EDEN_SHOT`, and
//! the retail test that renders a real map headless.
//!
//! # Why a second type rather than a method on `WindowUi`
//!
//! `WindowUi` owns a swapchain, so it cannot be built without a window handle,
//! and its render presents rather than reads back. The pass objects it holds
//! are all constructible against any subpass with a depth attachment, so this
//! type holds the same set against an offscreen one. **The method names and
//! the recording order are `WindowUi`'s on purpose** — `eden-cli` drives both
//! through one trait ([`WorldFrame`]), so a map is loaded and aimed by the
//! same code whichever surface it lands on. If `WindowUi::render`'s order changes, change
//! [`OffscreenMap::render`]'s with it.
//!
//! No UI pass: a shot is the world alone.

use vulkano::render_pass::Subpass;

use crate::{
    agent_markers::{AgentMarkerPass, MarkerStats},
    device::RenderDevice,
    error::RenderError,
    instance::headless_instance,
    light::LightRig,
    offscreen::OffscreenTarget,
    post::PostPass,
    scene::{DepthAttachment, Scene, types::SceneCamera},
    select_ring::{RingStats, SelectRingPass},
    shadow::{ShadowMap, caster::ShadowStats, settings::ShadowMode, settings::ShadowSettings},
    terrain::pass::{TerrainScene, TileLevels},
    water::WaterShading,
    world_frame::WorldFrame,
    world_layer::WorldLayer,
};

/// `compose.rs`' deep-stack size, for its reason: vulkano's SPIR-V validation
/// overflows the 1 MiB Windows main thread in an unoptimized build.
const DEEP_STACK: usize = 32 * 1024 * 1024;

/// A map frame rendered to an image. See the module docs.
#[derive(Debug)]
pub struct OffscreenMap {
    device: RenderDevice,
    target: OffscreenTarget,
    scene: Scene,
    /// The map layer both world frames share, as `WindowUi`'s (`world_layer`): terrain, sky,
    /// cloud sheet, water, the reflection's views and the post grey, with
    /// the setters whose bodies were the same text on both types.
    world: WorldLayer,
    /// What the last frame's caster pass drew and its CPU time (caster
    /// list + record), for the bench.
    last_shadow: (ShadowStats, std::time::Duration),
    /// The last render's host time per phase ([`OffscreenMap::last_phases`]).
    last_phases: [std::time::Duration; RENDER_PHASES],
    /// The GPU timestamps, while `EDEN_FRAME_TIMING` is set
    /// ([`crate::gpu_timing`]).
    gpu: Option<crate::gpu_timing::GpuTimer>,
    /// The last render's GPU time per pass ([`OffscreenMap::last_gpu_phases`]).
    last_gpu: Vec<crate::gpu_timing::GpuPhase>,
}

impl OffscreenMap {
    /// Builds the instance, the device, a depth target of `extent` pixels and
    /// an empty scene, with no display server.
    ///
    /// `framing` and `rig` are [`crate::WindowUi::with_scene`]'s.
    ///
    /// # Errors
    ///
    /// [`RenderError::Loader`] / [`RenderError::NoPhysicalDevice`] with no
    /// usable Vulkan device, [`RenderError::NoDepthFormat`], and
    /// [`RenderError::Vulkan`] for any allocation or pipeline failure.
    pub fn headless(
        extent: [u32; 2],
        framing: SceneCamera,
        rig: LightRig,
    ) -> Result<Self, RenderError> {
        let instance = headless_instance()?;
        on_deep_stack(move || {
            let device = RenderDevice::new(&instance, None)?;
            Self::new(&device, extent, framing, rig)
        })
    }

    /// As [`OffscreenMap::headless`], on a device the caller already has.
    ///
    /// # Errors
    ///
    /// As [`OffscreenMap::headless`], less the instance and device ones.
    pub fn new(
        device: &RenderDevice,
        extent: [u32; 2],
        framing: SceneCamera,
        rig: LightRig,
    ) -> Result<Self, RenderError> {
        // A shot's anti-aliasing is `EDEN_ANTIALIAS`'s at construction, and
        // its render scale `EDEN_RENDER_SCALE`'s.
        let mode = crate::antialias::AntiAlias::requested();
        Self::with_anti_alias(device, extent, framing, (rig, mode))
    }

    /// [`OffscreenMap::new`] in that mode.
    fn with_anti_alias(
        device: &RenderDevice,
        extent: [u32; 2],
        framing: SceneCamera,
        (rig, mode): (LightRig, crate::antialias::AntiAlias),
    ) -> Result<Self, RenderError> {
        let scale = crate::render_scale::RenderScale::requested();
        let target = OffscreenTarget::with_depth_aa_scaled(device, extent, mode, scale)?;
        Self::over(device, target, framing, &rig)
    }

    /// The map drawn into `target`, which has a depth.
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    fn over(
        device: &RenderDevice,
        target: OffscreenTarget,
        framing: SceneCamera,
        rig: &LightRig,
    ) -> Result<Self, RenderError> {
        let samples = crate::antialias::subpass_samples(target.subpass());
        // The scene's own depth attachment is only used by a swapchain frame
        // (`DepthAttachment::view_for`); the offscreen target brings its own.
        let depth = DepthAttachment::new(device)?;
        let mut scene = Scene::new(device, target.subpass(), depth, framing, *rig)?;
        let shadow = ShadowMap::new(device, ShadowMode::from_env(), ShadowSettings::from_env())?;
        scene.set_shadow(&shadow)?;
        let post = PostPass::new(device, target.subpass())?;
        let select_ring = SelectRingPass::new(device, target.subpass())?;
        let footprint_pass = crate::footprints::FootprintPass::new(device, target.subpass())?;
        let markers = AgentMarkerPass::new(device, target.subpass())?;
        // At the target's sample count; the ordered fallback without
        // `independentBlend`.
        let oit = match target.depth_format() {
            Some(depth) if crate::oit::supported(device, samples) => Some(crate::oit::Oit::new(
                device,
                [OffscreenTarget::colour_format(), depth],
                samples,
            )?),
            _ => None,
        };
        let water_reflect = match target.depth_format() {
            Some(depth) => Some(crate::water::reflect::WaterReflect::new(
                device,
                OffscreenTarget::colour_format(),
                depth,
                target.subpass(),
            )?),
            None => None,
        };
        Ok(Self {
            device: device.clone(),
            target,
            scene,
            // The window's `Option`s, always `Some` here: a shot has its
            // scene from construction.
            world: WorldLayer {
                ring: Some(crate::compose::RingScene {
                    pass: select_ring,
                    rings: Vec::new(),
                    time: 0.0,
                }),
                footprints: Some(crate::compose::FootprintScene {
                    pass: footprint_pass,
                    vertices: Vec::new(),
                    indices: Vec::new(),
                }),
                markers: Some(markers),
                shadow: Some(shadow),
                post: Some(post),
                oit,
                water_reflect,
                ..WorldLayer::default()
            },
            last_shadow: (ShadowStats::default(), std::time::Duration::ZERO),
            last_phases: [std::time::Duration::ZERO; RENDER_PHASES],
            gpu: crate::gpu_timing::GpuTimer::from_env(device)?,
            last_gpu: Vec::new(),
        })
    }

    /// What the last frame's marker draw did.
    #[must_use]
    pub fn marker_stats(&self) -> MarkerStats {
        self.world
            .markers
            .as_ref()
            .map_or_else(MarkerStats::default, AgentMarkerPass::last_stats)
    }

    /// What the last frame's ring draw did.
    #[must_use]
    pub fn ring_stats(&self) -> RingStats {
        self.world
            .ring
            .as_ref()
            .map_or_else(RingStats::default, |ring| ring.pass.last_stats())
    }

    /// The image extent, in pixels.
    #[must_use]
    pub fn extent(&self) -> [u32; 2] {
        self.target.extent()
    }

    fn subpass(&self) -> Subpass {
        self.target.subpass().clone()
    }

    /// As [`crate::WindowUi::set_shadow_mode`].
    ///
    /// # Errors
    ///
    /// As [`ShadowMap::new`] and the receivers' `set_shadow`.
    pub fn set_shadow_mode(&mut self, mode: ShadowMode) -> Result<(), RenderError> {
        self.set_shadow_map(mode, ShadowSettings::from_env().size)
    }

    /// As [`crate::WindowUi::set_shadow_map`].
    ///
    /// # Errors
    ///
    /// As [`OffscreenMap::set_shadow_mode`].
    pub fn set_shadow_map(&mut self, mode: ShadowMode, size: u32) -> Result<(), RenderError> {
        let settings = ShadowSettings {
            size,
            ..ShadowSettings::from_env()
        };
        let shadow = ShadowMap::new(&self.device, mode, settings)?;
        self.world.replace_shadow(Some(&mut self.scene), shadow)
    }

    /// What the last [`OffscreenMap::render`]'s caster pass drew, and its CPU
    /// time: the caster list plus the record (the bench's shadow line).
    #[must_use]
    pub const fn last_shadow(&self) -> (ShadowStats, std::time::Duration) {
        self.last_shadow
    }

    /// The last [`OffscreenMap::render`]'s host time per phase, in
    /// [`RENDER_PHASE_NAMES`] order: the shadow casters, the water
    /// reflection, the terrain, the world (scene, sky, water, OIT, markers,
    /// post), and the finish: vulkano's `build()`, the submit and fence wait
    /// (the GPU's whole frame), and the readback's host copy
    /// ([`crate::offscreen::FinishTimes`]).
    #[must_use]
    pub const fn last_phases(&self) -> [std::time::Duration; RENDER_PHASES] {
        self.last_phases
    }

    /// Builds now every pipeline the next render can ask for, as
    /// `WindowUi::prepare_pipelines` does: the scene's, the OIT pair's while
    /// it is on, and the shadow casters' (the shot built ~26 caster
    /// pipelines inside its first record without this). Returns the keys
    /// asked for.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a pipeline cannot be built.
    pub fn prepare_pipelines(&mut self) -> Result<usize, RenderError> {
        let scene = &self.scene;
        let oit = self.world.oit.as_ref();
        // The shadow casters' beside the scene's (`prepare_beside_shadow`).
        crate::shadow::pipelines::prepare_beside_shadow(
            self.world.shadow.as_mut(),
            self.world.terrain.as_ref(),
            Some(scene),
            || {
                let mut asked = scene.prepare_pipelines()?;
                if let Some(oit) = oit.filter(|_| crate::oit::enabled()) {
                    asked = asked.saturating_add(scene.prepare_oit_pipelines(oit.pair_subpass())?);
                }
                Ok(asked)
            },
        )
    }

    /// An earlier load's key log built on a
    /// worker while the shot uploads, as the window's load does
    /// (`WindowUi::prewarm_pipelines`: the OIT pair's asks while it is on).
    /// Returns the asks started.
    pub fn prewarm_pipelines(&self, log: &[u8]) -> usize {
        let oit = self
            .world
            .oit
            .as_ref()
            .filter(|_| crate::oit::enabled())
            .map(crate::oit::Oit::pair_subpass);
        self.scene.prewarm_pipelines_with_oit(log, oit)
    }

    /// The prop/foliage scene. Always present here: the target has depth.
    pub fn scene(&mut self) -> &mut Scene {
        &mut self.scene
    }

    /// Draws one frame and returns it as RGBA8, top row first.
    ///
    /// `WindowUi::render`'s order exactly, through the same `world_order`:
    /// terrain, opaque bands, sky and sun, band 4, water, bands 5 to 16.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any recording or submission failure, and
    /// whatever a pass's own `record`/`draw` returns.
    #[allow(
        clippy::too_many_lines,
        reason = "`WindowUi::render`'s pass order, in one place"
    )]
    pub fn render(&mut self, clear: [f32; 4]) -> Result<Vec<u8>, RenderError> {
        // The world's extent (the render scale's); the read-back
        // image keeps the target's.
        let extent = self.target.world_extent();
        // The scene's queued atlases (`Scene::queue_atlas`): their own
        // submission, which this frame's waits for (`finish_after`).
        let atlas_uploads = self.scene.submit_queued_atlases()?;
        let mut builder = self.target.begin_command_buffer()?;
        let gpu = self.gpu.as_ref();
        if let Some(gpu) = gpu {
            gpu.begin(&mut builder)?;
        }
        // `WindowUi::record_frame`'s world, shared
        // (`WorldLayer::record_prepass` / `record_pass`).
        let mut timed = [std::time::Duration::ZERO; RENDER_PHASES];
        let mut started = std::time::Instant::now();
        let subpass = self.target.subpass().clone();
        let (shadow, shadow_cpu) = self.world.record_prepass(
            &mut builder,
            Some(&mut self.scene),
            ([self.target.extent(), extent], &self.device, &|| {
                Ok(subpass.clone())
            }),
            gpu,
            &mut |name| {
                if name == "shadow" {
                    timed[0] = started.elapsed();
                    started = std::time::Instant::now();
                }
            },
        )?;
        self.last_shadow = (shadow, shadow_cpu);
        self.target
            .set_finish_inputs(crate::render_scale::FinishInputs::of(&self.world));
        timed[1] = started.elapsed();
        let mut started = std::time::Instant::now();
        self.target.begin(&mut builder, clear)?;
        let attachments = self.target.attachments();
        let target = &self.target;
        self.world.record_pass(
            &mut builder,
            Some(&mut self.scene),
            crate::world_layer::WorldTargets {
                extent,
                markers_apart: target.finishes(),
                oit: match attachments {
                    [colour, depth] => Some((colour, depth)),
                    _ => None,
                },
                twin: &|copy| target.untracked_phase(copy),
            },
            gpu,
            &mut |name| {
                if name == "terrain" {
                    timed[2] = started.elapsed();
                    started = std::time::Instant::now();
                }
            },
        )?;
        timed[3] = started.elapsed();
        let (world, device, scene) = (&mut self.world, &self.device, &mut self.scene);
        let (pixels, finish) = self.target.finish_after(
            builder,
            gpu,
            (atlas_uploads, &mut |builder, attachments| {
                world.record_apart(device, builder, Some(&mut *scene), attachments)
            }),
        )?;
        timed[4] = finish.build;
        timed[5] = finish.submit_and_wait;
        timed[6] = finish.read;
        self.last_phases = timed;
        // The fence has signalled: every stamp is written.
        self.last_gpu = self
            .gpu
            .as_ref()
            .and_then(crate::gpu_timing::GpuTimer::read)
            .unwrap_or_default();
        Ok(pixels)
    }

    /// The last [`OffscreenMap::render`]'s GPU time per pass, in recording
    /// order, while `EDEN_FRAME_TIMING` is set; empty otherwise
    /// ([`crate::gpu_timing`]).
    #[must_use]
    pub fn last_gpu_phases(&self) -> &[crate::gpu_timing::GpuPhase] {
        &self.last_gpu
    }
}

impl WorldFrame for OffscreenMap {
    fn world_parts(&mut self) -> (&mut WorldLayer, Option<&mut Scene>) {
        (&mut self.world, Some(&mut self.scene))
    }

    fn world_layer(&self) -> &WorldLayer {
        &self.world
    }

    fn load_terrain(
        &mut self,
        mesh: &crate::terrain::TerrainMesh,
        tiles: &[TileLevels],
    ) -> Result<(), RenderError> {
        let subpass = self.subpass();
        let mut terrain = TerrainScene::new(&self.device, &subpass, mesh, tiles)?;
        if let Some(shadow) = self.world.shadow.as_ref() {
            terrain.set_shadow(shadow)?;
        }
        self.world.terrain = Some(terrain);
        if let Some(ring) = self.world.ring.as_mut() {
            let _kept = ring.pass.set_ground(mesh);
        }
        // A map load starts the probe's schedule again.
        self.world.env_probe = None;
        Ok(())
    }

    fn load_sky(
        &mut self,
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
    ) -> Result<(), RenderError> {
        self.world
            .load_sky(&self.device, &self.subpass(), desc, vertices, indices)
    }

    fn load_cloud_sheet(
        &mut self,
        desc: eden_assets::model::MeshDesc,
        (vertices, indices): (&[u8], &[u8]),
        sheets: &[crate::sky::SheetImages<'_>],
    ) -> Result<(), RenderError> {
        self.world.load_cloud_sheet(
            &self.device,
            &self.subpass(),
            desc,
            (vertices, indices),
            sheets,
        )
    }

    fn load_sun(
        &mut self,
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
    ) -> Result<(), RenderError> {
        self.world
            .load_sun(&self.device, &self.subpass(), desc, vertices, indices)
    }

    fn load_water(
        &mut self,
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
        shading: WaterShading,
    ) -> Result<(), RenderError> {
        self.world.load_water(
            &self.device,
            &self.subpass(),
            desc,
            vertices,
            indices,
            shading,
        )
    }

    fn set_air_fog(&mut self, terms: Option<crate::fog::FogTerms>) -> Result<(), RenderError> {
        let subpass = self.subpass();
        let device = &self.device;
        self.world
            .set_air_fog(terms, || crate::fog::FogPass::new(device, &subpass))
    }

    fn set_day_sky(
        &mut self,
        terms: Option<crate::day_sky::DaySkyTerms>,
    ) -> Result<(), RenderError> {
        let subpass = self.subpass();
        let device = &self.device;
        self.world.set_day_sky(terms.as_ref(), |terms, images| {
            crate::day_sky::DaySkyPass::new(device, &subpass, terms, images)
        })
    }

    fn set_day_image(
        &mut self,
        image: crate::day_sky::DayImage,
        size: (u32, u32),
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        self.world.set_day_image(&self.device, image, (size, rgba))
    }

    fn set_post_tint(&mut self, tint: Option<crate::post::PostTint>) {
        self.target.set_tint(tint);
    }

    fn set_day_finish(&mut self, finish: Option<crate::day_finish::DayFinish>) {
        if let Some(shadow) = self.world.shadow.as_mut() {
            shadow.finish_paints = finish.is_some_and(|finish| finish.paint.is_some());
        }
        self.world
            .set_glow(crate::day_finish::DayFinish::glows(finish.as_ref()));
        self.target.set_day_finish(finish);
    }

    fn set_post_motion_blur(&mut self, blur: Option<crate::post::PostMotionBlur>) {
        self.target.set_motion_blur(blur);
    }

    fn set_post_distort(&mut self, distort: Option<crate::post::PostDistort>) {
        self.target.set_distort(distort);
    }
}

/// How many phases [`OffscreenMap::last_phases`] times.
pub const RENDER_PHASES: usize = 7;
/// Their names, in order.
pub const RENDER_PHASE_NAMES: [&str; RENDER_PHASES] = [
    "shadow",
    "water reflection",
    "terrain",
    "world",
    "build",
    "submit+wait (GPU)",
    "readback read",
];

/// Runs `build` on a deep stack. `compose.rs`' private `on_deep_stack`, for
/// its reason (see the module docs there); duplicated rather than widened
/// because that file belongs to the window path.
fn on_deep_stack<T, F>(build: F) -> Result<T, RenderError>
where
    F: FnOnce() -> Result<T, RenderError> + Send + 'static,
    T: Send + 'static,
{
    std::thread::Builder::new()
        .name("eden-render-offscreen-map".to_owned())
        .stack_size(DEEP_STACK)
        .spawn(build)
        .map_err(|error| RenderError::Vulkan {
            context: "spawn the offscreen map build thread",
            source: Box::new(error),
        })?
        .join()
        .unwrap_or_else(|_| {
            Err(RenderError::Vulkan {
                context: "build the offscreen map",
                source: "the build thread panicked".into(),
            })
        })
}

#[cfg(test)]
mod tests;
