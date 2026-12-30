//! `GWToolbox`'s lists as Eden's rows ([`crate::qol::lists`]): the newer
//! files' arrays, or the older ones' numbered keys.

use std::fmt::Write as _;

use super::ini::{Ini, Keys};
use super::{Toolbox, colour, number, switch, whole};
use crate::maps::line_width::LineWidth;
use crate::maps::shapes::{Line, Marker, MarkerShape, Polygon, Shapes, to_json};
use crate::qol::builds::json::{self, Value};
use crate::qol::builds::{self, Build, TeamBuild, save};
use crate::qol::colour::hex;
use crate::qol::lists::{ListId, MAX_ROWS, Row};

/// The lists the sections hold; an empty one says nothing.
pub(super) fn from_sections(t: &Toolbox) -> Vec<(ListId, Vec<Row>)> {
    let mut out = Vec::new();
    let mut add = |module: &str, id: ListId, rows: Vec<Row>| {
        if t.on(module) && !rows.is_empty() {
            out.push((id, rows));
        }
    };
    add("Travel", ListId::TravelDestinations, destinations(t));
    add("Travel", ListId::TravelAliases, travel_aliases(t));
    add("Party Window", ListId::SpecialNpcs, npcs(t));
    add("Party Window", ListId::PartySort, sorts(t));
    add("Chat Commands", ListId::CommandAliases, commands(t));
    add("Transmo", ListId::Transmo, transmo(t));
    add("Health", ListId::HealthThresholds, thresholds(t));
    add("Pcons", ListId::Pcons, pcons(t));
    add("Minimap", ListId::RangeCircles, circles(t));
    add("Loot Beacons", ListId::LootBeacons, beacons(t));
    for (key, id) in [
        ("dont_hide_for_player", ListId::DropsKeepYours),
        ("dont_hide_for_party", ListId::DropsKeepParty),
        ("always_hide_for_player", ListId::DropsHideYours),
        ("always_hide_for_party", ListId::DropsHideParty),
    ] {
        add("Item Filter", id, items(t.get("Item Filter", key)));
    }
    out
}

/// A text member (empty when it lacks one).
fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// A whole number member as a cell.
fn cell(v: &Value, key: &str) -> String {
    whole(v.get(key)).to_string()
}

/// A check box cell; `default` when it does not say.
fn check(v: Option<&Value>, default: bool) -> String {
    if v.and_then(switch).unwrap_or(default) {
        "1".to_owned()
    } else {
        "0".to_owned()
    }
}

/// The rows of the array `key` holds; `None` when the files have none.
fn array<'a>(t: &'a Toolbox, section: &str, key: &str) -> Option<&'a [Value]> {
    match t.get(section, key)? {
        Value::Array(rows) => Some(rows),
        _ => None,
    }
}

/// The numbers `0..n` of an older list whose count is `key`'s.
fn counted(t: &Toolbox, section: &str, key: &str) -> std::ops::Range<usize> {
    let n = usize::try_from(whole(t.get(section, key))).unwrap_or(0);
    0..n.min(MAX_ROWS)
}

/// A numbered key's whole number.
fn at(t: &Toolbox, section: &str, key: &str) -> String {
    whole(t.get(section, key)).to_string()
}

/// `user_destinations`; older `Dest<n>`, oldest `Fav<n>`.
fn destinations(t: &Toolbox) -> Vec<Row> {
    const S: &str = "Travel";
    let rows: Vec<Row> = if let Some(rows) = array(t, S, "user_destinations") {
        rows.iter()
            .map(|v| ["map_id", "district", "district_number"].map(|k| cell(v, k)))
            .map(Vec::from)
            .collect()
    } else if t.get(S, "dest_count").is_some() {
        counted(t, S, "dest_count")
            .map(|i| ["", "_district", "_district_num"].map(|k| at(t, S, &format!("Dest{i}{k}"))))
            .map(Vec::from)
            .collect()
    } else {
        counted(t, S, "fav_count")
            .map(|i| vec![at(t, S, &format!("Fav{i}")), "0".to_owned(), "0".to_owned()])
            .collect()
    };
    rows.into_iter()
        .filter(|r| r.first().is_some_and(|map| map != "0"))
        .collect()
}

/// `user_aliases`; older `Alias<n>_key` and its fellows.
fn travel_aliases(t: &Toolbox) -> Vec<Row> {
    const S: &str = "Travel";
    if let Some(rows) = array(t, S, "user_aliases") {
        return rows
            .iter()
            .map(|v| {
                vec![
                    text(v, "alias"),
                    cell(v, "map_id"),
                    cell(v, "district"),
                    cell(v, "district_number"),
                ]
            })
            .collect();
    }
    counted(t, S, "alias_count")
        .filter_map(|i| {
            let alias = t.get(S, &format!("Alias{i}_key"))?.as_str()?;
            let [map, district, number] =
                ["map", "district", "district_num"].map(|k| at(t, S, &format!("Alias{i}_{k}")));
            Some(vec![alias.to_owned(), map, district, number])
        })
        .collect()
}

/// `user_defined_npcs`; older keys that are a model id, their value the name
/// and the map after a `\x01`.
fn npcs(t: &Toolbox) -> Vec<Row> {
    const S: &str = "Party Window";
    if let Some(rows) = array(t, S, "user_defined_npcs") {
        return rows
            .iter()
            .map(|v| vec![text(v, "alias"), cell(v, "model_id"), cell(v, "map_id")])
            .collect();
    }
    let Some(keys) = t.sections.get(S) else {
        return Vec::new();
    };
    keys.iter()
        .filter_map(|(key, value)| {
            let model: u32 = key.parse().ok().filter(|&m| m > 0)?;
            let (name, map) = value.as_str()?.split_once('\u{1}')?;
            Some(vec![name.to_owned(), model.to_string(), map.to_owned()])
        })
        .collect()
}

/// One order cell: each profession pair (`primary << 8 | secondary`) as
/// `primary/secondary`.
fn order(pairs: impl IntoIterator<Item = i64>) -> String {
    let pairs: Vec<String> = pairs
        .into_iter()
        .map(|p| format!("{}/{}", (p >> 8) & 0xff, p & 0xff))
        .collect();
    pairs.join(" ")
}

/// `party_sortings`; older `party_sorting_<n>_…`. A rule without an order is
/// none.
fn sorts(t: &Toolbox) -> Vec<Row> {
    const S: &str = "Party Window";
    let rows: Vec<Row> = if let Some(rows) = array(t, S, "party_sortings") {
        rows.iter()
            .map(|v| {
                let pairs = v.get("sorting_by_profession").map_or(&[][..], Value::items);
                vec![
                    cell(v, "map_id"),
                    cell(v, "party_size"),
                    order(pairs.iter().map(|p| whole(Some(p)))),
                ]
            })
            .collect()
    } else {
        counted(t, S, "party_sorting_count")
            .map(|i| {
                let key = |k: &str| format!("party_sorting_{i}_{k}");
                let pairs = counted(t, S, &key("profession_count"))
                    .map(|j| whole(t.get(S, &key(&format!("profession_{j}")))));
                vec![
                    at(t, S, &key("map_id")),
                    at(t, S, &key("party_size")),
                    order(pairs),
                ]
            })
            .collect()
    };
    rows.into_iter()
        .filter(|r| r.last().is_some_and(|order| !order.is_empty()))
        .collect()
}

/// An older list's keys in their order: `<n>:name`, the number and its colon
/// taken off.
fn numbered(t: &Toolbox, section: &str) -> Vec<(String, String)> {
    let Some(keys) = t.sections.get(section) else {
        return Vec::new();
    };
    let mut rows: Vec<(u32, String, String)> = keys
        .iter()
        .filter_map(|(key, value)| {
            let (n, name) = key
                .split_once(':')
                .and_then(|(n, name)| Some((n.parse().ok()?, name)))
                .filter(|(_, name)| !name.is_empty())
                .unwrap_or((u32::MAX, key.as_str()));
            Some((n, name.to_owned(), value.as_str()?.to_owned()))
        })
        .collect();
    rows.sort_by_key(|&(n, ..)| n);
    rows.into_iter().map(|(_, name, v)| (name, v)).collect()
}

/// `cmd_aliases`; older the section `Chat Command Aliases`.
fn commands(t: &Toolbox) -> Vec<Row> {
    let rows: Vec<Row> = match array(t, "Chat Commands", "cmd_aliases") {
        Some(rows) => rows
            .iter()
            .map(|v| vec![text(v, "alias"), text(v, "command")])
            .collect(),
        None => numbered(t, "Chat Command Aliases")
            .into_iter()
            .map(|(alias, command)| vec![alias, command])
            .collect(),
    };
    // One command a row: Eden's aliases are one line.
    rows.into_iter()
        .filter(|r| {
            r.iter().all(|c| !c.is_empty()) && !r.iter().any(|c| c.contains(['\n', '\u{2}']))
        })
        .collect()
}

/// `npc_transmo_list`; older the section `Transmo NPC List`, each value
/// `npc,scale,file,data,flags`.
fn transmo(t: &Toolbox) -> Vec<Row> {
    if let Some(rows) = array(t, "Transmo", "npc_transmo_list") {
        return rows
            .iter()
            .map(|v| {
                let mut row = vec![text(v, "name")];
                row.extend(
                    [
                        "npc_id",
                        "scale",
                        "model_file_id",
                        "model_file_data",
                        "flags",
                    ]
                    .map(|k| cell(v, k)),
                );
                row
            })
            .collect();
    }
    numbered(t, "Transmo NPC List")
        .into_iter()
        .filter(|(name, value)| name != "_saved" && !value.is_empty())
        .map(|(name, value)| {
            let mut row = vec![name];
            row.extend(value.split(',').take(5).map(|n| n.trim().to_owned()));
            row
        })
        .collect()
}

/// `thresholds` ([`thresholds_of`] for the older file).
fn thresholds(t: &Toolbox) -> Vec<Row> {
    array(t, "Health", "thresholds")
        .unwrap_or_default()
        .iter()
        .map(|v| {
            vec![
                check(v.get("active"), true),
                text(v, "name"),
                cell(v, "modelId"),
                cell(v, "skillId"),
                cell(v, "mapId"),
                cell(v, "value"),
                hex(v.get("color").and_then(colour).unwrap_or(u32::MAX)),
            ]
        })
        .collect()
}

/// `HealthThreshold.ini`, a section a threshold, as `thresholds` has them.
pub(super) fn thresholds_of(ini: &Ini) -> Value {
    Value::Array(ini.sections().map(|(_, keys)| object(keys.all())).collect())
}

/// A section as a JSON object.
fn object(keys: &[(String, String)]) -> Value {
    Value::Object(
        keys.iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect(),
    )
}

/// Each pcon's threshold and whether the window shows it, in `order`.
fn pcons(t: &Toolbox) -> Vec<Row> {
    const S: &str = "Pcons";
    let order: Vec<&str> = t
        .get(S, "order")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .split(';')
        .collect();
    let mut slots: Vec<_> = crate::pcons::PconSlot::all().collect();
    slots.sort_by_key(|p| {
        order
            .iter()
            .position(|&k| k == p.key())
            .unwrap_or(usize::MAX)
    });
    let mut said = false;
    let rows = slots
        .into_iter()
        .map(|p| {
            let (threshold, visible) = match t.get(S, p.key()) {
                Some(v @ Value::Object(_)) => (v.get("threshold"), v.get("visible")),
                _ => (
                    t.get(S, &format!("{}_threshold", p.key())),
                    t.get(S, &format!("{}_visible", p.key())),
                ),
            };
            said |= threshold.is_some() || visible.is_some();
            let least = threshold.and_then(number).map_or_else(
                || p.threshold().to_string(),
                |_| whole(threshold).to_string(),
            );
            vec![
                p.key().to_owned(),
                least,
                check(visible, p.visible_default()),
            ]
        })
        .collect();
    if said { rows } else { Vec::new() }
}

/// `range_circles`; older `range_circle_<n>_…`.
fn circles(t: &Toolbox) -> Vec<Row> {
    const S: &str = "Minimap";
    let row = |get: &dyn Fn(&str) -> Option<Value>, width: &str| {
        let radius = get("radius").as_ref().and_then(number).unwrap_or(500.0);
        vec![
            check(get("visible").as_ref(), true),
            get("label")
                .as_ref()
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            format!("{radius:.0}"),
            check(get("on_target").as_ref(), false),
            whole(get(width).as_ref()).max(1).to_string(),
            hex(get("color").as_ref().and_then(colour).unwrap_or(u32::MAX)),
        ]
    };
    match array(t, S, "range_circles") {
        Some(rows) => rows
            .iter()
            .map(|v| row(&|k| v.get(k).cloned(), "line_thickness"))
            .collect(),
        None => counted(t, S, "range_circle_count")
            .map(|i| {
                row(
                    &|k| t.get(S, &format!("range_circle_{i}_{k}")).cloned(),
                    "thickness",
                )
            })
            .collect(),
    }
}

/// `name_beacons`.
fn beacons(t: &Toolbox) -> Vec<Row> {
    array(t, "Loot Beacons", "name_beacons")
        .unwrap_or_default()
        .iter()
        .map(|v| {
            vec![
                check(v.get("enabled"), true),
                text(v, "match"),
                hex(v.get("color").and_then(colour).unwrap_or(0)),
                v.get("rarities")
                    .map_or_else(|| "31".to_owned(), |r| whole(Some(r)).to_string()),
            ]
        })
        .collect()
}

/// An item list: `{"<model id>": "<name>"}`, as an older file's text too, or
/// its oldest form `[[<model id>, "<name>"]]`.
fn items(value: Option<&Value>) -> Vec<Row> {
    let read;
    let value = match value {
        Some(Value::String(s)) => match json::parse(s) {
            Ok(v) => {
                read = v;
                &read
            }
            Err(_) => return Vec::new(),
        },
        Some(v) => v,
        None => return Vec::new(),
    };
    match value {
        Value::Object(items) => items
            .iter()
            .filter_map(|(id, name)| Some(vec![name.as_str()?.to_owned(), id.clone()]))
            .collect(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| match item.items() {
                [id, name] => Some(vec![name.as_str()?.to_owned(), whole(Some(id)).to_string()]),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// A file of one entry a line (the chat filter's and the trade alerts').
pub(super) fn lines(text: &str) -> Vec<Row> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(MAX_ROWS)
        .map(|l| vec![l.to_owned()])
        .collect()
}

/// The hotkeys of the newer files, as the older one's sections: each is a
/// kind and its fields.
pub(super) fn hotkey_sections(entries: &[Value]) -> String {
    let mut out = String::new();
    for (i, entry) in entries.iter().enumerate() {
        let Some(Value::Object(fields)) = entry.get("fields") else {
            continue;
        };
        let fields = fields
            .iter()
            .filter_map(|(k, v)| Some((k.as_str(), v.as_str()?)));
        section(
            &mut out,
            &format!("hotkey-{i:04}:{}", text(entry, "type")),
            fields,
        );
    }
    out
}

/// The older file's hotkey sections as text.
pub(super) fn hotkey_text(ini: &Ini) -> String {
    let mut out = String::new();
    for (name, keys) in ini.sections() {
        if name.starts_with("hotkey-") {
            section(
                &mut out,
                name,
                keys.all().iter().map(|(k, v)| (k.as_str(), v.as_str())),
            );
        }
    }
    out
}

/// One section written: a line a field, whatever the texts hold.
fn section<'a>(out: &mut String, name: &str, fields: impl Iterator<Item = (&'a str, &'a str)>) {
    let line = |s: &str| s.replace(['\n', '\r'], " ");
    let _ = writeln!(out, "[{}]", line(name));
    for (key, value) in fields {
        let _ = writeln!(out, "{}={}", line(key), line(value));
    }
}

/// `builds.ini` as team builds, and its preferred skill orders.
pub(super) fn builds_of(ini: &Ini) -> (Vec<TeamBuild>, Vec<String>) {
    let orders = ini
        .keys("preferred_skill_orders")
        .all()
        .iter()
        .map(|(code, _)| code.clone())
        .collect();
    let teams = teams_of(ini, |keys| {
        let count = keys.get("count").and_then(|n| n.parse().ok()).unwrap_or(12);
        TeamBuild {
            show_numbers: keys.get("showNumbers").is_none_or(on),
            builds: (0..builds::MAX_BUILDS.min(count))
                .map(|i| Build {
                    pcons: keys
                        .get(&format!("pcons{i}"))
                        .unwrap_or_default()
                        .split(',')
                        .filter(|p| !p.is_empty())
                        .map(str::to_owned)
                        .collect(),
                    ..build_of(keys, i)
                })
                .collect(),
            ..TeamBuild::default()
        }
    });
    (teams, orders)
}

/// `herobuilds.ini` as team builds (eight slots, the player's first), and
/// their groups.
pub(super) fn hero_builds_of(ini: &Ini) -> (Vec<TeamBuild>, Vec<save::Group>) {
    let whole = |v: Option<&str>| v.and_then(|n| n.parse::<u32>().ok());
    let teams = teams_of(ini, |keys| TeamBuild {
        mode: whole(keys.get("mode")).unwrap_or(0),
        group: keys.get("group").unwrap_or_default().to_owned(),
        hero_slots: true,
        builds: (0..8)
            .map(|i| Build {
                hero: whole(keys.get(&format!("heroid{i}"))).unwrap_or(builds::NO_HERO),
                show_panel: keys.get(&format!("panel{i}")) == Some("1"),
                behavior: whole(keys.get(&format!("behavior{i}")))
                    .unwrap_or(builds::DEFAULT_BEHAVIOR),
                disabled_skills: keys
                    .get(&format!("dskills{i}"))
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0),
                ..build_of(keys, i)
            })
            .collect(),
        ..TeamBuild::default()
    });
    let groups = ini
        .sections()
        .filter(|(name, _)| name.starts_with("herobuildgroup"))
        .filter_map(|(_, keys)| {
            Some(save::Group {
                name: keys.get("name").filter(|n| !n.is_empty())?.to_owned(),
                sort_order: whole(keys.get("sort_order")).unwrap_or(u32::MAX),
            })
        })
        .collect();
    (teams, groups)
}

/// Every `builds…` section as a team: its name and id, the rest `team`'s.
fn teams_of(ini: &Ini, team: impl Fn(Keys<'_>) -> TeamBuild) -> Vec<TeamBuild> {
    ini.sections()
        .filter(|(name, _)| name.starts_with("builds"))
        .take(builds::MAX_TEAMS)
        .map(|(_, keys)| TeamBuild {
            name: keys.get("buildname").unwrap_or_default().to_owned(),
            ui_id: keys.get("uiid").unwrap_or_default().to_owned(),
            ..team(keys)
        })
        .collect()
}

/// Build `i` of a team's section: its name and code.
fn build_of(keys: Keys<'_>, i: usize) -> Build {
    Build {
        name: keys.get(&format!("name{i}")).unwrap_or_default().to_owned(),
        code: keys
            .get(&format!("template{i}"))
            .unwrap_or_default()
            .to_owned(),
        behavior: builds::DEFAULT_BEHAVIOR,
        ..Build::default()
    }
}

/// An `.ini`'s check box.
fn on(value: &str) -> bool {
    switch(&Value::String(value.to_owned())).unwrap_or(false)
}

/// `Markers.ini` as `Markers.json`; `None` without any shape.
pub(super) fn markers_of(ini: &Ini) -> Option<String> {
    let mut shapes = Shapes::default();
    for (section, keys) in ini.sections() {
        let get = |key: &str| keys.get(key);
        let value = |key: &str| get(key).map(|v| Value::String(v.to_owned()));
        #[allow(clippy::cast_possible_truncation, reason = "a map coordinate")]
        let f = |key: &str| value(key).as_ref().and_then(number).unwrap_or(0.0) as f32;
        let name = |default: &str| get("name").unwrap_or(default).to_owned();
        let map = get("map").and_then(|m| m.parse().ok()).unwrap_or(0);
        let visible = get("visible").is_none_or(on);
        let draw_on_terrain = get("draw_on_terrain").is_some_and(on);
        let paint = |default| value("color").as_ref().and_then(colour).unwrap_or(default);
        if section.starts_with("customline") {
            shapes.lines.push(Line {
                name: name("line"),
                p1: [f("x1"), f("y1")],
                p2: [f("x2"), f("y2")],
                colour: paint(0xFFFF_FFFF),
                map,
                visible,
                draw_on_terrain,
                width: LineWidth::from_json(None),
            });
        } else if section.starts_with("custommarker") {
            shapes.markers.push(Marker {
                name: name("marker"),
                pos: [f("x"), f("y")],
                size: f("size"),
                shape: if get("shape") == Some("1") {
                    MarkerShape::FullCircle
                } else {
                    MarkerShape::LineCircle
                },
                colour: paint(0x00FF_FFFF),
                map,
                visible,
                draw_on_terrain,
            });
        } else if section.starts_with("custompolygon") {
            shapes.polygons.push(Polygon {
                name: name("polygon"),
                points: (0..MAX_ROWS)
                    .map_while(|i| {
                        let [x, y] = ["x", "y"].map(|k| format!("point[{i}].{k}"));
                        (get(&x).is_some() && get(&y).is_some()).then(|| [f(&x), f(&y)])
                    })
                    .collect(),
                colour: paint(0xA0FF_FFFF),
                map,
                visible,
                draw_on_terrain,
                filled: get("filled").is_some_and(on),
            });
        }
    }
    let none = shapes.lines.is_empty() && shapes.markers.is_empty() && shapes.polygons.is_empty();
    (!none).then(|| to_json(&shapes))
}
