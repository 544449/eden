#![allow(
    clippy::float_cmp,
    reason = "these compare exact literals, not computed values"
)]

use eden_render::controls::{Drag, Tuning};

/// The *Camera field of view* option's default, whole degrees.
const CAMERA_FOV_DEFAULT_DEGREES: f32 = 75.0;

/// The game view's vertical field of view for a *Camera field of view*
/// option value in degrees: `2 * atan2(1, sqrt((4/3)² + 1) / tan(θ / 2))`,
/// which is `2 * atan(0.6 * tan(θ / 2))`.
fn client_fov_y(camera_fov_degrees: f32) -> f32 {
    let diagonal_4_3 = (4.0_f32 / 3.0).hypot(1.0);
    let half = camera_fov_degrees.to_radians() / 2.0;
    2.0 * 1.0_f32.atan2(diagonal_4_3 / half.tan())
}

/// **THE VIEWER DRAWS THE GAME CAMERA'S FIELD OF VIEW.** `FOV_Y` is the
/// literal of `client_fov_y(75)`, and through Eden's own projection it is the
/// game's frustum: vertical focal `sqrt((4/3)² + 1) / tan(37.5°)` at every
/// aspect, horizontal that over the aspect.
///
/// Fails on the unconverted 75° used as the vertical angle, a fit-diagonal
/// projection (the focal would then change with the aspect), the old 30°, or a
/// literal that drifted from the formula.
#[test]
fn the_viewer_field_of_view_is_the_game_cameras() {
    let converted = client_fov_y(CAMERA_FOV_DEFAULT_DEGREES);
    assert!(
        (super::FOV_Y - converted).abs() < 1e-6,
        "{} != {converted}",
        super::FOV_Y
    );
    assert!((converted - 0.862_931_4).abs() < 1e-6);
    // The option's range ends stay inside (0, pi).
    assert!(client_fov_y(50.0) > 0.5 && client_fov_y(100.0) < 1.3);
    let focal = (4.0_f32 / 3.0).hypot(1.0) / 37.5_f32.to_radians().tan();
    let [near, far] = eden_render::camera::CLIENT_NEAR_FAR;
    for aspect in [1145.0_f32 / 1360.0, 4.0 / 3.0, 16.0 / 9.0, 21.0 / 9.0] {
        let m = eden_render::camera::perspective(super::FOV_Y, aspect, near, far)
            .expect("a projection");
        // Column-major; the y row is negated for Vulkan.
        let (x, y) = (m.cols[0][0], -m.cols[1][1]);
        assert!((y - focal).abs() < 1e-4, "aspect {aspect}: {y} != {focal}");
        assert!((x - focal / aspect).abs() < 1e-4, "aspect {aspect}");
    }
}

/// Drives `steer_orbit` over synthetic egui frames and returns where the
/// camera ended up.
///
/// **A real `egui::Context`, with no window and no backend.** Reading an
/// `InputState` needs a real `Context` but can be unit-tested, which is why
/// the reading lives in one place rather than at two call sites. `run_ui`
/// over a synthetic `RawInput` routes hover, drag and focus exactly as the
/// window does.
///
/// `focus_a_text_box` puts an editing widget in the frame and gives it
/// keyboard focus, which is the map viewer's filter box.
fn steer_frames(frames: &[Vec<egui::Event>], focus_a_text_box: bool) -> Orbit {
    steer_frames_holding(frames, focus_a_text_box, egui::Modifiers::default())
}

/// [`steer_frames`], with `modifiers` held on every frame -- told to egui
/// the way egui-winit tells it, as an `Event::ModifiersChanged` ahead of
/// the frame's own events. Not sent at all when nothing is held, so the
/// tests that predate this helper see exactly the events they always did.
fn steer_frames_holding(
    frames: &[Vec<egui::Event>],
    focus_a_text_box: bool,
    modifiers: egui::Modifiers,
) -> Orbit {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let mut orbit =
        frame_on([-100.0, -100.0, -100.0], [100.0, 100.0, 100.0]).expect("a framing orbit");
    let viewport = viewport([800, 600]).expect("a viewport");
    let tuning = Tuning::default();
    let mut text = String::new();
    // The platform's camera capture: from a right or middle press to its
    // release, each cursor move also arrives as raw motion.
    let (mut captured, mut at) = (0_u8, None::<egui::Pos2>);

    for events in frames {
        let mut held = Vec::new();
        if modifiers != egui::Modifiers::default() {
            held.push(egui::Event::ModifiersChanged(modifiers));
        }
        for event in events {
            match *event {
                egui::Event::PointerMoved(p) => {
                    if let Some(from) = at.filter(|_| captured > 0) {
                        let delta = egui::vec2(p.x - from.x, p.y - from.y);
                        held.push(egui::Event::MouseMoved(delta));
                    }
                    at = Some(p);
                }
                egui::Event::PointerButton {
                    button: egui::PointerButton::Secondary | egui::PointerButton::Middle,
                    pressed,
                    ..
                } => {
                    captured = if pressed {
                        captured.saturating_add(1)
                    } else {
                        captured.saturating_sub(1)
                    };
                }
                _ => {}
            }
            held.push(event.clone());
        }
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events: held,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            if focus_a_text_box {
                #[allow(clippy::disallowed_methods, reason = "egui's own focus is the test")]
                ui.text_edit_singleline(&mut text).request_focus();
            }
            // The map viewer's central area: whatever the panels left.
            let response = ui.allocate_response(ui.available_size(), egui::Sense::click_and_drag());
            if let Some(moved) = steer_orbit(ui.ctx(), &response, &orbit, &viewport, &tuning) {
                orbit = moved;
            }
        });
        // `epaint_adapter`'s Trap 1 applies to a headless frame
        // too: a dropped `TexturesDelta` with unapplied deltas panics.
        output.textures_delta.clear();
    }
    orbit
}

/// The pointer in the middle of the viewport.
fn centre() -> egui::Pos2 {
    egui::pos2(400.0, 300.0)
}

/// A primary press at the centre.
/// A LOOK press, which is SECONDARY since the button swap.
///
/// Named for the gesture rather than the button, so the next swap changes one
/// line here instead of every test that wanted "the drag that turns".
fn press() -> egui::Event {
    egui::Event::PointerButton {
        pos: centre(),
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: egui::Modifiers::default(),
    }
}

/// One wheel notch, in lines.
fn wheel() -> egui::Event {
    egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, 1.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::default(),
        source: egui::MouseWheelSource::Unknown,
    }
}

/// One key, pressed.
fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    }
}

/// Fails on a drag that does not turn the camera. The frames go through a real
/// `egui::Context` rather than raw events handed to the code.
#[test]
fn a_drag_over_the_map_turns_the_camera() {
    let still = steer_frames(&[vec![egui::Event::PointerMoved(centre())]], false);

    let dragged = steer_frames(
        &[
            vec![egui::Event::PointerMoved(centre())],
            vec![press()],
            vec![egui::Event::PointerMoved(centre() + egui::vec2(60.0, 0.0))],
        ],
        false,
    );

    assert_ne!(
        dragged.yaw(),
        still.yaw(),
        "a 60-point horizontal drag left the yaw at {}",
        still.yaw()
    );
}

/// Fails on a wheel spun over a panel (scrolling the map list) also moving the
/// camera: a wheel egui has given to something else is not the map's.
#[test]
fn a_wheel_the_map_does_not_own_leaves_the_camera_alone() {
    // No `PointerMoved`: the pointer has never been over the viewport, so
    // the response is not hovered — the state of a wheel spun over a panel.
    let unhovered = steer_frames(&[vec![wheel()]], false);
    let still = steer_frames(&[vec![]], false);

    assert_eq!(unhovered.eye(), still.eye());
    assert_eq!(unhovered.distance(), still.distance());
}

/// Fails on the gate above written so tight that the wheel does nothing at all.
#[test]
fn a_wheel_over_the_map_flies_the_camera() {
    let hovered = steer_frames(
        &[vec![egui::Event::PointerMoved(centre())], vec![wheel()]],
        false,
    );
    let still = steer_frames(&[vec![egui::Event::PointerMoved(centre())]], false);

    assert_ne!(hovered.eye(), still.eye(), "one notch moved nothing");
}

/// Holds W for `frames` frames of `dt` seconds and returns the camera.
fn fly_held(frames: u32, dt: f64) -> Orbit {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let mut orbit =
        frame_on([-100.0, -100.0, -100.0], [100.0, 100.0, 100.0]).expect("a framing orbit");
    let viewport = viewport([800, 600]).expect("a viewport");
    let tuning = Tuning::default();
    for frame in 0..=frames {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(frame) * dt),
            events: if frame == 0 {
                // Frame 0 only starts the clock; W goes down on frame 1.
                Vec::new()
            } else if frame == 1 {
                vec![key(egui::Key::W)]
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let response = ui.allocate_response(ui.available_size(), egui::Sense::click_and_drag());
            if let Some(moved) = steer_orbit(ui.ctx(), &response, &orbit, &viewport, &tuning) {
                orbit = moved;
            }
        });
        output.textures_delta.clear();
    }
    orbit
}

/// **The fly speed is per second, not per frame.** W held for the same wall
/// time at 30 and at 60 fps walks the same distance. Fails on the step taken
/// from egui's `stable_dt`, which stays at `predicted_dt` (1/60) unless the app
/// requests immediate repaints, and Eden never does.
#[test]
fn a_held_key_walks_the_same_distance_at_any_frame_rate() {
    let start = fly_held(0, 1.0 / 60.0);
    let at_30 = distance_between(fly_held(10, 1.0 / 30.0).focus(), start.focus());
    let at_60 = distance_between(fly_held(20, 1.0 / 60.0).focus(), start.focus());
    assert!(at_30 > 0.0, "W moved nothing");
    assert!(
        (at_30 - at_60).abs() <= at_60 * 1e-3,
        "one third of a second of W: {at_30} at 30 fps against {at_60} at 60 fps"
    );
}

/// Fails on typing `w` in the map list's filter box walking the camera: keys
/// move the camera only when no widget owns the keyboard.
#[test]
fn typing_in_the_filter_box_does_not_walk_the_camera() {
    let typed = steer_frames(&[vec![key(egui::Key::W)]], true);
    let still = steer_frames(&[vec![]], true);

    assert_eq!(typed.focus(), still.focus());
}

/// A press of `button` at the centre.
fn press_of(button: egui::PointerButton) -> egui::Event {
    egui::Event::PointerButton {
        pos: centre(),
        button,
        pressed: true,
        modifiers: egui::Modifiers::default(),
    }
}

/// A drag with `button` from the centre, diagonally: 60 right and 25 down,
/// so both the yaw and the pitch are asked to move.
fn drag_with(button: egui::PointerButton) -> Orbit {
    steer_frames(
        &[
            vec![egui::Event::PointerMoved(centre())],
            vec![press_of(button)],
            vec![egui::Event::PointerMoved(egui::pos2(460.0, 325.0))],
        ],
        false,
    )
}

/// The pose with the pointer over the map and nothing pressed.
fn hovered_still() -> Orbit {
    steer_frames(&[vec![egui::Event::PointerMoved(centre())]], false)
}

/// The largest per-axis difference between two points.
fn max_axis_gap(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

/// **EACH MOUSE BUTTON, READ THROUGH EGUI, PERFORMS ITS OWN GESTURE — told
/// apart by what each one holds still.**
///
/// Look holds the **eye** and turns the view; Orbit holds the **focus** and
/// swings the eye; Pan holds the **angles and the arm** and moves both.
/// `a_drag_over_the_map_turns_the_camera` asserts only that the yaw
/// changed, which Look and Orbit both do, so it cannot see the two
/// swapped.
///
/// Fails on: `drag_for`'s primary answer changed to `Drag::Orbit` (the eye
/// moves on a left drag); middle and right swapped, or read from the wrong
/// `PointerButton` in `steer_orbit`; any button dead. The drag is diagonal so a
/// gesture that moves only one angle cannot pass as another.
#[test]
fn each_mouse_button_read_through_egui_holds_its_own_point_still() {
    let still = hovered_still();

    let look = drag_with(egui::PointerButton::Secondary);
    let eye_gap = max_axis_gap(look.eye(), still.eye());
    assert!(eye_gap < 0.01, "a RIGHT drag moved the EYE by {eye_gap}");
    assert!(
        max_axis_gap(look.focus(), still.focus()) > 1.0,
        "a RIGHT drag did not turn the view"
    );

    let orbit = drag_with(egui::PointerButton::Middle);
    assert_eq!(
        orbit.focus(),
        still.focus(),
        "a middle drag moved the focus"
    );
    assert!(
        max_axis_gap(orbit.eye(), still.eye()) > 1.0,
        "a middle drag did not swing the eye"
    );

    let pan = drag_with(egui::PointerButton::Primary);
    assert_eq!(pan.yaw(), still.yaw(), "a LEFT drag turned the yaw");
    assert_eq!(pan.pitch(), still.pitch(), "a LEFT drag turned the pitch");
    assert_eq!(
        pan.distance(),
        still.distance(),
        "a LEFT drag changed the arm"
    );
    assert!(
        max_axis_gap(pan.focus(), still.focus()) > 1.0,
        "a LEFT drag did not pan"
    );
}

/// **SPACE AND CTRL, READ THROUGH EGUI, MOVE THE CAMERA ALONG WORLD UP AND
/// ONLY ALONG IT.**
///
/// The game's up is `−Z`, so Space must make the focus's `z` more negative and
/// Ctrl more positive, with `x` and `y` unchanged.
/// `each_movement_key_drives_its_own_axis` checks `MoveKeys` to axis and
/// never reads egui, so a wrong `Key` or a wrong modifier field was
/// invisible to it.
///
/// Fails on: `Key::Space` read as another key (the camera does not rise);
/// `modifiers.ctrl` dropped or read as another modifier (it does not sink); up
/// and down transposed (the signs flip); the vertical keys mapped to a
/// horizontal axis (`x` or `y` moves).
#[test]
fn space_and_ctrl_read_through_egui_move_along_world_up() {
    let still = steer_frames(&[vec![]], false);
    let risen = steer_frames(&[vec![key(egui::Key::Space)]], false);
    let sunk = steer_frames_holding(&[vec![]], false, egui::Modifiers::CTRL);

    for (what, moved, sign) in [("Space", risen, -1.0_f32), ("Ctrl", sunk, 1.0)] {
        let [dx, dy, dz] = [
            moved.focus()[0] - still.focus()[0],
            moved.focus()[1] - still.focus()[1],
            moved.focus()[2] - still.focus()[2],
        ];
        assert!(
            dz * sign > 0.0,
            "{what} moved the focus's z by {dz}; world up is -Z"
        );
        assert!(
            dx.abs() < 1e-3 && dy.abs() < 1e-3,
            "{what} moved the focus horizontally by ({dx}, {dy})"
        );
    }
}

/// **SHIFT, READ THROUGH EGUI, MAKES W TRAVEL THE BOOST MULTIPLE OF ITS
/// PLAIN DISTANCE, IN THE SAME DIRECTION.**
///
/// Fails on: `modifiers.shift` dropped or read as another modifier: the boosted
/// walk equals the plain one. Shift wired as a direction rather than a
/// multiplier: the direction changes.
#[test]
fn shift_read_through_egui_boosts_the_walk() {
    let still = steer_frames(&[vec![]], false);
    let plain = steer_frames(&[vec![key(egui::Key::W)]], false);
    let boosted = steer_frames_holding(&[vec![key(egui::Key::W)]], false, egui::Modifiers::SHIFT);

    let plain_step = distance_between(plain.focus(), still.focus());
    let boosted_step = distance_between(boosted.focus(), still.focus());
    let multiplier = Tuning::default().fly_boost_multiplier;
    assert!(plain_step > 0.0, "W moved nothing");
    assert!(
        multiplier >= 1.5,
        "a boost of {multiplier} cannot be told from none"
    );
    assert!(
        (boosted_step / plain_step - multiplier).abs() < 1e-3,
        "Shift+W travelled {boosted_step}, W travelled {plain_step}; expected x{multiplier}"
    );
    for axis in 0..3 {
        let along_plain = (plain.focus()[axis] - still.focus()[axis]) * multiplier;
        let along_boost = boosted.focus()[axis] - still.focus()[axis];
        assert!(
            (along_plain - along_boost).abs() <= 1e-3 * boosted_step,
            "Shift changed the walk's direction on axis {axis}"
        );
    }
}

use super::{
    ClickGlide, GLIDE_DOLLY_FRACTION, GLIDE_SECONDS, Glide, OPENING_PITCH, OPENING_YAW, drag_for,
    frame_on, map_basis, pick_point, steer_orbit, viewport, wheel_notches,
};
use eden_render::controls::Orbit;

/// Fails on a key map with two axes transposed — `W` moving right, `Space`
/// moving forward — which compiles, runs, and is only visible by flying. The
/// `InputFrame` axes are `[right, up, forward]` and the obvious reading of
/// "WASD" is `[forward, left, back, right]`, so the two orders do not match and
/// a positional mistake is easy.
#[test]
fn each_movement_key_drives_its_own_axis() {
    use super::{MoveKeys, fly_from};
    let none = MoveKeys::default();
    assert_eq!(fly_from(none), [0.0, 0.0, 0.0]);
    assert!(!none.any());

    let held = |set: fn(&mut MoveKeys)| {
        let mut keys = MoveKeys::default();
        set(&mut keys);
        (fly_from(keys), keys.any())
    };
    assert_eq!(held(|k| k.forward = true), ([0.0, 0.0, 1.0], true));
    assert_eq!(held(|k| k.back = true), ([0.0, 0.0, -1.0], true));
    assert_eq!(held(|k| k.right = true), ([1.0, 0.0, 0.0], true));
    assert_eq!(held(|k| k.left = true), ([-1.0, 0.0, 0.0], true));
    assert_eq!(held(|k| k.up = true), ([0.0, 1.0, 0.0], true));
    assert_eq!(held(|k| k.down = true), ([0.0, -1.0, 0.0], true));

    // Opposed keys cancel; a diagonal is not normalised, deliberately.
    let both = MoveKeys {
        forward: true,
        back: true,
        ..MoveKeys::default()
    };
    assert_eq!(fly_from(both), [0.0, 0.0, 0.0]);
    let diagonal = MoveKeys {
        forward: true,
        right: true,
        ..MoveKeys::default()
    };
    assert_eq!(fly_from(diagonal), [1.0, 0.0, 1.0]);
}

/// Fails on a translation that moves the eye *away* from what the camera is
/// looking at — the sign error `eye_direction` invites, since it points focus
/// **toward eye** and forward is its negation. A wheel that flies backwards
/// reads as a preference rather than a defect. It also catches a translation
/// that changes the arm length, which would make the wheel a dolly again and
/// reintroduce the asymptote.
#[test]
fn the_wheel_translates_toward_what_the_camera_faces_and_keeps_the_arm() {
    use super::{frame_on, translate_along_view};
    let orbit = frame_on([0.0, 0.0, 0.0], [1000.0, 1000.0, 100.0]).expect("frames");
    let before = orbit.focus();
    let eye_before = orbit.eye();
    let moved = translate_along_view(&orbit, 1.0).expect("translates");

    // The angles AND THE ARM are invariant: the wheel is a dolly, so it
    // moves the whole camera and never closes the eye onto the focus.
    // **An arm that shrank here is the asymptote this test's docstring
    // warns about** -- the eye would approach a point it cannot pass.
    assert_eq!(moved.yaw(), orbit.yaw());
    assert_eq!(moved.pitch(), orbit.pitch());
    assert_eq!(
        moved.distance(),
        orbit.distance(),
        "the wheel changed the arm, so it is zooming rather than dollying"
    );
    // A hard spin is still a valid pose, and still leaves the arm alone --
    // there is no arithmetic here that a large `notches` can drive negative.
    let hard = translate_along_view(&orbit, 50.0).expect("a hard spin still poses");
    assert_eq!(
        hard.distance(),
        orbit.distance(),
        "a hard spin changed the arm"
    );
    // **And it travels 50x as far**: the step is linear in the notch count,
    // which is what says "dolly" and not merely "the arm is untouched".
    let one = translate_along_view(&orbit, 1.0).expect("translates");
    let step_one = distance_between(one.focus(), before);
    let step_fifty = distance_between(hard.focus(), before);
    assert!(
        (step_fifty - step_one * 50.0).abs() < step_one * 0.01,
        "50 notches moved {step_fifty} where 50 single notches move              {}: the step is not linear in the notch count",
        step_one * 50.0
    );

    // The focus moved AWAY from the eye, which is the direction the camera
    // faces: its distance to the old eye grew.
    let was = distance_between(before, eye_before);
    let now = distance_between(moved.focus(), eye_before);
    assert!(now > was, "the wheel flew backwards: {was} -> {now}");

    // ...and a negative notch is the exact opposite.
    let back = translate_along_view(&orbit, -1.0).expect("translates");
    assert!(distance_between(back.focus(), eye_before) < was);

    // Zero notches is exactly a no-op, so a quiet frame cannot drift --
    // in the arm as well as the focus.
    let still = translate_along_view(&orbit, 0.0).expect("translates");
    assert_eq!(still.focus(), before);
    assert_eq!(still.distance(), orbit.distance());
}

/// Euclidean distance, for the test above.
fn distance_between(a: [f32; 3], b: [f32; 3]) -> f32 {
    let mut sum = 0.0_f32;
    for axis in 0..3 {
        let d = a[axis] - b[axis];
        sum += d * d;
    }
    sum.sqrt()
}

/// Fails on a wheel that zooms the wrong way. egui reports how to move the
/// *content* — positive `y` moves it down, the gesture for pushing the view
/// away — while `InputFrame::wheel_notches` is documented *"positive zooms
/// in"*. The two conventions are opposite, and a missing negation reads as a
/// preference rather than a defect, so nobody files it. It also catches a
/// `Point` backend measured in lines, which on a trackpad would dolly fifty
/// times too far.
#[test]
fn the_wheel_zooms_in_when_egui_says_the_content_moved_up() {
    let wheel = |unit, y: f32| egui::Event::MouseWheel {
        unit,
        delta: egui::vec2(0.0, y),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Unknown,
    };

    // Content moved DOWN is a push away: zoom OUT, so notches negative.
    let out = wheel_notches(&[wheel(egui::MouseWheelUnit::Line, 1.0)]);
    assert!(
        out < 0.0,
        "a downward content move must zoom out, got {out}"
    );
    let into = wheel_notches(&[wheel(egui::MouseWheelUnit::Line, -1.0)]);
    assert!(
        into > 0.0,
        "an upward content move must zoom in, got {into}"
    );
    assert!(
        (out + into).abs() < f32::EPSILON,
        "the wheel is not symmetric"
    );

    // A line is one notch; a point is a fiftieth of one.
    assert!(
        (into - 1.0).abs() < f32::EPSILON,
        "one line is not one notch"
    );
    let points = wheel_notches(&[wheel(egui::MouseWheelUnit::Point, -50.0)]);
    assert!(
        (points - 1.0).abs() < 1e-6,
        "fifty points is not one notch, got {points}"
    );

    // Several events in one frame accumulate; anything else is ignored.
    let summed = wheel_notches(&[
        wheel(egui::MouseWheelUnit::Line, -1.0),
        wheel(egui::MouseWheelUnit::Line, -2.0),
        egui::Event::PointerGone,
    ]);
    assert!((summed - 3.0).abs() < f32::EPSILON, "{summed}");
    assert_eq!(wheel_notches(&[]), 0.0, "a quiet frame must not move");
}

/// Fails on a button map where releasing the primary while the secondary is
/// still held switches the gesture mid-drag, or where no button held still
/// reports a drag — which would make the camera move on a bare mouse-over.
#[test]
fn the_button_map_prefers_look_and_needs_a_button() {
    assert_eq!(drag_for(false, false, false), Drag::None);
    // Secondary is LOOK and wins over everything held with it.
    for (primary, middle) in [(false, false), (true, false), (false, true), (true, true)] {
        assert_eq!(
            drag_for(primary, true, middle),
            Drag::Look,
            "secondary must win over ({primary}, {middle})"
        );
    }
    // Middle is orbit, and beats primary when both are held.
    assert_eq!(drag_for(false, false, true), Drag::Orbit);
    assert_eq!(drag_for(true, false, true), Drag::Orbit);
    // Primary alone is PAN.
    assert_eq!(drag_for(true, false, false), Drag::Pan);
}

/// Fails on an opening yaw that puts the eye north of the map, drawing every
/// map upside down against the game's own atlas; an opening pitch below the
/// ground; and — the one this exists for — a pitch at `PITCH_LIMIT`, whose
/// symptom is a viewer that spins with nothing touching it.
#[test]
fn a_map_opens_south_of_itself_above_the_ground_and_clear_of_the_limit() {
    // The two pitch bounds are `const` assertions beside the constant, so
    // they fail the BUILD rather than this test -- clippy names a runtime
    // assertion over two constants as having a constant value, and it is
    // right. What is left here is the part that needs a real orbit: where
    // the eye actually ends up.
    let orbit = eden_render::controls::Orbit::new(
        map_basis().expect("the map basis is well formed"),
        [0.0, 0.0, 0.0],
        OPENING_YAW,
        OPENING_PITCH,
        1000.0,
    )
    .expect("the opening pose is valid");
    let eye = orbit.eye();
    // North is +y, so an eye SOUTH of the focus has a negative y.
    assert!(eye[1] < 0.0, "the eye opens north of the map: {eye:?}");
    // World up is -z, so an eye ABOVE the focus has a negative z.
    assert!(eye[2] < 0.0, "the eye opens below the map: {eye:?}");
}

/// Fails on a framing that inherits a distance rather than deriving one, and a
/// basis built from parallel vectors. A map framed at another map's distance
/// opens inside its own ground, which reads as a decode fault rather than a
/// camera one.
#[test]
fn framing_derives_a_distance_from_the_box_rather_than_inheriting_one() {
    let small = frame_on([0.0, 0.0, 0.0], [100.0, 100.0, 10.0]).expect("small frames");
    let large = frame_on([0.0, 0.0, 0.0], [10_000.0, 10_000.0, 100.0]).expect("large frames");
    assert!(small.distance() > 0.0);
    assert!(
        large.distance() > small.distance() * 10.0,
        "a box 100x larger framed at {} vs {}",
        large.distance(),
        small.distance()
    );
    // An empty box has no centre and no radius: refused, not framed at
    // zero, because a zero distance puts the eye exactly on the focus.
    assert!(frame_on([0.0; 3], [0.0; 3]).is_err());
}

/// The opening framing the glide tests start from.
fn opening() -> Orbit {
    frame_on([-1000.0, -1000.0, -200.0], [1000.0, 1000.0, 200.0]).expect("a framing")
}

/// **A GLIDE ENDS EXACTLY ON ITS TARGET, WHATEVER THE FRAME RATE, AND
/// NEVER OVERSHOOTS.**
///
/// Fails on a per-step `lerp(current, target, k)` (never arrives, and ends in a
/// different place at 30 and 144 fps); an easing that overshoots; a glide that
/// never ends (`is_busy` would pin the window awake); yaw or pitch moved (the
/// point would not end centred).
#[test]
#[allow(clippy::cast_precision_loss, reason = "a frame count of a few dozen")]
fn a_glide_ends_on_its_target_at_any_frame_rate() {
    let start = opening();
    let point = [300.0, -200.0, 50.0];
    let run = |fps: f32| {
        let mut glide = ClickGlide {
            awaiting: None,
            glide: Some(Glide::toward(&start, point)),
        };
        let mut last = start;
        let mut gaps = Vec::new();
        while let Some(pose) = glide.advance(1.0 / fps) {
            gaps.push(max_axis_gap(pose.focus(), point));
            last = pose;
        }
        assert!(!glide.is_busy(), "the glide ended itself");
        // ...and on time: GLIDE_SECONDS of frames, not "eventually".
        let frames = gaps.len() as f32;
        assert!(
            (frames - GLIDE_SECONDS * fps).abs() <= 1.5,
            "{frames} frames at {fps} fps for a {GLIDE_SECONDS} s glide"
        );
        (last, gaps)
    };
    let (slow, slow_gaps) = run(30.0);
    let (fast, fast_gaps) = run(144.0);
    for end in [slow, fast] {
        assert!(max_axis_gap(end.focus(), point) < 1e-3, "ends on the point");
        assert_eq!(end.yaw(), start.yaw());
        assert_eq!(end.pitch(), start.pitch());
    }
    assert!((slow.distance() - fast.distance()).abs() < 1e-3);
    for gaps in [slow_gaps, fast_gaps] {
        assert!(
            gaps.windows(2).all(|w| w[1] <= w[0] + 1e-3),
            "the focus only approaches: {gaps:?}"
        );
    }
    // Half the eye's reach to the point, within the viewer's bounds.
    let reach = (0..3)
        .map(|i| (point[i] - start.eye()[i]).powi(2))
        .sum::<f32>()
        .sqrt();
    assert!((slow.distance() - reach * GLIDE_DOLLY_FRACTION).abs() < 1e-2);
}

/// **A DEPTH SAMPLE BECOMES THE POINT THE DRAWING POSE SAW; THE SKY IS
/// NOTHING; WATER IN FRONT OF THE BED WINS.**
///
/// Fails on: Unprojecting through the current pose instead of the one that drew
/// the frame; treating a cleared depth as the far plane (a glide 48,000 units
/// out); ignoring water (a click on the sea glides to the seabed); taking water
/// that lies BEHIND the hit.
#[test]
fn a_depth_sample_is_the_point_the_drawing_pose_saw() {
    let pose = opening();
    let extent = [800, 600];
    let [near, far] = eden_render::camera::CLIENT_NEAR_FAR;
    let cam = pose
        .camera(&viewport(extent).expect("a viewport"), near, far)
        .expect("a camera");
    // Project the focus: it lands at the centre, at some depth.
    let f = pose.focus();
    let clip = cam.view_projection().mul_vec4([f[0], f[1], f[2], 1.0]);
    let depth = clip[2] / clip[3];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let pixel = [
        (f32::midpoint(clip[0] / clip[3], 1.0) * 800.0) as u32,
        (f32::midpoint(clip[1] / clip[3], 1.0) * 600.0) as u32,
    ];
    let hit = pick_point(&pose, pixel, extent, depth, None).expect("the focus is drawn");
    assert!(max_axis_gap(hit, f) < 5.0, "{hit:?} is the focus {f:?}");

    assert_eq!(pick_point(&pose, pixel, extent, 1.0, None), None, "sky");

    // Water between the eye and the hit: the surface wins. The eye is at
    // negative z (above), the focus at z 0, so a sea at z = -50 is crossed
    // first.
    let wet = pick_point(&pose, pixel, extent, depth, Some(-50.0)).expect("water");
    assert!((wet[2] - -50.0).abs() < 1e-3, "on the surface: {wet:?}");
    // A sea BELOW the hit (z = +50) is behind it: the hit stands.
    let dry = pick_point(&pose, pixel, extent, depth, Some(50.0)).expect("hit");
    assert!(max_axis_gap(dry, f) < 5.0);
    // Nothing drawn, but the ray goes down into the sea: the surface.
    let open_sea = pick_point(&pose, pixel, extent, 1.0, Some(50.0)).expect("sea");
    assert!((open_sea[2] - 50.0).abs() < 1e-3);

    // Delivered through the state machine, while the camera has MOVED
    // since the frame was drawn: the point is still the one the drawing
    // pose saw, and the glide starts from where the camera is now. A
    // sample for another pixel starts nothing.
    let moved = Orbit::new(
        pose.basis(),
        [f[0] + 700.0, f[1] - 300.0, f[2]],
        pose.yaw() + 0.3,
        pose.pitch(),
        pose.distance() * 0.5,
    )
    .expect("a moved pose");
    let mut glide = ClickGlide {
        awaiting: Some((pixel, (pose, super::FOV_Y), extent)),
        glide: None,
    };
    glide.on_depth([pixel[0] + 1, pixel[1]], extent, depth, None, &moved);
    assert!(glide.glide.is_none());
    glide.on_depth(pixel, extent, depth, None, &moved);
    assert!(glide.awaiting.is_none());
    let running = glide.glide.expect("a glide started");
    assert!(
        max_axis_gap(running.to_focus, f) < 5.0,
        "the target {:?} is what the DRAWING pose saw, {f:?}",
        running.to_focus
    );
    assert_eq!(running.from.focus(), moved.focus(), "it starts from now");
}

/// Runs frames through a real `Context`, the viewer's response and
/// [`ClickGlide::on_input`], at `ppp` pixels per point. Returns the pixels
/// requested and whether any frame steered.
fn click_frames(frames: &[Vec<egui::Event>], ppp: f32) -> (Vec<[u32; 2]>, bool) {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let mut orbit = opening();
    let viewport = viewport([800, 600]).expect("a viewport");
    let mut glide = ClickGlide::default();
    let mut requested = Vec::new();
    let mut steered_any = false;
    let mut t = 0.0;
    for events in frames {
        t += 0.05;
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            events: events.clone(),
            time: Some(t),
            ..Default::default()
        };
        if let Some(v) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
            v.native_pixels_per_point = Some(ppp);
        }
        let mut output = ctx.run_ui(input, |ui| {
            let response = ui.allocate_response(ui.available_size(), egui::Sense::click_and_drag());
            let moved = steer_orbit(ui.ctx(), &response, &orbit, &viewport, &Tuning::default());
            steered_any |= moved.is_some();
            if let Some(moved) = moved {
                orbit = moved;
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let extent = [(800.0 * ppp) as u32, (600.0 * ppp) as u32];
            if let Some(pixel) = glide.on_input(
                ui.ctx(),
                &response,
                (&orbit, super::FOV_Y),
                extent,
                moved.is_some(),
            ) {
                requested.push(pixel);
            }
        });
        output.textures_delta.clear();
    }
    (requested, steered_any)
}

fn left(pressed: bool, at: egui::Pos2) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

/// **A DOUBLE-CLICK ASKS FOR THE PIXEL UNDER IT; A CLICK OR A DRAG DOES
/// NOT, AND THE DRAG STILL PANS.**
///
/// Fails on reading `clicked` instead of `double_clicked` (a single click
/// glides); reading any button (a right double-click, the look button, glides);
/// a point-space pixel on a scaled display (the pick lands at half the position
/// on a 2x screen); the double-click stealing the LMB pan.
#[test]
fn a_double_click_asks_for_its_pixel_and_a_drag_still_pans() {
    let at = egui::pos2(123.0, 45.0);
    let hover = egui::Event::PointerMoved(at);
    let double = [
        vec![hover.clone()],
        vec![left(true, at)],
        vec![left(false, at)],
        vec![left(true, at)],
        vec![left(false, at)],
        vec![],
    ];
    let (pixels_1x, steered) = click_frames(&double, 1.0);
    assert_eq!(pixels_1x, vec![[123, 45]]);
    assert!(!steered, "a double-click is not a pan");
    let (pixels_2x, _) = click_frames(&double, 2.0);
    assert_eq!(
        pixels_2x,
        vec![[246, 90]],
        "physical pixels on a 2x display"
    );

    let single = [
        vec![hover.clone()],
        vec![left(true, at)],
        vec![left(false, at)],
        vec![],
    ];
    assert!(
        click_frames(&single, 1.0).0.is_empty(),
        "one click is not a glide"
    );

    let drag = [
        vec![hover],
        vec![left(true, at)],
        vec![egui::Event::PointerMoved(at + egui::vec2(80.0, 30.0))],
        vec![left(false, at + egui::vec2(80.0, 30.0))],
    ];
    let (dragged, panned) = click_frames(&drag, 1.0);
    assert_eq!(dragged, <[[u32; 2]; 0]>::default());
    assert!(panned, "a left drag still pans");
}

/// **The look and the orbit turn by the summed raw motion only**: never by
/// the accelerated cursor delta, not even on a frame without raw motion;
/// the pan keeps the cursor.
///
/// Fails on reading the cursor delta for the look (row 1 turns by 0 at the
/// edge); a cursor fallback (row 2 turns by 5); the orbit on the cursor (row 3
/// moves by 5); summing raw motion into pan (row 4 moves by 40); forgetting the
/// `pixels_per_point` scale (row 1 at 2x turns by 40, not 20).
#[test]
fn the_look_and_orbit_read_raw_motion_only() {
    use eden_render::controls::Drag;
    let raw = [
        egui::Event::MouseMoved(egui::vec2(30.0, 0.0)),
        egui::Event::MouseMoved(egui::vec2(10.0, -4.0)),
    ];
    let at_edge = egui::Vec2::ZERO;
    assert_eq!(
        super::gesture_delta(Drag::Look, at_edge, &raw, 2.0),
        egui::vec2(20.0, -2.0),
        "captured at the screen edge: raw motion, in points"
    );
    assert_eq!(
        super::gesture_delta(Drag::Look, egui::vec2(5.0, 1.0), &[], 1.0),
        egui::Vec2::ZERO,
        "no raw motion: no turn, no cursor fallback"
    );
    assert_eq!(
        super::gesture_delta(Drag::Orbit, egui::vec2(5.0, 1.0), &raw, 1.0),
        egui::vec2(40.0, -4.0),
        "the orbit reads raw motion too"
    );
    assert_eq!(
        super::gesture_delta(Drag::Pan, egui::vec2(5.0, 1.0), &raw, 1.0),
        egui::vec2(5.0, 1.0),
        "pan keeps the cursor delta"
    );
}
