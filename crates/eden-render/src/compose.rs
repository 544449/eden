//! The entry points the composition root drives, and the one rule they exist for.
//!
//! # Why this module exists
//!
//! `eden-render` is the only crate that may depend on vulkano, and `eden-cli` is
//! the composition root, the only consumer of both `eden-ui` and `eden-render`.
//! Put those together and a constraint falls out that neither rule states:
//!
//! > **Every type `eden-cli` touches to draw a frame must be `std`'s or this
//! > crate's own.**
//!
//! [`crate::offscreen::OffscreenTarget`] and [`crate::swapchain::SwapchainTarget`]
//! both fail that test on purpose -- they hand out `AutoCommandBufferBuilder`,
//! `Subpass`, `GpuFuture` and `Surface`, because a *renderer* wants those and
//! this crate is where vulkano lives. So the composition root cannot drive them,
//! and without this module "compose it in `eden-cli`" is a slogan rather than an
//! instruction.
//!
//! [`OffscreenUi`] and [`WindowUi`] are the two shapes the pregame surface
//! needs:
//!
//! | | Needs a window | Runs in CI | What it is for |
//! |---|---|---|---|
//! | [`OffscreenUi`] | no | **yes** | The UI pass with `epaint`'s geometry. The regression harness, and the way a panel is looked at without a window |
//! | [`WindowUi`] | yes | no | The window, swapchain and UI pass: the application |
//!
//! Their surfaces are deliberately identical apart from `resize` and the
//! pre-present hook, so moving a panel between them is not a rewrite.
//!
//! # The main thread's stack
//!
//! Windows gives `main` 1 MiB, and vulkano's pipeline creation validates SPIR-V
//! recursively, which does not fit in an unoptimized build. So the deep work
//! runs on a deep stack (the private `on_deep_stack` helper). It is done here
//! rather than in `eden-cli` because `winit` requires the event loop on the
//! main thread, and its Windows backend refuses to hand out a window handle off
//! the main thread. Whatever needs the handle stays on the caller's thread;
//! everything after it moves.
//!
//! # What a caller still owns
//!
//! Tessellation. Neither type knows what `egui` is; they take [`UiMesh`] and
//! [`UiTextureUpload`], which carry positions, indices, scissor rectangles, an integer id
//! and RGBA bytes. See [`crate::ui`] for why **no type on this seam can carry text**,
//! which is what keeps the glyph rule satisfied in a crate that can never join
//! `GLYPH_DRAWING_CRATES`.

mod aa;
mod offscreen;
mod pipelines;
mod post_pipelines;
mod world;

pub use offscreen::OffscreenUi;
pub use pipelines::{CpuPhase, FramePhases, QueuedPipelines};

use std::{any::Any, sync::Arc};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use vulkano::{
    command_buffer::{
        AutoCommandBufferBuilder, CommandBufferUsage, PrimaryAutoCommandBuffer,
        RenderPassBeginInfo, SubpassBeginInfo, SubpassContents, SubpassEndInfo,
    },
    format::Format,
    image::view::ImageView,
    instance::Instance,
    pipeline::graphics::viewport::Viewport,
    render_pass::{RenderPass, Subpass},
    swapchain::Surface,
    sync::GpuFuture,
};

use crate::{
    depth_pick::{DepthPick, DepthSample},
    device::RenderDevice,
    error::RenderError,
    instance::windowed_instance,
    light::LightRig,
    scene::{DepthAttachment, Scene, types::SceneCamera},
    select_ring::RingFrame,
    sky::{SkyFrame, SkyMesh, SkyPass, SunPass},
    swapchain::{SwapchainTarget, surface_from_window},
    ui::{UiMesh, UiPass, UiSegment, UiTextureId, UiTextureUpload},
    ui_viewport::{UiViewports, record_segments},
    water::{WaterFrame, WaterMesh, WaterPass},
    world_layer::WorldLayer,
    world_order::{DaySkyDraw, RingDraw, SkyDraw, WaterDraw},
};

/// [`WindowUi::record_frame`]'s result: the built command buffer, the atlas
/// uploads it waits for, the readbacks (the finished frame, the frame before
/// its interface), and when the build started and ended.
type RecordedFrame = (
    Arc<PrimaryAutoCommandBuffer>,
    Option<Box<dyn GpuFuture + Send>>,
    [Option<vulkano::buffer::Subbuffer<[u8]>>; 2],
    (std::time::Instant, std::time::Instant),
);

/// A stack big enough for vulkano's SPIR-V validation, with room to spare.
///
/// Chosen to be far past the observed need rather than tuned. A thread's stack
/// is reserved address space, not committed memory, so an over-estimate costs
/// nothing on any platform Eden targets.
const DEEP_STACK: usize = 32 * 1024 * 1024;

/// Runs `build` on a thread with a stack deep enough for vulkano.
///
/// See the module docs. `build` must not touch a window handle: `winit`'s
/// Windows backend refuses to produce one off the main thread, and that is the
/// reason this helper takes a closure rather than wrapping a whole constructor.
///
/// # Errors
///
/// Whatever `build` returns, plus [`RenderError::Vulkan`] if the thread cannot
/// be spawned or panics.
fn on_deep_stack<T, F>(what: &'static str, build: F) -> Result<T, RenderError>
where
    F: FnOnce() -> Result<T, RenderError> + Send + 'static,
    T: Send + 'static,
{
    let joined = std::thread::Builder::new()
        .name("eden-render-build".to_owned())
        .stack_size(DEEP_STACK)
        .spawn(build)
        .map_err(|error| RenderError::Vulkan {
            context: "spawn the renderer build thread",
            source: Box::new(error),
        })?
        .join();

    match joined {
        Ok(result) => result,
        // `join` hands back a `Box<dyn Any>` with no useful `Display`, so the
        // message says what happened rather than inventing a cause. A panic
        // here is a vulkano assertion, and its own message has already gone to
        // stderr from the panicking thread.
        Err(_) => Err(RenderError::Vulkan {
            context: what,
            source: "the renderer build thread panicked".into(),
        }),
    }
}

/// What one [`WindowUi::render`] call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    /// The frame was drawn and presented.
    Presented,
    /// Nothing was drawn: the swapchain is out of date, or the window has a
    /// zero extent because it is minimised. Not an error -- see
    /// [`crate::swapchain`]. The caller should call [`WindowUi::resize`] with
    /// the current size and try again next frame.
    SkippedNeedsResize,
}

/// How soon a skipped frame is tried again when no resize comes. Not at once:
/// a surface that stays at a zero extent (Android, back from the background)
/// would spin the loop on skipped frames.
pub const SKIPPED_RETRY: std::time::Duration = std::time::Duration::from_millis(50);

impl Frame {
    /// The wake this frame asks for: a skipped frame is tried again within
    /// [`SKIPPED_RETRY`] (the swapchain rebuilds itself at its acquire).
    #[must_use]
    pub const fn retry_within(self) -> Option<std::time::Duration> {
        match self {
            Self::Presented => None,
            Self::SkippedNeedsResize => Some(SKIPPED_RETRY),
        }
    }
}

/// A UI render to a window, driven without naming vulkano.
///
/// The window and the UI pass joined: this owns the instance, the surface, the
/// swapchain and the UI pass, so the composition root hands it a window handle
/// and thereafter speaks only in meshes and pixels.
#[derive(Debug)]
pub struct WindowUi {
    device: RenderDevice,
    target: SwapchainTarget,
    render_pass: Arc<RenderPass>,
    pass: UiPass,
    /// The 3D pass and its depth attachment, or `None` for the colour-only
    /// path [`WindowUi::new`] builds.
    ///
    /// **`Some` only when `render_pass` declares a depth attachment**:
    /// [`WindowUi::build`] makes the two together, and
    /// [`WindowUi::add_scene`] refuses a pass without depth, so they cannot
    /// disagree. That coupling is the whole reason the scene lives inside this
    /// type rather than beside it: a depth image without a depth attachment in
    /// the render pass is a framebuffer that will not build, and a depth
    /// attachment without an image is one that has nothing to bind.
    scene: Option<Scene>,
    /// The map layer both world frames share (`world_layer`): terrain, sky,
    /// cloud sheet, water, the reflection's views and the post grey, with
    /// the setters whose bodies were the same text on both types.
    world: WorldLayer,
    /// The frame's depth attachment when there is a scene, readable one texel
    /// at a time for the map explorer's double-click camera aid
    /// ([`WindowUi::request_depth_pick`]). **This**, not the scene's own
    /// `DepthAttachment`, is what the framebuffer binds: a readback needs
    /// `TRANSFER_SRC` on the image. Same format query, so the render pass
    /// declares the format of the image it gets.
    pick: Option<DepthPick>,
    /// The UI covers the whole frame with an opaque layer
    /// (the open world map, faded in): the world records nothing, only the
    /// pass's clear and the UI ([`WindowUi::set_world_covered`]).
    world_covered: bool,
    /// A readback of the next presented frame was asked for
    /// ([`WindowUi::request_screenshot`]).
    screenshot_wanted: bool,
    /// The last frame read back, until [`WindowUi::take_screenshot`].
    screenshot: Option<crate::window_readback::Screenshot>,
    /// The next presented frame's 3D picture, before its interface, is to be
    /// read back too ([`WindowUi::request_scene_screenshot`]).
    scene_screenshot_wanted: bool,
    /// That picture, until [`WindowUi::take_scene_screenshot`].
    scene_screenshot: Option<crate::window_readback::Screenshot>,
    /// The UI's 3D viewport scenes: `Some` only on
    /// a [`WindowUi::with_viewports`] build, whose render pass has depth.
    viewports: Option<UiViewports>,
    /// The anti-aliasing (`crate::antialias`, `compose::aa`): `Some` on a
    /// depth pass; the world's passes are built for its sample count.
    aa: Option<aa::WindowAa>,
    /// Where the last [`WindowUi::render_segments`] spent its time.
    phases: FramePhases,
    /// The last presented frame's record split by pass
    /// ([`WindowUi::last_cpu_phases`]).
    cpu: Vec<pipelines::CpuPhase>,
    /// The GPU timestamps while `EDEN_FRAME_TIMING` is set
    /// ([`crate::gpu_timing`]) and the last finished frame's passes.
    gpu: (
        Option<crate::gpu_timing::GpuTimer>,
        Vec<crate::gpu_timing::GpuPhase>,
    ),
}

/// The sky bracket to splice, when a shell and its frame are both present.
/// The overhead cloud sheet and the frame it is drawn with.
type SheetDraw<'a> = (
    &'a crate::sky::CloudSheetPass,
    &'a crate::sky::SkyMesh,
    crate::sky::SheetFrames,
);

pub(crate) fn sky_draw<'a>(
    sky: Option<&'a SkyScene>,
    view: Option<&'a SkyFrame>,
    sheet: Option<SheetDraw<'a>>,
    day: Option<DaySkyDraw<'a>>,
) -> Option<SkyDraw<'a>> {
    let (sky, view) = (sky?, view?);
    Some(SkyDraw {
        pass: &sky.pass,
        mesh: &sky.mesh,
        sun: (sky.sun.as_ref())
            .filter(|_| day.is_none_or(|(day, _)| day.map_sun()))
            .map(|sun| (&sun.pass, &sun.mesh)),
        view,
        // Also the one drawn after the world, with the eye above it.
        sheet: sheet.filter(|_| !day.is_some_and(|(day, _)| day.is_painted())),
        day,
    })
}

/// The water to splice, when a disc and its frame are both present.
pub(crate) fn water_draw<'a>(
    water: Option<&'a WaterScene>,
    view: Option<&'a WaterFrame>,
) -> Option<WaterDraw<'a>> {
    let (water, view) = (water?, view?);
    Some(WaterDraw {
        pass: &water.pass,
        mesh: &water.mesh,
        view,
    })
}

/// The selection rings to splice in band 4, ahead of the water, on the
/// terrain's camera and fog.
pub(crate) fn ring_draw<'a>(
    ring: Option<&'a mut RingScene>,
    view: &TerrainView,
) -> Option<RingDraw<'a>> {
    ring.map(|ring| RingDraw {
        pass: &mut ring.pass,
        rings: &ring.rings,
        frame: RingFrame::new(view.camera, ring.time, &view.env),
    })
}

/// The parts of a [`WindowUi`] each host gets new: the UI pass (its
/// textures are the host's) and, on a depth pass, the 3D viewports.
#[derive(Debug)]
struct UiParts {
    pass: UiPass,
    viewports: Option<UiViewports>,
}

impl UiParts {
    fn new(device: &RenderDevice, subpass: &Subpass, viewports: bool) -> Result<Self, RenderError> {
        Ok(Self {
            pass: UiPass::new(device, subpass)?,
            viewports: if viewports {
                Some(UiViewports::new(device, subpass)?)
            } else {
                None
            },
        })
    }
}

/// The world's passes on a window's depth pass, with an empty [`Scene`]:
/// what [`WindowUi::with_scene`] and [`WindowUi::add_scene`] add.
#[derive(Debug)]
struct WorldParts {
    scene: Scene,
    post: crate::post::PostPass,
    oit: Option<crate::oit::Oit>,
    water_reflect: crate::water::reflect::WaterReflect,
    ring: RingScene,
    footprints: FootprintScene,
    markers: crate::agent_markers::AgentMarkerPass,
}

impl WorldParts {
    /// `formats` is `[colour, depth]`, the render pass's attachments.
    fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        formats: [Format; 2],
        &(framing, rig): &(SceneCamera, LightRig),
    ) -> Result<Self, RenderError> {
        let [colour, depth_format] = formats;
        let depth = DepthAttachment::new(device)?;
        let mut scene = Scene::new(device, subpass, depth, framing, rig)?;
        // A window never builds a pipeline inside a frame: a miss is built on
        // a worker and its draw waits.
        scene.set_async_pipelines(true);
        // `subpass` is the world's (`compose::aa`), at its sample count.
        let samples = crate::antialias::subpass_samples(subpass);
        let oit = if crate::oit::supported(device, samples) {
            Some(crate::oit::Oit::new(device, formats, samples)?)
        } else {
            None
        };
        Ok(Self {
            scene,
            post: crate::post::PostPass::new(device, subpass)?,
            oit,
            water_reflect: crate::water::reflect::WaterReflect::new(
                device,
                colour,
                depth_format,
                subpass,
            )?,
            ring: RingScene {
                pass: crate::select_ring::SelectRingPass::new(device, subpass)?,
                rings: Vec::new(),
                time: 0.0,
            },
            footprints: FootprintScene {
                pass: crate::footprints::FootprintPass::new(device, subpass)?,
                vertices: Vec::new(),
                indices: Vec::new(),
            },
            markers: crate::agent_markers::AgentMarkerPass::new(device, subpass)?,
        })
    }
}

/// The ring pass, the rings the next frame draws and their clock
/// ([`WindowUi::set_selection_rings`]).
#[derive(Debug)]
pub(crate) struct RingScene {
    pub(crate) pass: crate::select_ring::SelectRingPass,
    pub(crate) rings: Vec<crate::select_ring::SelectionRing>,
    pub(crate) time: f32,
}

/// The footprint pass and the prints the next frame draws
/// ([`WindowUi::set_footprints`]).
#[derive(Debug)]
pub(crate) struct FootprintScene {
    pub(crate) pass: crate::footprints::FootprintPass,
    pub(crate) vertices: Vec<u8>,
    pub(crate) indices: Vec<u32>,
}

/// The footprints to splice in band 4, on the terrain's camera and sun.
pub(crate) fn footprint_draw<'a>(
    prints: Option<&'a FootprintScene>,
    camera: crate::terrain::pass::CameraRelative,
    env: &crate::light::TerrainEnv,
) -> Option<crate::world_order::FootprintDraw<'a>> {
    let prints = prints.filter(|p| !p.indices.is_empty())?;
    let [x, y, z, _] = env.sun_direction;
    Some(crate::world_order::FootprintDraw {
        pass: &prints.pass,
        frame: crate::footprints::FootprintFrame {
            vertices: &prints.vertices,
            indices: &prints.indices,
            camera,
            sun_direction: [x, y, z],
        },
    })
}

/// A water pass and the one disc resident on it.
///
/// [`SkyScene`]'s shape, for [`SkyScene`]'s reason.
#[derive(Debug)]
pub(crate) struct WaterScene {
    pub(crate) pass: WaterPass,
    pub(crate) mesh: WaterMesh,
}

/// A sky pass and the one shell resident on it.
///
/// One struct rather than two `Option` fields because a pass without a mesh
/// draws nothing and a mesh without its pass cannot be drawn: they are made
/// together in [`WindowUi::load_sky`] and dropped together.
#[derive(Debug)]
pub(crate) struct SkyScene {
    pub(crate) pass: SkyPass,
    pub(crate) mesh: SkyMesh,
    /// The sun billboard, when the map authors one.
    ///
    /// **Inside `SkyScene` and not beside it**, because the sprite is drawn in
    /// the sky bracket, at the same depth as the shell, with the same
    /// [`SkyFrame`] — and because [`WindowUi::load_sky`] builds a *new* pass,
    /// so a sun surviving that call would be a sprite pointing at the previous
    /// map's sun. Dropping together is the property that makes that impossible.
    pub(crate) sun: Option<SunScene>,
}

/// The sun pass and its one quad.
#[derive(Debug)]
pub(crate) struct SunScene {
    pub(crate) pass: SunPass,
    pub(crate) mesh: SkyMesh,
}

/// The per-frame half of a terrain draw: where it is seen from, and how.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct TerrainView {
    pub(crate) camera: crate::terrain::pass::CameraRelative,
    pub(crate) options: [f32; 4],
    /// The map's own terrain light and fog. **Per map, not per frame** — see
    /// [`WindowUi::set_terrain_environment`], which is why it is set through
    /// its own method rather than through [`WindowUi::set_terrain_view`].
    pub(crate) env: crate::light::TerrainEnv,
}

impl Default for TerrainView {
    fn default() -> Self {
        Self {
            // Identity rather than zero: a zero matrix collapses every vertex
            // to the origin and draws nothing, which reads as "the terrain
            // failed to load" rather than "no camera has been set". `folded`
            // pairs it with a zero eye, which is the right default for a view
            // nobody has set a camera on.
            camera: crate::terrain::pass::CameraRelative::folded([
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ]),
            // Textured, blended -- the shipping configuration. `y = 0` draws the
            // base layer alone and a caller opts into it deliberately.
            options: [1.0, 1.0, 0.0, 0.0],
            // White and unfogged, for the same reason the camera is the
            // identity: white is the multiply's identity and `f = 1` is the
            // blend's, so a window nobody has given a map to draws the tiles
            // at their own colour rather than black or fogged out. Eden's
            // value, not the game's -- see `TerrainEnv::UNLIT`.
            env: crate::light::TerrainEnv::UNLIT,
        }
    }
}

impl WindowUi {
    /// Builds everything from a window handle.
    ///
    /// `window` is anything implementing `raw-window-handle`'s two traits --
    /// in practice `eden_platform::WindowTarget`, which this crate may not name
    /// and does not need to: the bound is generic, so the caller
    /// passes its own type and **`eden-cli` need not name `raw-window-handle`
    /// either**.
    ///
    /// `extent` is in **physical pixels**. Where the platform pins the surface
    /// size -- Windows and X11 do -- the surface's own report wins and this is
    /// advisory; on Wayland it is used.
    ///
    /// # Errors
    ///
    /// [`RenderError::Loader`] if no Vulkan driver is installed,
    /// [`RenderError::NoQueueFamily`] if no device can present to this surface,
    /// [`RenderError::UnusableSurface`] if it offers no acceptable format, and
    /// [`RenderError::Vulkan`] otherwise.
    pub fn new<W>(window: Arc<W>, extent: [u32; 2]) -> Result<Self, RenderError>
    where
        W: HasWindowHandle + HasDisplayHandle + Any + Send + Sync,
    {
        // These two need the window handle, and `winit`'s Windows backend
        // refuses to produce one off the main thread -- so they stay on the
        // caller's thread whatever it costs. Everything after them moves.
        let instance = windowed_instance(&*window)?;
        let surface = surface_from_window(&instance, window)?;

        on_deep_stack("build the window renderer", move || {
            Self::build(&instance, &surface, extent, None, false)
        })
    }

    /// [`WindowUi::new`] with a **depth attachment** in the UI pass and no
    /// world scene, so game frames can host 3D viewports
    /// ([`WindowUi::viewports`], [`WindowUi::render_segments`]). The UI
    /// pipelines neither test nor write depth there (`ui::ui_depth_state`).
    ///
    /// # Errors
    ///
    /// As [`WindowUi::new`], plus [`RenderError::NoDepthFormat`].
    pub fn with_viewports<W>(window: Arc<W>, extent: [u32; 2]) -> Result<Self, RenderError>
    where
        W: HasWindowHandle + HasDisplayHandle + Any + Send + Sync,
    {
        let instance = windowed_instance(&*window)?;
        let surface = surface_from_window(&instance, window)?;

        on_deep_stack("build the window renderer with viewports", move || {
            Self::build(&instance, &surface, extent, None, true)
        })
    }

    /// The 3D viewport scenes; `None` for a UI-only window not built by
    /// [`WindowUi::with_viewports`].
    pub fn viewports(&mut self) -> Option<&mut UiViewports> {
        self.viewports.as_mut()
    }

    /// What the UI pass samples, recorded before any render pass begins: the
    /// frame's texture uploads, then the UI's render targets (mechanism B),
    /// each rendered in its own pass.
    fn record_ui_inputs(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        uploads: &[UiTextureUpload<'_>],
        (extent, segments): ([u32; 2], &[UiSegment<'_>]),
    ) -> Result<(), RenderError> {
        for upload in uploads {
            self.pass.upload_texture(builder, upload)?;
        }
        // The cached UI layers that changed.
        self.pass.prepare_layers(builder, segments)?;
        if let Some(viewports) = self.viewports.as_mut() {
            viewports.prepare_targets(&mut self.pass, builder)?;
            // The cleared slots at the world's MSAA / scale.
            viewports.prepare_slots(&mut self.pass, builder, extent, segments)?;
        }
        Ok(())
    }

    /// The UI half of a frame, after the world: [`record_segments`].
    fn record_ui(
        &mut self,
        (builder, twin): (
            &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
            Option<crate::untracked::TwinPhase>,
        ),
        extent: [u32; 2],
        segments: &[UiSegment<'_>],
    ) -> Result<(), RenderError> {
        record_segments(
            &self.pass,
            self.viewports.as_mut(),
            (builder, twin),
            extent,
            segments,
        )
    }

    /// The same window renderer with a **3D pass under the UI**.
    ///
    /// The difference from [`WindowUi::new`] is not a flag on one code path:
    /// the render pass gains a depth attachment, which changes what pipelines
    /// may legally be built against its subpass. So the two are separate
    /// constructors for the same reason
    /// [`OffscreenTarget::with_depth`](crate::OffscreenTarget::with_depth) is
    /// a second constructor rather than an argument -- see its docs for the
    /// VUID, and `ui.rs`'s `ui_depth_state` for the half that had to become
    /// conditional.
    ///
    /// The scene is built empty. Load a subject with
    /// [`WindowUi::load_placeholder_subject`].
    ///
    /// `rig` is the scene's own lighting, and it is a parameter for the reason
    /// [`Scene::new`] gives: the rig is written into a uniform buffer at
    /// construction, so it cannot be supplied later, and when it defaulted the
    /// window silently drew every chapter under the pregame character doll's
    /// two directionals and a diagnostic grey. Build it with
    /// [`rig_uniform_from_scene_with_omni`](crate::light::rig_uniform_from_scene_with_omni).
    ///
    /// # Errors
    ///
    /// As [`WindowUi::new`], plus [`RenderError::NoDepthFormat`] if the device
    /// supports no depth-only format.
    pub fn with_scene<W>(
        window: Arc<W>,
        extent: [u32; 2],
        framing: SceneCamera,
        rig: LightRig,
    ) -> Result<Self, RenderError>
    where
        W: HasWindowHandle + HasDisplayHandle + Any + Send + Sync,
    {
        let instance = windowed_instance(&*window)?;
        let surface = surface_from_window(&instance, window)?;

        on_deep_stack("build the window renderer with a scene", move || {
            Self::build(&instance, &surface, extent, Some(&(framing, rig)), false)
        })
    }

    /// [`WindowUi::with_scene`] on `kept`'s device, surface and swapchain
    /// ([`WindowUi::add_scene`]) when the window's last host left one, else
    /// built new. A hand-over that fails drops `kept` first: a surface takes
    /// one swapchain.
    /// The device is created once, and the loading screen and the world draw on
    /// it.
    ///
    /// # Errors
    ///
    /// As [`WindowUi::with_scene`].
    pub fn with_scene_from<W>(
        kept: Option<Self>,
        window: Arc<W>,
        extent: [u32; 2],
        framing: SceneCamera,
        rig: LightRig,
    ) -> Result<Self, RenderError>
    where
        W: HasWindowHandle + HasDisplayHandle + Any + Send + Sync,
    {
        if let Some(mut kept) = kept {
            match kept
                .keep_extent(extent)
                .and_then(|()| kept.add_scene(framing, rig))
            {
                Ok(()) => return Ok(kept),
                Err(error) => {
                    tracing::warn!(%error, "the kept window renderer would not take a scene");
                }
            }
        }
        Self::with_scene(window, extent, framing, rig)
    }

    /// [`WindowUi::with_viewports`] on `kept`'s device, surface and
    /// swapchain ([`WindowUi::drop_scene`]) when the window's last host left
    /// one, else built new; as [`WindowUi::with_scene_from`].
    ///
    /// # Errors
    ///
    /// As [`WindowUi::with_viewports`].
    pub fn with_viewports_from<W>(
        kept: Option<Self>,
        window: Arc<W>,
        extent: [u32; 2],
    ) -> Result<Self, RenderError>
    where
        W: HasWindowHandle + HasDisplayHandle + Any + Send + Sync,
    {
        if let Some(mut kept) = kept {
            match kept.keep_extent(extent).and_then(|()| kept.drop_scene()) {
                Ok(()) => return Ok(kept),
                Err(error) => {
                    tracing::warn!(%error, "the kept window renderer would not drop its scene");
                }
            }
        }
        Self::with_viewports(window, extent)
    }

    /// The kept swapchain at the extent the new host was given, as a new one
    /// would be; nothing when it already is.
    fn keep_extent(&mut self, extent: [u32; 2]) -> Result<(), RenderError> {
        if self.extent() == extent {
            Ok(())
        } else {
            self.resize(extent)
        }
    }

    /// This renderer as [`WindowUi::with_scene`] would have built it, on the
    /// same device, surface, swapchain and render pass: the UI pass and the
    /// viewports new (no texture of the last host's), the world passes and
    /// an empty [`Scene`] built, and every map-level setting cleared.
    ///
    /// # Errors
    ///
    /// [`RenderError::NoDepthAttachment`] on a colour-only renderer
    /// ([`WindowUi::new`]); otherwise as [`WindowUi::with_scene`]'s pass and
    /// scene builds.
    pub fn add_scene(&mut self, framing: SceneCamera, rig: LightRig) -> Result<(), RenderError> {
        self.hand_over(Some((framing, rig)))
    }

    /// This renderer as [`WindowUi::with_viewports`] would have built it, on
    /// the same device, surface, swapchain and render pass: the world dropped,
    /// the UI pass and the viewports new.
    ///
    /// # Errors
    ///
    /// As [`WindowUi::add_scene`].
    pub fn drop_scene(&mut self) -> Result<(), RenderError> {
        self.hand_over(None)
    }

    /// [`WindowUi::add_scene`] and [`WindowUi::drop_scene`]: the parts a host
    /// owns, rebuilt on a deep stack (pipeline builds; module docs).
    #[allow(
        clippy::large_types_passed_by_value,
        reason = "moved into the deep-stack closure, which must own it"
    )]
    fn hand_over(
        &mut self,
        scene_setup: Option<(SceneCamera, LightRig)>,
    ) -> Result<(), RenderError> {
        let began = std::time::Instant::now();
        let depth_format = self
            .pick
            .as_ref()
            .map(DepthPick::format)
            .ok_or(RenderError::NoDepthAttachment)?;
        // The last host's frame finishes before its parts drop.
        self.target.wait_in_flight()?;
        let device = self.device.clone();
        let render_pass = Arc::clone(&self.render_pass);
        let colour = self.target.format();
        let with_scene = scene_setup.is_some();
        // The new world at the anti-aliasing asked for now (`compose::aa`).
        let world_pass = self.hand_over_aa(with_scene)?;
        let (ui, world) = on_deep_stack("hand the window renderer over", move || {
            let subpass = first_subpass(&render_pass)?;
            let world_subpass = first_subpass(&world_pass)?;
            let ui = UiParts::new(&device, &subpass, true)?;
            let world = scene_setup
                .as_ref()
                .map(|setup| {
                    WorldParts::new(&device, &world_subpass, [colour, depth_format], setup)
                })
                .transpose()?;
            Ok((ui, world))
        })?;
        self.pass = ui.pass;
        self.viewports = ui.viewports;
        self.install(world);
        tracing::info!(
            with_scene,
            ms = began.elapsed().as_secs_f64() * 1000.0,
            "window renderer handed over"
        );
        Ok(())
    }

    /// Installs `world` (or none) and clears every map-level setting: what a
    /// new renderer starts with.
    fn install(&mut self, world: Option<WorldParts>) {
        let (scene, post, oit, water_reflect, ring, footprints, markers) = match world {
            Some(w) => (
                Some(w.scene),
                Some(w.post),
                w.oit,
                Some(w.water_reflect),
                Some(w.ring),
                Some(w.footprints),
                Some(w.markers),
            ),
            None => (None, None, None, None, None, None, None),
        };
        self.scene = scene;
        self.world.post = post;
        self.world.oit = oit;
        self.world.water_reflect = water_reflect;
        self.world.ring = ring;
        self.world.footprints = footprints;
        self.world.markers = markers;
        self.world.terrain = None;
        self.world.terrain_view = TerrainView::default();
        self.world.shadow = None;
        self.world.sky = None;
        self.world.sky_view = None;
        self.world.day_sky = None;
        self.world.cloud_sheet = None;
        self.world.sheet_view = None;
        self.world.water = None;
        self.world.water_view = None;
        self.world.water_reflection_view = None;
        self.world.water_reflection_eye = None;
        self.world.water_reflection_props = None;
        self.world.post_grey = None;
        // Its pipelines are the last world pass's, too.
        self.world.fog = None;
        self.world.glow = None;
        if let Some(aa) = self.aa.as_mut() {
            aa.clear_map_settings();
        }
        self.screenshot_wanted = false;
        self.screenshot = None;
        self.scene_screenshot_wanted = false;
        self.scene_screenshot = None;
        self.phases = FramePhases::default();
        self.cpu.clear();
    }

    /// The half of construction that touches no window handle, so that it can
    /// run on a deep stack (module docs).
    #[allow(
        clippy::too_many_lines,
        reason = "one setup sequence, split out only for the stack"
    )]
    fn build(
        instance: &Arc<Instance>,
        surface: &Arc<Surface>,
        extent: [u32; 2],
        // By reference: a `LightRig` is 352 bytes and clippy's
        // `large_types_passed_by_value` floor is 256. It is `Copy`, so the one
        // arm below still takes its own.
        scene_setup: Option<&(SceneCamera, LightRig)>,
        // A depth-capable UI pass with no world scene, for 3D viewports
        // (`WindowUi::with_viewports`). Ignored when `scene_setup` is `Some`.
        ui_viewports: bool,
    ) -> Result<Self, RenderError> {
        let device = RenderDevice::new(instance, Some(surface))?;
        // No pass on the window's device builds a pipeline inside a frame.
        device.set_record_builds_off_thread(true);
        let target = SwapchainTarget::new(&device, surface, extent)?;

        // A scene or the viewports need a depth attachment, and the render
        // pass declares its format: the pick's depth image is the one the
        // framebuffer binds (`pick.view_for`), so the declared format and the
        // bound image's are one value rather than two queries that agree.
        let (render_pass, pick) = if scene_setup.is_some() || ui_viewports {
            let pick = DepthPick::new(&device)?;
            let render_pass = scene_render_pass(&device, target.format(), pick.format())?;
            (render_pass, Some(pick))
        } else {
            (ui_render_pass(&device, target.format())?, None)
        };

        let subpass = first_subpass(&render_pass)?;
        // The world window hosts 3D viewports too (the Inventory doll): its
        // scene pass already has depth.
        let ui = UiParts::new(&device, &subpass, pick.is_some())?;
        // A depth pass's anti-aliasing (`compose::aa`): the world is built
        // for the mode asked for now.
        let aa = pick
            .as_ref()
            .map(|pick| {
                let mode = match scene_setup {
                    Some(_) => crate::antialias::AntiAlias::requested(),
                    None => crate::antialias::AntiAlias::None,
                };
                aa::WindowAa::new(&device, [target.format(), pick.format()], mode)
            })
            .transpose()?;
        let world = match (scene_setup, pick.as_ref(), aa.as_ref()) {
            (Some(setup), Some(pick), Some(aa)) => Some(WorldParts::new(
                &device,
                &first_subpass(&aa.world_pass(&render_pass))?,
                [target.format(), pick.format()],
                setup,
            )?),
            _ => None,
        };

        tracing::debug!(
            device = device.device_name(),
            extent = ?target.extent(),
            format = ?target.format(),
            depth = ?subpass.subpass_desc().depth_stencil_attachment.is_some(),
            max_texture_side = device.max_texture_side(),
            "window renderer ready"
        );
        let gpu = crate::gpu_timing::GpuTimer::from_env(&device)?;

        let mut built = Self {
            device,
            target,
            render_pass,
            pass: ui.pass,
            scene: None,
            world: WorldLayer::default(),
            pick,
            world_covered: false,
            screenshot_wanted: false,
            screenshot: None,
            scene_screenshot_wanted: false,
            scene_screenshot: None,
            viewports: ui.viewports,
            aa,
            phases: FramePhases::default(),
            cpu: Vec::new(),
            gpu: (gpu, Vec::new()),
        };
        built.install(world);
        Ok(built)
    }

    /// Asks for the depth under `pixel` (physical pixels, origin top-left) of
    /// the next frame drawn. The map explorer's double-click camera aid —
    /// **not gameplay picking**; see [`crate::depth_pick`]. Ignored on the
    /// colour-only path, which has no depth.
    pub fn request_depth_pick(&mut self, pixel: [u32; 2]) {
        if let Some(pick) = self.pick.as_mut() {
            pick.request(pixel);
        }
    }

    /// The start of a window frame: under `frames_in_flight` 2
    /// ([`crate::FramesInFlight::Two`]) waits for the frame still on the GPU,
    /// so nothing the caller writes this frame (scene setters, uniforms,
    /// uploads) touches a buffer it reads. A no-op under the default 1.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the wait fails (device lost).
    pub fn begin_frame(&mut self) -> Result<(), RenderError> {
        self.target.wait_in_flight()
    }

    /// The `frames_in_flight` setting this window runs under.
    #[must_use]
    pub const fn frames_in_flight(&self) -> crate::FramesInFlight {
        self.target.frames_in_flight()
    }

    /// The depth sample for an earlier [`WindowUi::request_depth_pick`], once
    /// the GPU has produced it — usually one or two frames later. `None` until
    /// then.
    pub fn take_depth_pick(&mut self) -> Option<DepthSample> {
        self.pick.as_mut().and_then(DepthPick::poll)
    }

    /// Whether a depth pick is still outstanding. A caller that sleeps between
    /// frames must keep drawing while this holds, or the result never lands.
    #[must_use]
    pub fn depth_pick_busy(&self) -> bool {
        self.pick.as_ref().is_some_and(DepthPick::is_busy)
    }

    /// Asks for the next presented frame, UI included, to be read back to the
    /// host: the map viewer's triage capture. Ignored when the surface does
    /// not allow it ([`WindowUi::can_screenshot`]).
    pub const fn request_screenshot(&mut self) {
        self.screenshot_wanted = true;
    }

    /// Whether [`WindowUi::request_screenshot`] can produce anything.
    #[must_use]
    pub const fn can_screenshot(&self) -> bool {
        self.target.can_read_back()
    }

    /// The frame an earlier [`WindowUi::request_screenshot`] read back, once
    /// a frame has been presented; `None` before then, and when the frame's
    /// copy could not be read (the present did not wait on it).
    pub const fn take_screenshot(&mut self) -> Option<crate::window_readback::Screenshot> {
        self.screenshot.take()
    }

    /// Loads the placeholder subject into the scene.
    ///
    /// **This is the one line that changes when a decoded character is
    /// reachable from production code** -- see [`Scene::load_placeholder`].
    /// Does nothing on a renderer built by [`WindowUi::new`], which has no
    /// scene to load into; that is a no-op rather than an error because the
    /// caller that built a colour-only renderer has already said it wants no
    /// 3D.
    ///
    /// # Errors
    ///
    /// As [`Scene::load`].
    pub fn load_placeholder_subject(&mut self) -> Result<(), RenderError> {
        match self.scene.as_mut() {
            Some(scene) => scene.load_placeholder(),
            None => Ok(()),
        }
    }

    /// The 3D subject, for a caller loading a **real** character into it.
    ///
    /// `None` on a renderer built by [`WindowUi::new`], which has no scene --
    /// the same no-3D-was-asked-for case [`WindowUi::load_placeholder_subject`]
    /// treats as a no-op.
    ///
    /// **The narrowest thing that makes a decoded character reachable.** The
    /// composition root holds the geometry (`eden_client::CharacterGeometry`)
    /// and [`Scene::load`] already takes exactly the five values it hands over,
    /// so what was missing was only a way to reach the scene. Returning the
    /// scene rather than adding a second `load_*_subject` method keeps the
    /// upload contract in one place: `Scene::load` stays the only entry, and
    /// the placeholder above stays one of its callers rather than becoming a
    /// parallel path.
    pub fn scene(&mut self) -> Option<&mut Scene> {
        self.scene.as_mut()
    }

    /// Rebuilds the swapchain at `extent`.
    ///
    /// Safe to call with a zero extent: a minimised window reports `0 x 0` on
    /// Windows (measured by `eden-platform`), and this records the need to
    /// recreate without attempting an invalid swapchain.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if recreation fails for a reason other than the
    /// extent.
    pub fn resize(&mut self, extent: [u32; 2]) -> Result<(), RenderError> {
        self.target.recreate(extent)
    }

    /// The window's native surface was replaced (Android: back from the
    /// background): a new surface and swapchain from `window` on this
    /// renderer's device, so everything uploaded stays.
    ///
    /// # Errors
    ///
    /// [`SwapchainTarget::replace_surface`]'s, and the surface's creation.
    pub fn replace_window<W>(&mut self, window: Arc<W>, extent: [u32; 2]) -> Result<(), RenderError>
    where
        W: HasWindowHandle + HasDisplayHandle + Any + Send + Sync,
    {
        let instance = Arc::clone(self.device.device().instance());
        let surface = surface_from_window(&instance, window)?;
        self.target.replace_surface(&surface, extent)
    }

    /// OURS (the world map's low fps): `true` while an opaque UI layer covers the whole frame (the
    /// world map once faded in): the frame records no
    /// world (no shadow, reflection, terrain, sky, scene or post pass), so
    /// the picture is the same and the frame costs the UI alone.
    pub fn set_world_covered(&mut self, covered: bool) {
        self.world_covered = covered;
    }

    /// The swapchain's current extent, in pixels.
    #[must_use]
    pub fn extent(&self) -> [u32; 2] {
        self.target.extent()
    }

    /// The largest texture edge the device accepts, from `maxImageDimension2D`.
    ///
    /// This is the number `egui::Context::set_max_texture_side` wants: without it
    /// egui will happily grow a font atlas past what the device can upload, and
    /// the failure is a texture-creation error deep in a frame rather than a
    /// legible refusal. Only a renderer knows the limit; this is how it crosses
    /// the seam.
    #[must_use]
    pub fn max_texture_side(&self) -> u32 {
        self.device.max_texture_side()
    }

    /// Asks this renderer's card for its memory.
    #[must_use]
    pub fn card_probe(&self) -> crate::card_memory::CardProbe {
        self.device.card_probe()
    }

    /// How many textures are currently held.
    #[must_use]
    pub fn texture_count(&self) -> usize {
        self.pass.texture_count()
    }

    /// Forgets a texture. `epaint` emits these as `TexturesDelta::free`.
    pub fn free_texture(&mut self, id: UiTextureId) {
        self.pass.free_texture(id);
    }

    /// Draws one frame and presents it.
    ///
    /// `before_present` is called after the frame is recorded and immediately
    /// before the present is submitted. It exists for
    /// `winit::window::Window::pre_present_notify`: the hint has to be given at
    /// exactly this instant, and the present is on this side of the seam while the
    /// window is on the other. It is **not** called when the frame is skipped,
    /// because nothing is presented.
    ///
    /// Returns [`Frame::SkippedNeedsResize`] rather than an error when the
    /// swapchain is out of date; that is the ordinary result of the user
    /// dragging a window edge.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`], [`RenderError::UnknownUiTexture`]
    /// and [`RenderError::MeshIndexOutOfRange`] as [`UiPass`] defines them, and
    /// [`RenderError::Vulkan`] for a genuine GPU failure.
    pub fn render(
        &mut self,
        clear: [f32; 4],
        uploads: &[UiTextureUpload<'_>],
        meshes: &[UiMesh<'_>],
        before_present: impl FnOnce(),
    ) -> Result<Frame, RenderError> {
        self.render_segments(clear, uploads, &[UiSegment::Meshes(meshes)], before_present)
    }

    /// Presents the acquired `frame` with nothing recorded, and hands `error`,
    /// which it failed with, back.
    fn frame_failed(
        &mut self,
        frame: crate::swapchain::SwapchainFrame,
        error: RenderError,
    ) -> RenderError {
        if let Some(shadow) = self.world.shadow.as_mut() {
            shadow.frame_lost();
        }
        if let Err(present) = self.target.present_acquired(frame) {
            tracing::warn!(%present, "render: the failed frame's image was not presented");
        }
        error
    }

    /// [`WindowUi::render`] with the UI in paint-order segments: UI meshes
    /// and 3D viewport slots, recorded by
    /// [`record_segments`] after the world.
    ///
    /// # Errors
    ///
    /// As [`WindowUi::render`] and [`record_segments`]; a scene slot without
    /// [`WindowUi::with_viewports`] is [`RenderError::NoDepthAttachment`].
    pub fn render_segments(
        &mut self,
        clear: [f32; 4],
        uploads: &[UiTextureUpload<'_>],
        segments: &[UiSegment<'_>],
        before_present: impl FnOnce(),
    ) -> Result<Frame, RenderError> {
        let started = std::time::Instant::now();
        // Under `frames_in_flight` 2 the record runs while the
        // previous frame is still on the GPU; its host writes queue in the
        // frame gate and are applied after the wait below, before the submit.
        let deferred = self.target.frames_in_flight() == crate::FramesInFlight::Two;
        let gate = self.device.frame_gate().clone();
        gate.set_deferred(deferred)?;
        if !deferred {
            // `frames_in_flight` 2: the frame a caller did not `begin_frame` for.
            self.target.wait_in_flight()?;
            self.read_gpu();
        }
        let gated = std::time::Instant::now();
        // The Options row's anti-aliasing, before anything records.
        self.apply_anti_alias()?;
        let Some(frame) = self.target.acquire()? else {
            return Ok(Frame::SkippedNeedsResize);
        };
        let acquired = std::time::Instant::now();
        // A frame that fails after its acquire still presents the
        // image, with nothing recorded (`SwapchainTarget::present_acquired`).
        // Dropped unpresented, it stays acquired, and once the images the
        // swapchain allows are held, `acquire_next_image` blocks forever
        // (vulkano 0.35.2 `SwapchainAcquireFuture`'s `Drop`, its TODO).
        let (command_buffer, atlas_uploads, readbacks, (building, recorded)) =
            match self.record_frame(&frame, clear, (uploads, segments), acquired) {
                Ok(recorded) => recorded,
                Err(error) => return Err(self.frame_failed(frame, error)),
            };

        // The previous frame finishes, then this frame's writes.
        let waiting = std::time::Instant::now();
        if deferred {
            let applied = self.target.wait_in_flight().and_then(|()| gate.apply());
            if let Err(error) = applied {
                return Err(self.frame_failed(frame, error));
            }
            self.read_gpu_previous();
        }
        let waited = waiting.elapsed();

        let extent = self.target.extent();
        let index = frame.index;
        // Submitted here, signalling the present's
        // semaphore, so a refused submission is an error at this call site.
        let after = match atlas_uploads {
            Some(uploads) => crate::submit::Submit::signalled(
                frame
                    .acquire
                    .join(uploads)
                    .then_execute(Arc::clone(self.device.queue()), command_buffer)
                    .map_err(RenderError::vulkan("submit the frame"))?,
                "flush the frame",
            )
            .map(GpuFuture::boxed_send),
            None => crate::submit::Submit::signalled(
                frame
                    .acquire
                    .then_execute(Arc::clone(self.device.queue()), command_buffer)
                    .map_err(RenderError::vulkan("submit the frame"))?,
                "flush the frame",
            )
            .map(GpuFuture::boxed_send),
        };
        let after = match after {
            Ok(after) => after,
            // The host builds a new renderer; no swapchain helps this one.
            Err(error) if error.is_device_lost() => return Err(error),
            Err(error) => {
                // Leaked with its acquire: the image stays acquired, so the
                // swapchain is rebuilt and the frame skipped.
                tracing::warn!(%error, "render: the frame's submission was refused; frame skipped");
                if let Some(shadow) = self.world.shadow.as_mut() {
                    shadow.frame_lost();
                }
                self.target.refused()?;
                return Ok(Frame::SkippedNeedsResize);
            }
        };
        self.pass.frame_submitted();
        if let Some(viewports) = self.viewports.as_mut() {
            viewports.frame_submitted();
        }

        before_present();
        self.target.present(after, index)?;
        self.phases = FramePhases {
            acquire: acquired.duration_since(gated),
            gate: gated.duration_since(started).saturating_add(waited),
            record: recorded.duration_since(acquired),
            build: recorded.duration_since(building),
            submit_and_wait: recorded.elapsed(),
        };
        // `frames_in_flight` 1: `present` waited, so the stamps are ready
        // (deferred, they are read at the next frame's wait).
        if !deferred {
            self.read_gpu();
        }
        // The copy is finished once the frame is: `present` waited on its
        // fence, or (`frames_in_flight` 2) the wait happens here.
        let [readback, scene_readback] = readbacks;
        if readback.is_some() || scene_readback.is_some() {
            self.target.wait_in_flight()?;
        }
        if let Some(buffer) = readback {
            self.screenshot = crate::window_readback::read(&buffer, self.target.format(), extent);
        }
        if let Some(buffer) = scene_readback {
            self.scene_screenshot =
                crate::window_readback::read(&buffer, self.target.format(), extent);
        }
        Ok(Frame::Presented)
    }

    /// [`WindowUi::render_segments`] from its acquired `frame` to the built
    /// command buffer: everything that can fail between the acquire and the
    /// submission, so the caller presents the image on any error. Returns the
    /// command buffer, the atlas uploads it waits for, the readback, and the
    /// build's start and end.
    #[allow(
        clippy::too_many_lines,
        reason = "the frame's pass order reads as one; the OIT hand-off took it past 100"
    )]
    fn record_frame(
        &mut self,
        frame: &crate::swapchain::SwapchainFrame,
        clear: [f32; 4],
        (uploads, segments): (&[UiTextureUpload<'_>], &[UiSegment<'_>]),
        acquired: std::time::Instant,
    ) -> Result<RecordedFrame, RenderError> {
        let mut cpu = pipelines::CpuSplit::start(acquired, std::mem::take(&mut self.cpu));

        let extent = self.target.extent();
        // The world draws at the render scale's extent; the UI,
        // the pick's pixels and the readback stay the frame's.
        let world_extent = self.world_extent(extent);
        let mut builder = AutoCommandBufferBuilder::primary(
            self.device.command_buffer_allocator(),
            self.device.queue().queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )
        .map_err(RenderError::vulkan("begin the frame command buffer"))?;
        if let Some(gpu) = self.gpu.0.as_ref() {
            gpu.begin(&mut builder)?;
        }

        self.record_ui_inputs(&mut builder, uploads, (extent, segments))?;
        cpu.mark("UI uploads");
        // The scene's queued atlases (`Scene::queue_atlas`): their own
        // submission, which this frame's waits for.
        let atlas_uploads = match self.scene.as_mut() {
            Some(scene) => scene.submit_queued_atlases()?,
            None => None,
        };
        let gpu = self.gpu.0.as_ref();
        crate::gpu_timing::stamp(gpu, &mut builder, "UI uploads")?;
        cpu.mark("scene atlases");
        // The world's work before the pass, shared with
        // `OffscreenMap::render` (`WorldLayer::record_prepass`).
        let (aa_state, render_pass) = (&self.aa, &self.render_pass);
        // An opaque UI over the whole frame: no world.
        let world_drawn = !self.world_covered;
        if world_drawn {
            self.world.record_prepass(
                &mut builder,
                self.scene.as_mut(),
                (
                    [extent, world_extent],
                    &self.device,
                    &|| match aa_state.as_ref() {
                        Some(aa) => first_subpass(&aa.world_pass(render_pass)),
                        None => first_subpass(render_pass),
                    },
                ),
                gpu,
                &mut |name| cpu.mark(name),
            )?;
        }

        if let Some(aa) = self.aa.as_mut() {
            aa.finish_inputs = if world_drawn && aa.finish.is_some() {
                crate::render_scale::FinishInputs::of(&self.world)
            } else {
                crate::render_scale::FinishInputs::default()
            };
        }

        // The depth view is fetched with THIS frame's extent, which is the
        // swapchain's own report. A resize therefore cannot leave a
        // stale-extent depth image bound: there is no separate "resize the
        // depth" call to forget, because the size is checked where it is used.
        // See `DepthAttachment`.
        let depth = match self.pick.as_mut() {
            Some(pick) => Some(pick.view_for(world_extent)?),
            None => None,
        };
        let scene_copy = self.scene.as_ref().and_then(Scene::scene_copy_view);

        // Built per frame rather than cached per swapchain image. A
        // `vkCreateFramebuffer` per frame is negligible beside the draw, and
        // the cache it replaces is a table that must be invalidated on every
        // recreate -- a "forgot to rebuild on resize" bug that renders last
        // frame's size and looks like a driver problem. If a profile ever says
        // this matters, cache it then.
        //
        // One clear value per attachment. Depth clears to 1.0, the far plane
        // under this crate's `0..=1` range and `LESS_OR_EQUAL` test -- no
        // reversed-Z, for the reason `camera::perspective` gives. Under MSAA
        // or FXAA this is the world's own pass (`compose::aa`), and
        // `world_colour` the image it draws into.
        let (framebuffer, clear_values, world_colour) = aa::world_framebuffer(
            self.aa.as_mut(),
            (&self.device, &self.render_pass),
            (&frame.view, depth.as_ref()),
            [extent, world_extent],
            (
                clear,
                [
                    scene_copy.is_some(),
                    // The pair makes the copy at one sample; MSAA's twin
                    // does under MSAA.
                    self.world
                        .oit
                        .as_ref()
                        .is_some_and(|oit| !oit.multisampled())
                        && depth.is_some()
                        && crate::oit::enabled(),
                ],
            ),
        )?;

        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values,
                    ..RenderPassBeginInfo::framebuffer(framebuffer)
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .map_err(RenderError::vulkan("begin the frame render pass"))?
            .set_viewport(0, [viewport(world_extent)?].into_iter().collect())
            .map_err(RenderError::vulkan("set the frame viewport"))?;

        // **3D first, UI second, in one subpass**.
        // Vulkan sorts nothing: within a subpass the UI is on top because
        // it is recorded after the scene and does not depth-test, and the
        // scene is behind because it is recorded first and does. That is also
        // what the pregame surface wants, where the character stands behind
        // the panels rather than over them.
        //
        // The alternative order would put the UI under the character, and no
        // state setting recovers it: the UI's own draws overlap each other and
        // rely on being blended in submission order.
        // The terrain, the bands with the sky and water, then the markers and
        // the post quad, over the world and before the UI: shared with
        // `OffscreenMap::render` (`WorldLayer::record_pass`; the sky's place
        // in the bands is `world_order::record_world`'s).
        let aa_state = &self.aa;
        if world_drawn {
            self.world.record_pass(
                &mut builder,
                self.scene.as_mut(),
                crate::world_layer::WorldTargets {
                    extent: world_extent,
                    markers_apart: aa_state.as_ref().is_some_and(aa::WindowAa::finishes),
                    // Under MSAA the pair's scene is the samples.
                    oit: depth.as_ref().map(|depth| {
                        aa_state
                            .as_ref()
                            .and_then(|aa| aa.sample_views())
                            .unwrap_or((&world_colour, depth))
                    }),
                    twin: &|copy| aa_state.as_ref().and_then(|aa| aa.untracked_phase(copy)),
                },
                gpu,
                &mut |name| cpu.mark(name),
            )?;
        }
        // MSAA / FXAA / a render scale: the world's pass ends here
        // (resolved), and the UI's begins, with FXAA or the
        // downsample first (`compose::aa`).
        let split = self.split_for_ui(
            &mut builder,
            (&frame.view, depth.as_ref(), &world_colour),
            extent,
        )?;
        if split {
            crate::gpu_timing::stamp(self.gpu.0.as_ref(), &mut builder, "resolve, FXAA")?;
        }
        // The frame before its interface, when asked for (the bug report).
        let scene_readback =
            self.record_scene_readback(&mut builder, &frame.view, depth.as_ref(), extent)?;

        let twin = match (depth.as_ref(), self.aa.as_ref()) {
            (Some(depth), Some(aa)) => Some(aa.ui_twin_phase(&frame.view, depth)?),
            _ => None,
        };
        self.record_ui((&mut builder, twin), extent, segments)?;
        crate::gpu_timing::stamp(self.gpu.0.as_ref(), &mut builder, "UI")?;
        cpu.mark("UI");

        builder
            .end_render_pass(SubpassEndInfo::default())
            .map_err(RenderError::vulkan("end the frame render pass"))?;

        // After the pass, so the depth is final. Records nothing unless a pick
        // was requested.
        // (MSAA, FXAA: between the two passes, `compose::aa`.)
        let pick_now = self.picks_after();
        if let Some(pick) = self.pick.as_mut().filter(|_| pick_now) {
            pick.record_scaled(&mut builder, [extent, world_extent])?;
        }
        // Also after the pass: the triage capture wants the finished frame.
        let readback = self.record_readback(&mut builder, &frame.view, extent)?;
        crate::gpu_timing::stamp(self.gpu.0.as_ref(), &mut builder, "pick, readback")?;
        cpu.mark("pick, readback");

        let building = std::time::Instant::now();
        let command_buffer = builder
            .build()
            .map_err(RenderError::vulkan("build the frame command buffer"))?;
        let recorded = std::time::Instant::now();
        cpu.mark("build");
        self.cpu = cpu.into_marks();
        Ok((
            command_buffer,
            atlas_uploads,
            [readback, scene_readback],
            (building, recorded),
        ))
    }
}

/// The window render pass with **colour only**.
///
/// A free function rather than a block inside [`WindowUi::build`] so it can be
/// built against a device with **no surface and no window**, which is what
/// lets `the_window_render_passes_admit_the_pipelines_built_against_them`
/// assert on it at all.
fn ui_render_pass(device: &RenderDevice, colour: Format) -> Result<Arc<RenderPass>, RenderError> {
    vulkano::single_pass_renderpass!(
        Arc::clone(device.device()),
        attachments: {
            color: {
                format: colour,
                samples: 1,
                // `Clear`, not `Load`: a swapchain image comes back with
                // whatever the last frame that used it left behind, and
                // `DontCare` would leave the untouched margin of a partially
                // covered frame showing an older frame's pixels.
                load_op: Clear,
                store_op: Store,
            },
        },
        pass: { color: [color], depth_stencil: {} },
    )
    .map_err(RenderError::vulkan("create the window render pass"))
}

/// The window render pass with a **depth attachment beside the colour one**.
///
/// `store_op: Store` for depth: the map explorer's
/// double-click reads one depth texel back after the pass
/// ([`crate::depth_pick`]). It was `DontCare` while nothing read it.
///
/// # The hazard this shape exists to contain
///
/// vulkano 0.35.2 refuses a pipeline whose subpass has a depth/stencil
/// attachment while its `depth_stencil_state` is `None`
/// (`VUID-VkGraphicsPipelineCreateInfo-renderPass-06043`), and refuses the
/// converse too. **Both failures are at pipeline creation, at runtime**, so a
/// clean build proves nothing about either. Keeping the two passes as two
/// functions means the colour-only path cannot acquire a depth attachment by
/// accident, and the test below builds *both* pipelines against *both* passes
/// rather than reading a struct field that merely correlates with the hazard.
fn scene_render_pass(
    device: &RenderDevice,
    colour: Format,
    // Not named `depth`: `single_pass_renderpass!` binds each attachment name
    // as an identifier in its own scope, so a parameter called `depth` is
    // shadowed by the attachment and the macro reads the attachment's index
    // where the format belongs. It fails to compile, which is the good case.
    depth_format: Format,
) -> Result<Arc<RenderPass>, RenderError> {
    vulkano::single_pass_renderpass!(
        Arc::clone(device.device()),
        attachments: {
            color: {
                format: colour,
                samples: 1,
                load_op: Clear,
                store_op: Store,
            },
            depth: {
                format: depth_format,
                samples: 1,
                load_op: Clear,
                store_op: Store,
            },
        },
        pass: { color: [color], depth_stencil: {depth} },
    )
    .map_err(RenderError::vulkan("create the window depth render pass"))
}

/// Subpass 0 of `render_pass`, which both constructors above always have.
fn first_subpass(render_pass: &Arc<RenderPass>) -> Result<Subpass, RenderError> {
    Subpass::from(Arc::clone(render_pass), 0).ok_or(RenderError::Vulkan {
        context: "take the first subpass",
        source: "the window render pass has no subpass 0".into(),
    })
}

/// The framebuffer's attachments, in the order the render pass declares them.
fn attachments(colour: &Arc<ImageView>, depth: Option<&Arc<ImageView>>) -> Vec<Arc<ImageView>> {
    match depth {
        Some(depth) => vec![Arc::clone(colour), Arc::clone(depth)],
        None => vec![Arc::clone(colour)],
    }
}

/// A full-target viewport, with the extent narrowed losslessly to `f32`.
fn viewport(extent: [u32; 2]) -> Result<Viewport, RenderError> {
    let side = |value: u32| -> Result<f32, RenderError> {
        u16::try_from(value)
            .map(f32::from)
            .map_err(|_| RenderError::Vulkan {
                context: "narrow the viewport extent",
                source: format!("extent {value} exceeds any supported viewport dimension").into(),
            })
    };
    Ok(Viewport {
        offset: [0.0, 0.0],
        extent: [side(extent[0])?, side(extent[1])?],
        depth_range: 0.0..=1.0,
    })
}

#[cfg(test)]
mod tests {
    use vulkano::format::Format;

    use super::{UiParts, WorldParts, first_subpass, scene_render_pass, ui_render_pass};
    use crate::{
        gpu_tests::device_or_skip,
        light::rig_uniform,
        mesh::MeshPass,
        scene::{DepthAttachment, Scene, types::SceneCamera},
        ui::UiPass,
    };

    /// `B8G8R8A8_UNORM`, which `swapchain::ACCEPTED_FORMATS` leads with. A
    /// literal here rather than a surface query: these tests have no window,
    /// and the render pass does not care which of the two accepted formats it
    /// is given.
    const COLOUR: Format = Format::B8G8R8A8_UNORM;

    /// **The runtime hazard, asserted at the place it actually lives.**
    ///
    /// `VUID-VkGraphicsPipelineCreateInfo-renderPass-06043` is checked when a
    /// PIPELINE is created, not when a struct is filled in, so a field
    /// assertion only correlates with it. This builds every pipeline the
    /// window path builds, against both of the window path's render passes,
    /// and asserts on `subpass_desc().depth_stencil_attachment` -- the thing
    /// vulkano reads -- rather than on anything Eden stored beside it.
    ///
    /// Fails on a `UiPass` that sets no depth state while its subpass has a
    /// depth attachment, or one that sets a depth state unconditionally and is
    /// then built against the colour-only pass; a `scene_render_pass` that
    /// declares `depth_stencil: {}`; a `ui_render_pass` that acquires a depth
    /// attachment, which would break the eight colour-only pipelines this crate
    /// already has. Every one of those compiles cleanly.
    #[test]
    fn the_window_render_passes_admit_the_pipelines_built_against_them() {
        let Some(device) = device_or_skip("the window render passes") else {
            return;
        };

        let colour_only = ui_render_pass(&device, COLOUR).expect("the colour-only pass builds");
        let colour_only = first_subpass(&colour_only).expect("subpass 0");
        assert!(
            colour_only
                .subpass_desc()
                .depth_stencil_attachment
                .is_none(),
            "`WindowUi::new`'s render pass must stay colour-only: the UI \
             pipeline is the one the 2D pregame runs on, and a depth \
             attachment here changes what state it must set"
        );
        UiPass::new(&device, &colour_only).expect("the UI pass builds against a colour-only pass");

        let depth = DepthAttachment::new(&device).expect("a depth format");
        let with_depth =
            scene_render_pass(&device, COLOUR, depth.format()).expect("the depth pass builds");
        let with_depth = first_subpass(&with_depth).expect("subpass 0");
        assert!(
            with_depth.subpass_desc().depth_stencil_attachment.is_some(),
            "`WindowUi::with_scene`'s render pass must carry a depth \
             attachment, or the mesh pipeline's depth state is the invalid \
             combination instead"
        );
        // Both, and in this order: the mesh pass is the one that needs the
        // attachment, and the UI pass is the one that had to learn to
        // tolerate it.
        MeshPass::new(&device, &with_depth).expect("the mesh pass builds against a depth pass");
        UiPass::new(&device, &with_depth).expect("the UI pass builds against a depth pass");
    }

    /// **The stale-extent depth image, which is the resize defect.**
    ///
    /// A framebuffer takes its extent from its smallest attachment, so a depth
    /// image left at the previous window size does not fail loudly -- it
    /// shrinks the render area, and the frame is drawn into part of the
    /// window with the rest holding the clear colour. That reads as a
    /// compositor or driver problem rather than as a renderer bug.
    ///
    /// Fails on a `view_for` that allocates once and returns the same image
    /// forever, or one that only grows. The third assertion also fails a
    /// `view_for` that reallocates on every call, which would allocate a depth
    /// image per frame.
    #[test]
    fn a_resized_depth_attachment_is_reallocated_to_the_new_extent() {
        let Some(device) = device_or_skip("the frame depth attachment") else {
            return;
        };
        let mut depth = DepthAttachment::new(&device).expect("a depth format");

        let first = depth.view_for([64, 32]).expect("a depth view");
        assert_eq!(first.image().extent(), [64, 32, 1]);

        let again = depth.view_for([64, 32]).expect("a depth view");
        assert!(
            std::sync::Arc::ptr_eq(&first, &again),
            "an unchanged extent must reuse the image, or every frame \
             allocates a new depth attachment"
        );

        let resized = depth.view_for([128, 32]).expect("a depth view");
        assert_eq!(
            resized.image().extent(),
            [128, 32, 1],
            "a changed extent must reallocate, or the framebuffer silently \
             shrinks to the old depth image"
        );
        // And shrinking, which is the direction a framebuffer tolerates
        // without complaint and therefore the one that goes unnoticed.
        let shrunk = depth.view_for([16, 8]).expect("a depth view");
        assert_eq!(shrunk.image().extent(), [16, 8, 1]);
    }

    /// Each scene's passes allocate their descriptor sets from an allocator of
    /// their own, which goes with the scene, not from the device's shared one
    /// (where vulkano keeps a pool per layout for good). Fails when `Scene::new`
    /// lacks `with_own_descriptor_sets`.
    #[test]
    fn a_scene_allocates_its_descriptor_sets_on_its_own() {
        let Some(device) = device_or_skip("a scene's own descriptor sets") else {
            return;
        };
        let depth = DepthAttachment::new(&device).expect("a depth format");
        let render_pass =
            scene_render_pass(&device, COLOUR, depth.format()).expect("the depth pass builds");
        let subpass = first_subpass(&render_pass).expect("subpass 0");
        let depth_of = || DepthAttachment::new(&device).expect("a depth format");
        let first =
            Scene::new(&device, &subpass, depth_of(), framing(), rig_uniform()).expect("a scene");
        assert!(!first.pass_device().shares_descriptor_sets(&device));
        // Rebuilt as a doll is: each replaces the last, each its own.
        let mut last = first;
        for _ in 0..2 {
            let next = Scene::new(&device, &subpass, depth_of(), framing(), rig_uniform())
                .expect("a scene");
            assert!(
                !next
                    .pass_device()
                    .shares_descriptor_sets(last.pass_device())
            );
            last = next;
        }
        assert!(last.is_empty());
    }

    /// **The hand-over's seam**: a window's parts rebuilt on the device and
    /// render pass an earlier host built, pregame → world → pregame → world,
    /// as `WindowUi::add_scene` / `drop_scene` do (a swapchain needs a
    /// window; the parts are everything else they build).
    ///
    /// Fails on a `WorldParts` that builds its own render pass or depth format
    /// (a pipeline against a pass the framebuffer does not use); a pass whose
    /// second build on one device fails (a cached object that refuses a
    /// rebuild); a world that comes back with the last one's subject.
    #[test]
    fn a_kept_device_takes_the_world_and_gives_it_back() {
        let Some(device) = device_or_skip("the window hand-over") else {
            return;
        };
        let pick = crate::depth_pick::DepthPick::new(&device).expect("a depth format");
        let render_pass =
            scene_render_pass(&device, COLOUR, pick.format()).expect("the depth pass builds");
        let subpass = first_subpass(&render_pass).expect("subpass 0");
        let setup = (framing(), rig_uniform());
        for _ in 0..2 {
            let pregame = UiParts::new(&device, &subpass, true).expect("the pregame's parts");
            assert!(pregame.viewports.is_some(), "a depth pass hosts viewports");
            drop(pregame);
            let world = UiParts::new(&device, &subpass, true).expect("the world's UI parts");
            let parts = WorldParts::new(&device, &subpass, [COLOUR, pick.format()], &setup)
                .expect("the world's passes build on the kept device");
            assert!(parts.scene.is_empty(), "a handed-over scene starts empty");
            drop((world, parts));
        }
    }

    /// The composition root's own framing, restated here so the tests above do
    /// not have to reach into `eden-cli`.
    fn framing() -> SceneCamera {
        SceneCamera {
            up: [0.0, 0.0, -1.0],
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: std::f32::consts::FRAC_PI_6,
        }
    }

    /// A skipped frame is tried again soon, never at once: a surface stuck
    /// at a zero extent (Android, back from the background) spun the loop
    /// at one full core with nothing drawn.
    #[test]
    fn a_skipped_frame_is_retried_soon_not_at_once() {
        use super::Frame;
        let wait = Frame::SkippedNeedsResize.retry_within();
        assert!(
            wait.is_some_and(|w| w >= std::time::Duration::from_millis(10)),
            "{wait:?}"
        );
        assert!(wait.is_some_and(|w| w <= std::time::Duration::from_millis(100)));
        assert_eq!(Frame::Presented.retry_within(), None);
    }
}
