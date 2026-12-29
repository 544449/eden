//! GWToolbox's shadow-step marker and lines on
//! the minimap (`Widgets/Minimap/PingsLinesRenderer.cpp` at `d67747b9b`):
//! the marker on the spot the player shadow-stepped from, a line from it to
//! the player, and the Recall line to the Recall target, its colour turning
//! towards "max range" as the target nears compass range. **OURS** in Eden
//! (a GWToolbox layer; the client compass draws none of it). Pure, in game
//! units; `eden-cli maps_hud` puts them on the compass.
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`StepColours`] | `color_shadowstep_mark` / `_line` / `_line_maxrange`, `maxrange_interp_begin` / `_end` (`RegisterSettings` 32-36; `PingsLinesRenderer.h` 195-198, `Marker::color`) |
//! | [`Recall`] | `P153Callback` 168-175 (`GenericValueTarget` `effect_on_target`, value Recall, the controlled agent casting) and `DrawRecallLine`'s reset 451-465 |
//! | [`marker`] | `DrawShadowstepMarker` 414-428 and `Marker::Initialize` 551-574: a 16-sided fan of radius 100 |
//! | [`step_line`] | `DrawShadowstepLine` 430-447 |
//! | [`recall_line`] | `DrawRecallLine` 449-480 (distance over `Range::Compass`; `Colors::Slerp`) |
//!
//! The defaults are the header's (what a fresh install draws); the window's
//! "Restore Defaults" (45-49) sets other line alphas (48).
//!
//! Source: transcribed from GWToolbox++ `PingsLinesRenderer.{h,cpp}` and
//! `Color.h` (`Sub`, `Slerp`), MIT. Skill 925 is "Recall" (`client_ids`); value id 20. GWCA names
//! are labels only.

use super::symbols::COMPASS_RANGE;

/// Recall (the client's skill 925; 928 is Shadow Shroud).
pub const RECALL: u32 = 925;
/// Value id 20 (GWCA `GenericValueID::effect_on_target`).
pub const EFFECT_ON_TARGET: u32 = 20;
/// The marker's radius, game units (`XMMatrixScaling(100, 100, 1)`).
pub const MARKER_RADIUS: f32 = 100.0;
/// The marker fan's sides (`count = 16`).
const MARKER_SIDES: u16 = 16;
/// The interpolation bounds' scale: GWToolbox's `0..1` floats as permille.
pub const INTERP_MAX: u32 = 1000;

/// The layer's colours (`0xAARRGGBB`) and the max-range interpolation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepColours {
    /// `color_shadowstep_mark` (`Marker::color`).
    pub mark: u32,
    /// `color_shadowstep_line`.
    pub line: u32,
    /// `color_shadowstep_line_maxrange`.
    pub line_max: u32,
    /// `maxrange_interp_begin`, permille of compass range.
    pub begin: u32,
    /// `maxrange_interp_end`, permille.
    pub end: u32,
}

impl Default for StepColours {
    fn default() -> Self {
        Self {
            mark: 0xC880_0080,
            line: 0x9B80_0080,
            line_max: 0xFFFF_0080,
            begin: 850,
            end: 950,
        }
    }
}

/// `recall_target`: the agent the controlled agent's Recall is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recall {
    target: Option<u32>,
}

impl Recall {
    /// `StoC GenericValueTarget {caster, target, value_id, value}`: the
    /// controlled agent `me` cast Recall on `target`.
    pub fn on_value_target(&mut self, me: Option<u32>, caster: u32, target: u32, ids: [u32; 2]) {
        let [value_id, value] = ids;
        if value_id == EFFECT_ON_TARGET && value == RECALL && Some(caster) == me {
            self.target = Some(target);
        }
    }

    /// Each frame: `kept` whether Recall is still among the player's effects
    /// and its target is known; otherwise the line is gone for good.
    pub fn keep(&mut self, kept: bool) {
        if !kept {
            self.target = None;
        }
    }

    /// The target.
    #[must_use]
    pub const fn target(&self) -> Option<u32> {
        self.target
    }
}

/// `Colors::Sub(color, ARGB(50, 0, 0, 0))`: the fan's centre, 50 less alpha.
#[must_use]
pub const fn marker_centre(colour: u32) -> u32 {
    let alpha = (colour >> 24).saturating_sub(50);
    (alpha << 24) | (colour & 0x00FF_FFFF)
}

/// `DrawShadowstepMarker`: the fan around `mark` while its colour has an
/// alpha, as polylines (Eden's compass draws lines only): the rim in the
/// colour, then rings inward to the centre's colour, close enough to read
/// filled at the compass's scale.
#[must_use]
pub fn marker(mark: Option<[f32; 2]>, colour: u32) -> Vec<(Vec<[f32; 2]>, u32)> {
    let Some(c) = mark.filter(|_| colour >> 24 != 0) else {
        return Vec::new();
    };
    let centre = marker_centre(colour);
    [1.0_f32, 0.75, 0.5, 0.25]
        .into_iter()
        .map(|k| {
            let rgba = if k < 1.0 { centre } else { colour };
            (ring(c, MARKER_RADIUS * k), rgba)
        })
        .collect()
}

/// A closed [`MARKER_SIDES`]-gon of `radius` around `c`.
fn ring(c: [f32; 2], radius: f32) -> Vec<[f32; 2]> {
    let step = std::f32::consts::TAU / f32::from(MARKER_SIDES);
    (0..=MARKER_SIDES)
        .map(|k| {
            let (sin, cos) = (step * f32::from(k)).sin_cos();
            [radius.mul_add(cos, c[0]), radius.mul_add(sin, c[1])]
        })
        .collect()
}

/// `DrawShadowstepLine`: the mark to the player, while the line colour has
/// an alpha.
#[must_use]
pub fn step_line(
    mark: Option<[f32; 2]>,
    player: Option<[f32; 2]>,
    colour: u32,
) -> Option<(Vec<[f32; 2]>, u32)> {
    let (mark, player) = (mark?, player?);
    (colour >> 24 != 0).then(|| (vec![mark, player], colour))
}

/// `DrawRecallLine`: the Recall target to the player, coloured by their
/// distance over compass range: the line colour below `begin`, `Slerp`ed
/// to the max-range colour up to `end`, the max-range colour past it. No
/// line while the line colour has no alpha.
#[must_use]
pub fn recall_line(
    target: Option<[f32; 2]>,
    player: Option<[f32; 2]>,
    colours: StepColours,
) -> Option<(Vec<[f32; 2]>, u32)> {
    let (target, player) = (target?, player?);
    if colours.line >> 24 == 0 {
        return None;
    }
    let distance = (target[0] - player[0]).hypot(target[1] - player[1]);
    let share = distance / COMPASS_RANGE;
    let permille = |v: u32| f32::from(u16::try_from(v.min(INTERP_MAX)).unwrap_or(0)) / 1000.0;
    let (begin, end) = (permille(colours.begin), permille(colours.end));
    let rgba = if share < begin {
        colours.line
    } else if share < end && end - begin > 0.0 {
        slerp(
            colours.line,
            colours.line_max,
            (share - begin) / (end - begin),
        )
    } else {
        colours.line_max
    };
    Some((vec![target, player], rgba))
}

/// `Colors::Slerp`: each channel `c1 + (c2 - c1) * t`, truncated.
#[must_use]
pub fn slerp(c1: u32, c2: u32, t: f32) -> u32 {
    [0_u32, 8, 16, 24].into_iter().fold(0, |out, shift| {
        let a = f32::from(u8::try_from((c1 >> shift) & 0xFF).unwrap_or(0));
        let b = f32::from(u8::try_from((c2 >> shift) & 0xFF).unwrap_or(0));
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "GWToolbox's static_cast<int>, clamped to a byte"
        )]
        let v = (b - a).mul_add(t, a).clamp(0.0, 255.0) as u32;
        out | (v << shift)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Catches the Recall target taken from another caster, skill or value id,
    /// or kept after the effect ends.
    #[test]
    fn shadow_step_recall_target_is_the_players_recall() {
        let mut r = Recall::default();
        r.on_value_target(Some(7), 8, 9, [EFFECT_ON_TARGET, RECALL]);
        assert_eq!(r.target(), None, "another caster");
        r.on_value_target(Some(7), 7, 9, [EFFECT_ON_TARGET, 929]);
        assert_eq!(r.target(), None, "another skill");
        r.on_value_target(Some(7), 7, 9, [60, RECALL]);
        assert_eq!(r.target(), None, "another value id");
        r.on_value_target(Some(7), 7, 9, [EFFECT_ON_TARGET, RECALL]);
        r.keep(true);
        assert_eq!(r.target(), Some(9));
        r.keep(false);
        assert_eq!(r.target(), None);
    }

    /// Catches the marker drawn without an alpha, at another radius, or its
    /// centre not 50 alpha below the rim; the step line not joining the mark to
    /// the player.
    #[test]
    fn shadow_step_marker_and_line_follow_gwtoolbox() {
        let c = StepColours::default();
        assert_eq!(marker_centre(c.mark), 0x9680_0080);
        assert_eq!(marker_centre(0x2000_0000), 0);
        let rings = marker(Some([10.0, 0.0]), c.mark);
        assert_eq!(rings.len(), 4);
        assert_eq!(rings[0].1, c.mark);
        assert_eq!(rings[0].0.first(), Some(&[110.0, 0.0]));
        assert_eq!(rings[3].1, 0x9680_0080);
        assert_eq!(marker(Some([0.0, 0.0]), 0x0080_0080), Vec::new());
        assert_eq!(marker(None, c.mark), Vec::new());
        let (points, rgba) = step_line(Some([1.0, 2.0]), Some([3.0, 4.0]), c.line).unwrap();
        assert_eq!(points, [[1.0, 2.0], [3.0, 4.0]]);
        assert_eq!(rgba, c.line);
        assert!(step_line(Some([1.0, 2.0]), Some([3.0, 4.0]), 0x0012_3456).is_none());
        assert!(step_line(None, Some([3.0, 4.0]), c.line).is_none());
    }

    /// Catches the Recall line's colour not turning from the line colour to the
    /// max-range colour between `begin` and `end` of compass range.
    #[test]
    fn shadow_step_recall_line_turns_at_max_range() {
        let c = StepColours {
            line: 0xFF00_0000,
            line_max: 0xFFFF_FFFF,
            ..StepColours::default()
        };
        let at = |d: f32| recall_line(Some([d, 0.0]), Some([0.0, 0.0]), c).unwrap().1;
        assert_eq!(at(1000.0), 0xFF00_0000, "near: the line colour");
        assert_eq!(at(4900.0), 0xFFFF_FFFF, "past end: max range");
        // Half-way between 0.85 and 0.95 of 5000: each channel half.
        assert_eq!(at(4500.0), 0xFF7F_7F7F);
        assert_eq!(slerp(0x0000_0000, 0xFF00_0000, 0.5), 0x7F00_0000);
        let none = StepColours {
            line: 0x00FF_FFFF,
            ..c
        };
        assert!(recall_line(Some([1.0, 0.0]), Some([0.0, 0.0]), none).is_none());
    }
}
