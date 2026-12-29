//! The observer's free camera: what starts it, what ends it, and that neither
//! jumps.

use eden_client::keybinds::{KeyBinds, KeySlot, action};
use eden_client::walk::camera::OBSERVER_RETURN_S;

use super::input::{CameraInput, ObserverPick, TouchInput, game_key, is_click};
use super::{Live, MapPick};

const CONTROL: u8 = 0x01;
const SHIFT: u8 = 0x02;
const SPACE: u8 = 0x15;
const KEY_F: u8 = 0x46;
/// Forward's key here: not W.
const KEY_T: u8 = 0x54;
const KEY_W: u8 = 0x57;

const DT: f32 = 1.0 / 60.0;
/// A second of frames.
const SECOND: u32 = 60;
/// The most a view moves in one frame without a jump: 5000/s and an ease.
const STEP: f32 = 100.0;

type View = ([f32; 3], [f32; 3]);

/// The markers' camera points.
const POINT: [f32; 3] = [1000.0, 2000.0, -200.0];
const OTHER: [f32; 3] = [1600.0, 2900.0, -200.0];

fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

/// The direction of a view.
fn sight((eye, look): View) -> [f32; 3] {
    let d = far(eye, look);
    [0, 1, 2].map(|i| (look[i] - eye[i]) / d)
}

/// An observer on a marker, its binds and its last view.
struct Observer {
    live: Live,
    binds: KeyBinds,
    view: View,
    /// The most the eye moved in a frame.
    fastest: f32,
    ground: Option<MapPick>,
}

impl Observer {
    fn new() -> Self {
        let mut binds = KeyBinds::unbound();
        binds.set(KeySlot::new(KEY_T).expect("a slot"), action::MOVE_FORWARD.0);
        let mut live = Live {
            observer_marker: Some((POINT, 1)),
            observer_marker_id: Some(1),
            observing: true,
            ..Live::default()
        };
        live.keys.set_observing(true);
        let mut observer = Self {
            live,
            binds,
            view: ([400.0, 2000.0, -500.0], POINT),
            fastest: 0.0,
            ground: None,
        };
        observer.run(5 * SECOND);
        observer.fastest = 0.0;
        observer
    }

    fn key(&mut self, code: u8, pressed: bool) {
        game_key(&mut self.live.keys, &self.binds, code, pressed, false, true);
    }

    fn run(&mut self, frames: u32) {
        for _ in 0..frames {
            let view = self
                .live
                .observer_view(
                    DT,
                    CameraInput::default(),
                    self.ground.as_ref(),
                    Some(self.view),
                )
                .unwrap_or(self.view);
            self.fastest = self.fastest.max(far(view.0, self.view.0));
            self.view = view;
        }
    }

    fn free(&self) -> bool {
        self.live.keys.debug_camera()
    }

    /// The server's `173` for the marker `id`.
    fn server_shows(&mut self, id: u32, point: [f32; 3]) {
        self.live.observer_marker = Some((point, 2));
        self.live.observer_marker_id = Some(id);
    }

    fn chooses(&mut self, pick: ObserverPick) {
        self.live.observer_pick = Some((pick, 0.0));
    }
}

/// The key bound to forward starts the free camera, moves it in its first
/// frame and flies it on; W, bound to nothing, does not. The view does not
/// jump, and a view from farther than the free camera's farthest distance
/// stays where it is.
///
/// Fails when the free camera's point is left on the eye (the debug camera's
/// own start): the eye falls back.
#[test]
fn a_bound_move_key_flies_on_from_the_view() {
    let mut o = Observer::new();
    o.key(KEY_W, true);
    o.run(1);
    assert!(!o.free(), "an unbound letter");
    // High up: the look-at point stops at the sea.
    o.live.observer_marker = Some(([1000.0, 2000.0, -3000.0], 1));
    if let Some(camera) = o.live.camera.as_mut() {
        camera.set_debug_keep_height(false);
        camera.on_mouse_wheel(-6.0, &mut super::live_follow::NoPlayer);
    }
    o.run(3 * SECOND);
    o.fastest = 0.0;
    let start = o.view;
    assert!(far(start.0, start.1) > 1000.0, "{start:?}");
    o.key(KEY_T, true);
    o.run(1);
    assert!(o.free());
    let step = far(o.view.0, start.0);
    assert!(step > 0.0 && step < 2.0, "{step}");
    o.run(SECOND);
    let (went, along) = (sight((start.0, o.view.0)), sight(start));
    assert!(far(o.view.0, start.0) > 300.0);
    assert!(far(went, along) < 0.05, "{went:?} {along:?}");
    assert!(far(sight(o.view), along) < 0.01, "looks the same way");
    assert!(o.fastest < STEP, "{}", o.fastest);
}

/// Space rises at once, and Ctrl sinks once it was held alone; with another
/// key, a click, or let go soon it does nothing, and a free camera that very
/// hold started ends. The look's button is no click.
///
/// Fails when Ctrl has no wait.
#[test]
fn space_rises_and_only_a_lone_ctrl_sinks() {
    let mut o = Observer::new();
    let z = o.view.0[2];
    o.key(SPACE, true);
    o.run(SECOND);
    assert!(o.free() && o.view.0[2] < z - 20.0);

    let mut o = Observer::new();
    o.key(CONTROL, true);
    o.run(10);
    assert!(!o.free(), "not yet");
    o.key(CONTROL, false);
    o.run(SECOND);
    assert!(!o.free(), "a tap");
    o.key(CONTROL, true);
    o.run(SECOND);
    assert!(o.free() && o.view.0[2] > z + 20.0, "sinks");

    // A chord ends what its own Ctrl began.
    o.key(SHIFT, true);
    assert!(!o.free());
    // Ctrl+Shift+F, and then Ctrl+click while it flies.
    let mut o = Observer::new();
    for code in [CONTROL, SHIFT, KEY_F] {
        o.key(code, true);
        o.run(2);
    }
    for code in [CONTROL, SHIFT, KEY_F] {
        o.key(code, false);
    }
    o.run(SECOND);
    assert!(o.free(), "the toggle");
    let still = o.view;
    o.key(CONTROL, true);
    o.run(2);
    o.live.keys.chord();
    o.run(SECOND);
    assert!(o.free() && far(o.view.0, still.0) < 1.0, "{:?}", o.view);

    let press = |button| egui::Event::PointerButton {
        pos: egui::Pos2::ZERO,
        button,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    assert!(is_click(&press(egui::PointerButton::Primary)));
    assert!(!is_click(&press(egui::PointerButton::Secondary)));
}

/// With no key pressed the camera goes to each new viewpoint of the server's.
///
/// Fails when the first viewpoint is kept.
#[test]
fn with_no_key_the_servers_viewpoint_moves_the_camera() {
    let mut o = Observer::new();
    assert!(far(o.view.1, POINT) < 1.0, "{:?}", o.view.1);
    o.server_shows(2, OTHER);
    o.run(5 * SECOND);
    assert!(!o.free());
    assert!(far(o.view.1, OTHER) < 1.0, "{:?}", o.view.1);
}

/// The server's own viewpoint leaves the free camera alone; the viewer's
/// choice ends it, when the server shows it, and at once for the viewpoint
/// already observed. A choice the server never takes is forgotten.
///
/// Fails when any viewpoint is taken for the chosen one.
#[test]
fn only_the_viewers_own_choice_ends_the_free_camera() {
    let mut o = Observer::new();
    o.key(KEY_T, true);
    o.run(SECOND);
    o.key(KEY_T, false);
    o.server_shows(2, OTHER);
    o.run(2 * SECOND);
    assert!(o.free(), "the server's");
    o.chooses(ObserverPick::Marker(3));
    o.run(SECOND);
    assert!(o.free(), "not shown yet");
    o.server_shows(3, POINT);
    o.run(1);
    assert!(!o.free(), "the chosen one");

    o.key(KEY_T, true);
    o.run(SECOND);
    o.key(KEY_T, false);
    o.chooses(ObserverPick::Agent(9));
    o.run(4 * SECOND);
    assert!(o.free() && o.live.observer_pick.is_none(), "refused");
    o.live.observer_follow = Some((9, 4));
    o.run(SECOND);
    assert!(o.free(), "late, and the server's own");
    o.live.observer_follow = None;
    o.chooses(ObserverPick::Marker(3));
    o.run(1);
    assert!(!o.free(), "the one already observed");

    o.key(KEY_T, true);
    o.live.observer_auto_on = true;
    o.run(SECOND);
    assert!(o.free(), "a key with Auto ticked");
    o.chooses(ObserverPick::Auto);
    o.run(1);
    assert!(!o.free(), "the tick");
}

/// The way back takes its time without a jump, ends on the viewer's orbit of
/// the point, distance and pitch kept, and stays over a hill between.
///
/// Fails when `advance_return` has no lift, or `return_to` has no way back.
#[test]
fn the_way_back_is_smooth_and_over_the_ground() {
    const RECT: [f32; 4] = [0.0, 0.0, 6144.0, 6144.0];
    const SIDE: u32 = 65;
    // A ridge across the way, at x 1800 to 2600.
    let heights = (0..SIDE * SIDE)
        .map(|i| {
            if (19..28).contains(&(i % SIDE)) {
                -900.0
            } else {
                0.0
            }
        })
        .collect();
    let hill = MapPick::new(RECT).with_terrain(heights, SIDE, SIDE, RECT, false);
    let mut o = Observer::new();
    let rest = o.view;
    o.key(KEY_T, true);
    o.run(SECOND);
    o.key(KEY_T, false);
    // Beyond the ridge, looking away.
    let away = ([3600.0, 2000.0, -100.0], [4000.0, 2100.0, -100.0]);
    o.live.camera.as_mut().expect("a camera").start_free(away);
    o.ground = Some(hill);
    o.run(2);
    o.chooses(ObserverPick::Marker(1));
    let height = |o: &Observer| {
        let ground = o.ground.as_ref().and_then(MapPick::camera_ground);
        eden_client::walk::camera::terrain::lift_over(&ground.expect("a ground"), o.view.0)
    };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a second of frames"
    )]
    let frames = (OBSERVER_RETURN_S / DT) as u32;
    let mut before = o.view;
    let mut half = 0.0;
    for frame in 0..frames + 5 {
        o.run(1);
        assert!(height(&o) > -0.1, "frame {frame}: {:?}", o.view.0);
        let turn = far(sight(o.view), sight(before));
        assert!(turn < 0.15, "frame {frame}: turned {turn}");
        let across = o.view.0[0] - before.0[0];
        assert!(across.abs() < 130.0, "frame {frame}: {across}");
        if frame == frames.div_euclid(2) {
            half = o.view.0[0];
        }
        before = o.view;
    }
    assert!((2000.0..3400.0).contains(&half), "{half}");
    o.ground = None;
    o.run(2 * SECOND);
    assert!(far(o.view.1, POINT) < 1.0, "{:?}", o.view.1);
    let (now, then) = (far(o.view.0, o.view.1), far(rest.0, rest.1));
    // The client's sine table is this coarse.
    assert!((now - then).abs() < 2.0, "{now} {then}");
    let (now, then) = (sight(o.view)[2], sight(rest)[2]);
    assert!((now - then).abs() < 0.01, "{now} {then}");
    assert!(o.view.0[0] > POINT[0], "from the side it was on");
}

/// Leaving the observer ends the free camera, and nothing of it is left for
/// the next one; the phone's stick flies it too.
#[test]
fn leaving_ends_the_free_camera_and_a_stick_starts_it() {
    let mut o = Observer::new();
    let start = o.view;
    o.live.touch(TouchInput {
        walk: [0.0, 1.0],
        ..TouchInput::default()
    });
    o.run(SECOND);
    assert!(o.free() && far(o.view.0, start.0) > 300.0);
    o.live.observing = false;
    o.live.leave_free_camera();
    assert!(!o.free());
    let free = o
        .live
        .camera
        .as_ref()
        .is_some_and(super::FollowCamera::is_free);
    assert!(!free);
}
