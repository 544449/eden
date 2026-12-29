//! [`WindowUi`]'s share of the asset pipeline: preparing every pipeline at
//! load, the frame's phase stamps, and the screenshot copy the frame records.
//!
//! A child module of
//! `compose` so the window's own file grows only by its call sites.
//!
//! Eden-original.

use std::sync::Arc;

use vulkano::{
    buffer::Subbuffer,
    command_buffer::{
        AutoCommandBufferBuilder, PrimaryAutoCommandBuffer, RenderPassBeginInfo, SubpassBeginInfo,
        SubpassContents, SubpassEndInfo,
    },
    image::view::ImageView,
};

use super::WindowUi;
use crate::error::RenderError;

/// One pass's CPU time in a window frame's record
/// ([`WindowUi::last_cpu_phases`]): its label and the time since the mark
/// before it.
pub type CpuPhase = (&'static str, std::time::Duration);

/// A frame's record split as it runs ([`WindowUi::last_cpu_phases`]).
#[derive(Debug)]
pub(super) struct CpuSplit {
    at: std::time::Instant,
    marks: Vec<CpuPhase>,
    /// The same marks as Tracy zones (`crate::profile`).
    stages: crate::profile::Stages,
}

impl CpuSplit {
    /// A split from `at`, reusing `marks`' allocation.
    pub(super) fn start(at: std::time::Instant, mut marks: Vec<CpuPhase>) -> Self {
        marks.clear();
        Self {
            at,
            marks,
            stages: crate::profile::Stages::start(),
        }
    }

    /// The pass `label` ended now.
    pub(super) fn mark(&mut self, label: &'static str) {
        let now = std::time::Instant::now();
        self.marks
            .push((label, now.saturating_duration_since(self.at)));
        self.at = now;
        self.stages.mark(label);
    }

    /// The marks, in order.
    pub(super) fn into_marks(self) -> Vec<CpuPhase> {
        self.marks
    }
}

/// Where one presented frame's CPU time went, for `EDEN_FRAME_TIMING`.
/// Wall time on the calling thread.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FramePhases {
    /// Acquiring the swapchain image (without
    /// [`Self::gate`]).
    pub acquire: std::time::Duration,
    /// Under `frames_in_flight` 2, the wait at the render's
    /// start for the previous frame's GPU work (`FrameGate`): the part of the
    /// GPU's frame the record does not overlap. Zero under 1.
    pub gate: std::time::Duration,
    /// Recording the command buffer: texture uploads, targets, shadow,
    /// terrain, world, UI, and the build.
    pub record: std::time::Duration,
    /// Of `record`, vulkano's `build()`: resolving and replaying the tracked
    /// commands.
    pub build: std::time::Duration,
    /// Submitting, presenting, and waiting on the frame's fence (under
    /// `frames_in_flight` 2 the wait moves to the next frame's start). It includes
    /// the caller's `before_present` hook, which runs between the submit and
    /// the present.
    pub submit_and_wait: std::time::Duration,
}

/// What [`WindowUi::queue_pipelines`] asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueuedPipelines {
    /// The ground's shadow pipelines, built before it returned.
    pub ground: usize,
    /// How long those took.
    pub ground_took: std::time::Duration,
    /// All the keys asked for, the ground's too.
    pub asked: usize,
}

impl WindowUi {
    /// Builds now every mesh and shadow-caster pipeline the next record can
    /// ask for, culled or not, so no frame builds one.
    /// Call it after loading content.
    /// Returns the distinct keys asked for.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a pipeline cannot be built.
    pub fn prepare_pipelines(&mut self) -> Result<usize, RenderError> {
        let scene = self.scene.as_ref();
        let oit = self.world.oit.as_ref();
        // The shadow casters' beside the scene's (`prepare_beside_shadow`).
        crate::shadow::pipelines::prepare_beside_shadow(
            self.world.shadow.as_mut(),
            self.world.terrain.as_ref(),
            scene,
            || {
                let mut asked = 0_usize;
                if let Some(scene) = scene {
                    asked = asked.saturating_add(scene.prepare_pipelines()?);
                    // The OIT pair's own pipelines, while the pair is on.
                    if let Some(oit) = oit.filter(|_| crate::oit::enabled()) {
                        asked =
                            asked.saturating_add(scene.prepare_oit_pipelines(oit.pair_subpass())?);
                    }
                }
                Ok(asked)
            },
        )
    }

    /// [`WindowUi::prepare_pipelines`] without the wait, for a map to show
    /// while its pipelines are built: workers build them, and each part of the
    /// scene is hidden until all of its own are there. A shadow comes when its
    /// caster's pipeline does; the ground's are built here, for it is always
    /// drawn.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a pipeline cannot be built or asked for.
    pub fn queue_pipelines(&mut self) -> Result<QueuedPipelines, RenderError> {
        let began = std::time::Instant::now();
        let ground = match self.world.shadow.as_mut() {
            Some(shadow) => crate::shadow::pipelines::prepare_ground(
                shadow,
                (self.world.terrain.as_ref(), self.scene.as_ref()),
            )?,
            None => 0,
        };
        let ground_took = began.elapsed();
        let oit = self.world.oit.as_ref().filter(|_| crate::oit::enabled());
        let pair = oit.map(crate::oit::Oit::pair_subpass);
        let scene = match self.scene.as_mut() {
            Some(scene) => scene.queue_pipelines(pair)?,
            None => 0,
        };
        Ok(QueuedPipelines {
            ground,
            ground_took,
            asked: ground.saturating_add(scene),
        })
    }

    /// [`crate::Scene::prewarm_pipelines`]
    /// with the OIT pair's subpass while the pair is on, so the log's pair
    /// asks build too. Returns how many asks it started (0 without a scene).
    pub fn prewarm_pipelines(&self, log: &[u8]) -> usize {
        let Some(scene) = self.scene.as_ref() else {
            return 0;
        };
        let oit = self
            .world
            .oit
            .as_ref()
            .filter(|_| crate::oit::enabled())
            .map(crate::oit::Oit::pair_subpass);
        scene.prewarm_pipelines_with_oit(log, oit)
    }

    /// Has the pipelines of the next map's ground and water built on workers
    /// while the map is read, for frames drawn with `coming`: its load then
    /// finds them ready. A wrong `coming` costs the load its own builds.
    /// Nothing without a scene.
    pub fn warm_ground(&mut self, coming: crate::ComingDay) {
        if self.scene.is_none() {
            return;
        }
        // The load says it, if there is no subpass.
        let Ok(subpass) = self.world_subpass() else {
            return;
        };
        let shadow = self.world.shadow.as_ref();
        let weather = shadow.is_some_and(|shadow| shadow.receiver().surfaces_on());
        let surfaces = crate::shadow::surface::Surfaces::of(weather, coming.fires || coming.soft);
        self.world.ground_warm =
            crate::ground_warm::GroundWarm::start(&self.device, &subpass, surfaces, coming.paints);
    }

    /// Where the last presented frame's CPU time went.
    #[must_use]
    pub const fn last_phases(&self) -> FramePhases {
        self.phases
    }

    /// The GPU time per pass of the last frame whose stamps were read, in
    /// recording order, while `EDEN_FRAME_TIMING` is set; empty otherwise
    /// ([`crate::gpu_timing`]). Under `frames_in_flight` 2 it is the frame
    /// before the last presented one.
    #[must_use]
    pub fn last_gpu_phases(&self) -> &[crate::gpu_timing::GpuPhase] {
        &self.gpu.1
    }

    /// The last presented frame's record split by pass on the CPU, in
    /// recording order, each since the mark before (the first since the
    /// image was acquired); the last is vulkano's `build()`. Wall time on the
    /// calling thread, taken every frame (a clock read per pass).
    #[must_use]
    pub fn last_cpu_phases(&self) -> &[CpuPhase] {
        &self.cpu
    }

    /// The window's swapchain in one line: extent, present mode, image
    /// count, `frames_in_flight` ([`crate::swapchain::SwapchainTarget::describe`]).
    #[must_use]
    pub fn swapchain_description(&self) -> String {
        self.target.describe()
    }

    /// GPU timestamps on or off at run time (the in-game
    /// profiler window while open); a timer `EDEN_FRAME_TIMING` made stays.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the timestamp pool cannot be created.
    pub fn set_gpu_timing(&mut self, on: bool) -> Result<(), RenderError> {
        if on && self.gpu.0.is_none() {
            self.gpu.0 = crate::gpu_timing::GpuTimer::new(&self.device)?;
        } else if !on
            && self.gpu.0.is_some()
            && crate::switches::var(crate::gpu_timing::FRAME_TIMING_ENV).is_none()
        {
            self.gpu = (None, Vec::new());
        }
        Ok(())
    }

    /// Takes the pending frame's GPU stamps once they are all written.
    pub(super) fn read_gpu(&mut self) {
        if let Some(read) = self
            .gpu
            .0
            .as_ref()
            .and_then(crate::gpu_timing::GpuTimer::read)
        {
            self.gpu.1 = read;
        }
    }

    /// [`Self::read_gpu`] while this frame is recorded but not
    /// submitted: the previous frame's stamps only.
    pub(super) fn read_gpu_previous(&mut self) {
        if let Some(read) = self
            .gpu
            .0
            .as_ref()
            .and_then(crate::gpu_timing::GpuTimer::read_previous)
        {
            self.gpu.1 = read;
        }
    }

    /// What pipeline building has cost on this window's device so far
    /// ([`crate::RenderDevice::pipeline_stats`]).
    #[must_use]
    pub fn pipeline_stats(&self) -> crate::PipelineStats {
        self.device.pipeline_stats()
    }

    /// What this window's device memory has cost so far
    /// ([`crate::RenderDevice::memory_stats`]).
    #[must_use]
    pub fn memory_stats(&self) -> crate::MemoryStats {
        self.device.memory_stats()
    }

    /// Records the copy of the finished frame [`WindowUi::request_screenshot`]
    /// asked for, when this surface allows a read back; `None` otherwise.
    ///
    /// # Errors
    ///
    /// As `window_readback::record`.
    pub(super) fn record_readback(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        view: &Arc<ImageView>,
        extent: [u32; 2],
    ) -> Result<Option<Subbuffer<[u8]>>, RenderError> {
        if std::mem::take(&mut self.screenshot_wanted) && self.target.can_read_back() {
            crate::window_readback::record(&self.device, builder, view, extent).map(Some)
        } else {
            Ok(None)
        }
    }

    /// Asks for the next presented frame's 3D picture, before its interface
    /// is drawn, to be read back to the host alongside it: the bug report's
    /// frame without the interface, which stays on screen. Ignored when the
    /// surface does not allow a read back ([`WindowUi::can_screenshot`]) or
    /// the window has no world.
    pub const fn request_scene_screenshot(&mut self) {
        self.scene_screenshot_wanted = true;
    }

    /// The picture an earlier [`WindowUi::request_scene_screenshot`] read
    /// back, once a frame has been presented; `None` before then and when
    /// none could be read.
    pub const fn take_scene_screenshot(&mut self) -> Option<crate::window_readback::Screenshot> {
        self.scene_screenshot.take()
    }

    /// Records the copy [`WindowUi::request_scene_screenshot`] asked for,
    /// right before the UI draws: the pass the UI would draw in ends, the
    /// frame is copied, and the UI draws in that pass's LOAD twin over the
    /// same images (render pass compatible, so the same pipelines). `None`,
    /// recording nothing, when not asked for or there is no world pass.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a framebuffer or recording failure.
    pub(super) fn record_scene_readback(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        frame: &Arc<ImageView>,
        depth: Option<&Arc<ImageView>>,
        extent: [u32; 2],
    ) -> Result<Option<Subbuffer<[u8]>>, RenderError> {
        if !std::mem::take(&mut self.scene_screenshot_wanted) || !self.target.can_read_back() {
            return Ok(None);
        }
        let (Some(depth), Some(aa)) = (depth, self.aa.as_ref()) else {
            return Ok(None);
        };
        let twin = aa.ui_twin(frame, depth)?;
        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the pass before the UI"))?;
        let buffer = crate::window_readback::record(&self.device, builder, frame, extent)?;
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    // Both attachments load.
                    clear_values: vec![None, None],
                    ..RenderPassBeginInfo::framebuffer(twin)
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the UI's twin pass"))?;
        Ok(Some(buffer))
    }
}
