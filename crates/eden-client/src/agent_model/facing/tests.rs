//! The view's facing ease.

#![allow(
    clippy::expect_used,
    clippy::float_cmp,
    clippy::indexing_slicing,
    reason = "tests; the client compares the pairs exactly"
)]

use std::f32::consts::{FRAC_PI_2, PI};

use eden_pathing::MapPoint;

use super::{DrawnFacings, FacingEase, TURN_CCW, TURN_CCW_STATE, TURN_CW, TURN_CW_STATE};
use crate::agent_model::{AgentFrame, AgentKind, Placement};
use crate::world::agent::cos_sin;
use crate::world::{AgentId, AgentSnapshot, WorldSnapshot};

/// 60 frames per second.
const DT: f32 = 1.0 / 60.0;
/// The most calls any turn here may take.
const MAX_CALLS: usize = 100;
const EAST: [f32; 2] = [1.0, 0.0];

/// How many `advance` calls a turn from east to `angle` takes until the
/// drawn pair equals the simulation's.
fn calls_to(angle: f32) -> usize {
    let d = cos_sin(angle);
    let mut ease = FacingEase::spawn(EAST);
    for call in 1..=MAX_CALLS {
        ease.advance(d, DT);
        if ease.dir() == d {
            return call;
        }
    }
    panic!("{angle} never reached");
}

/// The call counts at 60 fps: ≈180° on call 22, 90° on 16, 0.3 rad on 4, 0.05
/// rad on 1 (the overshoot clamp lands on the target).
///
/// Fails with no 5 rad/s floor: the small turns take more calls.
#[test]
fn turns_take_the_expected_call_counts() {
    const NEAR_HALF_TURN: f32 = 0.999 * PI;
    const SMALL: f32 = 0.3;
    const TINY: f32 = 0.05;
    assert_eq!(calls_to(NEAR_HALF_TURN), 22);
    assert_eq!(calls_to(FRAC_PI_2), 16);
    assert_eq!(calls_to(SMALL), 4);
    assert_eq!(calls_to(TINY), 1);
}

/// The first step of a ≈180° turn at 60 fps is `0.999π · 20/π / 60` rad, counter-clockwise for a
/// positive `Δ`.
#[test]
fn the_first_step_is_proportional_to_what_is_left() {
    const NEAR_HALF_TURN: f32 = 0.999 * PI;
    const FIRST_STEP: f32 = 0.333;
    const CLOSE: f32 = 1e-3;
    let mut ease = FacingEase::spawn(EAST);
    assert!(ease.advance(cos_sin(NEAR_HALF_TURN), DT));
    let [x, y] = ease.dir();
    let angle = y.atan2(x);
    assert!((angle - FIRST_STEP).abs() < CLOSE, "{angle}");
    assert_eq!(ease.flags(), TURN_CCW);
}

/// The turn flag is set on the frame of the snap and clear one frame later;
/// nothing changes then.
#[test]
fn the_turn_flag_clears_the_frame_after_the_snap() {
    const SMALL: f32 = 0.3;
    let d = cos_sin(-SMALL);
    let mut ease = FacingEase::spawn(EAST);
    while ease.dir() != d {
        assert!(ease.advance(d, DT));
        assert_eq!(ease.flags(), TURN_CW, "turning clockwise");
    }
    assert!(!ease.advance(d, DT), "nothing changes");
    assert_eq!(ease.flags(), 0);
}

/// A new target mid-turn is taken from the eased angle, the short way: part way
/// from east to north, a target due south turns back clockwise.
#[test]
fn a_retarget_mid_turn_takes_the_short_way() {
    const CALLS: usize = 3;
    let mut ease = FacingEase::spawn(EAST);
    for _ in 0..CALLS {
        ease.advance(cos_sin(FRAC_PI_2), DT);
    }
    let [x, y] = ease.dir();
    assert!(y > 0.0 && x > 0.0, "part way to north: {x} {y}");
    ease.advance(cos_sin(-FRAC_PI_2), DT);
    // `|=`: the reversal keeps the counter-clockwise bit beside the new one
    // until the facing arrives.
    assert_eq!(ease.flags(), TURN_CCW | TURN_CW, "now clockwise too");
    let [_, after] = ease.dir();
    assert!(after < y, "turned back toward south");
}

/// The clockwise arm has its own −5 rad/s floor: the mirror
/// turns take the same calls.
#[test]
fn clockwise_turns_take_the_mirror_counts() {
    const SMALL: f32 = 0.3;
    assert_eq!(calls_to(-FRAC_PI_2), 16);
    assert_eq!(calls_to(-SMALL), 4);
}

/// Across ±π the turn takes the short way — from 3 rad
/// to −3 rad is 0.28 rad counter-clockwise, not 6 rad back — and the stored
/// angle stays wrapped into `[−π, π]` on every call.
#[test]
fn a_turn_across_pi_takes_the_short_way_and_stays_wrapped() {
    const FROM: f32 = 3.0;
    const TO: f32 = -3.0;
    const SHORT_CALLS: usize = 5;
    let mut ease = FacingEase::spawn(cos_sin(FROM));
    let d = cos_sin(TO);
    let mut calls = 0;
    while ease.dir() != d && calls < MAX_CALLS {
        ease.advance(d, DT);
        calls += 1;
        assert!(ease.angle.abs() <= PI, "unwrapped: {}", ease.angle);
        assert_eq!(ease.flags() & TURN_CW, 0, "never clockwise");
    }
    assert!(calls <= SHORT_CALLS, "{calls} calls");
}

/// The snap is strict. `Δ` of exactly 1° turns (and stores
/// `cos/sin(target)`, here not the simulation's non-unit pair).
#[test]
fn a_turn_of_exactly_one_degree_is_not_snapped() {
    const NOT_UNIT: f32 = 0.998;
    let mut ease = FacingEase {
        angle: -super::FACING_SNAP_RAD,
        dir: cos_sin(-super::FACING_SNAP_RAD),
        flags: 0,
    };
    let d = [NOT_UNIT, 0.0];
    assert!(ease.advance(d, DT));
    assert_eq!(ease.dir(), cos_sin(0.0), "the turn's pair, not d");
    assert_eq!(ease.flags(), TURN_CCW);
}

/// A zero simulated direction is read as east: no turn from east.
#[test]
fn a_zero_direction_reads_as_east() {
    let mut ease = FacingEase::spawn([0.0, 0.0]);
    assert_eq!(ease.dir(), EAST);
    assert!(!ease.advance([0.0, 0.0], DT));
}

/// A turn just under 1° snaps in one frame and stores the simulation's pair bit
/// for bit (here not unit length, as a table-root normalise leaves it).
#[test]
fn a_turn_under_one_degree_snaps_to_the_simulations_pair() {
    const UNDER: f32 = 0.017;
    const NOT_UNIT: f32 = 0.998;
    let [x, y] = cos_sin(UNDER);
    let d = [x * NOT_UNIT, y * NOT_UNIT];
    let mut ease = FacingEase::spawn(EAST);
    assert!(ease.advance(d, DT));
    assert_eq!(ease.dir(), d);
    assert_eq!(ease.flags(), TURN_CCW);
}

/// A standing agent turning plays the turn state for its side; once the
/// facing has arrived, nothing (the view's idle). Moving, the 8-way state
/// is picked against the EASED facing: right after a turn to face north
/// while walking north, the body still faces east, so it runs a side state.
#[test]
fn the_animation_follows_the_eased_facing() {
    const RUN: f32 = 288.0;
    let still = [0.0, 0.0];
    let mut ease = FacingEase::spawn(EAST);
    ease.advance(cos_sin(FRAC_PI_2), DT);
    assert_eq!(ease.animation(still), Some(TURN_CCW_STATE));
    let mut cw = FacingEase::spawn(EAST);
    cw.advance(cos_sin(-FRAC_PI_2), DT);
    assert_eq!(cw.animation(still), Some(TURN_CW_STATE));
    let north = [0.0, RUN];
    let ahead = crate::world::movement_animation(
        cos_sin(FRAC_PI_2),
        north,
        crate::world::Posture::default(),
    );
    assert_ne!(ease.animation(north), ahead, "still turning: a side state");
    let mut settled = FacingEase::spawn(cos_sin(FRAC_PI_2));
    settled.advance(cos_sin(FRAC_PI_2), DT);
    assert_eq!(settled.animation(north), ahead);
    assert_eq!(settled.animation(still), None);
}

/// A snapshot row standing at the origin facing `direction`.
fn row(id: u32, direction: [f32; 2]) -> AgentSnapshot {
    AgentSnapshot {
        kind: crate::world::AgentKind::from_wire(1),
        facing: direction[1].atan2(direction[0]),
        direction,
        ..crate::agent_model::tests::snapshot_row(id, id)
    }
}

fn frame(id: u32, direction: [f32; 2]) -> AgentFrame {
    AgentFrame {
        agent_id: id,
        kind: AgentKind::Npc { model_file_id: id },
        placement: Placement {
            position: [0.0; 3],
            facing: direction,
            scale: 1.0,
        },
        state: None,
        wield: crate::agent_model::sequences::DEFAULT_WIELD,
        cape: None,
    }
}

/// A remote agent turned by the server (`StoC` 46 `UpdateRotation`, not the
/// player's own `OrderRotate`): standing, it turns over the message's time in
/// the world, the drawn copy eases after it playing `0x1f` counter-clockwise
/// and `0x20` clockwise, and stops playing a turn state once it has settled.
///
/// Fails if the world drops a standing agent's `UpdateRotation`: the NPC never
/// turns and no turn state plays.
#[test]
fn a_remote_agent_turned_by_the_server_plays_the_turn_states() {
    use crate::world::{NoGround, Replica, Spawn, World, WorldEvent};
    const NPC: AgentId = AgentId(3);
    const STEP_MS: u32 = 16;
    let mut w = World::new(Replica::Server);
    let mut apply = |w: &mut World, e: WorldEvent| w.apply(e).expect("applies");
    apply(&mut w, WorldEvent::Connect { instance_ms: 1000 });
    apply(
        &mut w,
        WorldEvent::Create(Spawn::standing(
            NPC,
            0x2000_0003,
            MapPoint::new(0.0, 0.0, 0),
        )),
    );
    let mut facings = DrawnFacings::default();
    let mut step = |w: &mut World, apply: &mut dyn FnMut(&mut World, WorldEvent)| {
        apply(w, WorldEvent::Advance { delta_ms: STEP_MS });
        let snap = w.snapshot(&NoGround);
        let direction = snap.agent(NPC).expect("the npc").direction;
        let mut frames = vec![frame(NPC.0, direction)];
        facings.ease(&snap, &mut frames, DT);
        (frames[0].state, frames[0].placement.facing)
    };
    step(&mut w, &mut apply);
    let turn = |target_angle: f32| WorldEvent::UpdateRotation {
        agent: NPC,
        target_angle,
        rate: FRAC_PI_2,
    };

    apply(&mut w, turn(FRAC_PI_2));
    let states: Vec<_> = (0..30).map(|_| step(&mut w, &mut apply).0).collect();
    assert!(
        states.iter().all(|s| *s == Some(TURN_CCW_STATE)),
        "{states:?}"
    );
    let mut last = (None, EAST);
    for _ in 0..90 {
        last = step(&mut w, &mut apply);
    }
    assert_eq!(last.0, None, "settled");
    assert!(last.1[1] > 0.99, "facing north: {:?}", last.1);

    apply(&mut w, turn(0.0));
    let states: Vec<_> = (0..30).map(|_| step(&mut w, &mut apply).0).collect();
    assert!(
        states.iter().all(|s| *s == Some(TURN_CW_STATE)),
        "{states:?}"
    );
}

/// Through the drawn set: a new agent is drawn at its simulated facing at once;
/// then the player (1) and a remote agent (2) turned the same way ease
/// identically, and an agent no longer drawn is forgotten.
///
/// Fails if `ease` copies the simulation's direction: the turned frames face
/// north at once.
#[test]
fn the_drawn_set_eases_every_agent_alike_and_seeds_new_ones() {
    let north = cos_sin(FRAC_PI_2);
    let mut facings = DrawnFacings::default();
    let snap = |d: [f32; 2]| WorldSnapshot {
        agents: vec![row(1, d), row(2, d)],
        ..WorldSnapshot::default()
    };
    let mut frames = vec![frame(1, EAST), frame(2, EAST)];
    facings.ease(&snap(EAST), &mut frames, DT);
    assert_eq!(frames[0].placement.facing, EAST, "seeded, no ease");

    let mut frames = vec![frame(1, north), frame(2, north)];
    facings.ease(&snap(north), &mut frames, DT);
    let (player, remote) = (frames[0].placement.facing, frames[1].placement.facing);
    assert_eq!(player, remote);
    assert_ne!(player, north, "eased, not snapped");
    assert_eq!(frames[0].state, Some(TURN_CCW_STATE));

    let only_one = WorldSnapshot {
        agents: vec![row(1, north)],
        ..WorldSnapshot::default()
    };
    let mut frames = vec![frame(1, north)];
    facings.ease(&only_one, &mut frames, DT);
    assert!(facings.get(2).is_none(), "agent 2 forgotten");
}

/// Run speed, units per second, and how far it moves in one frame.
const RUN_SPEED: f32 = 288.0;
const RUN_STEP: f32 = RUN_SPEED * DT;

/// From rest the animation velocity reads
/// 144 on the first frame the point moves and 216 on the second (half of
/// itself and half of the leg's each frame), and a frame where the point
/// did not move zeroes it at once.
///
/// Fails if the leg velocity is taken as is: 288 on the first frame.
#[test]
fn the_animation_velocity_ramps_by_halves_and_stops_at_once() {
    let mut anim = super::AnimVelocity::spawn([0.0, 0.0]);
    let mut x = 0.0;
    let mut speeds = Vec::new();
    for _ in 0..3 {
        x += RUN_STEP;
        anim.advance([x, 0.0], [RUN_SPEED, 0.0]);
        speeds.push(anim.velocity()[0]);
    }
    assert_eq!(speeds, [144.0, 216.0, 252.0]);
    anim.advance([x, 0.0], [RUN_SPEED, 0.0]);
    assert_eq!(anim.velocity(), [0.0, 0.0], "the point did not move");
}

/// Through the drawn set: a run from rest picks the slow-table state on its
/// first moving frame (144 < 150), the run state once the velocity has
/// caught up, and the idle (`None`) the first frame the drawn point stands.
///
/// Fails if `ease` reads the row's velocity: the run state from the first
/// frame.
#[test]
fn a_run_from_rest_walks_first_and_idles_the_frame_it_stops() {
    use crate::world::{Posture, movement_animation};
    let mut facings = DrawnFacings::default();
    let moving = |x: f32| WorldSnapshot {
        agents: vec![AgentSnapshot {
            point: MapPoint::new(x, 0.0, 0),
            velocity: [RUN_SPEED, 0.0],
            moving: true,
            ..row(1, EAST)
        }],
        ..WorldSnapshot::default()
    };
    let walk = movement_animation(EAST, [RUN_SPEED / 2.0, 0.0], Posture::default());
    let run = movement_animation(EAST, [RUN_SPEED, 0.0], Posture::default());
    assert_ne!(walk, run, "two tables");
    let mut states = Vec::new();
    let mut x = 0.0;
    for _ in 0..12 {
        let mut frames = vec![frame(1, EAST)];
        facings.ease(&moving(x), &mut frames, DT);
        states.push(frames[0].state);
        x += RUN_STEP;
    }
    assert_eq!(states[0], None, "seeded standing");
    assert_eq!(states[1], walk, "144 u/s: the slow table");
    assert_eq!(states[11], run, "caught up");
    let mut frames = vec![frame(1, EAST)];
    facings.ease(&moving(x - RUN_STEP), &mut frames, DT);
    assert_eq!(frames[0].state, None, "stood still: idle at once");
}

/// A crippled agent limps. The default animation select
/// moves an agent whose status word holds `0x08` (Crippled's `0x0A`) on
/// table: state 29 ahead, whatever its speed; the rear
/// sectors stay 20/18/19, and a word without the bit runs as before.
///
/// Fails if `ease_with` ignores the status: the run state.
#[test]
fn a_crippled_agent_moves_on_the_crippled_table() {
    use super::STATUS_CRIPPLED;
    const CRIPPLED_AHEAD: u8 = 29;
    const BACKING_UP: u8 = 18;
    const CRIPPLED_WORD: u32 = 0x0A;
    let moving = |x: f32, vx: f32| WorldSnapshot {
        agents: vec![AgentSnapshot {
            point: MapPoint::new(x, 0.0, 0),
            velocity: [vx, 0.0],
            moving: true,
            ..row(1, EAST)
        }],
        ..WorldSnapshot::default()
    };
    let run = |status: u32, step: f32| {
        let mut facings = DrawnFacings::default();
        let mut x = 0.0;
        let mut state = None;
        for _ in 0..12 {
            let mut frames = vec![frame(1, EAST)];
            facings.ease_with(&moving(x, step / DT), &mut frames, (DT, &|_| status));
            state = frames[0].state;
            x += step;
        }
        state
    };
    assert_eq!(CRIPPLED_WORD & STATUS_CRIPPLED, STATUS_CRIPPLED);
    assert_eq!(run(CRIPPLED_WORD, RUN_STEP), Some(CRIPPLED_AHEAD));
    assert_eq!(
        run(CRIPPLED_WORD, RUN_STEP / 2.0),
        Some(CRIPPLED_AHEAD),
        "slow too"
    );
    assert_eq!(
        run(CRIPPLED_WORD, -RUN_STEP),
        Some(BACKING_UP),
        "rear sectors"
    );
    // Bleeding (`0x03`) and every condition (`0x02`): not the bit.
    assert_ne!(run(0x03, RUN_STEP), Some(CRIPPLED_AHEAD));
    assert_eq!(run(0, RUN_STEP), run(0x02, RUN_STEP));
}
