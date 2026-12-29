//! `/weather` and `/climate` in the world.
//! The typed commands wait here until the map view takes them with the
//! weather's other inputs (`map_view::camera`, `eden_world::map_weather`); its
//! lines come back as local Global lines, nothing sent. A command that
//! switches automatic weather writes its Options row, as GWToolbox's writes
//! its `auto_weather` setting.
//!
//! Eden-original glue; the rules are `eden_client::weather::command`'s.

use eden_client::day_night::lights::LightSettings;
use eden_client::day_night::rows;
use eden_client::day_night::settings::DaySettings;
use eden_client::day_night::shadow_terms::ShadowSettings;
use eden_client::options::{EdenPref, PrefId};
use eden_client::weather::WeatherRows;
use eden_client::weather::climate::ClimateProfile;
use eden_client::weather::command::Command;
use eden_client::weather::condition::Condition;

use super::super::WorldUi;
use eden_mapdraw::day_inputs::DayInputs;

/// What the map view's weather reads from the world each aimed frame.
pub struct WeatherInputs {
    /// The Options rows.
    pub rows: WeatherRows,
    /// The session's map (`GW::Map::GetMapID()`), `None` outside one.
    pub map: Option<u32>,
    /// No loading screen shows.
    pub loaded: bool,
    /// The world map covers the view.
    pub world_map_shown: bool,
    /// The commands typed since the last call.
    pub commands: Vec<Command>,
    /// The weather window's edited lists, once.
    pub edited: Option<(Vec<Condition>, Vec<ClimateProfile>)>,
    /// The weather window's `active` box, once: a condition's name and on.
    pub activate: Option<(String, bool)>,
}

impl WorldUi {
    /// The weather's inputs; the typed commands are taken.
    pub fn weather_inputs(&mut self) -> WeatherInputs {
        use eden_client::agent_text::filter::MissionMap;
        WeatherInputs {
            rows: eden_mapdraw::weather_doc::rows(self.options.prefs()),
            map: self.alcohol.mission(),
            loaded: self.name_context.map != Some(MissionMap::Loading),
            world_map_shown: self.world_map_opaque,
            commands: std::mem::take(&mut self.weather_cmds),
            edited: self.hud.weather_editor.take_edited(),
            activate: self.hud.weather_editor.take_activate(),
        }
    }

    /// Day and Night's settings, its switch and the session's map; that its
    /// window set the clock is taken.
    pub fn day_inputs(&mut self) -> DayInputs {
        DayInputs {
            settings: rows::settings(self.options.prefs()),
            set: self.hud.day_night.take_set(),
            on: rows::switched_on(self.options.prefs()),
            map: self.day_map(),
        }
    }

    /// Whether the picture of a map with a day is finished: by Day and Night,
    /// or for the light of what glows.
    pub fn finishes_day(&self) -> bool {
        let prefs = self.options.prefs();
        let settings = rows::settings(prefs);
        settings.image.screen_light
            || (rows::switched_on(prefs) && eden_mapdraw::day_inputs::finishes(&settings))
    }

    /// The session's map; 0: none, or a loading screen.
    pub fn day_map(&self) -> u32 {
        use eden_client::agent_text::filter::MissionMap;
        let loading = self.name_context.map == Some(MissionMap::Loading);
        let map = self.alcohol.mission().filter(|_| !loading);
        map.unwrap_or(0)
    }

    /// The clock rows a change moved, to the options; Day and Night's
    /// settings as they are stored then.
    pub fn day_answered(&mut self, moved: [(EdenPref, u32); 2]) -> DaySettings {
        for (pref, value) in moved {
            self.options.set_pref(PrefId::Eden(pref), value);
        }
        rows::settings(self.options.prefs())
    }

    /// The settings of the night's fires.
    pub fn light_settings(&self) -> LightSettings {
        rows::light_settings(self.options.prefs())
    }

    /// The settings of the sun's and the moon's shadows, and whether a loading
    /// screen shows.
    pub fn shadow_inputs(&self) -> (ShadowSettings, bool) {
        use eden_client::agent_text::filter::MissionMap;
        let loading = self.name_context.map == Some(MissionMap::Loading);
        (rows::shadow_settings(self.options.prefs()), loading)
    }

    /// The condition the map's weather shows, for the weather window's
    /// `active` box.
    pub fn weather_showing(&mut self, name: Option<String>) {
        self.hud.weather_editor.set_showing(name);
    }

    /// The commands' lines, local; `rows`: "follow map" and the forced
    /// climate changed, to their Options rows.
    pub fn weather_answered(
        &mut self,
        lines: &[String],
        rows: Option<(bool, Option<eden_client::weather::Climate>)>,
    ) {
        tracing::info!(lines = lines.len(), "/weather /climate: answered locally");
        for line in lines {
            self.cmd_text(line);
        }
        if let Some((follow, forced)) = rows {
            self.options
                .set_pref(PrefId::Eden(EdenPref::WeatherAuto), u32::from(follow));
            self.options.set_pref(
                PrefId::Eden(EdenPref::WeatherClimate),
                eden_client::weather::climate_row(forced),
            );
        }
    }
}
