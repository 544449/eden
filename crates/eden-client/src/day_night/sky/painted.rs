//! The sky that replaces the map's own ([`DaySettings::replace_sky`]): the
//! constants its shader draws with, and the same sky in one direction
//! ([`PaintedSky::colour`]) for the fog, which must end in the colour the sky
//! begins with.
//!
//! Source: GWToolbox++ `Windows/GwForever/SceneRenderer.cpp`
//! (`BuildSkyConstants`) and `Shaders/sky.hlsli` (`main`) (MIT).

use super::{Rgb, bands, light_colour, lit, pack};
use crate::day_night::climate::{air_palette, climate, rgb, sky_palette};
use crate::day_night::settings::DaySettings;
use crate::day_night::smoothstep;
use crate::day_night::state::DayState;
use crate::lerp::{lerp, lerp3};

/// The painted sky of one moment: the shader's constants, by name.
///
/// Four of a kind are a colour and how much of it, unless they say otherwise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintedSky {
    /// Toward the light, Z up; 0 while it is under the horizon.
    light: [f32; 4],
    /// Dawn, day, dusk, night.
    phase: [f32; 4],
    horizon: [f32; 4],
    pearl: [f32; 4],
    /// Its share is the strength of the style.
    zenith: [f32; 4],
    local_rim: [f32; 4],
    lamp: [f32; 4],
    /// The sun or the moon, and how much of it the clouds let through.
    source: [f32; 4],
    /// Added between the horizon and the zenith.
    belt: [f32; 4],
    air_day: [f32; 4],
    air_night: [f32; 4],
    region_rim: [f32; 4],
    /// The region's share, how much the light's direction counts.
    options: [f32; 4],
    /// The moonlight; the shader has it with the stars
    /// ([`super::star_terms`]).
    moon: f32,
}

/// The colour of four.
const fn colour_of([r, g, b, _]: [f32; 4]) -> Rgb {
    [r, g, b]
}

/// `a` with `b`'s share of `b`.
fn over(a: Rgb, b: [f32; 4]) -> Rgb {
    let [_, _, _, share] = b;
    lerp3(a, colour_of(b), share)
}

/// `a + b * scale`.
fn add([ar, ag, ab]: Rgb, [br, bg, bb]: Rgb, scale: f32) -> Rgb {
    [ar + br * scale, ag + bg * scale, ab + bb * scale]
}

impl PaintedSky {
    /// The sky of `state`, on a map with a day.
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "one list of constants, in the source's order"
    )]
    pub fn new(settings: &DaySettings, state: &DayState) -> Self {
        let climate = climate(state.profile, state.map_id);
        let palette = sky_palette(state.profile, state.map_id);
        let air = air_palette(climate.air);
        let warmth = (state.dawn + state.dusk).clamp(0.0, 1.0);
        let twilight = warmth * (1.0 - state.night);
        let night = state.night;
        let region = state.sky_style;
        let overcast = state.cloud_cover;
        let style = settings.style_strength;
        let ambience = if settings.haze {
            settings.ambience
        } else {
            0.0
        };
        let air_amount = (ambience * (0.37 + 0.20 * warmth + 0.19 * night)).clamp(0.0, 1.0);

        let [horizon, pearl, _] = bands(settings.night_light, state);
        let (daylight, sunset) = (rgb(palette.daylight), rgb(palette.sunset));
        let night_rim = rgb(palette.night_rim);
        let [base_r, base_g, base_b] = rgb(palette.cloud_base);
        let zenith = lerp3([0.21, 0.46, 0.74], climate.zenith, state.climate_mix);
        let zenith = lerp3(zenith, [0.23, 0.18, 0.39], warmth);
        let low_sun = [
            base_r * 0.61 + 0.012,
            base_g * 0.39 + 0.012,
            base_b * 0.66 + 0.056,
        ];
        let zenith = lerp3(zenith, low_sun, region * warmth * 0.79);
        let nocturne = lerp3([0.008, 0.015, 0.048], rgb(palette.nocturne), region);
        let zenith = lerp3(zenith, nocturne, night);
        let day_belt = state.day * (1.0 - warmth);
        let directional = 1.0 - smoothstep(0.0, 0.10, style) * (1.0 - state.light_visibility);

        let [light, phase] = lit(state);
        let shines = |light| {
            if settings.sun_and_moon {
                light
            } else {
                [0.0; 4]
            }
        };
        Self {
            light,
            phase,
            horizon: pack(horizon, air_amount * (1.0 - 0.48 * overcast)),
            pearl: pack(pearl, style * 0.54 * (1.0 - 0.57 * overcast)),
            zenith: pack(zenith, style * (1.0 - 0.64 * overcast)),
            local_rim: pack(
                lerp3(lerp3(daylight, sunset, warmth), night_rim, night),
                region * (0.84 - 0.38 * overcast),
            ),
            lamp: pack(
                lerp3(sunset, night_rim, night),
                0.35 + 0.30 * twilight + 0.44 * night,
            ),
            source: shines(light_colour(state)),
            belt: [
                -0.085 * day_belt - 0.014 * night,
                0.087 * day_belt + 0.028 * night,
                0.081 * day_belt + 0.088 * night,
                0.0,
            ],
            air_day: pack(air.day, 0.0),
            air_night: pack(air.night, 0.0),
            region_rim: pack(night_rim, palette.low_glow),
            options: [region, directional, 0.0, 0.0],
            moon: if settings.sun_and_moon {
                state.moon_gain
            } else {
                0.0
            },
        }
    }

    /// The constants in the order of the shader's block, but for those it has
    /// for either sky ([`super::DaySky`]).
    #[must_use]
    pub const fn constants(&self) -> [[f32; 4]; 10] {
        [
            self.horizon,
            self.pearl,
            self.zenith,
            self.local_rim,
            self.lamp,
            self.belt,
            self.air_day,
            self.air_night,
            self.region_rim,
            self.options,
        ]
    }

    /// The colour at the horizon, across from the light: where the fog on the
    /// ground ends.
    #[must_use]
    pub fn rim(&self) -> Rgb {
        self.colour(0.0, 0.0)
    }

    /// The sky away from the light, `elevation` radians up.
    #[must_use]
    pub fn behind(&self, elevation: f32) -> Rgb {
        let [x, y, up, _] = self.light;
        let (sin, cos) = elevation.sin_cos();
        self.colour(sin, up * sin - x.hypot(y) * cos)
    }

    /// The shader's sky at height `up` (the sine of the elevation), `toward`
    /// the light (the cosine of the angle to it), without the disc of the sun
    /// or the moon.
    #[must_use]
    pub fn colour(&self, up: f32, toward: f32) -> Rgb {
        let h = up.clamp(0.0, 1.0);
        let [dawn, _, dusk, night] = self.phase;
        let [region, directional, ..] = self.options;
        let [_, _, _, visible] = self.light;
        let [_, _, _, style] = self.zenith;
        let warmth = (dawn + dusk).clamp(0.0, 1.0);
        let twilight = warmth * (1.0 - night);
        let toward_light = toward.clamp(0.0, 1.0);

        let facing = (0.5 + 0.5 * toward * directional).clamp(0.0, 1.0);
        let dusk_air = lerp3([0.79, 0.48, 0.62], [1.0, 0.705, 0.45], facing);
        let air = lerp3(colour_of(self.air_day), dusk_air, warmth * 0.88);
        let air = lerp3(air, colour_of(self.air_night), night);
        let [r, g, b, share] = self.horizon;
        let horizon = lerp3([r, g, b], air, share);
        let horizon = over(over(horizon, self.pearl), self.local_rim);

        let gradient = lerp(smoothstep(0.015, 0.84, h), smoothstep(0.0, 0.54, h), night);
        let belt = 4.0 * gradient * (1.0 - gradient);
        let sky = lerp3(horizon, colour_of(self.zenith), gradient);
        let apricot = lerp3(
            [0.65, 0.255, 0.536],
            [1.0, 0.476, 0.32],
            toward_light * toward_light * visible,
        );
        let sky = lerp3(sky, apricot, style * twilight * belt * 0.54);
        let sky = add(sky, colour_of(self.belt), style * belt);
        let sky = add(sky, [0.061, -0.045, 0.077], style * gradient * twilight);
        let [_, _, _, low_glow] = self.region_rim;
        let [lamp_r, lamp_g, lamp_b, lamp] = self.lamp;
        let glow = region * low_glow * (-h * 7.5).exp2() * lamp;
        let [r, g, b] = sky;
        let room = |v: f32| 1.0 - v.clamp(0.0, 1.0);
        let lit = [lamp_r * room(r), lamp_g * room(g), lamp_b * room(b)];
        let sky = add(sky, lit, glow);

        // The light around the sun or the moon.
        let away = 1.0 - toward_light;
        let halo = (-away * 44.0).exp2() * 0.17 + (-away * 620.0).exp2() * 0.32;
        let moonlit = self.moon * (0.10 * (-away * 115.0).exp2() + 0.14 * (-away * 1300.0).exp2());
        let sky = add(sky, [0.56, 0.74, 1.0], moonlit);
        let [_, _, _, beam] = self.source;
        let shine = halo * (1.0 - 0.5 * night) * (0.37 + 0.63 * beam) * visible;
        add(sky, colour_of(self.source), shine).map(|v| v.clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::super::own_time;
    use super::*;
    use crate::day_night::clock::{CloudTravel, Moment, set_clock};
    use crate::day_night::settings::ClockMode;
    use crate::day_night::state::evaluate;

    fn at(hour: f32, change: fn(&mut DaySettings)) -> PaintedSky {
        let mut settings = DaySettings {
            replace_sky: true,
            ..DaySettings::default()
        };
        set_clock(&mut settings, ClockMode::Fixed, hour, 0.0);
        change(&mut settings);
        let now = Moment {
            utc_seconds: 900_000.0,
            ..Moment::default()
        };
        let mut travel = CloudTravel::default();
        let state = evaluate(&settings, 638, now, &mut travel, None);
        PaintedSky::new(&settings, &state)
    }

    /// Blue at noon and deeper overhead, warm toward a setting sun, dark and
    /// blue at night.
    ///
    /// Fails when `night` is left out of the zenith and the horizon.
    #[test]
    fn the_sky_follows_the_hour() {
        let up = std::f32::consts::FRAC_PI_2;
        let noon = at(13.0, |_| ());
        let ([zr, _, zb], [hr, _, hb]) = (noon.behind(up), noon.rim());
        assert!(zb > zr + 0.2 && hr > zr + 0.1 && hb > 0.6);
        let dusk = at(19.0, |_| ());
        let [r, _, b] = dusk.colour(0.05, 0.99);
        assert!(r > b + 0.1, "toward the sun: {r} {b}");
        let night = at(23.0, |_| ());
        for [r, _, b] in [night.rim(), night.behind(up)] {
            assert!(r < 0.2 && b < 0.45 && b > r, "{r} {b}");
        }
    }

    /// Its region's colours come with "Regional sky colours", and no light is
    /// around a sun that is not drawn.
    ///
    /// Fails with `region` out of the horizon, or `shines` always.
    #[test]
    fn its_settings_change_it() {
        let far = |a: Rgb, b: Rgb| a.iter().zip(b).any(|(a, b)| (a - b).abs() > 0.02);
        let (full, plain) = (at(13.0, |_| ()), at(13.0, |s| s.sky_style = 0.0));
        assert!(far(full.rim(), plain.rim()), "{full:?} {plain:?}");
        for hour in [13.0, 23.0] {
            let (with, without) = (at(hour, |_| ()), at(hour, |s| s.sun_and_moon = false));
            assert!(far(with.colour(0.5, 1.0), without.colour(0.5, 1.0)));
            assert_eq!(with.constants(), without.constants(), "only the light");
        }
        let replaced = DaySettings {
            replace_sky: true,
            ..DaySettings::default()
        };
        assert_eq!(own_time(&replaced), replaced, "its clouds have the hour");
    }
}
