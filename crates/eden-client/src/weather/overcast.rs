//! Weather: the overcast as a modifier on the zone's light and
//! haze, applied on the CPU before the environment is handed to the passes
//! (`eden-cli` `map_view::upload::apply_environment`). The sun dims and
//! greys, the ambient lifts a little, the fog comes nearer, the haze colour
//! flattens toward grey; the sun's shadows weaken and the sky and cloud
//! shell fade further into that haze, and they soften
//! ([`shadow_scale`], [`pcf_spacing`], [`sky_haze_scale`]).
//!
//! **OURS**: GWToolbox multiplies the finished frame by a tint instead.
//! Every constant here is Eden's and untuned.
//!
//! **Off is exact:** at [`WeatherFrame::overcast`] `<= 0` (and `NaN`) every
//! function returns its input unchanged, bit for bit, without arithmetic.
//!
//! The softer shadows are a wider PCF footprint ([`pcf_spacing`]: the 3x3
//! taps spread apart), a uniform operand of its own read
//! by `shadow_sample.glsl`. The cloud
//! sheet (`cloud_sheet.frag`) takes no haze and is kept.

use super::WeatherFrame;
use crate::map_content::sky::MapTerrainLight;

/// The sun's intensity at full overcast, as a share of the zone's lost:
/// `× (1 − SUN_DIM × overcast)`.
pub const SUN_DIM: f32 = 0.7;
/// How far the sun's colour moves toward its own grey at full overcast.
pub const SUN_GREY: f32 = 0.7;
/// The ambient's intensity at full overcast: `× (1 + AMBIENT_LIFT ×
/// overcast)`. The ambient dims instead of lifting.
pub const AMBIENT_LIFT: f32 = -0.15;
/// The fog's distances at full overcast: `× (1 − FOG_NEAR × overcast)`.
pub const FOG_NEAR: f32 = 0.5;
/// How far the haze colour moves toward its own grey at full overcast.
pub const HAZE_GREY: f32 = 0.6;
/// The sun shadow's strength at full overcast: `× (1 − SHADOW_WEAKEN ×
/// overcast)` (a cloud deck diffuses the sun).
pub const SHADOW_WEAKEN: f32 = 0.45;
/// The sky's haze factor at full overcast: `× (1 − SKY_FLATTEN ×
/// overcast)`, so the dome and the cloud shell sit deeper in the haze.
pub const SKY_FLATTEN: f32 = 0.5;
/// The sun shadow's 3x3 PCF tap spacing at full overcast, texels (
/// about 2.5; untuned). One texel without overcast.
pub const PCF_SPACING_FULL: f32 = 2.5;

/// How far the sun's, the ambient's and the haze's colours move toward a
/// dust condition's tint at its full strength
/// (`untuned`): the hue moves, the brightness is kept.
pub const TINT_MIX: f32 = 0.6;

/// Rec. 709 luma weights, R, G, B.
const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// Rec. 709 luma of RGB.
fn luma([r, g, b]: [f32; 3]) -> f32 {
    LUMA[0].mul_add(r, LUMA[1].mul_add(g, LUMA[2] * b))
}

/// The dust tint to apply and its mix, `None` when there is none.
fn tint(frame: &WeatherFrame) -> Option<([f32; 3], f32)> {
    frame
        .light_tint
        .filter(|t| t.amount > 0.0)
        .map(|t| (t.rgb, TINT_MIX * t.amount.min(1.0)))
}

/// `colour` moved by `mix` toward `tint` at `colour`'s own luma.
fn toward_tint(colour: [f32; 3], (tint, mix): ([f32; 3], f32)) -> [f32; 3] {
    let scale = luma(colour) / luma(tint).max(1e-3);
    let mut out = colour;
    for (c, t) in out.iter_mut().zip(tint) {
        *c = (t * scale - *c).mul_add(mix, *c);
    }
    out
}

/// A `B, G, R` byte colour moved toward the tint.
fn bgr_toward_tint(bgr: [u8; 3], tint: ([f32; 3], f32)) -> [u8; 3] {
    let [b, g, r] = bgr.map(f32::from);
    let [r, g, b] = toward_tint([r, g, b], tint);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded and clamped to a byte"
    )]
    let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    [byte(b), byte(g), byte(r)]
}

/// Whether `frame` changes the zone light at all (an overcast or a dust
/// tint): the caller then hands the light over, as for an overcast.
#[must_use]
pub fn changes_light(frame: &WeatherFrame) -> bool {
    amount(frame).is_some() || tint(frame).is_some() || frame.flash > 0.0
}

/// The flash on the sun and the ambient, `× (1 + flash)` and
/// `× (1 + 2 flash)` (GWToolbox adds white over the frame; `untuned`).
fn flashed(frame: &WeatherFrame, light: MapTerrainLight) -> MapTerrainLight {
    if frame.flash > 0.0 {
        MapTerrainLight {
            sun_intensity: light.sun_intensity * (1.0 + frame.flash),
            ambient_intensity: light.ambient_intensity * 2.0f32.mul_add(frame.flash, 1.0),
            ..light
        }
    } else {
        light
    }
}

/// A zone haze: its colour (RGB 0..=1) and its four fog operands
/// (`HazeRecord::fog_params`: `f = Zv·x + y`, height terms in `zw`).
pub type Haze = ([f32; 3], [f32; 4]);

/// The overcast to apply, `None` when there is none (the identity).
fn amount(frame: &WeatherFrame) -> Option<f32> {
    (frame.overcast > 0.0).then(|| frame.overcast.min(1.0))
}

/// What `frame`'s overcast leaves of the sun; exactly 1 without.
#[must_use]
pub fn sun_scale(frame: &WeatherFrame) -> f32 {
    amount(frame).map_or(1.0, |cover| SUN_DIM.mul_add(-cover, 1.0))
}

/// The zone light under `frame`'s overcast: the sun's intensity down and its
/// colour toward grey; the ambient's intensity up. The direction is kept.
#[must_use]
pub fn light(frame: &WeatherFrame, light: MapTerrainLight) -> MapTerrainLight {
    // A dust condition's colour on the sun and the ambient, after the
    // overcast's grey.
    let tinted = |light: MapTerrainLight| match tint(frame) {
        Some(tint) => flashed(
            frame,
            MapTerrainLight {
                sun_bgr: bgr_toward_tint(light.sun_bgr, tint),
                ambient_bgr: bgr_toward_tint(light.ambient_bgr, tint),
                ..light
            },
        ),
        None => flashed(frame, light),
    };
    let Some(cover) = amount(frame) else {
        return tinted(light);
    };
    // On disk B, G, R.
    let [blue, green, red] = light.sun_bgr.map(f32::from);
    let grey = LUMA[0].mul_add(red, LUMA[1].mul_add(green, LUMA[2] * blue));
    let mix = SUN_GREY * cover;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a mix of two bytes, rounded and clamped to a byte"
    )]
    let toward = |c: f32| (grey - c).mul_add(mix, c).round().clamp(0.0, 255.0) as u8;
    tinted(MapTerrainLight {
        sun_bgr: [toward(blue), toward(green), toward(red)],
        sun_intensity: light.sun_intensity * sun_scale(frame),
        ambient_intensity: light.ambient_intensity * AMBIENT_LIFT.mul_add(cover, 1.0),
        ..light
    })
}

/// The haze colour under `frame`'s overcast: toward its own grey. The sky's
/// rim takes it too (`SkyFrame::haze_color`).
#[must_use]
pub fn haze_colour(frame: &WeatherFrame, colour: [f32; 3]) -> [f32; 3] {
    let greyed = match amount(frame) {
        Some(cover) => {
            let grey = luma(colour);
            let mix = HAZE_GREY * cover;
            colour.map(|c| (grey - c).mul_add(mix, c))
        }
        None => colour,
    };
    // And toward a dust condition's colour.
    tint(frame).map_or(greyed, |tint| toward_tint(greyed, tint))
}

/// The zone haze under `frame`'s overcast: the colour [`haze_colour`]; the
/// depth fog's distances scaled by `k = 1 − FOG_NEAR × overcast`, which is
/// `x / k` with `y` kept (`start` and `end` both × `k`). A disabled fog
/// (`x = 0`, the `[0, 1, 0, 0]` constant) stays disabled; the height terms
/// (`zw`) are kept.
#[must_use]
pub fn haze(frame: &WeatherFrame, (colour, params): Haze) -> Haze {
    let Some(cover) = amount(frame) else {
        return (haze_colour(frame, colour), params);
    };
    let scale = FOG_NEAR.mul_add(-cover, 1.0);
    let [slope, offset, height_slope, height_offset] = params;
    (
        haze_colour(frame, colour),
        [slope / scale, offset, height_slope, height_offset],
    )
}

/// The sun shadow's 3x3 PCF tap spacing in texels under `frame`'s overcast:
/// `1 + (PCF_SPACING_FULL − 1) × overcast`, at least 1, and exactly `1.0` at
/// none (the taps one texel apart, as without weather).
#[must_use]
pub fn pcf_spacing(frame: &WeatherFrame) -> f32 {
    amount(frame).map_or(1.0, |cover| {
        (PCF_SPACING_FULL - 1.0).mul_add(cover, 1.0).max(1.0)
    })
}

/// The scale on the sun shadow's strength (and on the sunless parts' share
/// of it, `rig.omni_count.w`) under `frame`'s overcast: `1.0` exactly at
/// none, so `strength × 1.0` is the strength bit for bit.
#[must_use]
pub fn shadow_scale(frame: &WeatherFrame) -> f32 {
    amount(frame).map_or(1.0, |cover| SHADOW_WEAKEN.mul_add(-cover, 1.0))
}

/// The sky frame's `skyHazeScale` under `frame`'s overcast. `sky.vert` and
/// `cloud_shell.vert` take `fog = r·x + y` (1 clear, 0 the haze colour), so
/// scaling both operands by `1 − SKY_FLATTEN × overcast` scales the fog
/// factor: the dome and the cloud shell move toward the (greyed) haze.
/// Where the factor is far past 1 (the authored clear sky's `x = 1e8`), the
/// clamp keeps it clear.
#[must_use]
pub fn sky_haze_scale(frame: &WeatherFrame, haze_scale: [f32; 2]) -> [f32; 2] {
    let Some(cover) = amount(frame) else {
        return haze_scale;
    };
    let scale = SKY_FLATTEN.mul_add(-cover, 1.0);
    haze_scale.map(|v| v * scale)
}

/// What the weather does to every colour of a sky that is computed, not
/// textured: [`haze_colour`]'s two steps, then toward the haze as
/// [`sky_haze_scale`] does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyWeather {
    /// How far toward its own grey.
    pub grey: f32,
    /// Dust in the air at a brightness of 1, and how far toward it.
    pub dust: [f32; 4],
    /// How far toward the haze.
    pub flatten: f32,
}

/// [`SkyWeather`] under `frame`; all 0 without weather.
#[must_use]
pub fn sky(frame: &WeatherFrame) -> SkyWeather {
    let cover = amount(frame).unwrap_or(0.0);
    let dust = tint(frame).map_or([0.0; 4], |(tint, mix)| {
        let [r, g, b] = tint.map(|v| v / luma(tint).max(1e-3));
        [r, g, b, mix]
    });
    SkyWeather {
        grey: HAZE_GREY * cover,
        dust,
        flatten: SKY_FLATTEN * cover,
    }
}

/// A flash brightens the sun and the ambient; none leaves the
/// light bit for bit.
///
/// Fails when `overcast::light` drops `flashed`.
#[test]
fn a_flash_brightens_the_light() {
    use super::overcast;
    let zone = crate::map_content::sky::MapTerrainLight {
        sun_bgr: [200, 200, 200],
        sun_intensity: 1.0,
        ambient_bgr: [100, 100, 100],
        ambient_intensity: 0.5,
        sun_direction: [0.0, 0.0, 1.0],
    };
    let frame = WeatherFrame {
        flash: 0.8,
        ..WeatherFrame::CLEAR
    };
    assert!(overcast::changes_light(&frame));
    let lit = overcast::light(&frame, zone);
    assert!(
        lit.sun_intensity > zone.sun_intensity && lit.ambient_intensity > zone.ambient_intensity
    );
    assert_eq!(overcast::light(&WeatherFrame::CLEAR, zone), zone);
}
