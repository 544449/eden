//! `/weather` and `/climate` (GWToolbox `WeatherModule.cpp` `CmdWeather`
//! 1131–1180, `CmdClimate` 1184–1214, and the three helpers they share
//! 1103–1128): the words after the command, acted on the weather's state and
//! prefs, answered with local lines (GWToolbox's `Log::Info` /
//! `Log::Error` text).
//!
//! Source: grammar and messages transcribed from GWToolbox++
//! (`GWToolboxdll/Modules/WeatherModule.cpp`,
//! `e49e6ad6f`).

use super::climate::{CLIMATES, Climate};
use super::{MapContext, Weather, WeatherError, WeatherPrefs};

/// A typed weather command: the words after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// `/weather …`.
    Weather(Vec<String>),
    /// `/climate …`.
    Climate(Vec<String>),
}

/// The name a climate (or none) reads as (`ClimateName`'s `None`).
fn climate_name(climate: Option<Climate>) -> &'static str {
    climate.map_or("None", Climate::name)
}

impl Weather {
    /// Acts on `command` and returns its lines. `map` is the map the player
    /// is on (the "by map" climate's lines).
    pub fn command(
        &mut self,
        prefs: &mut WeatherPrefs,
        command: &Command,
        map: Option<&MapContext>,
    ) -> Vec<String> {
        match command {
            Command::Weather(args) => self.weather_command(prefs, args, map),
            Command::Climate(args) => self.climate_command(prefs, args, map),
        }
    }

    /// `EnableAutoWeatherFollowMap`'s line (1108).
    fn follow_map_line(&mut self, prefs: &mut WeatherPrefs, map: Option<&MapContext>) -> String {
        self.follow_map(prefs);
        let climate = self.climate(map);
        format!("Automatic weather on (by map): {}", climate_name(climate))
    }

    /// `CmdWeather` (1131–1180).
    fn weather_command(
        &mut self,
        prefs: &mut WeatherPrefs,
        args: &[String],
        map: Option<&MapContext>,
    ) -> Vec<String> {
        if args.is_empty() {
            let mut lines = vec!["Weather conditions:".to_owned()];
            lines.extend(prefs.conditions.iter().enumerate().map(|(i, c)| {
                let on = if prefs.active == Some(i) { "on" } else { "off" };
                format!("  {}: {on}", c.name)
            }));
            lines.push(
                "Usage: /weather <condition> [on|off|toggle] | /weather [auto|off|clear]"
                    .to_owned(),
            );
            return lines;
        }
        if let [only] = args {
            match only.to_ascii_lowercase().as_str() {
                "auto" => return vec![self.follow_map_line(prefs, map)],
                "off" => {
                    Self::stop(prefs);
                    return vec!["Weather off".to_owned()];
                }
                "clear" => {
                    self.clear_now(prefs);
                    return vec!["Weather cleared".to_owned()];
                }
                _ => {}
            }
        }
        // The trailing state word, else the whole tail is the name and it
        // toggles (1149–1159).
        let (name_words, state) = match args.split_last().map(|(l, r)| (r, l.to_ascii_lowercase()))
        {
            Some((rest, last)) if last == "on" || last == "1" => (rest, Some(true)),
            Some((rest, last)) if last == "off" || last == "0" => (rest, Some(false)),
            Some((rest, last)) if last == "toggle" => (rest, None),
            _ => (args, None),
        };
        let name = name_words.join(" ");
        if name.is_empty() {
            return vec!["Usage: /weather <condition> [on|off|toggle]".to_owned()];
        }
        let Some(index) = prefs.find(&name) else {
            return vec![format!("No weather condition named '{name}'")];
        };
        let on = state.unwrap_or(prefs.active != Some(index));
        let shown = prefs
            .conditions
            .get(index)
            .map_or_else(String::new, |c| c.name.clone());
        match Self::set_condition(prefs, index, on) {
            Ok(()) => vec![format!("{shown}: {}", if on { "on" } else { "off" })],
            Err(WeatherError::Disabled) => vec![format!(
                "{shown} is disabled; enable it in the weather settings first."
            )],
            Err(WeatherError::NoCondition) => vec![format!("No weather condition named '{name}'")],
        }
    }

    /// `CmdClimate` (1184–1214).
    fn climate_command(
        &mut self,
        prefs: &mut WeatherPrefs,
        args: &[String],
        map: Option<&MapContext>,
    ) -> Vec<String> {
        if args.is_empty() {
            let auto = match (prefs.auto_weather, self.forced_climate()) {
                (false, _) => "off",
                (true, Some(_)) => "on (forced climate)",
                (true, None) => "on (by map)",
            };
            let names: Vec<&str> = CLIMATES.iter().map(|c| c.name()).collect();
            return vec![
                format!("Automatic weather: {auto}"),
                format!("Current climate: {}", climate_name(self.climate(map))),
                format!(
                    "Usage: /climate [auto|off|<climate>] - climates: {}",
                    names.join(", ")
                ),
            ];
        }
        let arg = args.join(" ");
        match arg.to_ascii_lowercase().as_str() {
            "off" => {
                Self::stop(prefs);
                vec!["Weather off".to_owned()]
            }
            "auto" => vec![self.follow_map_line(prefs, map)],
            _ => match Climate::from_name(&arg) {
                Some(climate) => {
                    self.force_climate(prefs, climate);
                    vec![format!("Climate forced to {}", climate.name())]
                }
                None => vec![format!(
                    "Unknown climate '{arg}'. Use 'auto', 'off', or a climate name."
                )],
            },
        }
    }
}
