//! Tests for the water join.
//!
//! # What each of these fails on
//!
//! | test | what fails it |
//! |---|---|
//! | `the_flow_direction_is_the_wind_azimuth_signed_by_its_elevation` | each of the three known flow errors, separately |
//! | `the_record_colours_are_bgra_and_reach_the_renderer_as_rgba` | a byte-order slip — a blue ocean turning red |
//! | `water_whose_two_alphas_are_both_zero_is_not_drawn` | the surface gate confused with the reflection gate |
//!
//! The float comparisons are exact on purpose: every value asserted is a
//! literal this file also supplied, or an exactly-representable quotient of
//! one, so an epsilon would hide a transcription error rather than tolerate a
//! rounding difference.
#![allow(clippy::float_cmp)]
#![allow(
    clippy::integer_division,
    clippy::cast_precision_loss,
    reason = "fixture grid halves and small counts"
)]

use std::f32::consts::{FRAC_PI_2, PI};

use super::{DEFAULT_FLOW, MapWater, flow_direction, is_drawn};
use eden_assets::map::sky::{WaterRecord, WaterTechnique, WindRecord};

/// A record with every float distinct and both alphas non-zero, so it draws
/// and a mis-carried field lands as a value in the wrong place.
fn record() -> WaterRecord {
    WaterRecord {
        mode: 0,
        flags: 0,
        base_height: 1200.0,
        bob_amplitude: 16.0,
        perturb_uv_scale: 2.0,
        bump_env_scale: 0.0,
        perturb_scroll_speed: 3.0,
        pattern_uv_scale: 4.0,
        pattern_scroll_speed: 5.0,
        fresnel_const: 6.0,
        specular_intensity: 0.0,
        glitter_width: 7.0,
        // B, G, R, A. Deliberately NOT a grey: a grey is invariant under the
        // byte-order slip this file exists to catch.
        absorption_bgra: [10, 20, 30, 40],
        pattern_bgra: [50, 60, 70, 80],
        pattern_texture: None,
        perturb_texture: None,
    }
}

fn wind(azimuth: f32, elevation: f32) -> WindRecord {
    WindRecord {
        azimuth,
        elevation,
        blend: 0.0,
        force: 100.0,
    }
}

/// The flow is `sign(cos elevation) · (cos azimuth, sin azimuth)`.
///
/// **Three separate assertions, one for each of three wrong readings**, and
/// each survives a test written against only the others:
///
/// 1. the ANGLE is the azimuth, not the elevation — case two below;
/// 2. there is NO global negation — case one below returns `+x`, and a
///    hard-negated port returns `−x`;
/// 3. the elevation still matters, as a SIGN — case three below.
///
/// The third is what makes the second checkable at all: a port that negates
/// unconditionally *looks* right in game because `cos(elevation) < 0` for any
/// raw elevation byte in `(64, 192)`, which is most maps.
#[test]
fn the_flow_direction_is_the_wind_azimuth_signed_by_its_elevation() {
    // 1. Azimuth 0, elevation 0: `cos(0) = +1`, so `+x`. A hard negation gives
    //    `[-1, 0]` here and nowhere else in this test.
    assert_eq!(flow_direction(Some(wind(0.0, 0.0))), [1.0, 0.0]);

    // 2. Azimuth pi/2, elevation 0: `[0, 1]`. Reading the ELEVATION as the
    //    angle gives `[1, 0]`, which case 1 cannot distinguish from correct.
    let quarter = flow_direction(Some(wind(FRAC_PI_2, 0.0)));
    assert!(
        quarter[0].abs() < 1e-6,
        "expected [0, 1], found {quarter:?}"
    );
    assert!((quarter[1] - 1.0).abs() < 1e-6, "found {quarter:?}");

    // 3. Azimuth 0, elevation pi: `cos(pi) = -1`, so the sign flips to `-x`.
    //    A port that dropped the elevation entirely gives `[1, 0]`.
    let flipped = flow_direction(Some(wind(0.0, PI)));
    assert!((flipped[0] + 1.0).abs() < 1e-6, "found {flipped:?}");
    assert!(flipped[1].abs() < 1e-6, "found {flipped:?}");

    // And the result is a unit vector at every angle.
    for step in 0..16 {
        let azimuth = f32::from(u8::try_from(step).unwrap_or(0)) * 0.4;
        let flow = flow_direction(Some(wind(azimuth, 0.3)));
        assert!(
            (flow[0].hypot(flow[1]) - 1.0).abs() < 1e-5,
            "flow must be normalised, found {flow:?}"
        );
    }
}

/// A map with no wind gets the client's own 45° fallback, not a zero.
///
/// A zero flow would freeze both scrolling layers, which is a *stiller*
/// surface than the client's and reads as deliberate.
#[test]
fn a_map_with_no_wind_gets_the_clients_forty_five_degree_fallback() {
    assert_eq!(flow_direction(None), DEFAULT_FLOW);
    assert!((DEFAULT_FLOW[0].hypot(DEFAULT_FLOW[1]) - 1.0).abs() < 1e-6);
}

/// A wind blowing straight up has no horizontal direction, and falls back
/// rather than dividing by nearly zero.
#[test]
fn a_vertical_wind_has_no_horizontal_flow_and_falls_back() {
    assert_eq!(flow_direction(Some(wind(0.0, FRAC_PI_2))), DEFAULT_FLOW);
}

/// The gate is *both* alphas zero, and it is not the reflection's gate.
///
/// The water-rendered test — which gates the reflection — is
/// `(technique != 0) && (absorption.A != 0) && (pattern.A != 0xFF)`. Using it
/// here would delete the ocean on every map with an opaque pattern, which is a
/// whole class of map rather than an edge case.
#[test]
fn water_whose_two_alphas_are_both_zero_is_not_drawn() {
    let mut invisible = record();
    invisible.absorption_bgra[3] = 0;
    invisible.pattern_bgra[3] = 0;
    assert!(!is_drawn(invisible));
    assert!(MapWater::new(invisible, None).is_none());

    // Either alpha alone is enough to draw.
    let mut absorption_only = invisible;
    absorption_only.absorption_bgra[3] = 1;
    assert!(is_drawn(absorption_only));
    let mut pattern_only = invisible;
    pattern_only.pattern_bgra[3] = 1;
    assert!(is_drawn(pattern_only));

    // And a FULLY OPAQUE pattern still draws, which is where the surface gate
    // and the reflection gate part company.
    let mut opaque = record();
    opaque.pattern_bgra[3] = 0xFF;
    assert!(is_drawn(opaque));
    assert!(MapWater::new(opaque, None).is_some());
}

/// The record's `B, G, R, A` bytes reach the renderer as straight `R, G, B, A`.
///
/// Fails on a byte-order slip. The colours are deliberately not grey, since a
/// grey is invariant under exactly the transposition being tested.
#[test]
fn the_record_colours_are_bgra_and_reach_the_renderer_as_rgba() {
    let water = MapWater::new(record(), None).expect("a record that draws");
    // absorption_bgra = [10, 20, 30, 40] -> rgba = [30, 20, 10, 40] / 255.
    assert_eq!(water.absorption[0], 30.0 / 255.0, "R comes from byte 2");
    assert_eq!(water.absorption[1], 20.0 / 255.0, "G comes from byte 1");
    assert_eq!(water.absorption[2], 10.0 / 255.0, "B comes from byte 0");
    assert_eq!(water.absorption[3], 40.0 / 255.0, "A stays byte 3");
    // pattern_bgra = [50, 60, 70, 80] -> rgba = [70, 60, 50, 80] / 255.
    assert_eq!(water.pattern[0], 70.0 / 255.0);
    assert_eq!(water.pattern[1], 60.0 / 255.0);
    assert_eq!(water.pattern[2], 50.0 / 255.0);
    assert_eq!(water.pattern[3], 80.0 / 255.0);
}

/// The authored absorption alpha crosses the seam **unclamped**.
///
/// **One copy of one rule.** the water's advance clamps it to
/// `[1, 254]/255`, and `eden_render::water::WaterShading::new` is where that
/// happens; putting it in both crates is the two-copies drift nothing
/// instruments, and putting it in neither is worse. This half
/// says this crate does not have it; the other half is
/// `the_absorption_alpha_is_clamped_to_the_range_advance_can_upload`, in
/// `eden-render`, which cannot be joined to this one because **`eden-client`
/// has no `eden-render` edge** — see the module docs.
#[test]
fn the_authored_absorption_alpha_crosses_the_seam_unclamped() {
    let mut transparent = record();
    transparent.absorption_bgra[3] = 0;
    // Still drawn, because the PATTERN alpha is non-zero.
    let water = MapWater::new(transparent, None).expect("the pattern alpha keeps it drawn");
    assert_eq!(water.absorption[3], 0.0, "this side carries the authored 0");

    let mut opaque = record();
    opaque.absorption_bgra[3] = 0xFF;
    let water = MapWater::new(opaque, None).expect("a record that draws");
    assert_eq!(water.absorption[3], 1.0, "and the authored 255");
}

/// The technique is carried, so a caller can see when Eden's pass is not the
/// material this map uses — and so are the three scalars the frame reads and
/// the bob's two inputs, in the record's own units and signs: `base_height` is
/// the plane's height **negated**, so a caller that flips the sign to make it
/// "look like a height" puts every map's sea 2,400 units on the wrong side of
/// zero.
///
/// Fails on a slot slip between `pattern_uv_scale`, `pattern_scroll_speed` and
/// `fresnel_const`, or on any of them read from a neighbouring record field:
/// the fixture's floats are all distinct (4, 5, 6 against 2, 3, 7, 16, 1200),
/// so no swap can land on an equal value.
#[test]
fn the_technique_the_records_floats_select_is_carried_across() {
    // `fresnel_const > 0` with `specular_intensity == 0` is technique 3, the
    // material `WaterPass` implements.
    let water = MapWater::new(record(), None).expect("a record that draws");
    assert_eq!(water.technique, WaterTechnique::Fresnel);
    assert_eq!(water.pattern_uv_scale, 4.0, "water record +0x1c");
    assert_eq!(water.pattern_scroll_speed, 5.0, "water record +0x20");
    assert_eq!(water.fresnel_const, 6.0, "water record +0x24");
    assert_eq!(water.base_height, 1200.0);
    assert_eq!(water.bob_amplitude, 16.0);

    // A non-zero specular intensity moves it to 4, which adds the glitter pass
    // Eden does not draw.
    let mut glitter = record();
    glitter.specular_intensity = 0.5;
    let water = MapWater::new(glitter, None).expect("a record that draws");
    assert_eq!(water.technique, WaterTechnique::FresnelGlitter);

    // And neither float positive is technique 1, the fixed-function cycle,
    // which is a real divergence rather than a shading difference.
    let mut plain = record();
    plain.fresnel_const = 0.0;
    let water = MapWater::new(plain, None).expect("a record that draws");
    assert_eq!(water.technique, WaterTechnique::Pattern);
}

/// Technique 1's noise phase wraps at 32 frames: 31.9 plus 0.03 s at 32/3
/// frames a second is 0.22, frame 0; a perturb scale of 0 stops it.
#[test]
fn the_noise_phase_wraps_at_32_frames() {
    let mut noise = super::NoisePhase::default();
    noise.advance(31.9 / super::NOISE_RATE, 1.0);
    assert!((noise.phase() - 31.9).abs() < 1e-4, "{}", noise.phase());
    assert_eq!(noise.frame(), 31);
    noise.advance(0.03, 1.0);
    assert!((noise.phase() - 0.22).abs() < 1e-4, "{}", noise.phase());
    assert_eq!(noise.frame(), 0);
    let held = noise;
    noise.advance(1.0, 0.0);
    assert_eq!(
        noise, held,
        "no noise animation while the perturb scale is 0"
    );
}

/// Only technique 1 shows a noise frame; a frame with no file is one solid
/// `0xFF808080` texel (no du/dv offset).
#[test]
fn only_technique_1_shows_a_noise_frame() {
    let mut water = MapWater::new(
        WaterRecord {
            fresnel_const: 0.0,
            perturb_uv_scale: 1.0,
            ..record()
        },
        None,
    )
    .expect("drawn");
    assert_eq!(water.technique, WaterTechnique::Pattern);
    let mut noise = super::NoisePhase::default();
    assert_eq!(noise.step(0.1, &water), Some(1), "0.1 s is 1.07 frames");
    water.technique = WaterTechnique::Fresnel;
    assert_eq!(noise.step(0.1, &water), None);
    let fallback = super::noise_fallback();
    assert_eq!((fallback.width, fallback.height), (1, 1));
    assert_eq!(fallback.rgba, [0x80, 0x80, 0x80, 0xFF]);
}
