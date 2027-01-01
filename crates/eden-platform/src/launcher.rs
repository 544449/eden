//! The launcher window and the game window in
//! **one** `run_app`.
//!
//! `winit` allows one event loop per process, so the launcher
//! cannot run a loop of its own and then hand over to [`crate::run`]. This
//! module hosts both windows in the one loop: a fixed-size launcher window
//! whose pixels a [`LauncherHandler`] draws on the CPU and `softbuffer`
//! presents (no Vulkan is needed to show why Vulkan is missing), and,
//! when the handler asks for it, the game window, built by the handler
//! ([`LauncherHandler::take_game`]) and driven by the same [`SurfaceApp`]
//! that [`crate::run`] uses.
//!
//! **The hand-over order**: the game window is created **while
//! the launcher window still shows**, and the launcher window closes only
//! **after the game window's first present**. [`Handover`] is that order as a
//! pure state, tested without a window. "Presented" is the first
//! `SurfaceHandler::frame` that returned: the handler's renderer presents
//! inside it (this crate never sees a swapchain).
//!
//! The launcher frame is shown before the game is built: asking for the game
//! ([`LauncherAction::OpenGame`]) redraws the launcher (its "Starting..."
//! screen), and the game is built after that frame is presented, so the
//! window shows progress while the device is made.
//!
//! **After the session**, the hosted game window does not end the
//! loop itself (`SurfaceApp`'s hosted mode); its end goes to
//! [`LauncherHandler::game_ended`], which ends the loop or has the launcher
//! window opened again (the problem screen after a session error).
//!
//! Eden-original; no reference-project provenance.

use std::num::NonZeroU32;
use std::sync::Arc;

use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

use crate::app::SurfaceApp;
use crate::error::{BackendError, PlatformError};
use crate::loop_watch::Inside;
use crate::surface::{
    CloseDecision, FrameOutput, GameKeyboard, SurfaceHandler, SurfaceSize, WindowConfig,
    WindowTarget,
};

/// The launcher window: fixed size, not resizable.
#[derive(Clone, Debug)]
pub struct LauncherConfig {
    /// The window title.
    pub title: String,
    /// Width, in logical pixels (512).
    pub width: u32,
    /// Height, in logical pixels (360).
    pub height: u32,
}

/// One CPU frame: `width × height` RGBA8 pixels, rows top-down.
#[derive(Clone, Copy, Debug)]
pub struct LauncherFrame<'a> {
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: &'a [u8],
}

/// A key the launcher reads (path typing, the fallback until a picker).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LauncherKey {
    /// Enter.
    Enter,
    /// Escape.
    Escape,
    /// Backspace.
    Backspace,
    /// Ctrl+V (Cmd+V on macOS), Shift+Ins: the handler reads the clipboard.
    Paste,
    /// Ctrl+C, Ctrl+Ins: the handler writes the selection to the clipboard
    /// (a Win32 `EDIT`'s keys from here on).
    Copy,
    /// Ctrl+X, Shift+Del.
    Cut,
    /// Ctrl+A.
    SelectAll,
    /// Ctrl+Z.
    Undo,
    /// Delete.
    Delete,
    /// An arrow, Home or End; `select`: Shift held.
    Caret {
        /// Where to.
        to: LauncherCaret,
        /// Shift held: extend the selection.
        select: bool,
    },
    /// Android's Back.
    Back,
    /// Android's volume up side key ([`start_key_shows_launcher`]).
    VolumeUp,
    /// Android's volume down side key ([`start_key_shows_launcher`]).
    VolumeDown,
}

/// How long after Eden starts a volume key still counts as "held at start", the
/// phone's stand-in for Shift (it always shows the launcher).
pub const START_KEY_WINDOW: std::time::Duration = std::time::Duration::from_secs(1);

/// Whether `key`, pressed `since_start` after Eden started, asks for the
/// launcher as Shift held at start does: a volume key, inside
/// [`START_KEY_WINDOW`].
#[must_use]
pub fn start_key_shows_launcher(key: LauncherKey, since_start: std::time::Duration) -> bool {
    matches!(key, LauncherKey::VolumeUp | LauncherKey::VolumeDown) && since_start < START_KEY_WINDOW
}

/// Whether Shift is down now (Windows: the physical key state), read once
/// at start: Shift held at start always shows the launcher. `false` where
/// there is no such query.
#[must_use]
pub fn shift_held_at_start() -> bool {
    #[cfg(windows)]
    return winsafe::GetAsyncKeyState(winsafe::co::VK::SHIFT);
    #[cfg(not(windows))]
    false
}

/// A caret move ([`LauncherKey::Caret`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LauncherCaret {
    /// Left.
    Left,
    /// Right.
    Right,
    /// Ctrl+Left.
    WordLeft,
    /// Ctrl+Right.
    WordRight,
    /// Home.
    Home,
    /// End.
    End,
}

/// Input in the launcher window. Positions are physical pixels in the
/// frame's space.
#[derive(Clone, Debug, PartialEq)]
pub enum LauncherInput {
    /// The pointer moved.
    PointerMoved {
        /// x.
        x: f32,
        /// y.
        y: f32,
    },
    /// The primary button went down.
    PointerPressed {
        /// x.
        x: f32,
        /// y.
        y: f32,
        /// Shift held (a text field extends its
        /// selection).
        shift: bool,
        /// The second press of a double-click
        /// (Windows' default time and box).
        double: bool,
    },
    /// The primary button came up (a click acts on this one).
    PointerReleased {
        /// x.
        x: f32,
        /// y.
        y: f32,
    },
    /// Typed text.
    Text(String),
    /// A key went down.
    Key(LauncherKey),
    /// A key came up (Enter acts on key-up).
    KeyReleased(LauncherKey),
    /// A file was dropped on the window (winit's `DroppedFile`).
    FileDropped(std::path::PathBuf),
}

/// What the handler wants after an input or a notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LauncherAction {
    /// Nothing changed.
    Stay,
    /// Draw the launcher again.
    Redraw,
    /// Build the game window ([`LauncherHandler::take_game`]) after the
    /// launcher's next present.
    OpenGame,
    /// Close the launcher window (after the game window's first present).
    Close,
    /// End the loop.
    Exit,
}

/// What the game window is built from, inside the loop.
pub struct GameStart {
    /// Its window.
    pub config: WindowConfig,
    /// Its egui context (the caller's, as [`crate::run`] takes it).
    pub egui_ctx: egui::Context,
    /// Its handler.
    pub handler: Box<dyn SurfaceHandler>,
}

impl std::fmt::Debug for GameStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GameStart")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

/// The launcher phase's side of the loop: a CPU frame to present, input,
/// and the game window it asks for.
pub trait LauncherHandler {
    /// The launcher window opened: the handler's first action (a start the
    /// handler already decided on, before any input).
    fn opened(&mut self) -> LauncherAction {
        LauncherAction::Stay
    }

    /// The frame to show, drawn for `scale` (the window's scale factor).
    fn draw(&mut self, scale: f64) -> LauncherFrame<'_>;

    /// Whether a text field takes the keys now (the phone shows its
    /// on-screen keyboard while it does).
    fn text_input(&self) -> bool {
        false
    }

    /// A GPU presenter for the launcher window, or `None` for the CPU
    /// (`softbuffer`) one. Android: the CPU path locks the one native window
    /// as a CPU producer, which the game's Vulkan swapchain then cannot take.
    fn gpu_presenter(
        &mut self,
        window: Arc<WindowTarget>,
        extent: [u32; 2],
    ) -> Option<Result<Box<dyn FramePresenter>, String>> {
        let _ = (window, extent);
        None
    }

    /// Input in the launcher window.
    fn input(&mut self, input: LauncherInput) -> LauncherAction;

    /// The game window's parts, asked for once after
    /// [`LauncherAction::OpenGame`]'s launcher frame was presented.
    ///
    /// # Errors
    ///
    /// Why the game could not be built; [`Self::game_failed`] follows.
    fn take_game(&mut self) -> Result<GameStart, String>;

    /// The game could not be built, or its window would not open. The
    /// launcher window still shows (it outlives a failed device).
    fn game_failed(&mut self, reason: &str) -> LauncherAction;

    /// The game window presented its first frame.
    fn game_presented(&mut self) -> LauncherAction;

    /// Android: the launcher's window went (`true`, the app is in the
    /// background) or came back. The default does nothing.
    fn away(&mut self, away: bool) {
        let _ = away;
    }

    /// The game window ended (its close, its quit, its window destroyed);
    /// `failure` is the platform's error when one stopped it. Anything but
    /// [`LauncherAction::Exit`] opens the launcher window again (the problem screen re-opens it
    /// after a session error). The default ends the loop.
    fn game_ended(&mut self, failure: Option<&str>) -> LauncherAction {
        let _ = failure;
        LauncherAction::Exit
    }

    /// The macOS event loop finished game and clipboard cleanup.
    /// `AppKit` may now exit without returning to the caller of `run_launcher`.
    #[cfg(target_os = "macos")]
    fn macos_loop_ended(&mut self) {}

    /// The launcher window's close button.
    fn close_requested(&mut self) -> LauncherAction;

    /// Work the handler runs off the window's thread (reading
    /// the archive): asked on every wake while the launcher shows and
    /// no game window does, for what it changed. The default has none.
    fn background(&mut self) -> LauncherAction {
        LauncherAction::Stay
    }

    /// How soon to wake again for [`Self::background`] while
    /// such work runs; `None` (the default) sleeps until input.
    fn background_wake(&self) -> Option<std::time::Duration> {
        None
    }
}

// ------------------------------------------------------------- hand-over --

/// What the hand-over asks the loop to do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HandoverStep {
    /// Nothing.
    None,
    /// Build and open the game window (the launcher window still shows).
    CreateGame,
    /// Close the launcher window (the game window has presented).
    CloseLauncher,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The launcher alone.
    Launcher,
    /// The game was asked for; built after the launcher's next present.
    Requested,
    /// The game window is open and has not presented yet.
    GameOpen,
    /// The game presented; the launcher is closed.
    Done,
}

/// The hand-over as a state: the game window is created while the
/// launcher shows, and the launcher closes only after the game's first
/// present. No window; every transition is a method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Handover {
    stage: Stage,
}

impl Default for Handover {
    fn default() -> Self {
        Self {
            stage: Stage::Launcher,
        }
    }
}

impl Handover {
    /// The handler asked for the game ([`LauncherAction::OpenGame`]).
    pub(crate) fn game_requested(&mut self) {
        if self.stage == Stage::Launcher {
            self.stage = Stage::Requested;
        }
    }

    /// The launcher presented a frame: the game is built now, once.
    pub(crate) fn launcher_presented(&mut self) -> HandoverStep {
        if self.stage == Stage::Requested {
            HandoverStep::CreateGame
        } else {
            HandoverStep::None
        }
    }

    /// The game window opened (`true`) or did not (back to the launcher,
    /// which may ask again).
    pub(crate) fn game_opened(&mut self, opened: bool) {
        if self.stage == Stage::Requested {
            self.stage = if opened {
                Stage::GameOpen
            } else {
                Stage::Launcher
            };
        }
    }

    /// The game window presented: the launcher closes, once.
    pub(crate) fn game_presented(&mut self) -> HandoverStep {
        if self.stage == Stage::GameOpen {
            self.stage = Stage::Done;
            HandoverStep::CloseLauncher
        } else {
            HandoverStep::None
        }
    }

    /// Whether the launcher window should still be open.
    pub(crate) fn launcher_shows(self) -> bool {
        self.stage != Stage::Done
    }

    /// The game window ended and the launcher shows again (the problem screen after a
    /// session): back to the launcher alone, which may ask again.
    pub(crate) fn game_ended(&mut self) {
        self.stage = Stage::Launcher;
    }
}

/// `rgba` (`width × height`) into `out`, `0x00RRGGBB` per pixel as
/// `softbuffer` takes it, for a window `out_w × out_h`: clipped where the
/// frame is larger, the rest left as `fill` where it is smaller (a scale
/// factor that rounds the window one pixel off the canvas).
pub(crate) fn blit(frame: LauncherFrame<'_>, out: &mut [u32], out_w: u32, out_h: u32, fill: u32) {
    out.fill(fill);
    let (Ok(src_w), Ok(dst_w), Ok(rows)) = (
        usize::try_from(frame.width),
        usize::try_from(out_w),
        usize::try_from(frame.height.min(out_h)),
    ) else {
        return;
    };
    if src_w == 0 || dst_w == 0 {
        return;
    }
    let src_rows = frame.rgba.chunks_exact(src_w.saturating_mul(4));
    for (src, dst) in src_rows.zip(out.chunks_exact_mut(dst_w)).take(rows) {
        for (px, d) in src.as_chunks::<4>().0.iter().zip(dst.iter_mut()) {
            let &[r, g, b, _] = px;
            *d = u32::from_be_bytes([0, r, g, b]);
        }
    }
}

// ------------------------------------------------------------- the loop --

/// The game's handler behind the `SurfaceHandler` [`SurfaceApp`] is generic
/// over.
struct BoxedGame(Box<dyn SurfaceHandler>);

impl SurfaceHandler for BoxedGame {
    fn surface_ready(&mut self, window: Arc<WindowTarget>, size: SurfaceSize) {
        self.0.surface_ready(window, size);
    }

    fn surface_resized(&mut self, size: SurfaceSize) {
        self.0.surface_resized(size);
    }

    fn frame(&mut self, input: egui::RawInput) -> FrameOutput {
        self.0.frame(input)
    }

    fn tick(&mut self) -> std::time::Duration {
        self.0.tick()
    }

    fn close_requested(&mut self) -> CloseDecision {
        self.0.close_requested()
    }

    fn exiting(&mut self) {
        self.0.exiting();
    }

    fn window_state(&mut self, state: crate::OsWindowState) {
        self.0.window_state(state);
    }

    fn keyboard_captured(&self) -> bool {
        self.0.keyboard_captured()
    }

    fn game_keyboard(&mut self, event: GameKeyboard) {
        self.0.game_keyboard(event);
    }

    fn gamepad(&mut self, events: &[crate::gamepad::PadEvent]) {
        self.0.gamepad(events);
    }

    fn camera_press(&self, button: egui::PointerButton) -> bool {
        self.0.camera_press(button)
    }

    // Each method with a default forwards too: a default here would hide
    // the game's own from the hosted window (the session service, the
    // surface's rebuild and the touch rules on Android).
    fn surface_suspended(&mut self) {
        self.0.surface_suspended();
    }

    fn session_live(&self) -> bool {
        self.0.session_live()
    }

    fn surface_restored(&mut self, window: Arc<WindowTarget>, size: SurfaceSize) {
        self.0.surface_restored(window, size);
    }

    fn touch_stick_at(&self, pos: [f32; 2], size: SurfaceSize) -> bool {
        self.0.touch_stick_at(pos, size)
    }

    fn touch_camera_at(&self, pos: [f32; 2], size: SurfaceSize) -> bool {
        self.0.touch_camera_at(pos, size)
    }
}

/// A launcher frame drawn by the caller's GPU path
/// ([`LauncherHandler::gpu_presenter`]).
pub trait FramePresenter {
    /// Draws `frame` scaled into `dest` (`[x, y, w, h]`, window pixels) over
    /// the launcher's fill, on a window of `extent`, and presents it.
    ///
    /// # Errors
    ///
    /// The frame was not presented.
    fn present(
        &mut self,
        frame: LauncherFrame<'_>,
        extent: [u32; 2],
        dest: [f32; 4],
    ) -> Result<(), String>;
}

/// How the launcher window presents.
enum PresentKind {
    Soft(softbuffer::Surface<Arc<WindowTarget>, Arc<WindowTarget>>),
    Gpu(Box<dyn FramePresenter>),
}

/// The launcher window and its presenter.
struct Presenter {
    window: Arc<WindowTarget>,
    kind: PresentKind,
    /// Window pixels to frame pixels: `(x0, y0, scale)` of the last frame.
    map: (f32, f32, f32),
}

/// The launcher-phase app: the launcher window, then the game window.
struct LauncherApp<'cfg, L> {
    config: &'cfg LauncherConfig,
    launcher: L,
    presenter: Option<Presenter>,
    game: Option<SurfaceApp<'static, BoxedGame>>,
    handover: Handover,
    pointer: (f32, f32),
    modifiers: winit::keyboard::ModifiersState,
    /// The last primary press that could start a
    /// double-click, and where.
    last_press: Option<(std::time::Instant, (f32, f32))>,
    failure: Option<PlatformError>,
    /// The launcher window went with an app suspend (Android).
    suspended: bool,
    /// The on-screen keyboard was last asked for (Android).
    #[cfg(target_os = "android")]
    keyboard: bool,
    /// When the loop started: a volume key inside [`START_KEY_WINDOW`] goes to
    /// the launcher, any other one back to the system (Android).
    #[cfg(target_os = "android")]
    started: std::time::Instant,
}

/// A second press within this time of the first and [`DOUBLE_CLICK_PX`] of it
/// is a double-click: Windows' defaults (`GetDoubleClickTime` 500 ms;
/// `SM_CXDOUBLECLK` / `SM_CYDOUBLECLK` 4 px, a box centred on the first press).
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(500);
/// The double-click box's width and height, physical pixels.
#[cfg(not(target_os = "android"))]
const DOUBLE_CLICK_PX: f32 = 4.0;
/// Android: a finger's second tap, not a mouse's.
#[cfg(target_os = "android")]
const DOUBLE_CLICK_PX: f32 = 80.0;

/// The caret's blink half-period, Windows' `GetCaretBlinkTime` (the caret shows
/// this long, then hides this long); `None` when it is `INFINITE` (the user
/// turned blinking off). Elsewhere, and when the call fails (`0`), Windows'
/// default 530 ms.
#[must_use]
pub fn caret_blink_time() -> Option<std::time::Duration> {
    const DEFAULT_MS: u64 = 530;
    #[cfg(windows)]
    let ms = match winsafe::GetCaretBlinkTime() {
        // winsafe answers `INFINITE` as an error: no blink.
        Err(_) => return None,
        Ok(0) => DEFAULT_MS,
        Ok(ms) => u64::from(ms),
    };
    #[cfg(not(windows))]
    let ms = DEFAULT_MS;
    Some(std::time::Duration::from_millis(ms))
}

/// The fill outside the frame: the button face (`#D4D0C8`).
const FILL: u32 = 0x00D4_D0C8;

fn backend(error: &dyn std::fmt::Display) -> BackendError {
    BackendError::from_display(error)
}

impl<L: LauncherHandler> LauncherApp<'_, L> {
    fn open_launcher(&mut self, event_loop: &ActiveEventLoop) -> Result<(), PlatformError> {
        let attributes = crate::app::desktop_named(
            Window::default_attributes()
                .with_title(self.config.title.clone())
                .with_inner_size(winit::dpi::LogicalSize::new(
                    self.config.width,
                    self.config.height,
                ))
                .with_resizable(false),
        );
        let attributes = crate::window_icon::with_icon(attributes, event_loop);
        let window = Arc::new(WindowTarget::new(
            event_loop.create_window(attributes).map_err(|error| {
                PlatformError::WindowUnavailable {
                    source: backend(&error),
                }
            })?,
        ));
        let size = window.size();
        let extent = [size.width.max(1), size.height.max(1)];
        let kind = match self.launcher.gpu_presenter(Arc::clone(&window), extent) {
            Some(Ok(gpu)) => PresentKind::Gpu(gpu),
            Some(Err(reason)) => {
                return Err(PlatformError::WindowUnavailable {
                    source: backend(&reason),
                });
            }
            None => {
                let context = softbuffer::Context::new(Arc::clone(&window)).map_err(|error| {
                    PlatformError::WindowUnavailable {
                        source: backend(&error),
                    }
                })?;
                let surface =
                    softbuffer::Surface::new(&context, Arc::clone(&window)).map_err(|error| {
                        PlatformError::WindowUnavailable {
                            source: backend(&error),
                        }
                    })?;
                PresentKind::Soft(surface)
            }
        };
        window.request_redraw();
        self.presenter = Some(Presenter {
            window,
            kind,
            map: (0.0, 0.0, 1.0),
        });
        Ok(())
    }

    /// Presents the handler's frame; `false` when it could not.
    fn present(&mut self) -> bool {
        let Some(presenter) = self.presenter.as_mut() else {
            return false;
        };
        let size = presenter.window.size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return false;
        };
        let scale = presenter.window.winit().scale_factor();
        let surface = match &mut presenter.kind {
            PresentKind::Soft(surface) => surface,
            PresentKind::Gpu(gpu) => {
                // The launcher's logical size fitted into the window, centred.
                let fit = f64::min(
                    f64::from(w.get()) / f64::from(self.config.width.max(1)),
                    f64::from(h.get()) / f64::from(self.config.height.max(1)),
                );
                // Drawn at the fitted scale itself: sharp, no GPU stretch.
                let frame = self.launcher.draw(fit);
                if frame.width == 0 || frame.height == 0 {
                    return false;
                }
                #[allow(clippy::cast_precision_loss, reason = "window pixels")]
                let (ww, wh, fw, fh) = (
                    w.get() as f32,
                    h.get() as f32,
                    frame.width as f32,
                    frame.height as f32,
                );
                let s = f32::min(ww / fw, wh / fh);
                let (x0, y0) = ((ww - fw * s) / 2.0, (wh - fh * s) / 2.0);
                presenter.map = (x0, y0, s);
                return match gpu.present(frame, [w.get(), h.get()], [x0, y0, fw * s, fh * s]) {
                    Ok(()) => true,
                    Err(error) => {
                        tracing::warn!(%error, "launcher: the frame was not presented");
                        false
                    }
                };
            }
        };
        if let Err(error) = surface.resize(w, h) {
            tracing::warn!(%error, "launcher: the window buffer would not resize");
            return false;
        }
        let frame = self.launcher.draw(scale);
        let mut buffer = match surface.buffer_mut() {
            Ok(buffer) => buffer,
            Err(error) => {
                tracing::warn!(%error, "launcher: no window buffer");
                return false;
            }
        };
        blit(frame, &mut buffer, w.get(), h.get(), FILL);
        presenter.window.winit().pre_present_notify();
        if let Err(error) = buffer.present() {
            tracing::warn!(%error, "launcher: the frame was not presented");
            return false;
        }
        true
    }

    fn apply(&mut self, event_loop: &ActiveEventLoop, action: LauncherAction) {
        // Android: the on-screen keyboard follows the launcher's text focus.
        #[cfg(target_os = "android")]
        if let Some(presenter) = &self.presenter {
            let wanted = self.launcher.text_input();
            if wanted != self.keyboard {
                self.keyboard = wanted;
                presenter.window.winit().set_ime_allowed(wanted);
                crate::keyboard::show(wanted);
            }
        }
        match action {
            LauncherAction::Stay => {}
            LauncherAction::Redraw => self.redraw(),
            LauncherAction::OpenGame => {
                self.handover.game_requested();
                self.redraw();
            }
            LauncherAction::Close => {
                if self.game.is_some() {
                    // Dropping the surface and the window closes it; its
                    // `Destroyed` is not the loop's end (the game's is).
                    self.presenter = None;
                } else {
                    event_loop.exit();
                }
            }
            LauncherAction::Exit => event_loop.exit(),
        }
    }

    fn redraw(&self) {
        if let Some(presenter) = &self.presenter {
            presenter.window.request_redraw();
        }
    }

    /// The step after the launcher's present: build the game now, while
    /// the launcher shows.
    fn create_game(&mut self, event_loop: &ActiveEventLoop) {
        // Android: one native window; the launcher's swapchain must let go of
        // it before the game's connects.
        #[cfg(target_os = "android")]
        {
            self.presenter = None;
        }
        let opened = match self.launcher.take_game() {
            Ok(start) => {
                let mut game =
                    SurfaceApp::owned(start.config, start.egui_ctx, BoxedGame(start.handler));
                match game.open_window(event_loop) {
                    Ok(()) => {
                        self.game = Some(game);
                        Ok(())
                    }
                    Err(error) => Err(error.to_string()),
                }
            }
            Err(reason) => Err(reason),
        };
        self.handover.game_opened(opened.is_ok());
        if let Err(reason) = opened {
            if self.presenter.is_none()
                && let Err(error) = self.open_launcher(event_loop)
            {
                self.failure = Some(error);
                event_loop.exit();
                return;
            }
            let action = self.launcher.game_failed(&reason);
            self.apply(event_loop, action);
        }
    }

    /// The hosted game window stopped: its handler's `exiting` runs, the
    /// window goes, and the handler decides between the loop's end and the
    /// launcher window again (the problem screen).
    fn end_game(&mut self, event_loop: &ActiveEventLoop) {
        let Some(mut game) = self.game.take() else {
            return;
        };
        game.exiting(event_loop);
        let failure = game.take_failure().map(|e| e.to_string());
        drop(game);
        self.presenter = None;
        let action = self.launcher.game_ended(failure.as_deref());
        if action == LauncherAction::Exit {
            event_loop.exit();
            return;
        }
        self.handover.game_ended();
        if let Err(error) = self.open_launcher(event_loop) {
            self.failure = Some(error);
            event_loop.exit();
        }
    }

    /// A window point in the launcher frame's pixels (the GPU path scales
    /// and centres the frame).
    fn to_frame(&self, x: f32, y: f32) -> (f32, f32) {
        let (x0, y0, s) = self.presenter.as_ref().map_or((0.0, 0.0, 1.0), |p| p.map);
        if s > 0.0 {
            ((x - x0) / s, (y - y0) / s)
        } else {
            (x, y)
        }
    }

    /// A primary press at the pointer: a double-click when it follows one.
    fn press(&mut self) -> LauncherAction {
        let now = std::time::Instant::now();
        let at = self.pointer;
        let double = self.last_press.take().is_some_and(|(then, first)| {
            now.duration_since(then) <= DOUBLE_CLICK
                && (at.0 - first.0).abs() <= DOUBLE_CLICK_PX / 2.0
                && (at.1 - first.1).abs() <= DOUBLE_CLICK_PX / 2.0
        });
        if !double {
            self.last_press = Some((now, at));
        }
        self.launcher.input(LauncherInput::PointerPressed {
            x: at.0,
            y: at.1,
            shift: self.modifiers.shift_key(),
            double,
        })
    }

    fn launcher_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        let action = match event {
            WindowEvent::RedrawRequested => {
                if self.present() && self.handover.launcher_presented() == HandoverStep::CreateGame
                {
                    self.create_game(event_loop);
                }
                LauncherAction::Stay
            }
            WindowEvent::CloseRequested => self.launcher.close_requested(),
            WindowEvent::DroppedFile(path) => self.launcher.input(LauncherInput::FileDropped(path)),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                LauncherAction::Redraw
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                LauncherAction::Stay
            }
            WindowEvent::CursorMoved { position, .. } => {
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "a window coordinate fits an f32"
                )]
                let at = self.to_frame(position.x as f32, position.y as f32);
                self.pointer = at;
                self.launcher
                    .input(LauncherInput::PointerMoved { x: at.0, y: at.1 })
            }
            // Android: a finger is the left button at its point.
            #[cfg(target_os = "android")]
            WindowEvent::Touch(touch) => {
                #[allow(clippy::cast_possible_truncation, reason = "window pixels")]
                let at = self.to_frame(touch.location.x as f32, touch.location.y as f32);
                self.pointer = at;
                let moved = self
                    .launcher
                    .input(LauncherInput::PointerMoved { x: at.0, y: at.1 });
                match touch.phase {
                    winit::event::TouchPhase::Started => {
                        self.apply(event_loop, moved);
                        let action = self.press();
                        // Back hides the keyboard without telling Eden: a tap
                        // that leaves a field focused asks for it again.
                        if self.launcher.text_input() {
                            self.keyboard = false;
                        }
                        action
                    }
                    winit::event::TouchPhase::Moved => moved,
                    winit::event::TouchPhase::Ended | winit::event::TouchPhase::Cancelled => {
                        self.apply(event_loop, moved);
                        self.launcher
                            .input(LauncherInput::PointerReleased { x: at.0, y: at.1 })
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.press(),
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => self.launcher.input(LauncherInput::PointerReleased {
                x: self.pointer.0,
                y: self.pointer.1,
            }),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Released => {
                match launcher_key(&event.logical_key, self.modifiers) {
                    Some(key) => self.launcher.input(LauncherInput::KeyReleased(key)),
                    None => LauncherAction::Stay,
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                match launcher_key(&event.logical_key, self.modifiers) {
                    // Android: a volume key after the start window is the system's.
                    #[cfg(target_os = "android")]
                    Some(key @ (LauncherKey::VolumeUp | LauncherKey::VolumeDown))
                        if !start_key_shows_launcher(key, self.started.elapsed()) =>
                    {
                        crate::volume::adjust(key == LauncherKey::VolumeUp);
                        LauncherAction::Stay
                    }
                    // One long press of Back is one press.
                    Some(LauncherKey::Back) if event.repeat => LauncherAction::Stay,
                    Some(key) => self.launcher.input(LauncherInput::Key(key)),
                    None => match event.text {
                        Some(text) if !text.chars().any(char::is_control) => {
                            self.launcher.input(LauncherInput::Text(text.to_string()))
                        }
                        _ => LauncherAction::Stay,
                    },
                }
            }
            _ => LauncherAction::Stay,
        };
        self.apply(event_loop, action);
    }
}

/// The keys the launcher reads, or `None` for text.
fn launcher_key(key: &Key, modifiers: winit::keyboard::ModifiersState) -> Option<LauncherKey> {
    let ctrl = modifiers.control_key() || modifiers.super_key();
    let shift = modifiers.shift_key();
    let caret = |to| Some(LauncherKey::Caret { to, select: shift });
    match key {
        Key::Named(NamedKey::Enter) => Some(LauncherKey::Enter),
        Key::Named(NamedKey::Escape) => Some(LauncherKey::Escape),
        // Android: the system Back key.
        #[cfg(target_os = "android")]
        Key::Named(NamedKey::BrowserBack) => Some(LauncherKey::Back),
        // Android: the side keys (a volume key at start asks for the launcher).
        #[cfg(target_os = "android")]
        Key::Named(NamedKey::AudioVolumeUp) => Some(LauncherKey::VolumeUp),
        #[cfg(target_os = "android")]
        Key::Named(NamedKey::AudioVolumeDown) => Some(LauncherKey::VolumeDown),
        Key::Named(NamedKey::Backspace) => Some(LauncherKey::Backspace),
        Key::Named(NamedKey::Delete) if shift => Some(LauncherKey::Cut),
        Key::Named(NamedKey::Delete) => Some(LauncherKey::Delete),
        Key::Named(NamedKey::Insert) if ctrl => Some(LauncherKey::Copy),
        Key::Named(NamedKey::Insert) if shift => Some(LauncherKey::Paste),
        Key::Named(NamedKey::ArrowLeft) if ctrl => caret(LauncherCaret::WordLeft),
        Key::Named(NamedKey::ArrowLeft) => caret(LauncherCaret::Left),
        Key::Named(NamedKey::ArrowRight) if ctrl => caret(LauncherCaret::WordRight),
        Key::Named(NamedKey::ArrowRight) => caret(LauncherCaret::Right),
        Key::Named(NamedKey::Home) => caret(LauncherCaret::Home),
        Key::Named(NamedKey::End) => caret(LauncherCaret::End),
        Key::Character(c) if ctrl => match c.to_ascii_lowercase().as_str() {
            "v" => Some(LauncherKey::Paste),
            "c" => Some(LauncherKey::Copy),
            "x" => Some(LauncherKey::Cut),
            "a" => Some(LauncherKey::SelectAll),
            "z" => Some(LauncherKey::Undo),
            _ => None,
        },
        _ => None,
    }
}

impl<L: LauncherHandler> ApplicationHandler for LauncherApp<'_, L> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let _inside = Inside::enter(event_loop, "launcher: resumed");
        if let Some(game) = self.game.as_mut() {
            game.resumed(event_loop);
            return;
        }
        if std::mem::take(&mut self.suspended) {
            self.launcher.away(false);
            if let Err(error) = self.open_launcher(event_loop) {
                self.failure = Some(error);
                event_loop.exit();
            }
            return;
        }
        if self.presenter.is_some() {
            return;
        }
        match self.open_launcher(event_loop) {
            Ok(()) => {
                let action = self.launcher.opened();
                self.apply(event_loop, action);
            }
            Err(error) => {
                self.failure = Some(error);
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let _inside = Inside::enter(event_loop, "launcher: window event");
        if self
            .presenter
            .as_ref()
            .is_some_and(|p| p.window.winit().id() == window_id)
        {
            self.launcher_event(event_loop, event);
            return;
        }
        let Some(game) = self.game.as_mut() else {
            return;
        };
        game.window_event(event_loop, window_id, event);
        if game.ended() {
            self.end_game(event_loop);
            return;
        }
        if game.presented() && self.handover.game_presented() == HandoverStep::CloseLauncher {
            let action = self.launcher.game_presented();
            self.apply(event_loop, action);
        }
        if !self.handover.launcher_shows() {
            self.presenter = None;
        }
    }

    /// Android: the native window is going; the launcher's presenter with it
    /// (reopened on `resumed`), or the game's surface.
    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        let _inside = Inside::enter(event_loop, "launcher: suspended");
        if let Some(game) = self.game.as_mut() {
            game.suspended(event_loop);
            return;
        }
        if self.presenter.take().is_some() {
            self.suspended = true;
            // The keyboard went with the window.
            #[cfg(target_os = "android")]
            {
                self.keyboard = false;
            }
            self.launcher.away(true);
        }
    }

    fn device_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let Some(game) = self.game.as_mut() {
            game.device_event(event_loop, device_id, event);
        }
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        let _inside = Inside::enter(event_loop, "launcher: new events");
        if let Some(game) = self.game.as_mut() {
            game.new_events(event_loop, cause);
        }
    }

    /// The handler's background work, polled while the
    /// launcher shows alone; the loop wakes on its interval while it runs
    /// and sleeps until input otherwise. Untouched while a game window is
    /// open: the game's surface owns the control flow then.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let _inside = Inside::enter(event_loop, "launcher: about to wait");
        if self.game.is_some() || self.presenter.is_none() {
            return;
        }
        let action = self.launcher.background();
        self.apply(event_loop, action);
        let now = std::time::Instant::now();
        match self
            .launcher
            .background_wake()
            .and_then(|after| now.checked_add(after))
        {
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        let _inside = Inside::enter(event_loop, "launcher: exiting");
        if let Some(game) = self.game.as_mut() {
            game.exiting(event_loop);
        }
        // Before the display it speaks over is closed.
        crate::clipboard::release();
        // AppKit closes windows before applicationWillTerminate finishes.
        // Destroying the game window can itself set event_loop.exiting(),
        // so that flag cannot distinguish Quit from a normal window close.
        #[cfg(target_os = "macos")]
        if !std::thread::panicking() {
            self.launcher.macos_loop_ended();
        }
    }
}

/// Opens the launcher window and runs the one event loop on the calling
/// thread, the game window included once the handler asks for it.
///
/// **This blocks** until the loop ends, as [`crate::run`] does, and for the
/// same reasons; the caller's runtime ordering is [`crate::run`]'s.
///
/// # Errors
///
/// As [`crate::run`]: no event loop, a window that would not open, a loop
/// that stopped with a failure; and the game window's own failure, when it
/// stopped the loop.
pub fn run_launcher<L: LauncherHandler>(
    config: &LauncherConfig,
    launcher: L,
) -> Result<(), PlatformError> {
    let event_loop =
        crate::new_event_loop().map_err(|error| PlatformError::EventLoopUnavailable {
            source: backend(&error),
        })?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = LauncherApp {
        config,
        launcher,
        presenter: None,
        game: None,
        handover: Handover::default(),
        pointer: (0.0, 0.0),
        modifiers: winit::keyboard::ModifiersState::empty(),
        last_press: None,
        failure: None,
        suspended: false,
        #[cfg(target_os = "android")]
        keyboard: false,
        #[cfg(target_os = "android")]
        started: std::time::Instant::now(),
    };
    #[cfg(target_os = "linux")]
    crate::clipboard::attach_wayland(&event_loop);
    let outcome = event_loop.run_app(&mut app);
    if let Some(failure) = app.failure.take() {
        return Err(failure);
    }
    if let Some(failure) = app.game.as_mut().and_then(SurfaceApp::take_failure) {
        return Err(failure);
    }
    outcome.map_err(|error| PlatformError::EventLoopFailed {
        source: backend(&error),
    })
}

#[cfg(test)]
mod tests;
