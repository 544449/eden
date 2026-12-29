//! GWToolbox's colours as Eden's prefs. A colour pref holds
//! GWToolbox's `Color` word as it persists it, `0xAARRGGBB` (`Color.h`
//! `SettingColor`: "persists it as a 0xAARRGGBB hex string"; `ImU32` with
//! `IMGUI_USE_BGRA_PACKED_COLOR`, `imconfig.h` 52), so every GWToolbox
//! default reads here as written there (`Colors::ARGB(102, 0, 255, 0)` =
//! `0x6600_ff00`). The picker's conversions are `ImGui`'s (GWToolbox's
//! `ColorEdit4`, `imgui.cpp` `ColorConvertRGBtoHSV` / `ColorConvertHSVtoRGB`,
//! `imgui_widgets.cpp` `ColorEdit4`'s hex input).
//!
//! Source: transcribed from GWToolbox++ `Color.h` and its vendored Dear
//! `ImGui` (MIT). The Distance bands are the client's skill-table radii,
//! except Spellcast 1248, which is GWCA's.

use crate::chat::channel::CommType;
use crate::options::{EdenPref, OptionsPrefs, PrefId};

/// A colour pref's value, `0xAARRGGBB`.
pub type Argb = u32;

/// `Colors::White`.
pub const WHITE: Argb = rgb(0xff, 0xff, 0xff);

/// Every colour row with GWToolbox's default.
pub const PREFS: [(EdenPref, Argb); 127] = [
    // `SkillbarWidget.h` 35–37.
    (EdenPref::SkillColourLong, argb(50, 0, 255, 0)),
    (EdenPref::SkillColourMedium, argb(50, 255, 255, 0)),
    (EdenPref::SkillColourShort, argb(80, 255, 0, 0)),
    // `SkillbarWidget.h` 46–48.
    (EdenPref::SkillColourText, WHITE),
    (EdenPref::SkillColourOutline, 0),
    (EdenPref::SkillColourBorder, argb(100, 255, 255, 255)),
    // `Pcons.cpp` 39.
    (EdenPref::PconsEnabledColour, argb(102, 0, 255, 0)),
    // `DistanceWidget.h` 30–36.
    (EdenPref::DistanceColourAdjacent, WHITE),
    (EdenPref::DistanceColourNearby, WHITE),
    (EdenPref::DistanceColourArea, WHITE),
    (EdenPref::DistanceColourEarshot, WHITE),
    (EdenPref::DistanceColourCast, WHITE),
    (EdenPref::DistanceColourSpirit, WHITE),
    (EdenPref::DistanceColourCompass, WHITE),
    // `TitleTrackerWidget.h` 37–41.
    (EdenPref::TitleColourBackground, rgb(30, 30, 30)),
    (EdenPref::TitleColourLabel, WHITE),
    (EdenPref::TitleColourTier, WHITE),
    (EdenPref::TitleColourBar, rgb(110, 83, 123)),
    (EdenPref::TitleColourOverlay, WHITE),
    // `ItemTooltipModule.cpp` 35: GWCA `ColorItemBasic`.
    (EdenPref::SalvageColour, WHITE),
    // `BondsWidget.h` 26.
    (EdenPref::BondsBackground, argb(76, 0, 0, 0)),
    // `PartyDamage.h` 51–54.
    (EdenPref::DamageColourBackground, argb(76, 0, 0, 0)),
    (EdenPref::DamageColourDamage, argb(76, 0, 0, 0)),
    (EdenPref::DamageColourRecent, argb(205, 102, 153, 230)),
    (EdenPref::DamageColourHealing, argb(205, 102, 230, 102)),
    // `SymbolsRenderer.h` 22 `color_quest_line` (read through
    // `QuestPathPrefs::line_colour`, not `FeatureColours`).
    (EdenPref::QuestLineColour, argb(255, 0x22, 0xef, 0x22)),
    // The pathing map: GWToolbox's `Minimap.cpp :96-97`, and Eden's outline.
    (EdenPref::PathingMapFillColour, 0xFF99_9999),
    (EdenPref::PathingMapShadowColour, 0xFF12_0808),
    (EdenPref::PathingMapOutlineColour, 0xFF40_4040),
    // The Vanquish overlay: `VanquishMapOverlayWidget.h` `Settings`.
    (EdenPref::VanquishColourInaccessible, 0xBE00_0000),
    (EdenPref::VanquishColourBorder, 0xA0C8_DCFF),
    (EdenPref::VanquishColourFog, 0x8C00_0000),
    (EdenPref::VanquishColourFrontier, 0xC8FF_C832),
    (EdenPref::VanquishColourCompass, 0x64B4_DCFF),
    (EdenPref::VanquishColourAlive, 0xFF46_82FF),
    (EdenPref::VanquishColourStale, 0xB4FF_B432),
    (EdenPref::VanquishColourOutline, 0xC800_0000),
    // `MissionMapWidget.h` `terrain_shade_color`,
    // `terrain_border_color`.
    (EdenPref::MissionMapWalkShade, argb(80, 90, 90, 90)),
    (EdenPref::MissionMapWalkBorder, argb(100, 220, 220, 220)),
    // `FriendListWindow.h` `hover_background_color`.
    (EdenPref::FriendsHoverColour, 0x3399_9999),
    // `price_color_default`, GWCA
    // `ColorItemBasic`.
    (EdenPref::PriceColour, WHITE),
    // `nicholas_color_default`, GWCA
    // `ColorItemUnique`.
    (EdenPref::NicholasColour, 0xFF00_FF00),
    // The client's timestamp colour; GWToolbox's own
    // default `RGB(0xc0, 0xc0, 0xbf)` (`ChatSettings.h` 90) is not the client's.
    (EdenPref::ChatTimestampColour, 0xC8FF_FFFF),
    (EdenPref::BondsLowAttributeOverlay, argb(76, 0, 0, 0)),
    // The client's channel colours (`GetDefaultColors`).
    (EdenPref::ChatSenderLocal, CommType::All.name_colour()),
    (EdenPref::ChatMessageLocal, CommType::All.message_colour()),
    (EdenPref::ChatSenderGuild, CommType::Guild.name_colour()),
    (EdenPref::ChatMessageGuild, CommType::Guild.message_colour()),
    (EdenPref::ChatSenderTeam, CommType::Group.name_colour()),
    (EdenPref::ChatMessageTeam, CommType::Group.message_colour()),
    (EdenPref::ChatSenderTrade, CommType::Trade.name_colour()),
    (EdenPref::ChatMessageTrade, CommType::Trade.message_colour()),
    (
        EdenPref::ChatSenderAlliance,
        CommType::Alliance.name_colour(),
    ),
    (
        EdenPref::ChatMessageAlliance,
        CommType::Alliance.message_colour(),
    ),
    (
        EdenPref::ChatSenderWhispers,
        CommType::Whisper.name_colour(),
    ),
    (
        EdenPref::ChatMessageWhispers,
        CommType::Whisper.message_colour(),
    ),
    (EdenPref::ChatSenderEmotes, CommType::Emote.name_colour()),
    (
        EdenPref::ChatMessageEmotes,
        CommType::Emote.message_colour(),
    ),
    (EdenPref::ChatSenderOther, CommType::Global.name_colour()),
    (
        EdenPref::ChatMessageOther,
        CommType::Global.message_colour(),
    ),
    // The client's `@Name` colours (`ChatSettings.cpp` 33-52 = GWCA
    // `TextColor`, the same 18).
    (
        EdenPref::ChatTokenCinName,
        eden_text::markup::NAMED_COLOURS[0].1,
    ),
    (
        EdenPref::ChatTokenItemCommon,
        eden_text::markup::NAMED_COLOURS[1].1,
    ),
    (
        EdenPref::ChatTokenItemEnhance,
        eden_text::markup::NAMED_COLOURS[2].1,
    ),
    (
        EdenPref::ChatTokenItemUncommon,
        eden_text::markup::NAMED_COLOURS[3].1,
    ),
    (
        EdenPref::ChatTokenItemRare,
        eden_text::markup::NAMED_COLOURS[4].1,
    ),
    (
        EdenPref::ChatTokenItemUnique,
        eden_text::markup::NAMED_COLOURS[5].1,
    ),
    (
        EdenPref::ChatTokenItemUniquePvp,
        eden_text::markup::NAMED_COLOURS[6].1,
    ),
    (
        EdenPref::ChatTokenItemDull,
        eden_text::markup::NAMED_COLOURS[7].1,
    ),
    (
        EdenPref::ChatTokenItemBasic,
        eden_text::markup::NAMED_COLOURS[8].1,
    ),
    (
        EdenPref::ChatTokenItemBonus,
        eden_text::markup::NAMED_COLOURS[9].1,
    ),
    (
        EdenPref::ChatTokenItemAssign,
        eden_text::markup::NAMED_COLOURS[10].1,
    ),
    (
        EdenPref::ChatTokenItemCustom,
        eden_text::markup::NAMED_COLOURS[11].1,
    ),
    (
        EdenPref::ChatTokenItemRestrict,
        eden_text::markup::NAMED_COLOURS[12].1,
    ),
    (
        EdenPref::ChatTokenItemSell,
        eden_text::markup::NAMED_COLOURS[13].1,
    ),
    (
        EdenPref::ChatTokenLabel,
        eden_text::markup::NAMED_COLOURS[14].1,
    ),
    (
        EdenPref::ChatTokenQuest,
        eden_text::markup::NAMED_COLOURS[15].1,
    ),
    (
        EdenPref::ChatTokenSkillDull,
        eden_text::markup::NAMED_COLOURS[16].1,
    ),
    (
        EdenPref::ChatTokenWarning,
        eden_text::markup::NAMED_COLOURS[17].1,
    ),
    (EdenPref::BountyKillColourText, WHITE),
    (EdenPref::BountyKillColourShadow, argb(255, 0, 0, 0)),
    (EdenPref::BountyKillColourBackground, argb(128, 0, 0, 0)),
    // `SkillMonitorWidget.h` 18, 25, 28-31.
    (EdenPref::SkillMonitorBackground, argb(76, 0, 0, 0)),
    (
        EdenPref::SkillMonitorIndicatorColour,
        argb(255, 55, 153, 30),
    ),
    (EdenPref::SkillMonitorCompleted, argb(255, 219, 157, 14)),
    (EdenPref::SkillMonitorCasting, argb(255, 55, 153, 30)),
    (EdenPref::SkillMonitorCancelled, argb(255, 71, 24, 102)),
    (EdenPref::SkillMonitorInterrupted, argb(255, 71, 24, 102)),
    // `SkillbarWidget.h` 61-64.
    (EdenPref::SkillEffectColourText, WHITE),
    (EdenPref::SkillEffectColourBackground, argb(100, 0, 0, 0)),
    (EdenPref::SkillEffectColourProgress, argb(255, 0, 0, 255)),
    (EdenPref::SkillEffectColourBorder, argb(255, 0, 0, 0)),
    // `WorldMapWidget.cpp` `locked_area_highlight_color`;
    // the quest tints are `SymbolsRenderer.cpp` 57-59's other-quests and
    // quest colours.
    (EdenPref::WorldMapLockedColour, argb(96, 255, 160, 0)),
    (EdenPref::WorldMapQuestOtherColour, argb(0, 0, 0x64, 0)),
    (
        EdenPref::WorldMapQuestActiveColour,
        argb(255, 0x22, 0xef, 0x22),
    ),
    // `SymbolsRenderer.h` 24-25.
    (EdenPref::MinimapNorthColour, 0xFFFF_8000),
    (EdenPref::MinimapSymbolModifier, 0x001E_1E1E),
    // `CustomRenderer.h` 205.
    (EdenPref::MinimapMarkerColour, 0xFFFF_FFFF),
    // `PathfindingWindow.h` 26-29.
    (
        EdenPref::NavmeshWallColour,
        crate::navmesh_overlay::WALL_DEFAULT,
    ),
    (
        EdenPref::NavmeshWallColourHi,
        crate::navmesh_overlay::WALL_HI_DEFAULT,
    ),
    (
        EdenPref::NavmeshConnectionColour,
        crate::navmesh_overlay::CONNECTION_DEFAULT,
    ),
    (
        EdenPref::NavmeshConnectionColourHi,
        crate::navmesh_overlay::CONNECTION_HI_DEFAULT,
    ),
    // `RangeRenderer.cpp` 37-39.
    (EdenPref::MinimapHosColour, 0xFF88_1188),
    (EdenPref::MinimapChainAggroColour, 0x0099_4444),
    (EdenPref::MinimapResAggroColour, 0x64D6_D6D6),
    // `RangeRenderer.cpp` 40.
    (EdenPref::MinimapShadowStepColour, argb(200, 128, 0, 128)),
    // `PingsLinesRenderer.h` 195-196 and
    // `Marker::color`.
    (
        EdenPref::MinimapShadowStepMarkColour,
        argb(200, 128, 0, 128),
    ),
    (
        EdenPref::MinimapShadowStepLineColour,
        argb(155, 128, 0, 128),
    ),
    (
        EdenPref::MinimapShadowStepLineMaxColour,
        argb(255, 255, 0, 128),
    ),
    // `CustomRenderer.h` 201, `Minimap.h` 119 and
    // 105 (the background's "Restore Defaults", `Minimap.cpp` 1114).
    (EdenPref::MinimapHeroFlagColour, 0xFF66_6677),
    (EdenPref::MinimapHeroControlsBackground, 0),
    (EdenPref::MinimapBackgroundColour, 0),
    // `EffectsMonitorWidget.h` (its
    // `color_text_effects`, `color_text_shadow`, `color_background`).
    (EdenPref::EffectsColourText, argb(255, 255, 255, 255)),
    (EdenPref::EffectsColourShadow, argb(255, 0, 0, 0)),
    (EdenPref::EffectsColourBackground, argb(128, 0, 0, 0)),
    // `FavorTracker.h` (`text_color`).
    (EdenPref::FavorTextColour, argb(255, 255, 255, 255)),
    // `PlaybookWidget.h` (`text_color`, `IM_COL32_WHITE`).
    (EdenPref::PlaybookTextColour, argb(255, 255, 255, 255)),
    // `AoeEffects.cpp` 289-290.
    (EdenPref::AoeEnemyColour, argb(51, 235, 40, 40)),
    (EdenPref::AoeAllyColour, argb(0, 40, 210, 70)),
    // `PingsLinesRenderer.h` (the defaults its
    // "Restore Defaults" sets, `PingsLinesRenderer.cpp` 45-46).
    (
        EdenPref::MinimapDrawingsColour,
        argb(0xFF, 0xFF, 0xFF, 0xFF),
    ),
    (EdenPref::MinimapPingsColour, argb(104, 255, 0, 0)),
    // `SkillRangeRingsModule.cpp` 38-40.
    (EdenPref::SkillRingsAoeColour, argb(255, 255, 120, 40)),
    (EdenPref::SkillRingsEarshotColour, argb(255, 80, 220, 120)),
    (EdenPref::SkillRingsEffectColour, argb(255, 190, 100, 255)),
    // Loot Beacons' gold-value tiers.
    (
        EdenPref::LootBeaconsValueLowColour,
        crate::loot_beacons::VALUE_LOW.argb,
    ),
    (
        EdenPref::LootBeaconsValueHighColour,
        crate::loot_beacons::VALUE_HIGH.argb,
    ),
    // `GoldWidget.h`, `FpsWidget.h` (`text_color`, `IM_COL32_WHITE`).
    (EdenPref::GoldTextColour, WHITE),
    (EdenPref::FpsTextColour, WHITE),
];

/// `pref`'s default in [`PREFS`] (0 for another pref).
#[must_use]
pub const fn default_of(pref: EdenPref) -> Argb {
    let mut rest: &[(EdenPref, Argb)] = &PREFS;
    while let [(row, argb), tail @ ..] = rest {
        if *row as u32 == pref as u32 {
            return *argb;
        }
        rest = tail;
    }
    0
}

/// The skill bar's colours (`SkillbarWidget::Settings`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillColours {
    /// `color_long`.
    pub long: Argb,
    /// `color_medium`.
    pub medium: Argb,
    /// `color_short`.
    pub short: Argb,
    /// `color_text_recharge`.
    pub text: Argb,
    /// `color_text_outline` (alpha 0: no outline).
    pub outline: Argb,
    /// `color_border`.
    pub border: Argb,
}

impl Default for SkillColours {
    fn default() -> Self {
        Self {
            long: default_of(EdenPref::SkillColourLong),
            medium: default_of(EdenPref::SkillColourMedium),
            short: default_of(EdenPref::SkillColourShort),
            text: default_of(EdenPref::SkillColourText),
            outline: default_of(EdenPref::SkillColourOutline),
            border: default_of(EdenPref::SkillColourBorder),
        }
    }
}

/// The Title Tracker's colours (`TitleTrackerWidget::Settings`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TitleColours {
    /// `progress_bar_background_color` (also "Widget background color").
    pub background: Argb,
    /// `title_label_color`.
    pub label: Argb,
    /// `tier_label_color`.
    pub tier: Argb,
    /// `progress_bar_foreground_color`.
    pub bar: Argb,
    /// `progress_overlay_label_color`.
    pub overlay: Argb,
}

impl Default for TitleColours {
    fn default() -> Self {
        Self {
            background: default_of(EdenPref::TitleColourBackground),
            label: default_of(EdenPref::TitleColourLabel),
            tier: default_of(EdenPref::TitleColourTier),
            bar: default_of(EdenPref::TitleColourBar),
            overlay: default_of(EdenPref::TitleColourOverlay),
        }
    }
}

/// The Distance widget's range colours, `Adjacent` … `Compass`.
pub const DISTANCE_PREFS: [EdenPref; 7] = [
    EdenPref::DistanceColourAdjacent,
    EdenPref::DistanceColourNearby,
    EdenPref::DistanceColourArea,
    EdenPref::DistanceColourEarshot,
    EdenPref::DistanceColourCast,
    EdenPref::DistanceColourSpirit,
    EdenPref::DistanceColourCompass,
];

/// Every feature's colours as set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureColours {
    /// The skill bar's colours.
    pub skill: SkillColours,
    /// `Pcon::enabled_bg_color`.
    pub pcons_enabled: Argb,
    /// `Adjacent` … `Compass`.
    pub distance: [Argb; 7],
    /// The title tracker's colours.
    pub title: TitleColours,
    /// `salvage_color`.
    pub salvage: Argb,
    /// `background`.
    pub bonds_background: Argb,
    /// `price_color`.
    pub price: Argb,
    /// `nicholas_color`.
    pub nicholas: Argb,
}

impl FeatureColours {
    /// The colours in `prefs`.
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs) -> Self {
        let get = |p| prefs.get(PrefId::Eden(p));
        Self {
            skill: SkillColours {
                long: get(EdenPref::SkillColourLong),
                medium: get(EdenPref::SkillColourMedium),
                short: get(EdenPref::SkillColourShort),
                text: get(EdenPref::SkillColourText),
                outline: get(EdenPref::SkillColourOutline),
                border: get(EdenPref::SkillColourBorder),
            },
            pcons_enabled: get(EdenPref::PconsEnabledColour),
            distance: DISTANCE_PREFS.map(get),
            title: TitleColours {
                background: get(EdenPref::TitleColourBackground),
                label: get(EdenPref::TitleColourLabel),
                tier: get(EdenPref::TitleColourTier),
                bar: get(EdenPref::TitleColourBar),
                overlay: get(EdenPref::TitleColourOverlay),
            },
            salvage: get(EdenPref::SalvageColour),
            bonds_background: get(EdenPref::BondsBackground),
            price: get(EdenPref::PriceColour),
            nicholas: get(EdenPref::NicholasColour),
        }
    }
}

/// `DistanceWidget::Draw`'s band (`DistanceWidget.cpp`): the first range
/// `d` is within, `Adjacent` … `Compass`; past the compass, none.
#[must_use]
pub fn distance_band(d: f32) -> Option<usize> {
    DISTANCE_RANGES.iter().position(|&r| d <= r)
}

/// The distance bands: the client's skill-table radii Adjacent 156, Nearby 240, Area 312, Earshot
/// 1000, Spirit 2500, Compass 5000, with GWToolbox/GWCA's Spellcast 1248. GWToolbox/GWCA use
/// 166, 252, 322, 1012 and 2512.
pub const DISTANCE_RANGES: [f32; 7] = [156.0, 240.0, 312.0, 1000.0, 1248.0, 2500.0, 5000.0];

/// The domain every colour pref takes: any word.
pub const DOMAIN: crate::options::Domain = crate::options::Domain::Range(0, u32::MAX);

/// `Colors::ARGB(a, r, g, b)`.
#[must_use]
pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> Argb {
    u32::from_be_bytes([a, r, g, b])
}

/// `Colors::RGB(r, g, b)`: opaque.
#[must_use]
pub const fn rgb(r: u8, g: u8, b: u8) -> Argb {
    argb(0xff, r, g, b)
}

/// `c` as straight RGBA bytes (Eden's draw colour).
#[must_use]
#[allow(
    clippy::many_single_char_names,
    reason = "the channels' and HSV's own letters, as ImGui's"
)]
pub const fn rgba(c: Argb) -> [u8; 4] {
    let [a, r, g, b] = c.to_be_bytes();
    [r, g, b, a]
}

/// Straight RGBA bytes as a colour pref.
#[must_use]
pub const fn from_rgba([r, g, b, a]: [u8; 4]) -> Argb {
    argb(a, r, g, b)
}

/// `ImGui::ColorConvertRGBtoHSV` over `c`: `[h, s, v]` in 0..=1, and the
/// alpha in 0..=1.
#[must_use]
#[allow(
    clippy::many_single_char_names,
    reason = "the channels' and HSV's own letters, as ImGui's"
)]
pub fn to_hsv(c: Argb) -> ([f32; 3], f32) {
    let [r, g, b, a] = rgba(c).map(|x| f32::from(x) / 255.0);
    let (mut r, mut g, mut b) = (r, g, b);
    let mut k = 0.0;
    if g < b {
        std::mem::swap(&mut g, &mut b);
        k = -1.0;
    }
    if r < g {
        std::mem::swap(&mut r, &mut g);
        k = -2.0 / 6.0 - k;
    }
    let chroma = r - if g < b { g } else { b };
    let h = (k + (g - b) / (6.0 * chroma + 1e-20)).abs();
    let s = chroma / (r + 1e-20);
    ([h, s, r], a)
}

/// `ImGui::ColorConvertHSVtoRGB`, then the alpha: a colour pref.
#[must_use]
#[allow(
    clippy::many_single_char_names,
    reason = "the channels' and HSV's own letters, as ImGui's"
)]
pub fn from_hsv([h, s, v]: [f32; 3], alpha: f32) -> Argb {
    let (r, g, b) = if s == 0.0 {
        (v, v, v)
    } else {
        let h = (h % 1.0) / (60.0 / 360.0);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the hue's sixth, 0..=5"
        )]
        let i = h as u32;
        #[allow(clippy::cast_precision_loss, reason = "0..=5")]
        let f = h - i as f32;
        let p = v * (1.0 - s);
        let q = v * (1.0 - s * f);
        let t = v * (1.0 - s * (1.0 - f));
        match i {
            0 => (v, t, p),
            1 => (q, v, p),
            2 => (p, v, t),
            3 => (p, q, v),
            4 => (t, p, v),
            _ => (v, p, q),
        }
    };
    from_rgba([r, g, b, alpha].map(unit_byte))
}

/// `ImGui`'s `IM_F32_TO_INT8_SAT`: `(int)(saturate(f) * 255 + 0.5)`.
#[must_use]
pub fn unit_byte(f: f32) -> u8 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "saturated to 0..=255.5"
    )]
    let b = (f.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    b
}

/// `ColorEdit4`'s hex text: `#RRGGBBAA` (with alpha).
#[must_use]
#[allow(
    clippy::many_single_char_names,
    reason = "the channels' and HSV's own letters, as ImGui's"
)]
pub fn hex(c: Argb) -> String {
    let [r, g, b, a] = rgba(c);
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}

/// `ColorEdit4`'s hex input: `#` and spaces skipped, `RRGGBB` or
/// `RRGGBBAA` (alpha `FF` when left out: `i[3] = 0xFF` before the
/// `sscanf`); `None` for anything else.
#[must_use]
pub fn parse_hex(text: &str) -> Option<Argb> {
    let digits: String = text
        .chars()
        .filter(|c| *c != '#' && !c.is_whitespace())
        .collect();
    if !(digits.len() == 6 || digits.len() == 8) || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| {
        digits
            .get(i..i.saturating_add(2))
            .and_then(|s| u8::from_str_radix(s, 16).ok())
    };
    let a = if digits.len() == 8 { byte(6)? } else { 0xff };
    Some(argb(a, byte(0)?, byte(2)?, byte(4)?))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp, reason = "exact round trips")]

    use super::*;

    /// GWToolbox's `0xAARRGGBB` reads as RGBA; HSV round-trips every
    /// primary and grey through `ImGui`'s conversions; the hex text is
    /// `#RRGGBBAA` and the input takes six or eight digits (alpha `FF`
    /// when left out). Catches swapped channels, a hue off by a sixth, or an
    /// input that drops the alpha.
    #[test]
    fn colours_convert_as_imgui_does() {
        assert_eq!(argb(102, 0, 255, 0), 0x6600_ff00);
        assert_eq!(rgba(0x6600_ff00), [0, 255, 0, 102]);
        assert_eq!(from_rgba([0, 255, 0, 102]), 0x6600_ff00);
        for c in [
            rgb(255, 0, 0),
            rgb(0, 255, 0),
            rgb(0, 0, 255),
            rgb(255, 255, 0),
            rgb(0, 255, 255),
            rgb(255, 0, 255),
            rgb(128, 128, 128),
            argb(50, 255, 255, 0),
            argb(0x99, 0x34, 0x48, 0x70),
        ] {
            let (hsv, a) = to_hsv(c);
            assert_eq!(from_hsv(hsv, a), c, "{c:08x} via {hsv:?}");
        }
        assert!((to_hsv(rgb(0, 0, 255)).0[0] - 2.0 / 3.0).abs() < 1e-6);
        assert_eq!(hex(argb(0x99, 0x34, 0x48, 0x70)), "#34487099");
        assert_eq!(parse_hex("#34487099"), Some(0x9934_4870));
        assert_eq!(parse_hex("344870"), Some(0xff34_4870));
        assert_eq!(parse_hex("#3448"), None);
        assert_eq!(parse_hex("#34487G"), None);
    }

    /// Every colour row reads into its feature's field, GWToolbox's
    /// defaults first; the Distance widget's band is the first GWCA range
    /// the distance is within (none past the compass). Catches a pref read into
    /// another field, a default not GWToolbox's, or a band off by one at a
    /// range's edge.
    #[test]
    fn the_colour_rows_reach_their_features() {
        let mut prefs = OptionsPrefs::new();
        let d = FeatureColours::from_prefs(&prefs);
        assert_eq!(d.skill, SkillColours::default());
        assert_eq!(d.skill.long, argb(50, 0, 255, 0));
        assert_eq!(d.title, TitleColours::default());
        assert_eq!(d.pcons_enabled, 0x6600_ff00);
        assert_eq!(d.bonds_background, argb(76, 0, 0, 0));
        assert_eq!(d.distance, [WHITE; 7]);
        for (i, (pref, _)) in PREFS.iter().enumerate() {
            let v = u32::try_from(i).unwrap() + 1;
            prefs.set(PrefId::Eden(*pref), v);
        }
        let got = FeatureColours::from_prefs(&prefs);
        let s = got.skill;
        assert_eq!(
            [s.long, s.medium, s.short, s.text, s.outline, s.border],
            [1, 2, 3, 4, 5, 6]
        );
        assert_eq!(got.pcons_enabled, 7);
        assert_eq!(got.distance, [8, 9, 10, 11, 12, 13, 14]);
        let t = got.title;
        assert_eq!(
            [t.background, t.label, t.tier, t.bar, t.overlay],
            [15, 16, 17, 18, 19]
        );
        assert_eq!((got.salvage, got.bonds_background), (20, 21));
        // By its place in `PREFS` (the damage meter's four
        // colours sit between the bonds' and the quest
        // line's, which `QuestPathPrefs` reads).
        let at = |pref: EdenPref| {
            PREFS
                .iter()
                .position(|(p, _)| *p == pref)
                .and_then(|i| u32::try_from(i + 1).ok())
        };
        assert_eq!(Some(got.price), at(EdenPref::PriceColour));
        assert_eq!(distance_band(156.0), Some(0));
        assert_eq!(distance_band(156.5), Some(1));
        assert_eq!(distance_band(500.0), Some(3));
        assert_eq!(distance_band(2500.0), Some(5));
        assert_eq!(distance_band(2500.5), Some(6));
        assert_eq!(distance_band(5000.5), None);
    }
}
