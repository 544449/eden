//! The local player: chosen from the kinds, standing until ordered, walked by
//! a click's order with the set answering for the server.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "tests"
)]

use eden_pathing::navmesh::Navmesh;
use eden_pathing::{MapPoint, testing as builder};

use super::navmesh_tests::on_mesh;
use super::{AgentKind, START_MS, SyntheticAgents};
use crate::walk::{WalkKeys, WalkSend};
use crate::world::{AgentId, NoGround, OrderMoveOutcome};

/// The frame the tests step by, seconds.
const FRAME: f32 = 0.05;

/// How close an arrival must be, world units.
const ARRIVED: f32 = 0.01;

fn npc() -> AgentKind {
    AgentKind::Npc {
        model_file_id: 270_415,
    }
}

fn player() -> AgentKind {
    AgentKind::Player {
        appearance: 0x10_0000,
        worn: Vec::new(),
    }
}

/// Where the drawn copy and the server copy of `id` stand now.
fn copies(set: &SyntheticAgents, id: AgentId) -> (MapPoint, MapPoint) {
    let drawn = set.snapshot(&NoGround).agent(id).expect("the agent").point;
    let server_now = START_MS + set.now_ms;
    let server = set
        .world
        .server_motion(id)
        .expect("the server copy")
        .point_at(server_now, None);
    (drawn, server)
}

fn near(a: MapPoint, b: MapPoint) -> bool {
    (a.x - b.x).hypot(a.y - b.y) <= ARRIVED
}

/// The first player kind is the local player; it stands while the NPC walks,
/// and the second player is scripted like an NPC.
#[test]
fn the_first_player_is_the_local_player_and_stands_until_ordered() {
    let mut set = SyntheticAgents::around([0.0, 0.0], &[npc(), player(), player()]);
    assert_eq!(set.local_player(), Some(AgentId(2)));
    assert_eq!(
        set.world.local_player().map(|p| p.agent),
        Some(AgentId(2)),
        "the world's local player"
    );
    let (mut npc_moved, mut other_moved) = (false, false);
    for _ in 0..200 {
        set.step(FRAME);
        let snapshot = set.snapshot(&NoGround);
        assert!(!snapshot.agent(AgentId(2)).expect("player").moving);
        npc_moved |= snapshot.agent(AgentId(1)).expect("npc").moving;
        other_moved |= snapshot.agent(AgentId(3)).expect("player 2").moving;
    }
    assert!(npc_moved && other_moved);
    assert!(
        SyntheticAgents::around([0.0, 0.0], &[npc()])
            .local_player()
            .is_none()
    );
}

/// No navmesh: the order is predicted and sent, the drawn copy walks to the
/// target, and the stand-in server walks the server copy there too, so the
/// tracker never takes control back.
///
/// Fails without the echo: the server copy stays home.
#[test]
fn an_order_walks_both_copies_to_the_target() {
    let mut set = SyntheticAgents::around([0.0, 0.0], &[player()]);
    let id = set.local_player().expect("a player");
    set.step(0.5);
    let (home, _) = copies(&set, id);
    let target = MapPoint::new(home.x + 300.0, home.y + 40.0, 0);
    let order = set.order_move(target).expect("an order");
    assert_eq!(order.outcome, OrderMoveOutcome::Moving { legs: 1 });
    assert_eq!(order.send.map(|s| s.point), Some(target));
    for _ in 0..60 {
        set.step(FRAME);
    }
    let (drawn, server) = copies(&set, id);
    assert!(near(drawn, target), "drawn {drawn:?}");
    assert!(near(server, target), "server {server:?}");
    let stats = set.world.stats();
    assert_eq!(stats.prediction_rejected, 0);
    assert_eq!(set.refused(), 0);
}

/// Orders 150 ms apart, each to a new target, are each predicted, sent and
/// answered — both copies end at the last.
#[test]
fn rapid_orders_each_take_the_new_target() {
    let mut set = SyntheticAgents::around([0.0, 0.0], &[player()]);
    let id = set.local_player().expect("a player");
    set.step(0.5);
    let (home, _) = copies(&set, id);
    let targets = [
        MapPoint::new(home.x + 300.0, home.y, 0),
        MapPoint::new(home.x, home.y + 300.0, 0),
        MapPoint::new(home.x - 300.0, home.y, 0),
        MapPoint::new(home.x, home.y - 300.0, 0),
    ];
    for target in targets {
        let order = set.order_move(target).expect("an order");
        assert!(order.send.is_some(), "{order:?}");
        for _ in 0..3 {
            set.step(FRAME);
        }
        let motion = set.world.motion(id).expect("drawn");
        assert_eq!(motion.target, Some(target), "heading for the newest");
    }
    for _ in 0..80 {
        set.step(FRAME);
    }
    let (drawn, server) = copies(&set, id);
    let last = targets[3];
    assert!(near(drawn, last), "drawn {drawn:?}");
    assert!(near(server, last), "server {server:?}");
}

/// The keyboard on a navmesh: forward (the player faces east) walks to the
/// cell's east edge and no further — the walk-and-slide stops at the wall —
/// the stand-in server's copy follows the same walk, both stay on the mesh;
/// releasing sends a stop where the player stands.
///
/// Fails when `PathQuery::path_along` answers the straight end point
/// (the trait default): the player walks through the wall.
#[test]
fn the_keyboard_walks_to_the_wall_and_stops() {
    let map = builder::map(vec![builder::plane(
        &[builder::rect(-300.0, 300.0, -1000.0, 1000.0)],
        &[],
    )]);
    let check = map.clone();
    let mut set = SyntheticAgents::on_navmesh([0.0, 0.0], &[player()], Navmesh::new(map));
    let id = set.local_player().expect("a player");
    set.set_walk_keys(
        WalkKeys {
            forward: true,
            ..WalkKeys::default()
        },
        None,
    );
    for _ in 0..80 {
        set.step(FRAME);
        let (drawn, server) = copies(&set, id);
        assert!(on_mesh(&check, drawn), "drawn off the mesh: {drawn:?}");
        assert!(on_mesh(&check, server), "server off the mesh: {server:?}");
    }
    let (drawn, _) = copies(&set, id);
    assert!(
        drawn.x > 250.0 && drawn.x <= 300.0,
        "at the wall: {drawn:?}"
    );
    set.set_walk_keys(WalkKeys::default(), None);
    set.step(FRAME);
    let sends = set.walk_sends();
    assert!(matches!(sends.first(), Some(WalkSend::MoveDir(m)) if m.move_type == 1));
    assert!(matches!(sends.last(), Some(WalkSend::Stop(_))), "{sends:?}");
    assert_eq!(set.refused(), 0);
}

/// **A click while autorunning walks to the click**. The walk-to-point clears
/// the autorun, runs a zero-time walk advance (the key change's `CtoS 71` goes
/// out first), then orders the move (`CtoS 62`). Afterwards the walk sends
/// nothing more, and both copies reach the click.
///
/// Fails when the click is `order_move` with the autorun cleared only in the
/// keys: the next frame's walk sends a stop after the order and the player
/// stops short.
#[test]
fn a_click_while_autorunning_walks_to_the_click() {
    let mut set = SyntheticAgents::around([0.0, 0.0], &[player()]);
    let id = set.local_player().expect("a player");
    set.step(0.5);
    let autorun = WalkKeys {
        autorun: true,
        ..WalkKeys::default()
    };
    set.set_walk_keys(autorun, None);
    for _ in 0..10 {
        set.step(FRAME);
    }
    assert!(
        set.world.motion(id).expect("drawn").target.is_some(),
        "autorunning"
    );
    let before = set.walk_sends().len();
    let (here, _) = copies(&set, id);
    let target = MapPoint::new(here.x - 200.0, here.y + 250.0, 0);
    let order = set.walk_to_point(target).expect("an order");
    assert_eq!(
        order.send.map(|s| s.point),
        Some(target),
        "the move is sent"
    );
    let sends = set.walk_sends()[before..].to_vec();
    // The walk-to-point takes the keys' control before its
    // zero-time advance, which then sends nothing:
    // no stop goes out before the order.
    assert!(sends.is_empty(), "no stop before the order: {sends:?}");
    // The viewer's keys follow the walk input: autorun off from now on.
    set.set_walk_keys(WalkKeys::default(), None);
    let after = set.walk_sends().len();
    for _ in 0..80 {
        set.step(FRAME);
    }
    assert_eq!(&set.walk_sends()[after..], &[], "no stop after the order");
    let (drawn, server) = copies(&set, id);
    assert!(near(drawn, target), "drawn {drawn:?}");
    assert!(near(server, target), "server {server:?}");
}

/// A navmesh with a wall (`world` tests' shape: a gap between two middle
/// cells): the click across the wall is predicted round it, the stand-in
/// server walks the same way, and neither copy leaves the mesh.
///
/// Fails when the echo walks straight at the target: the server copy crosses
/// the wall.
#[test]
fn an_order_across_a_wall_walks_round_it() {
    let map = builder::map(vec![builder::plane(
        &[
            builder::rect(0.0, 300.0, 0.0, 100.0),
            builder::rect(0.0, 100.0, 100.0, 200.0),
            builder::rect(200.0, 300.0, 100.0, 200.0),
            builder::rect(0.0, 300.0, 200.0, 300.0),
        ],
        &[],
    )]);
    let check = map.clone();
    // The player's home: its scripted west end (-250, 150), placed into the
    // left middle cell.
    let mut set = SyntheticAgents::on_navmesh([150.0, 150.0], &[player()], Navmesh::new(map));
    let id = set.local_player().expect("a player");
    set.step(0.5);
    let (home, _) = copies(&set, id);
    assert!(
        home.x < 100.0 && (100.0..200.0).contains(&home.y),
        "{home:?}"
    );
    let target = MapPoint::new(250.0, 150.0, 0);
    let order = set.order_move(target).expect("an order");
    assert!(
        matches!(order.outcome, OrderMoveOutcome::Moving { legs } if legs > 1),
        "round the wall: {:?}",
        order.outcome
    );
    for _ in 0..100 {
        set.step(FRAME);
        let (drawn, server) = copies(&set, id);
        assert!(on_mesh(&check, drawn), "drawn off the mesh: {drawn:?}");
        assert!(on_mesh(&check, server), "server off the mesh: {server:?}");
    }
    let (drawn, server) = copies(&set, id);
    assert!(
        near(drawn, target) && near(server, target),
        "{drawn:?} {server:?}"
    );
    assert_eq!(set.world.stats().prediction_rejected, 0);
    assert_eq!(set.refused(), 0);
}

/// The set's own frame asks its navmesh: an agent whose
/// drawn copy stands 20 units from its server copy across a 10-unit wall
/// (over 25 round it) is placed back by a set on the navmesh, and left alone
/// by one without.
///
/// Fails when `view_frame` passes no navmesh: no snap.
#[test]
fn the_sets_own_frame_asks_its_navmesh() {
    let walled = || {
        Navmesh::new(builder::map(vec![builder::plane(
            &[
                builder::rect(0.0, 300.0, 0.0, 100.0),
                builder::rect(0.0, 100.0, 100.0, 200.0),
                builder::rect(110.0, 300.0, 100.0, 200.0),
                builder::rect(0.0, 300.0, 200.0, 300.0),
            ],
            &[],
        )]))
    };
    let run = |mut set: SyntheticAgents| {
        let agent = AgentId(9);
        set.apply(crate::world::WorldEvent::Create(crate::world::Spawn {
            time: START_MS,
            ..crate::world::Spawn::standing(agent, 0x2000_0009, MapPoint::new(95.0, 150.0, 0))
        }));
        set.apply(crate::world::WorldEvent::UpdateMovePath {
            agent,
            dest: MapPoint::new(115.0, 150.0, 0),
            plane: 0,
        });
        set.apply(crate::world::WorldEvent::Advance { delta_ms: 100 });
        set.view_frame(0);
        assert_eq!(set.refused(), 0);
        set.world.stats().playback_snaps
    };
    assert_eq!(
        run(SyntheticAgents::on_navmesh([0.0, 0.0], &[], walled())),
        1
    );
    assert_eq!(run(SyntheticAgents::around([0.0, 0.0], &[])), 0);
}
