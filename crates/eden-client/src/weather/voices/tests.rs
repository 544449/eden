//! The voices over a switch: the presets' Heavy Rain (thunder and its two
//! thunderclap sounds) and Snow (neither), with the schedules shortened so a
//! 2 s cross-fade sees many plays. The shares are the cross-fade's
//! ([`crate::weather::onset`]).

#![allow(clippy::expect_used, clippy::float_cmp, reason = "test fixtures")]

use super::{VoiceGate, VoiceLayer, VoicesStep, WeatherVoices};
use crate::weather::condition::{Condition, default_conditions};
use crate::weather::onset;
use crate::weather::rng::Lcg;
use crate::weather::thunder::FLASH_PEAK;

const DT: f32 = 0.02;

fn preset(name: &str) -> Condition {
    let mut c = default_conditions()
        .into_iter()
        .find(|c| c.name == name)
        .expect("a preset");
    // Strikes and sounds every 0.1-0.2 s, so the switch sees many.
    if c.thunder {
        c.thunder_interval = (0.1, 0.2);
    }
    if !c.sounds.is_empty() {
        c.sound_interval = (0.1, 0.2);
    }
    c
}

/// Every gain the step carries.
fn gains(step: &VoicesStep) -> Vec<f32> {
    step.claps
        .iter()
        .map(|(_, g)| *g)
        .chain(step.sounds.iter().map(|(_, g)| *g))
        .chain(step.strikes.iter().map(|(_, g)| *g))
        .collect()
}

/// **Heavy Rain → Snow: the rain's thunder and sounds go on through the
/// switch at its falling share and stop once it is gone; Snow plays
/// nothing.** Settled (share 1) the rain plays at 1, as before. Through the
/// 2 s cross-fade every play carries the rain's share at that tick, so the
/// gains fall from 1 to 0 with no step; once the rain's share is 0 nothing
/// more comes (its claps on their way go with it). **Snow → Heavy Rain**:
/// the rain's first plays come in at its rising share. Fails with one voice
/// following the frame's condition (the rain is silent from the switch's first
/// tick), or with gains at 1 through the switch.
#[test]
fn the_outgoing_conditions_thunder_and_sounds_fade_with_its_share() {
    let (rain, snow) = (preset("Heavy Rain"), preset("Snow"));
    assert!(rain.thunder && !rain.sounds.is_empty());
    assert!(!snow.thunder && snow.sounds.is_empty());
    let (mut thunder_rng, mut sound_rng) = (Lcg(1), Lcg(2));
    let mut v = WeatherVoices::default();
    let mut step = |v: &mut WeatherVoices, layers: &[VoiceLayer<'_>]| {
        v.step(
            DT,
            layers,
            VoiceGate::Live,
            (&mut thunder_rng, &mut sound_rng),
        )
    };

    // Settled Heavy Rain: plays, all at 1.
    let mut settled = Vec::new();
    for _ in 0..200 {
        let layer = VoiceLayer {
            condition: 0,
            share: 1.0,
            settings: &rain,
        };
        settled.extend(gains(&step(&mut v, &[layer])));
    }
    assert!(settled.len() > 20, "settled plays: {}", settled.len());
    assert!(settled.iter().all(|g| *g == 1.0));

    // The switch to Snow over 2 s.
    let ticks = 100;
    let mut during = Vec::new();
    for i in 1..=ticks {
        #[allow(clippy::cast_precision_loss, reason = "a short loop")]
        let incoming = onset(i as f32 / ticks as f32);
        let layers = [
            VoiceLayer {
                condition: 1,
                share: incoming,
                settings: &snow,
            },
            VoiceLayer {
                condition: 0,
                share: 1.0 - incoming,
                settings: &rain,
            },
        ];
        let s = step(&mut v, &layers);
        for g in gains(&s) {
            assert!(
                (g - (1.0 - incoming)).abs() < 1e-6,
                "the rain's share at this tick"
            );
            during.push(g);
        }
    }
    let mid: Vec<f32> = during
        .iter()
        .copied()
        .filter(|g| (0.1..0.9).contains(g))
        .collect();
    assert!(
        mid.len() > 5,
        "the rain plays on through the switch, softer: {during:?}"
    );
    // Snow settled: nothing more, the rain's voice gone.
    for _ in 0..200 {
        let layer = VoiceLayer {
            condition: 1,
            share: 1.0,
            settings: &snow,
        };
        assert!(gains(&step(&mut v, &[layer])).is_empty(), "Snow is silent");
    }
    assert_eq!(v.flash(), 0.0);

    // Snow → Heavy Rain: the rain comes in at its rising share.
    let mut rising = Vec::new();
    for i in 1..=ticks {
        #[allow(clippy::cast_precision_loss, reason = "a short loop")]
        let incoming = onset(i as f32 / ticks as f32);
        let layers = [
            VoiceLayer {
                condition: 0,
                share: incoming,
                settings: &rain,
            },
            VoiceLayer {
                condition: 1,
                share: 1.0 - incoming,
                settings: &snow,
            },
        ];
        for g in gains(&step(&mut v, &layers)) {
            assert!((g - incoming).abs() < 1e-6, "the rain's rising share");
            rising.push(g);
        }
    }
    assert!(
        rising.iter().any(|g| *g < 0.5),
        "it plays softly early: {rising:?}"
    );
}

/// **The flash is each voice's at its share**, at most the peak: a strike
/// of the outgoing rain at share ¼ lights at most ¼ of the peak.
#[test]
fn the_flash_follows_its_conditions_share() {
    let rain = preset("Heavy Rain");
    let (mut thunder_rng, mut sound_rng) = (Lcg(3), Lcg(4));
    let mut v = WeatherVoices::default();
    let layer = |share| VoiceLayer {
        condition: 0,
        share,
        settings: &rain,
    };
    let mut seen = 0.0_f32;
    for _ in 0..200 {
        v.step(
            DT,
            &[layer(0.25)],
            VoiceGate::Live,
            (&mut thunder_rng, &mut sound_rng),
        );
        seen = seen.max(v.flash());
    }
    assert!(seen > 0.0, "it strikes");
    assert!(seen <= 0.25 * FLASH_PEAK + 1e-6, "{seen}");
}
