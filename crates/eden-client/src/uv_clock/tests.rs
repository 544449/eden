#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "test fixtures; the compared values are exact"
)]

use std::sync::Arc;

use eden_assets::animation::Vec3Key;
use eden_assets::animation::tex_anim::{TEX_ANIM_GLOBAL_CLOCK, TexAnim};
use eden_assets::model::{SKELETON_HEADER_LEN, SKELETON_VERSION, SequencePlayback, Skeleton};

use eden_particles::clock::{FOLIAGE_JITTER, PROP_JITTER};

use super::{Placed, UvClocks};
use crate::part_stages::{
    PartArg, PartArgRef, PartChannel, PartStage, PartStages, PartTexCoord, UvAnims,
};

/// A `0x0FA1` payload with one sequence, `[start, end)`, no intro.
fn skeleton(start: i32, end: i32) -> Vec<u8> {
    let mut bytes = vec![0_u8; SKELETON_HEADER_LEN];
    bytes[0..4].copy_from_slice(&SKELETON_VERSION.to_le_bytes());
    bytes[0x18..0x1C].copy_from_slice(&1_u32.to_le_bytes());
    bytes.push(0); // animation file: this one
    bytes.extend_from_slice(&7_u32.to_le_bytes());
    bytes.extend_from_slice(&start.to_le_bytes());
    bytes.extend_from_slice(&end.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&0.0_f32.to_le_bytes());
    bytes
}

fn seed(start: i32, end: i32) -> Option<SequencePlayback> {
    let bytes = skeleton(start, end);
    let parsed = Skeleton::parse(&bytes).expect("a one-sequence skeleton");
    SequencePlayback::default_for_prop(&parsed)
}

/// One textured stage on UV set 0 reading slot 0 (sequence time) and one
/// reading slot 1 (global clock), both scrolling `u` by one per 100 000
/// ticks.
fn stages(seed: Option<SequencePlayback>) -> PartStages {
    let keys = vec![
        Vec3Key {
            tick: 0,
            value: [0.0; 3],
        },
        Vec3Key {
            tick: 100_000,
            value: [1.0, 0.0, 0.0],
        },
    ];
    let channel = |flags| TexAnim {
        base: [0.0; 3],
        flags,
        id: 0,
        translate: keys.clone(),
        scale: vec![],
    };
    let op = PartChannel {
        d3d_op: 2,
        arg1: PartArgRef {
            source: PartArg::Texture,
            complement: false,
        },
        arg2: PartArgRef {
            source: PartArg::Current,
            complement: false,
        },
    };
    let stage = |transform| PartStage {
        colour: op,
        alpha: op,
        slot: Some(0),
        tex_coord: PartTexCoord::Uv(0),
        plate: false,
        blit: None,
        transform: Some(transform),
        matrix: true,
        address: crate::part_stages::StageAddress::WRAP,
    };
    PartStages {
        stages: vec![stage(0), stage(1)],
        textures: vec![Some(1)],
        multi_pass: false,
        tfactor_halved: false,
        uv_anims: Some(UvAnims {
            anims: Arc::from(vec![channel(0), channel(TEX_ANIM_GLOBAL_CLOCK)]),
            ramps: Arc::from(Vec::new()),
            constants: Arc::default(),
            seed,
        }),
        tfactor_track: None,
        later: Vec::new(),
    }
}

/// `u`'s translation of stage `k` this frame.
fn scroll(stages: &PartStages, clocks: &UvClocks, clock: usize, k: usize) -> f32 {
    stages.uv_transforms(clocks.global_ticks(), clocks.sequence_tick(clock))[k]
        .expect("an animated stage")[2]
}

const BOX: ([f32; 3], [f32; 3]) = ([0.0; 3], [1.0; 3]);

/// **Two instances of one model scroll at their own sequence times**: one
/// started on a later frame reads a different sequence-time phase, while the
/// global-clock stage reads the same matrix in both. Fails with the sequence
/// channel on the global clock (one phase for every instance), or the global
/// channel on the instance clock.
#[test]
fn two_instances_scroll_at_their_own_sequence_time() {
    let part = stages(seed(0, 400_000));
    let mut clocks = UvClocks::default();
    let early = clocks.clock_for(Placed::Prop(3), part.sequence_seed(), BOX);
    for _ in 0..30 {
        clocks.advance(1.0 / 60.0, |_, _| true);
    }
    let late = clocks.clock_for(Placed::Prop(4), part.sequence_seed(), BOX);
    for _ in 0..30 {
        clocks.advance(1.0 / 60.0, |_, _| true);
    }
    assert!(clocks.sequence_tick(early) > clocks.sequence_tick(late));
    assert_ne!(
        scroll(&part, &clocks, early, 0),
        scroll(&part, &clocks, late, 0),
        "sequence time differs per instance"
    );
    assert_eq!(
        scroll(&part, &clocks, early, 1),
        scroll(&part, &clocks, late, 1),
        "the global clock is shared"
    );
}

/// **A sequence-time channel restarts with its sequence**: a new sequence
/// restarts the clock at its start, so the scroll returns to its first key; the
/// global channel does not move back. Fails when the restart is ignored, or
/// resets the global clock too.
#[test]
fn a_sequence_channel_restarts_with_its_sequence() {
    let part = stages(seed(0, 400_000));
    let mut clocks = UvClocks::default();
    let clock = clocks.clock_for(Placed::Prop(0), part.sequence_seed(), BOX);
    for _ in 0..60 {
        clocks.advance(1.0 / 60.0, |_, _| true);
    }
    let (moved, global) = (
        scroll(&part, &clocks, clock, 0),
        scroll(&part, &clocks, clock, 1),
    );
    assert!(moved > -0.5, "it scrolled: {moved}");
    clocks.restart(Placed::Prop(0), part.sequence_seed());
    assert_eq!(
        scroll(&part, &clocks, clock, 0),
        -0.5,
        "back to the first key"
    );
    assert_eq!(
        scroll(&part, &clocks, clock, 1),
        global,
        "the global clock runs on"
    );
}

/// Frame lengths that are not constant, so jittered instances drift apart.
const DTS: [f32; 10] = [
    0.016, 0.017, 0.0165, 0.02, 0.015, 0.018, 0.016, 0.019, 0.0172, 0.0168,
];

/// The animation step, written out: `(long)(dt * jitter * 100000.0f)`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the truncation IS the client's conversion"
)]
fn ticks(dt: f32, jitter: f32) -> i32 {
    (dt * jitter * 100_000.0_f32) as i32
}

/// **Two map props with different jitter indices drift apart exactly as the
/// tick arithmetic predicts**: each frame's `dt` times
/// `PROP_JITTER[(frame + prop index) % 7]`, truncated, summed from the frame
/// after the first. Fails with no jitter (one shared clock), the table indexed
/// by the prop alone, rounding instead of truncating, or the jitter applied
/// after the truncation.
#[test]
fn two_props_drift_by_the_jittered_truncated_ticks() {
    let seed = seed(0, 100_000_000);
    let mut clocks = UvClocks::default();
    let a = clocks.clock_for(Placed::Prop(2), seed, BOX);
    let b = clocks.clock_for(Placed::Prop(5), seed, BOX);
    for dt in DTS {
        clocks.advance(dt, |_, _| true);
    }
    let expect = |index: usize| -> i32 {
        DTS.iter()
            .enumerate()
            .skip(1)
            .map(|(frame, &dt)| ticks(dt, PROP_JITTER[(frame + index) % 7]))
            .sum()
    };
    assert_eq!(clocks.sequence_tick(a), expect(2));
    assert_eq!(clocks.sequence_tick(b), expect(5));
    assert_ne!(
        clocks.sequence_tick(a),
        clocks.sequence_tick(b),
        "they drift"
    );
}

/// **A scene model animated at a scaled `dt` (Chapter 1's sky,
/// `dt * 0.05`) steps its sequence clock by the scaled, truncated ticks, and the
/// global model clock does not change**: the rated clock's time is the sum of
/// `(long)(dt * 0.05 * 100000)` from the frame after the first, an unrated scene
/// clock's is the plain sum, and the global ticks equal a run with no rate set.
/// Fails when `set_rate` does not reach `advance` (the plain sum), or the rate
/// is applied to the global clock (its ticks scaled too).
#[test]
fn a_rated_scene_clock_steps_by_the_scaled_dt_and_the_global_clock_does_not() {
    let seed = seed(0, 100_000_000);
    let mut clocks = UvClocks::default();
    let sky = clocks.clock_for(Placed::Scene(3), seed, BOX);
    let backdrop = clocks.clock_for(Placed::Scene(0), seed, BOX);
    assert!(clocks.set_rate(Placed::Scene(3), 0.05));
    assert!(
        !clocks.set_rate(Placed::Scene(9), 0.05),
        "no clock, no rate"
    );
    let mut unrated = UvClocks::default();
    let _ = unrated.clock_for(Placed::Scene(3), seed, BOX);
    for dt in DTS {
        clocks.advance(dt, |_, _| true);
        unrated.advance(dt, |_, _| true);
    }
    let scaled: i32 = DTS.iter().skip(1).map(|&dt| ticks(dt, 0.05)).sum();
    let plain: i32 = DTS.iter().skip(1).map(|&dt| ticks(dt, 1.0)).sum();
    assert_eq!(clocks.sequence_tick(sky), scaled);
    assert_eq!(clocks.sequence_tick(backdrop), plain);
    assert_ne!(scaled, plain);
    assert_eq!(clocks.global_ticks(), unrated.global_ticks());
}

const OTHER_BOX: ([f32; 3], [f32; 3]) = ([5.0; 3], [6.0; 3]);

/// **Scattered props take the foliage table and its counter**: the counter
/// starts at the frame and is bumped before each prop advanced, so the k-th
/// advanced prop reads `FOLIAGE_JITTER[(frame + k) & 3]` -- and a culled
/// prop does not bump it, so the next one takes its entry. Fails with the prop
/// table or its `(frame + index) % 7` rule, the ordinal from 0, or a culled
/// prop counted.
#[test]
fn scattered_props_take_the_foliage_table_by_advance_order() {
    let seed = seed(0, 100_000_000);
    let mut clocks = UvClocks::default();
    let first = clocks.clock_for(Placed::Foliage(40), seed, OTHER_BOX);
    let second = clocks.clock_for(Placed::Foliage(7), seed, BOX);
    // Frame 3 culls the first; the second is then the first advanced.
    let culled = 3;
    for (frame, dt) in DTS.into_iter().enumerate() {
        clocks.advance(dt, |_, bounds| frame != culled || bounds != OTHER_BOX);
    }
    let (mut want_first, mut want_second) = (0_i32, 0_i32);
    for (frame, &dt) in DTS.iter().enumerate().skip(1) {
        let entry = |k: usize| FOLIAGE_JITTER[(frame + k) & 3];
        if frame == culled {
            want_second += ticks(dt, entry(1));
        } else {
            want_first += ticks(dt, entry(1));
            want_second += ticks(dt, entry(2));
        }
    }
    assert_eq!(clocks.sequence_tick(first), want_first);
    assert_eq!(clocks.sequence_tick(second), want_second);
}

/// **A culled instance's sequence time pauses** (the client animates its
/// visible props only); the global clock does not. Fails when culled props
/// advance, or the global clock pauses with them.
#[test]
fn a_culled_instance_pauses_its_sequence_time() {
    let part = stages(seed(0, 400_000));
    let mut clocks = UvClocks::default();
    let clock = clocks.clock_for(Placed::Prop(0), part.sequence_seed(), BOX);
    clocks.advance(1.0 / 60.0, |_, _| true);
    clocks.advance(1.0 / 60.0, |_, _| true);
    let (tick, global) = (clocks.sequence_tick(clock), clocks.global_ticks());
    clocks.advance(1.0 / 60.0, |_, _| false);
    assert_eq!(clocks.sequence_tick(clock), tick);
    assert!(clocks.global_ticks() > global);
}

/// **Held frames are one frame**: a clock held again at the same second
/// stands, and one made in between comes up to it. A frame that runs, or
/// another second, steps them again.
///
/// Without `again` in `hold`, the second held frame moves on.
#[test]
fn a_hold_at_the_same_second_moves_nothing() {
    let part = stages(seed(0, 400_000));
    let mut clocks = UvClocks::default();
    let old = clocks.clock_for(Placed::Scene(0), part.sequence_seed(), BOX);
    clocks.hold(1.5);
    let held = clocks.sequence_tick(old);
    assert!(held > 0);
    clocks.hold(1.5);
    assert_eq!(clocks.sequence_tick(old), held, "held again");
    let new = clocks.clock_for(Placed::Scene(1), part.sequence_seed(), BOX);
    clocks.hold(1.5);
    assert_eq!(
        [old, new].map(|clock| clocks.sequence_tick(clock)),
        [held; 2],
        "one made since"
    );
    clocks.hold(0.5);
    assert_ne!(clocks.sequence_tick(old), held, "another second");
}

/// **A frame that is not held plays on**: 1666 ticks for a 60th of a second,
/// from where the clock stands, whether it was never held, held once or held
/// twice before. The window holds none.
///
/// If `advance` returned while `held` is set, the held two would stand.
#[test]
fn a_frame_that_is_not_held_plays_on() {
    let part = stages(seed(0, 400_000));
    let run = |holds: usize| {
        let mut clocks = UvClocks::default();
        let clock = clocks.clock_for(Placed::Scene(0), part.sequence_seed(), BOX);
        for _ in 0..holds {
            clocks.hold(1.5);
        }
        // The first frame of a clock never held only starts it.
        clocks.advance(0.0, |_, _| true);
        let mut last = (clocks.sequence_tick(clock), clocks.global_ticks());
        for _ in 0..3 {
            clocks.advance(1.0 / 60.0, |_, _| true);
            let now = (clocks.sequence_tick(clock), clocks.global_ticks());
            assert_eq!(now.0 - last.0, 1666, "held {holds} times");
            assert!(now.1 > last.1, "held {holds} times: the global clock");
            last = now;
        }
        last
    };
    assert!(run(0).0 < run(1).0);
    assert_eq!(run(1), run(2));
}

/// The headless hold of 2^19 s (`EDEN_ANIM_T`) ends: its frames are counted.
/// An f32 remainder there no longer shrinks by a frame and never ends.
#[test]
fn a_hold_past_2_to_the_19_seconds_ends() {
    let mut clocks = UvClocks::default();
    clocks.hold(524_288.0);
    assert!(clocks.global_ticks() > 0);
}
