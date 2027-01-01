//! The reverb bus's rules, on made-up parameters.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sample counts and test arithmetic"
)]

use eden_assets::sound::reverb::Reverb;

use super::{ReverbDsp, ReverbParams, Taps, rt60};

const RATE: u32 = 48_000;

/// A room with only late reverb, full levels, flat in frequency.
fn late_only(decay_time: f32) -> ReverbParams {
    ReverbParams {
        room: 1.0,
        room_hf: 1.0,
        room_lf: 1.0,
        decay_time,
        decay_hf_ratio: 1.0,
        reflections: 0.0,
        reflections_delay: 0.01,
        reverb: 1.0,
        reverb_delay: 0.01,
        diffusion: 1.0,
        taps: None,
    }
}

/// The bus's response to one click after it settled, `seconds` long.
fn impulse_response(p: &ReverbParams, seconds: f32) -> Vec<(f32, f32)> {
    super::impulse_response(p, RATE, seconds)
}

/// **THE TAIL LASTS THE DECAY TIME** -- a click through a room of decay
/// 1 s and of decay 3 s: the measured RT60 is within 20 % of each, and the
/// longer room rings about three times as long. Catches a loop gain not derived
/// from the line length and decay time (a fixed feedback), or a decay that
/// ignores the parameter.
#[test]
fn the_tail_lasts_the_decay_time() {
    let mut measured = Vec::new();
    for decay in [1.0_f32, 3.0] {
        let ir = impulse_response(&late_only(decay), decay * 2.0);
        let t = rt60(&ir, RATE as f32).expect("a tail");
        eprintln!("decay {decay} s: RT60 {t:.2} s");
        assert!((t - decay).abs() < 0.2 * decay, "decay {decay}: RT60 {t}");
        measured.push(t);
    }
    let ratio = measured.get(1).copied().unwrap_or(0.0) / measured.first().copied().unwrap_or(1.0);
    assert!((2.5..3.5).contains(&ratio), "{ratio}");
}

/// **A ROOM AT -10000 mB IS SILENT** -- the client's EAX-off listener (and
/// any listener whose room is -10000) gives exact zeros and computes
/// nothing; a room switched off fades its tail and then goes silent and
/// idle. Catches a floor of `10^(-10000/2000)` leaking a tail, or a bus that
/// keeps computing when off.
#[test]
fn a_room_at_minus_10000_is_silent() {
    let off = ReverbParams::from_listener(&Reverb::OFF);
    assert_eq!(off.room, 0.0);
    let ir = impulse_response(&off, 0.5);
    assert!(ir.iter().all(|&(l, r)| l == 0.0 && r == 0.0));
    let mut dsp = ReverbDsp::new(RATE);
    dsp.set(&late_only(2.0));
    let _ = dsp.process(1.0);
    assert!(!dsp.is_bypassed());
    dsp.set(&off);
    let mut last = (1.0, 1.0);
    for _ in 0..RATE {
        last = dsp.process(0.0);
    }
    assert_eq!(last, (0.0, 0.0));
    assert!(dsp.is_bypassed(), "idle once faded");
}

/// **A PRESET CHANGE GLIDES WITHOUT A CLICK** -- a steady 110 Hz tone
/// through an open plain, then the listener switches to a long stone hall
/// mid-tone: no output step (sample to sample) after the switch is larger
/// than twice the largest step of either steady state (the plain's before
/// the switch, the hall's once settled). Catches gains, loop gains or delays
/// set at once (the delay jump alone steps the output by the whole tap
/// difference).
#[test]
fn a_preset_change_glides_without_a_click() {
    let plains = ReverbParams {
        decay_time: 1.5,
        reflections: 0.5,
        reflections_delay: 0.007,
        reverb_delay: 0.011,
        diffusion: 0.0,
        ..late_only(1.5)
    };
    let hall = ReverbParams {
        decay_time: 7.4,
        reflections: 0.3,
        reflections_delay: 0.05,
        reverb_delay: 0.03,
        ..late_only(7.4)
    };
    let mut dsp = ReverbDsp::new(RATE);
    dsp.set(&plains);
    let tone = |i: usize| (std::f32::consts::TAU * 110.0 * i as f32 / RATE as f32).sin() * 0.2;
    let mut prev = (0.0, 0.0);
    let mut steady_step = 0.0_f32;
    let mut switch_step = 0.0_f32;
    let settle = RATE as usize * 2;
    for i in 0..settle + RATE as usize * 2 {
        if i == settle {
            dsp.set(&hall);
        }
        let out = dsp.process(tone(i));
        let step = (out.0 - prev.0).abs().max((out.1 - prev.1).abs());
        prev = out;
        if i > settle - RATE as usize && i < settle {
            steady_step = steady_step.max(step);
        } else if i >= settle {
            switch_step = switch_step.max(step);
        }
    }
    // The hall's own steady state: the tone through it for 4 s.
    let mut settled = ReverbDsp::new(RATE);
    settled.set(&hall);
    let mut hall_step = 0.0_f32;
    let mut prev = (0.0, 0.0);
    let total = RATE as usize * 4;
    for i in 0..total {
        let out = settled.process(tone(i));
        if i > total - RATE as usize {
            hall_step = hall_step.max((out.0 - prev.0).abs().max((out.1 - prev.1).abs()));
        }
        prev = out;
    }
    eprintln!(
        "largest step: plain {steady_step:.5}, hall {hall_step:.5}, after the switch \
         {switch_step:.5}"
    );
    let bound = 2.0 * steady_step.max(hall_step);
    assert!(steady_step > 0.0);
    assert!(switch_step <= bound, "{switch_step} vs {bound}");
}

/// **THE BUS STAYS INSIDE ITS CPU BUDGET** -- one second of audio at 48 kHz
/// through a full room takes under 100 ms on one core in a dev build (10 %
/// of real time; an optimised build is several times faster). Prints the
/// time. Catches a per-voice reverb, or allocation per sample.
#[test]
fn the_bus_stays_inside_its_cpu_budget() {
    let mut dsp = ReverbDsp::new(RATE);
    dsp.set(&late_only(7.0));
    let began = std::time::Instant::now();
    let mut sink = 0.0;
    for i in 0..RATE {
        let (l, r) = dsp.process(if i % 4800 == 0 { 1.0 } else { 0.0 });
        sink += l + r;
    }
    let spent = began.elapsed();
    eprintln!("1 s of audio: {} us (sum {sink})", spent.as_micros());
    assert!(spent < std::time::Duration::from_millis(100), "{spent:?}");
}

/// A traced room's reflection comes out at its time, on its side only, and
/// is gone once the client's own listener is back.
#[test]
fn a_traced_reflection_keeps_its_time_and_side() {
    let mut taps = Taps::default();
    if let Some(tap) = taps.get_mut(4) {
        *tap = [0.5, 0.0];
    }
    let params = ReverbParams {
        room: 1.0,
        taps: Some(taps),
        ..ReverbParams::OFF
    };
    let heard = super::impulse_response(&params, 48_000, 0.1);
    let loudest = heard
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.0.abs().total_cmp(&b.1.0.abs()))
        .map(|(i, _)| i);
    assert_eq!(loudest, Some(1056), "22 ms at 48 kHz");
    assert!(heard.iter().all(|(_, right)| right.abs() < 1.0e-6));
    let none = ReverbParams {
        taps: None,
        ..params
    };
    let mut dsp = ReverbDsp::new(48_000);
    dsp.set(&params);
    dsp.set(&none);
    let left: f32 = (0..48_000)
        .map(|_| dsp.process(0.1).0.abs())
        .skip(40_000)
        .sum();
    assert!(left < 1.0e-3, "{left}");
}
