//! The `winit` `ApplicationHandler`: plumbing only.
//!
//! Eden-original; no reference-project provenance.
//!
//! Every decision this file makes is a call into [`crate::event`], which is
//! tested. What is left here is what cannot be tested without a display
//! server: creating the window, driving `egui-winit`, and setting control
//! flow. The one routing decision made here, `game_route` (keyboard to the
//! game or to egui), is a pure function and is tested below.

use crate::error::{BackendError, PlatformError};
use crate::event::{
    CaptureChange, NextPaint, RawMotion, RawMotionFilter, Reaction, WindowOp, capture_change,
    classify, close_op, next_paint, window_op,
};
use crate::loop_watch::{Inside, step};
use crate::pacing::{Pacer, refresh_hz};
use crate::surface::{GameKeyboard, ResizeEdge, SurfaceHandler, WindowConfig, WindowTarget};
use std::borrow::Cow;
use std::sync::{Arc, Weak};
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::{Window, WindowId};

mod background;
mod minimised;
pub(crate) mod session_service;
#[cfg(any(target_os = "android", test))]
mod touch_look;

/// The Wayland `app_id` and X11 class, matching `eden.desktop` (README, Linux).
#[cfg(target_os = "linux")]
const APP_ID: &str = "eden";

/// The desktop's name for a window: the Wayland `app_id` and the X11 `WM_CLASS`,
/// so the desktop pairs the window with `eden.desktop` (its icon and name).
pub(crate) fn desktop_named(
    attributes: winit::window::WindowAttributes,
) -> winit::window::WindowAttributes {
    #[cfg(target_os = "linux")]
    {
        use winit::platform::{wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11};
        let attributes = WindowAttributesExtWayland::with_name(attributes, APP_ID, APP_ID);
        WindowAttributesExtX11::with_name(attributes, APP_ID, APP_ID)
    }
    #[cfg(not(target_os = "linux"))]
    attributes
}

/// The state the loop carries between callbacks.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent latches and flags of one window's loop, not a mode"
)]
pub(crate) struct SurfaceApp<'cfg, H> {
    /// Borrowed from [`crate::run`]'s caller, or owned when the launcher
    /// window builds the game window inside its loop ([`crate::launcher`]).
    config: Cow<'cfg, WindowConfig>,
    /// `true` once a `frame` call has returned: the handler's renderer
    /// presents inside it, so this is the first present as this crate can
    /// see it (the launcher's hand-over).
    presented: bool,
    /// Hosted by the launcher's loop: a stop ends this window
    /// ([`Self::ended`]) and leaves the loop to the host, which may show the problem screen.
    hosted: bool,
    /// A hosted window's stop happened.
    ended: bool,
    egui_ctx: egui::Context,
    handler: H,
    window: Option<Arc<WindowTarget>>,
    egui_state: Option<egui_winit::State>,
    /// Set when a callback that cannot return a `Result` fails. `run` reads it
    /// after `run_app` returns and reports it in place of `Ok(())`.
    failure: Option<PlatformError>,
    /// The native window is gone (Android, app in the background): no paint.
    suspended: bool,
    /// The session service runs ([`background`], Android).
    service_on: bool,
    /// The notification permission was asked (once, at the first frame with
    /// a live session).
    notifications_asked: bool,
    /// Where the cursor was, in physical pixels, when the current pointer
    /// capture began; `Some` exactly while captured. See
    /// [`crate::FrameOutput::capture_pointer`].
    captured_at: Option<winit::dpi::PhysicalPosition<f64>>,
    /// Android: the finger the open world holds ([`touch_look`]).
    #[cfg(target_os = "android")]
    touch_look: touch_look::TouchLook,
    /// Android: the on-screen keyboard was last asked to show.
    #[cfg(target_os = "android")]
    keyboard_on: bool,
    /// Android: a held tap being replayed to egui (not intercepted again).
    #[cfg(target_os = "android")]
    touch_replay: bool,
    /// Turns absolute (remote-desktop) positions into the raw look's motion.
    raw_filter: RawMotionFilter,
    /// The modifiers winit last reported, for [`GameKeyboard::Key`]: a key
    /// withheld from `egui-winit` cannot borrow its modifier state.
    modifiers: egui::Modifiers,
    /// Where each held key's press went, and whose IME composition is open.
    routes: InputRoutes,
    /// Keyboard and IME that arrived after a pointer press, held until the
    /// frame that routes the press has run (so a click on an edit control
    /// owns the keys typed right after it).
    deferred: Deferral,
    /// A release `egui-winit` would drop after the cursor left.
    trail: PointerTrail,
    /// The camera gesture captured on its press.
    gesture: Gesture,
    /// The frame limiter ([`crate::pacing`]).
    pacer: Pacer,
    /// Whether the window has the focus (the limiter's background rate).
    focused: bool,
    /// The window's monitor's refresh rate, whole hertz, if it reports one.
    refresh: Option<u32>,
    /// The four pads' last states ([`crate::gamepad`]).
    pads: crate::gamepad::Pads,
    /// The OS pad reader, made on the first frame.
    pad_source: Option<Box<dyn crate::gamepad::PadSource>>,
    /// A borderless window maximised over its whole
    /// monitor ([`MonitorMaximise`]).
    monitor_max: MonitorMaximise,
    /// The window's last normal rect (outer position, inner size), for
    /// [`SurfaceHandler::window_state`] at the end.
    last_normal: Option<([i32; 2], [u32; 2])>,
    /// The primary button is down, as winit last reported it
    /// ([`crate::event::held_drag`]).
    primary_down: bool,
    /// When the window came back on a new native window ([`restore_held`]).
    restored_at: Option<Instant>,
}

impl<'cfg, H: SurfaceHandler> SurfaceApp<'cfg, H> {
    pub(crate) fn new(config: &'cfg WindowConfig, egui_ctx: egui::Context, handler: H) -> Self {
        Self::with_config(Cow::Borrowed(config), egui_ctx, handler)
    }

    fn with_config(config: Cow<'cfg, WindowConfig>, egui_ctx: egui::Context, handler: H) -> Self {
        Self {
            config,
            presented: false,
            hosted: false,
            ended: false,
            egui_ctx,
            handler,
            window: None,
            egui_state: None,
            failure: None,
            suspended: false,
            service_on: false,
            notifications_asked: false,
            captured_at: None,
            #[cfg(target_os = "android")]
            touch_look: touch_look::TouchLook::default(),
            #[cfg(target_os = "android")]
            keyboard_on: false,
            #[cfg(target_os = "android")]
            touch_replay: false,
            raw_filter: RawMotionFilter::default(),
            modifiers: egui::Modifiers::NONE,
            routes: InputRoutes::default(),
            deferred: Deferral::default(),
            trail: PointerTrail::default(),
            gesture: Gesture::default(),
            pacer: Pacer::default(),
            focused: true,
            refresh: None,
            pads: crate::gamepad::Pads::default(),
            pad_source: None,
            monitor_max: MonitorMaximise::default(),
            last_normal: None,
            primary_down: false,
            restored_at: None,
        }
    }

    /// The failure that stopped the loop, if one did.
    pub(crate) fn take_failure(&mut self) -> Option<PlatformError> {
        self.failure.take()
    }

    /// Whether a frame has been run (and so presented) since the window
    /// opened.
    pub(crate) fn presented(&self) -> bool {
        self.presented
    }

    /// Whether a hosted window asked to stop (its close, its in-app quit,
    /// its window destroyed).
    pub(crate) fn ended(&self) -> bool {
        self.ended
    }

    /// The loop's end, or, hosted, this window's.
    fn stop(&mut self, event_loop: &ActiveEventLoop) {
        if self.hosted {
            self.ended = true;
        } else {
            event_loop.exit();
        }
    }

    /// Opens the window and wires the input translation to it.
    pub(crate) fn open_window(
        &mut self,
        event_loop: &ActiveEventLoop,
    ) -> Result<(), PlatformError> {
        let mut attributes = Window::default_attributes()
            .with_title(self.config.title.clone())
            .with_inner_size(winit::dpi::LogicalSize::new(
                self.config.width,
                self.config.height,
            ))
            .with_decorations(!self.config.borderless);
        attributes = crate::window_icon::with_icon(desktop_named(attributes), event_loop);
        // The last run's rect, on a monitor still there.
        let monitors: Vec<([i32; 2], [u32; 2])> = event_loop
            .available_monitors()
            .map(|m| {
                let (at, size) = (m.position(), m.size());
                ([at.x, at.y], [size.width, size.height])
            })
            .collect();
        let restore = self.config.restore.and_then(|state| state.fit(&monitors));
        if let Some(state) = restore {
            let ([x, y], [w, h]) = (state.position, state.size);
            attributes = attributes
                .with_position(winit::dpi::PhysicalPosition::new(x, y))
                .with_inner_size(winit::dpi::PhysicalSize::new(w, h))
                .with_maximized(state.maximised && !self.config.borderless);
            self.last_normal = Some((state.position, state.size));
        }

        let window = event_loop.create_window(attributes).map_err(|error| {
            PlatformError::WindowUnavailable {
                source: BackendError::from_display(&error),
            }
        })?;
        // The window takes the focus on launch rather than opening
        // behind. The creation's activation (`with_active`, the default)
        // is refused by Windows' foreground lock when the launcher is no
        // longer foreground; winit's `focus_window` forces it (a synthetic
        // Alt, then `SetForegroundWindow`) unless the window is already in
        // front. The one window serves pregame and world alike: once here.
        // GWToolbox's `focus_window_on_launch` switch.
        if self.config.focus_on_launch {
            window.focus_window();
        }
        // A borderless window saved maximised, or windowed full screen,
        // covers its whole monitor.
        let full_screen = self.config.borderless && self.config.cover_monitor;
        if full_screen || (self.config.borderless && restore.is_some_and(|state| state.maximised)) {
            self.monitor_max.cover(&window);
        }
        let window = Arc::new(WindowTarget::new(window));

        // `None` for the scale factor: `take_egui_input` reads it from the
        // window on every frame anyway, so passing it here would only add a
        // lossy f64-to-f32 cast with no consumer.
        //
        // `None` for the max texture side: only a renderer knows it, and this
        // crate may not name one. See the crate docs' "not covered" list.
        let egui_state = egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &*window,
            None,
            None,
            None,
        );

        // So that work finishing off this thread — a portal response, a
        // decoded texture — can get itself drawn. A `Weak` and not an `Arc`:
        // `egui::Context` outlives `run` (the caller owns it), and a strong
        // reference here would keep the OS window alive after the loop ended.
        //
        // The delay is collapsed to "as soon as possible" deliberately. A
        // delayed request made off-thread costs one extra frame, which then
        // reports the real delay through `FrameOutput::repaint_after`; the
        // alternative is a second timer source inside this crate.
        let weak: Weak<WindowTarget> = Arc::downgrade(&window);
        self.egui_ctx.set_request_repaint_callback(move |_info| {
            if let Some(window) = weak.upgrade() {
                window.request_redraw();
            }
        });

        let size = window.size();
        self.refresh = monitor_refresh(&window);
        self.window = Some(Arc::clone(&window));
        self.egui_state = Some(egui_state);
        // The first frame. A desktop window asks for one when it is created;
        // on Android the launcher's native window is reused and nothing
        // arrives until the next touch.
        window.request_redraw();
        self.handler.surface_ready(window, size);
        Ok(())
    }

    /// Hands the handler what the gamepads did since the last frame.
    ///
    /// Pads are polled once a frame; none while unfocused
    /// (GWToolbox's rule, while its Gamepad module is on), so a focus loss
    /// releases every held button through the diff.
    fn poll_pads(&mut self) {
        let source = self
            .pad_source
            .get_or_insert_with(crate::gamepad::system_source);
        let pad_events = self
            .pads
            .update(source.as_mut(), crate::gamepad::may_read(self.focused));
        if !pad_events.is_empty() {
            self.handler.gamepad(&pad_events);
        }
    }

    /// One frame: translated input out, platform output back.
    fn paint(&mut self, event_loop: &ActiveEventLoop, window: &Arc<WindowTarget>) {
        if self.suspended || (cfg!(target_os = "android") && !self.focused) {
            return;
        }
        // Android: a restored window still portrait waits for its turn.
        if cfg!(target_os = "android") {
            let now = Instant::now();
            if restore_held(self.restored_at, window.size(), now) {
                let wake = now
                    .checked_add(std::time::Duration::from_millis(16))
                    .unwrap_or(now);
                event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
                return;
            }
            self.restored_at = None;
        }
        // Too early for the frame limiter: the paint waits for the period's
        // end (`new_events` turns that wake into the paint), input meanwhile
        // gathering in egui-winit's state.
        if let Some(due) = self.pacer.hold(Instant::now(), self.focused, self.refresh) {
            event_loop.set_control_flow(ControlFlow::WaitUntil(due));
            return;
        }
        let Some(mut input) = self
            .egui_state
            .as_mut()
            .map(|state| state.take_egui_input(window.winit()))
        else {
            return;
        };
        // What a borderless window's own frame needs to know
        // (`FrameOutput::window`): no resize edges while maximised.
        let maximised = window.winit().is_maximized() || self.monitor_max.covering();
        input
            .viewports
            .entry(input.viewport_id)
            .or_default()
            .maximized = Some(maximised);

        self.poll_pads();

        step("paint: frame");
        #[cfg_attr(not(target_os = "android"), allow(unused_mut))]
        let mut output = self.handler.frame(input);
        step("paint: after the frame");
        // The notification permission, once: the first frame with a live
        // session (the service's notification is what it is for).
        if !self.notifications_asked && self.handler.session_live() {
            self.notifications_asked = true;
            session_service::ask_notifications();
        }
        // Out of focus but drawing: a session that ended stops the service.
        if self.service_on {
            self.follow_service();
        }
        self.presented = true;

        // Android: the on-screen keyboard types into Eden's input view while
        // a text control wants it (`keyboard`). An interrupted composition
        // (a tap on the box) asks again: Back hides the keyboard without
        // telling Eden. egui-winit must not see it, it would close and open
        // the keyboard.
        #[cfg(target_os = "android")]
        {
            let ime = output.platform_output.ime.as_mut();
            let wanted = ime.is_some();
            let again = ime.is_some_and(|i| std::mem::take(&mut i.should_interrupt_composition));
            if again || wanted != self.keyboard_on {
                self.keyboard_on = wanted;
                crate::keyboard::show(wanted);
            }
        }
        // With the event loop, so `PlatformOutput::cursor_image` (the game
        // cursors, `eden_ui::game::cursor`) becomes a winit custom cursor.
        if let Some(state) = self.egui_state.as_mut() {
            state.handle_platform_output_with_event_loop(
                window.winit(),
                event_loop,
                output.platform_output,
            );
        }
        self.set_capture(window, output.capture_pointer || self.gesture.held());

        // The press this frame routed may have focused a game edit control:
        // the keys typed after it are routed now, against the new focus.
        for (event, modifiers) in self.deferred.release() {
            self.route_input(window, &event, modifiers);
        }

        // A caption button or a press on the borderless frame. A close asks
        // `close_requested`, exactly as the title bar's does.
        let borderless = self.config.borderless;
        let op = output
            .window
            .map(|command| window_op(command, maximised, &mut self.handler))
            .map(|op| crate::event::held_drag(op, self.primary_down));
        if let Some(op) = op
            && self.apply_window_op(window, op, borderless)
        {
            self.stop(event_loop);
            return;
        }

        // The in-app quit. Taken before the repaint decision, because there is
        // no next paint: `exiting` still runs, and `run` still returns `Ok`.
        if output.exit {
            self.stop(event_loop);
            return;
        }

        match next_paint(output.repaint_after) {
            NextPaint::Immediate => {
                window.request_redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            NextPaint::After(delay) => match Instant::now().checked_add(delay) {
                Some(deadline) => event_loop.set_control_flow(ControlFlow::WaitUntil(deadline)),
                // An unrepresentable deadline is not a reason to spin.
                None => event_loop.set_control_flow(ControlFlow::Wait),
            },
            NextPaint::Never => event_loop.set_control_flow(ControlFlow::Wait),
        }
        #[cfg(target_os = "android")]
        self.wake_for_hold(event_loop);
    }

    /// Keyboard and IME go to the game, and never into egui, while the game
    /// holds keyboard focus: typed text must not
    /// reach the dev-tools layer. Everything else goes to `egui-winit`.
    fn route_input(
        &mut self,
        window: &Arc<WindowTarget>,
        event: &WindowEvent,
        modifiers: egui::Modifiers,
    ) {
        let captured = self.handler.keyboard_captured();
        // No log line here: a key's position is as telling as its text, and
        // the on-screen keyboard types passwords through these events.
        let (handler, egui_state) = (&mut self.handler, &mut self.egui_state);
        for game in self.routes.mouse_lost(event, modifiers) {
            handler.game_keyboard(game);
        }
        let trail = &mut self.trail;
        let to_game = dispatch(
            event,
            captured,
            modifiers,
            &mut self.routes,
            |game| handler.game_keyboard(game),
            |event| {
                // `egui-winit` turns keyboard, pointer, IME, scroll, touch and
                // modifier state into `RawInput`, and it is the reason this
                // crate names `egui` at all.
                let Some(state) = egui_state.as_mut() else {
                    return;
                };
                let around = trail.around(event);
                if let Some((before, _)) = &around {
                    let _ = state.on_window_event(window.winit(), before);
                }
                let repaint = state.on_window_event(window.winit(), event).repaint;
                if let Some((_, after)) = &around {
                    let _ = state.on_window_event(window.winit(), after);
                }
                if redraw_after(event, repaint) {
                    window.request_redraw();
                }
            },
        );
        if to_game {
            window.request_redraw();
        }
    }
}

impl<H: SurfaceHandler> SurfaceApp<'static, H> {
    /// A game window over a config the app owns: the one the launcher window
    /// builds inside its loop ([`crate::launcher`]).
    pub(crate) fn owned(config: WindowConfig, egui_ctx: egui::Context, handler: H) -> Self {
        let mut app = Self::with_config(Cow::Owned(config), egui_ctx, handler);
        app.hosted = true;
        app
    }
}

impl<H> SurfaceApp<'_, H> {
    /// Applies [`crate::FrameOutput::capture_pointer`].
    ///
    /// `Confined` first: Windows implements it and not `Locked`, macOS the
    /// reverse. Either keeps the hidden cursor from leaving the window; the
    /// look itself is driven by raw motion, which neither mode stops. A grab
    /// the platform refuses is not fatal — the gesture then stops at the
    /// screen edge, which is how it behaved before.
    fn set_capture(&mut self, window: &Arc<WindowTarget>, wants: bool) {
        use winit::window::CursorGrabMode;
        let winit = window.winit();
        match capture_change(self.captured_at.is_some(), wants) {
            CaptureChange::Begin => {
                // Where the cursor is now: winit's last report (the press's
                // position on a gesture), else egui's.
                let scale = f64::from(self.egui_ctx.pixels_per_point());
                let at = self.trail.last.unwrap_or_else(|| {
                    self.egui_ctx
                        .input(|input| input.pointer.latest_pos())
                        .map_or(winit::dpi::PhysicalPosition::new(0.0, 0.0), |pos| {
                            winit::dpi::PhysicalPosition::new(
                                f64::from(pos.x) * scale,
                                f64::from(pos.y) * scale,
                            )
                        })
                });
                if let Err(error) = winit
                    .set_cursor_grab(CursorGrabMode::Confined)
                    .or_else(|_| winit.set_cursor_grab(CursorGrabMode::Locked))
                {
                    tracing::debug!(%error, "pointer capture: no cursor grab on this platform");
                }
                winit.set_cursor_visible(false);
                self.captured_at = Some(at);
                let window_size = winit.inner_size();
                self.trail.hold(at, window_size);
                let span = self.raw_filter.begin_over(
                    winit.available_monitors().map(|m| {
                        (
                            (m.position().x, m.position().y),
                            (m.size().width, m.size().height),
                        )
                    }),
                    (window_size.width, window_size.height),
                );
                tracing::debug!(
                    span_x = span.0,
                    span_y = span.1,
                    "pointer capture begins; absolute reports span the virtual desktop"
                );
            }
            CaptureChange::End => {
                if let Err(error) = winit.set_cursor_grab(CursorGrabMode::None) {
                    tracing::debug!(%error, "pointer capture: releasing the grab failed");
                }
                if let Some(at) = self.captured_at.take()
                    && let Err(error) = winit.set_cursor_position(at)
                {
                    tracing::debug!(%error, "pointer capture: the cursor could not be restored");
                }
                self.trail.let_go();
                winit.set_cursor_visible(true);
                self.raw_filter.reset();
            }
            CaptureChange::Keep => {}
        }
    }
}

impl<H: SurfaceHandler> ApplicationHandler for SurfaceApp<'_, H> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let _inside = Inside::enter(event_loop, "resumed");
        // `Resumed` is emitted once at startup on every desktop platform and
        // may repeat on a platform with a real suspend lifecycle. Eden opens
        // one window and keeps it (`pregame -> game -> pregame` never closes
        // it), so a repeat is a no-op rather than a second window.
        if let Some(window) = self.window.clone() {
            // Android: back from the background with a new native window.
            if std::mem::take(&mut self.suspended) {
                let size = window.size();
                step("resumed: surface restored");
                self.restored_at = Some(Instant::now());
                self.handler.surface_restored(Arc::clone(&window), size);
                self.follow_service();
                window.request_redraw();
            }
            return;
        }
        if let Err(error) = self.open_window(event_loop) {
            self.failure = Some(error);
            event_loop.exit();
        }
    }

    #[allow(clippy::too_many_lines, reason = "the Android touch hooks")]
    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let _inside = Inside::enter(event_loop, "window event");
        let Some(window) = self.window.clone() else {
            return;
        };
        if window.winit().id() != window_id {
            return;
        }
        // Android: the loop takes the volume keys (for the launcher's start
        // window); in a game window they still set the system volume.
        #[cfg(target_os = "android")]
        if let WindowEvent::KeyboardInput { event: key, .. } = &event
            && key.state == winit::event::ElementState::Pressed
            && let winit::keyboard::Key::Named(
                named @ (winit::keyboard::NamedKey::AudioVolumeUp
                | winit::keyboard::NamedKey::AudioVolumeDown),
            ) = &key.logical_key
        {
            crate::volume::adjust(*named == winit::keyboard::NamedKey::AudioVolumeUp);
        }

        if let WindowEvent::ModifiersChanged(modifiers) = &event {
            self.modifiers = egui_modifiers(modifiers.state());
        }
        // Android: a pad button is the pad's, never a keyboard key.
        #[cfg(target_os = "android")]
        if let WindowEvent::KeyboardInput { event: key, .. } = &event
            && let winit::keyboard::PhysicalKey::Unidentified(
                winit::keyboard::NativeKeyCode::Android(code),
            ) = key.physical_key
            && crate::gamepad::android::key(code, key.state.is_pressed())
        {
            window.request_redraw();
            return;
        }
        // Android: the on-screen movement stick takes its finger whole;
        // a drag on the open world is the camera's right-button look.
        #[cfg(target_os = "android")]
        if let WindowEvent::Touch(touch) = &event
            && !self.touch_replay
        {
            if self.touch_camera(event_loop, window_id, &window, *touch) {
                return;
            }
            #[allow(clippy::cast_possible_truncation, reason = "window pixels")]
            let pos = [touch.location.x as f32, touch.location.y as f32];
            let size = window.size();
            let claim = touch.phase == winit::event::TouchPhase::Started
                && self.handler.touch_stick_at(pos, size);
            if crate::gamepad::android::stick_touch(touch.id, touch.phase, pos, size.height, claim)
            {
                window.request_redraw();
                return;
            }
        }
        match &event {
            WindowEvent::Focused(focused) => {
                self.focused = *focused;
                self.primary_down &= *focused;
                // Out of focus with a live session: the service starts now,
                // while the app is still on screen (a start once it is gone
                // may be refused); back in focus stops it.
                self.follow_service();
                #[cfg(target_os = "android")]
                {
                    if *focused {
                        crate::hide_system_bars();
                        window.request_redraw();
                    } else {
                        // No paint from now (`hidden`): the ticks start.
                        event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now()));
                    }
                }
            }
            WindowEvent::MouseInput {
                state,
                button: winit::event::MouseButton::Left,
                ..
            } => self.primary_down = state.is_pressed(),
            // The window may now be on another monitor.
            WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.refresh = monitor_refresh(&window);
                if self.config.borderless {
                    self.monitor_max.follow(window.winit());
                }
                self.note_normal(window.winit());
            }
            WindowEvent::Resized(_) => {
                if self.config.borderless {
                    self.monitor_max.follow(window.winit());
                }
                self.note_normal(window.winit());
                // Minimised: the ticks start now, whatever the last frame
                // asked for (a redraw request is never answered now).
                if self.hidden(&window) {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now()));
                }
            }
            _ => {}
        }
        if self.captured_at.is_some() {
            if let WindowEvent::Focused(focused) = &event {
                tracing::debug!(
                    focused,
                    "pointer capture: focus changed; raw anchor dropped"
                );
            }
            self.raw_filter.window_event(&event);
        }
        // A camera press captures at once; its release lets go.
        let handler = &self.handler;
        if let Some(begin) = self
            .gesture
            .on_event(&event, |button| handler.camera_press(button))
        {
            self.set_capture(&window, begin);
        }

        if self.deferred.is_full() || matches!(event, WindowEvent::Focused(false)) {
            // A window that stopped painting, or one that loses the focus and
            // with it the keys held: route what is held, in order, and stop
            // holding; this event follows it.
            for (held, modifiers) in self.deferred.release() {
                self.route_input(&window, &held, modifiers);
            }
        }
        if self.deferred.hold(&event, self.modifiers) {
            window.request_redraw();
            return;
        }
        self.route_input(&window, &event, self.modifiers);
        self.deferred.arm_after(&event);

        match classify(&event) {
            Reaction::Redraw => self.paint(event_loop, &window),
            Reaction::Resized(size) => {
                self.handler.surface_resized(size);
                window.request_redraw();
            }
            Reaction::ScaleChanged => window.request_redraw(),
            Reaction::CloseRequested => {
                if apply_op(&window, close_op(&mut self.handler)) {
                    self.stop(event_loop);
                }
            }
            Reaction::Destroyed => self.stop(event_loop),
            Reaction::Ignored => {}
        }
    }

    /// Raw mouse motion, forwarded to egui as `Event::MouseMoved` **only while
    /// the pointer is captured** (see [`crate::FrameOutput::capture_pointer`]).
    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        // Android: a pad's axes (the vendored winit's joystick patch).
        #[cfg(target_os = "android")]
        if let DeviceEvent::Motion { axis, value } = event {
            crate::gamepad::android::axis(axis, value);
            if let Some(window) = self.window.as_ref() {
                window.request_redraw();
            }
            return;
        }
        if self.captured_at.is_none() {
            return;
        }
        let DeviceEvent::MouseMotion { delta } = event else {
            return;
        };
        let Some(window) = self.window.clone() else {
            return;
        };
        let motion = match self.raw_filter.accept(delta) {
            RawMotion::Move(x, y) => (x, y),
            RawMotion::MarkedAbsolute => {
                tracing::debug!(
                    x = delta.0,
                    y = delta.1,
                    "pointer capture: absolute raw reports (remote desktop); moving by their differences"
                );
                return;
            }
            RawMotion::Anchored => {
                tracing::debug!(x = delta.0, y = delta.1, "pointer capture: absolute anchor");
                return;
            }
            RawMotion::Jump(dx, dy) => {
                tracing::debug!(
                    dx,
                    dy,
                    "pointer capture: absolute jump dropped; re-anchored"
                );
                return;
            }
            RawMotion::Carried => return,
        };
        if let Some(state) = self.egui_state.as_mut() {
            state.on_mouse_motion(motion);
            window.request_redraw();
        }
    }

    /// A `WaitUntil` deadline (a frame's `repaint_after`) wakes the loop
    /// here and nowhere else: it must become the paint it was set for.
    /// While the window cannot be drawn, the deadline is the handler's tick
    /// instead ([`minimised`]).
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        let _inside = Inside::enter(event_loop, "new events");
        let Some(window) = self.window.clone() else {
            return;
        };
        #[cfg(target_os = "android")]
        self.follow_hold(event_loop, window.winit().id());
        match minimised::on_wake(deadline_reached(cause), self.hidden(&window)) {
            minimised::Wake::Paint => window.request_redraw(),
            minimised::Wake::Tick => {
                step("new events: away tick");
                let delay = self.handler.tick();
                event_loop.set_control_flow(minimised::after_tick(Instant::now(), delay));
            }
            minimised::Wake::Nothing => {}
        }
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        let _inside = Inside::enter(event_loop, "suspended");
        // Android: the native window is about to go; nothing may draw on it.
        if self.window.is_some() && !self.suspended {
            self.suspended = true;
            step("suspended: surface suspended");
            self.handler.surface_suspended();
            self.follow_service();
            // The ticks start now: no frame will set the next deadline.
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now()));
        }
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        let _inside = Inside::enter(event_loop, "exiting");
        if let Some(window) = self.window.as_ref() {
            let w = window.winit();
            let now = w
                .outer_position()
                .ok()
                .map(|p| ([p.x, p.y], [w.inner_size().width, w.inner_size().height]));
            if let Some((position, size)) = self.last_normal.or(now) {
                self.handler.window_state(crate::OsWindowState {
                    position,
                    size,
                    maximised: w.is_maximized() || self.monitor_max.covering(),
                });
            }
        }
        self.handler.exiting();
        // Before the display it speaks over is closed. A hosted window's end
        // is not the loop's: the launcher releases it.
        if !self.hosted {
            crate::clipboard::release();
        }
    }
}

impl<H: SurfaceHandler> SurfaceApp<'_, H> {
    /// Whether nothing can be drawn now: the app is suspended, or the window
    /// is minimised (Windows also reports a minimised window as 0 x 0).
    /// Android: out of focus counts too. The app is on its way to the
    /// background, and a present then can block in the system's buffer
    /// queue until the window is gone, holding the loop (and the suspend,
    /// the service start) with it.
    fn hidden(&self, window: &WindowTarget) -> bool {
        self.suspended
            || (cfg!(target_os = "android") && !self.focused)
            || window.winit().is_minimized() == Some(true)
            || window.size().is_empty()
    }

    /// The window moved or resized: its rect is kept while it is normal (not
    /// maximised, covering or minimised, and not zero-sized).
    fn note_normal(&mut self, w: &winit::window::Window) {
        if w.is_maximized() || self.monitor_max.covering() || w.is_minimized() == Some(true) {
            return;
        }
        let size = w.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        if let Ok(at) = w.outer_position() {
            self.last_normal = Some(([at.x, at.y], [size.width, size.height]));
        }
    }

    /// Starts or stops the session service ([`background::service_step`]):
    /// it runs while the app is away (suspended or out of focus) and the
    /// handler says a session is live. Does nothing off Android.
    fn follow_service(&mut self) {
        let away = self.suspended || !self.focused;
        let live = self.handler.session_live();
        match background::service_step(self.service_on, away, live) {
            background::ServiceStep::Start => {
                step("session service: start");
                self.service_on = session_service::start();
            }
            background::ServiceStep::Stop => {
                step("session service: stop");
                session_service::stop();
                self.service_on = false;
            }
            background::ServiceStep::Keep => {}
        }
    }

    /// [`apply_op`], with a borderless window's maximise and restore over
    /// the whole monitor ([`MonitorMaximise`]).
    fn apply_window_op(
        &mut self,
        window: &Arc<WindowTarget>,
        op: WindowOp,
        borderless: bool,
    ) -> bool {
        if let WindowOp::SetWindowMode {
            borderless,
            cover_monitor,
        } = op
        {
            self.set_window_mode(window.winit(), borderless, cover_monitor);
            return false;
        }
        if let (true, WindowOp::SetMaximised(on)) = (borderless, op) {
            if on {
                self.monitor_max.cover(window.winit());
            } else {
                self.monitor_max.restore(window.winit());
            }
            return false;
        }
        apply_op(window, op)
    }

    /// The window mode changed on the open window ([`crate::event::mode_change`]
    /// decides the steps): leaving windowed full screen first moves back to
    /// the rect the window had before it covered the monitor; then the frame
    /// ([`Self::set_borderless`]); then, for windowed full screen, the window
    /// covers its whole monitor, its last normal rect kept for leaving it.
    fn set_window_mode(&mut self, w: &winit::window::Window, borderless: bool, cover: bool) {
        let now = crate::event::Mode {
            borderless: self.config.borderless,
            cover: self.config.cover_monitor,
        };
        let to = crate::event::Mode { borderless, cover };
        let Some(change) = crate::event::mode_change(now, self.monitor_max.covering(), to) else {
            return;
        };
        if change.uncover {
            self.monitor_max.restore(w);
        }
        self.set_borderless(w, change.borderless);
        self.config.to_mut().cover_monitor = change.cover;
        if change.cover && !self.monitor_max.covering() {
            if let Some(([x, y], [width, height])) = self.last_normal {
                self.monitor_max.normal = Some((
                    winit::dpi::PhysicalPosition::new(x, y),
                    winit::dpi::PhysicalSize::new(width, height),
                ));
            }
            self.monitor_max.cover(w);
        }
    }

    /// The borderless setting changed on the open window: the OS frame goes
    /// or comes back, the maximise and monitor-follow rules switch with it
    /// (`config.borderless`), and a maximised window stays maximised the
    /// way its new mode does it, as window creation would have opened it:
    /// borderless covers the monitor, decorated takes the OS maximise; its
    /// normal rect is kept for the restore. A normal window keeps its
    /// drawable size.
    fn set_borderless(&mut self, w: &winit::window::Window, on: bool) {
        if on == self.config.borderless {
            return;
        }
        let size = w.inner_size();
        if on {
            let maximised = w.is_maximized();
            if maximised {
                w.set_maximized(false);
            }
            w.set_decorations(false);
            self.config.to_mut().borderless = true;
            if maximised {
                self.monitor_max.normal = self.last_normal.map(|([x, y], [width, height])| {
                    (
                        winit::dpi::PhysicalPosition::new(x, y),
                        winit::dpi::PhysicalSize::new(width, height),
                    )
                });
                self.monitor_max.cover(w);
            } else {
                let _ = w.request_inner_size(size);
            }
        } else {
            let covering = self.monitor_max.covering();
            if covering {
                self.monitor_max.restore(w);
            }
            w.set_decorations(true);
            self.config.to_mut().borderless = false;
            if covering {
                w.set_maximized(true);
            } else {
                let _ = w.request_inner_size(size);
            }
        }
    }
}

/// A borderless window's maximise covers its whole monitor, the taskbar
/// included, as the client's borderless window does. winit's `set_maximized`
/// stops at the work area. The window is moved and sized to the monitor, and its
/// last normal rect is kept for the restore. An OS maximise (Win+Up, a
/// double-click the OS sees) lands on the work area and is turned into the same
/// cover.
#[derive(Debug, Default)]
struct MonitorMaximise {
    /// The last normal (not maximised, not covering) outer position and
    /// inner size.
    normal: Option<(
        winit::dpi::PhysicalPosition<i32>,
        winit::dpi::PhysicalSize<u32>,
    )>,
    /// Covering the monitor: the rect to restore.
    covered: Option<(
        winit::dpi::PhysicalPosition<i32>,
        winit::dpi::PhysicalSize<u32>,
    )>,
}

impl MonitorMaximise {
    /// Whether the window covers its monitor.
    const fn covering(&self) -> bool {
        self.covered.is_some()
    }

    /// The window moved or resized: a normal rect is remembered; an OS
    /// maximise becomes a cover.
    fn follow(&mut self, w: &winit::window::Window) {
        if self.covered.is_some() {
            return;
        }
        // Only with a monitor to cover; without one `cover`
        // falls back to the OS maximise, which would land here again.
        if w.is_maximized() && w.current_monitor().is_some() {
            w.set_maximized(false);
            self.cover(w);
            return;
        }
        if let Ok(pos) = w.outer_position() {
            self.normal = Some((pos, w.inner_size()));
        }
    }

    /// Maximise: the monitor's whole rect, the normal rect kept.
    fn cover(&mut self, w: &winit::window::Window) {
        let Some(monitor) = w.current_monitor() else {
            w.set_maximized(true);
            return;
        };
        if self.covered.is_none() {
            // The last normal rect first: after an OS maximise the window's
            // own rect is already the work area's.
            let now = w.outer_position().ok().map(|p| (p, w.inner_size()));
            self.covered = self.normal.or(now);
        }
        w.set_outer_position(monitor.position());
        let _ = w.request_inner_size(monitor.size());
    }

    /// Restore: back to the kept rect.
    fn restore(&mut self, w: &winit::window::Window) {
        if w.is_maximized() {
            w.set_maximized(false);
        }
        if let Some((pos, size)) = self.covered.take() {
            w.set_outer_position(pos);
            let _ = w.request_inner_size(size);
        }
    }
}

/// Carries out a [`WindowOp`] ([`window_op`], [`close_op`] decide it);
/// returns whether the window is stopping (the caller stops it,
/// `SurfaceApp::stop`). A drag the OS refuses (the button was already
/// released) is not fatal: the press simply did nothing.
fn apply_op(window: &Arc<WindowTarget>, op: WindowOp) -> bool {
    let winit = window.winit();
    let refused = match op {
        WindowOp::Minimise => {
            winit.set_minimized(true);
            None
        }
        WindowOp::SetMaximised(on) => {
            winit.set_maximized(on);
            None
        }
        WindowOp::DragMove => winit.drag_window().err(),
        WindowOp::DragResize(edge) => winit.drag_resize_window(resize_direction(edge)).err(),
        WindowOp::Exit => return true,
        // `SurfaceApp::set_window_mode` carries it out (it needs the config).
        WindowOp::SetWindowMode { .. } | WindowOp::Nothing => None,
    };
    if let Some(error) = refused {
        tracing::debug!(%error, ?op, "window drag refused");
    }
    false
}

/// Eden's edge in winit's naming.
const fn resize_direction(edge: ResizeEdge) -> winit::window::ResizeDirection {
    use winit::window::ResizeDirection as D;
    match edge {
        ResizeEdge::North => D::North,
        ResizeEdge::South => D::South,
        ResizeEdge::East => D::East,
        ResizeEdge::West => D::West,
        ResizeEdge::NorthEast => D::NorthEast,
        ResizeEdge::NorthWest => D::NorthWest,
        ResizeEdge::SouthEast => D::SouthEast,
        ResizeEdge::SouthWest => D::SouthWest,
    }
}

/// The refresh rate of the monitor the window is on, whole hertz.
fn monitor_refresh(window: &WindowTarget) -> Option<u32> {
    window
        .winit()
        .current_monitor()
        .and_then(|monitor| monitor.refresh_rate_millihertz())
        .map(refresh_hz)
}

/// How long a restored window may stay portrait before it is drawn anyway.
const RESTORE_TURN: std::time::Duration = std::time::Duration::from_secs(2);

/// Whether a frame waits: the app is landscape-only (Android), and a window
/// restored at `restored_at` can come back portrait for a moment before the
/// activity turns it; frames drawn then show stretched or sideways. Drawn
/// anyway after [`RESTORE_TURN`], so a window that stays portrait is not
/// left blank.
fn restore_held(
    restored_at: Option<Instant>,
    size: crate::surface::SurfaceSize,
    now: Instant,
) -> bool {
    size.height > size.width
        && restored_at.is_some_and(|at| now.saturating_duration_since(at) < RESTORE_TURN)
}

fn deadline_reached(cause: winit::event::StartCause) -> bool {
    matches!(cause, winit::event::StartCause::ResumeTimeReached { .. })
}

/// Whether egui-winit's `repaint` answer for `event` becomes a redraw request.
///
/// egui-winit answers `repaint: true` to `RedrawRequested` itself (0.36.1
/// `lib.rs`, "Things that may require repaint"), and that event is the paint:
/// requesting another from it paints forever: about 1000 frames in 12 s on an
/// idle window, with no input (`EDEN_UI_DEMO`). The frame's own
/// `repaint_after` decides whether another follows.
fn redraw_after(event: &WindowEvent, egui_repaint: bool) -> bool {
    egui_repaint && !matches!(event, WindowEvent::RedrawRequested)
}

/// Hands one window event to the game or to egui, never both; returns
/// whether it went to the game. The one place `window_event` decides, so the
/// sentinel test drives exactly this.
fn dispatch(
    event: &WindowEvent,
    captured: bool,
    modifiers: egui::Modifiers,
    routes: &mut InputRoutes,
    mut game: impl FnMut(GameKeyboard),
    mut egui: impl FnMut(&WindowEvent),
) -> bool {
    if let Some(events) = game_route(event, captured, modifiers, routes) {
        events.into_iter().for_each(&mut game);
        true
    } else {
        egui(event);
        false
    }
}

#[cfg(target_os = "android")]
impl<H: SurfaceHandler> SurfaceApp<'_, H> {
    /// A finger on the open world: a tap, the held left button or the
    /// camera's drag ([`touch_look`]). `true` when it took the event.
    fn touch_camera(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: winit::window::WindowId,
        window: &Arc<WindowTarget>,
        touch: winit::event::Touch,
    ) -> bool {
        use touch_look::Step;
        use winit::event::{ElementState, MouseButton, TouchPhase};
        let now = Instant::now();
        if !self.touch_look.holds() {
            let pos = touch.location;
            #[allow(clippy::cast_possible_truncation, reason = "window pixels")]
            let at = [pos.x as f32, pos.y as f32];
            if touch.phase != TouchPhase::Started
                || !self.handler.touch_camera_at(at, window.size())
            {
                return false;
            }
            self.touch_look
                .claim(touch, now, window.winit().scale_factor());
            self.wake_for_hold(event_loop);
            return true;
        }
        // winit's placeholder device id; eden never compares ids.
        let device_id = DeviceId::dummy();
        let button = |state| WindowEvent::MouseInput {
            device_id,
            state,
            button: MouseButton::Right,
        };
        match self.touch_look.feed(touch, now) {
            Step::Pass => false,
            Step::Taken => true,
            Step::Replay(first, then) => {
                self.replay_touch(event_loop, window_id, first);
                if let Some(then) = then {
                    self.replay_touch(event_loop, window_id, then);
                }
                true
            }
            Step::ReplayThenPass(first) => {
                self.replay_touch(event_loop, window_id, first);
                false
            }
            Step::Anchor(position) => {
                let moved = WindowEvent::CursorMoved {
                    device_id,
                    position,
                };
                self.window_event(event_loop, window_id, moved);
                true
            }
            Step::LookPress => {
                self.window_event(event_loop, window_id, button(ElementState::Pressed));
                true
            }
            Step::LookMove(delta) => {
                if self.captured_at.is_some()
                    && let Some(state) = self.egui_state.as_mut()
                {
                    state.on_mouse_motion(delta);
                }
                window.request_redraw();
                true
            }
            Step::LookRelease => {
                self.window_event(event_loop, window_id, button(ElementState::Released));
                true
            }
        }
    }

    /// A touch the open world held, now egui's (not intercepted again).
    fn replay_touch(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: winit::window::WindowId,
        touch: winit::event::Touch,
    ) {
        self.touch_replay = true;
        self.window_event(event_loop, window_id, WindowEvent::Touch(touch));
        self.touch_replay = false;
    }

    /// A still finger's hold ran out: its press goes to egui now.
    fn follow_hold(&mut self, event_loop: &ActiveEventLoop, window_id: winit::window::WindowId) {
        if let Some(start) = self.touch_look.poll(Instant::now()) {
            self.replay_touch(event_loop, window_id, start);
        }
    }

    /// The loop wakes for a held finger's hold, whatever the frame asked.
    fn wake_for_hold(&self, event_loop: &ActiveEventLoop) {
        let flow = touch_look::sooner(event_loop.control_flow(), self.touch_look.due());
        event_loop.set_control_flow(flow);
    }
}

/// Where a window event goes: `Some` = to the game as these events (possibly
/// none), and NOT to `egui-winit`; `None` = to `egui-winit` as always.
///
/// Only keyboard input, IME and the mouse buttons that are keys are ever
/// withheld. A key follows [`KeyRoutes`], so its release goes where its press
/// went; an IME composition follows [`InputRoutes::route_ime`]; a mouse button
/// that is a key goes to the game whoever holds the keyboard. Every other
/// pointer event, focus, resize and modifiers always reach egui, so the pointer
/// arbitration is untouched.
fn game_route(
    event: &WindowEvent,
    captured: bool,
    modifiers: egui::Modifiers,
    routes: &mut InputRoutes,
) -> Option<Vec<GameKeyboard>> {
    use winit::event::{ElementState, Ime};
    use winit::keyboard::{Key, NamedKey};

    match event {
        WindowEvent::KeyboardInput {
            event,
            is_synthetic,
            ..
        } => {
            let pressed = event.state == ElementState::Pressed;
            let stroke = match (pressed, event.repeat) {
                (false, _) => Stroke::Release,
                (true, false) => Stroke::Press,
                (true, true) => Stroke::Repeat,
            };
            let origin = if *is_synthetic {
                Origin::Synthetic
            } else if event.logical_key == Key::Named(NamedKey::Process) {
                Origin::ImeProcessed
            } else {
                Origin::Keyboard
            };
            let party =
                routes
                    .keys
                    .route(event.physical_key, KeyFacts { stroke, origin }, captured);
            match party {
                Party::Egui => None,
                Party::Nobody => Some(Vec::new()),
                Party::Game => {
                    let key = egui_key(&event.logical_key);
                    let mut out = vec![GameKeyboard::Key {
                        key,
                        ui_key: crate::keys::ui_key_of(event.physical_key, key),
                        pressed,
                        repeat: event.repeat,
                        modifiers,
                    }];
                    out.extend(
                        key_text(event.text.as_deref(), pressed, modifiers).map(GameKeyboard::Text),
                    );
                    Some(out)
                }
            }
        }
        WindowEvent::MouseInput { state, button, .. } => {
            let ui_key = crate::keys::mouse_ui_key(*button)?;
            let pressed = state.is_pressed();
            Some(if routes.mouse_key(ui_key, pressed) {
                vec![mouse_key_event(ui_key, pressed, modifiers)]
            } else {
                Vec::new()
            })
        }
        WindowEvent::Ime(ime) => routes.route_ime(ime, captured).then(|| match ime {
            Ime::Commit(text) => vec![GameKeyboard::ImeCommit(text.clone())],
            Ime::Preedit(text, _) => vec![GameKeyboard::ImePreedit(text.clone())],
            Ime::Enabled | Ime::Disabled => Vec::new(),
        }),
        _ => None,
    }
}

/// A mouse button's key event: it has no name in egui and types nothing.
const fn mouse_key_event(ui_key: u8, pressed: bool, modifiers: egui::Modifiers) -> GameKeyboard {
    GameKeyboard::Key {
        key: None,
        ui_key,
        pressed,
        repeat: false,
        modifiers,
    }
}

/// The routing memory: keys by their press, IME by its composition.
#[derive(Debug, Default)]
struct InputRoutes {
    keys: KeyRoutes,
    /// A composition that began, or produced text, while the game held the
    /// keyboard. It stays the game's until it ends, even after the focus
    /// left: winit commits an open composition when IME is switched off
    /// (Windows `WM_IME_ENDCOMPOSITION`), which is the frame after the focus
    /// cleared, and that text must not reach egui.
    ime_to_game: bool,
    /// The mouse buttons held that are keys.
    mouse: Vec<u8>,
}

impl InputRoutes {
    /// Notes the mouse button `ui_key` going down or up; whether the game is
    /// told: not of a release it has had already ([`Self::mouse_lost`]).
    fn mouse_key(&mut self, ui_key: u8, pressed: bool) -> bool {
        let held = self.mouse.len();
        self.mouse.retain(|&key| key != ui_key);
        if pressed {
            self.mouse.push(ui_key);
        }
        pressed || self.mouse.len() < held
    }

    /// The releases of the mouse buttons held when `event` takes the focus
    /// away: a keyboard key gets its own from the system, these do not.
    fn mouse_lost(&mut self, event: &WindowEvent, modifiers: egui::Modifiers) -> Vec<GameKeyboard> {
        if !matches!(event, WindowEvent::Focused(false)) {
            return Vec::new();
        }
        std::mem::take(&mut self.mouse)
            .into_iter()
            .map(|ui_key| mouse_key_event(ui_key, false, modifiers))
            .collect()
    }

    /// Whether this IME event goes to the game. `Enabled` / `Disabled` carry
    /// no text and always reach egui-winit, which keeps no state from them;
    /// they bracket a composition on Windows (`WM_IME_STARTCOMPOSITION` /
    /// `WM_IME_ENDCOMPOSITION`, winit 0.30.13), so they open and close the
    /// latch.
    fn route_ime(&mut self, ime: &winit::event::Ime, captured: bool) -> bool {
        use winit::event::Ime;
        match ime {
            Ime::Enabled => {
                self.ime_to_game = captured;
                false
            }
            Ime::Disabled => {
                self.ime_to_game = false;
                false
            }
            Ime::Preedit(..) | Ime::Commit(_) => {
                self.ime_to_game |= captured;
                self.ime_to_game
            }
        }
    }
}

/// A button release while `egui-winit`'s pointer is gone (a
/// skill drag released outside the window did not always end). A drag that
/// leaves the client area keeps the mouse captured (winit `SetCapture` on the
/// press), so winit still reports the release, but its `CursorLeft`
/// (`WM_MOUSEMOVE` outside the client rect, or `WM_MOUSELEAVE`) clears
/// `egui-winit`'s pointer position, and `on_mouse_button_input` drops a
/// button event without one. The drag must end on that release. So the release
/// is wrapped in a `CursorMoved` to the last position winit reported and a
/// `CursorLeft` after it.
///
/// It is also where a capture puts the cursor back. winit holds a hidden,
/// confined cursor in the window's middle and reports it there, even after the
/// capture ended when the report was still on its way. Those reports are not
/// where the player left the cursor: a press soon after a release would put it
/// back in the middle.
#[derive(Default)]
struct PointerTrail {
    /// The last `CursorMoved` position, physical pixels.
    last: Option<winit::dpi::PhysicalPosition<f64>>,
    /// A `CursorLeft` came after it.
    gone: bool,
    /// A capture holds the cursor.
    held: bool,
    /// The window's middle, from a capture's begin to the first report from
    /// elsewhere after its end.
    middle: Option<winit::dpi::PhysicalPosition<f64>>,
}

impl PointerTrail {
    /// A capture begins with the cursor `at`, in a window of `size`.
    fn hold(&mut self, at: winit::dpi::PhysicalPosition<f64>, size: winit::dpi::PhysicalSize<u32>) {
        self.last = Some(at);
        self.held = true;
        self.middle = Some(winit::dpi::PhysicalPosition::new(
            f64::from(size.width) * 0.5,
            f64::from(size.height) * 0.5,
        ));
    }

    /// The capture ended; the cursor is back where it began.
    const fn let_go(&mut self) {
        self.held = false;
    }

    /// Whether a report of `position` is the capture's own.
    fn parked(&mut self, position: winit::dpi::PhysicalPosition<f64>) -> bool {
        // winit halves whole pixels of the screen: a pixel either way.
        let there = self.middle.is_some_and(|middle| {
            (position.x - middle.x).abs() <= 1.0 && (position.y - middle.y).abs() <= 1.0
        });
        if !self.held && !there {
            self.middle = None;
        }
        self.held || there
    }

    /// The events `egui-winit` needs before and after `event`.
    fn around(&mut self, event: &WindowEvent) -> Option<(WindowEvent, WindowEvent)> {
        match *event {
            WindowEvent::CursorMoved { position, .. } => {
                if !self.parked(position) {
                    self.last = Some(position);
                }
                self.gone = false;
                None
            }
            WindowEvent::CursorLeft { .. } => {
                self.gone = true;
                None
            }
            WindowEvent::MouseInput {
                device_id,
                state: winit::event::ElementState::Released,
                ..
            } if self.gone => self.last.map(|position| {
                (
                    WindowEvent::CursorMoved {
                        device_id,
                        position,
                    },
                    WindowEvent::CursorLeft { device_id },
                )
            }),
            _ => None,
        }
    }
}

/// A camera gesture captured on its press (the camera reads Eden's raw input,
/// never the accelerated cursor). [`SurfaceHandler::camera_press`] answers a
/// press, and the capture then begins in the same event rather than a frame
/// later through [`crate::FrameOutput::capture_pointer`]. It ends on that
/// button's release, which winit's own `SetCapture` delivers even outside the
/// window, or on a focus loss.
#[derive(Default)]
struct Gesture {
    /// The button whose press began it.
    button: Option<winit::event::MouseButton>,
}

impl Gesture {
    /// The capture `event` begins (`Some(true)`, a press `takes` accepts
    /// while none is held) or ends (`Some(false)`, the gesture button's
    /// release, or a focus loss while one is held).
    fn on_event(
        &mut self,
        event: &WindowEvent,
        takes: impl FnOnce(egui::PointerButton) -> bool,
    ) -> Option<bool> {
        use winit::event::{ElementState, MouseButton};
        // A focus loss ends it too: the release may go to another window.
        if let WindowEvent::Focused(false) = *event {
            return self.button.take().map(|_| false);
        }
        let WindowEvent::MouseInput { state, button, .. } = *event else {
            return None;
        };
        match state {
            ElementState::Pressed if self.button.is_none() => {
                let pointer = match button {
                    MouseButton::Left => egui::PointerButton::Primary,
                    MouseButton::Right => egui::PointerButton::Secondary,
                    MouseButton::Middle => egui::PointerButton::Middle,
                    _ => return None,
                };
                takes(pointer).then(|| {
                    self.button = Some(button);
                    true
                })
            }
            ElementState::Released if self.button == Some(button) => {
                self.button = None;
                Some(false)
            }
            _ => None,
        }
    }

    /// A gesture holds the capture.
    const fn held(&self) -> bool {
        self.button.is_some()
    }
}

/// Keyboard and IME held back between a pointer press and the frame that
/// routes it. The platform asks [`SurfaceHandler::keyboard_captured`] per
/// event, but the tree learns of a press only in the next frame, so without
/// this the keys typed right after a click on an edit control would go to egui,
/// with their text.
#[derive(Default)]
struct Deferral {
    /// `Some` from a press until the next frame; the events carry the
    /// modifiers of their own time.
    held: Option<Vec<(WindowEvent, egui::Modifiers)>>,
}

impl Deferral {
    /// More than this many held events are routed at once rather than held:
    /// a window that stops painting must not queue without bound.
    const MAX: usize = 256;

    /// Whether the hold is at [`Self::MAX`]: the caller routes the held
    /// events ([`Self::release`]) before the next one, so nothing is ever
    /// routed out of order (a release ahead of its press would stick a key).
    fn is_full(&self) -> bool {
        self.held
            .as_ref()
            .is_some_and(|held| held.len() >= Self::MAX)
    }

    /// Holds a keyboard or IME event, or a mouse button that is a key, while
    /// a press awaits its frame.
    fn hold(&mut self, event: &WindowEvent, modifiers: egui::Modifiers) -> bool {
        let keyboard = matches!(
            event,
            WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_)
        ) || matches!(event, WindowEvent::MouseInput { button, .. }
            if crate::keys::mouse_ui_key(*button).is_some());
        match self.held.as_mut() {
            Some(held) if keyboard => {
                held.push((event.clone(), modifiers));
                true
            }
            _ => false,
        }
    }

    /// Starts holding after a pointer press.
    fn arm_after(&mut self, event: &WindowEvent) {
        if let WindowEvent::MouseInput {
            state: winit::event::ElementState::Pressed,
            button,
            ..
        } = event
            && crate::keys::mouse_ui_key(*button).is_none()
        {
            self.held.get_or_insert_with(Vec::new);
        }
    }

    /// The held events, in order, and stops holding.
    fn release(&mut self) -> Vec<(WindowEvent, egui::Modifiers)> {
        self.held.take().unwrap_or_default()
    }
}

// Held events are typed text: no Debug prints them.
impl std::fmt::Debug for Deferral {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Deferral")
            .field("held", &self.held.as_ref().map(Vec::len))
            .finish()
    }
}

/// Who receives a key event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Party {
    /// [`SurfaceHandler::game_keyboard`].
    Game,
    /// `egui-winit`.
    Egui,
    /// Neither: an IME-processed key or a synthetic press while the game holds
    /// the keyboard.
    Nobody,
}

/// What [`KeyRoutes::route`] needs from a winit key event (which a test
/// cannot construct).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeyFacts {
    stroke: Stroke,
    origin: Origin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stroke {
    Press,
    /// An OS auto-repeat press.
    Repeat,
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Keyboard,
    /// Windows' `VK_PROCESSKEY`: the IME ate the key. egui-winit filters these
    /// and their releases the same way (its `pressed_processed_physical_keys`).
    ImeProcessed,
    /// winit's fake press/release around a window focus change.
    Synthetic,
}

/// Where each held key's first press went, so its release follows it.
///
/// Two rules: **while the game holds the keyboard, no
/// press reaches egui** (a press carries the text, and a letter's identity is
/// typed text too); and **a release goes where its press went**, so egui never
/// sees a key-up for a press it did not see, and a key egui saw go down is not
/// left stuck in its `keys_down`.
#[derive(Default)]
struct KeyRoutes {
    held: std::collections::HashMap<winit::keyboard::PhysicalKey, Party>,
}

// The held keys are what the user is typing: Debug shows only how many.
impl std::fmt::Debug for KeyRoutes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyRoutes")
            .field("held", &self.held.len())
            .finish()
    }
}

impl KeyRoutes {
    fn route(
        &mut self,
        key: winit::keyboard::PhysicalKey,
        facts: KeyFacts,
        captured: bool,
    ) -> Party {
        let now = if captured { Party::Game } else { Party::Egui };
        if facts.stroke == Stroke::Release {
            // An unknown release (the press predates the window) goes by the
            // current focus, which keeps it out of egui while captured.
            return self.held.remove(&key).unwrap_or(now);
        }
        let first = match facts.origin {
            // egui-winit ignores synthetic presses itself.
            Origin::Synthetic => return if captured { Party::Nobody } else { Party::Egui },
            Origin::ImeProcessed if captured => Party::Nobody,
            Origin::ImeProcessed | Origin::Keyboard => now,
        };
        let first = if facts.stroke == Stroke::Repeat {
            *self.held.entry(key).or_insert(first)
        } else {
            self.held.insert(key, first);
            first
        };
        match (captured, first) {
            (true, Party::Nobody) => Party::Nobody,
            // An auto-repeat of a key egui saw go down still carries text, so
            // it goes to the game (its release still goes to egui); and a key
            // the game took keeps going to the game until released.
            (true, _) | (false, Party::Game) => Party::Game,
            (false, _) => Party::Egui,
        }
    }
}

/// The text a key press typed, filtered as egui-winit filters its own:
/// nothing on a release, no control or private-use characters, and nothing
/// under Ctrl (Ctrl+letter is a command) unless Alt is held too (`AltGr` on
/// Windows reports Ctrl+Alt and types a character).
fn key_text(text: Option<&str>, pressed: bool, modifiers: egui::Modifiers) -> Option<String> {
    let printable = |c: char| {
        !c.is_control()
            && !matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{ffffd}' | '\u{100000}'..='\u{10fffd}')
    };
    let command = (modifiers.ctrl && !modifiers.alt) || modifiers.mac_cmd;
    text.filter(|t| pressed && !command && !t.is_empty() && t.chars().all(printable))
        .map(str::to_owned)
}

/// winit's modifier state in egui's naming.
fn egui_modifiers(state: winit::keyboard::ModifiersState) -> egui::Modifiers {
    egui::Modifiers {
        alt: state.alt_key(),
        ctrl: state.control_key(),
        shift: state.shift_key(),
        mac_cmd: cfg!(target_os = "macos") && state.super_key(),
        command: if cfg!(target_os = "macos") {
            state.super_key()
        } else {
            state.control_key()
        },
    }
}

/// A winit logical key in egui's naming, `None` when egui has no name for it.
/// Characters go through `egui::Key::from_name`, the one table egui keeps.
fn egui_key(key: &winit::keyboard::Key) -> Option<egui::Key> {
    use winit::keyboard::{Key, NamedKey};

    match key {
        Key::Named(named) => Some(match named {
            NamedKey::Tab => egui::Key::Tab,
            NamedKey::Enter => egui::Key::Enter,
            NamedKey::Escape => egui::Key::Escape,
            // Android: the system Back key is Esc.
            #[cfg(target_os = "android")]
            NamedKey::BrowserBack => egui::Key::Escape,
            NamedKey::Backspace => egui::Key::Backspace,
            NamedKey::Delete => egui::Key::Delete,
            NamedKey::Insert => egui::Key::Insert,
            NamedKey::ArrowLeft => egui::Key::ArrowLeft,
            NamedKey::ArrowRight => egui::Key::ArrowRight,
            NamedKey::ArrowUp => egui::Key::ArrowUp,
            NamedKey::ArrowDown => egui::Key::ArrowDown,
            NamedKey::Home => egui::Key::Home,
            NamedKey::End => egui::Key::End,
            NamedKey::PageUp => egui::Key::PageUp,
            NamedKey::PageDown => egui::Key::PageDown,
            NamedKey::Space => egui::Key::Space,
            NamedKey::F1 => egui::Key::F1,
            NamedKey::F2 => egui::Key::F2,
            NamedKey::F3 => egui::Key::F3,
            NamedKey::F4 => egui::Key::F4,
            NamedKey::F5 => egui::Key::F5,
            NamedKey::F6 => egui::Key::F6,
            NamedKey::F7 => egui::Key::F7,
            NamedKey::F8 => egui::Key::F8,
            NamedKey::F9 => egui::Key::F9,
            NamedKey::F10 => egui::Key::F10,
            NamedKey::F11 => egui::Key::F11,
            NamedKey::F12 => egui::Key::F12,
            _ => return None,
        }),
        Key::Character(text) => egui::Key::from_name(&text.to_uppercase()),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
