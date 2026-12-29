//! Click-to-move: retail sends every click, and a left hold moves.
//!
//! The client's click is the press (the left button going down on the game view),
//! not egui's click, a press and a release that did not move. And
//! the left button held from a press steers the walk toward the pointer
//! (`eden_client::walk`'s click-hold steering).

use eden_client::walk::WalkSend;
use eden_pathing::MapPoint;

use super::Live;
use super::env_sets::parse_kinds;
use super::input::{CameraInput, queue_walk_clicks};

/// The window, points (one pixel per point).
const SCREEN: egui::Vec2 = egui::vec2(800.0, 600.0);

fn press(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// One frame of the map view's egui pass: the map is the whole window, as
/// `MapView::frame` allocates it, with an egui window over `(10..210,
/// 10..110)`; the map's response.
fn frame(ctx: &egui::Context, events: Vec<egui::Event>) -> egui::Response {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
        events,
        ..egui::RawInput::default()
    };
    let mut map = None;
    let mut output = ctx.run_ui(input, |ui| {
        egui::Window::new("over the map")
            .fixed_pos(egui::pos2(10.0, 10.0))
            .fixed_size(egui::vec2(200.0, 100.0))
            .show(ui.ctx(), |ui| ui.label("panel"));
        map = Some(ui.allocate_response(ui.available_size(), egui::Sense::click_and_drag()));
    });
    output.textures_delta.clear();
    map.expect("the map is allocated")
}

/// Every left press on the map is a walk click at its own pixel: one that
/// moves before its release (egui's drag), and two in one frame; a press
/// on the egui window over the map is not.
///
/// Fails when the queue takes egui's `clicked()` at the pointer: one click of
/// the four.
#[test]
fn every_press_on_the_map_is_a_walk_click() {
    let ctx = egui::Context::default();
    let mut live = Live::default();
    let run = |events: Vec<egui::Event>, live: &mut Live| {
        let map = frame(&ctx, events);
        queue_walk_clicks(live, &map);
        live.mouse.frame(
            &ctx.input(|input| input.events.clone()),
            true,
            ctx.input(|input| input.pointer.any_down()),
        );
    };
    // Place the window first.
    run(Vec::new(), &mut live);
    run(Vec::new(), &mut live);
    let (a, b, c) = (
        egui::pos2(400.5, 300.5),
        egui::pos2(500.0, 200.0),
        egui::pos2(300.0, 450.0),
    );
    let dragged = a + egui::vec2(30.0, 0.0);
    run(
        vec![egui::Event::PointerMoved(a), press(a, true)],
        &mut live,
    );
    run(
        vec![egui::Event::PointerMoved(dragged), press(dragged, false)],
        &mut live,
    );
    run(
        vec![
            egui::Event::PointerMoved(b),
            press(b, true),
            press(b, false),
            egui::Event::PointerMoved(c),
            press(c, true),
            press(c, false),
        ],
        &mut live,
    );
    let over_window = egui::pos2(100.0, 60.0);
    run(
        vec![
            egui::Event::PointerMoved(over_window),
            press(over_window, true),
            press(over_window, false),
        ],
        &mut live,
    );
    // Far apart, so none is a double click.
    assert_eq!(
        live.clicks,
        [
            ([400, 300], false),
            ([500, 200], false),
            ([300, 450], false)
        ]
    );
}

/// The left button held from a press, through the viewer's frame: once
/// held past the steering's start the player walks toward the ground under
/// the pointer; the release stops it.
///
/// Fails when the press is not stamped (`mouse_down` skipped): no walk.
#[test]
fn holding_the_left_button_walks_toward_the_pointer() {
    const FRAME: f32 = 0.05;
    let player = parse_kinds("p100000").expect("parses");
    let mut set = eden_client::agent_model::synthetic::SyntheticAgents::around([0.0, 0.0], &player);
    set.step(FRAME);
    let id = set.local_player().expect("a player");
    let mut live = Live {
        synthetic: Some(set),
        ..Live::default()
    };
    let flat = |_: MapPoint| Some(0.0);
    let still = CameraInput::default();
    for _ in 0..10 {
        live.advance_frame(FRAME, still, None, &flat);
    }
    let start = {
        let set = live.synthetic.as_ref().expect("the set");
        set.snapshot(&flat).agent(id).expect("the player").point
    };
    let here = egui::pos2(400.0, 300.0);
    live.mouse.frame(&[press(here, true)], true, true);
    // `apply_clicks`' stamp: the press reached the walk.
    live.synthetic.as_mut().expect("the set").mouse_down();
    // The pick ran, no agent took it (`Live::step`).
    live.mouse.press_picked();
    live.pointer_ground = Some([start.x + 1000.0, start.y]);
    // Half a second held: not yet (the steering starts past 0.749 s).
    for _ in 0..10 {
        live.advance_frame(FRAME, still, None, &flat);
    }
    let walked = |live: &Live| {
        live.synthetic
            .as_ref()
            .expect("the set")
            .walk_sends()
            .iter()
            .any(|s| matches!(s, WalkSend::MoveDir(_)))
    };
    assert!(!walked(&live), "no steering before 0.75 s");
    for _ in 0..20 {
        live.advance_frame(FRAME, still, None, &flat);
    }
    let set = live.synthetic.as_ref().expect("the set");
    let moved = set.snapshot(&flat).agent(id).expect("the player").point;
    assert!(
        moved.x > start.x + 100.0,
        "walked east: {start:?} -> {moved:?}"
    );
    assert!(
        set.walk_sends()
            .iter()
            .any(|s| matches!(s, WalkSend::MoveDir(_))),
        "{:?}",
        set.walk_sends()
    );
    live.mouse.frame(&[press(here, false)], true, false);
    live.advance_frame(FRAME, still, None, &flat);
    let set = live.synthetic.as_ref().expect("the set");
    assert!(
        matches!(set.walk_sends().last(), Some(WalkSend::Stop(_))),
        "the release stops: {:?}",
        set.walk_sends()
    );
}

// The viewer's glue.

/// In one frame's events, a look pressed and released
/// before a left press leaves the left alone: it is a click.
///
/// Fails when releases are ignored while reading the frame: the click is lost.
#[test]
fn a_look_released_in_the_same_frame_leaves_the_left_press_a_click() {
    let at = egui::pos2(400.0, 300.0);
    let right = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let events = [right(true), right(false), press(at, true)];
    let clicks = super::MouseWalk::default().left_clicks(&events, |_| true);
    assert_eq!(clicks, [at]);
}

/// A press an agent took never reaches the walk,
/// so it stamps no press (holding it on an agent never walks); a walk pick
/// or a miss does.
///
/// Fails when every press is stamped: the agent's hold steers.
#[test]
fn only_a_press_no_agent_took_stamps_the_hold() {
    use eden_client::pick::{ClickOutcome, Order};
    const FRAME: f32 = 0.05;
    const HELD_FRAMES: usize = 30;
    let walks_after = |outcome: ClickOutcome| {
        let player = parse_kinds("p100000").expect("parses");
        let mut set =
            eden_client::agent_model::synthetic::SyntheticAgents::around([0.0, 0.0], &player);
        set.step(FRAME);
        super::input::stamp_press(Some(&mut set), outcome);
        set.set_pointer_ground(Some([1000.0, 0.0]));
        set.set_walk_keys(
            eden_client::walk::WalkKeys {
                mouse: eden_client::walk::MOUSE_WALK_LEFT,
                ..eden_client::walk::WalkKeys::default()
            },
            None,
        );
        for _ in 0..HELD_FRAMES {
            set.step(FRAME);
        }
        set.walk_sends()
            .iter()
            .any(|s| matches!(s, WalkSend::MoveDir(_)))
    };
    assert!(!walks_after(ClickOutcome::Agent(2)), "an agent's press");
    assert!(walks_after(ClickOutcome::Miss), "a miss stamps");
    let walk = ClickOutcome::Walk {
        dest: MapPoint::new(1000.0, 0.0, 0),
        order: Order::Send,
    };
    assert!(walks_after(walk), "a walk pick stamps");
}

/// A double click on a moving foe is the window system's: the second press
/// within half a second and two pixels of the first on each axis. A pointer
/// that follows the foe further than that makes two single clicks, each
/// its own pick and action, as the client gets them.
#[test]
fn a_double_click_is_the_second_press_within_the_rect() {
    let ctx = egui::Context::default();
    let mut live = Live::default();
    let run = |events: Vec<egui::Event>, live: &mut Live| {
        let map = frame(&ctx, events);
        queue_walk_clicks(live, &map);
        live.mouse.frame(
            &ctx.input(|input| input.events.clone()),
            true,
            ctx.input(|input| input.pointer.any_down()),
        );
    };
    run(Vec::new(), &mut live);
    run(Vec::new(), &mut live);
    let click = |at: egui::Pos2| {
        vec![
            egui::Event::PointerMoved(at),
            press(at, true),
            press(at, false),
        ]
    };
    let a = egui::pos2(400.0, 300.0);
    run(click(a), &mut live);
    run(click(a + egui::vec2(2.0, 2.0)), &mut live);
    run(click(egui::pos2(600.0, 300.0)), &mut live);
    run(click(egui::pos2(603.0, 300.0)), &mut live);
    let doubles: Vec<bool> = live.clicks.iter().map(|&(_, d)| d).collect();
    assert_eq!(doubles, [false, true, false, false]);
}

/// A press is cast through the camera of the frame it was made on: while
/// the camera turns with the player (a turn key, the mouse look) the frame
/// about to be drawn looks elsewhere, and a foe under the pointer on screen
/// lies off its ray. The first frame casts through its own.
///
/// Fails when `shown_click_view` returns this frame's camera: the press at the
/// foe's pixel casts 30 degrees off it.
#[test]
fn a_press_is_cast_through_the_camera_it_was_made_on() {
    use eden_client::pick::PickCamera;
    let window = [800, 600];
    // The camera at the origin looking along `dir`, the game's `-Z` up.
    let view = |dir: [f32; 2]| super::input::ClickView {
        camera: PickCamera {
            eye: [0.0, 0.0, -100.0],
            target: [dir[0] * 1000.0, dir[1] * 1000.0, -100.0],
            up: [0.0, 0.0, -1.0],
            fov_y_radians: 1.0,
            aspect: 800.0 / 600.0,
            far: 10_000.0,
        },
        window,
    };
    let (a, b) = (std::f32::consts::FRAC_PI_6.sin_cos(), (0.0, 1.0));
    let shown = view([0.0, 1.0]);
    let turned = view([a.0, a.1]);
    let mut live = Live::default();
    assert_eq!(live.shown_click_view(&shown), shown, "the first frame");
    let cast = live.shown_click_view(&turned);
    assert_eq!(cast, shown, "the camera the press was made on");
    // The foe drawn at the screen's centre, 1000 units ahead.
    let ndc = PickCamera::pixel_ndc([400, 300], window);
    let ray = cast.camera.ray(ndc).expect("a ray");
    let [x, y, _] = ray.dir;
    assert!(
        (x - b.0).abs() < 0.01 && (y - b.1).abs() < 0.01,
        "the ray runs at the foe: ({x}, {y})"
    );
    assert_eq!(
        live.shown_click_view(&shown),
        turned,
        "and on, frame by frame"
    );
}

/// A press tests a running foe where the frame on screen drew it: once a
/// frame was drawn the press does not move the agents on to this frame
/// first. Only a press before any frame (a scripted first-frame click)
/// syncs them.
///
/// Fails when `press_syncs_agents` is always true (the agents one frame ahead
/// of the picture).
#[test]
fn a_press_tests_the_agents_where_they_were_drawn() {
    use eden_client::pick::PickCamera;
    let view = super::input::ClickView {
        camera: PickCamera {
            eye: [0.0, 0.0, -100.0],
            target: [0.0, 1000.0, -100.0],
            up: [0.0, 0.0, -1.0],
            fov_y_radians: 1.0,
            aspect: 800.0 / 600.0,
            far: 10_000.0,
        },
        window: [800, 600],
    };
    let mut live = Live::default();
    assert!(live.press_syncs_agents(), "nothing drawn yet");
    live.shown_click_view(&view);
    assert!(!live.press_syncs_agents(), "a frame is on screen");
}

/// The pointer's ground is dropped with the left button up
/// (the next hold casts afresh); with it held, `pointer_frame` goes on to
/// cast and the ground stands until it does.
///
/// Fails when the ground is kept after the release.
#[test]
fn the_pointer_ground_is_dropped_on_release() {
    let at = egui::pos2(10.0, 20.0);
    let mut live = Live {
        pointer_ground: Some([1.0, 2.0]),
        ..Live::default()
    };
    live.mouse.frame(&[press(at, true)], true, true);
    // The press counts for the walk once its pick ran (no
    // agent took it), as `apply_clicks` marks it.
    live.mouse.press_picked();
    assert!(!live.pointer_released(), "held: cast on");
    assert_eq!(live.pointer_ground, Some([1.0, 2.0]));
    live.mouse.frame(&[press(at, false)], true, false);
    assert!(live.pointer_released());
    assert_eq!(live.pointer_ground, None, "released: dropped");
}
