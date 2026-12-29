//! GWToolbox's `/pref` and `/custommarker` commands (`ChatCommands.cpp`), the rules; the
//! world answers them (`eden-cli` `world_ui::chat_cmds::part2`).
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`PREFS`], [`sanitise`], [`plan`] | `CmdPref` 709–735 over `getPrefCommandOptions` 669–706: a client pref by its label decoded in English and slugged (`SanitisePrefName` 628–632); `CmdValuePref` 559–577, `CmdEnumPref` 581–610, `CmdFlagPref` 614–626 |
//! | [`custom_marker`] | `CmdCustomMarker` 1973–1984: `clear`, or `<x> <y>` world-map coordinates → `QuestModule::SetCustomQuestMarker` |
//!
//! **The prefs Eden sets** are the rows whose preference Eden's Options
//! model holds ([`crate::options::spec`]), by the game's own index (not
//! GWCA's: Eden's `VERTICAL_SYNC` is `0x41`, GWCA's `WaitForVSync` `0x54` is
//! wrong, `options.rs`). **Left out** (no Eden pref, or one Eden does not
//! act on): the five chat channel flags (GWCA `0x4`, `0x6`–`0xa`),
//! `EnableGamepad`, `TextLanguage` / `AudioLanguage` (Eden's language switch is
//! not driven by the pref).
//!
//! Source: behaviour transcribed from GWToolbox++ `ChatCommands.cpp`,
//! `TextUtils.h`, `Constants/EncStrings.h` (MIT). The pref indices are the
//! game's; GWCA is named only where it is wrong.

use crate::options::{PrefId, enum_pref, flag, value};

/// `pref_syntax` (309), two lines.
pub const PREF_SYNTAX: [&str; 2] = [
    "'/pref [preference] [number (0-4)]' set the in-game preference setting.",
    "'/pref list' to list the preferences available to set.",
];
/// `CmdPref`'s unknown line; `%1` the word typed.
pub const PREF_UNKNOWN: &str =
    "Unknown preference \"%1\". Type '/pref list' to see the preferences you can set.";
/// `CmdPref list`'s heading; the slugs follow, joined by ", ".
pub const PREF_LIST: &str = "/pref options:";
/// The current value line; `%1` the word typed, `%2` the value.
pub const PREF_CURRENT: &str = "Current preference value for %1 is %2";
/// The enum's values line; `%1` the word typed, `%2` the values.
pub const PREF_VALUES: &str = "Available values for %1: %2";
/// `custommarker_syntax` (348–349), two lines.
pub const MARKER_SYNTAX: [&str; 2] = [
    "'/custommarker <x> <y>' to place a custom marker at world map coordinates (x, y).",
    "'/custommarker clear' to remove the custom marker.",
];

/// Which `Cmd…Pref` handles a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefKind {
    /// `CmdFlagPref`.
    Flag,
    /// `CmdValuePref`.
    Value,
    /// `CmdEnumPref`.
    Enum,
}

/// A row's label: a client string (`GW::EncStrings`), decoded in English,
/// or GWToolbox's literal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefLabel {
    /// A string id.
    Id(u32),
    /// A literal (`\x108\x107…\x1`).
    Literal(&'static str),
}

/// One `/pref` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrefRow {
    /// Its label.
    pub label: PrefLabel,
    /// Eden's pref.
    pub id: PrefId,
    /// Its handler.
    pub kind: PrefKind,
}

const fn row(label: PrefLabel, id: PrefId, kind: PrefKind) -> PrefRow {
    PrefRow { label, id, kind }
}

/// `getPrefCommandOptions`' rows Eden sets, in its order (module docs for
/// the ones left out).
pub const PREFS: [PrefRow; 18] = [
    // `VerticalSync` 0x559. GWToolbox writes GWCA's `WaitForVSync` 0x54,
    // which is another preference; Eden writes the vertical sync flag
    // (a GWToolbox bug not ported).
    row(
        PrefLabel::Id(0x559),
        PrefId::Flag(flag::VERTICAL_SYNC),
        PrefKind::Flag,
    ),
    // `FullScreenGamma` 0x558.
    row(
        PrefLabel::Id(0x558),
        PrefId::Value(value::FULLSCREEN_GAMMA),
        PrefKind::Value,
    ),
    // `AntiAliasing` 0x554: enum 1, which Eden's model keeps in its
    // anti-aliasing row ([`to_model`]).
    row(PrefLabel::Id(0x554), PrefId::AntiAlias, PrefKind::Enum),
    // `ShaderQuality` 0xac88.
    row(
        PrefLabel::Id(0xac88),
        PrefId::Enum(enum_pref::SHADER_QUALITY),
        PrefKind::Enum,
    ),
    // `TerrainQuality` 0x56c.
    row(
        PrefLabel::Id(0x56c),
        PrefId::Enum(enum_pref::TERRAIN_QUALITY),
        PrefKind::Enum,
    ),
    // `Reflections` 0x567.
    row(
        PrefLabel::Id(0x567),
        PrefId::Enum(enum_pref::REFLECTIONS),
        PrefKind::Enum,
    ),
    // `ShadowQuality` 0x578.
    row(
        PrefLabel::Id(0x578),
        PrefId::Enum(enum_pref::SHADOW_QUALITY),
        PrefKind::Enum,
    ),
    // `InterfaceSize` 0x573.
    row(
        PrefLabel::Id(0x573),
        PrefId::Enum(enum_pref::INTERFACE_SIZE),
        PrefKind::Enum,
    ),
    // `TextureQuality` 0x57e (`TextureLod`).
    row(
        PrefLabel::Id(0x57e),
        PrefId::Value(value::TEXTURE_LOD),
        PrefKind::Value,
    ),
    // `InGameClock` 0x13419.
    row(
        PrefLabel::Id(0x1_3419),
        PrefId::Value(value::CLOCK_MODE),
        PrefKind::Value,
    ),
    // `MasterVolume` 0x13416.
    row(
        PrefLabel::Id(0x1_3416),
        PrefId::Value(value::VOL_MASTER),
        PrefKind::Value,
    ),
    // `MusicVolume` 0x585.
    row(
        PrefLabel::Id(0x585),
        PrefId::Value(value::VOL_MUSIC),
        PrefKind::Value,
    ),
    // `DisableMouseWalking` 0x571: the raw flag, as GWToolbox writes it.
    row(
        PrefLabel::Id(0x571),
        PrefId::Flag(flag::MOUSE_WALKING),
        PrefKind::Flag,
    ),
    row(
        PrefLabel::Literal("Show Foe Names"),
        PrefId::Flag(flag::FOE_NAMES),
        PrefKind::Flag,
    ),
    row(
        PrefLabel::Literal("Show Ally Names"),
        PrefId::Flag(flag::ALLY_NAMES),
        PrefKind::Flag,
    ),
    // `LegacyStartMissionButton` 0x1396b.
    row(
        PrefLabel::Id(0x1_396b),
        PrefId::Flag(flag::LEGACY_MISSION_BUTTON),
        PrefKind::Flag,
    ),
    // `EnableMobileHUD` 0x13b4d.
    row(
        PrefLabel::Id(0x1_3b4d),
        PrefId::Flag(flag::MOBILE_HUD),
        PrefKind::Flag,
    ),
    // `Resolution` 0x546 (`ScreenBorderless`).
    row(
        PrefLabel::Id(0x546),
        PrefId::Value(value::SCREEN_BORDERLESS),
        PrefKind::Value,
    ),
];

/// `SanitisePrefName`: `ToSlug` (punctuation out, a space to `_`,
/// lowercase), then punctuation out again (which takes the `_`). **OURS**:
/// `RemoveDiacritics` is not applied (the labels are English).
#[must_use]
pub fn sanitise(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_ascii_punctuation() && *c != ' ')
        .flat_map(char::to_lowercase)
        .collect()
}

/// What a value change asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefWrite {
    /// Set to this.
    To(u32),
    /// `toggle`: the flag flipped.
    Toggle,
}

/// What one `/pref <name> [arg]` does, as its handler.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrefPlan {
    /// The write.
    pub write: Option<PrefWrite>,
    /// The current value line.
    pub current: bool,
    /// The available values line (`CmdEnumPref`).
    pub values: bool,
    /// The syntax lines (`CmdValuePref`'s `Log::Error(pref_syntax)`).
    pub syntax: bool,
}

/// The handler of `kind` given `arg` (the word after the name).
#[must_use]
pub fn plan(kind: PrefKind, arg: Option<&str>) -> PrefPlan {
    let number = arg.and_then(|a| crate::qol::dialog::parse_uint(a, 10));
    match kind {
        PrefKind::Value => match number {
            Some(v) => PrefPlan {
                write: Some(PrefWrite::To(v)),
                ..PrefPlan::default()
            },
            None => PrefPlan {
                current: arg.is_none(),
                syntax: true,
                ..PrefPlan::default()
            },
        },
        PrefKind::Enum => match number {
            Some(v) => PrefPlan {
                write: Some(PrefWrite::To(v)),
                ..PrefPlan::default()
            },
            None => PrefPlan {
                current: arg.is_none(),
                values: true,
                ..PrefPlan::default()
            },
        },
        PrefKind::Flag => match arg {
            None => PrefPlan {
                current: true,
                ..PrefPlan::default()
            },
            Some("toggle") => PrefPlan {
                write: Some(PrefWrite::Toggle),
                ..PrefPlan::default()
            },
            Some(_) => PrefPlan {
                write: number.map(|v| PrefWrite::To(u32::from(v == 1))),
                ..PrefPlan::default()
            },
        },
    }
}

/// The enum's MSAA values (`EnumPreference::AntiAliasing`: 0 none, 1..=4
/// 2x/3x/4x/8x, `enum_pref::ANTI_ALIASING`).
const ANTI_ALIASING_MAX: u32 = 4;

/// The model's value for the client pref's `v`: the anti-aliasing row is
/// 0 none, 1 FXAA, 2..=5 MSAA, so MSAA `k` is row `k + 1` (GWToolbox writes
/// enum 1 alone and leaves the FXAA flag; Eden's row sets both, so `0` also
/// turns FXAA off). Every other pref as it is.
#[must_use]
pub fn to_model(id: PrefId, v: u32) -> u32 {
    match id {
        PrefId::AntiAlias if v == 0 => 0,
        PrefId::AntiAlias => v.saturating_add(1),
        _ => v,
    }
}

/// The client pref's value for the model's `v` ([`to_model`]'s inverse;
/// the FXAA row reads as MSAA none).
#[must_use]
pub fn from_model(id: PrefId, v: u32) -> u32 {
    match id {
        PrefId::AntiAlias => v.saturating_sub(1),
        _ => v,
    }
}

/// The values an enum pref may hold (`GetPreferenceOptions`; Eden's model of
/// the game's limits, [`crate::options::spec`]).
#[must_use]
pub fn enum_values(id: PrefId) -> Vec<u32> {
    use crate::options::Domain;
    if id == PrefId::AntiAlias {
        return (0..=ANTI_ALIASING_MAX).collect();
    }
    match crate::options::spec(id).map(|s| s.domain) {
        Some(Domain::Set(set)) => set.to_vec(),
        Some(Domain::Range(lo, hi)) => (lo..=hi).collect(),
        Some(Domain::Bool) => vec![0, 1],
        None => Vec::new(),
    }
}

/// `/custommarker`'s argument.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MarkerArg {
    /// `clear`: `ClearCustomQuestMarker`.
    Clear,
    /// `<x> <y>`: world-map coordinates.
    At([f32; 2]),
}

/// `CmdCustomMarker`'s parse: exactly `clear`, or two numbers first
/// (`ParseFloat`; Rust's float parse); `None`: the syntax.
#[must_use]
pub fn custom_marker(args: &[String]) -> Option<MarkerArg> {
    if let [only] = args
        && only == "clear"
    {
        return Some(MarkerArg::Clear);
    }
    let [x, y, ..] = args else {
        return None;
    };
    // `nan` and `inf` parse as floats; they are no place on the map.
    let num = |s: &String| s.parse::<f32>().ok().filter(|n| n.is_finite());
    Some(MarkerArg::At([num(x)?, num(y)?]))
}

#[cfg(test)]
mod tests;
