//! The weather's Options rows and its document on disk.

use eden_client::options::{EdenPref, OptionsPrefs, PrefId};
use eden_client::weather::{WeatherPrefs, WeatherRows};

use eden_base::saved_file::Held;

/// The weather document's override variable.
pub const DOCUMENT_ENV: &str = "EDEN_WEATHER_FILE";

/// The weather document ([`DOCUMENT_ENV`], `[paths]
/// weather`, else `weather.json` in Eden's local data); `None` in a test
/// build.
pub fn document_path() -> Option<std::path::PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else if let Some(path) =
        eden_base::profile::process_env(DOCUMENT_ENV).filter(|v| !v.is_empty())
    {
        Some(std::path::PathBuf::from(path))
    } else {
        eden_base::profile::setting_dir(
            eden_client::setup::settings::PathKey::Weather,
            eden_client::weather::doc::FILE,
        )
    }
}

/// The document into `prefs` when there is one (one that does not read is
/// reported, kept out and `held`); a missing file is written with
/// GWToolbox's defaults, as GWToolbox's settings save writes them.
pub fn load_document(prefs: &mut WeatherPrefs, held: &mut Held) {
    if let Some(path) = document_path() {
        load_document_from(&path, prefs, held);
    }
}

/// [`load_document`] of the file at `path`.
pub fn load_document_from(path: &std::path::Path, prefs: &mut WeatherPrefs, held: &mut Held) {
    /// The most bytes read: the most the JSON reader takes.
    const MAX_BYTES: u64 = eden_client::qol::builds::json::MAX_INPUT as u64;
    let read = |text: &str| {
        let mut read = prefs.clone();
        eden_client::weather::doc::read(text, &mut read).map(|()| read)
    };
    match held.load(path, MAX_BYTES, read) {
        Some(read) => *prefs = read,
        None => {
            save_document_to(path, prefs, held);
        }
    }
}

/// `prefs`' document written to `path`, whole or not at all; not over a
/// `held` one (the weather window keeps lists of its own, so a file that
/// reads again is not taken in); a failure is reported. `false`: held.
pub fn save_document_to(path: &std::path::Path, prefs: &WeatherPrefs, held: &mut Held) -> bool {
    let write = held.may_write(path);
    if write {
        eden_base::saved_file::write(path, &eden_client::weather::doc::write(prefs));
    }
    write
}

/// The weather's Options rows (`EdenPref::Weather*`).
pub fn rows(prefs: &OptionsPrefs) -> WeatherRows {
    let get = |pref| prefs.get(PrefId::Eden(pref));
    WeatherRows {
        enabled: get(EdenPref::Weather) != 0,
        auto_weather: get(EdenPref::WeatherAuto) != 0,
        change_minutes: (
            get(EdenPref::WeatherChangeMin),
            get(EdenPref::WeatherChangeMax),
        ),
        fog: get(EdenPref::WeatherFog) != 0,
        sandstorm: get(EdenPref::WeatherSandstorm) != 0,
        volumetric: get(EdenPref::WeatherVolumetric) != 0,
        hide_map_own: get(EdenPref::WeatherHideMapOwn) != 0,
        others: [
            EdenPref::WeatherHeavyRain,
            EdenPref::WeatherLightRain,
            EdenPref::WeatherSnow,
            EdenPref::WeatherAshfall,
            EdenPref::WeatherBlizzard,
        ]
        .map(|p| get(p) != 0),
        chances: [
            EdenPref::WeatherChanceTemperateLightRain,
            EdenPref::WeatherChanceTemperateHeavyRain,
            EdenPref::WeatherChanceTemperateFog,
            EdenPref::WeatherChanceTropicalHeavyRain,
            EdenPref::WeatherChanceTropicalLightRain,
            EdenPref::WeatherChanceTropicalFog,
            EdenPref::WeatherChanceAridLightRain,
            EdenPref::WeatherChanceDesertousLightRain,
            EdenPref::WeatherChanceDesertousSandstorm,
            EdenPref::WeatherChanceMountainousSnow,
            EdenPref::WeatherChanceMountainousBlizzard,
            EdenPref::WeatherChanceVolcanicAshfall,
            EdenPref::WeatherChanceVolcanicFog,
        ]
        .map(get),
        climate: eden_client::weather::row_climate(get(EdenPref::WeatherClimate)),
    }
}
