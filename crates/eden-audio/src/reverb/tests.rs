//! The listener reverb rules, on made-up presets.

#![allow(clippy::float_cmp, reason = "exact client arithmetic on literals")]

use eden_assets::sound::reverb::{Reverb, ReverbTable};

use super::{ListenerReverb, MAX_SOURCES, blend};
use crate::engine::SoundHandle;
use crate::mixer::millibels_to_range;

/// A two-preset table: 0 a quiet room, 1 a stone hall.
fn table() -> ReverbTable {
    ReverbTable::parse(
        b"[Quiet]\nRoomEffect=-10000\nRoomEffectHF=-10000\n\
          [Hall]\nRoomEffect=-700\nDecayTime=3.0\nReverb=-500\nAirAbsorptionHF=-5.0\n",
    )
}

fn hall() -> Reverb {
    *table().get(1).expect("the hall")
}

/// **THE BLEND IS EACH FIELD'S BASE PLUS THE WEIGHTED OFFSETS** -- one
/// full-volume source is its preset; at half volume (-602 mB) each field
/// sits halfway from its base (millibels from -10000, each term truncated;
/// decay from 0.1; air absorption from -100); two full-volume sources
/// overshoot and the clamp bounds them; a fifth source is not counted.
/// Catches normalised weights (two sources averaging), a 0 base for every
/// field, rounding instead of truncation, or no source cap.
#[test]
fn the_blend_is_each_fields_base_plus_the_weighted_offsets() {
    let hall = hall();
    assert_eq!(blend([(&hall, 0)]), hall.clamped());
    let w = millibels_to_range(-602);
    let blended = blend([(&hall, -602)]);
    #[expect(clippy::cast_possible_truncation, reason = "the client's truncation")]
    let room = -10_000 + (w * 9300.0) as i32;
    assert_eq!(blended.room, room);
    assert!(
        (blended.decay_time - (0.1 + w * 2.9)).abs() < 1e-6,
        "{}",
        blended.decay_time
    );
    assert!((blended.air_absorption_hf - (-100.0 + w * 95.0)).abs() < 1e-4);
    let twice = blend([(&hall, 0), (&hall, 0)]);
    assert_eq!(twice.room, 0, "-10000 + 2 x 9300, clamped");
    assert_eq!(twice.reverb, 2000, "-10000 + 2 x 9500, clamped");
    let quiet = *table().get(0).expect("quiet");
    let five = [(&quiet, 0); MAX_SOURCES].into_iter().chain([(&hall, 0)]);
    assert_eq!(blend(five).room, -10_000, "the fifth is not counted");
}

/// **THE REVERB FOLLOWS THE SOURCE LIST** -- EAX on installs the default
/// listener and pushes it; a registered source's preset pushes once and
/// not again while it holds; a re-registered source moves to the tail
/// (out of the first four); a gone sound leaves the list; with no source
/// the listener keeps what it had; a source naming no preset is passed
/// over; with EAX off the blend runs but nothing is pushed, and switching
/// it off pushes the silent room. Catches reverb by map or by nearest emitter,
/// the newest sources blended first, a reset when the sources go, or a push
/// every update.
#[test]
fn the_reverb_follows_the_source_list() {
    let h = SoundHandle::from_raw;
    let mut reverb = ListenerReverb::new(table());
    let mut live: Vec<(SoundHandle, Option<i32>)> = Vec::new();
    let update = |reverb: &mut ListenerReverb, live: &[(SoundHandle, Option<i32>)], eax: bool| {
        reverb.update(eax, |s| {
            live.iter().find(|(l, _)| *l == s).map(|&(_, p)| (p, 0))
        })
    };
    assert_eq!(update(&mut reverb, &live, true), Some(Reverb::DEFAULT));
    assert_eq!(update(&mut reverb, &live, true), None);
    live.push((h(1), Some(1)));
    reverb.register(h(1));
    assert_eq!(update(&mut reverb, &live, true), Some(hall().clamped()));
    assert_eq!(update(&mut reverb, &live, true), None, "held: no push");
    for n in 2..=5 {
        live.push((h(n), Some(0)));
        reverb.register(h(n));
    }
    reverb.register(h(1));
    assert_eq!(reverb.sources(), [h(2), h(3), h(4), h(5), h(1)]);
    let quiet = update(&mut reverb, &live, true).expect("the four quiet ones");
    assert_eq!(
        quiet.room, -10_000,
        "the hall, fifth in the list, is not counted"
    );
    live.retain(|(s, _)| *s == h(1));
    assert_eq!(update(&mut reverb, &live, true), Some(hall().clamped()));
    assert_eq!(reverb.sources(), [h(1)], "the gone ones left");
    live.clear();
    assert_eq!(update(&mut reverb, &live, true), None);
    assert_eq!(*reverb.current(), hall().clamped(), "kept with no source");
    live.push((h(9), Some(77)));
    reverb.register(h(9));
    assert_eq!(update(&mut reverb, &live, true), None, "no preset 77");
    assert_eq!(update(&mut reverb, &live, false), Some(Reverb::OFF));
    live.push((h(10), Some(1)));
    reverb.register(h(10));
    assert_eq!(update(&mut reverb, &live, false), None, "EAX off: no push");
    assert_eq!(*reverb.current(), hall().clamped());
}

/// **THE GLOBAL OCCLUSION CAP RAMPS AS A VOLUME SCALE** -- none at first;
/// the script's `EAX_OCCLUSION (0.5, 1000)` ramps it to -602 mB over a
/// second. Catches the opcode ignored, or applied at once.
#[test]
fn the_global_occlusion_cap_ramps_as_a_volume_scale() {
    let mut reverb = ListenerReverb::default();
    reverb.update_global_occlusion(0);
    assert_eq!(reverb.global_occlusion_millibels(), 0);
    reverb.scale_global_occlusion(0.5, 1000, 100);
    reverb.update_global_occlusion(600);
    let mid = reverb.global_occlusion_millibels();
    assert!(-602 < mid && mid < 0, "{mid}");
    reverb.update_global_occlusion(1100);
    assert_eq!(reverb.global_occlusion_millibels(), -602);
}
