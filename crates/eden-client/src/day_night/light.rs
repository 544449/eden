//! The light of the hour: what the day makes of the map's sun, its ambient
//! and its haze ([`light`], [`haze`]), before the weather changes them.
//!
//! Source: GWToolbox++ `Windows/GwForever/SceneRenderer.cpp`
//! (`BuildFinishConstants`) and `Shaders/finish_ps.hlsl` (`main`'s tone,
//! `nightLook`) (MIT). They repaint the finished frame; here the same curves
//! change the light itself, so lamps and flames stay bright on their own. What
//! no light can do is left to the finish ([`DayLight::paint`]).
//!
//! **Off is exact:** without a [`DayLight`] every function returns its input
//! unchanged.

use super::settings::DaySettings;
use super::smoothstep;
use super::state::DayState;
use crate::lerp::lerp3;
use crate::map_content::sky::MapTerrainLight;

/// Whether the shadows go on from the direction `held` to `now`.
#[must_use]
pub fn sun_goes_on(held: [f32; 3], now: [f32; 3]) -> bool {
    // By their distance: a dot product this near 1 has no digits left.
    let apart: f32 = held.iter().zip(now).map(|(a, b)| (a - b) * (a - b)).sum();
    apart >= SHADOW_STEP * SHADOW_STEP
}

/// Red, green, blue.
type Rgb = [f32; 3];

/// The grey the night's ratios are taken from.
const CARD: f32 = 0.25;
/// The step off that grey, red against green at one brightness, from which
/// the surfaces' loss of colour is taken.
const STEP: f32 = 0.02;
/// How much of what the night has taken from the ambient light the sun that no
/// longer shines may give back.
const SPILL: f32 = 0.75;
/// Less than this between two directions (as their dot product) is no new
/// light on the props and the water: a third of a degree. The shadows go in
/// steps of their own ([`sun_goes_on`]).
const SAME_DIRECTION: f32 = 0.99998;
/// The step of the shadows, radians: half a texel at the edge of a map 4096
/// texels wide, too little to see.
const SHADOW_STEP: f32 = 1.0 / 4096.0;
/// Less than this between two operands is no new light.
pub(super) const SAME_OPERAND: f32 = 1.0 / 512.0;
/// The least a colour's largest byte is written as: fewer steps would show
/// as bands.
const LEAST_PEAK: u8 = 64;

/// Rec. 709 luma.
fn luma([r, g, b]: Rgb) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Channel by channel.
fn mul([ar, ag, ab]: Rgb, [br, bg, bb]: Rgb) -> Rgb {
    [ar * br, ag * bg, ab * bb]
}

/// `a + b * scale`.
fn add([ar, ag, ab]: Rgb, [br, bg, bb]: Rgb, scale: f32) -> Rgb {
    [ar + br * scale, ag + bg * scale, ab + bb * scale]
}

/// What the night does to a colour.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NightLook {
    /// How bright the night is, the clouds taken off.
    level: f32,
    /// How far the moon takes its own blue.
    style: f32,
    /// Strength of the moonlight.
    moon: f32,
    /// How far the moon fills the shade.
    fill: f32,
}

impl NightLook {
    fn new(settings: &DaySettings, state: &DayState) -> Self {
        // The moon fills the shade from 20:40 on.
        let evening = smoothstep(19.1, 21.5, 20.0 + 40.0 / 60.0);
        let fill = if state.moon_gain > 0.0 && state.night > evening {
            let phase = (state.night - evening) / ((1.0 - evening) * state.night);
            let headroom = ((0.85 - settings.night_light) / 0.73).clamp(0.0, 1.0);
            phase
                * headroom
                * (settings.moon_strength / 0.55).min(1.0)
                * (0.55 + 0.45 * state.moon_transmission)
        } else {
            0.0
        };
        Self {
            level: settings.night_light * (0.86 - 0.12 * state.cloud_cover),
            style: settings.style_strength,
            moon: state.moon_gain,
            fill,
        }
    }

    /// `c` at night on level ground, `facing` the moon by `0..=1`; without
    /// the distance, the gloss and the lamps, which a light cannot know.
    fn of(&self, c: Rgb, facing: f32) -> Rgb {
        let lum = luma(c);
        let grey = [lum; 3];
        let cool = mul(lerp3(grey, c, 0.285), [0.647, 0.844, 1.127]);
        let dim = self.level * (1.0 - 0.13 * smoothstep(0.41, 0.99, lum));
        let glow = smoothstep(0.0, 0.245, lum) * (self.level * 3.4).min(1.0);
        let blue = add(cool.map(|v| v * dim), [0.009, 0.021, 0.043], glow);

        let diffuse = 0.09 + 0.74 * facing + 0.17;
        let reflectance = lum.clamp(0.0, 1.0).sqrt() * smoothstep(0.005, 0.135, lum);
        let gain = self.moon * diffuse * reflectance * (1.0 - 0.28 * smoothstep(0.63, 1.0, lum));
        let tone = add([0.112, 0.230, 0.346], [-0.032, 0.008, 0.076], self.style);
        let open = blue.map(|v| 1.0 - v.clamp(0.0, 1.0));
        let moonlit = mul(tone, open).map(|v| v * gain);

        let shade = 0.225 * lum + 0.020 * reflectance - 0.62 * luma(moonlit);
        let fill = self.fill * shade.max(0.0);
        let hue = lerp3(grey, c, 0.45).map(|v| (v / lum.max(0.001)).min(1.7));
        add(add(blue, moonlit, 1.0), mul(hue, [0.84, 1.015, 1.13]), fill)
    }
}

/// The light of one moment, from [`DayLight::new`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayLight {
    /// Where the light travels, Z down as in the game; `None` keeps the
    /// map's own sun.
    direction: Option<Rgb>,
    /// The moon is the light, not the sun.
    moon: bool,
    /// How much of the light reaches the ground.
    share: f32,
    /// How much it is night.
    night: f32,
    /// How much it is day, and how low the sun stands.
    day: f32,
    warmth: f32,
    /// The day's tint and level.
    tone: Rgb,
    /// How much of the sky is clouded.
    cover: f32,
    /// What the night leaves of a light, away from the moon.
    flat: Rgb,
    /// What the moon adds to that, facing it.
    moonlit: Rgb,
    /// The night on a colour.
    look: NightLook,
}

impl DayLight {
    /// The light of `state`; `None` on a map without a day, which keeps its
    /// own.
    ///
    /// `turns`: the sun moves over the sky. Without, only colour and level
    /// follow the hour: a map drawn with its baked shade keeps the sun that
    /// shade was made for.
    #[must_use]
    pub fn new(settings: &DaySettings, state: &DayState, turns: bool) -> Option<Self> {
        if !state.cycle {
            return None;
        }
        let warmth = (state.dawn + state.dusk).clamp(0.0, 1.0);
        let low_sun = lerp3([1.09, 0.90, 0.86], [1.12, 0.845, 0.665], state.dusk);
        let level = 0.86 + 0.14 * state.day;
        let look = NightLook::new(settings, state);
        let ratio = |facing| look.of([CARD; 3], facing).map(|v| v / CARD);
        let flat = ratio(0.0);
        let facing = ratio(1.0);
        let [x, y, up] = state.light_direction;
        Some(Self {
            // From "toward the light, Z up" to "along the light, Z down".
            direction: turns.then_some([-x, -y, up]),
            moon: !(6.0..20.0).contains(&state.hour),
            share: state.light_share,
            night: state.night.clamp(0.0, 1.0),
            day: state.day,
            warmth,
            tone: lerp3([1.0; 3], low_sun, warmth).map(|v| v * level),
            cover: state.cloud_cover,
            flat,
            moonlit: add(facing, flat, -1.0).map(|v| v.max(0.0)),
            look,
        })
    }

    /// Whether `next` is another light to the eye. The passes are handed a
    /// new one only then, not every frame: a few times a minute by day, up to
    /// a dozen times a second while a cloud's edge passes the moon.
    #[must_use]
    pub fn moved(&self, next: &Self) -> bool {
        self.turned(next)
            || self.moon != next.moon
            || self
                .operands()
                .iter()
                .zip(next.operands())
                .any(|(a, b)| (a - b).abs() > SAME_OPERAND)
    }

    /// Whether `next` comes from elsewhere.
    fn turned(&self, next: &Self) -> bool {
        match (self.direction, next.direction) {
            (Some([ax, ay, az]), Some([bx, by, bz])) => {
                ax * bx + ay * by + az * bz < SAME_DIRECTION
            }
            (None, None) => false,
            _ => true,
        }
    }

    /// Where the light travels, Z down; `None`: the map's own sun.
    #[must_use]
    pub const fn direction(&self) -> Option<[f32; 3]> {
        self.direction
    }

    /// What the finish adds to this light. First the share it leaves of a
    /// grey surface's light (red, green, blue), away from the moon, and the
    /// share of its colour a surface keeps: the source greys the finished
    /// frame, surfaces and all. Then the day, the low sun, the night and how
    /// strongly they paint. Then how much brighter than that light white is
    /// that faces the moon, and the share of its colour a surface would keep
    /// by day under the same clouds.
    #[must_use]
    pub fn paint(&self) -> [[f32; 4]; 3] {
        let card = |day: &Self| haze(Some(day), [CARD; 3]).map(|v| (v / CARD).max(0.001));
        // Red up, green down, as bright as the card.
        let (up, down) = (STEP, STEP * 0.2126 / 0.7152);
        let kept = |day: &Self| {
            let [r, g, _] = card(day);
            let [red, green, _] = haze(Some(day), [CARD + up, CARD - down, CARD]);
            f32::midpoint((red / r - CARD) / up, (CARD - green / g) / down).clamp(0.0, 1.0)
        };
        let [r, g, b] = card(self);
        let by_day = Self {
            night: 0.0,
            tone: [1.0; 3],
            ..*self
        };
        let strength = self.look.style * (1.0 - 0.53 * self.cover);
        let moon = if self.moon { self.night } else { 0.0 };
        let [mr, mg, mb] = self.moonlit.map(|v| v * moon);
        [
            [r, g, b, kept(self)],
            [self.day, self.warmth, self.night, strength],
            [1.0 + mr / r, 1.0 + mg / g, 1.0 + mb / b, kept(&by_day)],
        ]
    }

    /// All that [`Self::moved`] compares by value.
    fn operands(&self) -> [f32; 16] {
        let ([tr, tg, tb], [fr, fg, fb], [mr, mg, mb]) = (self.tone, self.flat, self.moonlit);
        let look = &self.look;
        [
            self.share, self.night, self.cover, tr, tg, tb, fr, fg, fb, mr, mg, mb, look.level,
            look.style, look.moon, look.fill,
        ]
    }

    /// `c` by day: the hour's tint, greyer and darker under clouds.
    fn by_day(&self, c: Rgb) -> Rgb {
        let grey = [0.90, 0.958, 1.0].map(|v| v * luma(c));
        let level = 1.0 - 0.18 * self.cover;
        lerp3(mul(c, self.tone), grey, 0.29 * self.cover).map(|v| v * level)
    }
}

/// The map's light at this hour.
///
/// The night comes in over the day. The one directional light is the sun from
/// 6 to 20 and the moon otherwise, and the change from one to the other is in
/// the dark. Some of the sunlight that is left while it is not up goes to the
/// ambient: never more than makes the night come slower, so nothing gets
/// brighter while the sun sets.
#[must_use]
pub fn light(day: Option<&DayLight>, light: MapTerrainLight) -> MapTerrainLight {
    let Some(day) = day else {
        return light;
    };
    let sun = decode(light.sun_bgr, light.sun_intensity);
    let ambient = decode(light.ambient_bgr, light.ambient_intensity);
    let sun_by_day = day.by_day(sun).map(|v| v * (1.0 - day.night));
    let ambient_by_night = mul(add(ambient, sun, 0.5), day.flat);
    let ambient_by_day = day.by_day(ambient);
    let ambient_now = lerp3(ambient_by_day, ambient_by_night, day.night);
    // The moon's strength holds its own share.
    let (directional, hidden) = if day.moon {
        let moon = mul(add(ambient, sun, 1.0), day.moonlit);
        (moon.map(|v| v * day.night), 1.0)
    } else {
        (sun_by_day.map(|v| v * day.share), 1.0 - day.share)
    };
    let taken = luma(ambient_by_day) - luma(ambient_now);
    let left = luma(sun_by_day);
    let spill = if left > 0.0 {
        (0.5 * hidden).min(SPILL * taken.max(0.0) / left)
    } else {
        0.0
    };
    let (sun_bgr, sun_intensity) = encode(directional, light.sun_bgr);
    let (ambient_bgr, ambient_intensity) =
        encode(add(ambient_now, sun_by_day, spill), light.ambient_bgr);
    MapTerrainLight {
        sun_bgr,
        sun_intensity,
        ambient_bgr,
        ambient_intensity,
        sun_direction: day.direction.unwrap_or(light.sun_direction),
    }
}

/// `light` with `tint` (red, green, blue) on its ambient, which is what lights
/// the shade; without one, `light` bit for bit.
#[must_use]
pub fn shade(light: MapTerrainLight, tint: Option<Rgb>) -> MapTerrainLight {
    let Some(tint) = tint else {
        return light;
    };
    let ambient = mul(decode(light.ambient_bgr, light.ambient_intensity), tint);
    let (ambient_bgr, ambient_intensity) = encode(ambient, light.ambient_bgr);
    MapTerrainLight {
        ambient_bgr,
        ambient_intensity,
        ..light
    }
}

/// The colour the distance fades to at this hour.
#[must_use]
pub fn haze(day: Option<&DayLight>, colour: Rgb) -> Rgb {
    day.map_or(colour, |day| {
        lerp3(day.by_day(colour), day.look.of(colour, 0.0), day.night)
    })
}

/// How much darker level ground is under `now` than under `map`, `0..=1`:
/// the share smoke and dust keep of their colour, which no light reaches.
#[must_use]
pub fn sprite_level(map: &MapTerrainLight, now: &MapTerrainLight) -> f32 {
    let ground = |light: &MapTerrainLight| {
        let [_, _, down] = light.sun_direction;
        let ambient = decode(light.ambient_bgr, light.ambient_intensity);
        let sun = decode(light.sun_bgr, light.sun_intensity);
        luma(add(ambient, sun, down.max(0.0)))
    };
    let before = ground(map);
    if before > 0.0 {
        (ground(now) / before).min(1.0)
    } else {
        1.0
    }
}

/// A blue, green, red byte colour at `intensity`, as red, green, blue.
fn decode([b, g, r]: [u8; 3], intensity: f32) -> Rgb {
    [r, g, b].map(|v| f32::from(v) / 255.0 * intensity)
}

/// The reverse, its largest byte `like`'s: a dark colour keeps its steps, and
/// the intensity stays the light's level as the map counts it.
fn encode(colour: Rgb, like: [u8; 3]) -> ([u8; 3], f32) {
    let peak = colour.into_iter().fold(0.0, f32::max);
    if peak <= 0.0 {
        return (like, 0.0);
    }
    let top = f32::from(like.into_iter().fold(LEAST_PEAK, u8::max));
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded and clamped to a byte"
    )]
    let [r, g, b] = colour.map(|v| (v / peak * top).round().clamp(0.0, 255.0) as u8);
    ([b, g, r], peak * 255.0 / top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day_night::clock::{CloudTravel, Moment, set_clock};
    use crate::day_night::settings::ClockMode;
    use crate::day_night::state::evaluate;

    const GADDS: u32 = 638;
    const MAP: MapTerrainLight = MapTerrainLight {
        sun_bgr: [200, 230, 255],
        sun_intensity: 0.8,
        ambient_bgr: [140, 120, 110],
        ambient_intensity: 0.7,
        sun_direction: [0.6, 0.0, 0.8],
    };

    fn at(hour: f32, turns: bool) -> DayLight {
        with(&DaySettings::default(), hour, turns).1
    }

    /// The sun, or the moon, placed `elevation` degrees up.
    fn placed(elevation: f32) -> DaySettings {
        DaySettings {
            place_sun: true,
            sun_azimuth: 255.0,
            sun_elevation: elevation,
            ..DaySettings::default()
        }
    }

    fn with(settings: &DaySettings, hour: f32, turns: bool) -> (DayState, DayLight) {
        let mut settings = *settings;
        set_clock(&mut settings, ClockMode::Fixed, hour, 0.0);
        let now = Moment {
            utc_seconds: 900_000.0,
            local_hours: 0.0,
            map_sun: None,
        };
        let state = evaluate(&settings, GADDS, now, &mut CloudTravel::default(), None);
        let light = DayLight::new(&settings, &state, turns).expect("a map with a day");
        (state, light)
    }

    fn sun(l: &MapTerrainLight) -> Rgb {
        decode(l.sun_bgr, l.sun_intensity)
    }

    fn ambient(l: &MapTerrainLight) -> Rgb {
        decode(l.ambient_bgr, l.ambient_intensity)
    }

    /// Level ground at 23:00 without clouds: the moon's shade is about a fifth
    /// darker, as in the source (16 to 21 %).
    ///
    /// Fails with the source's `.55 * moon_gain` in the strength.
    #[test]
    fn the_moons_shade_is_as_deep_as_gwtoolboxs() {
        use crate::day_night::shadow_terms::{ShadowSettings, ShadowTerms};
        let mut settings = DaySettings {
            clouds: false,
            ..DaySettings::default()
        };
        set_clock(&mut settings, ClockMode::Fixed, 23.0, 0.0);
        let now = Moment {
            utc_seconds: 900_000.0,
            local_hours: 0.0,
            map_sun: None,
        };
        let state = evaluate(&settings, GADDS, now, &mut CloudTravel::default(), None);
        let day = DayLight::new(&settings, &state, true).expect("a day");
        let shadows = ShadowTerms::new(&ShadowSettings::default(), &state, true).expect("a day");
        let map = MapTerrainLight {
            sun_bgr: [255; 3],
            sun_intensity: 0.6,
            ambient_bgr: [255; 3],
            ambient_intensity: 0.5,
            ..MAP
        };
        let now = light(Some(&day), map);
        let [_, _, up] = state.light_direction;
        let [_, green, blue] = sun(&now);
        let [_, low_green, low_blue] = ambient(&now);
        for (moon, rest) in [(green, low_green), (blue, low_blue)] {
            let darker = moon * up * shadows.strength_scale / (rest + moon * up);
            assert!((0.10..0.28).contains(&darker), "{darker}");
        }
    }

    /// Fails when the light is decoded and encoded without a day.
    #[test]
    fn no_day_returns_the_light_bit_for_bit() {
        let odd = MapTerrainLight {
            sun_bgr: [3, 1, 2],
            ..MAP
        };
        assert_eq!(light(None, odd), odd);
        let colour: Rgb = [0.1, 0.7, 0.3];
        assert_eq!(
            haze(None, colour).map(f32::to_bits),
            colour.map(f32::to_bits)
        );
        // Indoors: a state, but no day.
        let state = evaluate(
            &DaySettings::default(),
            27,
            Moment {
                utc_seconds: 0.0,
                local_hours: 0.0,
                map_sun: None,
            },
            &mut CloudTravel::default(),
            None,
        );
        assert_eq!(DayLight::new(&DaySettings::default(), &state, true), None);
    }

    /// Fails without the sign change of x and y, or with one of z.
    #[test]
    fn a_high_sun_travels_down() {
        let [_, _, down] = light(Some(&at(13.0, true)), MAP).sun_direction;
        assert!(down > 0.85, "{down}");
        // The morning's sun stands in the east (+x), so its light goes west.
        let [x, _, down] = light(Some(&at(8.0, true)), MAP).sun_direction;
        let [toward, ..] = {
            let mut settings = DaySettings::default();
            set_clock(&mut settings, ClockMode::Fixed, 8.0, 0.0);
            let now = Moment {
                utc_seconds: 0.0,
                local_hours: 0.0,
                map_sun: None,
            };
            evaluate(&settings, GADDS, now, &mut CloudTravel::default(), None).light_direction
        };
        assert!(x * toward < 0.0 && down > 0.0, "{x} {toward} {down}");
        // Baked shade: the map's own sun.
        let kept = light(Some(&at(8.0, false)), MAP).sun_direction;
        assert_eq!(kept.map(f32::to_bits), MAP.sun_direction.map(f32::to_bits));
    }

    /// Greys through the source's own formula, worked apart from this code:
    /// night brightness .12, clouds .45, moon .4, its fill .8.
    ///
    /// Fails without the fill.
    #[test]
    #[allow(clippy::approx_constant, reason = "a printed colour, not 1 / pi")]
    fn the_night_card_matches_the_source() {
        let look = NightLook {
            level: 0.12 * (0.86 - 0.12 * 0.45),
            style: 0.85,
            moon: 0.4,
            fill: 0.8,
        };
        let dark = NightLook {
            moon: 0.0,
            fill: 0.0,
            ..look
        };
        for (grey, away, facing, no_moon) in [
            (
                0.10,
                [0.258, 0.366, 0.487],
                [0.254, 0.463, 0.706],
                [0.073, 0.107, 0.160],
            ),
            (
                0.25,
                [0.252, 0.350, 0.462],
                [0.249, 0.424, 0.625],
                [0.074, 0.109, 0.166],
            ),
            (
                0.50,
                [0.238, 0.318, 0.405],
                [0.236, 0.369, 0.516],
                [0.068, 0.095, 0.136],
            ),
            (
                0.80,
                [0.226, 0.295, 0.366],
                [0.225, 0.330, 0.441],
                [0.060, 0.082, 0.116],
            ),
        ] {
            for (look, turned, want) in [
                (&look, 0.0, away),
                (&look, 1.0, facing),
                (&dark, 0.0, no_moon),
            ] {
                let got = look.of([grey; 3], turned).map(|v| v / grey);
                for (g, w) in got.iter().zip(want) {
                    assert!((g - w).abs() < 0.01, "{grey} {turned}: {got:?} {want:?}");
                }
            }
        }
    }

    /// Fails when the visibility is left out of the sun, or `swap_share` out of
    /// `evaluate_sun`.
    #[test]
    fn the_swap_of_sun_and_moon_is_dark() {
        let second = 1.0 / 3600.0;
        let suns = [
            DaySettings::default(),
            placed(10.0),
            placed(49.0),
            placed(90.0),
        ];
        for (settings, hour) in suns.iter().flat_map(|s| [(s, 6.0), (s, 20.0)]) {
            let of = |hour| light(Some(&with(settings, hour, true).1), MAP);
            let (before, after) = (of(hour - second), of(hour + second));
            for side in [before, after] {
                let [r, g, b] = sun(&side);
                assert!(r.max(g).max(b) < 1.0 / 255.0, "{hour}: {side:?}");
            }
            for (a, b) in ambient(&before).iter().zip(ambient(&after)) {
                assert!((a - b).abs() < 2.0 / 255.0, "{hour}: {before:?} {after:?}");
            }
        }
    }

    /// The luma of level ground, of a surface turned to the light, of one
    /// turned away, and of one turned to the light in full shadow.
    fn surfaces(settings: &DaySettings, hour: f32) -> [f32; 4] {
        use crate::day_night::shadow_terms::{ShadowSettings, ShadowTerms};
        let (state, day) = with(settings, hour, true);
        let shadows = ShadowTerms::new(&ShadowSettings::default(), &state, true).expect("a day");
        let now = shade(light(Some(&day), MAP), Some(shadows.ambient));
        let (direct, rest) = (luma(sun(&now)), luma(ambient(&now)));
        let [_, _, up] = state.light_direction;
        let in_shadow = 1.0 - shadows.strength_scale;
        [
            rest + direct * up.max(0.0),
            rest + direct,
            rest,
            rest + direct * in_shadow,
        ]
    }

    /// From 18:00 on nothing gets brighter while the sun goes, whether it
    /// travels or is placed by hand; only the moon brings light back. The
    /// morning is the same the other way round. And no minute is a jump.
    ///
    /// Fails with any of: `swap_share` out of `evaluate_sun`; no [`SPILL`]
    /// limit; the colour of the shade faded with the height; `sun_gain` for the
    /// shadows' strength.
    #[test]
    fn nothing_brightens_while_the_sun_sets() {
        let suns = [
            DaySettings::default(),
            placed(10.0),
            placed(49.0),
            placed(90.0),
        ];
        for (settings, moonlight) in suns.iter().flat_map(|s| [(s, true), (s, false)]) {
            let settings = DaySettings {
                moonlight,
                ..*settings
            };
            // With the moon only to the swap, without it into the night.
            let evening = if moonlight { 120_u16 } else { 210 };
            let morning = if moonlight { 60_u16 } else { 150 };
            for (from, sign, minutes) in [(18.0, 1.0, evening), (7.0, -1.0, morning)] {
                let mut before = surfaces(&settings, from);
                let mut least = before;
                for minute in 1..=minutes {
                    let hour = from + sign * f32::from(minute) / 60.0;
                    let now = surfaces(&settings, hour);
                    // The travelling sun's shadows go a little ahead of its
                    // light.
                    let rises = [2.0, 2.0, 2.0, 7.0];
                    for (i, (((least, was), is), rise)) in
                        least.iter_mut().zip(before).zip(now).zip(rises).enumerate()
                    {
                        assert!(is < *least + rise / 255.0, "{hour}, {i}: {least} {is}");
                        assert!(is > was - 7.0 / 255.0, "{hour}, {i}: {was} {is}");
                        *least = least.min(is);
                    }
                    before = now;
                }
            }
        }
    }

    /// An hour away from the swaps the light on the ground is as over the
    /// horizon; around them there is none.
    ///
    /// Fails with twice the `SWAP_FADE`.
    #[test]
    fn the_swap_leaves_the_other_hours_alone() {
        for settings in [DaySettings::default(), placed(49.0)] {
            let share = |hour| with(&settings, hour, true).0.light_share.to_bits();
            for hour in [0.0, 5.0, 7.0, 13.0, 19.0, 21.0, 23.0] {
                assert_eq!(share(hour), 1.0_f32.to_bits(), "{hour}");
            }
            for hour in [5.9, 6.0, 6.1, 19.9, 20.0, 20.1] {
                assert_eq!(share(hour), 0.0_f32.to_bits(), "{hour}");
            }
        }
    }

    /// Noon is close to the map's own light, the night far under it and
    /// blue, and the distance follows.
    ///
    /// Fails when the night is left out of the ambient.
    #[test]
    fn the_night_is_dark_and_blue() {
        let noon = light(Some(&at(13.0, true)), MAP);
        assert!(sprite_level(&MAP, &noon) > 0.8, "{noon:?}");
        let night = light(Some(&at(23.0, true)), MAP);
        let level = sprite_level(&MAP, &night);
        assert!((0.1..0.6).contains(&level), "{level} {night:?}");
        // The map's own ambient has a quarter more blue than red.
        let [r, _, b] = ambient(&night);
        assert!(b > 1.6 * r, "{night:?}");
        let far = haze(Some(&at(23.0, true)), [0.6, 0.65, 0.7]);
        assert!(luma(far) < 0.3, "{far:?}");
    }

    /// Surfaces of several colours through the source's night, and through
    /// this light and the finish's grey: near each other, and three times
    /// nearer than under the light alone. A grey is left as the light has it.
    ///
    /// Fails when all of the colour is kept, or none.
    #[test]
    fn the_night_greys_as_the_source() {
        let far = |a: Rgb, b: Rgb| {
            let apart = |a: f32, b: f32| (a - b).abs();
            let ([ar, ag, ab], [br, bg, bb]) = (a, b);
            apart(ar, br).max(apart(ag, bg)).max(apart(ab, bb)) * 255.0
        };
        let day = DayLight {
            night: 1.0,
            look: NightLook {
                level: 0.12 * (0.86 - 0.12 * 0.45),
                style: 0.85,
                moon: 0.4,
                fill: 0.8,
            },
            ..at(23.0, true)
        };
        let [[r, g, b, keep], ..] = day.paint();
        assert!((0.285..0.45).contains(&keep), "{keep}");
        let k = [r, g, b];
        let finish = |c: Rgb| {
            let lum = luma(c);
            mul(lerp3([lum; 3], c, keep), k)
        };
        let (mut before, mut after) = (0.0, 0.0);
        let surfaces: [Rgb; 6] = [
            // A leaf, a dark one, red cloth, blue cloth, skin, gold.
            [0.25, 0.42, 0.14],
            [0.10, 0.17, 0.06],
            [0.55, 0.12, 0.10],
            [0.15, 0.22, 0.50],
            [0.72, 0.52, 0.40],
            [0.62, 0.48, 0.16],
        ];
        for c in surfaces {
            let want = day.look.of(c, 0.0);
            let off = far(finish(c), want);
            assert!(off < 14.0, "{c:?}: {off}");
            before += far(mul(c, k), want);
            after += off;
        }
        assert!(3.0 * after < before, "{after} of {before}");
        let grey = finish([CARD; 3]);
        assert!(far(grey, day.look.of([CARD; 3], 0.0)) < 0.1, "{grey:?}");
    }

    /// By a clear noon a surface keeps its colour and the day paints; at
    /// night the night does, and the card facing the moon is as bright as
    /// `paint` says white can be.
    ///
    /// Fails when `paint` swaps the day and the night, leaves out the moon or
    /// the night's share of it, or gives `self` for `by_day`.
    #[test]
    fn the_paint_follows_the_hour() {
        let clear = DayLight {
            cover: 0.0,
            ..at(13.0, true)
        };
        let [
            [r, g, b, keep],
            [day, warmth, night, strength],
            [wr, wg, wb, _],
        ] = clear.paint();
        for v in [r, g, b, keep, day, wr, wg, wb] {
            assert!((v - 1.0).abs() < 0.01, "{:?}", clear.paint());
        }
        assert!(warmth < 0.01 && night < 0.01 && strength > 0.5);
        let clouded = DayLight {
            cover: 1.0,
            ..clear
        };
        let [[_, _, _, grey], [_, _, _, weak], _] = clouded.paint();
        assert!(grey < 0.8 && weak < strength, "{grey} {weak}");
        // The night knows what the day would keep under its clouds.
        for (cover, by_day) in [(0.0, keep), (1.0, grey)] {
            let dark = DayLight {
                cover,
                ..at(23.0, true)
            };
            let [[_, _, _, kept], _, [_, _, _, noon]] = dark.paint();
            assert!((noon - by_day).abs() < 0.01, "{noon} for {by_day}");
            assert!(kept < 0.7 * noon, "{kept} of {noon}");
        }
        let [_, [day, _, night, _], _] = at(23.0, true).paint();
        assert!(day < 0.01 && night > 0.9, "{day} {night}");

        // The card under the moon, over the card away from it.
        for night in [1.0, 0.6] {
            let moonlit = DayLight {
                night,
                ..at(23.0, true)
            };
            let [[r, g, b, _], _, [wr, wg, wb, _]] = moonlit.paint();
            let [mr, mg, mb] = moonlit.moonlit;
            assert!(mg > 0.01 && mb > mg, "no moon: {mg} {mb}");
            for (white, light, moon) in [(wr, r, mr), (wg, g, mg), (wb, b, mb)] {
                let want = (light + night * moon) / light;
                assert!((white - want).abs() < 1e-5, "{white} for {want}");
            }
        }
    }

    /// Fails when only the direction is compared.
    #[test]
    fn a_light_moves_only_when_it_shows() {
        let noon = at(13.0, true);
        assert!(!noon.moved(&noon));
        assert!(!noon.moved(&at(13.0002, true)), "under a second");
        assert!(noon.moved(&at(13.5, true)), "half an hour");
        assert!(noon.moved(&at(13.0, false)), "the map's own sun");
        assert!(at(18.0, false).moved(&at(18.2, false)), "the colour alone");
    }

    /// Fails when `sun_goes_on` goes by the dot product, or by a step ten times
    /// as wide.
    #[test]
    fn the_shadows_take_steps_too_small_to_see() {
        let turned = |angle: f32| [angle.sin(), 0.0, angle.cos()];
        for from in [0.1_f32, 0.8, 1.4] {
            let goes_on = |step: f32| sun_goes_on(turned(from), turned(from + step));
            assert!(!goes_on(0.0) && !goes_on(0.8 * SHADOW_STEP), "{from}");
            assert!(goes_on(1.2 * SHADOW_STEP), "{from}");
        }
    }

    /// Fails when there is a tint without one given, or the tint's red is on
    /// the blue.
    #[test]
    fn the_shade_takes_the_tint_and_the_sun_does_not() {
        assert_eq!(shade(MAP, None), MAP);
        let tinted = shade(MAP, Some([0.76, 0.86, 1.0]));
        assert_eq!(
            MapTerrainLight {
                ambient_bgr: MAP.ambient_bgr,
                ambient_intensity: MAP.ambient_intensity,
                ..tinted
            },
            MAP
        );
        let want = mul(ambient(&MAP), [0.76, 0.86, 1.0]);
        for (got, want) in ambient(&tinted).into_iter().zip(want) {
            assert!((got - want).abs() < 1.0 / 255.0, "{tinted:?}");
        }
    }

    /// Fails when every colour's largest byte is written as 255.
    #[test]
    fn a_light_keeps_its_level_and_its_steps() {
        let (bytes, level) = encode(decode(MAP.ambient_bgr, 0.7), MAP.ambient_bgr);
        assert_eq!(bytes, MAP.ambient_bgr);
        assert!((level - 0.7).abs() < 1e-4, "{level}");
        let (bytes, _) = encode([0.001, 0.002, 0.003], [9, 9, 9]);
        assert_eq!(bytes, [64, 43, 21]);
    }
}
