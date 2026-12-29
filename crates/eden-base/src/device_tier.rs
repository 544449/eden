//! The graphics defaults' device class of this run.

use std::sync::OnceLock;

use eden_client::options::{HwTier, OptionsPrefs, hw_tier};
use eden_render::device::HwClass;

/// The shot runs whose pages are laid out at a fixed level (each sets it).
pub const SHOT_ENVS: [&str; 4] = [
    crate::run_env::UI_SHOT_ENV,
    crate::run_env::WORLD_SHOT_ENV,
    crate::run_env::PREGAME_SHOT_ENV,
    crate::run_env::INGAME_SHOT_ENV,
];

/// The headless runs whose pictures and timings must not change with the
/// machine: the shot runs ([`SHOT_ENVS`]), the map shot and its timing runs
/// (`EDEN_SHOT`). A window's frame timing is not one: it measures what that
/// window runs, its tier included.
pub const REFERENCE_ENVS: [&str; 5] = [
    SHOT_ENVS[0],
    SHOT_ENVS[1],
    SHOT_ENVS[2],
    SHOT_ENVS[3],
    crate::run_env::MAP_SHOT_ENV,
];

/// Whether this run takes the reference graphics defaults: any of
/// [`REFERENCE_ENVS`] `is_set`.
pub fn reference_run(is_set: impl Fn(&str) -> bool) -> bool {
    REFERENCE_ENVS.iter().any(|&env| is_set(env))
}

/// The graphics defaults' device class for this run, decided once:
/// `EDEN_HW_TIER` names it (`reference`: none); else none in a test build
/// or a headless shot or timing run ([`REFERENCE_ENVS`]), so pictures do
/// not change with the machine; else the phone's on Android; else the best
/// device's class (`eden_render::device::hw_probe`, before any window).
pub fn hw_tier() -> Option<HwTier> {
    static TIER: OnceLock<Option<HwTier>> = OnceLock::new();
    *TIER.get_or_init(|| {
        let pinned = std::env::var_os(hw_tier::TIER_ENV).map(|t| t.to_string_lossy().into_owned());
        if pinned
            .as_deref()
            .is_some_and(|text| hw_tier::from_name(text).is_none())
        {
            crate::report::report(&format_args!(
                "{}: unknown tier; the reference defaults",
                hw_tier::TIER_ENV
            ));
        }
        let reference = cfg!(any(test, feature = "test-support"))
            || reference_run(|env| std::env::var_os(env).is_some());
        let tier = decide_tier(
            pinned.as_deref(),
            reference,
            cfg!(target_os = "android"),
            eden_render::device::hw_probe,
        );
        tracing::info!(?tier, "graphics defaults tier");
        tier
    })
}

/// The defaults of this run's tier ([`hw_tier()`]), nothing saved.
pub fn tier_defaults() -> OptionsPrefs {
    let mut prefs = OptionsPrefs::new();
    prefs.set_tier(hw_tier());
    prefs
}

/// Whether this run's device draws the map's baked shade only: a phone, whose
/// GPU has no room for shadow maps drawn anew each frame.
pub fn baked_shadows_only() -> bool {
    hw_tier() == Some(HwTier::Mobile)
}

/// The tier decision: `pinned` (`EDEN_HW_TIER`'s text) names it (an unknown
/// name is the reference); else a `reference` run (a test build, a shot)
/// takes none; else `android` is mobile; else `probe`'s device class.
pub fn decide_tier(
    pinned: Option<&str>,
    reference: bool,
    android: bool,
    probe: impl FnOnce() -> Option<HwClass>,
) -> Option<HwTier> {
    if let Some(text) = pinned {
        return hw_tier::from_name(text).flatten();
    }
    if reference {
        return None;
    }
    if android {
        return Some(HwTier::Mobile);
    }
    probe().map(|class| match class {
        HwClass::Discrete => HwTier::Discrete,
        HwClass::SmallCard => HwTier::SmallCard,
        HwClass::Integrated => HwTier::Integrated,
        HwClass::Mobile => HwTier::Mobile,
    })
}
