//! The cross-fade and the loop seam, on a bone-less synthetic skeleton.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "test fixtures over literal bytes; the weights are exact f32"
)]

use eden_assets::model::{
    SEQUENCE_FLAG_NO_CROSSFADE, SEQUENCE_FLAG_ONE_SHOT, SKELETON_HEADER_LEN, SequencePlayback,
    Skeleton,
};

use super::{
    BlendTicks, CROSSFADE_TICKS, Clip, CrossFade, SEAM_BIAS, SEAM_SCALE, SEAM_WINDOW_TICKS,
    SEQUENCE_FLAG_SAME_CLIP,
};
use crate::agent_model::tests::{put32, seq_chunk, seq_record};

/// A `0x0FA1` chunk with `(id, start, end)` sequences, local, looping from
/// their start.
fn skeleton_bytes(rows: &[(u32, i32, i32)]) -> Vec<u8> {
    let records: Vec<_> = rows
        .iter()
        .map(|&(id, start, end)| seq_record(0, id, start, end))
        .collect();
    seq_chunk(&records)
}

/// Sequence 0 "run" and 1 "idle", each 1 s long (well past the seam
/// minimum); 2 "short", 0.1 s.
const RUN: u32 = 0;
const IDLE: u32 = 1;
const SHORT: u32 = 2;
const RUN_START: i32 = 100_000;
const IDLE_START: i32 = 300_000;
const SHORT_START: i32 = 500_000;
const CLIP_TICKS: i32 = 100_000;
const SHORT_TICKS: i32 = 10_000;
/// Half of [`CLIP_TICKS`].
const HALF_CLIP: i32 = 50_000;

fn fixture() -> Vec<u8> {
    skeleton_bytes(&[
        (1, RUN_START, RUN_START + CLIP_TICKS),
        (2, IDLE_START, IDLE_START + CLIP_TICKS),
        (3, SHORT_START, SHORT_START + SHORT_TICKS),
    ])
}

fn clip(skeleton: &Skeleton<'_>, sequence: u32, flags: u32) -> Clip {
    let play = SequencePlayback::start(skeleton.sequence(sequence).unwrap(), flags).unwrap();
    Clip {
        sequence,
        flags,
        play,
    }
}

/// The 0.1 s and 0.05 s marks, ticks.
const TENTH: i32 = 10_000;
const TWENTIETH: i32 = 5_000;

/// Run → idle on a drawn agent: the run is the outgoing clip at weight 1 the
/// moment it is replaced, 0.5 after 0.1 s, and gone at 0.2 s (the fade ends:
/// weight 0, the current clip alone). The outgoing clock moves with it.
///
/// Fails if the outgoing weight is `1 − ramp`: 0 at the switch, 1 at the end.
#[test]
fn a_switch_fades_the_outgoing_clip_out_over_two_tenths() {
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    let mut fade = CrossFade::default();
    let mut current = None;
    fade.set_sequence(&mut current, clip(&s, RUN, NO_FADE_FIRST));
    fade.animate_time(&mut current, &s, TWENTIETH);
    fade.set_sequence(&mut current, clip(&s, IDLE, 0));
    assert_eq!(fade.weight_now(), 1.0, "all run at the switch");
    assert_eq!(fade.old().unwrap().sequence, RUN);
    assert_eq!(fade.animate_time(&mut current, &s, TENTH), 0.5);
    assert_eq!(
        fade.old().unwrap().play.tick(),
        RUN_START + TWENTIETH + TENTH
    );
    assert_eq!(current.unwrap().play.tick(), IDLE_START + TENTH);
    assert_eq!(
        fade.animate_time(&mut current, &s, TENTH),
        0.0,
        "0.2 s: over"
    );
    assert_eq!(fade.weight_now(), 0.0);
}

/// The first install of a never-drawn model cuts.
const NO_FADE_FIRST: u32 = SEQUENCE_FLAG_NO_CROSSFADE;

/// A second switch 0.05 s in (the fade still weighs 0.75 ≥ 0.5) keeps the
/// original source and its timing; one 0.15 s in (0.25) restarts from the
/// clip playing then.
///
/// Fails if every switch restarts: the first case loses the run.
#[test]
fn a_switch_mid_fade_keeps_or_restarts_the_source_by_its_weight() {
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    // At exactly 0.5 the run is still kept (`0.5 > w` restarts).
    for (into, source, weight) in [
        (TWENTIETH, RUN, 0.75),
        (TENTH, RUN, 0.5),
        (TENTH + TWENTIETH, IDLE, 1.0),
    ] {
        let mut fade = CrossFade::default();
        let mut current = None;
        fade.set_sequence(&mut current, clip(&s, RUN, NO_FADE_FIRST));
        fade.set_sequence(&mut current, clip(&s, IDLE, 0));
        fade.animate_time(&mut current, &s, into);
        fade.set_sequence(&mut current, clip(&s, SHORT, 0));
        assert_eq!(fade.old().unwrap().sequence, source, "{into} ticks in");
        assert_eq!(fade.weight_now(), weight, "{into} ticks in");
        assert_eq!(current.unwrap().sequence, SHORT);
    }
}

/// `SEQUENCE_FLAG_NO_CROSSFADE` cuts: no outgoing weight, and a fade in
/// progress stops. The same clip under `0x10` only takes the new flags.
///
/// Fails if the cut keeps the fade: the outgoing clip still weighs 1.
#[test]
fn an_instant_install_cuts_and_the_same_clip_only_retakes_flags() {
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    let mut fade = CrossFade::default();
    let mut current = None;
    fade.set_sequence(&mut current, clip(&s, RUN, NO_FADE_FIRST));
    fade.set_sequence(&mut current, clip(&s, IDLE, 0));
    fade.set_sequence(&mut current, clip(&s, RUN, SEQUENCE_FLAG_NO_CROSSFADE));
    assert_eq!(fade.weight_now(), 0.0);
    assert_eq!(fade.animate_time(&mut current, &s, TENTH), 0.0);

    fade.animate_time(&mut current, &s, TENTH);
    let before = current.unwrap().play.tick();
    let same = SEQUENCE_FLAG_SAME_CLIP | SEQUENCE_FLAG_ONE_SHOT;
    fade.set_sequence(&mut current, clip(&s, RUN, same));
    let now = current.unwrap();
    assert_eq!((now.play.tick(), now.flags), (before, same));
}

/// The merge-ratio ramp's fall in the client's `f32`: `1 − f32(e) / f32(dur)`.
///
/// Fails if the ramp is in `f64`: 3 ticks in it differs.
#[test]
fn the_ramp_is_the_clients_float_division() {
    /// An elapsed time whose quotient is not exact.
    const ODD: i32 = 3;
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    let mut fade = CrossFade::default();
    let mut current = None;
    fade.set_sequence(&mut current, clip(&s, RUN, NO_FADE_FIRST));
    fade.set_sequence(&mut current, clip(&s, IDLE, 0));
    let w = fade.animate_time(&mut current, &s, ODD);
    #[allow(clippy::cast_precision_loss, reason = "the fixture's small ints")]
    let want = 1.0_f32 - (ODD as f32) / (CROSSFADE_TICKS as f32);
    assert_eq!(w.to_bits(), want.to_bits());
}

/// The loop seam: with no fade running, a looping clip within 0.1 s of its
/// start blends with its end (`0.5 − d/20000`), within 0.1 s of its end with
/// its start; in the middle, nothing. An instant or one-shot install, or a
/// clip of 0.2 s or less, has no seam.
///
/// Fails with no seam blend: the weight is 0 next to the loop point.
#[test]
fn a_looping_clip_blends_across_its_seam() {
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    let seam = |d: i32| {
        #[allow(clippy::cast_precision_loss, reason = "the fixture's small ints")]
        let q = d as f32;
        SEAM_BIAS - q / SEAM_SCALE
    };
    let mut fade = CrossFade::default();
    let mut current = Some(clip(&s, RUN, 0));
    assert_eq!(
        fade.animate_time(&mut current, &s, TWENTIETH),
        seam(TWENTIETH)
    );
    assert_eq!(
        fade.old().unwrap().play.tick(),
        RUN_START + CLIP_TICKS,
        "near the start: blended with the end"
    );
    let middle = HALF_CLIP - TWENTIETH;
    assert_eq!(fade.animate_time(&mut current, &s, middle), 0.0);
    let near_end = HALF_CLIP - SEAM_WINDOW_TICKS + TWENTIETH;
    let to_end = SEAM_WINDOW_TICKS - TWENTIETH;
    assert_eq!(fade.animate_time(&mut current, &s, near_end), seam(to_end));
    assert_eq!(
        fade.old().unwrap().play.tick(),
        RUN_START,
        "near the end: the start"
    );

    for (sequence, flags) in [
        (RUN, SEQUENCE_FLAG_NO_CROSSFADE),
        (RUN, SEQUENCE_FLAG_ONE_SHOT),
        (SHORT, 0),
    ] {
        let mut fade = CrossFade::default();
        let mut current = Some(clip(&s, sequence, flags));
        assert_eq!(
            fade.animate_time(&mut current, &s, TWENTIETH),
            0.0,
            "{sequence} {flags:#x}"
        );
    }
}

// The fade's edges.

/// The time advance keeps a fade only while `0 < elapsed <
/// duration`: a 0-tick frame right after a switch
/// ends it — the current clip alone.
///
/// Fails if only `elapsed < duration` is tested: the run still weighs 1.
#[test]
fn a_zero_tick_frame_after_a_switch_ends_the_fade() {
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    let mut fade = CrossFade::default();
    let mut current = None;
    fade.set_sequence(&mut current, clip(&s, RUN, NO_FADE_FIRST));
    fade.set_sequence(&mut current, clip(&s, IDLE, 0));
    assert_eq!(fade.animate_time(&mut current, &s, 0), 0.0);
    assert_eq!(fade.weight_now(), 0.0, "the fade is over");
}

/// The seam window is open: exactly `0x2710` ticks from
/// either end is outside it — no seam clip.
///
/// Fails if the start window is `<=`: a seam clip at 10000 ticks.
#[test]
fn the_seam_window_excludes_its_edge() {
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    let mut fade = CrossFade::default();
    let mut current = Some(clip(&s, RUN, 0));
    assert_eq!(fade.animate_time(&mut current, &s, SEAM_WINDOW_TICKS), 0.0);
    assert!(fade.old().is_none(), "10000 ticks in: no seam");
    let to_the_edge = CLIP_TICKS - SEAM_WINDOW_TICKS - SEAM_WINDOW_TICKS;
    assert_eq!(fade.animate_time(&mut current, &s, to_the_edge), 0.0);
    assert!(fade.old().is_none(), "10000 ticks from the end: no seam");
}

/// The flinch's times (the contact hit: 0.25 s blend, 0.05 s rise, 0.2 s fall).
fn flinch_ticks() -> BlendTicks {
    BlendTicks::from_seconds(0.25, 0.05, 0.2)
}

/// **THE SEQUENCE BLEND DRAWS A CLIP OVER THE CURRENT ONE, RAMPED BY
/// ITS RATIO** (the blend and the time advance's merge branch):
/// the blended clip (the outgoing slot) weighs `ratio ·
/// ramp` — 0.25 half-way up its 0.05 s rise, 0.25 half-way down
/// its 0.2 s fall — then nothing; a second blend is refused while one runs,
/// accepted after. Fails on the blend as a plain 0.2 s fade (weight 1 → 0), or
/// one blend stacked on another.
#[test]
fn a_blend_ramps_in_and_out_at_its_ratio_and_does_not_stack() {
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    let mut fade = CrossFade::default();
    let mut current = None;
    fade.set_sequence(&mut current, clip(&s, IDLE, NO_FADE_FIRST));
    assert_eq!(
        flinch_ticks(),
        BlendTicks {
            duration: 25_000,
            rise: 5_000,
            fall: 20_000
        }
    );
    assert!(fade.blend_sequence(clip(&s, RUN, 0), flinch_ticks(), 0.5));
    assert!(fade.is_merging());
    assert!(
        !fade.blend_sequence(clip(&s, SHORT, 0), flinch_ticks(), 0.5),
        "one blend at a time"
    );
    assert_eq!(fade.animate_time(&mut current, &s, 2_500), 0.25, "rising");
    assert_eq!(fade.old().unwrap().sequence, RUN);
    assert_eq!(fade.animate_time(&mut current, &s, 12_500), 0.25, "falling");
    assert_eq!(
        fade.animate_time(&mut current, &s, 10_000),
        0.0,
        "0.25 s: over"
    );
    assert!(!fade.is_merging());
    assert_eq!(current.unwrap().sequence, IDLE, "the current clip stays");
    assert!(
        !fade.blend_sequence(
            clip(&s, RUN, 0),
            BlendTicks::from_seconds(0.1, 0.1, 0.1),
            0.5
        ),
        "ramps past the blend (the client refuses them)"
    );
    assert!(fade.blend_sequence(clip(&s, RUN, 0), flinch_ticks(), 0.8));
}

/// **A SWITCH DURING A BLEND TAKES THE MERGE FADE** (the sequence set): the
/// clip playing becomes the outgoing one at `1 − r`, over `r · 0.2 · 100000`
/// ticks (truncated), the elapsed time kept; an instant install ends the blend.
/// Fails on the plain 0.2 s restart, or the merge left on after a cut.
#[test]
fn a_switch_during_a_blend_takes_the_merge_fade() {
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    let mut fade = CrossFade::default();
    let mut current = None;
    fade.set_sequence(&mut current, clip(&s, IDLE, NO_FADE_FIRST));
    assert!(fade.blend_sequence(clip(&s, RUN, 0), flinch_ticks(), 0.5));
    // 0.0025 s in: r = 0.5 · 0.5 = 0.25 < 0.5.
    assert_eq!(fade.animate_time(&mut current, &s, 2_500), 0.25);
    fade.set_sequence(&mut current, clip(&s, SHORT, 0));
    assert_eq!(
        fade.old().unwrap().sequence,
        IDLE,
        "the clip playing goes out"
    );
    assert_eq!(current.unwrap().sequence, SHORT);
    // `dur = 0.25 · 0.2 · 100000 = 5000`, elapsed 2500 kept: half-way down
    // from `1 − r = 0.75`.
    assert_eq!(fade.weight_now(), 0.375);
    assert!(fade.is_merging());
    fade.set_sequence(&mut current, clip(&s, RUN, NO_FADE_FIRST));
    assert!(!fade.is_merging(), "an instant install ends it");
    assert_eq!(fade.weight_now(), 0.0);
}

/// The client blends the seam only for a clip with no intro (`loop_offset`
/// zero); a clip that loops from a later loop point never blends, near its end
/// or its loop point.
///
/// Fails if the `loop_offset` test is dropped.
#[test]
#[allow(
    clippy::integer_division,
    reason = "an intro of a whole fifth of the clip"
)]
fn a_clip_with_an_intro_has_no_seam() {
    let mut bytes = skeleton_bytes(&[(1, RUN_START, RUN_START + CLIP_TICKS)]);
    // The row's `loop_offset` (after the id, start, end and the two event
    // bytes): an intro of a fifth of the clip.
    let at = SKELETON_HEADER_LEN + 1 + 12 + 2;
    put32(&mut bytes, at, u32::try_from(CLIP_TICKS / 5).unwrap());
    let s = Skeleton::parse(&bytes).unwrap();
    assert_eq!(
        s.sequence(RUN).unwrap().loop_offset(),
        u32::try_from(CLIP_TICKS / 5).unwrap()
    );
    let mut fade = CrossFade::default();
    let mut current = Some(clip(&s, RUN, 0));
    assert_eq!(
        fade.animate_time(&mut current, &s, TWENTIETH),
        0.0,
        "near the start"
    );
    let near_end = CLIP_TICKS - TWENTIETH * 2;
    assert_eq!(
        fade.animate_time(&mut current, &s, near_end),
        0.0,
        "near the end"
    );
}
