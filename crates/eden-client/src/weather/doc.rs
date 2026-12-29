//! GWToolbox's weather document, `conditions` and
//! `climate_profiles` (`WeatherModule::LoadSettings` / `SaveSettings`,
//! `WeatherModule.cpp` d67747b9b 1348-1360), as Eden's own `weather.json`.
//!
//! - **Format**: glaze's reflection of `WeatherCondition` / `CloudCover` /
//!   `ClimateProfile` (36-110): the members in declaration order under their
//!   C++ names, an enum as its number (`Climate`: Temperate 0, Arid 1,
//!   Tropical 2, Mountainous 3, Volcanic 4, Desertous 5), `kDecalAuto` -1,
//!   `kDriftAuto` -1; written as `qol::builds::save` writes glaze's prettify.
//! - **Assumed**: the two keys at the top of one object (GWToolbox keeps them
//!   in its settings document under the module's section).
//! - **OURS**: each condition's surface deposit and thunder ride along as
//!   `eden_*` members (glaze ignores unknown keys when reading).
//! - **Read**: a missing key keeps the current list (`doc.Get` "keeps defaults
//!   if the key is absent"); a missing member takes the struct's default; then
//!   `OnSettingsLoaded`'s clamps ([`WeatherPrefs::sanitize`]).
//!
//! Source: schema transcribed from GWToolbox++ `WeatherModule.cpp`.

use crate::qol::builds::json::{self, JsonError, Value};
use crate::qol::builds::save::{Out, text};

use super::WeatherPrefs;
use super::climate::{Climate, ClimateEntry, ClimateProfile};
use super::condition::{CloudCover, Condition, Deposit, FloorDecal, Precip};

/// The file's name in Eden's local data (`[paths] weather` overrides it).
pub const FILE: &str = "weather.json";

/// `enum class Climate`'s order (92-100): its number in the file.
const CLIMATE_ORDER: [Climate; 6] = [
    Climate::Temperate,
    Climate::Arid,
    Climate::Tropical,
    Climate::Mountainous,
    Climate::Volcanic,
    Climate::Desertous,
];

/// `f` as glaze writes a float (shortest round trip; a whole value without a
/// fraction).
fn float(f: f32) -> Out<'static> {
    Out::Number(format!("{f}"))
}

fn int(i: i64) -> Out<'static> {
    Out::Number(i.to_string())
}

const fn decal_number(d: Option<FloorDecal>) -> i64 {
    match d {
        None => -1,
        Some(FloorDecal::None) => 0,
        Some(FloorDecal::Splash) => 1,
        Some(FloorDecal::Settle) => 2,
    }
}

const fn deposit_number(d: Deposit) -> i64 {
    match d {
        Deposit::None => 0,
        Deposit::Water => 1,
        Deposit::Snow => 2,
        Deposit::Dust => 3,
    }
}

fn cloud_out(c: &CloudCover) -> Out<'static> {
    Out::Object(vec![
        ("base", float(c.base)),
        ("top", float(c.top)),
        ("tint", Out::Num(u64::from(c.tint))),
        ("density", Out::Num(u64::from(c.density))),
        ("size", float(c.size)),
        ("speed", float(c.speed)),
        ("radius", float(c.radius)),
    ])
}

fn condition_out(c: &Condition, active: bool) -> Out<'_> {
    let precip = match c.precip {
        Precip::Rain => 0,
        Precip::Snow => 1,
    };
    Out::Object(vec![
        ("name", Out::Str(&c.name)),
        ("type", Out::Num(precip)),
        ("active", Out::Bool(active)),
        ("density", Out::Num(u64::from(c.density))),
        ("drop_size", float(c.drop_size)),
        ("fall_speed", float(c.fall_speed)),
        ("spread_radius", float(c.spread_radius)),
        ("wind_dir_min", float(0.0)),
        ("wind_dir_max", float(0.0)),
        ("wind_tilt", float(c.wind_tilt)),
        ("splash_chance", float(c.splash_chance)),
        (
            "sounds",
            Out::Array(c.sounds.iter().map(|&s| Out::Num(u64::from(s))).collect()),
        ),
        ("sound_min_interval", float(c.sound_interval.0)),
        ("sound_max_interval", float(c.sound_interval.1)),
        ("sound_3d", Out::Bool(c.sound_3d)),
        ("ambient", float(c.ambient)),
        ("tint", Out::Num(u64::from(c.tint))),
        ("overcast_tint", Out::Num(u64::from(c.overcast_tint))),
        ("floor_decal", int(decal_number(c.floor_decal))),
        ("drift", float(c.drift.unwrap_or(-1.0))),
        ("wind_camera_relative", Out::Bool(c.wind_camera_relative)),
        ("center_on_camera", Out::Bool(c.center_on_camera)),
        ("column_height", float(c.column_height)),
        ("cloud", cloud_out(&c.cloud)),
        ("enabled", Out::Bool(c.enabled)),
        ("eden_deposit", int(deposit_number(c.deposit))),
        ("eden_deposit_level", float(c.deposit_level)),
        ("eden_thunder", Out::Bool(c.thunder)),
        ("eden_thunder_min_interval", float(c.thunder_interval.0)),
        ("eden_thunder_max_interval", float(c.thunder_interval.1)),
    ])
}

fn profile_out(p: &ClimateProfile) -> Out<'_> {
    let climate = CLIMATE_ORDER
        .iter()
        .position(|&c| c == p.climate)
        .and_then(|i| u64::try_from(i).ok())
        .unwrap_or(0);
    Out::Object(vec![
        ("climate", Out::Num(climate)),
        (
            "entries",
            Out::Array(
                p.entries
                    .iter()
                    .map(|e| {
                        Out::Object(vec![
                            ("condition", Out::Str(&e.condition)),
                            ("weight", float(e.weight)),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// `SaveSettings`: the document for `prefs`' conditions (the active one
/// flagged) and climate table.
#[must_use]
pub fn write(prefs: &WeatherPrefs) -> String {
    let conditions = prefs
        .conditions
        .iter()
        .enumerate()
        .map(|(i, c)| condition_out(c, prefs.active == Some(i)))
        .collect();
    let profiles = prefs.climates.iter().map(profile_out).collect();
    let mut s = text(&Out::Object(vec![
        ("conditions", Out::Array(conditions)),
        ("climate_profiles", Out::Array(profiles)),
    ]));
    s.push('\n');
    s
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => Some(*n),
        _ => None,
    }
}

#[allow(clippy::cast_possible_truncation, reason = "a weather setting's float")]
fn f32_of(v: &Value, key: &str, default: f32) -> f32 {
    v.get(key).and_then(number).map_or(default, |n| n as f32)
}

fn u8_of(v: &Value, key: &str, default: u8) -> u8 {
    v.get(key)
        .and_then(Value::as_u32)
        .map_or(default, |n| u8::try_from(n.min(100)).unwrap_or(100))
}

fn u32_of(v: &Value, key: &str, default: u32) -> u32 {
    v.get(key).and_then(Value::as_u32).unwrap_or(default)
}

fn bool_of(v: &Value, key: &str, default: bool) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn cloud_in(v: &Value) -> CloudCover {
    let d = CloudCover::default();
    CloudCover {
        base: f32_of(v, "base", d.base),
        top: f32_of(v, "top", d.top),
        tint: u32_of(v, "tint", d.tint),
        density: u8_of(v, "density", d.density),
        size: f32_of(v, "size", d.size),
        speed: f32_of(v, "speed", d.speed),
        radius: f32_of(v, "radius", d.radius),
    }
}

/// One condition, and whether it is flagged `active`.
fn condition_in(v: &Value) -> (Condition, bool) {
    let d = Condition::default();
    let precip = match v.get("type").and_then(Value::as_u32) {
        Some(1) => Precip::Snow,
        _ => Precip::Rain,
    };
    let decal = v.get("floor_decal");
    let floor_decal = match (decal.and_then(Value::as_u32), decal.and_then(number)) {
        (Some(0), _) => Some(FloorDecal::None),
        (Some(1), _) => Some(FloorDecal::Splash),
        (_, Some(n)) if n >= 2.0 => Some(FloorDecal::Settle),
        _ => None,
    };
    let drift = f32_of(v, "drift", -1.0);
    let deposit = match v.get("eden_deposit").and_then(Value::as_u32) {
        Some(1) => Deposit::Water,
        Some(2) => Deposit::Snow,
        Some(3) => Deposit::Dust,
        _ => Deposit::None,
    };
    let c = Condition {
        name: v
            .get("name")
            .and_then(Value::as_str)
            .map_or(d.name.clone(), str::to_owned),
        precip,
        density: u8_of(v, "density", d.density),
        drop_size: f32_of(v, "drop_size", d.drop_size),
        fall_speed: f32_of(v, "fall_speed", d.fall_speed),
        spread_radius: f32_of(v, "spread_radius", d.spread_radius),
        wind_tilt: f32_of(v, "wind_tilt", d.wind_tilt),
        splash_chance: f32_of(v, "splash_chance", d.splash_chance),
        sounds: v
            .get("sounds")
            .map_or_default(|s| s.items().iter().filter_map(Value::as_u32).collect()),
        sound_interval: (
            f32_of(v, "sound_min_interval", d.sound_interval.0),
            f32_of(v, "sound_max_interval", d.sound_interval.1),
        ),
        sound_3d: bool_of(v, "sound_3d", d.sound_3d),
        ambient: f32_of(v, "ambient", d.ambient),
        tint: u32_of(v, "tint", d.tint),
        overcast_tint: u32_of(v, "overcast_tint", d.overcast_tint),
        floor_decal,
        drift: (drift >= 0.0).then_some(drift),
        wind_camera_relative: bool_of(v, "wind_camera_relative", d.wind_camera_relative),
        center_on_camera: bool_of(v, "center_on_camera", d.center_on_camera),
        column_height: f32_of(v, "column_height", d.column_height),
        cloud: v.get("cloud").map_or(d.cloud, cloud_in),
        enabled: bool_of(v, "enabled", d.enabled),
        deposit,
        deposit_level: f32_of(v, "eden_deposit_level", d.deposit_level),
        thunder: bool_of(v, "eden_thunder", d.thunder),
        thunder_interval: (
            f32_of(v, "eden_thunder_min_interval", d.thunder_interval.0),
            f32_of(v, "eden_thunder_max_interval", d.thunder_interval.1),
        ),
    };
    (c, bool_of(v, "active", false))
}

fn profile_in(v: &Value) -> Option<ClimateProfile> {
    let at = usize::try_from(v.get("climate").and_then(Value::as_u32)?).ok()?;
    let climate = *CLIMATE_ORDER.get(at)?;
    let entries = v.get("entries").map_or_default(|e| {
        e.items()
            .iter()
            .map(|x| ClimateEntry {
                condition: x
                    .get("condition")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                weight: f32_of(x, "weight", 0.3),
            })
            .collect()
    });
    Some(ClimateProfile { climate, entries })
}

/// `LoadSettings`: `text`'s lists into `prefs` (a missing key keeps the
/// current list; the first condition flagged `active` is the active one),
/// then the clamps.
///
/// # Errors
///
/// The text is not JSON ([`JsonError`]); `prefs` is unchanged.
pub fn read(text: &str, prefs: &mut WeatherPrefs) -> Result<(), JsonError> {
    let root = json::parse(text)?;
    if let Some(list) = root.get("conditions") {
        let read: Vec<(Condition, bool)> = list.items().iter().map(condition_in).collect();
        prefs.active = read.iter().position(|(_, active)| *active);
        prefs.conditions = read.into_iter().map(|(c, _)| c).collect();
    }
    if let Some(list) = root.get("climate_profiles") {
        prefs.climates = list.items().iter().filter_map(profile_in).collect();
    }
    prefs.sanitize();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{read, write};
    use crate::weather::WeatherPrefs;

    /// The defaults written and read back are the defaults; the text is
    /// glaze's shape (GWToolbox's member names, 3-space indent, the climate
    /// as its number). Fails when `drift`'s auto (-1) reads as Some(-1).
    #[test]
    fn the_document_round_trips_gwtoolbox_s_members() {
        let p = WeatherPrefs::default();
        let text = write(&p);
        assert!(
            text.starts_with(
                "{\n   \"conditions\": [\n      {\n         \"name\": \"Heavy Rain\","
            )
        );
        assert!(text.contains("\"spread_radius\": 2500,"));
        assert!(text.contains("\"climate\": 0,"));
        assert!(text.contains("\"floor_decal\": -1,"));
        let mut back = WeatherPrefs {
            conditions: Vec::new(),
            climates: Vec::new(),
            ..WeatherPrefs::default()
        };
        read(&text, &mut back).expect("reads");
        assert_eq!(back, p);
    }

    #[allow(clippy::float_cmp, reason = "an exact default")]
    /// A missing member takes `WeatherCondition`'s default, a missing key
    /// keeps the list, the clamps run, a non-JSON text changes nothing.
    #[test]
    fn a_partial_document_keeps_what_it_lacks() {
        let mut p = WeatherPrefs::default();
        let climates = p.climates.clone();
        read(
            r#"{"conditions": [{"name": "Drizzle", "density": 400, "active": true}]}"#,
            &mut p,
        )
        .expect("reads");
        assert_eq!(p.conditions.len(), 1);
        let c = &p.conditions[0];
        assert_eq!(
            (c.name.as_str(), c.density, c.fall_speed),
            ("Drizzle", 100, 2000.0)
        );
        assert_eq!(p.active, Some(0));
        assert_eq!(p.climates, climates, "no climate_profiles: kept");
        let before = p.clone();
        assert!(read("{", &mut p).is_err());
        assert_eq!(p, before);
    }
}
