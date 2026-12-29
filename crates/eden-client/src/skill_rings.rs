//!GWToolbox's Skill Range Rings module. While a skill's tip shows (GWCA
//!`GetHoveredSkill`: the current tooltip's skill), its ranges lie on the ground
//!as rings: the AoE radius, earshot for shouts / chants / echoes, spirit range
//!for rituals and the constant-effect radius. The rules are here and pure; the
//!host drapes the bands on the ground and draws them (`eden-cli
//!maps_hud/skill_rings.rs`).
//!
//! | Here | GWToolbox `SkillRangeRingsModule.cpp` (d67747b9b) |
//! |---|---|
//! | [`specs`] | `SpecsForSkill` |
//! | [`segments`] | `RingSegments` (`kMinSegments`, `kMaxSegments`, `kSampleSpacing`) |
//! | [`band`] | `EmitBand`: the inner and outer circles, two triangles per segment |
//! | [`SkillRingPrefs`] | its settings (`DrawSettingsInternal`, `RegisterSettings`) |
//! | [`SkillRingPrefs::rgba`] | `WithOpacity` |
//! | [`FOG_FACTOR`] | `fog_factor` (registered, no control) |
//!
//! Source: transcribed from GWToolbox++
//! `GWToolboxdll/Modules/SkillRangeRingsModule.cpp` (d67747b9b); the ranges and
//! the skill number from GWCA `Constants/Constants.h` / `Constants/Skills.h`.
//! The ranges are the client's skill-table radii; GWCA names are labels only.

use crate::maps::compass::ranges::EARSHOT;
use crate::skill::{SkillId, SkillRecord, SkillType};

/// What a placed spirit covers: the client's skill-table radius;
/// GWToolbox/GWCA use 2512 (`Range::Spirit`).
pub const SPIRIT_RANGE: f32 = 2500.0;
/// `kMinSegments`.
pub const MIN_SEGMENTS: usize = 64;
/// `kMaxSegments`.
pub const MAX_SEGMENTS: usize = 512;
/// `kSampleSpacing`: game units of circumference per segment.
pub const SAMPLE_SPACING: f32 = 25.0;
/// `kMaxRingRadius`: larger range data is not a ring.
pub const MAX_RING_RADIUS: f32 = 5200.0;
/// `kTargetNone`: `Skill.target` of a skill that targets nobody else.
const TARGET_NONE: u8 = 0;
/// `kStaleAoeRange`: skills whose `aoe_range` is stale and whose
/// `const_effect` is the AoE (Double Dragon, GWCA `SkillID` 1091).
pub const STALE_AOE_RANGE: [SkillId; 1] = [SkillId(1091)];
/// Two radii closer than this read as one ring.
const SAME_RADIUS: f32 = 15.0;
/// `fog_factor` (0.6): the share of the render distance the fade covers.
pub const FOG_FACTOR: f32 = 0.6;

/// `render_max_distance` (7000), game units.
pub const DISTANCE_DEFAULT: u32 = 7000;
/// Its `DragFloat` range, 10..100000.
pub const DISTANCE_RANGE: (u32, u32) = (10, 100_000);
/// `ring_thickness` (24).
pub const THICKNESS_DEFAULT: u32 = 24;
/// Its range, 4..200.
pub const THICKNESS_RANGE: (u32, u32) = (4, 200);
/// `opacity` (0.7), a percent.
pub const OPACITY_DEFAULT: u32 = 70;
/// `z_lift` (5).
pub const LIFT_DEFAULT: u32 = 5;
/// Its range, 0..200.
pub const LIFT_RANGE: (u32, u32) = (0, 200);

/// Which colour a ring takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingKind {
    /// `color_aoe`.
    Aoe,
    /// `color_earshot`.
    Earshot,
    /// `color_effect`.
    Effect,
}

/// One ring (`RingSpec`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingSpec {
    /// Its radius, game units.
    pub radius: f32,
    /// Its colour.
    pub kind: RingKind,
    /// Around the current target rather than the player (a targeted spell's
    /// AoE, with "Show AoE ring at your current target").
    pub at_target: bool,
}

/// `SpecsForSkill`: the rings `skill` draws.
#[must_use]
pub fn specs(skill: &SkillRecord) -> Vec<RingSpec> {
    let ty = skill.skill_type;
    let shout_like = matches!(
        ty,
        SkillType::SHOUT | SkillType::CHANT | SkillType::ECHO_REFRAIN
    );
    let spell_like = matches!(
        ty,
        SkillType::SPELL
            | SkillType::HEX
            | SkillType::ENCHANTMENT
            | SkillType::WELL
            | SkillType::SIGNET
            | SkillType::ITEM_SPELL
            | SkillType::WEAPON_SPELL
    );
    let targets_other = skill.target != TARGET_NONE;
    let mut out = Vec::new();
    let ring = |radius, kind, at_target| RingSpec {
        radius,
        kind,
        at_target,
    };
    if shout_like {
        out.push(ring(EARSHOT, RingKind::Earshot, false));
    }
    if ty == SkillType::RITUAL {
        out.push(ring(SPIRIT_RANGE, RingKind::Effect, false));
    }
    // Under 50: a spawn offset; about 5000: party-wide. Neither is a ring.
    let is_ring = |r: f32| r > 50.0 && r < 4990.0;
    let stale = STALE_AOE_RANGE.contains(&skill.id);
    let aoe = if stale {
        skill.const_effect
    } else {
        skill.aoe_range
    };
    if is_ring(aoe) {
        out.push(ring(aoe, RingKind::Aoe, spell_like && targets_other));
    }
    if !stale && is_ring(skill.const_effect) {
        out.push(ring(skill.const_effect, RingKind::Effect, false));
    }
    // The same radius twice reads as one ring: the first kept.
    let mut kept: Vec<RingSpec> = Vec::with_capacity(out.len());
    for s in out {
        if !kept
            .iter()
            .any(|k| (k.radius - s.radius).abs() < SAME_RADIUS)
        {
            kept.push(s);
        }
    }
    kept.retain(|s| s.radius <= MAX_RING_RADIUS);
    kept
}

/// `RingSegments`: one segment per [`SAMPLE_SPACING`] of circumference,
/// [`MIN_SEGMENTS`]..=[`MAX_SEGMENTS`].
#[must_use]
pub fn segments(radius: f32, thickness: f32) -> usize {
    let circumference = radius.max(thickness) * std::f32::consts::TAU;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 64..=512 below"
    )]
    let n = (circumference / SAMPLE_SPACING).ceil().max(0.0) as usize;
    n.clamp(MIN_SEGMENTS, MAX_SEGMENTS)
}

/// `EmitBand`: the band `thickness` wide around `radius` from `centre`, as a
/// triangle list (two per segment), each vertex at `height` of its own
/// point (the host's draped, lifted height).
pub fn band(
    centre: [f32; 2],
    radius: f32,
    thickness: f32,
    mut height: impl FnMut([f32; 2]) -> f32,
) -> Vec<[f32; 3]> {
    let half = thickness.max(2.0) * 0.5;
    let (r_in, r_out) = ((radius - half).max(1.0), radius + half);
    let n = segments(radius, thickness);
    #[allow(clippy::cast_precision_loss, reason = "n <= 512")]
    let step = std::f32::consts::TAU / n as f32;
    let mut point = |s: usize, r: f32| {
        #[allow(clippy::cast_precision_loss, reason = "s <= 512")]
        let (sin, cos) = (s as f32 * step).sin_cos();
        let p = [centre[0] + cos * r, centre[1] + sin * r];
        [p[0], p[1], height(p)]
    };
    let inner: Vec<_> = (0..n).map(|s| point(s, r_in)).collect();
    let outer: Vec<_> = (0..n).map(|s| point(s, r_out)).collect();
    let mut out = Vec::with_capacity(n.saturating_mul(6));
    out.extend(quads(&inner, &outer).flatten());
    out
}

/// `EmitBand`'s two triangles per segment between the closed rings `inner`
/// and `outer` (one point per segment each; the last segment joins the
/// first).
pub(crate) fn quads<'a, T: Copy>(
    inner: &'a [T],
    outer: &'a [T],
) -> impl Iterator<Item = [T; 6]> + 'a {
    let next = |ring: &'a [T]| ring.iter().cycle().skip(1);
    inner
        .iter()
        .zip(outer)
        .zip(next(outer).zip(next(inner)))
        .map(|((&i0, &o0), (&o1, &i1))| [i0, o0, o1, i0, o1, i1])
}

/// The module's settings, from the Options (`EdenPref::SkillRings*`,
/// `OptionsPrefs::skill_rings`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkillRingPrefs {
    /// The module on (GWToolbox's optional module, off by default).
    pub enabled: bool,
    /// `aoe_at_target` (on).
    pub at_target: bool,
    /// `render_max_distance`, game units.
    pub max_distance: u32,
    /// `ring_thickness`, game units.
    pub thickness: u32,
    /// `opacity`, a percent.
    pub opacity_percent: u32,
    /// `z_lift`, game units above the surface.
    pub lift: u32,
    /// `color_aoe`, `0xAARRGGBB`.
    pub aoe: u32,
    /// `color_earshot`.
    pub earshot: u32,
    /// `color_effect`.
    pub effect: u32,
}

impl SkillRingPrefs {
    /// `WithOpacity`: `kind`'s colour as RGBA bytes, its alpha times the
    /// opacity.
    #[must_use]
    pub fn rgba(&self, kind: RingKind) -> [u8; 4] {
        let argb = match kind {
            RingKind::Aoe => self.aoe,
            RingKind::Earshot => self.earshot,
            RingKind::Effect => self.effect,
        };
        let [a, r, g, b] = argb.to_be_bytes();
        let alpha = u32::from(a)
            .saturating_mul(self.opacity_percent.min(100))
            .div_euclid(100);
        [r, g, b, u8::try_from(alpha).unwrap_or(u8::MAX)]
    }
}

#[cfg(test)]
mod tests;
