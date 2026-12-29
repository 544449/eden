//! Ghost lifetimes and clocks on synthetic sequences: every expected value is
//! worked from the ghost's initialize and the trigger queue (module docs).

#![allow(
    clippy::float_cmp,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "test fixtures with exact expected values"
)]

use eden_assets::model::{SKELETON_HEADER_LEN, SKELETON_VERSION, Skeleton};

use super::{
    DURATION_FOREVER, DURATION_SEQUENCE, GHOST_SEQUENCE_LOOP, GHOST_SEQUENCE_ONE_SHOT, GhostList,
};

/// 9097's one sequence: ticks `0..73333`, 0.7333 s.
const MARKER_TICKS: i32 = 73_333;
/// `f32(73333) * 1e-5f`, as the client's sequence data computes it.
const MARKER_SECONDS: f32 = 73_333.0 * 1e-5;

/// A bone-less `0x0FA1` chunk with one local sequence `0..end` (the
/// fixture `sequences/tests.rs` builds, one record).
fn one_sequence(end: i32) -> Vec<u8> {
    let mut c = vec![0u8; SKELETON_HEADER_LEN];
    c[..4].copy_from_slice(&SKELETON_VERSION.to_le_bytes());
    c[0x18..][..4].copy_from_slice(&1u32.to_le_bytes());
    c.push(0);
    c.extend_from_slice(&0xd2aa_1677_u32.to_le_bytes());
    c.extend_from_slice(&0i32.to_le_bytes());
    c.extend_from_slice(&end.to_le_bytes());
    c.extend_from_slice(&[0, 0]);
    c.extend_from_slice(&0u32.to_le_bytes());
    c.extend_from_slice(&0.0f32.to_le_bytes());
    c
}

/// A zero duration plays the sequence ONCE, clamped at its end, and the
/// ghost goes when the trigger clock reaches the sequence's length.
#[test]
fn a_zero_duration_ghost_plays_once_and_goes_at_its_length() {
    let bytes = one_sequence(MARKER_TICKS);
    let skeleton = Skeleton::parse(&bytes).unwrap();
    let mut list = GhostList::default();
    let id = list.create(
        9097,
        [1.0, 2.0, 3.0],
        DURATION_SEQUENCE,
        skeleton.sequence(0),
        MARKER_SECONDS,
    );
    let ghost = list.get(id).unwrap();
    assert_eq!(ghost.sequence_flags, GHOST_SEQUENCE_ONE_SHOT);
    assert_eq!(ghost.destroy_at(), Some(MARKER_SECONDS));
    assert_eq!(ghost.tick(), Some(0));
    assert_eq!(list.advance(0.5), []);
    assert_eq!(list.get(id).unwrap().tick(), Some(50_000));
    // Just short of the end it is still up; at the end it goes.
    assert_eq!(list.advance(MARKER_SECONDS - 0.5 - 0.01), []);
    assert_eq!(list.advance(0.01), vec![id]);
    assert!(list.get(id).is_none() && list.is_empty());
}

/// The one-shot clamps rather than wraps: a ghost kept alive past its
/// sequence (a longer duration would loop instead) holds the last tick.
#[test]
fn a_one_shot_clamps_and_a_timed_ghost_loops() {
    let bytes = one_sequence(1_000);
    let skeleton = Skeleton::parse(&bytes).unwrap();
    let mut list = GhostList::default();
    // A one-shot whose trigger is late (its length was given as 1 s).
    let once = list.create(1, [0.0; 3], DURATION_SEQUENCE, skeleton.sequence(0), 1.0);
    // A non-zero duration loops.
    let timed = list.create(2, [0.0; 3], 1.0, skeleton.sequence(0), 0.0);
    assert_eq!(list.get(timed).unwrap().sequence_flags, GHOST_SEQUENCE_LOOP);
    list.advance(0.015); // 1500 ticks into a 1000-tick sequence
    assert_eq!(list.get(once).unwrap().tick(), Some(1_000), "clamped");
    assert_eq!(list.get(timed).unwrap().tick(), Some(500), "wrapped");
}

/// `INFINITY` schedules no trigger (a flag's ghost); a NaN duration takes
/// the looping arm and schedules a trigger that never fires.
#[test]
fn forever_and_nan_durations_never_fire() {
    let mut list = GhostList::default();
    let forever = list.create(1, [0.0; 3], DURATION_FOREVER, None, 0.0);
    let nan = list.create(2, [0.0; 3], f32::NAN, None, 0.0);
    assert_eq!(list.get(forever).unwrap().destroy_at(), None);
    assert!(list.get(nan).unwrap().destroy_at().unwrap().is_nan());
    assert_eq!(list.get(nan).unwrap().sequence_flags, GHOST_SEQUENCE_LOOP);
    assert_eq!(list.advance(1.0e6), []);
    assert_eq!(list.len(), 2);
    // A model with no sequence: length 0, gone on the next advance.
    let bare = list.create(3, [0.0; 3], DURATION_SEQUENCE, None, 0.0);
    assert_eq!(list.get(bare).unwrap().tick(), None, "the rest pose");
    assert_eq!(list.advance(0.0), vec![bare]);
}

/// The trigger clock sums in `f32`: an hour-long session's clock at 1000 s, 1
/// ms frames. The marker goes on frame 751, where a `double` clock would take
/// it on frame 734.
#[test]
fn the_trigger_clock_rounds_to_f32_every_frame() {
    let mut list = GhostList::default();
    assert_eq!(list.advance(1000.0), []);
    let id = list.create(9097, [0.0; 3], DURATION_SEQUENCE, None, MARKER_SECONDS);
    let frame = (1..=2000)
        .find(|_| list.advance(0.001).contains(&id))
        .expect("it goes");
    assert_eq!(frame, 751);
}

/// A list whose clock ran for 36 hours still fires a trigger set after it:
/// at 2^17 s a 150 fps frame no longer moves an f32 clock. Started again
/// from zero, it goes within its 0.05 s.
#[test]
fn a_ghost_still_goes_after_a_day_and_a_half() {
    const FRAME: f32 = 1.0 / 150.0;
    let mut list = GhostList::default();
    assert_eq!(list.advance(131_072.0), []);
    let id = list.create(9097, [0.0; 3], 0.05, None, 0.0);
    let frame = (1..=100)
        .find(|_| list.advance(FRAME).contains(&id))
        .expect("it goes");
    assert!((7..=9).contains(&frame), "{frame}");
}

/// Destroying takes one ghost; ids are not reused.
#[test]
fn destroy_takes_one_ghost_and_ids_are_fresh() {
    let mut list = GhostList::default();
    let a = list.create(1, [0.0; 3], DURATION_FOREVER, None, 0.0);
    let b = list.create(1, [0.0; 3], DURATION_FOREVER, None, 0.0);
    assert_ne!(a, b);
    assert!(list.destroy(a));
    assert!(!list.destroy(a), "already gone");
    assert_eq!(list.iter().map(|(id, _)| id).collect::<Vec<_>>(), vec![b]);
    let c = list.create(1, [0.0; 3], DURATION_FOREVER, None, 0.0);
    assert!(c != a && c != b);
}

/// A forever ghost retired with a tail lives that long more and then goes
/// (destroy final); with no tail it goes at once (destroy start → clear). Fails
/// if retire destroys: gone at once, the ripples with it.
#[test]
fn a_retired_ghost_lives_out_its_particles_tail() {
    let mut list = GhostList::default();
    let wake = list.create(42_631, [0.0; 3], DURATION_FOREVER, None, 0.0);
    let bare = list.create(42_631, [0.0; 3], DURATION_FOREVER, None, 0.0);
    assert_eq!(list.advance(10.0), []);
    assert!(list.retire(wake, 1.5));
    assert_eq!(list.get(wake).unwrap().destroy_at(), Some(11.5));
    assert!(!list.retire(bare, 0.0));
    assert!(list.get(bare).is_none(), "no tail: gone now");
    assert_eq!(list.advance(1.0), []);
    assert!(list.get(wake).is_some(), "its particles still fade");
    assert_eq!(list.advance(0.5), vec![wake]);
    assert!(list.is_empty());
    assert!(!list.retire(wake, 1.0), "already gone");
}

/// **a water ghost following an agent stands 0.5 above the surface** (the ghost's
/// position update, flag `8`: `z = level - 0.5`, the game's up `-Z`), its frame
/// too; x and y are the agent's. A ghost without the flag keeps the located
/// height, and with no water the water ghost does too. Fails if the flag is
/// ignored: the foot's height.
#[test]
fn a_water_ghost_stands_on_the_surface() {
    const FOOT: [f32; 3] = [100.0, 200.0, -30.0];
    const LEVEL: f32 = -42.0;
    let mut list = GhostList::default();
    let water = list.create(42_631, FOOT, DURATION_FOREVER, None, 0.0);
    let dry = list.create(23_098, FOOT, DURATION_FOREVER, None, 0.0);
    for id in [water, dry] {
        list.set_follow(id, 7, None);
    }
    list.set_water(water);
    let frame = |at: [f32; 3]| {
        [
            [1.0, 0.0, 0.0, at[0]],
            [0.0, 1.0, 0.0, at[1]],
            [0.0, 0.0, 1.0, at[2]],
        ]
    };
    list.follow(Some(LEVEL), |_, _, _| Some((FOOT, Some(frame(FOOT)))));
    let get = |id| list.get(id).expect("held").clone();
    let on_water = get(water);
    assert_eq!(
        on_water.position,
        [100.0, 200.0, LEVEL - 0.5],
        "on the surface"
    );
    assert_eq!(on_water.link_frame().map(|f| f[2][3]), Some(LEVEL - 0.5));
    assert_eq!(get(dry).position, FOOT, "no flag: the agent's height");
    list.follow(None, |_, _, _| Some((FOOT, Some(frame(FOOT)))));
    assert_eq!(list.get(water).expect("held").position, FOOT, "no water");
}

/// **a ghost following its agent with no point is framed at its position**, so
/// the agent view draws it placed (`AgentScene::set_placed`) at its own clip,
/// as ghosts are animated, not as an agent whose idle plays the wading effect's
/// first clip, the moving one. A ghost followed at a point keeps what `locate`
/// gave (the frame switch off: none). Fails with no frame for the agent's
/// ghost.
#[test]
fn a_ghost_on_its_agent_is_framed_at_its_position() {
    const AT: [f32; 3] = [5.0, -6.0, 7.0];
    let mut list = GhostList::default();
    let on_agent = list.create(42_631, [0.0; 3], DURATION_FOREVER, None, 0.0);
    let at_point = list.create(9_097, [0.0; 3], DURATION_FOREVER, None, 0.0);
    list.set_follow(on_agent, 3, None);
    list.set_follow(at_point, 3, Some(0x5f19_ea9b));
    list.follow(None, |_, _, _| Some((AT, None)));
    assert_eq!(
        list.get(on_agent).expect("held").link_frame(),
        Some([
            [1.0, 0.0, 0.0, 5.0],
            [0.0, 1.0, 0.0, -6.0],
            [0.0, 0.0, 1.0, 7.0],
        ]),
        "the identity at its position"
    );
    assert_eq!(list.get(at_point).expect("held").link_frame(), None);
}

/// **every timed ghost's destruction starts the same way** (creation schedules
/// trigger `0xc` at its duration): it fires once, the scene stops its emitters
/// and hands back the particles' tail, and the ghost lives that long more, then
/// goes. Per kind: a one-shot (`DURATION_SEQUENCE`: the water splash, the walk
/// marker) at its sequence's end, a fixed duration (a flag, the collector
/// dancers) at its time; with no particles (tail 0) it goes at once, as
/// `advance` without a scene. Fails if a fired ghost vanishes with live
/// particles, fires twice at its start, or a tail-0 ghost lingers.
#[test]
fn a_timed_ghost_lives_out_its_particles_tail() {
    for (kind, duration, length) in [
        ("one-shot", super::DURATION_SEQUENCE, 2.0),
        ("fixed", 2.0, 0.0),
    ] {
        let mut list = GhostList::default();
        let g = list.create(8_398, [0.0; 3], duration, None, length);
        let stopped = std::cell::RefCell::new(Vec::new());
        let stop = |id| {
            stopped.borrow_mut().push(id);
            1.5
        };
        assert_eq!(list.advance_with(1.999, stop), [], "{kind}: before its end");
        assert_eq!(
            list.advance_with(0.001, stop),
            [g],
            "{kind}: the start fires"
        );
        assert_eq!(*stopped.borrow(), [g], "{kind}: its emitters stopped once");
        assert_eq!(
            list.get(g).and_then(super::Ghost::destroy_at),
            Some(3.5),
            "{kind}"
        );
        assert_eq!(list.advance_with(1.0, stop), [], "{kind}: still fading");
        assert!(list.get(g).is_some(), "{kind}: its particles live on");
        assert_eq!(list.advance_with(0.5, stop), [g], "{kind}: the tail ends");
        assert!(list.is_empty(), "{kind}");
        assert_eq!(stopped.borrow().len(), 1, "{kind}: one stop");
        let mut bare = GhostList::default();
        let b = bare.create(8_398, [0.0; 3], duration, None, length);
        assert_eq!(bare.advance(2.0), [b], "{kind}: no scene");
        assert!(bare.is_empty(), "{kind}: tail 0 goes at once");
    }
}
