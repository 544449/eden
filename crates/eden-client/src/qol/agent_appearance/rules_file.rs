//! The rules file: the rules as
//! GWToolbox keeps them — `SettingsDoc` section `"Game Settings"`, key
//! `"appearance_rules"`, an array of `RuleSettings` (`LoadCustomAgents` /
//! `SaveCustomAgents`, `AgentAppearanceWindow.cpp` 614-639; glaze JSON,
//! members by name, enums as their numbers, colours `"0x%X"` strings,
//! `Color.h` 280-294).
//!
//! Eden's file is that section alone (`{"appearance_rules": [...]}`), in
//! Eden's settings folder: a GWToolbox `Game Settings.json` reads as one
//! (its other keys are ignored).
//!
//! | Member | Encoding (`.h`) |
//! |---|---|
//! | `shape` | `Shape_e`: -1 none, 0 Tear, 1 Circle, 2 Quad, 3 `LegacyBigCircle` (read as Circle), 4 Star |
//! | `agent_types` | a mask of `1 << type` (1 Any, 2 Item, 3 Gadget, 4 NPC, 5 Player); an old file's single `agent_type` reads as its bit (absent: NPC) |
//! | `combat_state`, `weapon_state` | 0 yes, 1 no, 2 either |
//! | `dead_states`, `quest_states`, `boss_states`, `targettable_states` | 1 yes, 2 no, else either (`RebuildRuleMatchers`' `add_states`) |
//! | `target_state`, `player_relation` | their enums' order |
//! | `allegiances` | a mask of `1 << allegiance` (0 any); an old file's single `allegiance` reads as its bit when > 0 |
//! | `circle` | `{filled, line_thickness}`; `match_language` a `Language` number (255 the client's) |
//! | `enc_name` (`3d274ecd3`) | an array of `u16`, the encoded name matched exactly (absent or empty: any) |
//!
//! (`ee3c113c0`): a rule with no `override_color` member was saved by
//! GWToolbox 8.34 and is migrated on read: each override flag from its
//! colour's alpha, a non-zero `mapId` as `map_ids`, a positive `size` as
//! `scale` against the file's `size_default` (100 when absent: GWToolbox's
//! `BaseMarkerSize`; assumed for Eden's own file, which holds none).
//!
//! `ec1649b4a`: a rule's old `gadget_state` 1 (closed locked chest) or 2
//! (opened) reads as the locked chest's encoded name (unless the rule has
//! one) with `targettable_states` 1 or 2; `gadget_state` 3 (other gadget)
//! is dropped. A rule with no `override_border_thickness` member overrides
//! the thickness when it is above 0 (the old rule: 0 was "not set").
//!
//! # Input limits
//!
//! - **Minimum valid input:** a JSON object; without `appearance_rules` it is
//!   "no rules saved" (`None`: GWToolbox seeds its defaults).
//! - **Maximum allocation:** the text's own size (the JSON tree).
//! - **Unknown members, wrong types, out-of-range numbers:** ignored; the
//!   member keeps `RuleSettings`' default (glaze's lenient read).
//!
//! Source: format transcribed from GWToolbox++.

use super::{AgentType, LAYERS, Relation, Rule, Shape, TargetState, Tri};
use crate::qol::builds::json::{self, JsonError, Value};
use crate::qol::builds::save::{Out, text};

/// The section key.
pub const KEY: &str = "appearance_rules";

/// `Shape_e` from `Tear` (0) to `Star` (4); 3 is `LegacyBigCircle`, read as
/// a circle (`f286acaf6` `AppendRules`).
pub(crate) const SHAPES: [Shape; 5] = [
    Shape::Tear,
    Shape::Circle,
    Shape::Quad,
    Shape::Circle,
    Shape::Star,
];
const TYPES: [AgentType; 5] = [
    AgentType::Any,
    AgentType::Item,
    AgentType::Gadget,
    AgentType::Npc,
    AgentType::Player,
];
const TARGETS: [TargetState; 4] = [
    TargetState::Either,
    TargetState::Targeted,
    TargetState::NotTargeted,
    TargetState::Marked,
];
const RELATIONS: [Relation; 7] = [
    Relation::Any,
    Relation::Me,
    Relation::Other,
    Relation::Friend,
    Relation::Guild,
    Relation::MyParty,
    Relation::InParty,
];

/// A whole number in `i64` range.
fn int(v: &Value) -> Option<i64> {
    match v {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "range-checked whole number"
        )]
        Value::Number(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => Some(*n as i64),
        _ => None,
    }
}

/// `strtoul(s, 16)` over a `"0x…"` colour.
fn colour(v: &Value) -> Option<u32> {
    let s = v.as_str()?.trim();
    let hex = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    u32::from_str_radix(hex, 16).ok()
}

fn pick<T: Copy>(table: &[T], index: Option<i64>) -> Option<T> {
    table.get(usize::try_from(index?).ok()?).copied()
}

/// `combat_state` / `weapon_state`.
fn tri_enum(v: Option<i64>) -> Option<Tri> {
    pick(&[Tri::Yes, Tri::No, Tri::Either], v)
}

/// A `*_states` mask.
const fn tri_mask(v: i64) -> Tri {
    match v {
        1 => Tri::Yes,
        2 => Tri::No,
        _ => Tri::Either,
    }
}

/// The rule's text and list members: name, group, match name, maps, encoded name.
fn read_names(o: &Value, r: &mut Rule) {
    let get = |k: &str| o.get(k);
    if let Some(s) = get("name").and_then(Value::as_str) {
        s.clone_into(&mut r.name);
    }
    if let Some(s) = get("group").and_then(Value::as_str) {
        s.clone_into(&mut r.group);
    }
    if let Some(s) = get("match_name").and_then(Value::as_str) {
        s.clone_into(&mut r.match_name);
    }
    if let Some(v) = get("map_ids").filter(|v| matches!(v, Value::Array(_))) {
        r.map_ids = v.items().iter().filter_map(Value::as_u32).collect();
    }
    if let Some(v) = get("enc_name").filter(|v| matches!(v, Value::Array(_))) {
        r.enc_name = v
            .items()
            .iter()
            .filter_map(|u| u.as_u32().and_then(|u| u16::try_from(u).ok()))
            .collect();
    }
}

/// One `RuleSettings` object over the defaults.
fn rule(o: &Value, base_size: f32) -> Rule {
    let mut r = Rule::default();
    let get = |k: &str| o.get(k);
    let flag = |k: &str, into: &mut bool| {
        if let Some(v) = get(k).and_then(Value::as_bool) {
            *into = v;
        }
    };
    flag("active", &mut r.active);
    flag("outpost_only", &mut r.outpost_only);
    flag("override_color", &mut r.override_color);
    flag("override_text_color", &mut r.override_text_color);
    flag("override_border_color", &mut r.override_border_color);
    flag("stop_processing_rules", &mut r.stop);
    flag("selectable", &mut r.selectable);
    flag("override_brightness", &mut r.override_brightness);
    read_names(o, &mut r);
    read_f286(o, &mut r);
    let n = |k: &str| get(k).and_then(int);
    if let Some(t) = tri_enum(n("combat_state")) {
        r.combat = t;
    }
    if let Some(t) = tri_enum(n("weapon_state")) {
        r.weapon = t;
    }
    read_states_and_colours(o, &mut r);
    match n("shape") {
        Some(-1) => r.shape = Shape::None,
        s => {
            if let Some(shape) = pick(&SHAPES, s) {
                r.shape = shape;
            }
        }
    }
    // A number past the f32 range casts to `inf`, which would be saved as the
    // bare token `inf` and break the file: it is ignored as a non-number is.
    #[allow(clippy::cast_possible_truncation, reason = "a marker scale")]
    let float = |k: &str| match get(k) {
        Some(Value::Number(f)) if f.is_finite() => Some(*f as f32).filter(|f| f.is_finite()),
        _ => None,
    };
    if let Some(f) = float("scale") {
        r.scale = f;
    }
    if let Some(f) = float("border_thickness") {
        r.border_thickness = f;
    }
    // `override_shape` / `override_scale`, else set when the value is (the
    // old rule: a shape or a positive scale was "set").
    match get("override_shape").and_then(Value::as_bool) {
        Some(on) => r.override_shape = on,
        None => r.override_shape = r.shape != Shape::None,
    }
    if let Some(id) = get("identifier").and_then(Value::as_u32) {
        r.identifier = id;
    }
    if let Some(t) = pick(&TARGETS, n("target_state")) {
        r.target = t;
    }
    if let Some(t) = pick(&RELATIONS, n("player_relation")) {
        r.relation = t;
    }
    // `ec1649b4a` `LoadCustomAgents`: the removed chest gadget states.
    if let Some(state @ (1 | 2)) = n("gadget_state") {
        if r.enc_name.is_empty() {
            r.enc_name = crate::qol::lockpicks::LOCKED_CHEST_NAME.to_vec();
        }
        r.targettable = tri_mask(state);
    }
    match get("override_border_thickness").and_then(Value::as_bool) {
        Some(on) => r.override_border_thickness = on,
        None => r.override_border_thickness = r.border_thickness > 0.0,
    }
    if let Some(p) = n("profession").and_then(|p| u8::try_from(p).ok()) {
        r.profession = p;
    }
    if let Some(l) = n("layer")
        .and_then(|l| usize::try_from(l).ok())
        .filter(|&l| l < LAYERS)
    {
        r.layer = l;
    }
    if get("override_color").is_none() {
        migrate_834(&mut r, o, base_size);
    }
    match get("override_scale").and_then(Value::as_bool) {
        Some(on) => r.override_scale = on,
        None => r.override_scale = r.scale > 0.0,
    }
    // `f286acaf6`: an old spirit ring (layer 0, no scale, a circle in its
    // colour, a spirit's encoded name) becomes the range ring.
    let spirit = super::SPIRITS
        .iter()
        .any(|(enc, _)| !r.enc_name.is_empty() && r.enc_name == *enc);
    if r.layer == 0 && r.scale == 0.0 && r.override_color && r.shape == Shape::Circle && spirit {
        super::place_spirit_range(&mut r, base_size);
    }
    r
}

/// The state masks and the three colours.
fn read_states_and_colours(o: &Value, r: &mut Rule) {
    for (k, into) in [
        ("dead_states", &mut r.dead),
        ("quest_states", &mut r.quest),
        ("boss_states", &mut r.boss),
        ("targettable_states", &mut r.targettable),
    ] {
        if let Some(v) = o.get(k).and_then(int) {
            *into = tri_mask(v);
        }
    }
    for (k, into) in [
        ("color", &mut r.color),
        ("color_text", &mut r.color_text),
        ("border_color", &mut r.border_color),
    ] {
        if let Some(c) = o.get(k).and_then(colour) {
            *into = c;
        }
    }
}

/// `f286acaf6`'s members: the type and allegiance masks (else the old single
/// `agent_type` / `allegiance`), the name's language, the brightness and the
/// circle style.
fn read_f286(o: &Value, r: &mut Rule) {
    let n = |k: &str| o.get(k).and_then(int);
    // `allegiances`, else the old single `allegiance` (> 0 its bit, else any).
    match o.get("allegiances").and_then(Value::as_u32) {
        Some(mask) => r.allegiances = mask,
        None => {
            r.allegiances = n("allegiance")
                .and_then(|a| u8::try_from(a).ok())
                .filter(|&a| a > 0)
                .map_or(0, super::allegiance_bit);
        }
    }
    // `agent_types`, else the old single `agent_type` (1 Any .. 5 Player;
    // absent: NPC, `RuleSettings`' old default).
    match o.get("agent_types").and_then(Value::as_u32) {
        Some(mask) if mask != 0 => r.agent_types = mask,
        Some(_) => {}
        None => {
            let legacy = pick(&TYPES, n("agent_type").map(|v| v.saturating_sub(1)))
                .unwrap_or(AgentType::Npc);
            r.agent_types = if legacy == AgentType::Any {
                super::ALL_AGENT_TYPES
            } else {
                super::type_bit(legacy)
            };
        }
    }
    if let Some(l) = n("match_language").and_then(|l| u8::try_from(l).ok()) {
        r.match_language = l;
    }
    // A number past the f32 range is ignored, as in `rule`.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a brightness and a line thickness"
    )]
    let float = |v: Option<&Value>| match v {
        Some(Value::Number(f)) if f.is_finite() => Some(*f as f32).filter(|f| f.is_finite()),
        _ => None,
    };
    if let Some(f) = float(o.get("brightness")) {
        r.brightness = f.clamp(-1.0, 1.0);
    }
    if let Some(c) = o.get("circle").filter(|v| matches!(v, Value::Object(_))) {
        if let Some(filled) = c.get("filled").and_then(Value::as_bool) {
            r.circle.filled = filled;
        }
        if let Some(f) = float(c.get("line_thickness")) {
            r.circle.line_thickness = f.max(0.0);
        }
    }
}

/// (`ee3c113c0`): a GWToolbox 8.34 rule (no `override_color`): the
/// overrides from the colours' alpha, `mapId` → `map_ids`, `size` → `scale`
/// against `base_size`.
fn migrate_834(r: &mut Rule, o: &Value, base_size: f32) {
    let visible = |c: u32| c >> 24 != 0;
    r.override_color = visible(r.color);
    r.override_text_color = visible(r.color_text);
    r.override_border_color = visible(r.border_color);
    if let Some(map) = o.get("mapId").and_then(Value::as_u32).filter(|&m| m != 0) {
        r.map_ids = vec![map];
    }
    #[allow(clippy::cast_possible_truncation, reason = "a marker size")]
    let size = match o.get("size") {
        Some(Value::Number(f)) if f.is_finite() && *f > 0.0 => Some(*f as f32),
        _ => None,
    };
    if let Some(scale) = size.map(|size| size / base_size).filter(|s| s.is_finite()) {
        r.scale = scale;
    }
}

/// `LoadCustomAgents`: the saved rules, or `None` when the section has no
/// `appearance_rules` (GWToolbox then seeds `SeedDefaults`).
///
/// # Errors
///
/// The text is not JSON, not an object, or `appearance_rules` is not an
/// array (GWToolbox's "Failed to parse appearance rules").
pub fn parse(text: &str) -> Result<Option<Vec<Rule>>, JsonError> {
    let root = json::parse(text)?;
    if !matches!(root, Value::Object(_)) {
        return Err(JsonError::Unexpected(0));
    }
    let Some(list) = root.get(KEY) else {
        return Ok(None);
    };
    if !matches!(list, Value::Array(_)) {
        return Err(JsonError::Unexpected(0));
    }
    // `BaseMarkerSize`: the file's `size_default` when it is positive.
    #[allow(clippy::cast_possible_truncation, reason = "a marker size")]
    let base_size = match root.get("size_default") {
        Some(Value::Number(f)) if f.is_finite() && *f > 0.0 => *f as f32,
        _ => 100.0,
    };
    Ok(Some(
        list.items().iter().map(|o| rule(o, base_size)).collect(),
    ))
}

/// One rule's members that `to_json` writes as numbers or hex text, in its
/// `raw` / `get` index order.
fn rule_fields(r: &Rule) -> [String; 23] {
    let hex = |c: u32| format!("0x{c:X}");
    let tri_enum = |t: Tri| match t {
        Tri::Yes => 0,
        Tri::No => 1,
        Tri::Either => 2,
    };
    let tri_mask = |t: Tri| match t {
        Tri::Yes => 1,
        Tri::No => 2,
        Tri::Either => 0,
    };
    let index = |found: Option<usize>| found.unwrap_or(0).to_string();
    [
        tri_enum(r.combat).to_string(),
        tri_enum(r.weapon).to_string(),
        r.allegiances.to_string(),
        tri_mask(r.dead).to_string(),
        tri_mask(r.quest).to_string(),
        hex(r.color),
        hex(r.color_text),
        SHAPES
            .iter()
            .position(|&s| s == r.shape)
            .map_or_else(|| "-1".to_owned(), |i| i.to_string()),
        r.scale.to_string(),
        r.agent_types.to_string(),
        index(TARGETS.iter().position(|&t| t == r.target)),
        index(RELATIONS.iter().position(|&t| t == r.relation)),
        tri_mask(r.targettable).to_string(),
        r.profession.to_string(),
        tri_mask(r.boss).to_string(),
        hex(r.border_color),
        r.border_thickness.to_string(),
        r.layer.to_string(),
        r.identifier.to_string(),
        r.brightness.to_string(),
        r.circle.line_thickness.to_string(),
        r.match_language.to_string(),
        String::new(),
    ]
}

/// `SaveCustomAgents`: the section with `rules`, members in `RuleSettings`'
/// declaration order.
#[must_use]
pub fn to_json(rules: &[Rule]) -> String {
    let owned: Vec<[String; 23]> = rules.iter().map(rule_fields).collect();
    text(&Out::Object(vec![(KEY, Out::Array(items(rules, &owned)))]))
}

/// `ExportRules` / `WriteRuleFile`: `rules` as the bare array GWToolbox's
/// "Export rules..." writes.
#[must_use]
pub fn to_export_json(rules: &[Rule]) -> String {
    let owned: Vec<[String; 23]> = rules.iter().map(rule_fields).collect();
    text(&Out::Array(items(rules, &owned)))
}

/// `ImportRules` / `ReadRuleFile`: the rules of an exported file — the bare
/// array GWToolbox's "Export rules..." writes, or a section holding
/// `appearance_rules` (Eden's own rules file, GWToolbox's older
/// `Game Settings.json`). Each rule is read as [`parse`] reads it.
///
/// # Errors
///
/// The text is not JSON, or neither an array nor an object with an
/// `appearance_rules` array.
pub fn parse_import(text: &str) -> Result<Vec<Rule>, JsonError> {
    let root = json::parse(text)?;
    match root {
        Value::Array(_) => Ok(root.items().iter().map(|o| rule(o, 100.0)).collect()),
        _ => parse(text)?.ok_or(JsonError::Unexpected(0)),
    }
}

/// Each rule as its JSON object, members in `RuleSettings`' declaration
/// order (`owned`: [`rule_fields`] of each).
fn items<'a>(rules: &'a [Rule], owned: &'a [[String; 23]]) -> Vec<Out<'a>> {
    rules
        .iter()
        .zip(owned)
        .map(|(r, s)| {
            let raw = |i: usize| Out::Raw(s.get(i).map_or("0", String::as_str));
            Out::Object(vec![
                ("active", Out::Bool(r.active)),
                ("name", Out::Str(&r.name)),
                ("group", Out::Str(&r.group)),
                (
                    "map_ids",
                    Out::Array(r.map_ids.iter().map(|&m| Out::Num(u64::from(m))).collect()),
                ),
                ("combat_state", raw(0)),
                ("weapon_state", raw(1)),
                ("allegiances", raw(2)),
                ("dead_states", raw(3)),
                ("quest_states", raw(4)),
                ("color", Out::Str(s.get(5).map_or("0x0", String::as_str))),
                (
                    "color_text",
                    Out::Str(s.get(6).map_or("0x0", String::as_str)),
                ),
                ("shape", raw(7)),
                (
                    "circle",
                    Out::Object(vec![
                        ("filled", Out::Bool(r.circle.filled)),
                        ("line_thickness", raw(20)),
                    ]),
                ),
                ("override_shape", Out::Bool(r.override_shape)),
                ("override_brightness", Out::Bool(r.override_brightness)),
                ("brightness", raw(19)),
                ("scale", raw(8)),
                ("override_scale", Out::Bool(r.override_scale)),
                ("agent_types", raw(9)),
                ("identifier", raw(18)),
                ("match_name", Out::Str(&r.match_name)),
                ("match_language", raw(21)),
                (
                    "enc_name",
                    Out::Array(r.enc_name.iter().map(|&u| Out::Num(u64::from(u))).collect()),
                ),
                ("target_state", raw(10)),
                ("player_relation", raw(11)),
                ("outpost_only", Out::Bool(r.outpost_only)),
                ("targettable_states", raw(12)),
                ("profession", raw(13)),
                ("boss_states", raw(14)),
                (
                    "border_color",
                    Out::Str(s.get(15).map_or("0x0", String::as_str)),
                ),
                ("border_thickness", raw(16)),
                (
                    "override_border_thickness",
                    Out::Bool(r.override_border_thickness),
                ),
                ("override_color", Out::Bool(r.override_color)),
                ("override_text_color", Out::Bool(r.override_text_color)),
                ("override_border_color", Out::Bool(r.override_border_color)),
                ("stop_processing_rules", Out::Bool(r.stop)),
                ("selectable", Out::Bool(r.selectable)),
                ("layer", raw(17)),
            ])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]

    use super::{parse, parse_import, to_export_json, to_json};
    use crate::qol::agent_appearance::{
        AgentType, Shape, Tri, allegiance_bit, default_rules, type_bit,
    };

    /// `ExportRules` writes the bare array and `ImportRules` reads it back;
    /// the import also takes a section file (Eden's own) and refuses a
    /// file that is neither. Catches the export wrapped in the section, an
    /// array refused, or a section without the key read as no rules.
    #[test]
    fn exported_rules_import_as_an_array_or_a_section() {
        let rules = default_rules(100.0);
        let text = to_export_json(&rules);
        assert!(text.trim_start().starts_with('['), "a bare array");
        assert!(!text.contains("\"appearance_rules\""));
        assert_eq!(parse_import(&text).expect("an array"), rules);
        assert_eq!(parse_import(&to_json(&rules)).expect("a section"), rules);
        assert_eq!(parse_import("[]").expect("empty"), Vec::new());
        assert!(parse_import("{\"other\": 1}").is_err(), "no rules in it");
        assert!(parse_import("7").is_err());
        assert!(parse_import("[{").is_err(), "truncated");
    }

    /// The seeded rules survive the file; GWToolbox's encodings read back.
    #[test]
    fn the_rules_round_trip_in_gwtoolboxs_encoding() {
        let rules = default_rules(100.0);
        let text = to_json(&rules);
        assert!(text.contains("\"appearance_rules\""));
        assert_eq!(parse(&text).expect("parses"), Some(rules));
        let gwtb = r#"{"other": 1, "appearance_rules": [
            {"active": false, "shape": 3, "agent_type": 5, "dead_states": 1, "combat_state": 1,
             "allegiance": 3, "color": "0xFF00FF00", "layer": 2, "unknown": [1]}
        ]}"#;
        let r = parse(gwtb).expect("parses").expect("rules");
        assert_eq!(r.len(), 1);
        let r = &r[0];
        assert!(!r.active);
        assert_eq!(
            (
                r.shape,
                r.agent_types,
                r.dead,
                r.combat,
                r.allegiances,
                r.color,
                r.layer
            ),
            (
                Shape::Circle,
                type_bit(AgentType::Player),
                Tri::Yes,
                Tri::No,
                allegiance_bit(3),
                0xFF00_FF00,
                2
            )
        );
        assert!(r.override_shape && !r.override_scale && r.selectable);
    }

    /// A scale or border past the f32 range (and an 8.34 size against a tiny
    /// default) is ignored, so the rules still save as JSON and read back.
    /// An `inf` would save as a bare `inf`, and the next load would refuse
    /// the whole file.
    #[test]
    fn an_out_of_range_scale_keeps_the_file_readable() {
        let text = r#"{"size_default": 1e-40, "appearance_rules": [
            {"scale": 1e39, "border_thickness": -1e39, "override_color": true},
            {"color": "0xFF00FF00", "size": 1e30}
        ]}"#;
        let rules = parse(text).expect("parses").expect("rules");
        assert!(
            rules
                .iter()
                .all(|r| r.scale.is_finite() && r.border_thickness.is_finite())
        );
        let again = to_json(&rules);
        assert_eq!(parse(&again).expect("the saved file parses"), Some(rules));
    }

    /// `enc_name` round-trips as an array of
    /// words; a GWToolbox 8.34 rule (no `override_color`) gets its overrides
    /// from its colours' alpha, `mapId` as `map_ids` and `size` against the
    /// file's `size_default`; an 8.35 rule is left alone. Catches the field
    /// dropped, or the migration skipped or run on 8.35 rules.
    #[test]
    fn enc_name_round_trips_and_8_34_rules_migrate() {
        let mut rules = default_rules(100.0);
        assert_eq!(rules[1].enc_name, [0xF8E, 0xA89B, 0xF683, 0x12CA]);
        rules[1].enc_name = vec![0x815, 0xAE2];
        let text = to_json(&rules);
        assert!(text.contains("\"enc_name\""), "{text}");
        assert_eq!(parse(&text).expect("parses"), Some(rules));
        let old = r#"{"size_default": 50, "appearance_rules": [
            {"color": "0xFF00FF00", "color_text": "0x0", "border_color": "0x80000000",
             "mapId": 248, "size": 75},
            {"color": "0xFF00FF00", "override_color": false, "mapId": 248, "size": 75}
        ]}"#;
        let r = parse(old).expect("parses").expect("rules");
        let (a, b) = (&r[0], &r[1]);
        assert_eq!(
            (
                a.override_color,
                a.override_text_color,
                a.override_border_color
            ),
            (true, false, true)
        );
        assert_eq!(a.map_ids, [248]);
        assert!((a.scale - 1.5).abs() < 1e-6, "{}", a.scale);
        assert!(
            !b.override_color && b.map_ids.is_empty() && b.scale == 0.0,
            "8.35"
        );
    }

    /// `ec1649b4a`: the old chest gadget states read as the locked chest's
    /// encoded name and a Targettable state (other gadget: dropped); an old
    /// thickness above 0 keeps its override, a new rule's override of 0
    /// removes the border; the chest defaults match a targettable (closed)
    /// and an untargettable (opened) chest by name. Catches the migration
    /// skipped, the override ignored, or the flag left out of the compile.
    #[test]
    fn chest_states_migrate_and_thickness_overrides() {
        use crate::qol::agent_appearance::{
            Defaults, MatchKey, Rules, enc_name_hash, flag, resolve,
        };
        use crate::qol::lockpicks::LOCKED_CHEST_NAME;
        let old = r#"{"appearance_rules": [
            {"override_color": true, "agent_type": 3, "gadget_state": 1, "border_thickness": 5},
            {"override_color": true, "agent_type": 3, "gadget_state": 2, "enc_name": [7]},
            {"override_color": true, "agent_type": 3, "gadget_state": 3},
            {"override_color": true, "border_thickness": 0, "override_border_thickness": true}
        ]}"#;
        let r = parse(old).expect("parses").expect("rules");
        assert_eq!(
            (r[0].enc_name.as_slice(), r[0].targettable),
            (LOCKED_CHEST_NAME.as_slice(), Tri::Yes)
        );
        assert_eq!(
            (r[1].enc_name.as_slice(), r[1].targettable),
            (&[7][..], Tri::No)
        );
        assert!(r[2].enc_name.is_empty() && r[2].targettable == Tri::Either);
        assert!(r[0].override_border_thickness && !r[1].override_border_thickness);
        let d = Defaults {
            shape: Shape::Tear,
            color: 0xFFFF_FFFF,
            agent_border: 0.0,
            target_border: 50.0,
            size: 100.0,
            damaged_modifier: 0,
            circle: crate::qol::agent_appearance::CircleStyle::default(),
        };
        assert_eq!(
            resolve(&[&r[3]], &d, true, false).layers[0].border_thickness,
            0.0
        );
        assert_eq!(parse(&to_json(&r)).expect("parses"), Some(r.clone()));
        // A migrated chest rule (one gadget type) matches the chest by name.
        let rules = Rules::compile(vec![r[0].clone()], 0, false);
        let chest = |flags| MatchKey {
            kind: AgentType::Gadget,
            enc_name: enc_name_hash(&LOCKED_CHEST_NAME),
            flags,
            ..MatchKey::default()
        };
        assert_eq!(rules.matches(&chest(flag::TARGETTABLE)).len(), 1);
        assert_eq!(
            rules.matches(&chest(0)),
            Vec::<&crate::qol::agent_appearance::Rule>::new()
        );
    }

    /// A file as Eden wrote it before `f286acaf6` (its seeded spirit ring,
    /// enemy and self rules, in that `to_json`'s member order) loads through
    /// the migration: `BigCircle` 3 as a circle, the single `agent_type` /
    /// `allegiance` as one-bit masks, a set scale / shape as overridden, the
    /// new fields at their defaults; and saves back in the new members.
    /// Catches the legacy members ignored, a mask read as a number, the
    /// overrides left off.
    #[test]
    fn an_old_eden_rules_file_loads_through_the_migration() {
        use crate::qol::agent_appearance::{LANGUAGE_UNKNOWN, allegiance};
        let old = r#"{"appearance_rules":[
{"active":true,"name":"","group":"","map_ids":[],"combat_state":2,"weapon_state":2,"allegiance":-1,"dead_states":2,"quest_states":0,"color":"0x3200FF00","color_text":"0x0","shape":3,"scale":30,"agent_type":4,"identifier":0,"match_name":"","enc_name":[3982,43163,63107,4810],"target_state":0,"player_relation":0,"outpost_only":false,"targettable_states":0,"profession":0,"boss_states":0,"border_color":"0x0","border_thickness":0,"override_border_thickness":false,"override_color":true,"override_text_color":false,"override_border_color":false,"stop_processing_rules":true,"layer":1},
{"active":true,"name":"","group":"","map_ids":[],"combat_state":2,"weapon_state":2,"allegiance":3,"dead_states":2,"quest_states":0,"color":"0xFFF00000","color_text":"0x0","shape":-1,"scale":1,"agent_type":4,"identifier":0,"match_name":"","enc_name":[],"target_state":0,"player_relation":0,"outpost_only":false,"targettable_states":0,"profession":0,"boss_states":0,"border_color":"0x0","border_thickness":0,"override_border_thickness":false,"override_color":true,"override_text_color":false,"override_border_color":false,"stop_processing_rules":false,"layer":0},
{"active":true,"name":"","group":"","map_ids":[],"combat_state":2,"weapon_state":2,"allegiance":-1,"dead_states":2,"quest_states":0,"color":"0xFFFF8000","color_text":"0x0","shape":-1,"scale":1,"agent_type":5,"identifier":0,"match_name":"","enc_name":[],"target_state":0,"player_relation":1,"outpost_only":false,"targettable_states":0,"profession":0,"boss_states":0,"border_color":"0x0","border_thickness":0,"override_border_thickness":false,"override_color":true,"override_text_color":false,"override_border_color":false,"stop_processing_rules":false,"layer":0}
]}"#;
        let r = parse(old).expect("parses").expect("rules");
        assert_eq!(r.len(), 3);
        let ring = &r[0];
        assert_eq!(
            (ring.shape, ring.agent_types, ring.allegiances, ring.layer),
            (Shape::Circle, type_bit(AgentType::Npc), 0, 1)
        );
        assert!(ring.override_shape && ring.override_scale && ring.selectable);
        assert_eq!((ring.scale, ring.dead), (30.0, Tri::No));
        assert_eq!(r[1].allegiances, allegiance_bit(allegiance::ENEMY));
        assert!(!r[1].override_shape && r[1].override_scale);
        assert_eq!(r[2].agent_types, type_bit(AgentType::Player));
        assert!(
            r.iter()
                .all(|r| r.match_language == LANGUAGE_UNKNOWN && !r.override_brightness)
        );
        let saved = to_json(&r);
        assert!(saved.contains("\"agent_types\"") && !saved.contains("\"agent_type\""));
        assert!(saved.contains("\"allegiances\"") && saved.contains("\"circle\""));
        assert_eq!(parse(&saved).expect("parses"), Some(r));
    }

    /// Malformed files: no section key is "nothing saved"; a non-array or
    /// non-object is an error; bad members keep their defaults.
    #[test]
    fn malformed_rule_files_are_refused_or_defaulted() {
        assert_eq!(parse("{}").expect("an object"), None);
        assert!(parse("[]").is_err());
        assert!(parse("{\"appearance_rules\": 3}").is_err());
        assert!(parse("{\"appearance_rules\": [").is_err());
        let r = parse(
            r#"{"appearance_rules": [{"shape": 99, "layer": 9, "color": "zz", "allegiance": -1}]}"#,
        )
        .expect("parses")
        .expect("rules");
        assert_eq!(
            (r[0].shape, r[0].layer, r[0].color, r[0].allegiances),
            (Shape::None, 0, 0, 0)
        );
    }
}
