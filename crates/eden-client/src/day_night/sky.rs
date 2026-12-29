//! What the hour makes of the map's own sky, and the sun, the moon and the
//! clouds drawn on it.
//!
//! The map's sky shows the map's own time. It is multiplied by how a sky of
//! this hour differs from one of that time ([`DaySky::tint`]), in three bands
//! from the horizon to the zenith. The clouds are lit at the map's own time
//! and take the same tint, so both stay alike. The green a blue tint makes of a
//! yellow sky is taken out, which the source leaves.
//!
//! Or a sky of the region's colours takes the place of the map's
//! ([`painted`]), under the same sun, moon and clouds, all of the hour.
//!
//! Source: GWToolbox++ `Windows/GwForever/SceneRenderer.cpp` (`SkyColours`,
//! `BuildSkyConstants`, `BuildFinishConstants`) and `Shaders/finish_ps.hlsl`
//! (MIT).

mod painted;
pub use painted::PaintedSky;

use super::settings::DaySettings;
use super::smoothstep;
use super::state::DayState;
use crate::lerp::{lerp, lerp3};

/// Red, green, blue.
type Rgb = [f32; 3];

/// The most a band brightens a channel.
const BRIGHTEST: f32 = 2.0;

/// The colours of a plain sky: at the horizon, over it, overhead.
fn bands(night_light: f32, state: &DayState) -> [Rgb; 3] {
    let warmth = (state.dawn + state.dusk).clamp(0.0, 1.0);
    let night = |colour: Rgb, level: f32| colour.map(|v| v * level);
    let horizon = lerp3([0.77, 0.85, 0.92], [1.0, 0.64, 0.48], warmth);
    let horizon = lerp3(horizon, [0.74, 0.78, 0.85], state.cloud_cover * 0.74);
    let middle = lerp3([0.625, 0.842, 0.965], [0.988, 0.648, 0.55], warmth);
    let zenith = lerp3([0.21, 0.46, 0.74], [0.23, 0.18, 0.39], warmth);
    [
        lerp3(
            horizon,
            night([0.066, 0.099, 0.174], 0.57 + 0.69 * night_light),
            state.night,
        ),
        lerp3(
            middle,
            night([0.049, 0.149, 0.293], 0.85 + 0.39 * night_light),
            state.night,
        ),
        lerp3(zenith, [0.008, 0.015, 0.048], state.night),
    ]
}

/// The settings at which [`super::state::evaluate`] gives the map's own time,
/// which the map's sky shows and the clouds are lit at; under a sky that
/// replaces the map's they are lit by the hour.
#[must_use]
pub fn own_time(settings: &DaySettings) -> DaySettings {
    if settings.replace_sky {
        return *settings;
    }
    DaySettings {
        change_time: false,
        place_sun: false,
        sun_and_moon: true,
        ..*settings
    }
}

/// The sky of one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each says of one part of the map's sky whether it shows"
)]
pub struct DaySky {
    /// How many times as bright the map's own sky is, by channel: at the
    /// horizon, over it, overhead.
    tint: [Rgb; 3],
    /// Toward the light, Z up; 0 while it is under the horizon.
    pub light: [f32; 4],
    /// Dawn, day, dusk, night.
    pub phase: [f32; 4],
    /// The sun's or the moon's colour, and how much of it the clouds let
    /// through.
    pub source: [f32; 4],
    /// [`Self::light`] and [`Self::phase`] at the map's own time, for the
    /// clouds.
    pub cloud_light: [f32; 4],
    /// See [`Self::cloud_light`].
    pub cloud_phase: [f32; 4],
    /// The colour far clouds take on; 1 while a sun and a moon are drawn.
    pub horizon: [f32; 4],
    /// Clouds are drawn, in the place of the map's.
    pub clouds: bool,
    /// The map's own clouds show where none are drawn.
    pub map_clouds: bool,
    /// The branches across the map's sky show.
    pub map_canopy: bool,
    /// The map's own sun shows: it stays where the map set it, so not at
    /// night, nor beside the hour's sun and moon.
    pub map_sun: bool,
    /// Drawn in the place of the map's whole sky; the tint is 1 then.
    pub painted: Option<PaintedSky>,
}

/// What the fog on the ground ends in, at the sky's horizon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rim {
    /// The map's haze, that many times as bright.
    Tint([f32; 3]),
    /// The painted sky's colour there, whatever the map's haze is.
    Colour([f32; 3]),
}

impl Rim {
    /// The colour, where the map's haze is `haze`.
    #[must_use]
    pub fn over(self, haze: [f32; 3]) -> [f32; 3] {
        match self {
            Self::Tint(tint) => tinted(haze, tint),
            Self::Colour(colour) => colour,
        }
    }

    /// Whether `now` differs by more than `least` in a channel, or in kind.
    #[must_use]
    pub fn moved(self, now: Self, least: f32) -> bool {
        let far = |a: Rgb, b: Rgb| a.iter().zip(b).any(|(a, b)| (a - b).abs() > least);
        match (self, now) {
            (Self::Tint(a), Self::Tint(b)) | (Self::Colour(a), Self::Colour(b)) => far(a, b),
            _ => true,
        }
    }
}

/// How much green a colour has over two thirds of the way from its red to its
/// blue, or over its red where that is stronger.
fn green([r, g, b]: Rgb) -> f32 {
    (g - r.max(lerp(r, b, 2.0 / 3.0))).max(0.0)
}

/// `colour`, `tint` times as bright, as `day_tinted.glsl` has it: without the
/// green the tint adds, at the same brightness.
///
/// The source leaves the green. Its clock starts at the map's own time, which
/// has no tint; Eden's runs.
fn tinted([r, g, b]: Rgb, [tr, tg, tb]: Rgb) -> Rgb {
    let bright = |[r, g, b]: Rgb| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let full = [r * tr, g * tg, b * tb];
    let over = (green(full) - green([r, g, b]) * tg).max(0.0);
    let [r, g, b] = full;
    let less = [r, g - over, b];
    let level = if over > 0.0 {
        bright(full) / bright(less).max(1e-6)
    } else {
        1.0
    };
    less.map(|v| (v * level).min(1.0))
}

/// `colour` and `share`.
const fn pack([r, g, b]: Rgb, share: f32) -> [f32; 4] {
    [r, g, b, share]
}

/// Where the light of `state` is, and its phases.
const fn lit(state: &DayState) -> [[f32; 4]; 2] {
    [
        pack(state.light_direction, state.light_visibility),
        [state.dawn, state.day, state.dusk, state.night],
    ]
}

/// The sun's or the moon's colour, and how much of it the clouds let through.
fn light_colour(state: &DayState) -> [f32; 4] {
    let warmth = (state.dawn + state.dusk).clamp(0.0, 1.0);
    let sun = lerp3([1.0, 0.96, 0.78], [1.0, 0.55, 0.24], warmth);
    pack(
        lerp3(sun, [0.73, 0.85, 1.0], state.night),
        1.0 - state.moon_envelope * (1.0 - state.moon_transmission),
    )
}

impl DaySky {
    /// The sky of `now`, over the map's own sky, which shows `own`
    /// ([`own_time`]); `None` on a map without a day.
    #[must_use]
    pub fn new(settings: &DaySettings, now: &DayState, own: &DayState) -> Option<Self> {
        if !now.profile.has_day() {
            return None;
        }
        let ([light, phase], [cloud_light, cloud_phase]) = (lit(now), lit(own));
        let (new, old) = (
            bands(settings.night_light, now),
            bands(settings.night_light, own),
        );
        let mut tint = [[1.0; 3]; 3];
        if now.cycle {
            for (tint, (new, old)) in tint.iter_mut().zip(new.into_iter().zip(old)) {
                for (tint, (new, old)) in tint.iter_mut().zip(new.into_iter().zip(old)) {
                    *tint = (new / old.max(0.001)).min(BRIGHTEST);
                }
            }
        }
        let [horizon, ..] = old;
        let shown = now.cycle && settings.sun_and_moon;
        let [.., night] = phase;
        Some(Self {
            tint,
            light,
            phase,
            source: light_colour(now),
            cloud_light,
            cloud_phase,
            horizon: pack(horizon, if shown { 1.0 } else { 0.0 }),
            clouds: now.cycle && settings.clouds,
            map_clouds: settings.map_clouds,
            map_canopy: settings.map_canopy,
            map_sun: !(shown || now.cycle && night > 0.0),
            painted: (settings.replace_sky).then(|| PaintedSky::new(settings, now)),
        })
    }

    /// The three bands of the tint.
    #[must_use]
    pub const fn tint(&self) -> [[f32; 3]; 3] {
        self.tint
    }

    /// The tint at height `up` (the sine of the elevation), as the sky's
    /// shaders have it.
    #[must_use]
    pub fn tint_at(&self, up: f32) -> Rgb {
        let [horizon, middle, zenith] = self.tint;
        let low = lerp3(horizon, middle, smoothstep(0.0, 0.35, up));
        lerp3(low, zenith, smoothstep(0.35, 0.8, up))
    }

    /// What the fog ends in.
    #[must_use]
    pub fn rim(&self) -> Rim {
        match &self.painted {
            Some(sky) => Rim::Colour(sky.rim()),
            None => Rim::Tint(self.tint_at(0.0)),
        }
    }

    /// What is seen `elevation` radians up, away from the light, where the
    /// map's sky has the colour `own`.
    #[must_use]
    pub fn mirrored(&self, elevation: f32, own: [f32; 3]) -> [f32; 3] {
        match &self.painted {
            Some(sky) => sky.behind(elevation),
            None => tinted(own, self.tint_at(elevation.sin())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day_night::clock::{CloudTravel, Moment, set_clock};
    use crate::day_night::settings::ClockMode;
    use crate::day_night::state::evaluate;

    const GADDS: u32 = 638;
    /// A sun 40 degrees up in the west.
    const SUN: [f32; 3] = [-0.766, 0.0, 0.643];

    fn at(hour: f32, map: u32, change: fn(&mut DaySettings)) -> Option<DaySky> {
        let mut settings = DaySettings::default();
        set_clock(&mut settings, ClockMode::Fixed, hour, 0.0);
        change(&mut settings);
        let now = Moment {
            utc_seconds: 900_000.0,
            local_hours: 0.0,
            map_sun: Some(SUN),
        };
        let mut travel = CloudTravel::default();
        let state = evaluate(&settings, map, now, &mut travel, None);
        let own = evaluate(&own_time(&settings), map, now, &mut travel, None);
        DaySky::new(&settings, &state, &own)
    }

    /// The map's sky is as it is at its own time, by the clock's mode or with
    /// the time not changed; dark at night, bluer overhead than at the
    /// horizon; redder at dusk; and no channel is ever more than doubled.
    ///
    /// Fails when the two states are swapped or the limit of 2 is dropped.
    #[test]
    fn the_maps_sky_follows_the_hour() {
        let own: [fn(&mut DaySettings); 3] = [
            |s| s.clock_mode = ClockMode::Map,
            |s| s.change_time = false,
            |s| (s.change_time, s.clouds, s.sun_and_moon) = (false, false, false),
        ];
        for change in own {
            let sky = at(23.0, GADDS, change).expect("a sky");
            for v in sky.tint.as_flattened() {
                assert!((v - 1.0).abs() < 1e-6, "{sky:?}");
            }
        }
        let night = at(23.0, GADDS, |_| ()).expect("a sky");
        for v in night.tint.as_flattened() {
            assert!(*v < 0.4, "{night:?}");
        }
        let ([hr, _, hb], [_, _, zb]) = (night.tint_at(0.0), night.tint_at(1.0));
        assert!(hb > hr && zb < hb, "{night:?}");
        let ([dr, _, db], [nr, _, nb]) = (
            at(19.2, GADDS, |_| ()).expect("a sky").tint_at(0.0),
            at(13.0, GADDS, |_| ()).expect("a sky").tint_at(0.0),
        );
        assert!(dr / db > 1.3 * nr / nb, "{dr} {db}, {nr} {nb}");
        for hour in 0..48_u8 {
            let sky = at(f32::from(hour) / 2.0, GADDS, |_| ()).expect("a sky");
            assert!(sky.tint.as_flattened().iter().all(|&v| v <= 2.0));
        }
        assert!(at(13.0, 0, |_| ()).is_none(), "a map without a day");
    }

    /// **The map's own sun is not in the night's sky**, nor beside the hour's
    /// sun and moon; by day without those, and where the map keeps its own
    /// time, it is there.
    ///
    /// Fails when `map_sun` is always true, or without the night, or without
    /// `cycle`.
    #[test]
    fn the_maps_sun_does_not_shine_at_night() {
        let shows = |hour, change: fn(&mut DaySettings)| at(hour, GADDS, change).map(|s| s.map_sun);
        assert_eq!(shows(13.0, |s| s.sun_and_moon = false), Some(true));
        assert_eq!(shows(23.0, |s| s.sun_and_moon = false), Some(false));
        assert_eq!(shows(13.0, |_| ()), Some(false));
        let own = |s: &mut DaySettings| {
            (s.change_time, s.clouds, s.sun_and_moon) = (false, false, false);
        };
        assert_eq!(shows(23.0, own), Some(true));
    }

    /// **A yellow sky at noon gets no green**, and is as bright as before; one
    /// that is green itself stays green; and with no tint, or where red leads,
    /// every colour is the plain product.
    ///
    /// Fails when `over` is always 0, or `green` of the map's own colour is not
    /// taken off it.
    #[test]
    fn the_tint_adds_no_green() {
        const NOON: Rgb = [0.72, 1.18, 1.4];
        let bright = |[r, g, b]: Rgb| 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let plain = |[r, g, b]: Rgb, [tr, tg, tb]: Rgb| [r * tr, g * tg, b * tb];
        let near = |a: Rgb, b: Rgb| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);

        let tan = [0.63, 0.55, 0.4];
        let (was, is) = (plain(tan, NOON), tinted(tan, NOON));
        assert!(green(was) > 0.1 && green(is) < 1e-6, "{was:?} {is:?}");
        assert!((bright(was) - bright(is)).abs() < 1e-6);
        let [r, g, b] = is;
        assert!(r < g && g < b, "a hazy blue: {is:?}");

        let swamp = [0.2, 0.45, 0.25];
        assert!(near(tinted(swamp, NOON), plain(swamp, NOON)));
        for colour in [tan, swamp, [0.2, 0.4, 0.7], [0.0; 3]] {
            assert!(near(tinted(colour, [1.0; 3]), colour), "{colour:?}");
        }
        let dusk = [1.4, 0.8, 0.6];
        assert!(near(tinted(tan, dusk), plain(tan, dusk)), "red leads");
    }

    /// The numbers of two bands, worked out by hand from the source's
    /// formula: 23:00 against 13:00, the clouds off.
    ///
    /// Fails when a constant of `bands` is changed.
    #[test]
    fn the_bands_are_gwtoolboxs() {
        let sky = |state: DayState| bands(0.12, &state);
        let [day, night, dusk] = [
            sky(DayState::default()),
            sky(DayState {
                day: 0.0,
                night: 1.0,
                ..DayState::default()
            }),
            sky(DayState {
                dusk: 1.0,
                cloud_cover: 0.5,
                ..DayState::default()
            }),
        ];
        for (got, want) in [
            (
                day,
                [
                    [0.77, 0.85, 0.92],
                    [0.625, 0.842, 0.965],
                    [0.21, 0.46, 0.74],
                ],
            ),
            (
                night,
                [
                    [0.043_084_8, 0.064_627_2, 0.113_587_2],
                    [0.043_943_2, 0.133_623_2, 0.262_762_4],
                    [0.008, 0.015, 0.048],
                ],
            ),
            (
                dusk,
                [
                    [0.903_8, 0.691_8, 0.616_9],
                    [0.988, 0.648, 0.55],
                    [0.23, 0.18, 0.39],
                ],
            ),
        ] {
            for (g, w) in got.as_flattened().iter().zip(want.as_flattened()) {
                assert!((g - w).abs() < 1e-6, "{got:?} {want:?}");
            }
        }
    }
}
