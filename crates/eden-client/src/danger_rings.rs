//!: GWToolbox's Danger Rings module. Each
//! active AoE effect the tracker knows (`crate::qol::aoe_effects`: Meteor
//! Shower, Maelstrom, traps …) lies on the ground as a filled disc in its
//! side's colour (`EdenAoeEnemyColour` / `EdenAoeAllyColour`; alpha 0 hides a
//! side): a faint fill and an opaque rim `thickness` wide, fading in as the
//! effect starts, out as it ends, and pulsing in between. The rules are here
//! and pure; the host drapes the disc and draws it (`eden-cli
//! maps_hud/danger_rings.rs`).
//!
//! | Here | GWToolbox `DangerRingsModule.cpp` (d67747b9b) |
//! |---|---|
//! | [`radii`] | `BuildRingMesh`'s radii: 0, every [`SAMPLE_SPACING`] to the rim, the rim, the range |
//! | [`disc`] | `BuildRingMesh`'s bands, two triangles per segment ([`crate::skill_rings::segments`] = its `RingSegments`) |
//! | [`envelope`] | `AlphaEnvelope` |
//! | [`DangerRingPrefs`] | its settings (`DrawSettingsInternal`, `RegisterSettings`) |
//! | [`DangerRingPrefs::rgba`] | the band colour (`band_color`) |
//! | [`FOG_FACTOR`] | `fog_factor` (registered, no control) |
//! | [`MAX_BUILDS_PER_FRAME`] | `kMaxBuildsPerFrame` |
//!
//! Source: transcribed from GWToolbox++
//! `GWToolboxdll/Modules/DangerRingsModule.cpp` (d67747b9b).

use crate::skill_rings::{SAMPLE_SPACING, quads, segments};

/// `fog_factor` (1.0): the fade covers the whole render distance.
pub const FOG_FACTOR: f32 = 1.0;
/// `kMaxBuildsPerFrame`: discs draped per frame.
pub const MAX_BUILDS_PER_FRAME: usize = 1;
/// `AlphaEnvelope`'s fade-in, ms.
pub const FADE_IN_MS: f32 = 200.0;
/// …its fade-out before the end, ms.
pub const FADE_OUT_MS: f32 = 400.0;

/// `render_max_distance` (5000), game units.
pub const DISTANCE_DEFAULT: u32 = 5000;
/// Its `DragFloat` range, 10..100000.
pub const DISTANCE_RANGE: (u32, u32) = (10, 100_000);
/// `ring_thickness` (40).
pub const THICKNESS_DEFAULT: u32 = 40;
/// Its range, 5..500.
pub const THICKNESS_RANGE: (u32, u32) = (5, 500);
/// `rim_opacity` (0.9), a percent.
pub const RIM_DEFAULT: u32 = 90;
/// `fill_opacity` (0.15), a percent.
pub const FILL_DEFAULT: u32 = 15;
/// `z_lift` (5).
pub const LIFT_DEFAULT: u32 = 5;
/// Its range, 0..200.
pub const LIFT_RANGE: (u32, u32) = (0, 200);
/// `pulse_speed` (1.2 Hz), hundredths of a hertz.
pub const PULSE_DEFAULT: u32 = 120;
/// Its range, 0..5 Hz.
pub const PULSE_RANGE: (u32, u32) = (0, 500);

/// One effect to draw, its colour resolved by side (`ActiveEffect`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DangerEffect {
    /// The tracker's id.
    pub uid: u64,
    /// Its centre.
    pub pos: [f32; 2],
    /// Its plane.
    pub plane: u32,
    /// Its radius.
    pub range: f32,
    /// Its side's colour, `0xAARRGGBB`.
    pub argb: u32,
    /// Since it started (or was refreshed), ms.
    pub elapsed_ms: u64,
    /// How long it lasts, ms.
    pub duration_ms: u32,
}

/// `BuildRingMesh`'s radii for an effect of `range` with a rim `thickness`
/// wide: 0, every [`SAMPLE_SPACING`] below the rim's inner edge, that edge,
/// the range (none repeated); and the rim's inner edge.
#[must_use]
pub fn radii(range: f32, thickness: f32) -> (Vec<f32>, f32) {
    let rim_in = (range - thickness).max(0.0);
    let mut out = vec![0.0];
    let mut r = SAMPLE_SPACING;
    while r < rim_in {
        out.push(r);
        r += SAMPLE_SPACING;
    }
    for edge in [rim_in, range] {
        if out.last() != Some(&edge) {
            out.push(edge);
        }
    }
    (out, rim_in)
}

/// `BuildRingMesh`: the disc of `range` around `centre` as a triangle list
/// (two per segment and band), each vertex at `height` of its own point
/// (the host's draped, lifted height); `true` on a rim band's vertices
/// (its inner radius at or past the rim's inner edge), `false` on the fill's.
pub fn disc(
    centre: [f32; 2],
    range: f32,
    thickness: f32,
    mut height: impl FnMut([f32; 2]) -> f32,
) -> Vec<([f32; 3], bool)> {
    let (radii, rim_in) = radii(range, thickness);
    let n = segments(range, thickness);
    #[allow(clippy::cast_precision_loss, reason = "n <= 512")]
    let step = std::f32::consts::TAU / n as f32;
    let centre_z = height(centre);
    let mut points: Vec<Vec<[f32; 3]>> = Vec::with_capacity(radii.len());
    for &r in &radii {
        let mut ring = Vec::with_capacity(n);
        for s in 0..n {
            #[allow(clippy::cast_precision_loss, reason = "s <= 512")]
            let (sin, cos) = (s as f32 * step).sin_cos();
            let p = [centre[0] + cos * r, centre[1] + sin * r];
            let z = if r > 0.0 { height(p) } else { centre_z };
            ring.push([p[0], p[1], z]);
        }
        points.push(ring);
    }
    let mut out = Vec::with_capacity(
        radii
            .len()
            .saturating_sub(1)
            .saturating_mul(n)
            .saturating_mul(6),
    );
    for (&r, pair) in radii.iter().zip(points.windows(2)) {
        let [inner, outer] = pair else {
            continue;
        };
        let rim = r >= rim_in;
        out.extend(quads(inner, outer).flatten().map(|p| (p, rim)));
    }
    out
}

/// `AlphaEnvelope`: fade in over [`FADE_IN_MS`], out over the last
/// [`FADE_OUT_MS`], and with a pulse (`pulse_centihz` > 0) between 0.6 and
/// 1.0 at `t_seconds`.
#[must_use]
pub fn envelope(elapsed_ms: u64, duration_ms: u32, t_seconds: f32, pulse_centihz: u32) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "ms under 2^24 matter")]
    let (elapsed, duration) = (elapsed_ms as f32, duration_ms as f32);
    let remaining = duration - elapsed;
    let mut env =
        (elapsed / FADE_IN_MS).clamp(0.0, 1.0) * (remaining / FADE_OUT_MS).clamp(0.0, 1.0);
    if pulse_centihz > 0 {
        #[allow(clippy::cast_precision_loss, reason = "<= 500")]
        let hz = pulse_centihz as f32 / 100.0;
        env *= 0.2f32.mul_add((t_seconds * hz * std::f32::consts::TAU).sin(), 0.8);
    }
    env
}

/// The module's settings, from the Options (`EdenPref::DangerRings*`,
/// `OptionsPrefs::danger_rings`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DangerRingPrefs {
    /// The module on (GWToolbox's optional module, off by default).
    pub enabled: bool,
    /// `render_max_distance`, game units.
    pub max_distance: u32,
    /// `ring_thickness`, game units.
    pub thickness: u32,
    /// `rim_opacity`, a percent.
    pub rim_percent: u32,
    /// `fill_opacity`, a percent.
    pub fill_percent: u32,
    /// `z_lift`, game units above the surface.
    pub lift: u32,
    /// `pulse_speed`, hundredths of a hertz.
    pub pulse_centihz: u32,
}

impl DangerRingPrefs {
    /// `band_color`: `argb` as RGBA bytes, its alpha times the rim's or the
    /// fill's opacity.
    #[must_use]
    pub fn rgba(&self, argb: u32, rim: bool) -> [u8; 4] {
        let opacity = if rim {
            self.rim_percent
        } else {
            self.fill_percent
        };
        let [a, r, g, b] = argb.to_be_bytes();
        let alpha = u32::from(a)
            .saturating_mul(opacity.min(100))
            .div_euclid(100);
        [r, g, b, u8::try_from(alpha).unwrap_or(u8::MAX)]
    }
}

#[cfg(test)]
mod tests;
