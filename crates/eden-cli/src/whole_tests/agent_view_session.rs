//! The session's world through the viewer's frame:
//! `Live::simulate` draws `ui_flow::session_world`'s agents through
//! `DrawnFacings`, and a new instance restarts the facings; its controlled
//! agent is the local player the camera follows and the walk moves.

#![allow(clippy::float_cmp, reason = "a spawn's facing is the exact pair")]

use eden_client::agent_model::AgentKind;
use eden_client::agent_model::facing::TURN_CCW_STATE;
use eden_client::session::flow::MapEntry;
use eden_client::world::{AgentId, AgentKind as Living, CharAnimation, Spawn, WorldEvent};
use eden_pathing::MapPoint;

use crate::agent_view::Live;
use crate::ui_flow::session_world::SessionWorld;

/// The frame, seconds.
const FRAME: f32 = 0.05;
/// The instance's map (any; the viewer does not read it).
const MAP: MapEntry = MapEntry {
    map_file_id: 214_476,
    spawn: [0.0, 0.0],
    plane: 0,
};
/// The NPC's agent id, tag and model file (invented).
const AGENT: u32 = 7;
const TAG: u32 = 0x2000_0007;
const MODEL_FILE: u32 = 0x1_0001;
/// Facing east, and a quarter turn counter-clockwise to north.
const EAST: [f32; 2] = [1.0, 0.0];
const NORTH: [f32; 2] = [0.0, 1.0];
/// `UpdateDirection`'s facing mode: along `direction`.
const ALONG: u32 = 1;
/// Where the NPC stands, its speeds and radius (any).
const AT: [f32; 2] = [10.0, 20.0];
const MAX_SPEED: f32 = 288.0;
const MOVE_SPEED: f32 = 1.0;
const RADIUS: f32 = 20.0;

fn spawn(direction: [f32; 2]) -> WorldEvent {
    let nowhere = MapPoint::new(f32::INFINITY, f32::INFINITY, 0);
    WorldEvent::Create(Spawn {
        agent: AgentId(AGENT),
        model_id: TAG,
        kind: Living::Living,
        flags: 0,
        point: MapPoint::new(AT[0], AT[1], 0),
        direction,
        facing: ALONG,
        max_speed: MAX_SPEED,
        move_speed: MOVE_SPEED,
        radius: RADIUS,
        team_token: 0,
        team_radius: 0.0,
        stop_movement: 0,
        stop_rotation: 0,
        time: 0,
        path_around_count: 0,
        velocity: [0.0, 0.0],
        target: nowhere,
        move_target: 0,
        segment: nowhere,
    })
}

/// A new instance holding the NPC, facing `direction`.
fn enter(world: &SessionWorld, direction: [f32; 2]) {
    world.enter(MAP);
    world
        .with_world(|w| {
            w.apply(WorldEvent::Connect { instance_ms: 0 })
                .expect("connect");
            w.apply(spawn(direction)).expect("spawn");
        })
        .expect("not poisoned");
}

/// One frame on flat ground: the drawn NPC's facing and state.
fn frame(live: &mut Live) -> ([f32; 2], Option<CharAnimation>) {
    let flat = |_: MapPoint| Some(0.0);
    live.simulate(FRAME, None, &flat);
    let (frames, _) = live.prepared.as_ref().expect("simulated");
    let [npc] = frames.as_slice() else {
        panic!("one drawn agent: {frames:?}");
    };
    (npc.placement.facing, npc.state)
}

fn session() -> (SessionWorld, Live) {
    let world = SessionWorld::default();
    world.insert_kinds([(
        TAG,
        AgentKind::Npc {
            model_file_id: MODEL_FILE,
        },
    )]);
    let mut live = Live::default();
    live.session = Some(world.clone());
    (world, live)
}

/// A session NPC told to face north eases toward it over frames, playing
/// the counter-clockwise turn state, like the synthetic set's agents.
///
/// Fails when the session branch skips `DrawnFacings::ease` (the NPC is drawn
/// facing north at once and plays no turn state).
#[test]
fn a_session_agent_eases_its_turn_and_plays_the_turn_state() {
    let (world, mut live) = session();
    enter(&world, EAST);
    assert_eq!(frame(&mut live), (EAST, None), "spawned facing east");
    world
        .with_world(|w| {
            w.apply(WorldEvent::UpdateDirection {
                agent: AgentId(AGENT),
                direction: NORTH,
                facing: ALONG,
            })
        })
        .expect("not poisoned")
        .expect("turned");
    let (facing, state) = frame(&mut live);
    assert!(
        facing[0] > 0.0 && facing[1] > 0.0 && facing[1] < NORTH[1],
        "part way from east to north: {facing:?}"
    );
    assert_eq!(state, Some(TURN_CCW_STATE));
}

/// The player's agent, its `89` tag and an appearance word (invented).
const PLAYER: u32 = 11;
const PLAYER_TAG: u32 = 0x3000_0001;
const APPEARANCE: u32 = 0x0010_0000;
/// The game's key code for W, bound to forward.
const KEY_W: u8 = 0x57;
/// [`FRAME`] in milliseconds.
const FRAME_MS: u32 = 50;

/// A session facing east with the player's agent spawned, not yet the
/// viewer's.
fn session_with_spawn() -> (SessionWorld, Live) {
    let (world, live) = session();
    world.insert_kinds([(
        PLAYER_TAG,
        AgentKind::Player {
            appearance: APPEARANCE,
            worn: Vec::new(),
        },
    )]);
    enter(&world, EAST);
    world
        .with_world(|w| {
            w.apply(WorldEvent::Create(Spawn {
                agent: AgentId(PLAYER),
                model_id: PLAYER_TAG,
                ..spawn_of(EAST)
            }))
        })
        .expect("not poisoned")
        .expect("the player spawned");
    (world, live)
}

/// [`session_with_spawn`] with the agent controlled and one frame run.
fn session_with_player() -> (SessionWorld, Live) {
    let (world, mut live) = session_with_spawn();
    world.set_controlled(PLAYER);
    live.simulate(FRAME, None, &|_: MapPoint| Some(0.0));
    (world, live)
}

/// Binds with `key` alone, to `action`.
fn one_key(key: u8, action: eden_client::keybinds::KeyAction) -> eden_client::keybinds::KeyBinds {
    use eden_client::keybinds::{KeyBinds, KeySlot};
    let mut binds = KeyBinds::unbound();
    binds.set(KeySlot::new(key).expect("a slot"), action.0);
    binds
}

/// `count` frames of the viewer, each with the worker's (`WorldFeed::frame`:
/// the drawn copies advance).
fn frames(world: &SessionWorld, live: &mut Live, count: u32) {
    let still = crate::agent_view::input::CameraInput::default();
    for _ in 0..count {
        live.advance_frame(FRAME, still, None, &|_: MapPoint| Some(0.0));
        world
            .with_world(|w| w.advance_view(FRAME_MS))
            .expect("not poisoned")
            .expect("advanced");
    }
}

/// Whether a walk (`CtoS 61`) was queued for the link since the last look.
fn sent_a_walk(world: &SessionWorld) -> bool {
    use eden_client::session::flow::MoveCommand;
    world
        .take_moves()
        .iter()
        .any(|order| matches!(order, MoveCommand::Dir(_)))
}

/// Offline: the session's controlled agent (`34
/// Reporter`, `SessionWorld::set_controlled`) is the viewer's local player.
/// Before the `34` nothing is followed; after it the follow camera looks at
/// the drawn player, and W walks it — the drawn copy moves on the world's
/// prediction and a `CtoS 61` is queued for the link (the worker sends it).
///
/// Fails when `player_id` reads the synthetic set only (no camera, no move).
#[test]
fn the_controlled_agent_is_followed_and_walks_through_the_link() {
    use eden_client::keybinds::action;
    use eden_client::session::flow::MoveCommand;
    let flat = |_: MapPoint| Some(0.0);
    let still = crate::agent_view::input::CameraInput::default();
    let (world, mut live) = session_with_spawn();
    live.simulate(FRAME, None, &flat);
    assert!(!live.has_player(), "no 34 Reporter: no local player");
    assert!(live.follow_frame(FRAME, still, None).is_none());

    world.set_controlled(PLAYER);
    live.simulate(FRAME, None, &flat);
    assert_eq!(live.player_id(), Some(PLAYER));
    let (_, look) = live
        .follow_frame(FRAME, still, None)
        .expect("the camera follows the controlled agent");
    assert!(
        (look[0] - AT[0]).abs() < 1.0 && (look[1] - AT[1]).abs() < 1.0,
        "looks at the player: {look:?}"
    );

    let binds = one_key(KEY_W, action::MOVE_FORWARD);
    crate::agent_view::input::game_key(&mut live.keys, &binds, KEY_W, true, false, false);
    frames(&world, &mut live, 4);
    live.simulate(FRAME, None, &flat);
    let moves = world.take_moves();
    let Some(MoveCommand::Dir(order)) = moves.first() else {
        panic!("W queues a CtoS 61 for the link: {moves:?}");
    };
    assert_eq!(order.point.plane, 0);
    let drawn = live
        .follow_target()
        .expect("the controlled agent is drawn")
        .position;
    assert!(
        (drawn[0] - AT[0]).abs() + (drawn[1] - AT[1]).abs() > 1.0,
        "the drawn copy walks on the prediction: {drawn:?}"
    );
}

/// Smooth animation while moving: a
/// running agent, the worker passing every 31 ms and the viewer drawing
/// every 20 ms. Each drawn frame moves it by that frame's time and it plays
/// the run state on every one (the per-frame agent advance once per drawn frame,
/// `SessionWorld::viewer_frame`).
///
/// Fails when `simulate` skips `viewer_frame`: the worker's passes move the
/// agent, a frame between two finds it where the last one did, its animation
/// velocity zeroes and it drops to idle.
#[test]
fn a_running_agent_moves_and_runs_on_every_drawn_frame() {
    /// The drawn frame and the worker's pass, ms.
    const FRAME_MS: u32 = 20;
    const WORKER_MS: u32 = 31;
    /// Straight ahead: the run at 288 u/s.
    const RUN: CharAnimation = 24;
    /// The server's `30 Advance` period, ms (any: it keeps the tracker's
    /// frame clock from trimming the drawn copies).
    const ADVANCE_MS: u32 = 100;
    /// Frames before the smoothed animation velocity reaches the run band.
    const SETTLE_FRAMES: u32 = 2;
    let (world, mut live) = session();
    world.enter(MAP);
    let far = MapPoint::new(AT[0] + 20_000.0, AT[1], 0);
    world
        .with_world(|w| {
            w.apply(WorldEvent::Connect { instance_ms: 0 })
                .expect("connect");
            w.apply(WorldEvent::Create(Spawn {
                stop_movement: 60_000,
                velocity: [MAX_SPEED, 0.0],
                target: far,
                segment: far,
                ..spawn_of(EAST)
            }))
            .expect("spawn");
        })
        .expect("not poisoned");
    let flat = |_: MapPoint| Some(0.0);
    let frame_s = 0.001 * f32::from(u16::try_from(FRAME_MS).expect("small"));
    let step = MAX_SPEED * frame_s;
    let (mut worker, mut server) = (0_u32, 0_u32);
    let mut last_x = None;
    for k in 1..=150_u32 {
        let now = k * FRAME_MS;
        while server + ADVANCE_MS <= now {
            server += ADVANCE_MS;
            world
                .with_world(|w| {
                    w.apply(WorldEvent::Advance {
                        delta_ms: ADVANCE_MS,
                    })
                })
                .expect("not poisoned")
                .expect("advanced");
        }
        while worker + WORKER_MS <= now {
            worker += WORKER_MS;
            world
                .worker_frame(WORKER_MS, None)
                .expect("not poisoned")
                .expect("the worker's pass");
        }
        live.simulate(frame_s, None, &flat);
        let (drawn, _) = live.prepared.as_ref().expect("simulated");
        let [npc] = drawn.as_slice() else {
            panic!("one drawn agent: {drawn:?}");
        };
        let x = npc.placement.position[0];
        if let Some(last) = last_x {
            let moved: f32 = x - last;
            assert!(
                (moved - step).abs() < 0.01,
                "frame {k}: moved {moved}, not one frame's {step}"
            );
            // The animation velocity starts at zero and keeps half of
            // itself a frame: the first moving frame is still the walk.
            if k > SETTLE_FRAMES {
                assert_eq!(npc.state, Some(RUN), "frame {k}: off the run state");
            }
        }
        last_x = Some(x);
    }
}

/// The NPC's spawn, facing `direction`, as a base for others.
fn spawn_of(direction: [f32; 2]) -> Spawn {
    match spawn(direction) {
        WorldEvent::Create(spawn) => spawn,
        _ => unreachable!("spawn builds a Create"),
    }
}

/// A new instance (a redirect) drops what was drawn for the old one: the
/// same agent id spawned facing north is drawn facing north at once.
///
/// Fails when the instance check is removed (the old instance's eased facing,
/// east, turns toward north instead).
#[test]
fn a_new_instance_restarts_the_facings() {
    let (world, mut live) = session();
    enter(&world, EAST);
    assert_eq!(frame(&mut live).0, EAST);
    enter(&world, NORTH);
    assert_eq!(frame(&mut live), (NORTH, None), "spawned facing north");
}

/// A detached view (the explorer view in a session) stops
/// the character once and then orders nothing: entering queues the client's
/// cancel alone, a walk key and a pushed stick queue no move for the link,
/// and the shell's last gate drops a target, an item use and a cast while
/// it lets the cancel and an inventory order through. Attached again, the
/// walk key walks through the link as before.
#[test]
#[allow(clippy::too_many_lines, reason = "one verdict list, order by order")]
fn a_detached_view_orders_nothing_until_it_is_attached_again() {
    use eden_client::game_order::GameOrder;
    use eden_client::inventory::ItemOrder;
    use eden_client::keybinds::action;
    use eden_client::skillbar::SkillbarCommand;

    use crate::map_view::detached::{refuses, refuses_skill};
    let (world, mut live) = session_with_player();
    assert_eq!(live.player_id(), Some(PLAYER));
    let binds = one_key(KEY_W, action::MOVE_FORWARD);
    let walk = |live: &mut Live, stick: [f32; 2]| -> bool {
        // As `on_key`: a walk key pressed lifts the hold on walking
        // (the detach's Cancel Action set it).
        if matches!(
            crate::agent_view::input::game_key(&mut live.keys, &binds, KEY_W, true, false, false),
            eden_client::keybinds::GameKey::Walk
        ) {
            live.walker_mut().on_walk_key_down();
        }
        live.pad_sticks[0] = stick;
        frames(&world, live, 4);
        crate::agent_view::input::game_key(&mut live.keys, &binds, KEY_W, false, false, false);
        live.pad_sticks[0] = [0.0; 2];
        sent_a_walk(&world)
    };

    live.set_detached(true);
    assert!(
        matches!(
            live.orders.as_slice(),
            [ItemOrder::Game(GameOrder::OrderCancel)]
        ),
        "entering queues the cancel alone: {:?}",
        live.orders
    );
    assert!(live.keys.debug_camera(), "the free camera is held on");
    let _stop = world.take_moves();
    assert!(
        !walk(&mut live, [0.0, 1.0]),
        "detached: no key or stick walks"
    );
    assert_eq!(live.orders.len(), 1, "and nothing else was queued");

    let target = ItemOrder::Game(GameOrder::AgentSelection {
        active: 5,
        secondary: 0,
    });
    let cast = SkillbarCommand::OrderSkill {
        skill: eden_client::skill::SkillId(1),
        copy: 0,
        target: AgentId(0),
        alert: false,
    };
    assert!(refuses(&target) && refuses(&ItemOrder::Use { item: 7 }) && refuses_skill(&cast));
    assert!(!refuses(&ItemOrder::Game(GameOrder::OrderCancel)));
    assert!(!refuses(&ItemOrder::Destroy { item: 7 }));
    // Travel passes; its map change ends the view.
    assert!(!refuses(&ItemOrder::Game(GameOrder::TravelMission {
        mission: 1,
        territory: 0,
        district: 0,
        language: 0,
        flag: 1,
    })));
    // Hero / party flags and hero priority pass.
    assert!(!refuses(&ItemOrder::Game(GameOrder::MoveToPointParty {
        x_bits: 0,
        y_bits: 0,
        plane: 0,
    })));
    // An interface order on the game path (a title) passes too.
    assert!(!refuses(&ItemOrder::Game(GameOrder::SetTitleNone)));

    live.set_detached(false);
    assert!(!live.keys.debug_camera(), "the follow camera is back");
    assert!(
        walk(&mut live, [0.0; 2]),
        "attached: W walks through the link"
    );
}

/// Autorun, then an order that takes the client control (the Interact key's
/// attack): losing control turns autorun off and holds walking, so the walk
/// queues no further move and the attack's approach is not run past.
///
/// Fails when `Live::drop_own_control` leaves autorun on (the world-side
/// removal alone).
#[test]
fn an_order_that_takes_the_client_control_stops_autorun() {
    use eden_client::keybinds::action;
    /// The game's key code for R, bound to autorun.
    const KEY_R: u8 = 0x52;
    let (world, mut live) = session_with_player();
    let binds = one_key(KEY_R, action::AUTORUN);
    let walks = |live: &mut Live| -> bool {
        frames(&world, live, 4);
        sent_a_walk(&world)
    };
    crate::agent_view::input::game_key(&mut live.keys, &binds, KEY_R, true, false, false);
    crate::agent_view::input::game_key(&mut live.keys, &binds, KEY_R, false, false, false);
    assert!(live.keys.walk_keys().autorun, "R toggles autorun on");
    assert!(walks(&mut live), "autorun runs through the link");

    // The attack order takes the client control (`Shell::follow_world_request`).
    world
        .with_world(eden_client::world::World::player_stop_client_control)
        .expect("not poisoned");
    live.drop_own_control();
    let _stop = world.take_moves();
    assert!(!live.keys.walk_keys().autorun, "autorun is off");
    assert!(!walks(&mut live), "the walk sends no further move");
}

/// W held, then an order that takes the client control (Space's attack, a
/// click on a foe): the server walks the player toward its target while W
/// stays down. W's OS auto-repeats are not a new key press, so the hold on
/// walking stays and the walk sends no move over the approach; a new press of
/// W walks again, and so does a press on the game view after an order (not a
/// press on a name tag).
///
/// Fails when `walk_key` lifts the hold on an auto-repeat too (the walk
/// re-aims W's run over the approach).
#[test]
fn a_held_walk_key_does_not_walk_over_an_order_approach() {
    use eden_client::keybinds::action;
    let flat = |_: MapPoint| Some(0.0);
    let still = crate::agent_view::input::CameraInput::default();
    let (world, mut live) = session_with_player();
    let binds = one_key(KEY_W, action::MOVE_FORWARD);
    // `count` frames with W held, each with one OS auto-repeat of it.
    let held = |live: &mut Live, count: u32| -> bool {
        for _ in 0..count {
            crate::agent_view::input::walk_key(live, &binds, KEY_W, true, true, false);
            frames(&world, live, 1);
        }
        sent_a_walk(&world)
    };
    crate::agent_view::input::walk_key(&mut live, &binds, KEY_W, true, false, false);
    assert!(held(&mut live, 4), "W walks through the link");

    // The attack order takes control, then the server's approach:
    // the player is walked north, toward the foe.
    world
        .with_world(eden_client::world::World::player_stop_client_control)
        .expect("not poisoned");
    live.drop_own_control();
    let _stop = world.take_moves();
    world
        .with_world(|w| {
            w.apply(WorldEvent::UpdateMovePath {
                agent: AgentId(PLAYER),
                dest: MapPoint::new(AT[0], AT[1] + 2000.0, 0),
                plane: 0,
            })
        })
        .expect("not poisoned")
        .expect("the approach applied");
    // The walk's clock is the wall clock: past its 500 ms re-aim hold, so a
    // walk that runs again re-aims at once as the approach turns it.
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert!(
        !held(&mut live, 30),
        "W's auto-repeats send no move over the approach"
    );

    // A new press of W lifts the hold.
    crate::agent_view::input::walk_key(&mut live, &binds, KEY_W, false, false, false);
    live.advance_frame(FRAME, still, None, &flat);
    crate::agent_view::input::walk_key(&mut live, &binds, KEY_W, true, false, false);
    assert!(held(&mut live, 4), "a new press of W walks again");

    // A second order with W held. A name tag's press never reaches the game
    // view, so the hold stands (the frames above); a world pick's press
    // sets the game view's button state after its order, which lifts the
    // hold as a mouse down does: W walks again.
    world
        .with_world(eden_client::world::World::player_stop_client_control)
        .expect("not poisoned");
    live.drop_own_control();
    let _stop = world.take_moves();
    world
        .with_world(|w| {
            w.apply(WorldEvent::UpdateMovePath {
                agent: AgentId(PLAYER),
                dest: MapPoint::new(AT[0] - 2000.0, AT[1], 0),
                plane: 0,
            })
        })
        .expect("not poisoned")
        .expect("the approach applied");
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert!(!held(&mut live, 2), "the tag's order holds");
    live.walker_mut().on_button_down();
    assert!(held(&mut live, 30), "a game-view press lets W walk again");
}

/// An observed match names the viewer's own agent (`34`) and never creates it
/// (`32`), so there is no local player; the keyboard is the game's all the
/// same, or no key would reach the free camera.
///
/// Fails when `holds_keyboard` is `has_player`.
#[test]
fn observing_the_keyboard_is_the_games_with_no_player() {
    /// The viewer's own agent, named and never created.
    const PLAYER: u32 = 64;
    let flat = |_: MapPoint| Some(0.0);
    let (world, mut live) = session();
    enter(&world, EAST);
    world.set_controlled(PLAYER);
    live.simulate(0.05, None, &flat);
    assert!(!live.has_player(), "never created");
    assert!(!live.holds_keyboard(), "not observing");
    live.observing = true;
    live.keys.set_observing(true);
    live.simulate(0.05, None, &flat);
    assert!(!live.has_player());
    assert!(live.holds_keyboard());
}
