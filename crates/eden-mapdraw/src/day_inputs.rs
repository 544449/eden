//! What Day and Night is handed before a frame, the time it takes it for,
//! and whether the finish has anything to do under its settings.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eden_client::day_night::clock::Moment;
use eden_client::day_night::settings::{ClockMode, DaySettings};

/// What the world UI hands over before each aimed frame.
#[derive(Clone, Copy, Debug)]
pub struct DayInputs {
    /// The options' settings, also while the effects are off.
    pub settings: DaySettings,
    /// Day and Night's window wrote them: their clock is set already.
    pub set: bool,
    /// "Mod effects".
    pub on: bool,
    /// The session's map; 0: none, or a loading screen.
    pub map: u32,
}

/// Whether `DayClock::finish` has something to do under `settings`, once
/// there is a day and its light.
pub fn finishes(settings: &DaySettings) -> bool {
    settings.image.terms().is_some()
        || paints(settings, eden_base::device_tier::baked_shadows_only())
}

/// Whether the finish paints the hour's light. That needs the scene's depth,
/// which a `phone` draws for it alone: there only with a row on that needs the
/// depth too. The light on the ground and the models is the day's either way.
pub fn paints(settings: &DaySettings, phone: bool) -> bool {
    !phone
        || settings.haze
        || settings.image.screen_light
        || [settings.sun_rays, settings.moon_rays, settings.image.glow]
            .into_iter()
            .any(|strength| strength > 0.0)
}

/// The time now, less `paused`; `held` when a shot fixes it. The local time
/// is asked for only when `mode` shows it. `map_sun` as `DayClock::shine`
/// has it.
pub fn moment(
    mode: ClockMode,
    held: Option<Moment>,
    map_sun: Option<[f32; 3]>,
    paused: Duration,
) -> Moment {
    // From "along the light, Z down" to "toward the light, Z up".
    let map_sun = map_sun.map(|[x, y, down]| [-x, -y, down]);
    if let Some(held) = held {
        return Moment { map_sun, ..held };
    }
    let utc_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .saturating_sub(paused)
        .as_secs_f64();
    let offset = if mode == ClockMode::System {
        eden_platform::utc_offset_seconds(eden_client::player_stats::filetime_now()).unwrap_or(0)
    } else {
        0
    };
    // An offset is under a day.
    let offset = f64::from(i32::try_from(offset).unwrap_or(0));
    Moment {
        utc_seconds,
        local_hours: (utc_seconds + offset).rem_euclid(86_400.0) / 3600.0,
        map_sun,
    }
}
