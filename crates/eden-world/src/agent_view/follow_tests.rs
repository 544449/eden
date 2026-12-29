//! The follow camera's ground through the viewer's frame:
//! `Live::advance_frame` with the map's pick hands its heightfield to the
//! rig (`follow_frame` → `MapPick::camera_ground` → `advance_on`).

use eden_client::agent_model::synthetic::SyntheticAgents;
use eden_client::pick::MapPick;
use eden_client::world::NoGround;
use eden_pathing::MapPoint;

use super::Live;
use super::env_sets::parse_kinds;
use super::input::{CameraInput, TouchInput};

/// The frame, seconds.
const FRAME: f32 = 0.05;
/// A 21 × 21-vertex map, 96-unit cells.
const SIDE: u32 = 21;
const RECT: [f32; 4] = [0.0, 0.0, 1920.0, 1920.0];
/// The cell size.
const CELL: f32 = 96.0;
/// The plateau's height (game `−Z` up) and how far behind the player it
/// starts.
const PLATEAU_Z: f32 = -300.0;
const PLATEAU_BEHIND: f32 = 288.0;
/// At least this far above the plateau counts as kept out of it (the
/// clearance is ~50; the slope step and the ease leave it a little lower).
const CLEAR: f32 = 25.0;

/// The player stands on flat ground facing east; from 288 behind it (west),
/// the map is a 300-high plateau. Followed with the map's pick, the eye is
/// kept about 50 above the plateau, where alone it would be buried in it.
///
/// Fails when `follow_frame` passes no ground: the eye stays at ≈ −89, inside
/// the plateau.
#[test]
fn the_viewer_frame_keeps_the_eye_out_of_the_maps_terrain() {
    let player = parse_kinds("p100000").expect("parses");
    let mut set = SyntheticAgents::around([960.0, 960.0], &player);
    set.step(FRAME);
    let id = set.local_player().expect("a player");
    let home = set.snapshot(&NoGround).agent(id).expect("the player").point;
    let heights: Vec<f32> = (0..SIDE * SIDE)
        .map(|i| {
            #[allow(clippy::cast_precision_loss, reason = "a column below 21")]
            let x = (i % SIDE) as f32 * CELL;
            if x <= home.x - PLATEAU_BEHIND {
                PLATEAU_Z
            } else {
                0.0
            }
        })
        .collect();
    let pick = MapPick::new(RECT).with_terrain(heights, SIDE, SIDE, RECT, false);
    let mut live = Live {
        synthetic: Some(set),
        ..Live::default()
    };
    let flat = |_: MapPoint| Some(0.0);
    for _ in 0..200 {
        live.advance_frame(FRAME, CameraInput::default(), Some(&pick), &flat);
    }
    let (eye, _, _) = live.camera.as_mut().expect("following").get();
    assert!(
        eye[0] < home.x - PLATEAU_BEHIND,
        "the eye is over the plateau: {eye:?} (player {home:?})"
    );
    assert!(eye[2] < PLATEAU_Z - CLEAR, "out of it: {eye:?}");
}

/// The mobile stick walks the player while it is tilted, its double tap runs
/// on without it until it is pulled back, and a swipe turns the camera once.
///
/// Fails when `feed_walk` ignores the stick (it stands), or the frame does not
/// take the look (it turns on).
#[test]
fn the_mobile_stick_walks_and_a_swipe_looks() {
    let player = parse_kinds("p100000").expect("parses");
    let mut live = Live {
        synthetic: Some(SyntheticAgents::around([960.0, 960.0], &player)),
        ..Live::default()
    };
    let flat = |_: MapPoint| Some(0.0);
    let run = |live: &mut Live, touch: TouchInput| {
        live.touch(touch);
        let point = |live: &Live| {
            let set = live.synthetic.as_ref().expect("a set");
            let id = set.local_player().expect("a player");
            set.snapshot(&NoGround).agent(id).expect("the player").point
        };
        // A frame to start or stop, then half a second.
        live.advance_frame(FRAME, CameraInput::default(), None, &flat);
        let from = point(live);
        for _ in 0..10 {
            live.advance_frame(FRAME, CameraInput::default(), None, &flat);
        }
        let to = point(live);
        (to.x - from.x).hypot(to.y - from.y)
    };
    let none = TouchInput::default();
    let tilted = |walk| TouchInput { walk, ..none };
    run(&mut live, none);
    assert!(run(&mut live, none) < 1.0, "nobody touches");
    assert!(run(&mut live, tilted([0.0, 1.0])) > 50.0, "tilted");
    assert!(run(&mut live, none) < 1.0, "let go");
    let tap = TouchInput {
        autorun: true,
        ..none
    };
    assert!(run(&mut live, tap) > 50.0, "a double tap");
    assert!(run(&mut live, none) > 50.0, "runs on");
    let back = TouchInput {
        stop: true,
        ..tilted([0.0, -1.0])
    };
    run(&mut live, back);
    assert!(run(&mut live, none) < 1.0, "pulled back");

    let yaw = |live: &mut Live| {
        run(live, none);
        let (eye, look, _) = live.camera.as_mut().expect("following").get();
        (look[1] - eye[1]).atan2(look[0] - eye[0])
    };
    let before = yaw(&mut live);
    live.touch(TouchInput {
        look: [100.0, 0.0],
        ..none
    });
    let after = yaw(&mut live);
    assert!((after - before).abs() > 0.05, "{before} to {after}");
    let later = yaw(&mut live);
    assert!((later - after).abs() < 0.01, "{after} to {later}");
}
