//! The renderer and the graphics device: set, lost, built again.

use super::load::LOAD_POLL;
use super::{MapView, RENDERER};
use crate::report;

impl MapView {
    /// The window's last host's renderer, for `surface_ready` to add the
    /// world to (`WindowUi::with_scene_from`) instead of building a device.
    pub(crate) fn set_renderer(&mut self, renderer: Option<eden_render::WindowUi>) {
        self.renderer = renderer;
    }

    /// The renderer in use (a replaced native window, `crate::shell`).
    pub(crate) fn renderer_mut(&mut self) -> Option<&mut eden_render::WindowUi> {
        self.renderer.as_mut()
    }

    /// The native window was replaced (`crate::shell`): a renderer built from
    /// now on takes the new one, and a waiting build is tried at once.
    pub(crate) fn window_replaced(
        &mut self,
        window: std::sync::Arc<eden_platform::WindowTarget>,
        size: eden_platform::SurfaceSize,
    ) {
        self.surface = Some(window);
        self.size = size;
        self.build_retry.wake(std::time::Instant::now());
    }

    pub(crate) const fn take_renderer(&mut self) -> Option<eden_render::WindowUi> {
        self.renderer.take()
    }

    /// Reports a render failure once per distinct message.
    ///
    /// **With its `source` chain.** `RenderError::Vulkan`'s `Display` is only
    /// its context; see `map_frame::error_chain`.
    pub(super) fn note_failure(&mut self, error: &eden_render::RenderError) {
        let text = crate::map_frame::error_chain(error);
        if self.failed.as_deref() == Some(text.as_str()) {
            return;
        }
        report(&format_args!("the map frame failed: {text}"));
        // Runs keep no console.
        crate::exit_log::record(&format_args!("the map frame failed: {text}"));
        self.failed = Some(text);
    }

    /// A lost device (a GPU reset, `VK_ERROR_DEVICE_LOST`)
    /// or surface never works again, so the renderer is dropped and built
    /// anew on the same window, the map uploaded again (`surface_ready`'s
    /// path); without the window, the failure stays reported.
    pub(super) fn rebuild_lost_device(&mut self) {
        let Some(window) = self.surface.clone() else {
            return;
        };
        crate::exit_log::record(&format_args!(
            "the device was lost: rebuilding the renderer on the window"
        ));
        self.drop_device();
        let size = self.size;
        eden_platform::SurfaceHandler::surface_ready(self, window, size);
    }

    /// The renderer would not build on the window: tried again after a wait
    /// (the next frame past it, `Self::retry_build`).
    pub(super) fn build_failed(&mut self, error: &eden_render::RenderError) {
        self.note_failure(error);
        self.build_retry.build_failed(RENDERER, error);
    }

    /// A failed renderer build whose wait is over is tried again on the
    /// same window (`surface_ready`'s path); `None` while a renderer draws,
    /// else how long until the next try.
    pub(super) fn retry_build(&mut self) -> Option<std::time::Duration> {
        if self.renderer.is_some() {
            return None;
        }
        let now = std::time::Instant::now();
        if self.build_retry.due(now)
            && let Some(window) = self.surface.clone()
        {
            let size = self.size;
            eden_platform::SurfaceHandler::surface_ready(self, window, size);
        }
        self.build_retry.wait(std::time::Instant::now())
    }

    /// The lost device's side of [`Self::rebuild_lost_device`], before the
    /// renderer is built anew.
    pub(super) fn drop_device(&mut self) {
        // The old device's resources go first: a surface takes one swapchain.
        self.renderer = None;
        self.failed = None;
        // The next device may build the shadow map this one refused.
        self.list.shadow_refused = None;
        // Every texture was sent once, to the renderer just dropped: what is
        // still owed was meant for it (a patch would find no texture on the
        // next one), and each owner sends its textures whole again.
        self.pending_textures = crate::epaint_adapter::UiTextures::default();
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.new_renderer();
        }
        self.world_ui(|ui, _, _| ui.new_renderer());
        self.chrome_art = crate::window_chrome::ChromeArt::default();
        self.effects_window.forget_textures();
        crate::shell::resend_font_atlas(&self.ctx);
    }

    /// When the loop wakes for the next frame: at once (`repaint_now`, or a
    /// map arrived), else at the game layer's or the load's poll, else when
    /// egui asks.
    pub(super) fn repaint_after(
        &self,
        repaint_now: bool,
        output: &egui::FullOutput,
    ) -> std::time::Duration {
        if repaint_now
            || self.arrived.is_some()
            || self.installing.is_some()
            || self.foliage_fade.is_some()
        {
            std::time::Duration::ZERO
        } else if self
            .overlay
            .as_ref()
            .is_some_and(crate::ui_demo::overlay::GameOverlay::wants_frames)
        {
            crate::ui_demo::STRINGS_POLL
        } else if self.loading.is_some() || self.foliage_load.is_some() || self.parts_wait.is_some()
        {
            // A worker cannot wake the window, so the window polls it.
            LOAD_POLL
        } else {
            output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map_or(std::time::Duration::MAX, |viewport| viewport.repaint_delay)
        }
    }
}
