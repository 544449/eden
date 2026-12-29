#![allow(clippy::indexing_slicing, reason = "fixtures at fixed indices")]

use eden_assets::material::light_anim::Track;
use eden_assets::material::{LightAnim, LightKind, ModelLight};

use super::SceneLightAnims;
use crate::scene::geometry::SceneOmniLight;

fn record(kind: LightKind, colour: [u8; 3], intensity: f32) -> ModelLight {
    ModelLight {
        kind,
        colour,
        intensity,
        attenuation: Some([1.0, 684.0]),
        vector: [0.0; 3],
    }
}

/// A model whose second record animates its intensity writes the frame's
/// value into that record's scene omni slot -- counted past a directional
/// record and from the model's first slot -- and leaves the others alone;
/// with no clock (no skeleton) it samples before every key.
///
/// Fails on a light id read 0-based, a slot that counts a directional record, a
/// colour left in record (B, G, R) order, or an `apply` that reports no change.
#[test]
fn an_animated_record_writes_its_own_omni_slot() {
    let lights = vec![
        record(LightKind::Directional, [0, 0, 0], 1.0),
        record(LightKind::Omni, [56, 122, 255], 28.0),
        record(LightKind::Omni, [69, 121, 216], 3.8),
    ];
    let anim = LightAnim {
        light_id: 3,
        intensity: Track {
            times: vec![0, 100],
            values: vec![1.5, 4.0],
        },
        ..LightAnim::default()
    };
    let mut anims = SceneLightAnims::default();
    anims.add(301_007, (lights, vec![anim]), None, 1.0, 5);
    assert!(!anims.is_empty());

    let unchanged: SceneOmniLight = ([9.0; 3], [0.5; 3], 2.0, Some(10.0));
    let mut omni = vec![unchanged; 7];
    assert!(anims.apply(&mut omni));
    assert_eq!(omni[5], unchanged, "the other omni of the model");
    let (at, colour, intensity, far) = omni[6];
    assert_eq!(at, [9.0; 3], "positions do not animate");
    assert!((intensity - 1.5).abs() < 1e-6, "the first key, no clock");
    assert_eq!(far, Some(684.0));
    assert!((colour[0] - 216.0 / 255.0).abs() < 1e-6, "device RGB");
    assert!(!anims.apply(&mut omni), "a held frame changes nothing");
}

/// **Retail:** Chapter 4's backdrop 301007 animates its light 2 and nothing
/// else in the chapter does; over one loop of its clock the light's intensity
/// moves (printed: min, mean, max, and the value at the shot clock).
///
/// Fails if the table is not reached from the scene load, or the clock never
/// advances.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn chapter_four_animates_its_brazier_lights_intensity() {
    let Some(path) = std::env::var_os("EDEN_GAME_DAT") else {
        assert!(
            std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none(),
            "EDEN_REQUIRE_GAME_DAT is set and EDEN_GAME_DAT is not"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT is not set");
        return;
    };
    let chain = eden_store::bootstrap_legacy_archive(std::path::Path::new(&path))
        .expect("the archive opens");
    let pref = crate::scene::CHAPTER_PREFS[3];
    let scene = crate::scene::geometry::load_scene(chain.source().as_ref(), pref);
    let mut anims = scene.light_anims().clone();
    assert_eq!(anims.file_ids(), [301_007]);
    let base = scene.omni_lights().to_vec();
    for model in &anims.models {
        for anim in &model.anims {
            let t = &anim.intensity;
            let lo = t.values.iter().copied().fold(f32::INFINITY, f32::min);
            let hi = t.values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            println!(
                "{} light {}: clock {:?}, {} intensity keys at {:?}..{:?}, values {lo}..{hi}",
                model.file_id,
                anim.light_id,
                model.seed.map(|p| p.tick()),
                t.times.len(),
                t.times.first(),
                t.times.last()
            );
        }
    }
    println!("chapter 4 static omni: {base:?}");

    let mut omni = base.clone();
    let mut seen = Vec::new();
    for _ in 0..(60 * 60) {
        anims.advance(1.0 / 60.0);
        let _ = anims.apply(&mut omni);
        let changed: Vec<usize> = (0..omni.len()).filter(|&i| omni[i] != base[i]).collect();
        assert!(
            changed.iter().all(|&i| i == 1),
            "only light 2 animates: {changed:?}"
        );
        seen.push(omni[1].2);
    }
    let (at_min, min) = seen
        .iter()
        .copied()
        .enumerate()
        .fold(
            (0, f32::INFINITY),
            |a, (i, v)| if v < a.1 { (i + 1, v) } else { a },
        );
    let max = seen.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    #[expect(clippy::cast_precision_loss, reason = "a mean over 3600 samples")]
    let mean = seen.iter().sum::<f32>() / seen.len() as f32;
    anims.hold(0.0);
    let _ = anims.apply(&mut omni);
    println!(
        "301007 light 2 intensity over 60 s: min {min} (frame {at_min}) mean {mean} max {max}; static {}; at t=0 {}",
        base[1].2, omni[1].2
    );
    assert!(max > min, "the intensity moves");
}
