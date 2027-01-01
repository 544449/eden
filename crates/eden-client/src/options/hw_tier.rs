//! The graphics defaults by device class (OURS): a pref never set takes its
//! tier's value in place of the spec default; a saved, imported or
//! window-set value wins, and so does a switch the user's environment set
//! (the caller's `fixed` set). No tier is the reference: every pref at its
//! spec default.
//!
//! The client's own first-run rule fills its graphics rows from the device's
//! caps and video memory; on any Vulkan device it gives what the specs
//! already hold, so the tiers touch only Eden's own render features, plus,
//! for the mobile tier, the client rows a phone cannot afford.

use super::{EdenPref, PrefId, RENDER_SCALE_50, enum_pref, value};

/// A device class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HwTier {
    /// A discrete GPU.
    Discrete,
    /// A discrete GPU with little memory of its own.
    SmallCard,
    /// An integrated GPU.
    Integrated,
    /// A phone, a tiled or portability-subset device, a virtual or CPU one.
    Mobile,
}

/// `EDEN_HW_TIER`'s names, with the reference (no tier).
pub const TIER_NAMES: [(&str, Option<HwTier>); 5] = [
    ("discrete", Some(HwTier::Discrete)),
    ("small", Some(HwTier::SmallCard)),
    ("integrated", Some(HwTier::Integrated)),
    ("mobile", Some(HwTier::Mobile)),
    ("reference", None),
];

/// The variable that pins the tier for a run ([`TIER_NAMES`]).
pub const TIER_ENV: &str = "EDEN_HW_TIER";

/// Shadow mode values ([`EdenPref::Shadows`]).
const SHADOWS_DYNAMIC: u32 = 0;
const SHADOWS_BAKED: u32 = 1;

/// No northern lights ([`EdenPref::DayNightAuroraMode`]).
const AURORA_NEVER: u32 = 2;

/// The tier a [`TIER_ENV`] text names: `Some(None)` the reference, `None`
/// an unknown name.
#[must_use]
pub fn from_name(text: &str) -> Option<Option<HwTier>> {
    let text = text.trim();
    TIER_NAMES
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(text))
        .map(|&(_, tier)| tier)
}

/// 1 for on, 0 for off.
const fn on(b: bool) -> u32 {
    if b { 1 } else { 0 }
}

/// `id`'s default on `tier`; `None` keeps the spec default.
#[must_use]
pub const fn tier_default(id: PrefId, tier: HwTier) -> Option<u32> {
    use HwTier::{Discrete as D, Integrated as I, Mobile as M, SmallCard as S};
    Some(match (id, tier) {
        (PrefId::Eden(EdenPref::Oit), _) => on(!matches!(tier, M)),
        // The small card's are off for its speed: old cards, most of them,
        // and each of these goes over the whole picture or the scene again.
        (
            PrefId::Eden(
                EdenPref::ContactShadows | EdenPref::AmbientOcclusion | EdenPref::WaterReflections,
            ),
            _,
        ) => on(matches!(tier, D | I)),
        (PrefId::Eden(EdenPref::Shadows), D | S | I) => SHADOWS_DYNAMIC,
        (PrefId::Eden(EdenPref::Shadows), M) => SHADOWS_BAKED,
        // Off: half the far side / the AO's resolution on a discrete card; Day
        // and Night's glow of flames on every other device; the
        // phone's anti-aliasing, water reflection detail and anisotropic
        // filtering, and of Day and Night what needs the scene's depth, the
        // light of fires and the water's longer shaders. Its sky, clouds and
        // grading stay.
        (PrefId::Eden(EdenPref::ShadowFarHalf | EdenPref::AoHalf), D)
        | (PrefId::Eden(EdenPref::DayNightLightGlow), S | I | M)
        | (
            PrefId::AntiAlias
            | PrefId::Enum(enum_pref::REFLECTIONS)
            | PrefId::Value(value::TEX_FILTER_MODE)
            | PrefId::Eden(
                EdenPref::DayNightHaze
                | EdenPref::DayNightSunRays
                | EdenPref::DayNightMoonRays
                | EdenPref::DayNightWater
                | EdenPref::DayNightFireLights
                | EdenPref::DayNightShadowHardening
                | EdenPref::WaterDepth,
            ),
            M,
        ) => 0,
        // Half the far side / the AO's resolution on a small card and an
        // integrated one.
        (PrefId::Eden(EdenPref::ShadowFarHalf | EdenPref::AoHalf), S | I)
        // On a discrete card only: what the light of what glows and the
        // shadows in the light of fires cost an integrated one was not
        // measured.
        | (PrefId::Eden(EdenPref::ScreenLight | EdenPref::DayNightFireShadows), D) => 1,
        (PrefId::Eden(EdenPref::ShadowSize), D) => super::SHADOW_SIZE_4096,
        // An integrated GPU: the 2048 side (the cascades ~3x cheaper there). A
        // small card: a quarter of the maps' memory.
        (PrefId::Eden(EdenPref::ShadowSize), S | I) => super::SHADOW_SIZE_2048,
        // On a discrete card only. The tinted shadows alone take 512 MiB at the
        // 4096 side.
        (
            PrefId::Eden(
                EdenPref::ReflectionProbe | EdenPref::WeatherVolumetric | EdenPref::ShadowTransmit,
            ),
            _,
        ) => on(matches!(tier, D)),
        (PrefId::Eden(EdenPref::DayNightAuroraMode), M) => AURORA_NEVER,
        // The phone's half the sides; a Mac of this tier draws them whole.
        (PrefId::Eden(EdenPref::RenderScale), M) if !cfg!(target_os = "macos") => RENDER_SCALE_50,
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
