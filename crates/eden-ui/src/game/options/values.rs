//! Each Options slider shows its value right of it, in its unit, following a
//! drag. The client's sliders show none. One label per slider row, built,
//! synced and laid out by the window's shared row code (`super::build_page`,
//! `super::OptionsWindow::sync`, `super::layout_page`).

use std::hash::{DefaultHasher, Hash, Hasher};

use eden_client::day_night::rows as day_rows;
use eden_client::eden_text::{self, EdenText};
use eden_client::options::{EdenPref, OptionsPrefs, PrefId, value};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::{Language, StringKey};

use super::super::measure::{Measure, text_size};
use super::super::text::{self, LayoutFlags, TextRequest};
use super::super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, Tree, UiScale, Unit,
};
use super::pages::Row;

/// The value labels' frame name.
pub const FRAME_NAME: &str = "EdenSliderValue";
/// Between a slider and its value (the label column's gap).
pub const VALUE_GAP: Unit = super::LABEL_GAP;

/// How a slider's stored value reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueUnit {
    /// A bare number (a count, an index, game units, gold).
    Plain,
    /// `%`.
    Percent,
    /// Milliseconds.
    Ms,
    /// Stored in milliseconds, shown in seconds (the row's label is in s).
    MsAsSeconds,
    /// Seconds.
    Seconds,
    /// Minutes.
    Minutes,
    /// Days.
    Days,
    /// Pixels.
    Px,
    /// Frames per second.
    Fps,
    /// Degrees.
    Degrees,
    /// `FullscreenGamma`'s 16.16 (0 = 1.0), two decimals.
    Gamma,
    /// Stored in hundredths of a hertz, shown in Hz with
    /// two decimals (GWToolbox's "%.2f Hz").
    CentiHertz,
    /// Stored in tenths of a percent, shown with one
    /// decimal (GWToolbox's "%.1f%%").
    DeciPercent,
    /// A climate's clear weather, tenths of a
    /// percent ("Clear weather: %.1f%%").
    Clear,
    /// A signed offset in px stored biased
    /// (`eden_client::party_damage::offset_of`).
    SignedPx,
    /// Tenths of a pixel, one decimal
    /// (GWToolbox's "%.1fpx").
    DeciPx,
    /// A "Snap Offset" number, px, stored biased
    /// (`eden_client::options::widget_snap::offset_of`).
    SnapPx,
    /// Stored in hundredths, two decimals (GWToolbox's "%.2f").
    Hundredths,
    /// Hundredths of an hour, two decimals (GWToolbox's "%.2f h").
    CentiHours,
    /// Degrees that can be negative, stored with this many added.
    BiasedDegrees(u16),
}

/// The unit of a row's value label; `None`: the row has no slider.
#[must_use]
pub fn unit(row: Row) -> Option<ValueUnit> {
    match row {
        // The client's words stand over its ends instead.
        Row::Slider { .. } if super::pages::slider_ends(row).is_some() => None,
        Row::Slider { pref, .. } => Some(pref_unit(pref).unwrap_or(ValueUnit::Plain)),
        Row::Quality => Some(ValueUnit::Plain),
        Row::Gamma => Some(ValueUnit::Gamma),
        Row::Remainder { .. } => Some(ValueUnit::Clear),
        _ => None,
    }
}

/// A slider pref's unit; `None` for one not listed here (it shows a bare
/// number; `every_slider_names_its_unit` names it).
#[must_use]
#[allow(clippy::too_many_lines, reason = "one arm per slider pref, a table")]
pub const fn pref_unit(pref: PrefId) -> Option<ValueUnit> {
    use EdenPref as E;
    use ValueUnit as U;
    use eden_client::options::{toolbox_window, widget_snap};
    Some(match pref {
        PrefId::Value(value::FLOATER_SCALE | value::SOUND_QUALITY) => U::Plain,
        // `fov_degrees`.
        PrefId::Value(value::CAMERA_FOV) => U::Degrees,
        // `v / 100`.
        PrefId::Value(
            value::CAMERA_ROTATION_SPEED
            | value::VOL_MASTER
            | value::VOL_MUSIC
            | value::VOL_BACKGROUND
            | value::VOL_EFFECT
            | value::VOL_DIALOG
            | value::VOL_UI,
        ) => U::Percent,
        PrefId::Eden(p) => match p {
            E::FrameCap => U::Fps,
            E::WeatherChangeMin
            | E::WeatherChangeMax
            | E::AutoSetAwayDelay
            | E::DayNightCycleMinutes => U::Minutes,
            E::DayNightFixedHour => U::CentiHours,
            E::DayNightSunAzimuth => U::Degrees,
            E::DayNightSunElevation => U::BiasedDegrees(day_rows::ELEVATION_BIAS),
            E::SkillDecimals
            | E::EffectDecimals
            | E::SkillMediumThreshold
            | E::SkillShortThreshold => U::MsAsSeconds,
            E::EffectMaxSeconds | E::MarketRefreshInterval => U::Seconds,
            E::PconsDelay
            | E::LunarsDelay
            | E::EnemyLastSkillMs
            | E::DamageTimeout
            | E::HotkeyClickerDelay
            | E::LatencyRedThreshold
            | E::SkillMonitorThreshold
            | E::SkillMonitorTimeout => U::Ms,
            E::SkillTextSize
            | E::BondsOffset
            | E::PconsSize
            | E::CursorSize
            | E::DamageWidth
            | E::TitleBarHeight
            | E::VanquishMarkerSize
            | E::ClockWidgetTextSize
            | E::BountyKillTextSize
            | E::PlaybookTextSize
            | E::SkillMonitorIndicatorHeight
            | E::SkillMonitorBorder
            | E::SkillEffectSize
            | E::SkillEffectTextSize
            | E::SkillEffectOffset => U::Px,
            E::EnemyHpPercent
            | E::HealthBarWidth
            | E::HealthBarHeight
            | E::FactionWarnPercent
            | E::TracedEcho
            | E::TracedMuffle
            | E::QuestLineFog
            | E::DupingSoulsPercent
            | E::DupingWatersPercent
            | E::DupingMindsPercent
            | E::ToolboxAlpha
            // The speed multiplier, 100 = 1.00x.
            | E::CameraRotationMultiplier
            // `opacity`, 100 = 1.00.
            | E::SkillRingsOpacity
            // `rim_opacity` / `fill_opacity`, 100 = 1.00.
            | E::DangerRingsRimOpacity
            | E::DangerRingsFillOpacity => U::Percent,
            // `pulse_speed` ("%.2f Hz").
            E::DangerRingsPulse => U::CentiHertz,
            // The climate chances ("%.1f%%").
            E::WeatherChanceTemperateLightRain
            | E::WeatherChanceTemperateHeavyRain
            | E::WeatherChanceTemperateFog
            | E::WeatherChanceTropicalHeavyRain
            | E::WeatherChanceTropicalLightRain
            | E::WeatherChanceTropicalFog
            | E::WeatherChanceAridLightRain
            | E::WeatherChanceDesertousLightRain
            | E::WeatherChanceDesertousSandstorm
            | E::WeatherChanceMountainousSnow
            | E::WeatherChanceMountainousBlizzard
            | E::WeatherChanceVolcanicAshfall
            | E::WeatherChanceVolcanicFog
            // Permille of compass range.
            | E::MinimapMaxRangeBegin
            | E::MinimapMaxRangeEnd => U::DeciPercent,
            E::DamageOffset => U::SignedPx,
            E::MinimapHeroFlagThickness => U::DeciPx,
            E::DailyDays => U::Days,
            E::LoginLogo
            | E::QuestPathRecalc
            | E::EnemyRange
            | E::DupingRange
            | E::CorpseRange
            | E::HighPriceThreshold
            | E::PconsPerRow
            | E::TimerDecimals
            // A step count ("%d").
            | E::QuestLineLerp
            | E::LiveSplitPort
            | E::LiveSplitFormat
            | E::QuestLineDistance
            | E::QuestLineLift
            // Game units, as the quest line's.
            | E::SkillRingsDistance
            | E::SkillRingsThickness
            | E::SkillRingsLift
            // Game units, as the skill rings'.
            | E::DangerRingsDistance
            | E::DangerRingsThickness
            | E::DangerRingsLift
            // `beam_height`, game units.
            | E::LootBeaconsBeamHeight
            // Gold, named in the label.
            | E::LootBeaconsValueLowThreshold
            | E::LootBeaconsValueHighThreshold
            // Game units, named in its label's hint.
            | E::PathingMapContourStep
            // Microseconds, named in its label.
            | E::PerformanceSlowThreshold
            // The skill monitor: a count; the offset biased by 500, named in
            // its label.
            | E::SkillMonitorLength
            | E::SkillMonitorOffset
            // Game units (a second), named in their hints.
            | E::FreeCamSpeed
            | E::CameraMaxDistance
            // `navmesh_sample_spacing` ("%.0f gw"), game units.
            | E::NavmeshSampleSpacing
            // "Item Icon Size" (`DragFloat` "%.0f").
            | E::DropTrackerIconSize => U::Plain,

            _ => return None,
        },
        PrefId::ToolboxWindow(_, toolbox_window::SNAP_X | toolbox_window::SNAP_Y)
        | PrefId::WidgetSnap(_, widget_snap::X | widget_snap::Y) => U::SnapPx,
        _ => return None,
    })
}

/// `pref`'s stored default as its slider shows it, unit and all, for the
/// hint's default line; `None` for a bare number.
#[must_use]
pub fn default_key(pref: PrefId, stored: u32) -> Option<StringKey> {
    let (value, digits, trim, text) = number(pref_unit(pref)?, stored);
    Some(StringKey::EdenDecimal {
        text: text?,
        value,
        digits,
        trim,
    })
}

/// The stored value a row's slider stands for; `None` without a slider.
#[must_use]
pub fn stored(row: Row, prefs: &OptionsPrefs) -> Option<u32> {
    match row {
        Row::Slider { pref, .. } => Some(prefs.get(pref)),
        Row::Quality => Some(prefs.quality()),
        Row::Gamma => Some(prefs.get(PrefId::Value(value::FULLSCREEN_GAMMA))),
        // `max(0, 1 - Σ)` in tenths.
        Row::Remainder { prefs: chances } => Some(
            chances
                .iter()
                .fold(eden_client::weather::CHANCE_MAX, |left, &p| {
                    left.saturating_sub(prefs.get(p))
                }),
        ),
        _ => None,
    }
}

/// The stored ends of a row's slider and the step under the top (the
/// widest text a decimal shows); `None` without a slider.
fn samples(row: Row) -> Option<[u32; 3]> {
    let [lo, hi] = match row {
        Row::Slider { min, max, .. } => [min, max],
        Row::Quality => [0, super::QUALITY_STEPS],
        Row::Gamma => [super::gamma_value(0.0), super::gamma_value(1.0)],
        _ => return None,
    };
    Some([lo, hi, hi.saturating_sub(1).max(lo)])
}

/// `FullscreenGamma`'s 16.16 in hundredths, rounded; 0 is 1.0.
fn gamma_hundredths(v: u32) -> u32 {
    if v == 0 {
        return 100;
    }
    let h = u64::from(v).saturating_mul(100).saturating_add(0x8000) >> 16;
    u32::try_from(h).unwrap_or(u32::MAX)
}

/// `v` (the pref's stored value) in `unit`: the number in steps of its last
/// decimal, how many decimals it has, whether zeros at its end are left out,
/// and the text it stands in (`None`: alone).
fn number(unit: ValueUnit, v: u32) -> (i64, u8, bool, Option<EdenText>) {
    use EdenText as T;
    use ValueUnit as U;
    let whole = i64::from(v);
    let (value, digits, text) = match unit {
        U::Plain => (whole, 0, None),
        U::Gamma => (i64::from(gamma_hundredths(v)), 2, None),
        U::Hundredths => (whole, 2, None),
        U::CentiHertz => (whole, 2, Some(T::OptionsValueHz)),
        U::MsAsSeconds => return (whole, 3, true, Some(T::OptionsValueSeconds)),
        U::Percent => (whole, 0, Some(T::OptionsValuePercent)),
        U::DeciPercent => (whole, 1, Some(T::OptionsValuePercent)),
        U::Clear => (whole, 1, Some(T::OptionsWeatherClear)),
        U::Ms => (whole, 0, Some(T::OptionsValueMs)),
        U::Seconds => (whole, 0, Some(T::OptionsValueSeconds)),
        U::Minutes => (whole, 0, Some(T::OptionsValueMinutes)),
        U::Days => (whole, 0, Some(T::OptionsValueDays)),
        U::Px => (whole, 0, Some(T::OptionsValuePx)),
        U::DeciPx => (whole, 1, Some(T::OptionsValuePx)),
        U::SignedPx => (
            i64::from(eden_client::party_damage::offset_of(v)),
            0,
            Some(T::OptionsValuePx),
        ),
        U::SnapPx => (
            i64::from(eden_client::options::widget_snap::offset_of(v)),
            0,
            Some(T::OptionsValuePx),
        ),
        U::Fps => (whole, 0, Some(T::OptionsValueFps)),
        U::Degrees => (whole, 0, Some(T::OptionsValueDegrees)),
        U::BiasedDegrees(bias) => (
            whole.saturating_sub(i64::from(bias)),
            0,
            Some(T::OptionsValueDegrees),
        ),
        U::CentiHours => (whole, 2, Some(T::DayNightHours)),
    };
    (value, digits, false, text)
}

/// `v` (the pref's stored value) as `unit` reads it in `language`.
#[must_use]
pub fn format(unit: ValueUnit, v: u32, language: Language) -> String {
    let (value, digits, trim, text) = number(unit, v);
    match text {
        Some(text) => eden_text::resolve_decimal(text, value, digits, trim, language),
        None => eden_text::decimal(value, digits, trim, language),
    }
}

/// The widest of a row's value texts, frame units at `scale`; 0 without a
/// slider. Fixed per row (not the current value), so a drag never moves
/// the slider's end.
pub fn widest(row: Row, res: &mut Resources, scale: &UiScale) -> Unit {
    let (Some(unit), Some(samples)) = (unit(row), samples(row)) else {
        return 0.0;
    };
    let language = res.strings().language();
    samples
        .iter()
        .map(|&v| {
            let rich = RichText::from_text(&format(unit, v, language));
            text_size(res, scale, &rich, &[], Measure::line(u32::MAX))[0]
        })
        .fold(0.0, Unit::max)
}

/// A slider's value label: `format` of the stored value, left-aligned,
/// one line.
#[derive(Debug)]
pub struct ValueText {
    unit: ValueUnit,
    value: Option<u32>,
}

impl ValueText {
    /// A label in `unit`, empty until [`Self::set`].
    #[must_use]
    pub const fn new(unit: ValueUnit) -> Self {
        Self { unit, value: None }
    }

    /// Shows the stored value `v`.
    pub fn set(&mut self, v: u32) {
        self.value = Some(v);
    }

    /// The stored value it shows; `None` before [`Self::set`].
    #[must_use]
    pub const fn stored(&self) -> Option<u32> {
        self.value
    }

    /// The text it draws in `language`; `None` before [`Self::set`].
    #[must_use]
    pub fn shown(&self, language: Language) -> Option<String> {
        self.value.map(|v| format(self.unit, v, language))
    }
}

/// The band generation of `text`: a new text is a new band (the cache keys
/// on frame and generation, never on text).
#[allow(clippy::many_single_char_names, reason = "hash and channel terms")]
pub(in crate::game) fn generation(text: &str) -> u32 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    let [a, b, c, d, ..] = h.finish().to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}

impl Control for ValueText {
    fn kind(&self) -> &'static str {
        "options_value"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(shown) = self.shown(res.strings().language()) else {
            return;
        };
        let rich = RichText::from_text(&shown);
        let req = TextRequest {
            text: &rich,
            rect: view.rect,
            style: u32::MAX,
            extra_effects: 0,
            colour: None,
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: generation(&shown),
        };
        text::frame_text(out, res, &req, view);
    }
}

/// Adds a value label in `unit` to `view` (mouse-disabled, as a label).
pub fn add(tree: &mut Tree, view: FrameId, unit: ValueUnit) -> FrameId {
    let id = tree.add(
        view,
        FrameSpec::new(Rect::default(), Box::new(ValueText::new(unit))),
    );
    tree.set_identity(id, None, Some(FRAME_NAME));
    tree.set_mouse_enabled(id, false);
    id
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    const EN: Language = Language::ENGLISH;
    /// Language id 3.
    const DE: Language = Language(3);

    /// Each unit's text, and the decimal point the language's table names.
    #[test]
    fn each_unit_formats_its_value() {
        assert_eq!(format(ValueUnit::Plain, 7, EN), "7");
        assert_eq!(format(ValueUnit::Percent, 75, EN), "75%");
        assert_eq!(format(ValueUnit::Percent, 75, DE), "75 %");
        assert_eq!(format(ValueUnit::Ms, 250, EN), "250 ms");
        assert_eq!(format(ValueUnit::MsAsSeconds, 3500, EN), "3.5 s");
        assert_eq!(format(ValueUnit::MsAsSeconds, 3500, DE), "3,5 s");
        assert_eq!(format(ValueUnit::MsAsSeconds, 179_999, EN), "179.999 s");
        assert_eq!(format(ValueUnit::MsAsSeconds, 10_000, EN), "10 s");
        assert_eq!(format(ValueUnit::Seconds, 60, EN), "60 s");
        assert_eq!(format(ValueUnit::Minutes, 5, EN), "5 min");
        assert_eq!(format(ValueUnit::Px, 16, EN), "16 px");
        assert_eq!(format(ValueUnit::Fps, 144, EN), "144 fps");
        assert_eq!(format(ValueUnit::Degrees, 75, EN), "75°");
        assert_eq!(format(ValueUnit::Days, 7, EN), "7 d");
        // 0 is 1.0; the slider's ends 0.5 and 3.5.
        assert_eq!(format(ValueUnit::Gamma, 0, EN), "1.00");
        assert_eq!(format(ValueUnit::Gamma, 0x8000, EN), "0.50");
        assert_eq!(format(ValueUnit::Gamma, 0x3_8000, DE), "3,50");
        // GWToolbox's "%.2f Hz".
        assert_eq!(format(ValueUnit::CentiHertz, 120, EN), "1.20 Hz");
        assert_eq!(format(ValueUnit::CentiHertz, 0, EN), "0.00 Hz");
        assert_eq!(format(ValueUnit::CentiHertz, 5, DE), "0,05 Hz");
        // GWToolbox's "%.1f%%".
        assert_eq!(format(ValueUnit::DeciPercent, 15, EN), "1.5%");
        assert_eq!(format(ValueUnit::DeciPercent, 1000, DE), "100,0 %");
        // GWToolbox's "Clear weather: %.1f%%".
        assert_eq!(format(ValueUnit::Clear, 983, EN), "Clear weather: 98.3%");
        // GWToolbox's "%.2f".
        assert_eq!(format(ValueUnit::Hundredths, 105, EN), "1.05");
        assert_eq!(format(ValueUnit::Hundredths, 1000, DE), "10,00");
        // GWToolbox's "%.2f h", and a sun 5 degrees under the horizon.
        assert_eq!(format(ValueUnit::CentiHours, 1305, EN), "13.05 h");
        assert_eq!(format(ValueUnit::CentiHours, 25, DE), "0,25 h");
        assert_eq!(format(ValueUnit::BiasedDegrees(5), 0, EN), "-5°");
        assert_eq!(format(ValueUnit::BiasedDegrees(5), 95, EN), "90°");
    }

    /// The hint's default line reads as the slider does, in its unit; a bare
    /// number has no text of its own.
    ///
    /// Fails with the stored number for `SignedPx` or `MsAsSeconds`.
    #[test]
    fn a_default_is_what_the_slider_shows() {
        let shown = |pref| {
            let id = PrefId::Eden(pref);
            let stored = eden_client::options::spec(id).expect("a pref").default;
            default_key(id, stored).map(|key| match key {
                StringKey::EdenDecimal {
                    text,
                    value,
                    digits,
                    trim,
                } => {
                    let text = eden_text::resolve_decimal(text, value, digits, trim, EN);
                    assert_eq!(text, format(pref_unit(id).expect("a unit"), stored, EN));
                    text
                }
                other => panic!("{other:?}"),
            })
        };
        assert_eq!(shown(EdenPref::DamageOffset).as_deref(), Some("0 px"));
        assert_eq!(
            shown(EdenPref::DayNightSunElevation).as_deref(),
            Some("35°")
        );
        let seconds = shown(EdenPref::SkillMediumThreshold).expect("a text");
        assert!(seconds.ends_with(" s") && seconds.len() < 7, "{seconds}");
        assert_eq!(shown(EdenPref::PconsPerRow), None);
    }

    /// A label is empty until set, then shows the stored value.
    #[test]
    fn a_value_text_shows_what_was_set() {
        let mut v = ValueText::new(ValueUnit::Percent);
        assert_eq!(v.shown(EN), None);
        v.set(40);
        assert_eq!(v.shown(EN).as_deref(), Some("40%"));
        assert_ne!(generation("40%"), generation("41%"));
    }
}
