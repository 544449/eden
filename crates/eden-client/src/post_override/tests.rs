#![allow(clippy::float_cmp, reason = "exact fixture values")]
use super::{
    CINEMATIC_PALETTE, Combine, DRINK_EFFECTS, EnvTint, LiveTint, PostOverride, PostOverrideCall,
    drinking_calls, palette_colour,
};

/// A map's authored neutral tint: B `255 / 256`, A 0.
const MAP: EnvTint = EnvTint {
    a: 0.0,
    b: 255.0 / 256.0,
    colour: [0.0; 3],
};
const FPS60: f32 = 1.0 / 60.0;

fn run(o: &mut PostOverride, seconds: f32, dt: f32, env: EnvTint) -> LiveTint {
    let mut live = LiveTint {
        a: env.a,
        b: env.b,
        colour: env.colour,
    };
    // Whole frames: `seconds / dt` is an integer for every fixture below.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small positive frame count"
    )]
    let frames = (seconds / dt).round() as u32;
    for _ in 0..frames {
        live = o.advance(dt, env);
    }
    live
}

fn near(got: f32, want: f32, tol: f32) -> bool {
    (got - want).abs() <= tol
}

/// **DEATH DESATURATES THE FRAME TO 0.4 OVER A 4 S SPRING STEPPED TWICE A
/// FRAME.** Critically damped from rest, `w(t) = 1 − (1 + ωt)e^{−ωt}` with
/// `ω = 2/4`; stepped twice per frame the spring sees `2t`, so at 2 s
/// `w = 1 − 3e^{−2} = 0.594` (once a frame it would be `1 − 2e^{−1} = 0.264`).
///
/// Fails on a single step per frame, a wrong apply time, B lerped the wrong
/// way, or the combine constant missing. The result differs from the analytic
/// curve only by the client's cubic `exp`, far inside 0.01.
#[test]
fn death_fades_the_frame_toward_grey_as_the_client() {
    let mut o = PostOverride::default();
    assert_eq!(run(&mut o, 1.0, FPS60, MAP).combine(), Combine::Plain);
    o.player_died(false);
    let live = run(&mut o, 2.0, FPS60, MAP);
    let w = o.weight.value;
    assert!(near(w, 1.0 - 3.0 * (-2.0f32).exp(), 0.01), "w {w}");
    assert!(near(live.b, MAP.b + w * (0.4 - MAP.b), 1e-6), "{live:?}");
    let Combine::Desat { saturation } = live.combine() else {
        panic!("{live:?}");
    };
    assert!(near(saturation, live.b * 0.98 + 0.008, 1e-6));
    // Fully applied: 0.4 · 0.98 + 0.008 = 0.4.
    let settled = run(&mut o, 20.0, FPS60, MAP);
    assert_eq!(settled.a, 0.0);
    assert!(
        matches!(settled.combine(), Combine::Desat { saturation } if near(saturation, 0.4, 1e-3)),
        "{settled:?}"
    );
    // The curve is the spring's, not the frame rate's.
    let mut slow = PostOverride::default();
    slow.player_died(false);
    run(&mut slow, 2.0, 1.0 / 30.0, MAP);
    assert!(
        near(slow.weight.value, w, 0.01),
        "{} vs {w}",
        slow.weight.value
    );
}

/// **RESURRECTION REVERTS ON A 1 S SPRING, THEN THE MAP'S TINT IS BACK.**
/// From full weight at rest, `w(t) = (1 + ωt)e^{−ωt}` with the doubled
/// `ω = 4`: `3e^{−2} = 0.406` at 0.5 s. Once `w ≤ 1/512` the override is
/// off and the frame takes the environment's tint exactly.
#[test]
fn resurrection_reverts_the_tint_as_the_client() {
    let mut o = PostOverride::default();
    o.player_died(false);
    run(&mut o, 30.0, FPS60, MAP);
    o.weight.velocity = 0.0;
    o.player_resurrected(false);
    run(&mut o, 0.5, FPS60, MAP);
    let w = o.weight.value;
    assert!(near(w, 3.0 * (-2.0f32).exp(), 0.01), "w {w}");
    let back = run(&mut o, 5.0, FPS60, MAP);
    assert_eq!(
        back,
        LiveTint {
            a: MAP.a,
            b: MAP.b,
            colour: MAP.colour
        }
    );
    assert_eq!(back.combine(), Combine::Plain);
}

/// An observer's death and resurrection leave the frame alone; a map change
/// drops a live override at once.
#[test]
fn observers_and_map_changes_drop_the_override() {
    let mut o = PostOverride::default();
    o.player_died(true);
    assert_eq!(run(&mut o, 5.0, FPS60, MAP).combine(), Combine::Plain);
    o.player_died(false);
    run(&mut o, 5.0, FPS60, MAP);
    o.player_resurrected(true);
    assert!(matches!(
        run(&mut o, 5.0, FPS60, MAP).combine(),
        Combine::Desat { .. }
    ));
    o.reset();
    assert_eq!(
        o.advance(FPS60, MAP),
        LiveTint {
            a: MAP.a,
            b: MAP.b,
            colour: MAP.colour
        }
    );
}

/// An override applied with no time (a cinematic's 0 ms) snaps the weight on
/// instead of making it NaN, and a reset clears a velocity that is not
/// finite (`2 / 0` would make the weight NaN, and a NaN velocity would
/// reach every later override).
#[test]
fn a_zero_time_override_snaps_on_and_a_reset_clears_a_nan() {
    let mut o = PostOverride::default();
    o.apply(0.0);
    o.weight.advance(FPS60);
    assert_eq!(o.weight.value, 1.0);
    o.weight.velocity = f32::NAN;
    o.reset();
    assert_eq!(o.weight.velocity, 0.0);
    o.apply(1.0);
    o.weight.advance(FPS60);
    assert!(o.weight.value.is_finite() && o.weight.value > 0.0);
}

/// A map whose environment authors a colour amount takes the colour-tint
/// combine, alive or dead (`A > 0` is tested first). Dead,
/// its A falls toward 0 with `w` and its colour eases to the override's
/// black every frame, faster than A.
#[test]
fn a_colour_tinted_map_takes_the_tint_combine() {
    let tinted = EnvTint {
        a: 0.25,
        b: 1.0,
        colour: [1.0, 0.5, 0.0],
    };
    let mut o = PostOverride::default();
    let alive = o.advance(FPS60, tinted).combine();
    assert!(
        matches!(alive, Combine::ColourTint { amount, saturation, colour }
            if amount == 0.25 && near(saturation, 0.988, 1e-6) && colour == [1.0, 0.5, 0.0]),
        "{alive:?}"
    );
    o.player_died(false);
    let live = run(&mut o, 1.0, FPS60, tinted);
    let Combine::ColourTint { amount, colour, .. } = live.combine() else {
        panic!("{live:?}");
    };
    let w = o.weight.value;
    assert!(
        near(amount, 0.25 * (1.0 - w), 1e-6),
        "A lerped by w {w}: {amount}"
    );
    assert!(
        colour[0] < 1.0 - w,
        "the colour eases faster than A: {colour:?}"
    );
    assert_eq!(
        EnvTint::from_record(0.0, 1.0, [0, 0x80, 0xff]).colour,
        [1.0, 128.0 / 255.0, 0.0]
    );
}

/// **a SECOND tint call eases on the value springs** (time
/// 1, once a frame), while the first only seeded them. From B 0.4 to 1.0 at
/// rest: `1 − (1 + 2t)e^{−2t}` of the way after `t` s, 0.594 at 1 s.
/// **Fails if** the second call snaps (values re-seeded) or the springs
/// step twice a frame like the weight.
#[test]
fn a_second_cinematic_tint_eases_on_the_value_springs() {
    let mut o = PostOverride::default();
    o.call(PostOverrideCall::Apply { seconds: 0.25 });
    o.call(PostOverrideCall::Tint {
        a: 0.0,
        colour: [0.0; 3],
        b: 0.4,
    });
    run(&mut o, 10.0, FPS60, EnvTint::NEUTRAL);
    assert!(near(o.weight.value, 1.0, 1e-4));
    o.call(PostOverrideCall::Tint {
        a: 0.0,
        colour: [0.0; 3],
        b: 1.0,
    });
    let live = run(&mut o, 1.0, FPS60, EnvTint::NEUTRAL);
    let eased = 1.0 - 3.0 * (-2.0f32).exp();
    assert!(near(live.b, 0.4 + 0.6 * eased, 0.01), "{live:?}");
}

/// **The bloom override starts at the environment's bloom and is lerped in
/// by the weight**; with no override live the frame's bloom is the
/// environment's. **Fails if** the first call seeds from 0, or the live
/// bloom ignores `w`.
#[test]
fn the_bloom_override_starts_at_the_environment_and_follows_the_weight() {
    let mut o = PostOverride::default();
    o.set_env_bloom(0.5);
    o.advance(FPS60, EnvTint::NEUTRAL);
    assert_eq!(o.live_bloom(), 0.5);
    o.call(PostOverrideCall::Bloom { amount: 2.0 });
    o.call(PostOverrideCall::Apply { seconds: 1.0 });
    o.advance(FPS60, EnvTint::NEUTRAL);
    let w = o.weight.value;
    let first = o.live_bloom();
    assert!(
        first > 0.5 && first < 0.5 + w * 1.5 + 1e-6,
        "{first} at w {w}"
    );
    run(&mut o, 20.0, FPS60, EnvTint::NEUTRAL);
    assert!(near(o.live_bloom(), 2.0, 1e-3), "{}", o.live_bloom());
    o.call(PostOverrideCall::Revert { seconds: 0.0 });
    o.advance(FPS60, EnvTint::NEUTRAL);
    assert_eq!(o.live_bloom(), 0.5, "revert(0) drops the weight at once");
}

/// **Motion blur takes the call's values at once (seeded) and is lerped
/// from the base (0, 1) by the weight; it is drawn above 1/512 only.**
/// **Fails if** the first call eases from 0, or the base is not (0, 1).
#[test]
fn motion_blur_seeds_from_the_call_and_lerps_from_the_base() {
    let mut o = PostOverride::default();
    assert_eq!(o.live_motion_blur().drawn(), None);
    o.call(PostOverrideCall::MotionBlur {
        amount: 0.8,
        zoom: 1.04,
    });
    o.call(PostOverrideCall::Apply { seconds: 1.0 });
    run(&mut o, 0.5, FPS60, EnvTint::NEUTRAL);
    let w = o.weight.value;
    let blur = o.live_motion_blur();
    assert!(near(blur.amount, 0.8 * w, 1e-5), "{blur:?} at w {w}");
    assert!(near(blur.zoom, 1.0 + 0.04 * w, 1e-5), "{blur:?}");
    assert!(blur.drawn().is_some());
    o.call(PostOverrideCall::Revert { seconds: 0.25 });
    run(&mut o, 10.0, FPS60, EnvTint::NEUTRAL);
    assert_eq!(o.live_motion_blur().drawn(), None);
}

/// Statement 86's palette is the client's,
/// bytes 0..2 as R, G, B; past 9 is black.
#[test]
fn the_cinematic_palette_is_the_client_table() {
    assert_eq!(palette_colour(3), [40.0 / 255.0, 140.0 / 255.0, 1.0]);
    assert_eq!(
        palette_colour(7),
        [94.0 / 255.0, 38.0 / 255.0, 18.0 / 255.0]
    );
    assert_eq!(palette_colour(10), [0.0; 3]);
    assert_eq!(CINEMATIC_PALETTE.len(), 10);
}

/// Entry 0 is opaque black over the scene; the additive entries are 3, 5, 6,
/// 8 and 9; `rgba` swaps the stored `B, G, R` order.
#[test]
fn the_cinematic_palette_blends_and_byte_order() {
    use crate::post_override::CinematicBlend;
    let first = CINEMATIC_PALETTE[0];
    assert_eq!(
        (first.rgba(), first.blend),
        ([0, 0, 0, 255], CinematicBlend::Alpha)
    );
    let added: Vec<usize> = (0..CINEMATIC_PALETTE.len())
        .filter(|&i| CINEMATIC_PALETTE[i].blend == CinematicBlend::AddAlpha)
        .collect();
    assert_eq!(added, [3, 5, 6, 8, 9]);
    assert_eq!(CINEMATIC_PALETTE[1].rgba(), [3, 24, 0, 140]);
}

/// A drink weights its row by the amount, squared for every kind but 0,
/// and applies over 1 s; a zero amount reverts; a kind past the table is
/// nothing.
#[test]
fn a_drink_weights_its_row_and_a_sober_message_reverts() {
    let calls = drinking_calls(4, 0.6).expect("kind 4 is in the table");
    let k = 0.6_f32 * 0.6;
    let [blur, zoom, distort, frequency, speed, tint] = DRINK_EFFECTS[4];
    assert_eq!(
        calls,
        vec![
            PostOverrideCall::MotionBlur {
                amount: blur * k,
                zoom: (zoom - 1.0) * k + 1.0,
            },
            PostOverrideCall::Tint {
                a: k * tint,
                // Kind 4's bytes 1C F0 F8, read 2, 1, 0.
                colour: [248.0 / 255.0, 240.0 / 255.0, 28.0 / 255.0],
                b: 1.0,
            },
            PostOverrideCall::Distort {
                amount: distort * k,
                frequency,
                speed,
            },
            PostOverrideCall::Apply { seconds: 1.0 },
        ]
    );
    // Kind 0 takes the amount itself.
    let first = drinking_calls(0, 0.6).expect("kind 0");
    assert_eq!(
        first.first(),
        Some(&PostOverrideCall::MotionBlur {
            amount: DRINK_EFFECTS[0][0] * 0.6,
            zoom: (DRINK_EFFECTS[0][1] - 1.0) * 0.6 + 1.0,
        })
    );
    assert_eq!(
        drinking_calls(4, 0.0),
        Some(vec![PostOverrideCall::Revert { seconds: 1.0 }])
    );
    assert_eq!(drinking_calls(9, 0.6), None);
}

/// The distort starts at amount 0 and eases toward its target with the
/// weight; its phase integrates the speed; reverted, it goes.
#[test]
fn the_distort_eases_in_and_its_phase_runs_at_its_speed() {
    let mut o = PostOverride::default();
    o.call(PostOverrideCall::Distort {
        amount: 0.04,
        frequency: 1.2,
        speed: 2.0,
    });
    o.call(PostOverrideCall::Apply { seconds: 1.0 });
    o.advance(FPS60, EnvTint::NEUTRAL);
    let first = o.live_distort().expect("a live distort");
    assert!(first.amount < 0.001, "eases in from 0: {first:?}");
    assert!(near(first.phase, 2.0 * FPS60, 1e-6), "{first:?}");
    run(&mut o, 3.0, FPS60, EnvTint::NEUTRAL);
    let later = o.live_distort().expect("still live");
    let w = o.weight.value;
    assert!(near(later.amount, 0.04 * w, 1e-3), "{later:?} at w {w}");
    assert!(later.amount > 0.03, "{later:?}");
    assert_eq!(later.frequency, 1.2);
    assert!(near(later.phase, 2.0 * (3.0 + FPS60), 1e-3), "{later:?}");
    // Drawn only beside the bloom or the tint.
    assert_eq!(later.drawn(0.0, false), None);
    assert!(later.drawn(0.5, false).is_some());
    assert!(later.drawn(0.0, true).is_some());
    o.call(PostOverrideCall::Revert { seconds: 0.25 });
    run(&mut o, 10.0, FPS60, EnvTint::NEUTRAL);
    assert_eq!(o.live_distort(), None);
}
