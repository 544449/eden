//! The animation feel at the walk: walking into a wall the keyboard walk slides
//! along it at no less than the `0.33` floor, so the animation velocity stays
//! in the slow table and the drawn agent walks; cornered it stands and goes
//! idle at once. A third-person mouse look never turns the standing body.

#![allow(
    clippy::expect_used,
    clippy::float_cmp,
    reason = "tests; a standing step and a kept facing are exact"
)]

use eden_pathing::testing::{map, plane, rect};
use eden_pathing::{BlockedPlanes, MapPoint, PathMap, PathQuery};

use super::tests::{FRAME_S, PLAYER};
use super::{WalkKeys, Walker};
use crate::agent_model::facing::DrawnFacings;
use crate::agent_model::{AgentFrame, AgentKind as ModelKind, Placement};
use crate::world::control::DIRECTION_SPEED_MIN;
use crate::world::{NoGround, Posture, Replica, Spawn, World, WorldEvent, movement_animation};

/// A frame, ms.
const FRAME_MS: u32 = 16;
/// Run speed, units per second.
const RUN: f32 = 288.0;
/// Pushing for this long reaches the wall and settles the slide.
const PUSH_FRAMES: u32 = 150;
/// The slow table's edge (`22500 = 150²`).
const SLOW_TABLE_MAX: f32 = 150.0;

/// A player at `at` facing east, on `map`.
fn world_at(at: (f32, f32)) -> World {
    let mut w = World::new(Replica::View);
    w.apply(WorldEvent::Connect { instance_ms: 1000 })
        .expect("connects");
    w.apply(WorldEvent::Create(Spawn {
        max_speed: RUN,
        ..Spawn::standing(PLAYER, 0x3000_0007, MapPoint::new(at.0, at.1, 0))
    }))
    .expect("spawns");
    w.set_local_player(PLAYER);
    w
}

/// Holds W, facing east, for [`PUSH_FRAMES`]: the drawn point, its last
/// frame's step, and the drawn state.
fn push_east(map: &PathMap, at: (f32, f32)) -> (MapPoint, f32, Option<u8>, [f32; 2]) {
    let blocked = BlockedPlanes::default();
    let paths = PathQuery {
        map,
        blocked: &blocked,
    };
    let mut w = world_at(at);
    let mut walker = Walker::default();
    let mut facings = DrawnFacings::default();
    let keys = WalkKeys {
        forward: true,
        ..WalkKeys::default()
    };
    let mut t = 0_u32;
    let mut last = MapPoint::new(at.0, at.1, 0);
    let mut step = 0.0;
    let mut state = None;
    for _ in 0..PUSH_FRAMES {
        t = t.wrapping_add(FRAME_MS);
        w.apply_with(WorldEvent::Advance { delta_ms: FRAME_MS }, &paths)
            .expect("ticks");
        w.advance_view_with(FRAME_MS, &paths).expect("advances");
        walker
            .advance(&mut w, keys, FRAME_S, t, Some([1.0, 0.0]), &paths)
            .expect("walks");
        let snap = w.snapshot(&NoGround);
        let row = snap.agent(PLAYER).expect("the player");
        let mut frames = vec![AgentFrame {
            agent_id: PLAYER.0,
            kind: ModelKind::Npc { model_file_id: 1 },
            placement: Placement {
                position: [0.0; 3],
                facing: row.direction,
                scale: 1.0,
            },
            state: None,
            wield: crate::agent_model::sequences::DEFAULT_WIELD,
            cape: None,
        }];
        facings.ease(&snap, &mut frames, FRAME_S);
        step = (row.point.x - last.x).hypot(row.point.y - last.y);
        last = row.point;
        state = frames[0].state;
    }
    let anim = facings.velocity(PLAYER.0).expect("drawn");
    (last, step, state, anim)
}

/// A wall slanting away to the north-east (`x = 500 + y/2`): pushed east
/// into it, the walk slides north along it at no less than `0.33` of run
/// speed, the animation velocity stays under the slow table's 150, and the
/// drawn agent plays that table's state — a walk, not idle. (the client slides
/// along a building wall and keeps walking.)
#[test]
fn a_slanted_wall_slides_at_the_floor_and_walks() {
    let slanted = map(vec![plane(&[(0.0, 500.0, 0.0, 0.0, 1000.0, 1000.0)], &[])]);
    let (end, step, state, anim) = push_east(&slanted, (300.0, 100.0));
    assert!(end.y > 200.0, "slid north along the wall: {end:?}");
    let floor = DIRECTION_SPEED_MIN * RUN * FRAME_S;
    assert!(step >= floor * 0.99, "moving {step} a frame, floor {floor}");
    let speed = anim[0].hypot(anim[1]);
    assert!(speed < SLOW_TABLE_MAX, "slow table: {speed}");
    let facing = [1.0, 0.0];
    assert!(state.is_some(), "walking, not idle");
    assert_eq!(state, movement_animation(facing, anim, Posture::default()));
}

/// In third person a mouse look sets the desired direction only — the standing
/// body does not turn, no rotate is sent, and the drawn agent plays no turn
/// state. (The client's 250-ms face timer turns it in first person alone, a
/// mode Eden's camera does not have.)
#[test]
fn a_third_person_look_never_turns_the_standing_body() {
    /// A large look to the left, frame units.
    const LOOK: [f32; 2] = [-400.0, 0.0];
    let blocked = BlockedPlanes::default();
    let square = map(vec![plane(&[rect(0.0, 1000.0, 0.0, 1000.0)], &[])]);
    let paths = PathQuery {
        map: &square,
        blocked: &blocked,
    };
    let mut w = world_at((500.0, 500.0));
    let mut walker = Walker::default();
    let mut camera = crate::walk::camera::FollowCamera::new(1.0);
    let mut facings = DrawnFacings::default();
    let mut t = 0_u32;
    let mut sends = 0;
    let mut turning = false;
    for _ in 0..PUSH_FRAMES {
        camera.on_mouse_look(LOOK, &mut walker);
        t = t.wrapping_add(FRAME_MS);
        w.apply_with(WorldEvent::Advance { delta_ms: FRAME_MS }, &paths)
            .expect("ticks");
        w.advance_view_with(FRAME_MS, &paths).expect("advances");
        sends += walker
            .advance(&mut w, WalkKeys::default(), FRAME_S, t, None, &paths)
            .expect("walks")
            .len();
        let snap = w.snapshot(&NoGround);
        let row = snap.agent(PLAYER).expect("the player");
        let mut frames = vec![AgentFrame {
            agent_id: PLAYER.0,
            kind: ModelKind::Npc { model_file_id: 1 },
            placement: Placement {
                position: [0.0; 3],
                facing: row.direction,
                scale: 1.0,
            },
            state: None,
            wield: crate::agent_model::sequences::DEFAULT_WIELD,
            cape: None,
        }];
        facings.ease(&snap, &mut frames, FRAME_S);
        turning |= frames[0].state.is_some();
    }
    assert_eq!(sends, 0, "nothing sent");
    assert!(!turning, "no turn state");
    let m = w.motion(PLAYER).expect("the player");
    assert_eq!(m.direction_at(w.now()), [1.0, 0.0], "still facing east");
}

/// Square into a wall, the client's walk still slides (a due-east move snaps its minor component to
/// `+0.001` and slides north, the full remaining distance), at the `0.33` floor: a walk. Into
/// the corner it has nothing left to slide along, stands, and goes idle at
/// once.
#[test]
fn a_square_wall_slides_and_the_corner_stops_dead() {
    let square = map(vec![plane(&[rect(0.0, 1000.0, 0.0, 1000.0)], &[])]);
    let (end, step, state, _) = push_east(&square, (700.0, 300.0));
    assert!(end.x > 990.0 && end.y > 400.0, "slid north: {end:?}");
    assert!(step > 0.0 && state.is_some(), "walking along it");
    let (end, step, state, anim) = push_east(&square, (700.0, 960.0));
    assert!(end.x > 990.0 && end.y > 990.0, "in the corner: {end:?}");
    assert_eq!(step, 0.0, "standing");
    assert_eq!((state, anim), (None, [0.0, 0.0]), "idle at once");
}
