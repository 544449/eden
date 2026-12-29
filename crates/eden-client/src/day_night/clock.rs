//! The hour of the day, and how far the clouds have moved.
//!
//! Nothing here reads a clock: the caller hands the time in ([`Moment`]), so
//! a frozen world or a held picture freezes the day too.
//!
//! Source: GWToolbox++ `Windows/GwForever/Environment.cpp` (MIT): the clock
//! modes, `SetClock` and `AdvanceCloudTravel`.

use super::settings::{ClockMode, DaySettings};
use super::state::{CloudWeather, day_elevation};

/// The clouds move on a circle this long, so their pattern never jumps.
pub(super) const CLOUD_ORBIT: f32 = 3600.0;

/// A point in time, on the map that is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moment {
    /// Seconds since 1970, UTC.
    pub utc_seconds: f64,
    /// The local time of day in hours, `0..24`; only [`ClockMode::System`]
    /// reads it.
    pub local_hours: f64,
    /// Toward the map's own sun, Z up, length 1; `None` while it is not known.
    /// Only its own time reads it ([`DaySettings::own_time`]).
    pub map_sun: Option<[f32; 3]>,
}

/// How far the clouds have moved. One per game, kept across maps.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CloudTravel {
    /// The weather that drives them now.
    pub weather: CloudWeather,
    travelled: f64,
    previous: Option<f64>,
}

impl CloudTravel {
    /// Moves on to `utc_seconds` at `rate` and returns the way travelled.
    /// A step back, or one of five seconds and more, moves nothing.
    pub(super) fn advance(&mut self, utc_seconds: f64, rate: f32) -> f32 {
        let elapsed = utc_seconds - self.previous.unwrap_or(utc_seconds);
        self.previous = Some(utc_seconds);
        if elapsed > 0.0 && elapsed < 5.0 {
            self.travelled = (self.travelled + elapsed * f64::from(rate)) % f64::from(CLOUD_ORBIT);
        }
        narrow(self.travelled)
    }
}

/// The hour `settings` show at `moment`.
#[must_use]
pub fn current_hour(settings: &DaySettings, moment: Moment) -> f32 {
    if settings.own_time() {
        return map_hour(moment.map_sun);
    }
    match settings.clock_mode {
        ClockMode::Cycle => narrow(wrap_hours(cycle_hours(settings, moment.utc_seconds))),
        ClockMode::Fixed => settings.fixed_hour,
        ClockMode::System => narrow(moment.local_hours),
        ClockMode::Map => map_hour(moment.map_sun),
    }
}

/// The hour of the map's own time under `sun` ([`Moment::map_sun`]): between
/// 13:00, also for a higher sun and one that is not known, and 20:00.
#[must_use]
pub fn map_hour(sun: Option<[f32; 3]>) -> f32 {
    let Some([_, _, up]) = sun else {
        return 13.0;
    };
    let height = up.clamp(-1.0, 1.0).asin().to_degrees();
    let (mut high, mut low) = (0.5, 1.0);
    for _ in 0..24 {
        let middle = f32::midpoint(high, low);
        if day_elevation(middle) > height {
            high = middle;
        } else {
            low = middle;
        }
    }
    // From 20:00 on it would be the moon.
    (6.0 + 14.0 * high).min(19.99)
}

/// Switches to `mode` and sets both the fixed hour and the cycle to `hour`,
/// so the cycle runs on from there.
pub fn set_clock(settings: &mut DaySettings, mode: ClockMode, hour: f32, utc_seconds: f64) {
    settings.clock_mode = mode;
    settings.fixed_hour = hour.clamp(0.0, 23.99);
    settings.cycle_offset_hours = 0.0;
    let running = cycle_hours(settings, utc_seconds);
    settings.cycle_offset_hours = narrow(wrap_hours(f64::from(hour) - running));
}

/// The hours the cycle has run since 1970, its offset included; not wrapped.
pub(super) fn cycle_hours(settings: &DaySettings, utc_seconds: f64) -> f64 {
    utc_seconds * 24.0 / (60.0 * f64::from(settings.cycle_minutes.max(1.0)))
        + f64::from(settings.cycle_offset_hours)
}

/// `hours` within one day.
fn wrap_hours(hours: f64) -> f64 {
    hours - 24.0 * (hours / 24.0).floor()
}

/// An `f64` that is small by now, as an `f32`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "hours of a day, seconds of an hour or a cloud's way: an f32 is fine enough"
)]
pub(super) fn narrow(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wall-clock second of late 2026.
    const NOW: f64 = 1_798_000_000.0;

    fn hour(settings: &DaySettings, utc_seconds: f64) -> f32 {
        let moment = Moment {
            utc_seconds,
            local_hours: 4.5,
            map_sun: None,
        };
        current_hour(settings, moment)
    }

    /// Each mode reads its own source, and setting the hour keeps the cycle
    /// running from it.
    ///
    /// Fails when `set_clock` leaves `cycle_offset_hours` at 0.
    #[test]
    fn the_cycle_runs_on_from_the_hour_that_was_set() {
        let mut settings = DaySettings::default();
        // 180 minutes a day: 1.5 hours pass in 675 seconds.
        assert!((hour(&settings, 0.0)).abs() < 1e-3);
        assert!((hour(&settings, 675.0) - 1.5).abs() < 1e-3);

        set_clock(&mut settings, ClockMode::Cycle, 22.5, NOW);
        assert!((hour(&settings, NOW) - 22.5).abs() < 1e-3);
        assert!((hour(&settings, NOW + 1350.0) - 1.5).abs() < 1e-3);

        set_clock(&mut settings, ClockMode::Fixed, 24.0, NOW);
        assert!((hour(&settings, NOW + 1350.0) - 23.99).abs() < 1e-3);

        settings.clock_mode = ClockMode::System;
        assert!((hour(&settings, NOW) - 4.5).abs() < 1e-3);
    }

    /// The map's own time is the afternoon hour at which the day's sun is as
    /// high as the map's, whatever the clock while the time is not changed.
    ///
    /// Fails when the morning is searched, or the clock's mode alone is asked.
    #[test]
    fn the_maps_own_time_is_as_high_as_its_sun() {
        let sun = |degrees: f32| {
            let (up, level) = degrees.to_radians().sin_cos();
            Some([-level, 0.0, up])
        };
        for (degrees, hour) in [(90.0, 13.0), (64.0, 13.0), (-9.0, 19.99)] {
            assert!((map_hour(sun(degrees)) - hour).abs() < 0.02, "{degrees}");
        }
        let mut before = 13.0;
        for degrees in [55.0, 40.0, 25.0, 10.0, 0.0] {
            let hour = map_hour(sun(degrees));
            assert!(hour > before, "{degrees}: {hour}");
            before = hour;
            let there = day_elevation((hour - 6.0) / 14.0);
            assert!((there - degrees).abs() < 0.01, "{degrees}: {there}");
        }
        assert!((map_hour(None) - 13.0).abs() < 1e-6);

        let moment = Moment {
            map_sun: sun(25.0),
            ..Moment::default()
        };
        let own = map_hour(moment.map_sun);
        for (change_time, clock_mode, follows) in [
            (true, ClockMode::Map, true),
            (false, ClockMode::Fixed, true),
            (true, ClockMode::Fixed, false),
        ] {
            let settings = DaySettings {
                change_time,
                clock_mode,
                ..DaySettings::default()
            };
            let hour = current_hour(&settings, moment);
            assert_eq!((hour - own).abs() < 1e-6, follows, "{clock_mode:?}");
        }
    }

    /// Fails without the `elapsed < 5.0` test.
    #[test]
    fn a_pause_or_a_step_back_moves_no_cloud() {
        let mut travel = CloudTravel::default();
        let way = |travel: &mut CloudTravel, at: f64| travel.advance(NOW + at, 2.0);
        assert!(way(&mut travel, 0.0).abs() < 1e-3, "the first look");
        assert!((way(&mut travel, 1.0) - 2.0).abs() < 1e-3);
        assert!((way(&mut travel, 1.0) - 2.0).abs() < 1e-3, "a frozen world");
        assert!((way(&mut travel, 61.0) - 2.0).abs() < 1e-3, "a pause");
        assert!((way(&mut travel, 60.0) - 2.0).abs() < 1e-3, "a step back");
        assert!((way(&mut travel, 61.0) - 4.0).abs() < 1e-3);
    }
}
