/// A move or resize asked after the primary release is
/// not posted (it would wedge winit's drag latch); held, it is; any other
/// op passes. Fails if `held_drag` passes every op.
#[test]
fn a_drag_is_posted_only_while_the_button_is_down() {
    use super::{WindowOp, held_drag};
    use crate::ResizeEdge;
    assert_eq!(held_drag(WindowOp::DragMove, false), WindowOp::Nothing);
    let resize = WindowOp::DragResize(ResizeEdge::SouthEast);
    assert_eq!(held_drag(resize, false), WindowOp::Nothing);
    assert_eq!(held_drag(WindowOp::DragMove, true), WindowOp::DragMove);
    assert_eq!(held_drag(resize, true), resize);
    assert_eq!(held_drag(WindowOp::Minimise, false), WindowOp::Minimise);
}

use super::{
    ABSOLUTE_JUMP_LIMIT, CaptureChange, NextPaint, RawMotion, RawMotionFilter, Reaction, WindowOp,
    absolute_span, capture_change, classify, close_op, next_paint, window_op,
};
use crate::surface::{
    CloseDecision, FrameOutput, ResizeEdge, SurfaceHandler, SurfaceSize, WindowCommand,
    WindowTarget,
};
use std::sync::Arc;
use std::time::Duration;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;

/// A handler that answers a close with `answer` and counts the asks.
struct Asks {
    answer: CloseDecision,
    asked: u32,
}

impl SurfaceHandler for Asks {
    fn surface_ready(&mut self, _window: Arc<WindowTarget>, _size: SurfaceSize) {}
    fn surface_resized(&mut self, _size: SurfaceSize) {}
    fn frame(&mut self, _input: egui::RawInput) -> FrameOutput {
        FrameOutput {
            platform_output: egui::PlatformOutput::default(),
            repaint_after: Duration::MAX,
            exit: false,
            capture_pointer: false,
            window: None,
        }
    }
    fn close_requested(&mut self) -> CloseDecision {
        self.asked = self.asked.saturating_add(1);
        self.answer
    }
}

fn asks(answer: CloseDecision) -> Asks {
    Asks { answer, asked: 0 }
}

/// The close button goes where the title bar's close goes: the handler
/// is asked, and its "keep running" holds (a logout dialog put up
/// instead). The OS close (`close_op`) and the button agree.
///
/// Fails if `WindowCommand::Close` goes straight to exit, bypassing
/// `close_requested`.
#[test]
fn the_close_button_asks_close_requested_like_the_os_close() {
    let mut keep = asks(CloseDecision::KeepRunning);
    assert_eq!(
        window_op(WindowCommand::Close, false, &mut keep),
        WindowOp::Nothing
    );
    assert_eq!(keep.asked, 1, "the handler was not asked");
    assert_eq!(close_op(&mut keep), WindowOp::Nothing);
    assert_eq!(keep.asked, 2);

    let mut exit = asks(CloseDecision::Exit);
    assert_eq!(
        window_op(WindowCommand::Close, true, &mut exit),
        WindowOp::Exit
    );
    assert_eq!(exit.asked, 1);
}

/// Every other command maps to its window call, and asks nothing.
#[test]
fn each_command_becomes_its_window_call() {
    let mut h = asks(CloseDecision::Exit);
    assert_eq!(
        window_op(WindowCommand::Minimise, false, &mut h),
        WindowOp::Minimise
    );
    assert_eq!(
        window_op(WindowCommand::ToggleMaximise, false, &mut h),
        WindowOp::SetMaximised(true)
    );
    assert_eq!(
        window_op(WindowCommand::ToggleMaximise, true, &mut h),
        WindowOp::SetMaximised(false)
    );
    assert_eq!(
        window_op(WindowCommand::DragMove, true, &mut h),
        WindowOp::DragMove
    );
    assert_eq!(
        window_op(
            WindowCommand::DragResize(ResizeEdge::SouthEast),
            false,
            &mut h
        ),
        WindowOp::DragResize(ResizeEdge::SouthEast)
    );
    assert_eq!(h.asked, 0);
}

/// A live borderless change reaches the window both ways, maximised or not,
/// and survives the held-button filter (it is not a drag).
#[test]
fn a_borderless_change_becomes_its_window_call_both_ways() {
    let mut h = asks(CloseDecision::Exit);
    for on in [true, false] {
        for maximised in [false, true] {
            let command = WindowCommand::SetWindowMode {
                borderless: on,
                cover_monitor: false,
            };
            let want = WindowOp::SetWindowMode {
                borderless: on,
                cover_monitor: false,
            };
            let op = window_op(command, maximised, &mut h);
            assert_eq!(op, want);
            assert_eq!(super::held_drag(op, false), want);
        }
    }
    assert_eq!(h.asked, 0);
}

/// Windowed full screen: the op is borderless and covers the monitor;
/// leaving it for windowed uncovers first (the windowed rect back, no
/// maximise); borderless alone neither covers nor uncovers; no change is
/// nothing.
#[test]
fn windowed_full_screen_covers_and_leaving_it_gives_the_rect_back() {
    use super::{Mode, ModeChange, mode_change};
    let mode = |borderless, cover| Mode { borderless, cover };
    let mut h = asks(CloseDecision::Exit);
    let full = WindowCommand::SetWindowMode {
        borderless: false,
        cover_monitor: true,
    };
    assert_eq!(
        window_op(full, false, &mut h),
        WindowOp::SetWindowMode {
            borderless: true,
            cover_monitor: true
        },
        "full screen implies borderless"
    );
    // Windowed -> full screen: frame off, then cover.
    let step = |b, c| ModeChange {
        uncover: false,
        borderless: b,
        cover: c,
    };
    assert_eq!(
        mode_change(mode(false, false), false, mode(true, true)),
        Some(step(true, true))
    );
    // Full screen (covering) -> windowed: uncover first, frame back, no cover.
    assert_eq!(
        mode_change(mode(true, true), true, mode(false, false)),
        Some(ModeChange {
            uncover: true,
            borderless: false,
            cover: false
        })
    );
    // Full screen -> borderless: uncover, stay borderless.
    assert_eq!(
        mode_change(mode(true, true), true, mode(true, false)),
        Some(ModeChange {
            uncover: true,
            borderless: true,
            cover: false
        })
    );
    // Borderless: windowed <-> borderless never covers.
    assert_eq!(
        mode_change(mode(false, false), false, mode(true, false)),
        Some(step(true, false))
    );
    assert_eq!(
        mode_change(mode(true, false), true, mode(false, false)),
        Some(step(false, false))
    );
    // Unchanged: nothing.
    assert_eq!(mode_change(mode(true, true), true, mode(true, true)), None);
    assert_eq!(
        mode_change(mode(true, false), false, mode(true, false)),
        None
    );
}

/// Adversarial: a resize the caller sent anyway while maximised (its
/// hit-test raced the maximise) does nothing.
///
/// Fails if the `if maximised` arm is dropped: a maximised window resizes.
#[test]
fn a_resize_of_a_maximised_window_does_nothing() {
    let mut h = asks(CloseDecision::Exit);
    for edge in [ResizeEdge::North, ResizeEdge::SouthWest, ResizeEdge::East] {
        assert_eq!(
            window_op(WindowCommand::DragResize(edge), true, &mut h),
            WindowOp::Nothing
        );
    }
}

/// What each window event asks of the caller. A minimised window's 0 x 0
/// (Windows) is reported rather than swallowed; a close request is a question,
/// a destroyed window a fact; input is left to the egui translation.
#[test]
fn each_window_event_is_classified() {
    let size = |width, height| Reaction::Resized(SurfaceSize { width, height });
    for (event, reaction) in [
        (WindowEvent::RedrawRequested, Reaction::Redraw),
        (
            WindowEvent::Resized(PhysicalSize::new(1280, 720)),
            size(1280, 720),
        ),
        (WindowEvent::Resized(PhysicalSize::new(0, 0)), size(0, 0)),
        (WindowEvent::CloseRequested, Reaction::CloseRequested),
        (WindowEvent::Destroyed, Reaction::Destroyed),
        (WindowEvent::Focused(true), Reaction::Ignored),
        (WindowEvent::Occluded(true), Reaction::Ignored),
        (
            WindowEvent::CursorLeft {
                device_id: winit::event::DeviceId::dummy(),
            },
            Reaction::Ignored,
        ),
    ] {
        assert_eq!(classify(&event), reaction, "{event:?}");
    }
    let minimised = SurfaceSize {
        width: 0,
        height: 0,
    };
    assert!(minimised.is_empty());
}

/// Zero and forever are not timers; any other delay is.
#[test]
fn only_a_finite_delay_becomes_a_timer() {
    assert_eq!(next_paint(Duration::ZERO), NextPaint::Immediate);
    assert_eq!(next_paint(Duration::MAX), NextPaint::Never);
    let delay = Duration::from_millis(16);
    assert_eq!(next_paint(delay), NextPaint::After(delay));
}

#[test]
fn capture_begins_and_ends_only_on_a_change() {
    assert_eq!(capture_change(false, true), CaptureChange::Begin);
    assert_eq!(capture_change(true, false), CaptureChange::End);
    assert_eq!(capture_change(true, true), CaptureChange::Keep);
    assert_eq!(capture_change(false, false), CaptureChange::Keep);
}

/// A 1920 x 1080 desktop.
const DESKTOP: (f64, f64) = (1920.0, 1080.0);

/// A filter over [`DESKTOP`], its stream marked absolute and anchored
/// at `at`.
fn absolute_at(at: (f64, f64)) -> RawMotionFilter {
    let mut filter = RawMotionFilter {
        absolute: true,
        span: DESKTOP,
        ..RawMotionFilter::default()
    };
    assert_eq!(filter.accept(at), RawMotion::Anchored);
    filter
}

/// The motion forwarded over `reports`, summed.
fn moved(filter: &mut RawMotionFilter, reports: &[(f64, f64)]) -> (f64, f64) {
    reports
        .iter()
        .fold((0.0, 0.0), |(x, y), &at| match filter.accept(at) {
            RawMotion::Move(dx, dy) => (x + dx, y + dy),
            _ => (x, y),
        })
}

/// A physical mouse, slow and fast, is forwarded whole, including a hard
/// flick that decelerates.
#[test]
fn relative_motion_passes() {
    let mut filter = RawMotionFilter::default();
    filter.begin(DESKTOP);
    for (x, y) in [
        (3.0, -1.0),
        (-12.0, 4.0),
        (4800.0, 0.0),
        (3100.0, 20.0),
        (900.0, 0.0),
    ] {
        assert_eq!(filter.accept((x, y)), RawMotion::Move(x, y));
    }
    filter.window_event(&WindowEvent::Focused(false));
    assert_eq!(filter.accept((5.0, 0.0)), RawMotion::Move(5.0, 0.0));
}

/// A remote desktop's absolute position (`RustDesk` put the cursor at
/// ~half the desktop: 32767) marks the stream absolute and anchors it;
/// each report after it moves by `Δ / 65535 · desktop` per axis, until
/// the capture ends.
///
/// Fails if the absolute stream is dropped: no motion under a remote desktop.
#[test]
fn an_absolute_stream_moves_by_its_differences() {
    let mut filter = RawMotionFilter::default();
    filter.begin(DESKTOP);
    assert_eq!(filter.accept((2.0, 1.0)), RawMotion::Move(2.0, 1.0));
    assert_eq!(filter.accept((32767.0, 20000.0)), RawMotion::MarkedAbsolute);
    // 65535 / 64 = 1023.98 units = 30 px across, 16.87 px down.
    let quarter = 65_535.0 / 64.0;
    assert_eq!(
        filter.accept((32767.0 + quarter, 20000.0 - quarter)),
        RawMotion::Move(30.0, -16.0)
    );
    filter.reset();
    filter.begin(DESKTOP);
    assert_eq!(
        filter.accept((1.0, 1.0)),
        RawMotion::Move(1.0, 1.0),
        "a new capture starts clean"
    );
}

/// Sub-pixel absolute reports accumulate: 100 reports of 10 units on a
/// 1920-pixel desktop are 0.293 px each and 29.30 px together, forwarded
/// as 29 whole pixels with the rest still carried — not 0 (rounding each
/// report on its own drops every one of them).
///
/// Fails if each report is rounded on its own: the sum is 0.
#[test]
fn sub_pixel_absolute_reports_accumulate() {
    let mut filter = absolute_at((30_000.0, 30_000.0));
    let reports: Vec<_> = (1..=100)
        .map(|i| {
            (
                30_000.0 + 10.0 * f64::from(i),
                30_000.0 - 3.0 * f64::from(i),
            )
        })
        .collect();
    // 300 units down: 300 / 65535 · 1080 = 4.94 → 4 whole pixels up.
    assert_eq!(moved(&mut filter, &reports), (29.0, -4.0));
    // The carried 0.30 + 0.29 px is not a whole pixel; 0.59 + 0.59 is.
    assert_eq!(filter.accept((31_010.0, 29_700.0)), RawMotion::Carried);
    assert_eq!(
        filter.accept((31_030.0, 29_700.0)),
        RawMotion::Move(1.0, 0.0)
    );
}

/// The span is the virtual desktop — the bounding box of every monitor —
/// and the window's size takes no part unless no monitor is known: the
/// look turns as far for the same hand in a small window as in a full
/// screen one.
///
/// Fails if the span comes from the window's size: 800, not 1920.
#[test]
fn the_span_is_the_desktop_not_the_window() {
    let two = [((0, 0), (1920, 1080)), ((-1280, 200), (1280, 1024))];
    for window in [(800, 600), (1920, 1080)] {
        assert_eq!(absolute_span(two, window), (3200.0, 1224.0));
        assert_eq!(
            absolute_span([((0, 0), (1920, 1080))], window),
            (1920.0, 1080.0)
        );
    }
    assert_eq!(absolute_span([], (800, 600)), (800.0, 600.0), "no monitor");
    // A full sweep of the reports crosses the whole desktop.
    let mut filter = absolute_at((0.0, 0.0));
    let sweep: Vec<_> = (1..=8)
        .map(|i| (65_535.0 * f64::from(i) / 8.0, 0.0))
        .collect();
    assert_eq!(moved(&mut filter, &sweep), (1920.0, 0.0));
}

/// The capture-begin decision app.rs makes in one call: the
/// span is the monitors' box whatever the window, and the stream starts
/// over — a capture that begins while the last one was absolute judges
/// the new stream afresh.
///
/// Fails if `begin_over` spans the window (800 px), or `begin` keeps the
/// absolute judgement (the relative report is taken as a position).
#[test]
fn a_capture_begins_over_the_desktop_and_forgets_the_stream() {
    let mut filter = absolute_at((30_000.0, 30_000.0));
    let span = filter.begin_over([((0, 0), (1920, 1080))], (800, 600));
    assert_eq!(span, DESKTOP);
    assert_eq!(filter.accept((3.0, -1.0)), RawMotion::Move(3.0, -1.0));
    assert_eq!(filter.accept((40_000.0, 0.0)), RawMotion::MarkedAbsolute);
    let quarter = 65_535.0 / 64.0;
    assert_eq!(
        filter.accept((40_000.0 + quarter, 0.0)),
        RawMotion::Move(30.0, 0.0),
        "the desktop's 1920, not the window's 800"
    );
}

/// Losing (or regaining) focus drops the anchor: the remote cursor moved
/// while Eden was not looking, so the first report after only anchors.
/// The stream stays absolute.
///
/// Fails without the re-anchor on focus: the 140 px the cursor travelled
/// outside turns the look.
#[test]
fn a_focus_change_re_anchors() {
    let mut filter = absolute_at((30_000.0, 30_000.0));
    filter.window_event(&WindowEvent::Focused(false));
    assert_eq!(filter.accept((34_800.0, 30_000.0)), RawMotion::Anchored);
    assert_eq!(
        filter.accept((34_800.0 + 65_535.0 / 64.0, 30_000.0)),
        RawMotion::Move(30.0, 0.0)
    );
    filter.window_event(&WindowEvent::Occluded(true));
    assert!(matches!(
        filter.accept((36_000.0, 30_000.0)),
        RawMotion::Move(..)
    ));
}

/// The carried fraction belongs to the anchor it was measured from: a
/// focus change or a jump drops it with the anchor.
///
/// Fails if the carry is kept: 0.88 + 0.15 px make a whole pixel.
#[test]
fn re_anchoring_drops_the_carry() {
    // 30 units = 0.879 px across: carried.
    let mut filter = absolute_at((30_000.0, 30_000.0));
    assert_eq!(filter.accept((30_030.0, 30_000.0)), RawMotion::Carried);
    filter.window_event(&WindowEvent::Focused(true));
    assert_eq!(filter.accept((31_000.0, 30_000.0)), RawMotion::Anchored);
    // 5 units = 0.146 px: carried, not a pixel.
    assert_eq!(filter.accept((31_005.0, 30_000.0)), RawMotion::Carried);

    let mut filter = absolute_at((30_000.0, 30_000.0));
    assert_eq!(filter.accept((30_030.0, 30_000.0)), RawMotion::Carried);
    assert!(matches!(
        filter.accept((60_000.0, 30_000.0)),
        RawMotion::Jump(..)
    ));
    assert_eq!(filter.accept((60_005.0, 30_000.0)), RawMotion::Carried);
}

/// A report beyond the named jump limit (a warped or re-entering remote
/// cursor) moves nothing and re-anchors; the next report moves from it.
/// Exactly the limit still moves.
///
/// Fails if the jump is forwarded: a 960 px camera snap.
#[test]
fn a_jump_is_dropped_and_re_anchors() {
    let mut filter = absolute_at((0.0, 30_000.0));
    let RawMotion::Jump(dx, _) = filter.accept((32_767.5, 30_000.0)) else {
        panic!("half the desktop is a jump");
    };
    assert!(dx > ABSOLUTE_JUMP_LIMIT, "{dx}");
    let step = 65_535.0 / 64.0;
    assert_eq!(
        filter.accept((32_767.5 + step, 30_000.0)),
        RawMotion::Move(30.0, 0.0),
        "from the new anchor"
    );
    // 480 px = 16383.75 units: the limit itself is motion.
    let mut filter = absolute_at((0.0, 0.0));
    assert_eq!(
        filter.accept((16_383.75, 0.0)),
        RawMotion::Move(ABSOLUTE_JUMP_LIMIT, 0.0)
    );
    // Down only: 40000 units on a 1080-pixel axis is 659 px, a jump.
    let mut filter = absolute_at((30_000.0, 0.0));
    assert!(matches!(
        filter.accept((30_000.0, 40_000.0)),
        RawMotion::Jump(..)
    ));
}

/// Absolute positions near the top-left are small, but re-sent almost
/// unchanged: three in a row mark the stream absolute, and the third
/// anchors it.
#[test]
fn a_repeated_large_value_is_a_position() {
    let mut filter = RawMotionFilter::default();
    filter.begin(DESKTOP);
    assert!(matches!(
        filter.accept((4000.0, 2500.0)),
        RawMotion::Move(..)
    ));
    assert!(matches!(
        filter.accept((4010.0, 2502.0)),
        RawMotion::Move(..)
    ));
    assert_eq!(filter.accept((4020.0, 2505.0)), RawMotion::MarkedAbsolute);
    assert_eq!(filter.accept((4020.0, 2505.0)), RawMotion::Carried);
}
