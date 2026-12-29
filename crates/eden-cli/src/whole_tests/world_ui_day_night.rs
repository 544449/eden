//! From `world_ui/hud/day_night.rs`.

use std::time::Duration;

use eden_client::options::{EdenPref, PrefId};
use eden_ui::game::day_night_window::DayNightAction;
use eden_ui::game::test_support::stepped_tree;

use crate::day_clock::DayClock;
use crate::world_ui::WorldUi;

/// "Reset" runs the cycle as it runs by itself, whatever hour another
/// clock showed.
///
/// Fails when `day_inputs` does not call `take_set`.
#[test]
fn reset_does_not_keep_the_hour_that_showed() {
    let mut tree = stepped_tree([1280, 800]);
    let after = [0, 2].map(|mode| {
        let mut ui = WorldUi::default();
        for (pref, value) in [
            (EdenPref::DayNightClockMode, mode),
            (EdenPref::DayNightFixedHour, 2150),
        ] {
            ui.options.set_pref(PrefId::Eden(pref), value);
        }
        // As the map view does each frame (`map_view::camera`).
        let mut day = DayClock::default();
        let mut look = |ui: &mut WorldUi| {
            if let Some(rows) = day.set(ui.day_inputs(), Duration::ZERO) {
                day.adopt(ui.day_answered(rows));
            }
        };
        look(&mut ui);
        ui.hud.day_night.actions = vec![DayNightAction::Reset];
        ui.day_night_window(&mut tree);
        look(&mut ui);
        [
            EdenPref::DayNightClockMode,
            EdenPref::DayNightCycleOffset,
            EdenPref::DayNightFixedHour,
        ]
        .map(|pref| ui.options.pref(PrefId::Eden(pref)))
    });
    assert_eq!(after, [[1, 0, 1300]; 2], "after System time, after Fixed");
}
