//! GWToolbox's Day and Night window (`eden_ui::game::day_night_window`) on
//! the world UI, over the options.
//!
//! - **The window** follows `EdenDayNightWindow` (hidden by default); its
//!   close box turns the switch off.
//! - **The clock**: a change of its mode, day length or hour sets the clock
//!   here, so the hour that shows stays (or becomes the one asked) also
//!   while "Mod effects" is off. The other settings are written as they are.
//! - **The hour** it shows runs whether the effects are on or off.
//!
//! Source: GWToolbox++ `Windows/GwForeverWindow.cpp` (MIT): what each change
//! of the clock does.

use std::time::Duration;

use eden_client::day_night::clock::{CloudTravel, Moment, current_hour, set_clock};
use eden_client::day_night::rows::{CYCLE_MINUTES, clock_mode, clock_rows, settings};
use eden_client::day_night::settings::ClockMode;
use eden_client::day_night::state::evaluate;
use eden_client::options::{EdenPref, OptionsPrefs, PrefId};
use eden_ui::game::day_night_window::{DayNightAction, DayNightWindow, MapSky, Now, defaults};
use eden_ui::game::{Notify, Resources, Tree};

use super::super::WorldUi;
use eden_mapdraw::day_inputs::moment;

/// The window and the actions since the last frame.
#[derive(Debug, Default)]
pub struct DayNightHost {
    window: Option<DayNightWindow>,
    pub actions: Vec<DayNightAction>,
    /// Where the map's own sun shines and whether it has branches across its
    /// sky ([`WorldUi::day_own`]).
    own: (Option<[f32; 3]>, bool),
    /// The window wrote settings since [`Self::take_set`].
    set: bool,
}

impl DayNightHost {
    /// Whether the window wrote settings since the last call: the clock among
    /// them is set ([`eden_world::day_clock::DayInputs::set`]).
    pub(in crate::world_ui) fn take_set(&mut self) -> bool {
        std::mem::take(&mut self.set)
    }

    /// Each frame: the status at its text's height.
    pub(super) fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }

    /// A notify of the window's.
    pub fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        if !w.owns(tree, n) {
            return false;
        }
        self.actions.extend(w.notify(tree, n));
        true
    }
}

/// The day on `map` (0: none), whose sky has branches or not, at `at`, for
/// the window.
fn now(prefs: &OptionsPrefs, (map, canopy): (u32, bool), at: Moment) -> Now {
    // The clouds stand still here: the window shows nothing of them.
    let mut clouds = CloudTravel::default();
    let settings = settings(prefs);
    let state = evaluate(&settings, map, at, &mut clouds, None);
    Now {
        map: match (map, state.profile.has_day()) {
            (0, _) => MapSky::Waiting,
            (_, true) => MapSky::Day,
            (_, false) => MapSky::Own,
        },
        hour: current_hour(&settings, at),
        light: state.light_direction,
        canopy,
    }
}

/// The settings `action` writes, at `at`.
fn writes(action: DayNightAction, prefs: &OptionsPrefs, at: Moment) -> Vec<(EdenPref, u32)> {
    let mut day = settings(prefs);
    let mut mode = prefs.get(PrefId::Eden(EdenPref::DayNightClockMode));
    let mut minutes = prefs.get(PrefId::Eden(EdenPref::DayNightCycleMinutes));
    let mut hour = current_hour(&day, at);
    match action {
        DayNightAction::Closed => return vec![(EdenPref::DayNightWindow, 0)],
        DayNightAction::Set(values) => return values,
        DayNightAction::Reset => return defaults(prefs),
        DayNightAction::Clock(EdenPref::DayNightClockMode, value) => mode = value,
        DayNightAction::Clock(EdenPref::DayNightCycleMinutes, value) => minutes = value,
        DayNightAction::Clock(_, value) => {
            hour = f32::from(u16::try_from(value).unwrap_or(u16::MAX)) / 100.0;
        }
        DayNightAction::ThreeHours(true) => (mode, minutes) = (1, CYCLE_MINUTES[0]),
        DayNightAction::ThreeHours(false) => mode = 2,
    }
    let clock = clock_mode(mode);
    day.cycle_minutes = f32::from(u16::try_from(minutes).unwrap_or(u16::MAX));
    set_clock(&mut day, clock, hour, at.utc_seconds);
    let mut rows = vec![
        (EdenPref::DayNightClockMode, mode),
        (EdenPref::DayNightCycleMinutes, minutes),
    ];
    rows.extend(clock_rows(&day));
    rows
}

/// The shot pages: the short page and each advanced one.
pub(crate) const SHOT_PAGES: [&str; 8] = [
    "hud_day_night",
    "hud_day_night_time",
    "hud_day_night_sky",
    "hud_day_night_atmosphere",
    "hud_day_night_water",
    "hud_day_night_lights",
    "hud_day_night_shadows",
    "hud_day_night_image",
];

/// The window of shot page `page`: half past seven on a map with a day, the
/// sun placed by hand; "time" on a map that keeps its own.
pub(crate) fn shot_window(tree: &mut Tree, page: &str) -> DayNightWindow {
    let at = SHOT_PAGES.iter().position(|&p| p == page).unwrap_or(0);
    let turn = at.checked_sub(1);
    let mut prefs = OptionsPrefs::new();
    for pref in [EdenPref::DayNight, EdenPref::DayNightPlaceSun] {
        prefs.set(PrefId::Eden(pref), 1);
    }
    let advanced = u32::from(turn.is_some());
    prefs.set(PrefId::Eden(EdenPref::DayNightAdvanced), advanced);
    let now = Now {
        map: if page == "hud_day_night_time" {
            MapSky::Own
        } else {
            MapSky::Day
        },
        hour: 19.5,
        light: [-0.77, -0.28, 0.57],
        canopy: true,
    };
    let mut w = DayNightWindow::open(tree, &prefs, &now, true);
    w.turn_to(turn.unwrap_or(0));
    w.update(tree, &prefs, &now);
    w
}

impl WorldUi {
    /// Where the map's own sun shines (`eden_world::day_clock::DayClock::map_sun`)
    /// and whether the map has branches across its sky.
    pub const fn day_own(&mut self, own: (Option<[f32; 3]>, bool)) {
        self.hud.day_night.own = own;
    }

    /// Each frame: the window by its switch, its actions written to the
    /// options, then the day as it is.
    pub fn day_night_window(&mut self, tree: &mut Tree) {
        // Any row may ask for the system's hour.
        let (map_sun, canopy) = self.hud.day_night.own;
        let at = moment(ClockMode::System, None, map_sun, Duration::ZERO);
        for action in std::mem::take(&mut self.hud.day_night.actions) {
            self.hud.day_night.set = true;
            for (pref, value) in writes(action, self.options.prefs(), at) {
                self.options.set_pref(PrefId::Eden(pref), value);
            }
        }
        let map = (self.day_map(), canopy);
        let prefs = self.options.prefs();
        let host = &mut self.hud.day_night;
        if prefs.get(PrefId::Eden(EdenPref::DayNightWindow)) == 0 {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            return;
        }
        let now = now(prefs, map, at);
        if let Some(w) = host.window.as_mut() {
            w.refit(tree, prefs, &now);
            w.update(tree, prefs, &now);
        } else {
            let shadows = !eden_feeds::options::baked_shadows_only();
            host.window = Some(DayNightWindow::open(tree, prefs, &now, shadows));
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    const AT: Moment = Moment {
        utc_seconds: 1_798_000_000.0,
        local_hours: 4.5,
        map_sun: None,
    };

    fn hour(prefs: &OptionsPrefs) -> f32 {
        current_hour(&settings(prefs), AT)
    }

    fn apply(prefs: &mut OptionsPrefs, action: DayNightAction) {
        for (pref, value) in writes(action, prefs, AT) {
            prefs.set(PrefId::Eden(pref), value);
        }
    }

    /// With the effects off, the hour that was set shows, and it stays while
    /// the mode and the length of the day change; the 3-hour box puts the
    /// cycle back, and unticked holds the hour.
    ///
    /// Fails when `writes` leaves out `clock_rows`.
    #[test]
    fn a_clock_row_sets_the_clock_while_the_effects_are_off() {
        let mut prefs = OptionsPrefs::new();
        let get = |prefs: &OptionsPrefs, pref| prefs.get(PrefId::Eden(pref));
        let clock = |pref, value| DayNightAction::Clock(pref, value);
        apply(&mut prefs, clock(EdenPref::DayNightFixedHour, 2150));
        assert_eq!(get(&prefs, EdenPref::DayNight), 0);
        for step in [
            clock(EdenPref::DayNightClockMode, 1),
            clock(EdenPref::DayNightCycleMinutes, 600),
            clock(EdenPref::DayNightClockMode, 2),
            DayNightAction::ThreeHours(true),
        ] {
            apply(&mut prefs, step.clone());
            assert!((hour(&prefs) - 21.5).abs() < 0.02, "{step:?}");
        }
        assert_eq!(get(&prefs, EdenPref::DayNightClockMode), 1);
        assert_eq!(get(&prefs, EdenPref::DayNightCycleMinutes), 180);
        apply(&mut prefs, DayNightAction::ThreeHours(false));
        assert_eq!(get(&prefs, EdenPref::DayNightClockMode), 2);
        assert!((hour(&prefs) - 21.5).abs() < 0.02);
        // The system's time is the computer's.
        apply(&mut prefs, clock(EdenPref::DayNightClockMode, 0));
        assert!((hour(&prefs) - 4.5).abs() < 0.001);
    }

    /// No map waits, whatever the hour; the hour shows with the effects off.
    ///
    /// Fails when `now` does not test for map 0.
    #[test]
    fn the_window_waits_without_a_map() {
        let mut prefs = OptionsPrefs::new();
        apply(
            &mut prefs,
            DayNightAction::Clock(EdenPref::DayNightFixedHour, 725),
        );
        assert_eq!(now(&prefs, (0, false), AT).map, MapSky::Waiting);
        // Lion's Arch.
        let day = now(&prefs, (55, false), AT);
        assert_eq!(day.map, MapSky::Day);
        assert!((day.hour - 7.25).abs() < 0.02, "{day:?}");
    }
}
