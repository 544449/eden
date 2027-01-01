#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::super::{EdenPref, OptionsPrefs, PrefId, RENDER_SCALE_50, enum_pref, spec, value};
use super::{HwTier, TIER_NAMES, from_name, tier_default};

const TIERS: [HwTier; 4] = [
    HwTier::Discrete,
    HwTier::SmallCard,
    HwTier::Integrated,
    HwTier::Mobile,
];

/// Every pref the table gives a default for, any tier.
fn tiered() -> Vec<PrefId> {
    let eden = EdenPref::ALL.iter().map(|&p| PrefId::Eden(p));
    let client = [
        PrefId::AntiAlias,
        PrefId::Enum(enum_pref::REFLECTIONS),
        PrefId::Value(value::TEX_FILTER_MODE),
    ];
    eden.chain(client)
        .filter(|&id| TIERS.iter().any(|&t| tier_default(id, t).is_some()))
        .collect()
}

/// A tier's default stands in only for a pref never set: a saved value wins
/// on every tier, and no tier is the spec default.
///
/// Fails when the tier is read before the set value.
#[test]
fn tier_defaults_never_override_a_saved_value() {
    let mut checked = 0;
    for tier in TIERS {
        for id in tiered() {
            let mut p = OptionsPrefs::new();
            p.set_tier(Some(tier));
            let fallback = spec(id).unwrap().default;
            let mine = tier_default(id, tier).unwrap_or(fallback);
            assert_eq!(p.get(id), mine, "{id:?} on {tier:?}");
            if mine == fallback {
                continue;
            }
            // The spec default, saved: it wins over the tier's.
            let _ = p.set(id, fallback);
            assert!(p.is_set(id), "{id:?} saved");
            assert_eq!(
                p.get(id),
                fallback,
                "{id:?} on {tier:?}: the saved value wins"
            );
            checked += 1;
        }
    }
    assert!(checked > 10, "the tiers differ from the specs somewhere");
    let p = OptionsPrefs::new();
    assert_eq!(
        p.get(PrefId::Eden(EdenPref::Oit)),
        1,
        "the reference: spec default"
    );
}

/// The mobile tier: half the sides except on macOS, no anti-aliasing, the shadow baked, no
/// contact shadow, AO, OIT or water reflection, no reflection detail, no
/// anisotropic filtering.
#[test]
fn tier_m_matches_the_android_defaults() {
    let mut p = OptionsPrefs::new();
    p.set_tier(Some(HwTier::Mobile));
    let eden = |pref| EdenPref::env_text(pref, p.get(PrefId::Eden(pref)));
    let scale = if cfg!(target_os = "macos") {
        super::super::RENDER_SCALE_OFF
    } else {
        RENDER_SCALE_50
    };
    assert_eq!(eden(EdenPref::RenderScale), scale.to_string());
    assert_eq!(p.get(PrefId::Eden(EdenPref::RenderScale)), scale);
    assert_eq!(eden(EdenPref::Shadows), "baked");
    for pref in [
        EdenPref::ContactShadows,
        EdenPref::AmbientOcclusion,
        EdenPref::Oit,
        EdenPref::WaterReflections,
    ] {
        assert_eq!(eden(pref), "0", "{pref:?}");
    }
    assert_eq!(p.get(PrefId::AntiAlias), 0);
    assert_eq!(p.get(PrefId::Enum(enum_pref::REFLECTIONS)), 0);
    assert_eq!(p.get(PrefId::Value(value::TEX_FILTER_MODE)), 0);
}

/// The table's desktop cells: dynamic shadows on both, far-half and the 2048
/// shadow side on the integrated only, full-resolution AO, the probe,
/// volumetric weather and the see-through objects' tinted shadows on the
/// discrete only.
///
/// Fails when the integrated tier gets the tinted shadows.
#[test]
fn the_desktop_tiers_follow_the_table() {
    let get = |tier, pref| tier_default(PrefId::Eden(pref), tier);
    for tier in [HwTier::Discrete, HwTier::Integrated] {
        assert_eq!(get(tier, EdenPref::Shadows), Some(0), "dynamic");
        assert_eq!(get(tier, EdenPref::Oit), Some(1));
    }
    assert_eq!(get(HwTier::Integrated, EdenPref::ShadowFarHalf), Some(1));
    assert_eq!(get(HwTier::Discrete, EdenPref::ShadowFarHalf), Some(0));
    assert_eq!(
        get(HwTier::Integrated, EdenPref::ShadowSize),
        Some(crate::options::SHADOW_SIZE_2048)
    );
    assert_eq!(
        get(HwTier::Discrete, EdenPref::ShadowSize),
        Some(crate::options::SHADOW_SIZE_4096)
    );
    assert_eq!(get(HwTier::Discrete, EdenPref::AoHalf), Some(0));
    assert_eq!(get(HwTier::Integrated, EdenPref::AoHalf), Some(1));
    for pref in [
        EdenPref::ReflectionProbe,
        EdenPref::WeatherVolumetric,
        EdenPref::ShadowTransmit,
    ] {
        assert_eq!(get(HwTier::Discrete, pref), Some(1), "{pref:?}");
        assert_eq!(get(HwTier::Integrated, pref), Some(0), "{pref:?}");
    }
    assert_eq!(get(HwTier::Mobile, EdenPref::ShadowTransmit), Some(0));
}

/// A small card differs from an integrated GPU in three settings alone, all
/// off, and a discrete card with memory enough keeps every one of them.
///
/// Fails when the small card gets the ambient occlusion or the tinted shadows.
#[test]
fn a_small_card_is_the_integrated_tier_without_three() {
    let off = [
        EdenPref::ContactShadows,
        EdenPref::AmbientOcclusion,
        EdenPref::WaterReflections,
    ]
    .map(PrefId::Eden);
    for id in tiered() {
        let small = tier_default(id, HwTier::SmallCard);
        if off.contains(&id) {
            assert_eq!(small, Some(0), "{id:?}");
            assert_eq!(tier_default(id, HwTier::Discrete), Some(1), "{id:?}");
        } else {
            assert_eq!(small, tier_default(id, HwTier::Integrated), "{id:?}");
        }
    }
}

/// Day and Night's settings by tier, and the light of what glows: a discrete
/// card has them all, with that and the shadows in the light of fires; an
/// integrated one neither these nor the glow; a phone nothing that needs the
/// scene's depth, the water's or the lights' shaders; its sky, clouds and
/// grading stay.
///
/// Fails when the glow is on for an integrated GPU, or the light of what glows
/// or the shadows are left out of the table or on for an integrated GPU.
#[test]
fn day_and_night_by_tier() {
    use crate::day_night::rows::{light_settings, settings, shadow_settings};
    use crate::day_night::settings::AuroraMode;
    let on = |tier| {
        let mut p = OptionsPrefs::new();
        p.set_tier(tier);
        (settings(&p), light_settings(&p), shadow_settings(&p))
    };
    let (day, lights, shadows) = on(None);
    assert!(!day.image.screen_light && !lights.shadows, "the reference");
    let (mut all, mut casting) = (day, lights);
    all.image.screen_light = true;
    casting.shadows = true;
    assert_eq!(on(Some(HwTier::Discrete)), (all, casting, shadows));

    let mut no_glow = day;
    no_glow.image.glow = 0.0;
    assert_eq!(on(Some(HwTier::Integrated)), (no_glow, lights, shadows));

    let (phone, lights, shadows) = on(Some(HwTier::Mobile));
    let mut wanted = no_glow;
    wanted.haze = false;
    wanted.sun_rays = 0.0;
    wanted.moon_rays = 0.0;
    wanted.water.enabled = false;
    wanted.aurora_mode = AuroraMode::Never;
    assert_eq!(phone, wanted);
    assert!(!lights.enabled && !lights.shadows && shadows.contact_hardening <= 0.0);
}

/// The water's depth and its light patterns are on everywhere but on a
/// phone; the snow's glint is nobody's default, on any tier.
///
/// Fails when the water's row starts off or a phone gets it, or a tier or the
/// row switches the glint on.
#[test]
fn every_tier_but_a_phone_has_water_depth_and_none_has_snow_glint() {
    let (depth, glint) = (EdenPref::WaterDepth, EdenPref::SnowGlint);
    for tier in std::iter::once(None).chain(TIERS.map(Some)) {
        let mut p = OptionsPrefs::new();
        p.set_tier(tier);
        let wanted = if tier == Some(HwTier::Mobile) {
            "0"
        } else {
            "1"
        };
        let given = depth.env_text(p.get(PrefId::Eden(depth)));
        assert_eq!(given, wanted, "{tier:?}");
        assert_eq!(p.get(PrefId::Eden(glint)), 0, "{tier:?}");
    }
    assert_eq!((glint.env_text(0), glint.env_text(1)), ("0", "1"));
}

/// `EDEN_HW_TIER` names each tier and the reference; an unknown name is
/// none.
#[test]
fn the_tier_names_parse() {
    for (name, tier) in TIER_NAMES {
        assert_eq!(from_name(name), Some(tier));
    }
    assert_eq!(from_name(" Integrated "), Some(Some(HwTier::Integrated)));
    assert_eq!(from_name("fast"), None);
}
