//! The follow camera's mouse look through a real `egui::Context`: a
//! secondary drag on the map's response is a look delta.

#![allow(clippy::float_cmp, reason = "exact sums of exact binary fractions")]

use super::MouseWalk;
use super::input::{CameraInput, camera_input, track_buttons};

/// A frame's events at `ppp`.
struct Frame {
    events: Vec<egui::Event>,
}

fn secondary(pressed: bool, at: egui::Pos2) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

fn primary(pressed: bool, at: egui::Pos2) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

/// Runs `frames` through a `Context` whose whole screen is the map's
/// `Sense::click_and_drag` response (as `map_view` allocates it) and reads
/// [`track_buttons`] then [`camera_input`] after each pass, as `walk_frame`
/// does. The sum of the look deltas.
fn look_over(frames: &[Frame], ppp: f32) -> [f32; 2] {
    input_over(frames, ppp).look
}

/// [`look_over`]'s pass, summing the look and the wheel.
fn input_over(frames: &[Frame], ppp: f32) -> CameraInput {
    inputs_over(frames, ppp)
        .into_iter()
        .fold(CameraInput::default(), |mut total, frame| {
            total.look[0] += frame.look[0];
            total.look[1] += frame.look[1];
            total.wheel += frame.wheel;
            total.zoom += frame.zoom;
            total.height = frame.height;
            total
        })
}

/// [`input_over`]'s pass, frame by frame.
fn inputs_over(frames: &[Frame], ppp: f32) -> Vec<CameraInput> {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let mut mouse = MouseWalk::default();
    let mut each = Vec::new();
    let mut t = 0.0;
    let mut capture = Capture::default();
    for frame in frames {
        t += 0.05;
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            events: capture.raw(&frame.events, ppp),
            time: Some(t),
            ..Default::default()
        };
        if let Some(v) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
            v.native_pixels_per_point = Some(ppp);
        }
        let mut steering = None;
        let mut output = ctx.run_ui(input, |ui| {
            steering =
                Some(ui.allocate_response(ui.available_size(), egui::Sense::click_and_drag()));
        });
        output.textures_delta.clear();
        track_buttons(&mut mouse, &ctx, steering.as_ref());
        each.push(camera_input(&ctx, steering.as_ref(), mouse));
    }
    each
}

/// The platform's camera capture (`MapView::camera_press`): from a
/// right or middle press until its release, each cursor move also arrives
/// as raw motion (`Event::MouseMoved`, physical pixels), which is all the
/// camera reads.
#[derive(Default)]
struct Capture {
    held: u8,
    at: Option<egui::Pos2>,
}

impl Capture {
    fn raw(&mut self, events: &[egui::Event], ppp: f32) -> Vec<egui::Event> {
        let mut out = Vec::new();
        for event in events {
            match *event {
                egui::Event::PointerMoved(p) => {
                    if let Some(from) = self.at.filter(|_| self.held > 0) {
                        let delta = egui::vec2((p.x - from.x) * ppp, (p.y - from.y) * ppp);
                        out.push(egui::Event::MouseMoved(delta));
                    }
                    self.at = Some(p);
                }
                egui::Event::PointerButton {
                    button: egui::PointerButton::Secondary | egui::PointerButton::Middle,
                    pressed,
                    ..
                } => {
                    self.held = if pressed {
                        self.held.saturating_add(1)
                    } else {
                        self.held.saturating_sub(1)
                    };
                }
                _ => {}
            }
            out.push(event.clone());
        }
        out
    }
}

fn moved(at: egui::Pos2) -> Frame {
    Frame {
        events: vec![egui::Event::PointerMoved(at)],
    }
}

/// A right drag of 40 + 20 points to the right and 10 down turns the look
/// by the raw motion the press's capture forwards ([`Capture`]), in device
/// pixels; at 2x it is twice that. A left drag and a hover are no look.
///
/// Fails when `camera_input` reads `PointerButton::Primary`: the right drag
/// gives no look.
#[test]
fn a_secondary_drag_is_a_look_delta() {
    let at = egui::pos2(400.0, 300.0);
    let right_drag = [
        moved(at),
        Frame {
            events: vec![secondary(true, at)],
        },
        moved(at + egui::vec2(40.0, 10.0)),
        moved(at + egui::vec2(60.0, 10.0)),
        Frame {
            events: vec![secondary(false, at + egui::vec2(60.0, 10.0))],
        },
    ];
    let look = look_over(&right_drag, 1.0);
    assert!(look[0] > 0.0, "the right drag turns the look: {look:?}");
    assert!(look[0] <= 60.0 && look[1] <= 10.0, "{look:?}");
    let look_2x = look_over(&right_drag, 2.0);
    assert_eq!(look_2x, [look[0] * 2.0, look[1] * 2.0], "device pixels");

    let left_drag = [
        moved(at),
        Frame {
            events: vec![primary(true, at)],
        },
        moved(at + egui::vec2(40.0, 10.0)),
        Frame {
            events: vec![primary(false, at + egui::vec2(40.0, 10.0))],
        },
    ];
    assert_eq!(look_over(&left_drag, 1.0), [0.0, 0.0], "a left drag pans");
    assert_eq!(
        look_over(&[moved(at), moved(at + egui::vec2(9.0, 9.0))], 1.0),
        [0.0, 0.0],
        "hovering is no look"
    );
}

/// While the pointer is captured the platform forwards raw motion
/// (`MouseMoved`, physical pixels — under a remote desktop, the absolute
/// stream's differences); the look reads it whole, not the clipped cursor.
///
/// Fails when the raw sum is ignored: the look is the cursor's 40.
#[test]
fn the_look_prefers_raw_motion_while_dragging() {
    let at = egui::pos2(400.0, 300.0);
    let raw = |dx: f32, dy: f32| egui::Event::MouseMoved(egui::vec2(dx, dy));
    let frames = [
        moved(at),
        Frame {
            events: vec![secondary(true, at)],
        },
        moved(at + egui::vec2(40.0, 0.0)),
        Frame {
            events: vec![raw(25.0, -3.0), raw(5.0, 1.0)],
        },
        Frame {
            events: vec![raw(7.0, 0.0)],
        },
    ];
    let first = look_over(&frames[..3], 1.0);
    let all = look_over(&frames, 1.0);
    assert_eq!(
        [all[0] - first[0], all[1] - first[1]],
        [37.0, 2.0],
        "raw motion while the drag holds (frame space: y up)"
    );
}

/// The look's `dy` is the client's frame space, **y up**:
/// a mouse moved down — raw or cursor — is a negative `dy`, which the pitch add
/// `(−dy · k)` turns into a higher eye looking down, as retail does.
///
/// Fails when the device `dy` is passed as is (`+12`).
#[test]
fn a_mouse_moved_down_is_a_negative_frame_dy() {
    let at = egui::pos2(400.0, 300.0);
    let down = [
        moved(at),
        Frame {
            events: vec![secondary(true, at)],
        },
        moved(at + egui::vec2(0.0, 30.0)),
        Frame {
            events: vec![egui::Event::MouseMoved(egui::vec2(0.0, 12.0))],
        },
    ];
    let first = look_over(&down[..3], 1.0);
    assert!(first[1] < 0.0, "the cursor's drag down: {first:?}");
    let all = look_over(&down, 1.0);
    assert_eq!(all[1] - first[1], -12.0, "raw motion down");
}

/// A middle drag is the zoom drag: its `dy` in frame space (a drag down is
/// negative), against the window's height in device pixels; with the right
/// button also held it is the look's, not the zoom's.
///
/// Fails when the middle drag is not read (no zoom), or the height is in points
/// (600 at 2x).
#[test]
fn a_middle_drag_is_the_zoom_drag() {
    let at = egui::pos2(400.0, 300.0);
    let middle = |pressed: bool, pos: egui::Pos2| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Middle,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    let down = [
        moved(at),
        Frame {
            events: vec![middle(true, at)],
        },
        moved(at + egui::vec2(0.0, 30.0)),
        moved(at + egui::vec2(0.0, 40.0)),
    ];
    let input = input_over(&down, 1.0);
    assert!(input.zoom < 0.0 && input.zoom >= -40.0, "{input:?}");
    assert_eq!(input.height, 600.0, "the window, device pixels");
    assert_eq!(input.look, [0.0, 0.0], "not a look");
    // At 2x both the drag and the height are device pixels, so
    // the zoom per window height is the display's own.
    let input_2x = input_over(&down, 2.0);
    assert_eq!(input_2x.height, 1200.0, "2x: device pixels");
    assert_eq!(input_2x.zoom, input.zoom * 2.0, "{input_2x:?}");

    let both = [
        moved(at),
        Frame {
            events: vec![secondary(true, at), middle(true, at)],
        },
        moved(at + egui::vec2(0.0, 30.0)),
        moved(at + egui::vec2(0.0, 40.0)),
    ];
    assert_eq!(input_over(&both, 1.0).zoom, 0.0, "the right button looks");
}

/// Right held (the look), then left held
/// too (walk forward), then the left released with the right still held —
/// the look goes on, cursor and raw motion alike, until the right's own
/// release. The middle's zoom drag the same.
///
/// Fails when the look is read from egui's drag (`dragged_by(Secondary)`),
/// which the left release ends.
#[test]
fn releasing_the_left_button_keeps_the_right_buttons_look() {
    let at = egui::pos2(400.0, 300.0);
    let step = |x: f32| at + egui::vec2(x, 0.0);
    let frames = [
        moved(at),
        Frame {
            events: vec![secondary(true, at)],
        },
        moved(step(20.0)),
        Frame {
            events: vec![primary(true, step(20.0))],
        },
        moved(step(40.0)),
        Frame {
            events: vec![primary(false, step(40.0))],
        },
        moved(step(60.0)),
        Frame {
            events: vec![egui::Event::MouseMoved(egui::vec2(5.0, 0.0))],
        },
        Frame {
            events: vec![secondary(false, step(60.0))],
        },
        moved(step(80.0)),
    ];
    let each = inputs_over(&frames, 1.0);
    assert!(each[2].look[0] > 0.0, "the look: {:?}", each[2]);
    assert_eq!(each[6].look, [20.0, 0.0], "after the left's release");
    assert_eq!(each[7].look, [5.0, 0.0], "raw motion too");
    assert_eq!(each[9].look, [0.0, 0.0], "the right released: no look");

    let middle = |pressed: bool, pos: egui::Pos2| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Middle,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    let zoom = [
        moved(at),
        Frame {
            events: vec![middle(true, at)],
        },
        Frame {
            events: vec![primary(true, at)],
        },
        Frame {
            events: vec![primary(false, at)],
        },
        moved(at + egui::vec2(0.0, 30.0)),
    ];
    let each = inputs_over(&zoom, 1.0);
    assert_eq!(
        each[4].zoom, -30.0,
        "the zoom drag after the left's release"
    );
}

/// A wheel notch rolled forward (away from the user: `WM_MOUSEWHEEL +120`,
/// winit `LineDelta(0, +1)`, egui `delta.y = +1`) is the client's `w = +1`,
/// which zooms in (the camera's target distance falls by 93.75 a notch). Not
/// over the map: none.
///
/// Fails when the free viewer's notches are passed as is (`−1`, zoom out: an
/// inverted scroll zoom).
#[test]
fn a_wheel_rolled_forward_is_a_positive_w() {
    let at = egui::pos2(400.0, 300.0);
    let forward = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, 1.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Unknown,
    };
    let rolled = input_over(
        &[
            moved(at),
            Frame {
                events: vec![forward.clone()],
            },
        ],
        1.0,
    );
    assert_eq!(rolled.wheel, 1.0);

    let mut camera = eden_client::walk::camera::FollowCamera::new(1.0);
    let mut player = NoPlayer;
    let before = camera.distance();
    camera.on_mouse_wheel(rolled.wheel, &mut player);
    assert!(camera.distance() < before, "zoomed in");

    let off_map = input_over(
        &[Frame {
            events: vec![forward],
        }],
        1.0,
    );
    assert_eq!(off_map.wheel, 0.0, "the pointer is not over the map");
}

/// The client drops a wheel message under one notch (`|v| < 120`): a
/// high-resolution wheel's quarter steps zoom nothing, even four of them; a
/// message of three notches is `w = 3`.
///
/// Fails without the drop: the four quarters make one notch.
#[test]
fn a_wheel_step_under_one_notch_is_dropped() {
    let at = egui::pos2(400.0, 300.0);
    let wheel = |y: f32| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, y),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Unknown,
    };
    let fine = input_over(
        &[
            moved(at),
            Frame {
                events: vec![wheel(0.25), wheel(0.25), wheel(0.25), wheel(0.25)],
            },
        ],
        1.0,
    );
    assert_eq!(fine.wheel, 0.0);
    let three = input_over(
        &[
            moved(at),
            Frame {
                events: vec![wheel(3.0), wheel(-0.5)],
            },
        ],
        1.0,
    );
    assert_eq!(three.wheel, 3.0);
}

/// No player: the wheel's desired-direction set goes nowhere.
struct NoPlayer;

impl eden_client::walk::camera::DesiredDirection for NoPlayer {
    fn desired(&self) -> Option<[f32; 2]> {
        None
    }
    fn set_desired(&mut self, _: [f32; 2]) {}
}
