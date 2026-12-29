//! Shared wind: **one wind per frame**
//! for cloth, foliage, the weather's particles, the fog and the cloud sheet,
//! composed from the client's map wind and the showing condition's.
//!
//! Renderer-neutral and pure: [`WindClock::step`] gives this frame's
//! [`SharedWind`], or `None` while the frame is [`WeatherFrame::CLEAR`]
//! (weather off, a sheltered map, the pregame). **Every consumer branches on
//! that `None` and keeps today's code path**, so weather off stays byte
//! identical by the branch, not by arithmetic.
//!
//! | term | weather on (cross-fade `i`) |
//! |---|---|
//! | heading | the short arc from the map's azimuth to the condition's heading, by `i` |
//! | strength | `mix(s_map, max(s_map, s_condition), i)`, `s_map = force / FORCE_FULL`: weather only strengthens |
//! | gust | `Σ a sin(2πt/P)` over [`GUSTS`], map-wide |
//! | travel | its integral, `t + Σ a·P/2π·(1 − cos 2πt/P)`: scrolls never jump |
//! | front | a band of stronger wind moving downwind (`untuned`) |
//!
//! The client has no weather and no shared wind: everything here is
//! **OURS** except the inputs (the map's `WindRecord`, `crate::map_content::wind`).
//! The gusts are the froxel fog's gusts; the fog runs on `travel`.
//! `gust` and `travel` are computed in f64 from the unwrapped clock and
//! `travel` wraps at [`TRAVEL_WRAP`], so they are **not** bit-identical to
//! the fog's f32 expression on its `seconds`.
//!
//! Eden-original; no reference project has a shared wind.

use super::WeatherFrame;
use crate::lerp::lerp3;
use crate::map_content::wind::MapWind;

/// The map force that counts as full strength (`s_map = 1`): the windiest
/// authored map. The survey (`weather::survey::wind_survey`, retail
/// archive): 370 maps, every one with a map-wide record;
/// force 0 on 130, median 78.1, p90 308.6, p99 761.7, max 800.8. So a
/// Sandstorm (`s` 1) blows as hard as the windiest map, and the median map
/// sits at `s` ≈ 0.1.
pub const FORCE_FULL: f32 = 800.0;
/// The largest force a map can author, and so the most the client ever hands
/// its cloth solver: the record's byte 3 at 255 × `1000/256`
/// (`eden_assets::map::sky::WindRecord::force`, "the range is `[0, 996.09]`"). The shared cloth
/// force is clamped to it: `s · FORCE_FULL · (1 + g + front)` reaches ~1520.
pub const FORCE_AUTHORED_MAX: f32 = 255.0 * 1000.0 / 256.0;
/// The gusts: `(amount, period seconds)`, the speed swinging by
/// `amount` around 1 (the fog's `fog::volume::GUSTS`, unchanged).
pub const GUSTS: [(f32, f32); 2] = [(0.25, 7.0), (0.15, 17.0)];
/// The gust front's wavelength, world units (`untuned`, OURS).
pub const FRONT_WAVELENGTH: f32 = 4000.0;
/// Its speed downwind at strength 0, units/s (`untuned`, OURS).
pub const FRONT_SPEED_CALM: f32 = 400.0;
/// Its extra speed at strength 1 (`untuned`, OURS).
pub const FRONT_SPEED_PER_STRENGTH: f32 = 800.0;
/// Its peak gust at strength 1 (`untuned`, OURS).
pub const FRONT_AMPLITUDE: f32 = 0.5;
/// The foliage sway amplitude's growth at strength 1, no gust (`untuned`,
/// OURS): `× (1 + SWAY_GROWTH · s · (1 + g))` at full cross-fade.
pub const SWAY_GROWTH: f32 = 1.0;
/// The sway rate in a calm, rad/s (Eden's constant today, `SWAY_SPEED`).
pub const SWAY_RATE_CALM: f32 = 1.0;
/// The sway rate's growth at strength 1, rad/s (`untuned`, OURS).
pub const SWAY_RATE_PER_STRENGTH: f32 = 2.0;

/// The client's map wind, what the shared wind starts from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClientWind {
    /// The authored azimuth, radians; `None`: the map has no wind.
    pub azimuth: Option<f32>,
    /// The authored force (`0..=996.09`).
    pub force: f32,
}

impl ClientWind {
    /// `wind`'s record.
    #[must_use]
    pub fn of(wind: &MapWind) -> Self {
        Self {
            azimuth: wind.azimuth(),
            force: wind.force_magnitude(),
        }
    }
}

/// This frame's shared wind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SharedWind {
    /// `i`, the cross-fade 0..=1: how much the weather's wind replaces the
    /// client's.
    pub weather: f32,
    /// The heading, unit, world xy (`(cos, sin)` of the heading from +x).
    pub dir: [f32; 2],
    /// `s`, 0..=1.
    pub strength: f32,
    /// `g(t)`, the map-wide gust, about −0.4..=0.4.
    pub gust: f32,
    /// `∫(1 + g) dt`, seconds.
    pub travel: f32,
    /// The gust front: phase 0..1, `1/λ`, amplitude (`FRONT_AMPLITUDE · s`).
    pub front: [f32; 3],
}

/// The foliage sway's wind ([`SharedWind::sway`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwayWind {
    /// The phase rate, rad/s (1 in a calm, at `i = 0`).
    pub rate: f32,
    /// The amplitude's scale (1 at `i = 0`).
    pub amplitude_scale: f32,
}

impl SharedWind {
    /// The gust at world `p` (xy): the map-wide gust plus the front's.
    #[must_use]
    pub fn gust_at(&self, p: [f32; 2]) -> f32 {
        let [phase, inv_wavelength, amplitude] = self.front;
        let along = (p[0] * self.dir[0] + p[1] * self.dir[1]) * inv_wavelength;
        let wave = (std::f32::consts::TAU * (along - phase)).sin().max(0.0);
        self.gust + amplitude * wave.powi(4)
    }

    /// The cloth force at `at` from the client's `client` (`MapWind::advance`
    /// this frame): `client` itself at `i = 0` (the branch, bit for bit);
    /// toward `dir · s · FORCE_FULL · (1 + gust_at)`, at most
    /// [`FORCE_AUTHORED_MAX`], as `i` rises.
    #[must_use]
    pub fn cloth_force(&self, client: [f32; 3], at: [f32; 2]) -> [f32; 3] {
        if self.weather <= 0.0 {
            return client;
        }
        // Clamped to what a map can author; the lerp below then stays within
        // it too (both ends are).
        let magnitude =
            (self.strength * FORCE_FULL * (1.0 + self.gust_at(at))).clamp(0.0, FORCE_AUTHORED_MAX);
        let weather = [self.dir[0] * magnitude, self.dir[1] * magnitude, 0.0];
        let i = self.weather.min(1.0);
        lerp3(client, weather, i)
    }

    /// The foliage sway: amplitude and phase rate rise with strength and
    /// gust, faded in by `i`.
    #[must_use]
    pub fn sway(&self) -> SwayWind {
        let i = self.weather.clamp(0.0, 1.0);
        let blow = self.strength * (1.0 + self.gust);
        let windy = SWAY_RATE_CALM + SWAY_RATE_PER_STRENGTH * blow;
        SwayWind {
            rate: SWAY_RATE_CALM + (windy - SWAY_RATE_CALM) * i,
            amplitude_scale: 1.0 + SWAY_GROWTH * blow * i,
        }
    }

    /// The overhead cloud sheet's scroll direction: the client's (`MapWind::
    /// direction`) at `i = 0`, lerped toward `dir` (not renormalised: no wind
    /// eases in from still).
    #[must_use]
    pub fn sheet_dir(&self, client: [f32; 3]) -> [f32; 3] {
        if self.weather <= 0.0 {
            return client;
        }
        let i = self.weather.min(1.0);
        let weather = [self.dir[0], self.dir[1], 0.0];
        lerp3(client, weather, i)
    }

    /// The distance a scroll at `speed` has drifted along the wind.
    #[must_use]
    pub fn drift(&self, speed: f32) -> [f32; 2] {
        self.dir.map(|d| d * speed * self.travel)
    }
}

/// The shared wind's clock: time (unwrapped, f64) and the front's phase.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindClock {
    /// Seconds.
    pub time: f64,
    /// The front's phase, 0..1.
    front: f64,
}

impl WindClock {
    /// A clock at `time` seconds, the front where it would be after `time`
    /// seconds at a steady `strength` (a held `EDEN_WEATHER_T` sequence
    /// sees the front move between its frames).
    #[must_use]
    pub fn at(time: f64, strength: f32) -> Self {
        let speed =
            f64::from(FRONT_SPEED_CALM + FRONT_SPEED_PER_STRENGTH * strength.clamp(0.0, 1.0));
        Self {
            time,
            front: (time.max(0.0) * speed / f64::from(FRONT_WAVELENGTH)).fract(),
        }
    }

    /// `dt` seconds on; this frame's wind from `frame` and the map's
    /// `client`. `None` while `frame` shows no condition: nothing computed.
    pub fn step(
        &mut self,
        dt: f32,
        frame: &WeatherFrame,
        client: ClientWind,
    ) -> Option<SharedWind> {
        let dt = f64::from(dt.max(0.0));
        self.time += dt;
        frame.condition?;
        // Both conditions' share through a switch (1), as the
        // frame's wind strength is both conditions'.
        let i = frame.presence().clamp(0.0, 1.0);
        let strength = strength(client.force, frame.wind.strength, i);
        let speed = f64::from(FRONT_SPEED_CALM + FRONT_SPEED_PER_STRENGTH * strength);
        self.front = (self.front + dt * speed / f64::from(FRONT_WAVELENGTH)).fract();
        let heading = heading(client.azimuth, frame.wind.heading_degrees.to_radians(), i);
        let (sin, cos) = heading.sin_cos();
        #[allow(clippy::cast_possible_truncation, reason = "a phase in 0..1")]
        let phase = self.front as f32;
        Some(SharedWind {
            weather: i,
            dir: [cos, sin],
            strength,
            gust: gust(self.time),
            travel: travel(self.time),
            front: [phase, FRONT_WAVELENGTH.recip(), FRONT_AMPLITUDE * strength],
        })
    }
}

/// `mix(s_map, max(s_map, s_condition), i)`; `faded` is the frame's
/// strength (`s_condition · i`).
#[must_use]
pub fn strength(force: f32, faded: f32, i: f32) -> f32 {
    let map = (force / FORCE_FULL).clamp(0.0, 1.0);
    if i <= 0.0 {
        return map;
    }
    let condition = (faded / i).clamp(0.0, 1.0);
    map + (map.max(condition) - map) * i
}

/// The heading, radians: the short arc from `azimuth` to `condition` by
/// `i`; the condition's alone on a map with no wind.
#[must_use]
pub fn heading(azimuth: Option<f32>, condition: f32, i: f32) -> f32 {
    let Some(from) = azimuth else {
        return condition;
    };
    let tau = std::f32::consts::TAU;
    let delta = (condition - from + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI;
    from + delta * i
}

/// [`travel`] wraps every this many seconds: a whole number of the gusts'
/// common period (7 × 17 = 119 s), about the hour the weather's own
/// `seconds` wraps at today (`map_weather.rs`). The wrap is the one jump a
/// scroll sees; between wraps the f32 travel keeps a step error under 3 % of
/// a 60 Hz frame.
pub const TRAVEL_WRAP: f64 = 119.0 * 30.0;

/// `g(t)`, computed in f64 (an f32 time quantises the gust past hours).
#[must_use]
#[allow(clippy::cast_possible_truncation, reason = "a gust about ±0.4")]
pub fn gust(t: f64) -> f32 {
    let tau = std::f64::consts::TAU;
    GUSTS.iter().fold(0.0_f64, |g, &(amount, period)| {
        g + f64::from(amount) * (tau * t / f64::from(period)).sin()
    }) as f32
}

/// `∫(1 + g) dt` from the last [`TRAVEL_WRAP`] to `t`, in f64, cast at
/// the end. The gusts' terms are periodic in the wrap, so the integral from
/// the wrap is the closed form at `t mod wrap`. **Not** bit-identical to
/// `fog::volume::drift`'s f32 expression.
#[must_use]
#[allow(clippy::cast_possible_truncation, reason = "seconds below the wrap")]
pub fn travel(t: f64) -> f32 {
    let tau = std::f64::consts::TAU;
    let t = t.rem_euclid(TRAVEL_WRAP);
    GUSTS.iter().fold(t, |s, &(amount, period)| {
        let (a, p) = (f64::from(amount), f64::from(period));
        s + a * p / tau * (1.0 - (tau * t / p).cos())
    }) as f32
}
