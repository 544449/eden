use eden_client::keybinds::{GameKey, KeyBinds, KeyBindsFile, KeySlot, action};
use eden_client::walk::WalkKeys;

use super::env_sets::{parse_kinds, parse_pixel};
use super::input::{CameraInput, game_key};
use super::selection::Selection;
use super::{AgentKind, GameKeys, GhostId, Placement, ghost_agent_id};

/// Key codes the platform sends.
const KEY_W: u8 = 0x57;
const KEY_F: u8 = 0x46;
const CONTROL_LEFT: u8 = 0x01;
const SHIFT: u8 = 0x02;
const CAPS_LOCK: u8 = 0x05;

/// A synthetic table (the client's is read from its executable at
/// runtime): the walk on W/S/A/D/Q/E/R, as the client binds
/// it.
fn binds() -> KeyBinds {
    let mut binds = KeyBinds::unbound();
    for (code, walk) in [
        (KEY_W, action::MOVE_FORWARD),
        (0x53, action::MOVE_BACKWARD),
        (0x41, action::TURN_LEFT),
        (0x44, action::TURN_RIGHT),
        (0x51, action::STRAFE_LEFT),
        (0x45, action::STRAFE_RIGHT),
        (0x52, action::AUTORUN),
    ] {
        binds.set(KeySlot::new(code).expect("a slot"), walk.0);
    }
    binds
}

/// The walk's seven flags.
fn flags(k: WalkKeys) -> [bool; 7] {
    [
        k.forward,
        k.backward,
        k.turn_left,
        k.turn_right,
        k.strafe_left,
        k.strafe_right,
        k.autorun,
    ]
}

/// A first press (`pressed`) or a release of `ui_key`.
fn key(keys: &mut GameKeys, binds: &KeyBinds, ui_key: u8, pressed: bool) -> GameKey {
    game_key(keys, binds, ui_key, pressed, false, false)
}

/// Every walk action walks from the key the table binds it to (W is the
/// default forward); Ctrl+Shift+F is the free camera only when unlocked,
/// and then the walk stops.
#[test]
fn the_keyboard_walks_by_the_binds_and_the_free_camera_stops_it() {
    let binds = binds();
    // In `flags`' order.
    let walks = [
        action::MOVE_FORWARD,
        action::MOVE_BACKWARD,
        action::TURN_LEFT,
        action::TURN_RIGHT,
        action::STRAFE_LEFT,
        action::STRAFE_RIGHT,
        action::AUTORUN,
    ];
    for (flag, walk) in walks.into_iter().enumerate() {
        let mut bound = 0;
        for slot in binds.keys_for(walk) {
            let mut keys = GameKeys::default();
            let outcome = key(&mut keys, &binds, slot.code(), true);
            assert_eq!(outcome, GameKey::Walk, "{walk:?} {slot:?}");
            let set: Vec<usize> = flags(keys.walk_keys())
                .iter()
                .enumerate()
                .filter_map(|(i, &on)| on.then_some(i))
                .collect();
            assert_eq!(set, [flag], "{walk:?} {slot:?}");
            bound += 1;
        }
        assert!(bound > 0, "{walk:?} has a default key");
    }
    let mut keys = GameKeys::default();
    assert_eq!(key(&mut keys, &binds, KEY_W, true), GameKey::Walk);
    assert!(keys.walk_keys().forward);
    key(&mut keys, &binds, CONTROL_LEFT, true);
    key(&mut keys, &binds, SHIFT, true);
    assert_ne!(
        key(&mut keys, &binds, KEY_F, true),
        GameKey::DebugCamera(true),
        "locked"
    );
    key(&mut keys, &binds, KEY_F, false);
    let unlocked = game_key(&mut keys, &binds, KEY_F, true, false, true);
    assert_eq!(unlocked, GameKey::DebugCamera(true));
    assert_eq!(keys.walk_keys(), WalkKeys::default());
    let unmapped = eden_platform::keys::UNIDENTIFIED;
    assert_eq!(key(&mut keys, &binds, unmapped, true), GameKey::Unused);
    assert_eq!(key(&mut keys, &binds, u8::MAX, true), GameKey::Unused);
}

/// The view holds the keyboard for a local player only, and keeps it in
/// the free camera, whose raw keys come through it.
#[test]
fn the_keyboard_is_the_games_with_a_player_even_in_the_free_camera() {
    use eden_client::agent_model::synthetic::SyntheticAgents;
    let mut live = super::Live::default();
    assert!(!live.holds_keyboard(), "no set");
    let npcs = parse_kinds("270415").expect("parses");
    live.synthetic = Some(SyntheticAgents::around([0.0, 0.0], &npcs));
    assert!(!live.holds_keyboard(), "no player");
    let player = parse_kinds("270415,p100000").expect("parses");
    live.synthetic = Some(SyntheticAgents::around([0.0, 0.0], &player));
    assert!(live.holds_keyboard());
    live.keys.set_debug_camera(true);
    assert!(live.holds_keyboard(), "the free camera keeps the keyboard");
}

/// The free camera through the viewer: Ctrl+Shift+F turns the follow
/// camera into the debug camera, whose W flies the view.
///
/// Fails when `follow` never sets the debug mode: W walks instead.
#[test]
fn the_free_camera_is_the_clients_debug_camera() {
    use eden_client::agent_model::synthetic::SyntheticAgents;
    const FRAME: f32 = 0.05;
    const SETTLE_FRAMES: usize = 40;
    const FLY_FRAMES: usize = 20;
    let player = parse_kinds("p100000").expect("parses");
    let mut set = SyntheticAgents::around([0.0, 0.0], &player);
    set.step(FRAME);
    let mut live = super::Live {
        synthetic: Some(set),
        ..super::Live::default()
    };
    let drawn = eden_client::walk::camera::FollowTarget {
        position: [0.0, 0.0, -100.0],
        facing: [1.0, 0.0],
        height: 100.0,
        low: false,
        dead: false,
    };
    let still = super::input::CameraInput::default();
    for _ in 0..SETTLE_FRAMES {
        live.follow(FRAME, still, &drawn).expect("following");
    }
    let binds = binds();
    for code in [CONTROL_LEFT, SHIFT] {
        game_key(&mut live.keys, &binds, code, true, false, false);
    }
    let unlocked = true;
    let on = game_key(&mut live.keys, &binds, KEY_F, true, false, unlocked);
    assert_eq!(on, GameKey::DebugCamera(true));
    for code in [CONTROL_LEFT, SHIFT, KEY_F] {
        game_key(&mut live.keys, &binds, code, false, false, unlocked);
    }
    let (_, before) = live.follow(FRAME, still, &drawn).expect("the debug camera");
    let fly = game_key(&mut live.keys, &binds, KEY_W, true, false, unlocked);
    assert_eq!(fly, GameKey::Debug, "W is the debug camera's");
    let mut after = before;
    for _ in 0..FLY_FRAMES {
        (_, after) = live.follow(FRAME, still, &drawn).expect("flying");
    }
    assert!(after[0] > before[0], "flew east: {before:?} → {after:?}");
    assert_eq!(live.keys.walk_keys(), WalkKeys::default(), "no walk");
}

/// The walk starts along where the player faces. After
/// a click-to-move north (the player spawned facing east), W walks
/// north — not along the walk's last direction, nor a free camera's.
#[test]
fn the_keyboard_walk_starts_along_the_players_facing() {
    use eden_client::agent_model::synthetic::SyntheticAgents;
    use eden_client::walk::WalkSend;
    use eden_client::world::NoGround;
    use eden_pathing::MapPoint;
    /// The frame, seconds; frames to arrive 400 units away.
    const FRAME: f32 = 0.05;
    const ARRIVE_FRAMES: usize = 80;
    const NORTH: f32 = 400.0;
    /// How far off north the walk may point, as a fraction.
    const ACROSS: f32 = 1e-3;
    let player = parse_kinds("p100000").expect("parses");
    let mut set = SyntheticAgents::around([0.0, 0.0], &player);
    let id = set.local_player().expect("a player");
    set.step(FRAME);
    let home = set.snapshot(&NoGround).agent(id).expect("the player").point;
    let north = MapPoint::new(home.x, home.y + NORTH, home.plane);
    set.order_move(north).expect("an order");
    for _ in 0..ARRIVE_FRAMES {
        set.step(FRAME);
    }
    let mut live = super::Live {
        synthetic: Some(set),
        ..super::Live::default()
    };
    key(&mut live.keys, &binds(), KEY_W, true);
    live.feed_walk();
    let set = live.synthetic.as_mut().expect("the set");
    set.step(FRAME);
    let first = set.walk_sends().first().copied();
    let Some(WalkSend::MoveDir(order)) = first else {
        panic!("W sends a move: {first:?}");
    };
    let [dx, dy] = order.delta;
    assert!(dy > 0.0 && dx.abs() < dy * ACROSS, "{:?}", order.delta);
}

/// A `161` with a non-finite point makes no ghost, and the live
/// ghosts are bounded. Fails when everything is admitted.
#[test]
fn a_world_effect_needs_a_finite_point_and_room() {
    use super::effects::{MAX_WORLD_GHOSTS, world_effect_admits};
    assert!(world_effect_admits([10.0, -4.0], 0));
    assert!(!world_effect_admits([f32::NAN, 0.0], 0));
    assert!(!world_effect_admits([0.0, f32::INFINITY], 0));
    assert!(!world_effect_admits([1.0, 1.0], MAX_WORLD_GHOSTS));
    assert!(world_effect_admits([1.0, 1.0], MAX_WORLD_GHOSTS - 1));
}

/// A marker's observer camera begun from an eye 400 off its point.
fn observing_a_marker(auto: bool) -> (super::Live, View) {
    let live = super::Live {
        observer_marker: Some((POINT, 1)),
        observer_auto_on: auto,
        observing: true,
        ..super::Live::default()
    };
    (live, ([600.0, 2000.0, -100.0], POINT))
}

/// An eye and its look-at point.
type View = ([f32; 3], [f32; 3]);

/// The marker's camera point.
const POINT: [f32; 3] = [1000.0, 2000.0, -100.0];

/// `frames` frames of 1/60 s with `input` on each; the last view.
fn observe(live: &mut super::Live, view: View, input: CameraInput, frames: u32) -> View {
    (0..frames).fold(view, |view, _| {
        live.observer_frame(1.0 / 60.0, input, None, Some(view))
            .expect("an observer view")
    })
}

/// The heading of a view, and the length of its arm.
fn heading((eye, look): View) -> (f32, f32) {
    let v = [look[0] - eye[0], look[1] - eye[1], look[2] - eye[2]];
    (v[1].atan2(v[0]), v[0].hypot(v[1]).hypot(v[2]))
}

/// The observer's look, wheel and swipe reach its camera, with the auto
/// camera on and off: the view turns about its point and stays turned, a
/// notch in shortens the arm by 93.75.
///
/// Fails when `observer_frame` does not call `turn_camera`.
#[test]
fn the_observer_orbits_its_point_by_mouse_wheel_and_touch() {
    for auto in [false, true] {
        let (mut live, from) = observing_a_marker(auto);
        let still = CameraInput::default();
        let rest = observe(&mut live, from, still, 900);
        let (yaw, arm) = heading(rest);
        let drag = CameraInput {
            look: [-20.0, 0.0],
            ..still
        };
        let turned = observe(&mut live, rest, drag, 20);
        let turned = observe(&mut live, turned, still, 60);
        let (after, _) = heading(turned);
        let want = 400.0 * eden_client::walk::camera::LOOK_RAD_PER_UNIT;
        assert!((after - yaw - want).abs() < 0.01, "{auto}: {yaw} {after}");
        assert!(
            (turned.1[0] - POINT[0]).hypot(turned.1[1] - POINT[1]) < 1.0,
            "{auto}: the point stays, {:?}",
            turned.1
        );

        let out = CameraInput {
            wheel: -1.0,
            ..still
        };
        let zoomed = observe(&mut live, turned, out, 1);
        let zoomed = observe(&mut live, zoomed, still, 60);
        assert!((heading(zoomed).1 - arm - 93.75).abs() < 1.0, "{auto}");

        live.touch(super::input::TouchInput {
            look: [-100.0, 0.0],
            ..super::input::TouchInput::default()
        });
        let swiped = observe(&mut live, zoomed, still, 60);
        assert!(heading(swiped).0 > after + 0.1, "{auto}: a swipe");
    }
}

/// Observing, a free view under a hill comes up 50 over it and looks the same
/// way, up at the sky too; one that is clear stays, as does the map viewer's.
///
/// Fails when `observer_view` has no free-view lift.
#[test]
fn the_observers_free_view_stays_over_the_ground() {
    const RECT: [f32; 4] = [0.0, 0.0, 3072.0, 3072.0];
    const HILL: f32 = -400.0;
    let pick = super::MapPick::new(RECT).with_terrain(vec![HILL; 33 * 33], 33, 33, RECT, false);
    let (mut live, _) = observing_a_marker(false);
    live.observer_marker = None;
    let still = CameraInput::default();
    // Looking up at the sky from inside the hill (`-z` is up).
    let sky = ([600.0, 2000.0, -100.0], [700.0, 2000.0, -500.0]);
    let (eye, look) = live
        .observer_view(0.1, still, Some(&pick), Some(sky))
        .expect("lifted");
    assert_eq!(eye, [600.0, 2000.0, HILL - 50.0]);
    assert_eq!(look, [700.0, 2000.0, HILL - 450.0]);
    let clear = Some((eye, look));
    assert_eq!(live.observer_view(0.1, still, Some(&pick), clear), None);
    live.observing = false;
    assert_eq!(live.observer_view(0.1, still, Some(&pick), Some(sky)), None);
}

/// The follow camera through the viewer (no GPU, no model: the drawn
/// player is handed to `Live::follow` directly): it waits for the player
/// to be drawn, then stands behind it; a mouse look turns it, and W then
/// walks the way it looks (the camera's vector), not the way the player
/// faced.
///
/// Fails when `feed_walk` seeds from the facing even with a camera: the walk
/// goes east.
#[test]
fn the_walk_seeds_from_the_follow_camera() {
    use eden_client::agent_model::synthetic::SyntheticAgents;
    use eden_client::walk::WalkSend;
    /// The frame, seconds; frames for the camera to settle.
    const FRAME: f32 = 0.05;
    const SETTLE_FRAMES: usize = 100;
    /// A quarter turn counter-clockwise, in mouse units
    /// (the yaw step is `−dx · 0.0013962634`).
    const QUARTER_LEFT: f32 = -1_125.0;
    const ACROSS: f32 = 1e-2;
    let player = parse_kinds("p100000").expect("parses");
    let mut set = SyntheticAgents::around([0.0, 0.0], &player);
    set.step(FRAME);
    let mut live = super::Live {
        synthetic: Some(set),
        ..super::Live::default()
    };
    let still = super::input::CameraInput::default();
    assert!(
        live.follow_frame(FRAME, still, None).is_none(),
        "nothing drawn yet"
    );
    assert!(live.camera.is_none());
    // The drawn player, facing east.
    let drawn = eden_client::walk::camera::FollowTarget {
        position: [0.0, 0.0, -100.0],
        facing: [1.0, 0.0],
        height: 100.0,
        low: false,
        dead: false,
    };
    for _ in 0..SETTLE_FRAMES {
        live.follow(FRAME, still, &drawn).expect("following");
    }
    let look = super::input::CameraInput {
        look: [QUARTER_LEFT, 0.0],
        ..super::input::CameraInput::default()
    };
    live.follow(FRAME, look, &drawn);
    key(&mut live.keys, &binds(), KEY_W, true);
    live.feed_walk();
    let set = live.synthetic.as_mut().expect("the set");
    set.step(FRAME);
    let first = set.walk_sends().first().copied();
    let Some(WalkSend::MoveDir(order)) = first else {
        panic!("W sends a move: {first:?}");
    };
    let [dx, dy] = order.delta;
    assert!(dy > 0.0 && dx.abs() < dy * ACROSS, "{:?}", order.delta);
}

/// The client's order — the walk, the agents, then the camera
/// — so the camera aims at THIS frame's drawn player (smoothing off: the
/// look-at point is exactly over it). The walk turns the
/// camera's walking controller on.
///
/// Fails when the camera runs before the agents (it aims at last frame's
/// player) or the walking controller stays off. In the window (models on the
/// worker) the camera does not start on a player whose model is still loading,
/// so its first frame aims at the head it settles on. The trace: the old start
/// (the feet, then the head when the model comes) glides the look-at point up
/// by most of the player's height; started on the height, it holds from the
/// first frame.
///
/// Fails when `follow_target` gives height 0 while unplaced (the window follows
/// at once).
#[test]
fn the_window_camera_waits_for_the_players_model_and_starts_on_its_height() {
    use eden_client::agent_model::synthetic::SyntheticAgents;
    use eden_client::walk::camera::FollowTarget;
    use eden_pathing::MapPoint;
    const FRAME: f32 = 1.0 / 60.0;
    const HEIGHT: f32 = 88.0;
    let player = parse_kinds("p100000").expect("parses");
    let set = SyntheticAgents::around([0.0, 0.0], &player);
    let mut live = super::Live {
        synthetic: Some(set),
        ..super::Live::default()
    };
    live.loads.background = true;
    let flat = |_: MapPoint| Some(0.0);
    let still = super::input::CameraInput::default();
    assert!(
        live.advance_frame(FRAME, still, None, &flat).is_none(),
        "no camera while the player's model loads"
    );
    assert!(live.camera.is_none());

    // The trace, look-at z per frame: the old start against the new.
    let at = |height: f32| FollowTarget {
        position: [0.0, 0.0, 0.0],
        facing: [1.0, 0.0],
        height,
        low: false,
        dead: false,
    };
    let trace = |model_after: usize| {
        let mut live = super::Live {
            synthetic: Some(SyntheticAgents::around([0.0, 0.0], &player)),
            ..super::Live::default()
        };
        (0..120)
            .map(|frame| {
                let height = if frame < model_after { 0.0 } else { HEIGHT };
                let (_, look) = live.follow(FRAME, still, &at(height)).expect("following");
                look[2]
            })
            .collect::<Vec<f32>>()
    };
    let old = trace(12);
    let new = trace(0);
    println!("frame,old_look_z,new_look_z");
    for (i, (o, n)) in old.iter().zip(&new).enumerate() {
        println!("{i},{o},{n}");
    }
    let rise = |t: &[f32]| {
        t.iter().fold(f32::MIN, |m, &z| m.max(z)) - t.iter().fold(f32::MAX, |m, &z| m.min(z))
    };
    assert!(rise(&old) > 0.5 * HEIGHT, "the old start glides: {old:?}");
    assert!(
        rise(&new) < 1e-3,
        "started on the height, it holds: {new:?}"
    );
}

#[test]
fn the_camera_follows_this_frames_player_and_the_walks_mode() {
    use eden_client::agent_model::synthetic::SyntheticAgents;
    use eden_pathing::MapPoint;
    const FRAME: f32 = 0.05;
    const FRAMES: usize = 10;
    const FLAT: f32 = -100.0;
    let player = parse_kinds("p100000").expect("parses");
    let set = SyntheticAgents::around([0.0, 0.0], &player);
    let id = set.local_player().expect("a player").0;
    let mut live = super::Live {
        synthetic: Some(set),
        ..super::Live::default()
    };
    let flat = |_: MapPoint| Some(FLAT);
    let still = super::input::CameraInput::default();
    live.advance_frame(FRAME, still, None, &flat);
    live.camera
        .as_mut()
        .expect("the camera, once the player is drawn")
        .set_smoothing(false);
    key(&mut live.keys, &binds(), KEY_W, true);
    for _ in 0..FRAMES {
        let (_, look) = live
            .advance_frame(FRAME, still, None, &flat)
            .expect("following");
        let (frames, _) = live.prepared.as_ref().expect("this frame's");
        let drawn = frames.iter().find(|f| f.agent_id == id).expect("drawn");
        assert_eq!(
            [look[0], look[1]],
            [drawn.placement.position[0], drawn.placement.position[1]],
            "the look-at point is this frame's player"
        );
    }
    let camera = live.camera.as_ref().expect("the camera");
    assert!(camera.walking(), "the walk's controller");
}

/// The game's key codes for Q and E (the client binds them to strafe
/// left `0x91` and right `0x92`).
const KEY_Q: u8 = 0x51;
const KEY_E: u8 = 0x45;

/// Q and E from `binds` through the walk to the drawn copy: the key is a
/// walk key, the walk sends a sideways `CtoS 61` (type 7 left, 8 right),
/// and the drawn player moves sideways while
/// still facing east (move types 7/8 keep the facing).
fn q_and_e_strafe(binds: &KeyBinds) {
    use eden_client::agent_model::synthetic::SyntheticAgents;
    use eden_client::walk::WalkSend;
    use eden_client::world::control::{MOVE_LEFT, MOVE_RIGHT};
    use eden_client::world::{NoGround, Posture, movement_animation};
    /// The frame, seconds, and how many frames the key is held.
    const FRAME: f32 = 0.05;
    const HELD_FRAMES: usize = 20;
    /// How far off the sideways line the walk may stray, world units.
    const ACROSS: f32 = 0.5;
    /// The least sideways distance 20 frames of walking cover.
    const SIDEWAYS: f32 = 100.0;
    /// A run, units per second (the middle animation band).
    const RUN: f32 = 288.0;
    /// The table inverse square root's error on a unit vector.
    const TABLE_ROOT: f32 = 5e-3;
    // Facing east, left is north (+y), right is south.
    for (code, move_type, north) in [(KEY_Q, MOVE_LEFT, 1.0), (KEY_E, MOVE_RIGHT, -1.0)] {
        let player = parse_kinds("p100000").expect("parses");
        let mut set = SyntheticAgents::around([0.0, 0.0], &player);
        let id = set.local_player().expect("a player");
        set.step(FRAME);
        let start = set.snapshot(&NoGround).agent(id).expect("the player").point;
        assert_eq!(set.player_facing(), Some([1.0, 0.0]), "spawned facing east");
        let mut live = super::Live {
            synthetic: Some(set),
            ..super::Live::default()
        };
        let outcome = game_key(&mut live.keys, binds, code, true, false, false);
        assert_eq!(outcome, GameKey::Walk, "{code:#x} is a walk key");
        for _ in 0..HELD_FRAMES {
            live.feed_walk();
            let set = live.synthetic.as_mut().expect("the set");
            set.step(FRAME);
        }
        let set = live.synthetic.as_ref().expect("the set");
        let first = set.walk_sends().first().copied();
        let Some(WalkSend::MoveDir(order)) = first else {
            panic!("{code:#x} sends a move: {first:?}");
        };
        assert_eq!(order.move_type, move_type, "{code:#x}");
        let [dx, dy] = order.delta;
        assert!(
            dy * north > 0.0 && dx.abs() < ACROSS,
            "{code:#x}: {:?}",
            order.delta
        );
        let row = *set.snapshot(&NoGround).agent(id).expect("the player");
        // The drawn copy plays the sideways state, not the run ahead.
        let (east, side) = ([RUN, 0.0], [0.0, north * RUN]);
        let sideways = movement_animation(east, side, Posture::default());
        assert_eq!(row.movement_animation, sideways, "{code:#x}");
        assert_ne!(sideways, movement_animation(east, east, Posture::default()));
        let now = row.point;
        let (moved_x, moved_y) = (now.x - start.x, now.y - start.y);
        assert!(
            moved_y * north > SIDEWAYS && moved_x.abs() < ACROSS,
            "{code:#x}: moved ({moved_x}, {moved_y})"
        );
        // East up to the table inverse square root's error: the facing is the
        // walk vector turned back (`[y, -x]`), never re-normalised.
        let [fx, fy] = set.player_facing().expect("a facing");
        assert!(
            (fx - 1.0).abs() < TABLE_ROOT && fy.abs() < TABLE_ROOT,
            "{code:#x}: still east, ({fx}, {fy})"
        );
    }
}

/// Q and E strafe with the client's default binds.
#[test]
fn q_and_e_strafe_with_the_clients_default_binds() {
    q_and_e_strafe(&KeyBinds::defaults());
}

/// The local binds file lives in Eden's data directory, no
/// longer under the working directory's `target/`.
#[test]
fn the_local_binds_file_is_in_edens_data_directory() {
    let Some(path) = super::input::keybinds_path() else {
        println!("SKIPPED -- NOT A PASS: no data directory on this machine");
        return;
    };
    assert!(path.is_absolute(), "{}", path.display());
    assert_eq!(
        path.file_name().and_then(std::ffi::OsStr::to_str),
        Some(super::input::KEYBINDS_FILE)
    );
    assert!(
        !path.components().any(|c| c.as_os_str() == "target"),
        "{}",
        path.display()
    );
}

/// A binds file with one bad line is not saved over: otherwise the defaults
/// with the next rebind would replace every rebind.
///
/// Fails when the save does not ask `Held`.
#[test]
fn an_unreadable_binds_file_is_not_saved_over() {
    use super::input::{read_keybinds_at, save_keybinds_at};
    let path = std::env::temp_dir().join(format!("eden-keybinds-held-{}", std::process::id()));
    let one = KeyBindsFile::decode("eden-keybinds 1\n05 ad\n").expect("decodes");
    let mut held = eden_base::saved_file::Held::NONE;
    for bad in ["eden-keybinds 1\n05 ad\n05 ae\n", "eden-keybinds 1\nzz\n"] {
        std::fs::write(&path, bad).expect("write");
        assert!(read_keybinds_at(&path, &mut held).is_none());
        save_keybinds_at(&path, &mut held, &one);
        assert_eq!(std::fs::read_to_string(&path).expect("read"), bad);
    }
    std::fs::remove_file(&path).expect("remove");
    save_keybinds_at(&path, &mut held, &one);
    assert_eq!(read_keybinds_at(&path, &mut held), Some(one));
    let _ = std::fs::remove_file(&path);
}

/// The local binds file patches the defaults.
#[test]
fn a_local_binds_file_rebinds_the_walk() {
    let file = KeyBindsFile::decode("eden-keybinds 1\n05 ad\n").expect("decodes");
    let mut binds = KeyBinds::unbound();
    binds.apply_file(&file);
    let mut keys = GameKeys::default();
    assert_eq!(key(&mut keys, &binds, CAPS_LOCK, true), GameKey::Walk);
    assert!(keys.walk_keys().forward);
}

/// The overlay clock runs while an agent is selected and resets to `0`
/// once none is: the frame drops a selection whose agent is no longer
/// drawn (it despawned); another agent leaving changes nothing.
#[test]
fn the_ring_clock_runs_while_selected_and_resets_without_a_selection() {
    let mut selection = Selection::default();
    let all = |_: u32| true;
    selection.frame(0.25, all);
    assert_eq!(selection.clock.seconds(), 0.0, "no overlay: held at 0");
    selection.select(4);
    selection.frame(0.25, all);
    selection.frame(0.25, |id| id != 5);
    assert_eq!(selection.clock.seconds(), 0.5);
    assert_eq!(selection.agent, Some(4), "another agent left");
    selection.frame(0.25, |id| id != 4);
    assert_eq!(selection.agent, None, "the selected agent left");
    assert_eq!(selection.clock.seconds(), 0.0, "reset with no overlay");
}

/// The viewer's frame asks the drawn set: a selected agent that is not
/// drawn (here: nothing is) is dropped, and the clock stays at `0`.
#[test]
fn the_viewer_drops_a_selection_its_world_no_longer_draws() {
    let mut live = super::Live::default();
    live.selection.select(4);
    live.selection_frame(0.25);
    assert_eq!(live.selection.agent, None);
    assert_eq!(live.selection.clock.seconds(), 0.0);
}

/// The ring's radius is the pick cylinder's times the agent's scale, at
/// its feet, facing its way.
#[test]
fn the_ring_takes_the_agents_scale_position_and_facing() {
    let placement = Placement {
        position: [100.0, 200.0, -30.0],
        facing: [0.0, 1.0],
        scale: 2.0,
    };
    let ring = Selection::ring(&placement, 20.0);
    assert_eq!(ring.radius, 40.0);
    assert_eq!(ring.centre, [100.0, 200.0]);
    assert_eq!(ring.facing, placement.facing_unit());
}

/// `#` items land in their weapon kind's hand, the rest of
/// the entry parses as before, and what cannot be held is refused.
#[test]
fn a_players_held_items_land_in_their_hands() {
    use super::env_sets::parse_held;
    use eden_client::agent_model::wield::item_type::{SHIELD, SWORD};
    use eden_client::armory::PieceKind;
    use eden_client::inventory::ItemData;
    let text = format!("270415,p100000@658.5.1#{SWORD}.1234.3.7.20000006+{SHIELD}.99.0.0.0");
    let kinds = parse_kinds(&text).expect("the kinds parse without the held items");
    assert!(matches!(&kinds[1], AgentKind::Player { worn, .. } if worn.len() == 1));
    let held = parse_held(&text).expect("the held items parse");
    assert_eq!(held.len(), 2);
    assert!(held[0].is_none(), "an entry naming none");
    let slots = held[1].expect("the player's");
    assert_eq!(
        slots[0],
        Some(ItemData {
            file_id: 1234,
            item_type: SWORD,
            material: 3,
            color: 7,
            value: 0,
            flags: 0x2000_0006,
        })
    );
    assert_eq!(
        slots[1].map(|d| (d.file_id, d.item_type)),
        Some((99, SHIELD))
    );
    assert_eq!(parse_held("1").expect("the default set").len(), 0);
    assert!(
        parse_held(&format!("270415#{SWORD}.1.0.0.0")).is_err(),
        "an NPC"
    );
    let chest = PieceKind::Chest.item_type();
    assert!(
        parse_held(&format!("p1#{chest}.1.0.0.0")).is_err(),
        "armour"
    );
    assert!(
        parse_held(&format!("p1#{SWORD}.1.0.0")).is_err(),
        "too few fields"
    );
    assert!(
        parse_held(&format!("p1#{SWORD}.1.0.0.0.0")).is_err(),
        "too many"
    );
    // `EDEN_AGENTS_SCATTER`.
    assert_eq!(
        super::offline_set::parse_scatter("1500,37"),
        Ok((1500.0, 37))
    );
    assert_eq!(super::offline_set::parse_scatter(" 800 "), Ok((800.0, 1)));
    assert!(
        super::offline_set::parse_scatter("0,1").is_err(),
        "no radius"
    );
    assert!(super::offline_set::parse_scatter("x").is_err());
    assert!(super::offline_set::parse_scatter("9,y").is_err());
}

#[test]
fn a_click_pixel_parses_and_ghost_ids_stay_clear_of_the_agents() {
    assert_eq!(parse_pixel(" 640, 360 "), Ok([640, 360]));
    assert!(parse_pixel("640").is_err());
    assert!(parse_pixel("-1,2").is_err());
    assert_eq!(ghost_agent_id(GhostId(1)), 0xF000_0001);
    assert!(ghost_agent_id(GhostId(u32::MAX)) >= 0xF000_0000);
}

/// The pick camera and the picture agree on which pixel is which: the
/// pick ray through a pixel is `eden_render::camera::view_ray`'s.
#[test]
fn the_pick_ray_goes_where_the_picture_shows() {
    let (eye, target, up) = ([100.0, -900.0, -600.0], [0.0, 0.0, 0.0], [0.0, 0.0, -1.0]);
    let (w, h, fov) = (1280_u32, 720_u32, 0.9_f32);
    #[allow(clippy::cast_precision_loss, reason = "small integers")]
    let (wf, hf) = (w as f32, h as f32);
    let camera = eden_client::pick::PickCamera {
        eye,
        target,
        up,
        fov_y_radians: fov,
        aspect: wf / hf,
        far: eden_render::camera::CLIENT_Z_FAR,
    };
    let view = eden_render::camera::PickView {
        eye,
        target,
        up,
        fov_y_radians: fov,
        aspect: wf / hf,
        near: 1.0,
        far: 2.0,
    };
    for pixel in [[0, 0], [640, 360], [1279, 719], [100, 600]] {
        let ndc = eden_client::pick::PickCamera::pixel_ndc(pixel, [w, h]);
        let ray = camera.ray(ndc).expect("a ray");
        // The client's `u = px/W` is the pixel's left edge and
        // `v = 1 - (py + 1)/H` its bottom edge; `view_ray` takes centres.
        // The tolerance is the table inverse square root's (a few parts in a
        // thousand on a unit vector), which normalises the pick ray; the
        // pixel convention itself is pinned exactly by
        // `eden_compat::pick`'s `ndc_from_pixel` test.
        #[allow(clippy::cast_precision_loss, reason = "small integers")]
        let at = [pixel[0] as f32 - 0.5, pixel[1] as f32 + 0.5];
        let (_, want) = eden_render::camera::view_ray(&view, at, [wf, hf]).expect("a ray");
        for (got, want) in ray.dir.iter().zip(want) {
            assert!(
                (got - want).abs() < 5e-3,
                "{pixel:?}: {:?} vs {want:?}",
                ray.dir
            );
        }
    }
}

/// At night smoke and dust lose their colour, not their cover; flames (added
/// to what is behind them) and a tint keep theirs, and by day nothing changes.
///
/// Fails when every batch is dimmed.
#[test]
fn smoke_darkens_at_night_and_flames_do_not() {
    use eden_render::BlendFactor::{DestColour, InvSrcAlpha, One, SrcAlpha, Zero};
    use eden_render::scene::particles::{ParticleBatch, ParticleVertex, SlotClamp};
    let batch = |blend: Option<eden_render::Blend>| ParticleBatch {
        material: eden_render::StageMaterial {
            program: eden_render::StageProgram::LEGACY,
            textures: [None; eden_render::MAX_TSS_STAGES],
            tfactor: eden_render::StageMaterial::WHITE,
            uv_transforms: eden_render::StageMaterial::NO_UV_TRANSFORMS,
        },
        clamp: SlotClamp::WRAP,
        blend,
        depth_write: false,
        depth_test: true,
        alpha_test: None,
        band: eden_render::DrawBand::OPAQUE,
        sprites: Vec::new(),
        triangles: vec![ParticleVertex {
            position: [0.0; 3],
            colour: [200, 100, 50, 80],
            uv: [0.0; 2],
        }],
        under: None,
    };
    let of = |src, dst| Some(eden_render::Blend { src, dst });
    let all = || {
        vec![
            batch(None),
            batch(of(One, Zero)),
            batch(of(SrcAlpha, InvSrcAlpha)),
            batch(of(SrcAlpha, One)),
            batch(of(DestColour, Zero)),
        ]
    };
    let colours = |batches: &[ParticleBatch]| -> Vec<[u8; 4]> {
        batches
            .iter()
            .flat_map(|b| b.triangles.iter().map(|v| v.colour))
            .collect()
    };
    let (own, dark) = ([200, 100, 50, 80], [50, 25, 13, 80]);
    let mut night = all();
    super::dim_sprites(&mut night, 0.75);
    assert_eq!(colours(&night), [dark, dark, dark, own, own]);
    let mut day = all();
    super::dim_sprites(&mut day, 0.0);
    assert_eq!(colours(&day), [own; 5]);
}
