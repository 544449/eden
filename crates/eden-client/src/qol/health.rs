//! GWToolbox's Health widget thresholds
//! (`Widgets/HealthWidget.cpp`, `HealthWidget.h` `ThresholdSettings`): the
//! colour of the target's health percent.
//!
//! | here | GWToolbox `origin/dev` `090f4ef59` |
//! |---|---|
//! | [`DEFAULT_THRESHOLDS`] | `LoadSettings` 58–69: "Finish Him!" (skill 2353, yellow, 50) and "Edge of Extinction" (green, 90), both off, made when the list is empty |
//! | [`thresholds`] | the list's rows (active, name, model id, skill id, map id, percent, colour) |
//! | [`colour`] | `Draw` 186–212: the first active threshold whose model (0 any) is the target's `player_number`, whose skill (0 any) is on the player's bar, whose map (0 any) is the current one, and under whose percent the target's health is |
//!
//! Only the percent line takes the colour (`TextColored(color, health_perc)`,
//! 228); the header and the absolute line keep the text colour.
//!
//! Source: behaviour transcribed from GWToolbox++ `HealthWidget.cpp`
//! (`origin/dev` `090f4ef59`).

use crate::qol::colour::Argb;
use crate::qol::lists::{Row, colour_at, number_at, on_at, text_at};

/// GWCA `SkillID::Finish_Him` (counted from `Constants/Skills.h`).
pub const FINISH_HIM: i64 = 2353;

/// One default threshold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DefaultThreshold {
    /// `active`.
    pub active: bool,
    /// `name`.
    pub name: &'static str,
    /// `modelId`.
    pub model: i64,
    /// `skillId`.
    pub skill: i64,
    /// `mapId`.
    pub map: i64,
    /// `value`, a percent.
    pub percent: i64,
    /// `color`.
    pub colour: Argb,
}

/// `LoadSettings`' two examples (`Colors::RGB` is opaque).
pub const DEFAULT_THRESHOLDS: [DefaultThreshold; 2] = [
    DefaultThreshold {
        active: false,
        name: "\"Finish Him!\"",
        model: 0,
        skill: FINISH_HIM,
        map: 0,
        percent: 50,
        colour: 0xFFFF_FF00,
    },
    DefaultThreshold {
        active: false,
        name: "Edge of Extinction",
        model: 0,
        skill: 0,
        map: 0,
        percent: 90,
        colour: 0xFF00_FF00,
    },
];

/// One threshold as [`colour`] reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Threshold {
    /// `active`.
    pub active: bool,
    /// `name` (never drawn on the widget).
    pub name: String,
    /// `modelId` (0 any).
    pub model: i64,
    /// `skillId` (0 any).
    pub skill: i64,
    /// `mapId` (0 any).
    pub map: i64,
    /// `value`.
    pub percent: i64,
    /// `color`.
    pub colour: Argb,
}

/// The thresholds list's rows, in order.
#[must_use]
pub fn thresholds(rows: &[Row]) -> Vec<Threshold> {
    rows.iter()
        .map(|r| Threshold {
            active: on_at(r, 0),
            name: text_at(r, 1).to_owned(),
            model: number_at(r, 2),
            skill: number_at(r, 3),
            map: number_at(r, 4),
            percent: number_at(r, 5),
            colour: colour_at(r, 6),
        })
        .collect()
}

/// The target as [`colour`] reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target<'a> {
    /// `player_number`: an NPC's class id, a player's number.
    pub model: u32,
    /// `hp`, 0..=1.
    pub hp: f32,
    /// The player's bar's skill ids (`GetSkillById` finds one of them).
    pub bar: &'a [u32],
    /// `GetMapID`; `None` while unknown.
    pub map: Option<u32>,
}

/// `Draw`'s loop: the first matching threshold's colour, `None` for the
/// text colour.
#[must_use]
pub fn colour(thresholds: &[Threshold], target: &Target<'_>) -> Option<Argb> {
    thresholds
        .iter()
        .filter(|t| t.active)
        .filter(|t| t.model == 0 || t.model == i64::from(target.model))
        .filter(|t| t.skill == 0 || target.bar.iter().any(|&s| i64::from(s) == t.skill))
        .filter(|t| t.map == 0 || target.map.is_some_and(|m| i64::from(m) == t.map))
        .find(|t| {
            #[allow(clippy::cast_precision_loss, reason = "an `int` percent as `float`")]
            let under = target.hp * 100.0 < t.percent as f32;
            under
        })
        .map(|t| t.colour)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn threshold(model: i64, skill: i64, map: i64, percent: i64, colour: Argb) -> Threshold {
        Threshold {
            active: true,
            name: String::new(),
            model,
            skill,
            map,
            percent,
            colour,
        }
    }

    /// `Draw` 186–212: the first match wins (order), an inactive row is
    /// skipped, each condition (model, skill on the bar, map) gates, and the
    /// health must be under the percent. Fails without the `active` filter, or
    /// when the last match is taken.
    #[test]
    fn the_first_matching_threshold_colours_the_percent() {
        const RED: Argb = 0xFFFF_0000;
        const BLUE: Argb = 0xFF00_00FF;
        let mut off = threshold(0, 0, 0, 100, 0xFF12_3456);
        off.active = false;
        let list = vec![
            off,
            threshold(7, 0, 0, 50, RED),
            threshold(0, 2353, 0, 60, BLUE),
            threshold(0, 0, 0, 90, 0xFF00_FF00),
        ];
        let bar = [2353_u32];
        let target = |model, hp, bar: &'static [u32]| Target {
            model,
            hp,
            bar,
            map: Some(3),
        };
        assert_eq!(colour(&list, &target(7, 0.4, &[])), Some(RED));
        assert_eq!(colour(&list, &target(8, 0.4, &[])), Some(0xFF00_FF00));
        let with_bar = Target {
            bar: &bar,
            ..target(8, 0.55, &[])
        };
        assert_eq!(colour(&list, &with_bar), Some(BLUE));
        assert_eq!(colour(&list, &target(8, 0.95, &[])), None);
        let on_map = vec![threshold(0, 0, 4, 100, RED)];
        assert_eq!(colour(&on_map, &target(1, 0.1, &[])), None);
    }
}
