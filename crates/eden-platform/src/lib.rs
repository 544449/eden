//! Window, event loop and input translation — the only crate that names `winit`.
//!
//! This crate opens the window and pumps the
//! event loop; it does not draw, and it does not know what a swapchain is.
//! `eden-render` receives a handle across `raw-window-handle` and never names
//! `winit`, so neither side depends on the other's stack.
//!
//! The event loop is `main`'s thread handed to `EventLoop::run_app`, which does
//! not return — macOS panics otherwise, and the `any_thread` escape exists only
//! on Windows and Wayland. So this crate exposes a loop `main()` blocks in and
//! never a `spawn()`.
//!
//! Eden-original; no reference-project provenance.
//!
//! # The shape of a caller
//!
//! ```no_run
//! # use std::sync::Arc;
//! # use std::time::Duration;
//! # use eden_platform::{
//! #     CloseDecision, FrameOutput, SurfaceHandler, SurfaceSize, WindowConfig, WindowTarget,
//! # };
//! struct Pregame {
//!     ctx: egui::Context,
//! }
//!
//! impl SurfaceHandler for Pregame {
//!     fn surface_ready(&mut self, _window: Arc<WindowTarget>, _size: SurfaceSize) {
//!         // A renderer builds its surface from `_window` here. This crate
//!         // never names one.
//!     }
//!
//!     fn surface_resized(&mut self, _size: SurfaceSize) {}
//!
//!     fn frame(&mut self, input: egui::RawInput) -> FrameOutput {
//!         let output = self.ctx.run_ui(input, |ctx| {
//!             egui::CentralPanel::default().show(ctx, |ui| ui.label("Eden"));
//!         });
//!         FrameOutput {
//!             platform_output: output.platform_output,
//!             repaint_after: output
//!                 .viewport_output
//!                 .get(&egui::ViewportId::ROOT)
//!                 .map_or(Duration::MAX, |viewport| viewport.repaint_delay),
//!             exit: false,
//!             capture_pointer: false,
//!             window: None,
//!         }
//!     }
//!
//!     fn close_requested(&mut self) -> CloseDecision {
//!         CloseDecision::Exit
//!     }
//! }
//!
//! fn main() -> Result<(), eden_platform::PlatformError> {
//!     let ctx = egui::Context::default();
//!     // Blocks until the window closes. Never spawned.
//!     eden_platform::run(&WindowConfig::default(), &ctx, Pregame { ctx: ctx.clone() })
//! }
//! ```
//!
//! # What is deliberately not here
//!
//! - **No `EventLoopBuilderExtWindows::with_any_thread`.** It exists, it works
//!   on the priority target, and it is refused: the main-thread design is the
//!   intersection of all three platforms (Windows, Linux, macOS) and costs
//!   nothing over `any_thread` on Windows — the same call, on a thread the
//!   process already has.
//! - **No `pump_app_events`, no `run_app_on_demand`.** The first is refused on
//!   its own documentation; the second is the trip-wire if the loop must ever
//!   return and restart, which `pregame -> game -> pregame` does not need
//!   because it keeps one window.
//! - **Both Linux backends:** a native Wayland window on a Wayland session, X11
//!   otherwise. Both windows carry the app id `eden`.
//! - **No `egui::Context` of its own.** The caller owns it, because the caller
//!   is what runs a frame with it. This crate clones it for `egui-winit`.
//! - **No max-texture-side.** It is the renderer's number to supply
//!   (`eden-render`'s `max_texture_side`), not this crate's.
//! - **No `Window::pre_present_notify`** for the game window. It is a hint to
//!   be given immediately before a present, and that present happens on the
//!   other side of the seam. The launcher window ([`run_launcher`]) presents
//!   here, through `softbuffer`, so it gives the hint.
//!
//! # The launcher window
//!
//! [`run_launcher`] is the second entry point: the CPU-drawn launcher window
//! first, then the game window built inside the same loop, and the launcher
//! closed after the game's first present (`launcher.rs`). `softbuffer` is
//! named here and nowhere else.

mod app;
mod chrome;
mod clipboard;
pub mod credentials;
mod error;
mod event;
pub mod keys;
// The launcher window and the game window in one loop.
mod launcher;
// The OS folder and file dialogs (`rfd`).
mod local_time;
// Android: the event loop's stall watchdog.
mod loop_watch;
pub mod machine;
pub mod notify;
mod open_url;
mod pacing;
pub mod picker;
// The client's gamepad layer.
pub mod gamepad;
#[cfg(target_os = "android")]
mod immersive;
#[cfg(target_os = "android")]
mod jni_env;
#[cfg(target_os = "android")]
mod keyboard;
mod surface;
#[cfg(target_os = "android")]
mod volume;
mod window_icon;

pub use chrome::{DRAG_STRIP, FrameHit, RESIZE_BORDER, frame_hit};
pub use clipboard::{Clipboard, SystemClipboard};
pub use error::{BackendError, PlatformError};
pub use launcher::{
    FramePresenter, GameStart, LauncherAction, LauncherCaret, LauncherConfig, LauncherFrame,
    LauncherHandler, LauncherInput, LauncherKey, START_KEY_WINDOW, caret_blink_time, run_launcher,
    shift_held_at_start, start_key_shows_launcher,
};
pub use local_time::utc_offset_seconds;
pub use loop_watch::step as loop_step;
pub use open_url::open_url;
pub use pacing::{FrameLimiter, set_frame_cap, set_frame_limiter};
pub use surface::{
    CloseDecision, FrameOutput, GameKeyboard, OsWindowState, ResizeEdge, SurfaceHandler,
    SurfaceSize, WindowCommand, WindowConfig, WindowTarget,
};

pub use window_icon::ICON_RESOURCE;
#[cfg(any(not(any(windows, target_os = "android")), test))]
pub use window_icon::set_window_icon;

use crate::app::SurfaceApp;
use crate::error::BackendError as Backend;
use winit::event_loop::{ControlFlow, EventLoop};

/// Opens the window and runs the event loop on the calling thread.
///
/// **This blocks and does not return until the window closes.** It is called
/// from `main`, and it is never spawned: `winit`'s macOS backend requires the
/// event loop to be built on the main thread and there is no portable escape.
///
/// The required runtime ordering is the caller's: build the tokio runtime, `enter()` it, call this, then drop the
/// guard and the runtime. This function must not be reached from inside a
/// `block_on`.
///
/// `egui_ctx` is the caller's, because the caller is what runs a frame with
/// it; it is cloned for the input translation and its repaint callback is
/// replaced with one that wakes this window.
///
/// # Errors
///
/// [`PlatformError::EventLoopUnavailable`] if the window system will not give
/// this process an event loop, [`PlatformError::WindowUnavailable`] if the
/// window cannot be opened, and [`PlatformError::EventLoopFailed`] if a
/// running loop stops with a failure.
pub fn run<H: SurfaceHandler>(
    config: &WindowConfig,
    egui_ctx: &egui::Context,
    handler: H,
) -> Result<(), PlatformError> {
    let event_loop =
        crate::new_event_loop().map_err(|error| PlatformError::EventLoopUnavailable {
            source: Backend::from_display(&error),
        })?;

    // `Wait` and not `Poll`: a character chooser has nothing to do between
    // events, and `paint` raises this to a deadline whenever egui asks for one.
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut app = SurfaceApp::new(config, egui_ctx.clone(), handler);
    #[cfg(target_os = "linux")]
    clipboard::attach_wayland(&event_loop);
    let outcome = event_loop.run_app(&mut app);

    // A failure inside a callback that cannot return one is reported here
    // rather than lost: `resumed` cannot fail outwards, so it stores and exits.
    if let Some(failure) = app.take_failure() {
        return Err(failure);
    }
    outcome.map_err(|error| PlatformError::EventLoopFailed {
        source: Backend::from_display(&error),
    })
}

/// Android: the activity handle `android_main` receives; every event loop
/// is built with it.
#[cfg(target_os = "android")]
pub use winit::platform::android::activity::{AndroidApp, WindowManagerFlags};

/// Android: `Activity.finish()` on the Java activity (orderly close, no
/// relaunch). android-activity 0.6.1 hands out no `ANativeActivity*`. Called
/// on this thread, not posted to the Java main thread: the process ends right
/// after, and that thread may be waiting for the event loop that has stopped.
#[cfg(target_os = "android")]
pub fn finish_android_activity() {
    let Some(app) = android_app() else {
        return;
    };
    let finished = jni_env::with_activity(app, |env, activity| {
        env.call_method(activity, jni::jni_str!("finish"), jni::jni_sig!("()V"), &[])
            .map(drop)
    });
    if let Err(error) = finished {
        tracing::warn!(%error, "the activity was not finished");
    }
}

#[cfg(target_os = "android")]
static ANDROID_APP: std::sync::OnceLock<AndroidApp> = std::sync::OnceLock::new();

/// Android: stores the activity handle before `main` runs, and hides the
/// system bars.
#[cfg(target_os = "android")]
pub fn set_android_app(app: AndroidApp) {
    immersive::hide_system_bars(&app);
    let _ = ANDROID_APP.set(app);
}

/// Android: the activity handle [`set_android_app`] stored.
#[cfg(target_os = "android")]
pub(crate) fn android_app() -> Option<&'static AndroidApp> {
    ANDROID_APP.get()
}

/// Android: hides the system bars again (the window has the focus back).
#[cfg(target_os = "android")]
pub(crate) fn hide_system_bars() {
    if let Some(app) = ANDROID_APP.get() {
        immersive::hide_system_bars(app);
    }
}

/// `EventLoop::new()`, with the Android activity attached on Android.
pub(crate) fn new_event_loop() -> Result<EventLoop<()>, winit::error::EventLoopError> {
    #[cfg(target_os = "android")]
    {
        use winit::platform::android::EventLoopBuilderExtAndroid as _;
        let mut builder = EventLoop::builder();
        if let Some(app) = ANDROID_APP.get() {
            builder.with_android_app(app.clone());
        }
        // The volume keys come to Eden (a volume key at start shows the
        // launcher); `volume::adjust` hands every other press to the system.
        builder.handle_volume_keys();
        builder.build()
    }
    #[cfg(not(target_os = "android"))]
    EventLoop::new()
}
