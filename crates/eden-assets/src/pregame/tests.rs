//! Assertions on the pregame scene descriptor.
//!
//! Every test here runs with **no asset present**: the descriptor is `const`
//! data and none of these touch an archive, a file or a GPU.
//!
//! Each test states what input makes it fail.

use eden_math::v3::length;

use super::{Chapter, DrawOrder, LightZone, PREGAME_FOV_Y_RADIANS, Pass, track_view};

/// The character rig's cool key direction, restated from
/// `eden-render`'s `light` module (`dir = 0x3E60BB6F, 0xBF588909, 0x3EF7F738`,
/// row 0 of the rig table).
///
/// `eden-assets` cannot name `eden-render`, so this is a copy — and the copy
/// is the point: the test below exists to keep the two constants from being
/// merged, so it must hold both.
const CHARACTER_RIG_KEY_DIRECTION: [f32; 3] = [0.219_458, -0.845_840, 0.484_309];

/// The character rig's cool key colour and intensity, from the same row.
const CHARACTER_RIG_KEY_COLOUR: [u8; 3] = [134, 164, 209];
const CHARACTER_RIG_KEY_INTENSITY: f32 = 0.347_000;

fn same_vector(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 1e-9)
}

/// Fails on a `from_pref_value` that maps 0 anywhere but Chapter 1, or a
/// reordered [`Chapter::ALL`]. A fresh install reads preference id 43 as
/// 0.
#[test]
fn a_fresh_install_draws_chapter_one() {
    assert_eq!(Chapter::from_pref_value(0), Chapter::Prophecies);
    assert_eq!(Chapter::ALL.first().copied(), Some(Chapter::Prophecies));
}

/// Fails on a gap or a transposition in the pref mapping — and specifically the
/// saturation arm silently swallowing a legal value.
#[test]
fn pref_values_round_trip_and_saturate_at_chapter_four() {
    for chapter in Chapter::ALL {
        assert_eq!(Chapter::from_pref_value(chapter.pref_value()), chapter);
    }
    // Never stored: only 0..=3 are legal; anything past reads as 3.
    assert_eq!(
        Chapter::from_pref_value(4_000_000_000),
        Chapter::EyeOfTheNorth
    );
}

/// Fails on a mistyped component in any of the sixteen stored direction vectors
/// — after normalisation every one must be unit, so a single wrong digit that
/// changes the length fires here.
#[test]
fn every_light_direction_is_unit_after_normalisation() {
    for chapter in Chapter::ALL {
        for light in chapter.scene().lights {
            for pass in [Pass::Load, Pass::Activate] {
                let len = length(light.unit_direction(pass));
                assert!(
                    (len - 1.0).abs() < 1e-6,
                    "{chapter:?} {pass:?} {light:?}: |dir| = {len}"
                );
            }
        }
    }
}

/// Which pass survives is not cosmetic: for Chapter 1 the two passes disagree
/// on the **sign of two of the three axes**, so shipping the wrong one points
/// the key light somewhere else entirely.
///
/// Fails on: Wiring [`Pass::SURVIVING`] to the load pass, or a `direction`
/// field that holds the load pass's vector.
#[test]
fn the_surviving_pass_is_the_activate_hook() {
    assert_eq!(Pass::SURVIVING, Pass::Activate);
    let key = Chapter::Prophecies
        .scene()
        .lights
        .first()
        .copied()
        .expect("chapter 1 has one global light");
    let on_load = key.direction_for(Pass::Load);
    let surviving = key.direction_for(Pass::SURVIVING);
    assert!(
        on_load[1] < 0.0 && surviving[1] > 0.0,
        "the load's y should be negative and the survivor's positive: \
         {on_load:?} vs {surviving:?}"
    );
    assert!(
        on_load[2] > 0.0 && surviving[2] < 0.0,
        "the load's z should be positive and the survivor's negative: \
         {on_load:?} vs {surviving:?}"
    );
}

/// Pinned so it cannot be quietly undone.
///
/// Fails on: Deduplicating the Chapter 1 environment key and the character
/// rig's cool key into one constant, on the strength of their identical colour
/// and identical intensity. They are two lights: different zones (the global
/// zone against the rig's), different lifetimes, and different directions — and
/// only the rig is scaled by [`character_rig_base`].
///
/// [`character_rig_base`]: super::SceneDesc::character_rig_base
#[test]
fn the_environment_key_is_not_the_character_rig_key() {
    let key = Chapter::Prophecies
        .scene()
        .lights
        .first()
        .copied()
        .expect("chapter 1 has one global light");
    assert_eq!(key.colour, CHARACTER_RIG_KEY_COLOUR);
    assert!((key.intensity - CHARACTER_RIG_KEY_INTENSITY).abs() < f32::EPSILON);
    assert!(
        !same_vector(key.direction, CHARACTER_RIG_KEY_DIRECTION),
        "the two lights coincide in colour and intensity and must NOT \
         coincide in direction: {:?}",
        key.direction
    );
    assert_eq!(key.zone, LightZone::Global);
}

/// Fails on two transposed constants — the near/far pair or the height pair —
/// which produces a haze that renders but is wrong, and which nothing else
/// would catch.
#[test]
fn every_haze_range_and_height_is_ordered() {
    for chapter in Chapter::ALL {
        let haze = chapter.scene().haze;
        assert!(haze.near < haze.far, "{chapter:?}: {haze:?}");
        assert!(haze.height_min < haze.height_max, "{chapter:?}: {haze:?}");
        assert!(
            haze.colour[3] == 255,
            "{chapter:?}: every chapter's haze is opaque"
        );
    }
}

/// Fails on: Handing Chapters 2 to 4 a camera — most likely by reaching for the
/// character-creation orbit camera's numbers, which is exactly the conflation
/// the module docs warn about. They supply none.
#[test]
fn only_chapter_one_supplies_a_scene_camera() {
    let camera = Chapter::Prophecies
        .scene()
        .camera
        .expect("chapter 1 supplies a camera");
    assert_eq!(camera.track_model, 386_737);
    assert_eq!(camera.track_sequence, 0x3000_16bd);
    assert!((camera.fov_y_radians - PREGAME_FOV_Y_RADIANS).abs() < f32::EPSILON);
    // 75.000 degrees, and the check is against the angle rather than against
    // the same constant restated.
    assert!((camera.fov_y_radians.to_degrees() - 75.0).abs() < 1e-3);
    for chapter in [
        Chapter::Factions,
        Chapter::Nightfall,
        Chapter::EyeOfTheNorth,
    ] {
        assert!(chapter.scene().camera.is_none(), "{chapter:?}");
    }
    // The camera track is created but never animated by the per-frame update,
    // so it must not appear in the draw list.
    assert!(
        !Chapter::Prophecies
            .scene()
            .draw
            .steps()
            .iter()
            .any(|s| s.file_id == camera.track_model),
        "the camera track must not be drawn"
    );
}

/// Fails on a draw step naming a model the chapter never creates — the failure
/// mode of hand-copying two lists that have to agree. Order is load-bearing
/// here: nothing is sorted, so the descriptor's order *is* the
/// algorithm.
#[test]
fn every_chapter_has_a_read_draw_order_and_every_step_names_a_created_model() {
    for chapter in Chapter::ALL {
        let scene = chapter.scene();
        assert!(
            matches!(scene.draw, DrawOrder::Listed(_)),
            "{chapter:?} draw order"
        );
        for step in scene.draw.steps() {
            assert!(
                scene.models.iter().any(|m| m.file_id == step.file_id),
                "{chapter:?}: draw step {step:?} names an uncreated model"
            );
        }
    }
    let ch1: Vec<u32> = Chapter::Prophecies
        .scene()
        .draw
        .steps()
        .iter()
        .map(|s| s.file_id)
        .collect();
    assert_eq!(ch1, vec![386_733, 386_736, 386_736, 386_743]);
}

/// Fails on losing the tail batch. Chapters 2 to 4 bind the draw list twice —
/// once over everything through the birds, then once over the `0xa2` overlay
/// and the water — so the tail is a separate, later submission and not just the
/// end of one list.
#[test]
fn only_the_zero_xa2_overlay_is_in_the_tail_batch() {
    for chapter in Chapter::ALL {
        let scene = chapter.scene();
        let tail: Vec<u32> = scene
            .draw
            .steps()
            .iter()
            .filter(|s| s.batch_group == 1)
            .map(|s| s.file_id)
            .collect();
        if chapter == Chapter::Prophecies {
            assert!(tail.is_empty(), "chapter 1 binds one batch");
            continue;
        }
        assert_eq!(tail.len(), 1, "{chapter:?} tail batch");
        for file_id in tail {
            let flags = scene
                .models
                .iter()
                .find(|m| m.file_id == file_id)
                .map(|m| m.create_flags);
            assert_eq!(flags, Some(0xa2), "{chapter:?}: {file_id} create flags");
        }
    }
}

/// Fails on a `scaled_colour` that forgets the `/ 255` or the intensity —
/// either produces a plausible-looking colour that is wrong by a constant
/// factor, which is the hardest kind of lighting bug to see.
#[test]
fn scaled_colour_reproduces_the_light_create_arithmetic() {
    let key = Chapter::Prophecies
        .scene()
        .lights
        .first()
        .copied()
        .expect("chapter 1 has one global light");
    let expected = [
        134.0 * 0.347 / 255.0,
        164.0 * 0.347 / 255.0,
        209.0 * 0.347 / 255.0,
    ];
    assert!(same_vector_within(key.scaled_colour(), expected, 1e-6));
    let ambient = key.ambient.expect("chapter 1's key sets an ambient");
    // Intensity 1.0, so this is the raw byte triple over 255 and a dropped
    // intensity would be invisible here — which is why the diffuse half above
    // uses a light whose intensity is not 1.
    assert!(same_vector_within(
        ambient.scaled_colour(),
        [112.0 / 255.0, 98.0 / 255.0, 98.0 / 255.0],
        1e-6
    ));
}

fn same_vector_within(a: [f32; 3], b: [f32; 3], tol: f32) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < tol)
}

/// Fails on a sign error in the eye negation, or a target one unit *along*
/// `+Y`.
#[test]
fn track_view_negates_the_position_and_looks_one_unit_along_minus_y() {
    let (eye, target) = track_view([1.0, 2.0, 3.0]);
    assert!(same_vector_within(eye, [-1.0, -2.0, -3.0], 1e-6));
    assert!(same_vector_within(target, [-1.0, -3.0, -3.0], 1e-6));
}

/// Fails on an `instance_count` that counts rows instead of instances, which
/// would under-report Chapter 1's scene by nine models.
#[test]
fn chapter_one_creates_fifteen_model_instances_from_six_call_sites() {
    let scene = Chapter::Prophecies.scene();
    assert_eq!(scene.models.len(), 6);
    assert_eq!(scene.instance_count(), 15);
}
