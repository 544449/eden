//! The ranges, defaults and groups of prefs that other modules name.
use super::EdenPref;
#[cfg(doc)]
use super::{HwTier, QuestPathPrefs};

/// The quest path's settings' bounds and defaults.
pub mod quest_path {
    /// `path_recalc_distance`'s default.
    pub const RECALC_DEFAULT: u32 = 5;
    /// Its slider's minimum (`DragFloat(…, 1.f, 1000.f)`).
    pub const RECALC_MIN: u32 = 1;
    /// Its slider's maximum.
    pub const RECALC_MAX: u32 = 1000;
    /// The custom marker's world bound: a byte.
    pub const MARKER_WORLD_MAX: u32 = 0xff;
}

/// GWToolbox's timer settings' defaults and ranges (`SkillbarWidget.h`,
/// `EffectsMonitorWidget.h`).
/// **Both widgets default hidden** (`ToolboxUIElement::visible = false`), so
/// the two countdowns default off.
pub mod timer {
    /// `decimal_threshold`: decimals below 600 ms (both widgets).
    pub const DECIMAL_MS: u32 = 600;
    /// The decimal threshold's slider end. **OURS**: GWToolbox's box is an
    /// unbounded `InputInt`.
    pub const DECIMAL_MS_MAX: u32 = 10_000;
    /// `medium_treshold`: long to medium colour below 5 s.
    pub const MEDIUM_MS: u32 = 5000;
    /// `short_treshold`: medium to short colour below 2.5 s.
    pub const SHORT_MS: u32 = 2500;
    /// The thresholds' `DragInt` range, `1..=180000`.
    pub const THRESHOLD_MS_MIN: u32 = 1;
    /// See [`THRESHOLD_MS_MIN`].
    pub const THRESHOLD_MS_MAX: u32 = 180_000;
    /// `font_recharge`, device px. **OURS**: 24;
    /// GWToolbox's default 64 clamps on load to 48 ([`TEXT_PX_MAX`]), which
    /// fills the slot.
    pub const TEXT_PX: u32 = 24;
    /// The "Text size" `DragFloat`'s range: `text_size_min` …
    pub const TEXT_PX_MIN: u32 = 0;
    /// … `text_size_max`.
    pub const TEXT_PX_MAX: u32 = 48;
    /// `only_under_seconds`: no effect duration over an hour. Also the
    /// slider's end (**OURS**: GWToolbox's box is unbounded).
    pub const MAX_SECONDS: u32 = 3600;
}

/// [`EdenPref::QuestLineLift`]'s default, `z_lift` 2
/// (`GameWorldRenderer.cpp` 38).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "2.0 is exact"
)]
pub const QUEST_LINE_LIFT_DEFAULT: u32 = crate::quest_path::drape::Z_LIFT as u32;

/// [`EdenPref::QuestLineDistance`]'s default, GWToolbox's
/// `render_max_distance` (`GameWorldRenderer.cpp` 28).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "5000.0 is exact"
)]
pub const QUEST_LINE_DISTANCE_DEFAULT: u32 = crate::quest_path::drape::RENDER_MAX_DISTANCE as u32;
/// [`EdenPref::QuestLineFog`]'s default, `fog_factor` 0.5 (`:29`).
pub const QUEST_LINE_FOG_DEFAULT: u32 = 50;

/// A percent pref's top.
pub(super) const PERCENT_MAX: u32 = 100;

/// [`EdenPref::ClockWidgetTextSize`]'s range, px: 1
/// (OURS: GWToolbox's drag starts at 0, `ImGui`'s "keep the size") to
/// GWToolbox's 48, the default.
pub const CLOCK_TEXT_PX: (u32, u32) = (1, 48);
/// The largest saved widget coordinate, device px (OURS: a
/// bound past any screen).
pub const PLACE_MAX_PX: u32 = 0x4000;

/// The Clock widget's place prefs, `[x, y, w, h]`.
pub const CLOCK_PLACE_PREFS: [EdenPref; 4] = [
    EdenPref::ClockWidgetX,
    EdenPref::ClockWidgetY,
    EdenPref::ClockWidgetW,
    EdenPref::ClockWidgetH,
];

/// [`EdenPref::RenderScale`]'s percents, off first
/// (`eden_render::render_scale::RenderScale`).
pub const RENDER_SCALE_OFF: u32 = 100;
/// Half the sides: the mobile tier's default only ([`HwTier::Mobile`]), not
/// a row the window offers.
pub const RENDER_SCALE_50: u32 = 50;
/// See [`RENDER_SCALE_OFF`].
pub const RENDER_SCALE_150: u32 = 150;
/// See [`RENDER_SCALE_OFF`].
pub const RENDER_SCALE_200: u32 = 200;
/// The three, off first.
pub const RENDER_SCALES: [u32; 3] = [RENDER_SCALE_OFF, RENDER_SCALE_150, RENDER_SCALE_200];

/// [`EdenPref::ShadowSize`]'s sides, the default first
/// (`eden_render::shadow::settings::ShadowSettings::size`).
pub const SHADOW_SIZE_4096: u32 = 4096;
/// See [`SHADOW_SIZE_4096`]: about 1-2 ms of GPU less, softer thin-caster
/// edges.
pub const SHADOW_SIZE_2048: u32 = 2048;
/// The middle ground, 144 MiB of depth
/// against 4096's 256 and 2048's 64 (four cascades, 4 bytes a texel).
pub const SHADOW_SIZE_3072: u32 = 3072;
/// The three, the default first, then largest to smallest.
pub const SHADOW_SIZES: [u32; 3] = [SHADOW_SIZE_4096, SHADOW_SIZE_3072, SHADOW_SIZE_2048];

/// [`EdenPref::FrameCap`]'s lowest set value (`CmdFps`: under 15 is 15).
pub const FRAME_CAP_MIN: u32 = 15;
/// [`EdenPref::FrameCap`]'s highest value (`CmdFps`: over 400 is 400).
pub const FRAME_CAP_MAX: u32 = 400;

/// The custom marker's four prefs, in the order [`QuestPathPrefs::marker`]
/// stores them after the switch.
pub const MARKER_PREFS: [EdenPref; 4] = [
    EdenPref::QuestMarker,
    EdenPref::QuestMarkerWorld,
    EdenPref::QuestMarkerX,
    EdenPref::QuestMarkerY,
];
