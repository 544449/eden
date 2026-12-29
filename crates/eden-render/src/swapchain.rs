//! Surface, swapchain, format and present-mode selection, resize, present.
//!
//! # The seam
//!
//! [`surface_from_window`] is the whole of this crate's contact with the window
//! system, and it names `raw-window-handle`, not `winit`.
//! `eden-platform` owns the window and hands the handle across; nothing here
//! knows what produced it, and nothing here can pump an event loop.
//!
//! # Format selection, and why it is not a preference
//!
//! The pass in [`crate::ui`] writes `epaint`'s colour values through unchanged,
//! and the offscreen harness in [`crate::offscreen`] asserts on exact bytes. An
//! `_SRGB` swapchain image would apply a transfer function on store, so what
//! reaches the screen would not be what the shader wrote. Selection therefore
//! **requires** a non-sRGB `UNORM` format and fails loudly if the surface offers
//! none, rather than silently falling back to `_SRGB` and shipping a picture
//! that is subtly wrong everywhere. The Vulkan `VK_KHR_surface` specification
//! guarantees at least one format but names none, so this can in principle fail;
//! Assumed: it does not fail on any driver Eden targets, because
//! `B8G8R8A8_UNORM` is universally present in practice.
//!
//! # Present mode
//!
//! The Options window's "Wait for vertical sync" (client flag `0x41`, the
//! [`VSYNC_SWITCH`] switch) picks it, as the client's D3D9 device does
//! (`D3DPRESENT_INTERVAL_ONE` when set, else `D3DPRESENT_INTERVAL_IMMEDIATE`).
//! On: `Fifo`, which Vulkan requires every implementation to support, so it
//! cannot fail. Off: `Immediate` (the client's, tearing allowed) where offered,
//! else `Mailbox` (unpaced, tear-free), else `Fifo`. The client resets its
//! device on a change; [`SwapchainTarget::acquire`] rebuilds the swapchain the
//! next frame.
//!
//! # Resize
//!
//! [`SwapchainTarget::acquire`] reports `Ok(None)` when the swapchain is out of
//! date, which is the caller's cue to call [`SwapchainTarget::recreate`] with the
//! new extent and try again on the next frame. Returning `None` rather than an
//! error is deliberate: an out-of-date swapchain is the *normal* outcome of the
//! user dragging a window edge, and a caller that has to distinguish it from a
//! real failure by matching on an error variant will get it wrong.

use std::{any::Any, sync::Arc};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use vulkano::{
    Validated, VulkanError,
    format::Format,
    image::{Image, ImageUsage, view::ImageView},
    instance::Instance,
    swapchain::{
        ColorSpace, PresentMode, Surface, SurfaceInfo, Swapchain, SwapchainAcquireFuture,
        SwapchainCreateInfo, SwapchainPresentInfo, acquire_next_image,
    },
    sync::{GpuFuture, future::SubmitAnyBuilder, semaphore::Semaphore},
};

use crate::{device::RenderDevice, error::RenderError};

/// Swapchain formats Eden will accept, best first.
///
/// All non-sRGB. See the module docs for why that is a requirement and not a
/// taste. `B8G8R8A8_UNORM` leads because it is the near-universal native
/// surface format on Windows and macOS.
const ACCEPTED_FORMATS: [Format; 2] = [Format::B8G8R8A8_UNORM, Format::R8G8B8A8_UNORM];

/// "Wait for vertical sync" (`crate::switches`): off only for `0`, as the
/// client's default is on. The Options window sets it from client flag
/// `0x41`; the environment variable overrides it for a run.
pub const VSYNC_SWITCH: &str = "EDEN_VSYNC";

/// Whether [`VSYNC_SWITCH`] asks for vertical sync.
fn wants_vsync() -> bool {
    crate::switches::on(VSYNC_SWITCH)
}

/// The window's `frames_in_flight` setting (`crate::switches`): `1` for
/// [`FramesInFlight::One`], anything else [`FramesInFlight::Two`].
pub const FRAMES_IN_FLIGHT_SWITCH: &str = "EDEN_FRAMES_IN_FLIGHT";

/// How many frames the window lets the GPU hold while the CPU starts the
/// next. **Two**; one stays selectable (`frames_in_flight 1`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FramesInFlight {
    /// [`SwapchainTarget::present`] waits on the frame's fence: the CPU
    /// starts the next frame only after the GPU finished this one.
    One,
    /// `present` leaves the fence in the device's
    /// [`crate::frame_gate::FrameGate`] and returns: the next frame's CPU work
    /// overlaps this frame's GPU work, and every host write into a buffer
    /// the frame may still read waits the gate first (the render's top, the
    /// upload and setter paths the gate's module lists).
    #[default]
    Two,
}

impl FramesInFlight {
    /// The setting's value: `1` is [`Self::One`], anything else (unset
    /// included) [`Self::Two`].
    #[must_use]
    pub fn from_setting(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some("1") => Self::One,
            _ => Self::Two,
        }
    }

    /// [`FRAMES_IN_FLIGHT_SWITCH`] now.
    #[must_use]
    pub fn from_switch() -> Self {
        Self::from_setting(crate::switches::var(FRAMES_IN_FLIGHT_SWITCH).as_deref())
    }
}

/// Creates a surface from a window handle.
///
/// `window` is an `Arc` because vulkano keeps it alive for the surface's
/// lifetime -- the safe half of `Surface::from_window`, as against
/// `from_window_ref`, which makes the caller promise the window outlives the
/// surface. Eden takes the safe half; a dangling surface is a use-after-free in
/// the driver, and there is nothing to gain here by owning that risk.
///
/// # Errors
///
/// [`RenderError::Vulkan`] if the handle cannot be read or the surface cannot
/// be created.
pub fn surface_from_window(
    instance: &Arc<Instance>,
    window: Arc<impl HasWindowHandle + HasDisplayHandle + Any + Send + Sync>,
) -> Result<Arc<Surface>, RenderError> {
    Surface::from_window(Arc::clone(instance), window)
        .map_err(RenderError::vulkan("create the window surface"))
}

/// A swapchain and its image views, with the state needed to recreate them.
///
/// Named for the swapchain rather than the window on purpose: `eden-platform`
/// already exports a `WindowTarget` (the `raw-window-handle` seam itself), and
/// `eden-cli` is the composition root that imports both. Two `WindowTarget`s in
/// one file would need aliasing at every use.
#[derive(Debug)]
pub struct SwapchainTarget {
    device: RenderDevice,
    swapchain: Arc<Swapchain>,
    views: Vec<Arc<ImageView>>,
    /// Set when acquire or present reported the swapchain out of date or
    /// suboptimal. The caller clears it by calling [`SwapchainTarget::recreate`].
    needs_recreate: bool,
    /// Whether the images carry `TRANSFER_SRC`: the triage capture's readback
    /// (`window_readback`). Set once; `recreate` keeps the usage.
    readable: bool,
    /// The present modes the surface offers.
    present_modes: Vec<PresentMode>,
    /// The vertical sync the swapchain was made with ([`VSYNC_SWITCH`]).
    vsync: bool,
    /// The `crate::switches::generation` last looked at for it.
    switches_seen: u64,
    /// [`FRAMES_IN_FLIGHT_SWITCH`], read with the vertical sync.
    frames_in_flight: FramesInFlight,
    /// The semaphores the presents wait.
    present_waits: PresentWaits<Arc<Semaphore>>,
    /// Images acquired and not yet handed to [`SwapchainTarget::present`]
    /// Nonzero at the next acquire means one was dropped
    /// unpresented, which [`SwapchainTarget::acquire`] reports.
    unpresented: u32,
}

/// What each image's last present waits for, held until it may be used again.
///
/// A present is done with its semaphore only once its image is acquired again;
/// the frame's fence signals earlier, and vulkano hands a dropped semaphore to
/// the next submission. The swapchain a rebuild replaced may still present,
/// and none of its images is acquired again: its waits are held to the next
/// rebuild.
#[derive(Debug)]
struct PresentWaits<T> {
    images: Vec<Vec<T>>,
    replaced: Vec<T>,
}

impl<T> PresentWaits<T> {
    fn new(images: usize) -> Self {
        Self {
            images: std::iter::repeat_with(Vec::new).take(images).collect(),
            replaced: Vec::new(),
        }
    }

    /// Image `index` was acquired: its last present is done.
    fn acquired(&mut self, index: u32) {
        if let Some(held) = self.image(index) {
            held.clear();
        }
    }

    /// Image `index` is presented once `waits` signal.
    fn presented(&mut self, index: u32, waits: impl IntoIterator<Item = T>) {
        if let Some(held) = self.image(index) {
            held.extend(waits);
        }
    }

    /// The swapchain was rebuilt with `images` images.
    fn rebuilt(&mut self, images: usize) {
        let waits = std::mem::replace(self, Self::new(images));
        self.replaced = waits.images.into_iter().flatten().collect();
    }

    fn image(&mut self, index: u32) -> Option<&mut Vec<T>> {
        self.images.get_mut(usize::try_from(index).ok()?)
    }
}

/// A swapchain image acquired for the current frame.
///
/// Not `AcquiredImage`: `vulkano::swapchain::AcquiredImage` is a different
/// public type and a caller reaching for both would have to alias one.
///
/// Holds the acquire future, which must be joined before any work that writes
/// to [`SwapchainFrame::view`] and must be passed back to
/// [`SwapchainTarget::present`].
pub struct SwapchainFrame {
    /// Index of the acquired image within the swapchain.
    pub index: u32,
    /// A view of the acquired image, to render into.
    pub view: Arc<ImageView>,
    /// The future that signals when the image is safe to write.
    pub acquire: SwapchainAcquireFuture,
}

impl std::fmt::Debug for SwapchainFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // `SwapchainAcquireFuture` is not `Debug`, and the index is the only
        // part worth printing anyway.
        f.debug_struct("SwapchainFrame")
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

impl SwapchainTarget {
    /// Creates the swapchain for `surface` at `extent`.
    ///
    /// `extent` is in **physical pixels**, not logical points. The surface's
    /// reported `current_extent` wins when the platform pins it -- which
    /// Windows and X11 do -- and `extent` is used only where the platform
    /// leaves it to the application, which is Wayland.
    ///
    /// # Errors
    ///
    /// [`RenderError::UnusableSurface`] if the surface offers no acceptable
    /// format or no composite-alpha mode, or is zero-sized (a minimised
    /// window: build again on the next resize), and [`RenderError::Vulkan`]
    /// otherwise.
    pub fn new(
        device: &RenderDevice,
        surface: &Arc<Surface>,
        extent: [u32; 2],
    ) -> Result<Self, RenderError> {
        let physical_device = device.device().physical_device();

        let capabilities = physical_device
            .surface_capabilities(surface, SurfaceInfo::default())
            .map_err(RenderError::vulkan("query the surface capabilities"))?;

        let (image_format, image_color_space) = select_format(
            &physical_device
                .surface_formats(surface, SurfaceInfo::default())
                .map_err(RenderError::vulkan("query the surface formats"))?,
        )?;

        let present_modes: Vec<PresentMode> = physical_device
            .surface_present_modes(surface, SurfaceInfo::default())
            .map_err(RenderError::vulkan("query the surface present modes"))?
            .into_iter()
            .collect();
        let switches_seen = crate::switches::generation();
        let vsync = wants_vsync();
        let present_mode = select_present_mode(&present_modes, vsync);

        let composite_alpha = capabilities
            .supported_composite_alpha
            .into_iter()
            .next()
            .ok_or(RenderError::UnusableSurface("composite alpha mode"))?;

        // One more than the minimum, so the CPU has an image to work on while
        // the display holds one; clamped to the maximum when there is one.
        let min_image_count = capabilities
            .min_image_count
            .saturating_add(1)
            .min(capabilities.max_image_count.unwrap_or(u32::MAX));

        let image_extent = creation_extent(
            capabilities.current_extent,
            (capabilities.min_image_extent, capabilities.max_image_extent),
            extent,
        )?;

        // `TRANSFER_SRC` only where the surface offers it; without it the
        // window draws exactly as before and cannot be read back.
        let readable = capabilities
            .supported_usage_flags
            .contains(ImageUsage::TRANSFER_SRC);
        let image_usage = if readable {
            ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC
        } else {
            ImageUsage::COLOR_ATTACHMENT
        };
        // `TRANSFER_DST` where offered: MSAA's resolve by a copy writes the
        // image (`antialias::RESOLVE_COPY_SWITCH`); without it the world
        // resolves into its own image first.
        let image_usage =
            image_usage | (capabilities.supported_usage_flags & ImageUsage::TRANSFER_DST);

        let (swapchain, images) = Swapchain::new(
            Arc::clone(device.device()),
            Arc::clone(surface),
            SwapchainCreateInfo {
                min_image_count,
                image_format,
                image_color_space,
                image_extent,
                image_usage,
                composite_alpha,
                present_mode,
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the swapchain"))?;

        tracing::debug!(
            ?image_format,
            ?present_mode,
            ?image_extent,
            image_count = images.len(),
            "created swapchain"
        );
        log_surface("created", &capabilities, image_extent);

        Ok(Self {
            device: device.clone(),
            swapchain,
            views: image_views(&images)?,
            needs_recreate: false,
            readable,
            present_modes,
            vsync,
            switches_seen,
            frames_in_flight: FramesInFlight::from_switch(),
            present_waits: PresentWaits::new(images.len()),
            unpresented: 0,
        })
    }

    /// The `frames_in_flight` setting the window runs under.
    #[must_use]
    pub const fn frames_in_flight(&self) -> FramesInFlight {
        self.frames_in_flight
    }

    /// Waits for the last presented frame when [`FramesInFlight::Two`] kept
    /// it; a no-op otherwise. Call it before the host writes anything that
    /// frame's commands read.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the wait fails (device lost).
    pub fn wait_in_flight(&mut self) -> Result<(), RenderError> {
        self.device.frame_gate().wait()
    }

    /// A new swapchain on `surface` (the window's native surface was
    /// replaced: Android hands a new one when the app returns to the
    /// foreground), on the same device and with the same format.
    ///
    /// # Errors
    ///
    /// As [`SwapchainTarget::new`]; [`RenderError::UnusableSurface`] when the
    /// new surface's format is not the one the render passes were built for.
    pub fn replace_surface(
        &mut self,
        surface: &Arc<Surface>,
        extent: [u32; 2],
    ) -> Result<(), RenderError> {
        self.wait_in_flight()?;
        let format = self.format();
        let next = Self::new(&self.device, surface, extent)?;
        if next.format() != format {
            return Err(RenderError::UnusableSurface(
                "a replaced surface's format differs from the render pass's",
            ));
        }
        let mut waits = std::mem::replace(&mut self.present_waits, PresentWaits::new(0));
        waits.rebuilt(next.views.len());
        *self = next;
        self.present_waits = waits;
        Ok(())
    }

    /// Rebuilds the swapchain at `extent`, keeping every other setting.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if recreation fails for a reason other than the
    /// extent, which the caller cannot usefully retry.
    pub fn recreate(&mut self, extent: [u32; 2]) -> Result<(), RenderError> {
        // The old images may still be in a frame in flight.
        self.wait_in_flight()?;
        let capabilities = self
            .device
            .device()
            .physical_device()
            .surface_capabilities(self.swapchain.surface(), SurfaceInfo::default())
            .map_err(RenderError::vulkan("query the surface capabilities"))?;

        let image_extent = capabilities.current_extent.unwrap_or(extent);

        // A minimised window reports a zero extent, which is not a valid
        // swapchain. Leave the old one in place and stay marked for recreation
        // so the next non-zero resize succeeds; the caller must not render in
        // the meantime, which `acquire` enforces by returning `None`.
        if image_extent[0] == 0 || image_extent[1] == 0 {
            self.needs_recreate = true;
            return Ok(());
        }

        let (swapchain, images) = self
            .swapchain
            .recreate(SwapchainCreateInfo {
                image_extent,
                present_mode: select_present_mode(&self.present_modes, self.vsync),
                ..self.swapchain.create_info()
            })
            .map_err(RenderError::vulkan("recreate the swapchain"))?;
        log_surface("recreated", &capabilities, image_extent);

        self.swapchain = swapchain;
        self.present_waits.rebuilt(images.len());
        self.views = image_views(&images)?;
        self.needs_recreate = false;
        Ok(())
    }

    /// Whether a presented image can be copied out (`TRANSFER_SRC`).
    #[must_use]
    pub const fn can_read_back(&self) -> bool {
        self.readable
    }

    /// Android: whether the surface's pinned extent is no longer the
    /// swapchain's (logged with its transform when it moved).
    #[cfg(target_os = "android")]
    fn surface_extent_moved(&self) -> Result<bool, RenderError> {
        let capabilities = self
            .device
            .device()
            .physical_device()
            .surface_capabilities(self.swapchain.surface(), SurfaceInfo::default())
            .map_err(RenderError::vulkan("query the surface capabilities"))?;
        let moved = capabilities
            .current_extent
            .is_some_and(|extent| extent != self.extent());
        if moved {
            log_surface("moved", &capabilities, self.extent());
        }
        Ok(moved)
    }

    /// Whether the swapchain must be recreated before the next frame.
    #[must_use]
    pub fn needs_recreate(&self) -> bool {
        self.needs_recreate
    }

    /// The swapchain's current image extent, in pixels.
    #[must_use]
    pub fn extent(&self) -> [u32; 2] {
        self.swapchain.image_extent()
    }

    /// One line for the log: extent, present mode, image count and the
    /// `frames_in_flight` setting ("1920x1080, present mode Fifo, 3 images,
    /// 1 frame in flight").
    #[must_use]
    pub fn describe(&self) -> String {
        let [width, height] = self.extent();
        let in_flight = match self.frames_in_flight {
            FramesInFlight::One => "1 frame",
            FramesInFlight::Two => "2 frames",
        };
        format!(
            "{width}x{height}, present mode {:?}, {} images, {in_flight} in flight",
            self.swapchain.present_mode(),
            self.views.len(),
        )
    }

    /// The swapchain's image format.
    #[must_use]
    pub fn format(&self) -> Format {
        self.swapchain.image_format()
    }

    /// Acquires the next image, or `Ok(None)` if the swapchain must be recreated.
    ///
    /// `Ok(None)` is the ordinary resize path, not a failure. See the module
    /// docs.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a genuine acquire failure -- device lost,
    /// surface lost, out of memory.
    pub fn acquire(&mut self) -> Result<Option<SwapchainFrame>, RenderError> {
        // The vertical sync changed (the Options window): the swapchain is
        // rebuilt with the new present mode at its own extent.
        let generation = crate::switches::generation();
        if generation != self.switches_seen {
            self.switches_seen = generation;
            self.frames_in_flight = FramesInFlight::from_switch();
            let vsync = wants_vsync();
            if vsync != self.vsync {
                self.vsync = vsync;
                self.recreate(self.extent())?;
            }
        }
        // Android: a window resumed portrait and turned landscape after
        // (the activity re-applies its orientation) reports no out-of-date
        // and no suboptimal: the system scales the old images into it,
        // stretched. The surface's extent is compared each frame instead.
        #[cfg(target_os = "android")]
        if !self.needs_recreate && self.surface_extent_moved()? {
            self.needs_recreate = true;
        }
        // No resize may follow an out-of-date swapchain (Android, back from
        // the background): it rebuilds itself at the surface's extent here, and
        // stays skipped while that extent is zero.
        if self.needs_recreate {
            self.recreate(self.extent())?;
            if self.needs_recreate {
                return Ok(None);
            }
        }
        // An image acquired and never presented stays acquired; once
        // the swapchain's allowance is held, the acquire below blocks forever.
        if self.unpresented != 0 {
            tracing::warn!(
                unpresented = self.unpresented,
                "an acquired swapchain image was dropped without being presented; \
                 an acquire may now block forever"
            );
            self.unpresented = 0;
        }

        let (index, suboptimal, acquire) =
            match acquire_next_image(Arc::clone(&self.swapchain), None) {
                Ok(acquired) => {
                    self.unpresented = self.unpresented.saturating_add(1);
                    acquired
                }
                Err(Validated::Error(VulkanError::OutOfDate)) => {
                    self.needs_recreate = true;
                    return Ok(None);
                }
                Err(error) => {
                    return Err(RenderError::vulkan("acquire the next swapchain image")(
                        error,
                    ));
                }
            };

        self.present_waits.acquired(index);

        // Suboptimal means the frame will still present correctly but the
        // swapchain no longer matches the surface. Render this frame, then
        // recreate -- dropping it would drop a frame for no benefit.
        if suboptimal {
            self.needs_recreate = true;
        }

        let view = self
            .views
            .get(usize::try_from(index).unwrap_or(usize::MAX))
            .ok_or(RenderError::Vulkan {
                context: "look up the acquired swapchain image",
                source: format!("image index {index} is outside the swapchain").into(),
            })?;

        Ok(Some(SwapchainFrame {
            index,
            view: Arc::clone(view),
            acquire,
        }))
    }

    /// Presents an acquired image with nothing recorded against it.
    ///
    /// The frame loop reduced to its skeleton: acquire, present. It exists
    /// because a caller wiring the swapchain up has no pass yet, and proving the
    /// acquire/present round trip before there is one is worth a three-line
    /// method. `frame.acquire` is consumed, which is what makes it impossible
    /// to call this *and* submit work against the same frame.
    ///
    /// # Errors
    ///
    /// As [`SwapchainTarget::present`].
    pub fn present_acquired(&mut self, frame: SwapchainFrame) -> Result<(), RenderError> {
        let index = frame.index;
        self.present(frame.acquire.boxed_send(), index)
    }

    /// The acquired frame's submission was refused and
    /// leaked with its acquire (`crate::submit`); the image stays acquired,
    /// so the swapchain is rebuilt at its extent.
    ///
    /// # Errors
    ///
    /// As [`SwapchainTarget::recreate`].
    pub fn refused(&mut self) -> Result<(), RenderError> {
        self.unpresented = self.unpresented.saturating_sub(1);
        self.recreate(self.extent())
    }

    /// Presents `index` once `after` has signalled.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a genuine present failure. An out-of-date
    /// swapchain is **not** an error: it sets the recreate flag and returns
    /// `Ok`, matching [`SwapchainTarget::acquire`].
    pub fn present(
        &mut self,
        after: Box<dyn GpuFuture + Send>,
        index: u32,
    ) -> Result<(), RenderError> {
        self.unpresented = self.unpresented.saturating_sub(1);
        // SAFETY: asks for the submission without making it: only the present
        // below submits what `after` names. `after` ends in a signalled
        // semaphore or an acquire, which answer the same one every time.
        let waits = unsafe { after.build_submission() };
        if let Ok(SubmitAnyBuilder::SemaphoresWait(semaphores)) = waits {
            self.present_waits.presented(index, semaphores);
        }
        let presented = after
            .then_swapchain_present(
                Arc::clone(self.device.queue()),
                SwapchainPresentInfo::swapchain_image_index(Arc::clone(&self.swapchain), index),
            )
            .then_signal_fence_and_flush();

        // A frame still held (the setting changed, or a caller skipped
        // `wait_in_flight`) finishes first: at most one is ever held.
        self.wait_in_flight()?;
        match presented {
            // A wait that fails on a lost device has let the frame go already.
            // After any other error the future still holds it: its own drop
            // waits again, and leaks the frame if that fails too.
            Ok(future) => match self.frames_in_flight {
                FramesInFlight::One => future
                    .wait(None)
                    .map_err(RenderError::vulkan("wait for the presented frame")),
                FramesInFlight::Two => self.device.frame_gate().hold(Box::new(move || {
                    future
                        .wait(None)
                        .map_err(RenderError::vulkan("wait for the frame in flight"))
                })),
            },
            Err(Validated::Error(VulkanError::OutOfDate)) => {
                self.needs_recreate = true;
                Ok(())
            }
            Err(error) => Err(RenderError::vulkan("present the swapchain image")(error)),
        }
    }
}

/// The surface's transform and pinned extent against the swapchain's
/// `extent`: at WARN on Android (a resumed window's orientation), at debug
/// elsewhere.
fn log_surface(
    what: &str,
    capabilities: &vulkano::swapchain::SurfaceCapabilities,
    extent: [u32; 2],
) {
    let transform = capabilities.current_transform;
    let surface = capabilities.current_extent;
    #[cfg(target_os = "android")]
    tracing::warn!(?transform, ?surface, ?extent, "swapchain: {what}");
    #[cfg(not(target_os = "android"))]
    tracing::debug!(?transform, ?surface, ?extent, "swapchain: {what}");
}

fn image_views(images: &[Arc<Image>]) -> Result<Vec<Arc<ImageView>>, RenderError> {
    images
        .iter()
        .map(|image| {
            ImageView::new_default(Arc::clone(image))
                .map_err(RenderError::vulkan("create a swapchain image view"))
        })
        .collect()
}

/// Picks the first accepted non-sRGB format the surface offers.
///
/// Split out from [`SwapchainTarget::new`] so it is testable without a surface,
/// which is the only part of the swapchain that can be tested without a window at all.
fn select_format(available: &[(Format, ColorSpace)]) -> Result<(Format, ColorSpace), RenderError> {
    ACCEPTED_FORMATS
        .into_iter()
        .find_map(|wanted| {
            available
                .iter()
                .find(|(format, color_space)| {
                    *format == wanted && *color_space == ColorSpace::SrgbNonLinear
                })
                .copied()
        })
        .ok_or(RenderError::UnusableSurface(
            "non-sRGB UNORM format with an sRGB-non-linear colour space",
        ))
}

/// `Fifo` with vertical sync; without it `Immediate`, else `Mailbox`, else
/// `Fifo` (module docs).
///
/// Cannot fail: Vulkan requires every implementation to support `Fifo`.
fn select_present_mode(available: &[PresentMode], vsync: bool) -> PresentMode {
    if vsync {
        PresentMode::Fifo
    } else if available.contains(&PresentMode::Immediate) {
        PresentMode::Immediate
    } else if available.contains(&PresentMode::Mailbox) {
        PresentMode::Mailbox
    } else {
        PresentMode::Fifo
    }
}

/// The extent a new swapchain is created at: the surface's own where it pins
/// one, else `fallback` within the surface's limits (`(min, max)`).
///
/// # Errors
///
/// [`RenderError::UnusableSurface`] for a zero-sized surface (a minimised
/// window), which no swapchain can be created at.
fn creation_extent(
    current: Option<[u32; 2]>,
    (min, max): ([u32; 2], [u32; 2]),
    fallback: [u32; 2],
) -> Result<[u32; 2], RenderError> {
    let extent = current.unwrap_or_else(|| {
        let [min_w, min_h] = min;
        let [max_w, max_h] = max;
        [
            fallback[0].clamp(min_w, max_w.max(min_w)),
            fallback[1].clamp(min_h, max_h.max(min_h)),
        ]
    });
    if extent.contains(&0) {
        return Err(RenderError::UnusableSurface(
            "a zero-sized surface (a minimised window)",
        ));
    }
    Ok(extent)
}

#[cfg(test)]
mod tests {
    use vulkano::{
        format::Format,
        swapchain::{ColorSpace, PresentMode},
    };

    use super::{
        FramesInFlight, PresentWaits, creation_extent, select_format, select_present_mode,
    };

    /// A present's semaphore is let go when its own image is acquired again,
    /// and a replaced swapchain's at the rebuild after. **Fails if** another
    /// image's acquire, or the rebuild itself, frees it: the next submission
    /// then signals a semaphore a present may still wait.
    #[test]
    fn a_presents_semaphore_is_held_until_its_image_is_acquired_again() {
        let semaphore = || std::sync::Arc::new(());
        let held = |s: &std::sync::Arc<()>| std::sync::Arc::strong_count(s) > 1;
        let mut waits = PresentWaits::new(3);
        let (first, second, last) = (semaphore(), semaphore(), semaphore());
        waits.presented(0, [std::sync::Arc::clone(&first)]);
        waits.acquired(1);
        waits.presented(1, [std::sync::Arc::clone(&second)]);
        waits.acquired(2);
        assert!(held(&first) && held(&second));
        waits.acquired(0);
        assert!(!held(&first) && held(&second), "image 0's alone");
        waits.rebuilt(2);
        assert!(held(&second), "the replaced swapchain may still present");
        waits.acquired(1);
        assert!(
            held(&second),
            "the new swapchain's image 1 is another image"
        );
        waits.presented(1, [std::sync::Arc::clone(&last)]);
        waits.rebuilt(2);
        assert!(!held(&second) && held(&last), "one rebuild later");
    }

    /// A minimised (zero-sized) surface is refused with a retryable answer
    /// instead of a swapchain creation error, and a fallback extent is kept
    /// within the surface's limits. **Fails if** a zero extent reaches
    /// `Swapchain::new` or the fallback is used unclamped.
    #[test]
    fn a_zero_sized_surface_is_refused_and_the_fallback_clamped() {
        let limits = ([1, 1], [4096, 4096]);
        assert!(creation_extent(Some([0, 0]), limits, [800, 600]).is_err());
        assert!(creation_extent(Some([1280, 0]), limits, [800, 600]).is_err());
        assert_eq!(
            creation_extent(Some([1280, 720]), limits, [800, 600]).ok(),
            Some([1280, 720])
        );
        assert_eq!(
            creation_extent(None, limits, [8000, 0]).ok(),
            Some([4096, 1])
        );
    }

    /// `frames_in_flight`: `1` is one, anything else (unset, `2`, junk) the
    /// default two. **Fails if** the default drifts back to one.
    #[test]
    fn frames_in_flight_defaults_to_two() {
        assert_eq!(FramesInFlight::from_setting(None), FramesInFlight::Two);
        assert_eq!(
            FramesInFlight::from_setting(Some(" 1 ")),
            FramesInFlight::One
        );
        assert_eq!(FramesInFlight::from_setting(Some("2")), FramesInFlight::Two);
        assert_eq!(FramesInFlight::from_setting(Some("3")), FramesInFlight::Two);
        assert_eq!(FramesInFlight::default(), FramesInFlight::Two);
    }

    #[test]
    fn the_preferred_format_wins_and_nothing_else_is_taken_for_it() {
        use ColorSpace::{DisplayP3NonLinear, SrgbNonLinear};
        type Case<'a> = (&'a str, &'a [(Format, ColorSpace)], Option<Format>);
        let cases: [Case<'_>; 4] = [
            (
                "preferred over merely accepted",
                &[
                    (Format::R8G8B8A8_UNORM, SrgbNonLinear),
                    (Format::B8G8R8A8_UNORM, SrgbNonLinear),
                ],
                Some(Format::B8G8R8A8_UNORM),
            ),
            // An `_SRGB` swapchain renders a picture that is wrong everywhere
            // and looks plausible: refused.
            (
                "sRGB only",
                &[
                    (Format::B8G8R8A8_SRGB, SrgbNonLinear),
                    (Format::R8G8B8A8_SRGB, SrgbNonLinear),
                ],
                None,
            ),
            (
                "the wrong colour space",
                &[(Format::B8G8R8A8_UNORM, DisplayP3NonLinear)],
                None,
            ),
            ("no formats", &[], None),
        ];
        for (what, available, want) in cases {
            let got = select_format(available).ok().map(|(format, _)| format);
            assert_eq!(got, want, "{what}");
        }
    }

    /// Vulkan requires Fifo, so an implementation that reports nothing else,
    /// or wrongly nothing at all, still gets a usable mode.
    #[test]
    fn vsync_chooses_fifo_and_without_it_immediate_beats_mailbox_beats_fifo() {
        use PresentMode::{Fifo, Immediate, Mailbox};
        let cases: [(&[PresentMode], bool, PresentMode); 5] = [
            (&[Fifo, Mailbox, Immediate], true, Fifo),
            (&[Fifo, Mailbox, Immediate], false, Immediate),
            (&[Fifo, Mailbox], false, Mailbox),
            (&[Fifo], false, Fifo),
            (&[], false, Fifo),
        ];
        for (modes, vsync, want) in cases {
            let got = select_present_mode(modes, vsync);
            assert_eq!(got, want, "{modes:?}, vsync {vsync}");
        }
    }
}
