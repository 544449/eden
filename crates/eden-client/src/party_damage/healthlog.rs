//! GWToolbox's `healthlog.json` (`PartyDamage.cpp` 25–26, `LoadSettings`
//! 806–847, `SaveSettings` 849–863): the maximum health learnt per NPC,
//! normal and hard mode, kept across sessions in Eden's own data folder.
//!
//! - **Format**: glaze's `std::map<std::string, std::map<DWORD, DWORD>>`
//!   with `prettify`: the sections `health_hm` then `health_nm` (the map's
//!   order), each an object of `"<player_number>": <max hp>` in number
//!   order, 3-space indent (as `qol::builds::save` writes glaze).
//! - **Read**: unknown keys are skipped (`error_on_unknown_keys = false`); a
//!   file that will not parse keeps the maps empty. GWToolbox's older
//!   `healthlog.ini` is its own migration; Eden never wrote one.
//!
//! Source: file schema transcribed from GWToolbox++ `PartyDamage.cpp`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::qol::builds::json::{self, Value};

/// `JSON_FILENAME`.
pub const FILE: &str = "healthlog.json";

/// `section_maps`: the sections, normal mode first (the maps' index).
const SECTIONS: [&str; 2] = ["health_nm", "health_hm"];

/// The maps, normal mode then hard mode (`hp_map_nm`, `hp_map_hm`).
pub type HealthMaps = [BTreeMap<u32, u32>; 2];

/// `SaveSettings`' document.
#[must_use]
pub fn to_json(maps: &HealthMaps) -> String {
    let mut out = String::from("{");
    // The outer map's order: `health_hm` < `health_nm`.
    for (n, (section, map)) in SECTIONS.iter().zip(maps).rev().enumerate() {
        if n > 0 {
            out.push(',');
        }
        let _ = write!(out, "\n   \"{section}\": {{");
        for (k, (id, hp)) in map.iter().enumerate() {
            if k > 0 {
                out.push(',');
            }
            let _ = write!(out, "\n      \"{id}\": {hp}");
        }
        if !map.is_empty() {
            out.push_str("\n   ");
        }
        out.push('}');
    }
    out.push_str("\n}");
    out
}

/// `LoadSettings`' read: the maps, or `None` when the text will not parse
/// (or is longer than [`json::MAX_INPUT`]). A key or value that is not a
/// `DWORD` is skipped.
#[must_use]
pub fn parse(text: &str) -> Option<HealthMaps> {
    let root = json::parse(text).ok()?;
    let mut maps = HealthMaps::default();
    for (section, map) in SECTIONS.iter().zip(&mut maps) {
        let Some(Value::Object(members)) = root.get(section) else {
            continue;
        };
        for (key, value) in members {
            if let (Ok(id), Some(hp)) = (key.parse::<u32>(), value.as_u32()) {
                map.insert(id, hp);
            }
        }
    }
    Some(maps)
}
