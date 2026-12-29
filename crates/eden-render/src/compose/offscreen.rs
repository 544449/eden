//! [`OffscreenUi`]: the UI rendered to an offscreen image, with no window.

use super::on_deep_stack;
use crate::{
    device::RenderDevice,
    error::RenderError,
    instance::headless_instance,
    offscreen::OffscreenTarget,
    ui::{UiMesh, UiPass, UiSegment, UiTextureId, UiTextureUpload},
    ui_viewport::{UiViewports, record_segments},
};

/// A UI render to an offscreen image, driven without naming vulkano.
///
/// The UI pass with `epaint`'s geometry substituted for a hardcoded quad.
/// Needs no display server, so it runs on a headless CI runner against a
/// software ICD -- which is what makes the pregame surface checkable, and
/// viewable, before a window and a swapchain exist. Pair it with [`crate::bmp::rgba8_to_bmp`]
/// to get a file.
#[derive(Debug)]
pub struct OffscreenUi {
    target: OffscreenTarget,
    pass: UiPass,
    device: RenderDevice,
    /// The UI's 3D viewport scenes, or `None` on the
    /// colour-only pass [`OffscreenUi::new`] and [`OffscreenUi::headless`] build.
    viewports: Option<UiViewports>,
}

impl OffscreenUi {
    /// Builds the target and the pass for an image of `extent` pixels.
    ///
    /// # Errors
    ///
    /// [`RenderError::Loader`] or [`RenderError::NoPhysicalDevice`] if there is
    /// no usable Vulkan device, and [`RenderError::Vulkan`] for any allocation,
    /// shader or pipeline failure.
    pub fn new(device: &RenderDevice, extent: [u32; 2]) -> Result<Self, RenderError> {
        // On a deep stack: pipeline creation overflows the 1 MiB Windows main
        // thread in an unoptimized build. See the module docs.
        let owned = device.clone();
        on_deep_stack("build the offscreen UI", move || {
            let target = OffscreenTarget::new(&owned, extent)?;
            let pass = UiPass::new(&owned, target.subpass())?;
            Ok(Self {
                target,
                pass,
                device: owned,
                viewports: None,
            })
        })
    }

    /// Builds everything, including the instance and the device.
    ///
    /// The composition root's entry point, and the reason it exists is the same
    /// rule as the rest of this module: [`OffscreenUi::new`] takes a
    /// [`RenderDevice`], which a caller can only obtain from
    /// [`crate::instance::headless_instance`] -- and that returns a vulkano
    /// `Instance`. `eden-cli` may not name vulkano, and in fact **cannot**:
    /// vulkano is not one of its dependencies, so the call would not compile.
    /// So the device has to be made on this side of the seam.
    ///
    /// Needs no display server, so it runs on a headless CI runner against a
    /// software ICD.
    ///
    /// # Errors
    ///
    /// [`RenderError::Loader`] if no Vulkan driver is installed,
    /// [`RenderError::NoPhysicalDevice`] if the loader enumerates nothing, and
    /// [`RenderError::Vulkan`] for any allocation, shader or pipeline failure.
    pub fn headless(extent: [u32; 2]) -> Result<Self, RenderError> {
        let instance = headless_instance()?;
        on_deep_stack("build the headless UI", move || {
            let device = RenderDevice::new(&instance, None)?;
            let target = OffscreenTarget::new(&device, extent)?;
            let pass = UiPass::new(&device, target.subpass())?;
            Ok(Self {
                target,
                pass,
                device,
                viewports: None,
            })
        })
    }

    /// [`OffscreenUi::headless`] with a **depth attachment** in the UI pass,
    /// so game frames can host 3D viewports ([`OffscreenUi::viewports`],
    /// [`OffscreenUi::render_segments`]). The UI pipelines neither test nor
    /// write depth there (`ui::ui_depth_state`), so UI-only output is the
    /// colour-only pass's.
    ///
    /// # Errors
    ///
    /// As [`OffscreenUi::headless`], plus [`RenderError::NoDepthFormat`].
    pub fn headless_with_viewports(extent: [u32; 2]) -> Result<Self, RenderError> {
        let instance = headless_instance()?;
        on_deep_stack("build the headless UI with viewports", move || {
            let device = RenderDevice::new(&instance, None)?;
            // With its LOAD twin, as a window with a world has one.
            let one = crate::antialias::AntiAlias::None;
            let target = OffscreenTarget::with_depth_aa(&device, extent, one)?;
            let pass = UiPass::new(&device, target.subpass())?;
            let viewports = UiViewports::new(&device, target.subpass())?;
            Ok(Self {
                target,
                pass,
                device,
                viewports: Some(viewports),
            })
        })
    }

    /// The 3D viewport scenes; `None` on a colour-only build.
    pub fn viewports(&mut self) -> Option<&mut UiViewports> {
        self.viewports.as_mut()
    }

    /// The image extent, in pixels.
    #[must_use]
    pub fn extent(&self) -> [u32; 2] {
        self.target.extent()
    }

    /// `[vendorID, deviceID]` of the device the render ran on.
    ///
    /// For a harness to say what it measured against: a render is only as
    /// meaningful as the driver that produced it, and *"it looked right"*
    /// without naming the device is not evidence.
    ///
    /// **Numbers and not a name, on purpose.** This returned `&str` first, and
    /// the UI seam test (`tests/ui_seam_carries_no_text.rs`) refused it — correctly.
    /// The rule exempts a `&'static str` (a diagnostic literal) and refuses a
    /// borrowed `&str`, and a text accessor on the seam the composition root
    /// drives is precisely what it is for. Moving the method to a file the rule
    /// does not scope would have satisfied the letter and defeated the point.
    /// These two `u32`s identify the driver unambiguously, are what a bug
    /// report is keyed on, and cannot carry a character name; the readable name
    /// is logged once at `DEBUG` by [`RenderDevice::new`].
    #[must_use]
    pub fn device_ids(&self) -> [u32; 2] {
        self.device.device_ids()
    }

    /// The largest texture edge the device accepts. See [`WindowUi::max_texture_side`](super::WindowUi::max_texture_side).
    #[must_use]
    pub fn max_texture_side(&self) -> u32 {
        self.device.max_texture_side()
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

    /// Applies `uploads`, draws `meshes`, and returns the image as RGBA8.
    ///
    /// `clear` is straight RGBA in `0.0..=1.0`. The result is
    /// `extent[0] * extent[1] * 4` bytes, row-major, top row first.
    ///
    /// Uploads and draws share one command buffer and one submission, which is
    /// what makes a freshly uploaded font atlas legal to sample in the same
    /// call.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`], [`RenderError::UnknownUiTexture`]
    /// and [`RenderError::MeshIndexOutOfRange`] as [`UiPass::upload_texture`]
    /// and [`UiPass::record`] define them, and [`RenderError::Vulkan`] for any
    /// GPU failure.
    pub fn render(
        &mut self,
        clear: [f32; 4],
        uploads: &[UiTextureUpload<'_>],
        meshes: &[UiMesh<'_>],
    ) -> Result<Vec<u8>, RenderError> {
        self.render_segments(clear, uploads, &[UiSegment::Meshes(meshes)])
    }

    /// [`OffscreenUi::render`] in paint-order segments: UI meshes and 3D
    /// viewport slots, recorded by
    /// [`record_segments`].
    ///
    /// # Errors
    ///
    /// As [`OffscreenUi::render`] and [`record_segments`]; a scene slot on a
    /// colour-only build is [`RenderError::NoDepthAttachment`].
    pub fn render_segments(
        &mut self,
        clear: [f32; 4],
        uploads: &[UiTextureUpload<'_>],
        segments: &[UiSegment<'_>],
    ) -> Result<Vec<u8>, RenderError> {
        let mut builder = self.target.begin_command_buffer()?;
        for upload in uploads {
            self.pass.upload_texture(&mut builder, upload)?;
        }
        // The cached UI layers that changed.
        self.pass.prepare_layers(&mut builder, segments)?;
        // The UI's render targets (mechanism B), each in its own pass, before
        // the UI pass samples them.
        let extent = self.target.extent();
        if let Some(viewports) = self.viewports.as_mut() {
            viewports.prepare_targets(&mut self.pass, &mut builder)?;
            // The cleared slots at the world's MSAA / scale.
            viewports.prepare_slots(&mut self.pass, &mut builder, extent, segments)?;
        }

        self.target.begin(&mut builder, clear)?;
        record_segments(
            &self.pass,
            self.viewports.as_mut(),
            (&mut builder, self.target.untracked_phase(None)),
            extent,
            segments,
        )?;
        let pixels = self.target.finish(builder)?;
        self.pass.frame_submitted();
        if let Some(viewports) = self.viewports.as_mut() {
            viewports.frame_submitted();
        }
        Ok(pixels)
    }
}
