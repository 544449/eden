//! The local player through the whole drawn path: turning in place (the walk
//! orders the turn, the rotate, the drawn copy spins, the view's facing
//! ease follows it and plays the turn-in-place state),
//! and a click's walk playing the run.

#![allow(clippy::expect_used, reason = "tests")]

use eden_pathing::MapPoint;

use super::{AgentKind, SyntheticAgents};
use crate::agent_model::facing::{DrawnFacings, TURN_CCW_STATE, TURN_CW_STATE};
use crate::agent_model::frames_from;
use crate::walk::{WalkKeys, WalkSend};
use crate::world::{AgentId, CharAnimation};

/// The frame the test steps by, seconds.
const FRAME: f32 = 1.0 / 60.0;

fn player() -> AgentKind {
    AgentKind::Player {
        appearance: 0x10_0000,
        worn: Vec::new(),
    }
}

/// One frame: the set steps, the drawn set eases; the player's frame state
/// and drawn facing.
fn frame(
    set: &mut SyntheticAgents,
    facings: &mut DrawnFacings,
    id: AgentId,
) -> (Option<CharAnimation>, [f32; 2]) {
    set.step(FRAME);
    let flat = |_: MapPoint| Some(0.0);
    let snap = set.snapshot(&flat);
    let (mut frames, _) = frames_from(&snap, set.kinds());
    facings.ease(&snap, &mut frames, FRAME);
    let mine = frames
        .iter()
        .find(|f| f.agent_id == id.0)
        .expect("the player is drawn");
    (mine.state, mine.placement.facing)
}

/// The default animation select's run forward (`world::locomotion`'s middle
/// table, row 0): what a player at 288 u/s facing its walk plays.
const RUN_FORWARD: CharAnimation = 24;

/// A click-to-move animates: the drawn player ordered 300 units east plays
/// the run forward while it walks (its eased facing turned to the walk), and
/// stops playing a movement state once it has arrived.
///
/// Fails when the drawn set's state is picked without the agent's velocity: the
/// player slides to the target standing.
#[test]
fn a_click_to_move_plays_the_run_until_it_arrives() {
    let mut set = SyntheticAgents::around([0.0, 0.0], &[player()]);
    let id = set.local_player().expect("a player");
    let mut facings = DrawnFacings::default();
    let (state, _) = frame(&mut set, &mut facings, id);
    assert_eq!(state, None, "standing");
    let home = set
        .snapshot(&|_: MapPoint| Some(0.0))
        .agent(id)
        .expect("the player")
        .point;
    let target = MapPoint::new(home.x + 300.0, home.y + 40.0, 0);
    set.order_move(target).expect("an order");
    let walking: Vec<_> = (0..40)
        .map(|_| frame(&mut set, &mut facings, id).0)
        .collect();
    assert!(
        walking.iter().skip(5).all(|s| *s == Some(RUN_FORWARD)),
        "{walking:?}"
    );
    let mut last = Some(RUN_FORWARD);
    for _ in 0..80 {
        last = frame(&mut set, &mut facings, id).0;
    }
    assert_eq!(last, None, "arrived and standing");
}

/// Holding `A`: within a few frames the drawn player turns counter-clockwise
/// and plays state `0x1f`; released, the turn state ends once the facing has
/// settled; then holding `D` plays `0x20`. (A direct `A` → `D` switch keeps
/// `0x1f`: the ease only ORs the turn bits until it settles.)
///
/// Fails when the walk's rotate is not ordered: the player never turns and no
/// turn state plays.
#[test]
fn holding_a_turn_key_plays_the_turn_in_place_state() {
    let mut set = SyntheticAgents::around([0.0, 0.0], &[player()]);
    let id = set.local_player().expect("a player");
    let mut facings = DrawnFacings::default();
    let (_, start) = frame(&mut set, &mut facings, id);
    set.set_walk_keys(
        WalkKeys {
            turn_left: true,
            ..WalkKeys::default()
        },
        None,
    );
    let mut states = Vec::new();
    let mut facing = start;
    for _ in 0..20 {
        let (state, f) = frame(&mut set, &mut facings, id);
        states.push(state);
        facing = f;
    }
    assert!(
        states.iter().skip(2).all(|s| *s == Some(TURN_CCW_STATE)),
        "{states:?}"
    );
    let turned = facing[1].atan2(facing[0]) - start[1].atan2(start[0]);
    assert!(turned > 0.3, "counter-clockwise: {turned}");
    assert!(
        set.walk_sends()
            .iter()
            .any(|s| matches!(s, WalkSend::Rotate(r) if r.angle == f32::INFINITY)),
        "{:?}",
        set.walk_sends()
    );

    set.set_walk_keys(WalkKeys::default(), None);
    let mut last = None;
    for _ in 0..30 {
        last = frame(&mut set, &mut facings, id).0;
    }
    assert!(
        last != Some(TURN_CCW_STATE) && last != Some(TURN_CW_STATE),
        "settled: {last:?}"
    );

    set.set_walk_keys(
        WalkKeys {
            turn_right: true,
            ..WalkKeys::default()
        },
        None,
    );
    for _ in 0..10 {
        last = frame(&mut set, &mut facings, id).0;
    }
    assert_eq!(last, Some(TURN_CW_STATE));
}
