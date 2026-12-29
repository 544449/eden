//! The launcher's tests: the hand-over order (game window created before the
//! launcher closes) as a state, with no window, and the frame's copy into
//! `softbuffer`'s pixel format.

use super::{
    Handover, HandoverStep, LauncherFrame, LauncherKey, START_KEY_WINDOW, blit,
    start_key_shows_launcher,
};

/// Either volume key inside the start window asks for the launcher; another
/// key does not, nor a volume key once the window has ended.
#[test]
fn a_volume_key_in_the_start_window_shows_the_launcher() {
    let early = std::time::Duration::from_millis(100);
    assert!(start_key_shows_launcher(LauncherKey::VolumeUp, early));
    assert!(start_key_shows_launcher(LauncherKey::VolumeDown, early));
    assert!(!start_key_shows_launcher(LauncherKey::Enter, early));
    assert!(!start_key_shows_launcher(LauncherKey::Escape, early));
    assert!(!start_key_shows_launcher(
        LauncherKey::VolumeUp,
        START_KEY_WINDOW
    ));
}

/// Runs the loop's calls in the order the loop makes them and records every
/// step the hand-over asks for.
fn drive(calls: &[&str]) -> (Handover, Vec<HandoverStep>) {
    let mut h = Handover::default();
    let mut steps = Vec::new();
    for call in calls {
        let step = match *call {
            "request" => {
                h.game_requested();
                HandoverStep::None
            }
            "launcher_present" => h.launcher_presented(),
            "opened" => {
                h.game_opened(true);
                HandoverStep::None
            }
            "failed" => {
                h.game_opened(false);
                HandoverStep::None
            }
            "game_present" => h.game_presented(),
            other => panic!("unknown call {other}"),
        };
        if step != HandoverStep::None {
            steps.push(step);
        }
    }
    (h, steps)
}

/// The hand-over order: the game window is created while the launcher shows, and the
/// launcher closes after the game's first present — in that order, each once.
///
/// Fails if `game_presented` closes from `Stage::Requested` too (the launcher
/// closing before the game window exists): the early present below yields
/// `CloseLauncher` before `CreateGame`.
#[test]
fn the_game_window_is_created_before_the_launcher_closes() {
    let (h, steps) = drive(&[
        "game_present", // a stray present before anything: closes nothing
        "request",
        "game_present", // requested, not built: still nothing
        "launcher_present",
        "opened",
        "launcher_present", // a second launcher frame builds nothing more
        "game_present",
        "game_present", // closes once
    ]);
    assert_eq!(
        steps,
        vec![HandoverStep::CreateGame, HandoverStep::CloseLauncher]
    );
    assert!(!h.launcher_shows());
}

/// The launcher's "Starting..." frame comes first: asking for the game
/// builds nothing until the launcher has presented.
///
/// Fails if `launcher_presented` answers `CreateGame` from `Stage::Launcher`:
/// the first present below builds a game nobody asked for.
#[test]
fn nothing_is_built_before_it_is_asked_for_and_the_launcher_presented() {
    let (h, steps) = drive(&["launcher_present", "launcher_present"]);
    assert_eq!(steps, Vec::<HandoverStep>::new());
    assert!(h.launcher_shows());
    let (_, steps) = drive(&["request"]);
    assert!(steps.is_empty(), "the request alone builds nothing");
}

/// A game that would not open leaves the launcher showing (the problem screen must show
/// after a failed device) and the user may ask again.
///
/// Fails if `game_opened(false)` moves to `Stage::GameOpen`: the present
/// afterwards closes the launcher over a game that does not exist.
#[test]
fn a_failed_game_leaves_the_launcher_and_may_be_asked_again() {
    let (h, steps) = drive(&["request", "launcher_present", "failed", "game_present"]);
    assert_eq!(steps, vec![HandoverStep::CreateGame]);
    assert!(h.launcher_shows());
    let (h, steps) = drive(&[
        "request",
        "launcher_present",
        "failed",
        "request",
        "launcher_present",
        "opened",
        "game_present",
    ]);
    assert_eq!(
        steps,
        vec![
            HandoverStep::CreateGame,
            HandoverStep::CreateGame,
            HandoverStep::CloseLauncher
        ]
    );
    assert!(!h.launcher_shows());
}

/// The problem screen after a session: once the game window ended, the
/// launcher shows again and a new start goes through the same order (build
/// after the launcher's present, close after the game's present).
///
/// Fails if `game_ended` leaves `Stage::Done`: the launcher does not show and
/// the second request builds nothing.
#[test]
fn after_the_game_ended_the_launcher_shows_and_may_start_again() {
    let (mut h, _) = drive(&["request", "launcher_present", "opened", "game_present"]);
    assert!(!h.launcher_shows());
    h.game_ended();
    assert!(h.launcher_shows());
    h.game_requested();
    assert_eq!(h.launcher_presented(), HandoverStep::CreateGame);
    h.game_opened(true);
    assert_eq!(h.game_presented(), HandoverStep::CloseLauncher);
}

/// RGBA into `0x00RRGGBB`, clipped to a smaller window and padded in a
/// larger one. Fixture: a 2×2 frame with four distinct colours whose red
/// and blue differ, into a 3×1 window (wider, shorter).
///
/// Fails if the red and blue bytes are swapped, or the window is indexed by the
/// frame's width (the second row lands in the first).
#[test]
fn the_frame_is_copied_as_0rgb_clipped_and_padded() {
    let rgba = [
        0x10, 0x20, 0x30, 0xFF, 0x40, 0x50, 0x60, 0xFF, // row 0
        0x70, 0x80, 0x90, 0xFF, 0xA0, 0xB0, 0xC0, 0xFF, // row 1
    ];
    let frame = LauncherFrame {
        width: 2,
        height: 2,
        rgba: &rgba,
    };
    let mut out = [0u32; 3];
    blit(frame, &mut out, 3, 1, 0x00D4_D0C8);
    assert_eq!(out, [0x0010_2030, 0x0040_5060, 0x00D4_D0C8]);

    let mut out = [0u32; 2];
    blit(frame, &mut out, 1, 2, 0);
    assert_eq!(out, [0x0010_2030, 0x0070_8090]);
}

/// A handler that counts the pad events it is handed, answers `true` to
/// every defaulted question and remembers a suspend.
struct Hosted {
    pads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    suspended: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl crate::surface::SurfaceHandler for Hosted {
    fn surface_ready(
        &mut self,
        _window: std::sync::Arc<crate::surface::WindowTarget>,
        _size: crate::surface::SurfaceSize,
    ) {
    }
    fn surface_resized(&mut self, _size: crate::surface::SurfaceSize) {}
    fn frame(&mut self, _input: egui::RawInput) -> crate::surface::FrameOutput {
        crate::surface::FrameOutput {
            platform_output: egui::PlatformOutput::default(),
            repaint_after: std::time::Duration::MAX,
            exit: false,
            capture_pointer: false,
            window: None,
        }
    }
    fn gamepad(&mut self, events: &[crate::gamepad::PadEvent]) {
        self.pads
            .fetch_add(events.len(), std::sync::atomic::Ordering::Relaxed);
    }
    fn surface_suspended(&mut self) {
        self.suspended
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    fn session_live(&self) -> bool {
        true
    }
    fn touch_stick_at(&self, _pos: [f32; 2], _size: crate::surface::SurfaceSize) -> bool {
        true
    }
    fn touch_camera_at(&self, _pos: [f32; 2], _size: crate::surface::SurfaceSize) -> bool {
        true
    }
}

/// The launcher-hosted game window hands its handler the pads' events, as
/// the plain window does. **Fails if** `BoxedGame` drops `gamepad` again.
#[test]
fn the_launcher_hosted_game_gets_the_pad_events() {
    use crate::surface::SurfaceHandler;

    let pads = std::sync::Arc::default();
    let mut game = super::BoxedGame(Box::new(Hosted {
        pads: std::sync::Arc::clone(&pads),
        suspended: std::sync::Arc::default(),
    }));
    game.gamepad(&[crate::gamepad::PadEvent::Connected { pad: 0 }]);
    assert_eq!(pads.load(std::sync::atomic::Ordering::Relaxed), 1);
}

/// The launcher-hosted game window asks its handler, not the trait's
/// defaults, whether a session is live, whether a finger is the stick's or
/// the camera's, and tells it of a suspend. **Fails if** `BoxedGame` drops
/// one of them (a live session got no service on Android, and every finger
/// skipped the touch rules).
#[test]
fn the_launcher_hosted_game_answers_for_its_defaulted_methods() {
    use crate::surface::{SurfaceHandler, SurfaceSize};

    let suspended = std::sync::Arc::default();
    let mut game = super::BoxedGame(Box::new(Hosted {
        pads: std::sync::Arc::default(),
        suspended: std::sync::Arc::clone(&suspended),
    }));
    let size = SurfaceSize {
        width: 100,
        height: 100,
    };
    assert!(game.session_live());
    assert!(game.touch_stick_at([1.0, 1.0], size));
    assert!(game.touch_camera_at([90.0, 1.0], size));
    game.surface_suspended();
    assert!(suspended.load(std::sync::atomic::Ordering::Relaxed));
}
