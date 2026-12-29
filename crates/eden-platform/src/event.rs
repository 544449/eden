//! The decisions the loop makes, separated from the loop so they can be tested.
//!
//! Eden-original; no reference-project provenance. [`RawMotionFilter`]'s
//! absolute-to-delta conversion is Eden's own.
//!
//! An event loop cannot be unit-tested — `EventLoop::run_app` takes `self`,
//! blocks, and needs a display server. What *can* be tested is every decision
//! it makes, so those live here as functions over values, and `app.rs` is
//! reduced to plumbing that calls them.

use crate::surface::{CloseDecision, ResizeEdge, SurfaceHandler, SurfaceSize, WindowCommand};
use std::time::Duration;
use winit::event::WindowEvent;

/// What the loop does to the window for a [`WindowCommand`] or a close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowOp {
    /// `Window::set_minimized(true)`.
    Minimise,
    /// `Window::set_maximized(_)`.
    SetMaximised(bool),
    /// `Window::drag_window`.
    DragMove,
    /// `Window::drag_resize_window`.
    DragResize(ResizeEdge),
    /// The window mode: decorations, and covering the monitor
    /// ([`mode_change`] decides the steps).
    SetWindowMode {
        /// No OS frame.
        borderless: bool,
        /// Cover the whole monitor (borderless implied).
        cover_monitor: bool,
    },
    /// Stop the loop.
    Exit,
    /// Nothing.
    Nothing,
}

/// An OS move or resize is asked only while the primary button is still down.
/// winit (0.30, Windows `handle_os_dragging`) latches `dragging` when it posts
/// the drag and clears it only on `WM_EXITSIZEMOVE`; a drag posted after the
/// release starts no size-move loop, so the latch stays set and winit drops
/// every later `drag_window` / `drag_resize_window` of the run. A press that
/// waits out a long frame (a pipeline build) reaches the frame after its
/// release.
pub(crate) const fn held_drag(op: WindowOp, primary_down: bool) -> WindowOp {
    match op {
        WindowOp::DragMove | WindowOp::DragResize(_) if !primary_down => WindowOp::Nothing,
        op => op,
    }
}

/// A close request, from the title bar or from [`WindowCommand::Close`]:
/// **the one place either is decided**, by the handler's
/// [`SurfaceHandler::close_requested`].
pub(crate) fn close_op<H: SurfaceHandler>(handler: &mut H) -> WindowOp {
    match handler.close_requested() {
        CloseDecision::Exit => WindowOp::Exit,
        CloseDecision::KeepRunning => WindowOp::Nothing,
    }
}

/// What `command` does to a window that is `maximised` or not. A close is
/// [`close_op`]'s; a resize of a maximised window is nothing.
pub(crate) fn window_op<H: SurfaceHandler>(
    command: WindowCommand,
    maximised: bool,
    handler: &mut H,
) -> WindowOp {
    match command {
        WindowCommand::Minimise => WindowOp::Minimise,
        WindowCommand::ToggleMaximise => WindowOp::SetMaximised(!maximised),
        WindowCommand::Close => close_op(handler),
        WindowCommand::DragMove => WindowOp::DragMove,
        WindowCommand::DragResize(_) if maximised => WindowOp::Nothing,
        WindowCommand::DragResize(edge) => WindowOp::DragResize(edge),
        WindowCommand::SetWindowMode {
            borderless,
            cover_monitor,
        } => WindowOp::SetWindowMode {
            borderless: borderless || cover_monitor,
            cover_monitor,
        },
    }
}

/// The steps of a window-mode change ([`mode_change`]), in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ModeChange {
    /// Leaving windowed full screen: first back to the rect the window had
    /// before it covered the monitor.
    pub(crate) uncover: bool,
    /// Then the frame: borderless or decorated.
    pub(crate) borderless: bool,
    /// Then cover the whole monitor (the monitor's rect, not the work area).
    pub(crate) cover: bool,
}

/// A window mode: the OS frame off, and covering the whole monitor
/// (windowed full screen).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mode {
    /// No OS frame.
    pub(crate) borderless: bool,
    /// Covering the whole monitor.
    pub(crate) cover: bool,
}

/// What a change to `to` does to a window in mode `now` that is `covering`
/// its monitor now; `None` when nothing changes. Leaving full screen gives
/// back the windowed rect, never a maximise; borderless alone keeps today's
/// rules (a maximised window stays maximised its new way).
pub(crate) const fn mode_change(now: Mode, covering: bool, to: Mode) -> Option<ModeChange> {
    let borderless = to.borderless || to.cover;
    if borderless == now.borderless && to.cover == now.cover {
        return None;
    }
    Some(ModeChange {
        uncover: now.cover && !to.cover && covering,
        borderless,
        cover: to.cover,
    })
}

/// What Eden does about a window event, after `egui-winit` has already seen it.
///
/// This is deliberately *not* a re-publication of `winit::event::WindowEvent`.
/// Keyboard, pointer, IME, touch and modifier events do not appear because
/// `egui-winit` consumes them into `egui::RawInput` and Eden never inspects
/// them itself (which is the whole reason `egui` is permitted in
/// this crate).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reaction {
    /// Paint a frame now.
    Redraw,
    /// The drawable area changed; the caller's swapchain is stale.
    Resized(SurfaceSize),
    /// DPI changed. `winit 0.30` follows this with a `Resized`, so the size is
    /// not read here; a repaint is asked for because the scale factor reaches
    /// egui through `take_egui_input` on the next frame.
    ScaleChanged,
    /// The user asked to close. The caller decides.
    CloseRequested,
    /// The window is gone. Nothing can be drawn into it again.
    Destroyed,
    /// Handled entirely by the input translation, or of no interest.
    Ignored,
}

/// Classifies one window event.
pub(crate) fn classify(event: &WindowEvent) -> Reaction {
    match event {
        WindowEvent::RedrawRequested => Reaction::Redraw,
        WindowEvent::Resized(size) => Reaction::Resized(SurfaceSize {
            width: size.width,
            height: size.height,
        }),
        WindowEvent::ScaleFactorChanged { .. } => Reaction::ScaleChanged,
        WindowEvent::CloseRequested => Reaction::CloseRequested,
        WindowEvent::Destroyed => Reaction::Destroyed,
        _ => Reaction::Ignored,
    }
}

/// When the next frame should happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NextPaint {
    /// Something is animating: ask for another frame straight away.
    Immediate,
    /// A timer: wake the loop after this long.
    After(Duration),
    /// Nothing is moving: sleep until the window system has something to say.
    Never,
}

/// Turns egui's repaint delay into a loop decision.
///
/// egui's contract on `repaint_delay` is that `Duration::ZERO` means *now* and
/// `Duration::MAX` means *never on my account*. Both are sentinels, so both
/// are matched rather than fed to a timer: `Instant::now() + Duration::MAX`
/// does not exist, and a `WaitUntil(now)` is a busy loop with extra steps.
pub(crate) fn next_paint(repaint_after: Duration) -> NextPaint {
    if repaint_after == Duration::ZERO {
        NextPaint::Immediate
    } else if repaint_after == Duration::MAX {
        NextPaint::Never
    } else {
        NextPaint::After(repaint_after)
    }
}

/// What changes about pointer capture between two frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaptureChange {
    /// Hide and confine the cursor, and remember where it was.
    Begin,
    /// Release it and put it back where the capture began.
    End,
    /// Nothing changes.
    Keep,
}

/// The capture transition from `was` to `wants`.
pub(crate) const fn capture_change(was: bool, wants: bool) -> CaptureChange {
    match (was, wants) {
        (false, true) => CaptureChange::Begin,
        (true, false) => CaptureChange::End,
        _ => CaptureChange::Keep,
    }
}

/// A raw motion value no physical mouse report reaches: counts per report
/// (a 26,000-DPI sensor at 5 m/s and 1 kHz is ~5,100).
const ABSOLUTE_MAGNITUDE: f64 = 8192.0;
/// Below [`ABSOLUTE_MAGNITUDE`], a run of this many near-identical large
/// values is a position being re-sent, not motion.
const ABSOLUTE_STREAK: u8 = 3;
/// "Large" for the streak rule.
const STREAK_MAGNITUDE: f64 = 2048.0;

/// The largest value of an absolute raw report: `0..=65535` per axis spans
/// the desktop (`MOUSE_MOVE_ABSOLUTE`, Win32 `RAWMOUSE`).
const ABSOLUTE_SPAN: f64 = 65_535.0;

/// An absolute report that moves farther than this, physical pixels on
/// either axis, is a jump — the remote cursor warped, left and re-entered
/// the viewer, or crossed to another monitor — not a hand moving: it is
/// dropped and the stream re-anchored on it. A 1920-pixel sweep in four reports
/// lands exactly on it, and still moves.
pub(crate) const ABSOLUTE_JUMP_LIMIT: f64 = 480.0;

/// The physical-pixel size of the area absolute raw reports span: the
/// bounding box of `monitors` (`(position, size)`, physical pixels), i.e.
/// the virtual desktop. With no monitor known, `window` (its client size)
/// stands in. The window's size takes no part otherwise, so the look's
/// sensitivity does not change with it.
pub(crate) fn absolute_span(
    monitors: impl IntoIterator<Item = ((i32, i32), (u32, u32))>,
    window: (u32, u32),
) -> (f64, f64) {
    let mut bounds: Option<(f64, f64, f64, f64)> = None;
    for ((x, y), (w, h)) in monitors {
        let (x0, y0) = (f64::from(x), f64::from(y));
        let (x1, y1) = (x0 + f64::from(w), y0 + f64::from(h));
        bounds = Some(bounds.map_or((x0, y0, x1, y1), |(a, b, c, d)| {
            (a.min(x0), b.min(y0), c.max(x1), d.max(y1))
        }));
    }
    bounds.map_or(
        (f64::from(window.0), f64::from(window.1)),
        |(x0, y0, x1, y1)| (x1 - x0, y1 - y0),
    )
}

/// What one raw report became.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RawMotion {
    /// Forward this motion, physical pixels.
    Move(f64, f64),
    /// The report marked the stream absolute and anchored it.
    MarkedAbsolute,
    /// An absolute report anchored the stream (after a capture began, a
    /// focus change or a jump).
    Anchored,
    /// An absolute report under a whole pixel: carried to the next one.
    Carried,
    /// An absolute report beyond [`ABSOLUTE_JUMP_LIMIT`] (pixels): dropped,
    /// and the stream re-anchored on it.
    Jump(f64, f64),
}

/// Turns raw mouse reports into the look's motion, absolute ones included.
///
/// winit 0.30.13 forwards every raw mouse report as `DeviceEvent::MouseMotion`
/// because its relative check is `has_flag(usFlags, MOUSE_MOVE_RELATIVE)`
/// with `MOUSE_MOVE_RELATIVE == 0`, which is always true
/// (`platform_impl/windows/event_loop.rs:2569`). Remote desktops (`RustDesk`,
/// RDP, VNC) inject `MOUSE_MOVE_ABSOLUTE` reports, whose values are screen
/// positions in `0..=65535`, so the look spun on the first move. The flag is
/// not visible past winit, so the stream is judged by its values: one report
/// beyond [`ABSOLUTE_MAGNITUDE`], or [`ABSOLUTE_STREAK`] near-identical large
/// ones, marks the capture absolute. Residual: an absolute stream near the
/// virtual desktop's top-left corner has small values and can pass.
///
/// **An absolute stream moves by its differences — Eden's own conversion.**
/// Each axis moves by
/// `Δ / 65535 · span`, `span` the virtual desktop the reports cover
/// ([`absolute_span`], fixed when the capture begins), in `f64`; whole
/// pixels are forwarded and the fraction carried, so a slow drag of
/// sub-pixel reports still turns. The anchor (`last`) is dropped when a
/// capture begins or ends and when the window's focus changes, and a report
/// beyond [`ABSOLUTE_JUMP_LIMIT`] only re-anchors.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RawMotionFilter {
    absolute: bool,
    last: Option<(f64, f64)>,
    streak: u8,
    /// Physical pixels per [`ABSOLUTE_SPAN`], per axis.
    span: (f64, f64),
    /// The absolute motion not yet forwarded, pixels, each in `(−1, 1)`.
    carry: (f64, f64),
}

impl RawMotionFilter {
    /// A new capture over absolute reports spanning `span` physical pixels
    /// ([`absolute_span`]): the stream is forgotten.
    pub(crate) fn begin(&mut self, span: (f64, f64)) {
        *self = Self {
            span,
            ..Self::default()
        };
    }

    /// The capture-begin decision, whole: the span from `monitors` (the
    /// window's client size only when there is none, [`absolute_span`]),
    /// then [`Self::begin`]. The span, for the log.
    pub(crate) fn begin_over(
        &mut self,
        monitors: impl IntoIterator<Item = ((i32, i32), (u32, u32))>,
        window: (u32, u32),
    ) -> (f64, f64) {
        let span = absolute_span(monitors, window);
        self.begin(span);
        span
    }

    /// Forgets the stream: called when a capture ends.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    /// A window event while captured: a focus change, either way, drops the
    /// absolute anchor (the remote cursor may be anywhere when it returns);
    /// whether the stream is absolute is kept.
    pub(crate) fn window_event(&mut self, event: &WindowEvent) {
        if matches!(event, WindowEvent::Focused(_)) && self.absolute {
            self.last = None;
            self.carry = (0.0, 0.0);
        }
    }

    /// What the report `delta` is.
    pub(crate) fn accept(&mut self, delta: (f64, f64)) -> RawMotion {
        if self.absolute {
            return self.absolute_motion(delta);
        }
        let (x, y) = delta;
        if x.abs() >= ABSOLUTE_MAGNITUDE || y.abs() >= ABSOLUTE_MAGNITUDE {
            self.absolute = true;
            self.last = Some(delta);
            return RawMotion::MarkedAbsolute;
        }
        let large = x.abs() >= STREAK_MAGNITUDE || y.abs() >= STREAK_MAGNITUDE;
        let repeated = self.last.is_some_and(|(lx, ly)| near(lx, x) && near(ly, y));
        self.streak = if large && repeated {
            self.streak.saturating_add(1)
        } else {
            u8::from(large)
        };
        self.last = Some(delta);
        if self.streak >= ABSOLUTE_STREAK {
            self.absolute = true;
            return RawMotion::MarkedAbsolute;
        }
        RawMotion::Move(x, y)
    }

    /// An absolute report, from the anchor: whole pixels out, the rest
    /// carried.
    fn absolute_motion(&mut self, at: (f64, f64)) -> RawMotion {
        let Some(last) = self.last.replace(at) else {
            return RawMotion::Anchored;
        };
        let dx = (at.0 - last.0) / ABSOLUTE_SPAN * self.span.0;
        let dy = (at.1 - last.1) / ABSOLUTE_SPAN * self.span.1;
        if dx.abs() > ABSOLUTE_JUMP_LIMIT || dy.abs() > ABSOLUTE_JUMP_LIMIT {
            self.carry = (0.0, 0.0);
            return RawMotion::Jump(dx, dy);
        }
        let (x, y) = (self.carry.0 + dx, self.carry.1 + dy);
        let whole = (x.trunc(), y.trunc());
        self.carry = (x - whole.0, y - whole.1);
        if whole == (0.0, 0.0) {
            RawMotion::Carried
        } else {
            RawMotion::Move(whole.0, whole.1)
        }
    }
}

/// Within 1/32 of each other: a position re-sent, not a hand moving.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= a.abs().max(b.abs()) / 32.0
}

#[cfg(test)]
mod tests;
