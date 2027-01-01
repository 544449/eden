//! The mixer's reverb bus wiring, on made-up voices.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sample counts"
)]

use std::sync::Arc;

use rtrb::RingBuffer;

use super::{Command, MixSource, SlotInput};
use crate::device::room_send_millibels;
use crate::reverb_dsp::ReverbParams;

const RATE: u32 = 48_000;
/// Frames of silence before the click.
const LEAD: usize = 2400;
/// The interleaved stereo samples of 0.2 s.
const FIFTH_OF_A_SECOND: usize = 19_200;

/// A stone-hall-like listener.
const HALL: ReverbParams = ReverbParams {
    room: 0.35,
    room_hf: 0.9,
    room_lf: 1.0,
    decay_time: 2.0,
    decay_hf_ratio: 0.8,
    reflections: 0.5,
    reflections_delay: 0.02,
    reverb: 0.6,
    reverb_delay: 0.03,
    diffusion: 1.0,
    taps: None,
};

/// One click (a 4-frame mono burst) through the mixer with the given room
/// send and listener; the output's energy after the click's dry part.
fn tail_energy(send: Option<f32>, listener: Option<ReverbParams>) -> f64 {
    let (mut commands, rx) = RingBuffer::new(64);
    let (tx, _ended) = RingBuffer::new(64);
    let mut mix = MixSource::new(rx, tx);
    mix.set_out_rate(RATE);
    if let Some(p) = listener {
        let _ = commands.push(Command::Listener(p));
    }
    // 50 ms of silence (the send glides up meanwhile), then the click.
    let mut click = vec![0.0_f32; LEAD];
    click.extend([1.0_f32; 4]);
    let click: Arc<[f32]> = Arc::from(click);
    let _ = commands.push(Command::Play {
        slot: 0,
        input: SlotInput::Pcm(click),
        channels: 1,
        rate: RATE,
        pitch: 1.0,
        looping: false,
        left: 1.0,
        right: 1.0,
        lowpass_hz: None,
    });
    if let Some(gain) = send {
        let _ = commands.push(Command::RoomSend { slot: 0, gain });
    }
    // Interleaved stereo: skip the lead, the click and a few frames.
    let samples: Vec<f32> = mix.by_ref().take(FIFTH_OF_A_SECOND).collect();
    samples
        .iter()
        .skip(2 * (LEAD + 64))
        .map(|&s| f64::from(s * s))
        .sum()
}

/// **A POSITIONAL VOICE'S ROOM SEND RINGS THROUGH THE ONE BUS; WITHOUT A
/// SEND OR A ROOM THE OUTPUT IS THE DRY MIX** -- a click sent into a hall
/// leaves a tail after its dry part ends; the same click with no send, or
/// with the listener off, leaves exact silence. Catches the wet bus not summed
/// into the output, a send that ignores its gain, or a bus that leaks with EAX
/// off.
#[test]
fn a_room_send_rings_through_the_one_bus_and_none_stays_dry() {
    let wet = tail_energy(Some(1.0), Some(HALL));
    assert!(wet > 1.0e-6, "no tail: {wet}");
    assert_eq!(tail_energy(None, Some(HALL)), 0.0);
    assert_eq!(tail_energy(Some(1.0), Some(ReverbParams::OFF)), 0.0);
    assert_eq!(tail_energy(Some(1.0), None), 0.0);
}

/// **THE ROOM SEND IS THE CATEGORY'S `Effects` LESS 1.5 × THE OCCLUSION,
/// FOR POSITIONAL VOICES WITH EAX ON** -- off (-10000) for a 2-D voice or
/// with EAX off; clamped to -10000..=0. Catches a send for 2-D voices (UI,
/// music), occlusion not cutting the send, or a send with EAX off.
#[test]
fn the_room_send_follows_effects_and_occlusion() {
    assert_eq!(room_send_millibels(true, true, -300, 0), -300);
    assert_eq!(room_send_millibels(true, true, -300, -1000), -1800);
    assert_eq!(room_send_millibels(true, true, 0, -9000), -10_000);
    assert_eq!(room_send_millibels(true, false, 0, 0), -10_000);
    assert_eq!(room_send_millibels(false, true, 0, 0), -10_000);
}
