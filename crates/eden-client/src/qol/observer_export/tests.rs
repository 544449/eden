use std::collections::BTreeMap;

use super::{AgentInfo, Json, Match, PartyInfo, export_v1, file_name, sanitise_filename, stamp};
use crate::qol::observer_stats::{ObserverStats, id};

const RED: u32 = 1;
const BLUE: u32 = 2;
const ANN: u32 = 11;
const BOB: u32 = 21;
const SKILL: u32 = 7;

/// A small invented match: Ann (Red) hits Bob (Blue) with a critical,
/// Bob uses skill 7 on Ann, Bob dies.
fn stats() -> ObserverStats {
    let mut s = ObserverStats::default();
    s.set_party(ANN, RED);
    s.set_party(BOB, BLUE);
    let f = |v: f32| v.to_bits();
    s.notify(id::ATTACK_STARTED, ANN, BOB, 0, false, 0);
    s.notify(id::CRITICAL, BOB, ANN, f(-0.2), true, 480);
    s.notify(id::ATTACK_FINISHED, ANN, 0, 0, false, 0);
    s.notify(id::SKILL_STARTED, BOB, ANN, SKILL, false, 0);
    s.notify(id::SKILL_FINISHED, BOB, 0, 0, false, 0);
    s.state(BOB, true);
    s
}

fn export(skill_names: &BTreeMap<u32, String>) -> super::Export {
    let parties = [
        PartyInfo {
            id: RED,
            guild: Some(("Red Guild".to_owned(), "RG".to_owned())),
            members: vec![ANN],
        },
        PartyInfo {
            id: BLUE,
            guild: None,
            members: vec![BOB],
        },
    ];
    let agents = [
        AgentInfo {
            id: ANN,
            name: Some(" Ann Example ".to_owned()),
            professions: Some((1, 3)),
        },
        AgentInfo {
            id: BOB,
            name: Some("Bob Example [Hench]".to_owned()),
            professions: None,
        },
    ];
    export_v1(
        &stats(),
        &Match {
            parties: &parties,
            agents: &agents,
            map_id: Some(55),
            skill_names,
            match_type: "MAT",
            match_date: "2026-10-31",
            mat_round: "Finals",
            exported_at_local: "2026-10-31T09-45-33",
            trim_hench_names: false,
        },
    )
}

/// `ToJSON_V_1_0` over what Eden tracks: GWToolbox's keys, sorted as its
/// `std::map` writes them; the match's name is the parties' display names
/// joined by " vs " (a guild's `name [tag]`; a party without one is its
/// first member's sanitized name + "'s team", `ObservableParty`); the file
/// is named after it.
/// Fails when the "'s team" fallback is dropped, `sanitized` is not applied or
/// the skill's `skill_id` is not added to `skills_used`.
#[test]
fn the_match_file_holds_gwtoolboxs_keys_for_what_eden_tracks() {
    let names = BTreeMap::from([(SKILL, "Skill Seven".to_owned())]);
    let e = export(&names);
    let j = &e.json;
    assert!(
        j.starts_with("{\"agents\":{\"by_id\":{\"11\":{\"agent_id\":11,"),
        "{j}"
    );
    assert!(j.ends_with("\"verson\":\"1.0\"}"), "{j}");
    assert!(
        j.contains("\"name\":\"Red Guild [RG] vs Bob Example's team\""),
        "{j}"
    );
    assert_eq!(e.file_name, "Red_Guild_[RG]_vs_Bob_Example's_team.json");
    assert!(j.contains(&format!("\"filename\":\"{}\"", e.file_name)));
    // The agents: names as GWToolbox derives them.
    assert!(j.contains("\"display_name\":\"Ann Example\""), "{j}");
    assert!(
        j.contains("\"debug_name\":\"(11) \\\" Ann Example \\\"\""),
        "{j}"
    );
    assert!(j.contains("\"sanitized_name\":\"Bob Example\""), "{j}");
    assert!(j.contains("\"primary\":1,"), "{j}");
    // Bob's death is Ann's kill and Red's.
    assert!(j.contains("\"deaths\":1"), "{j}");
    assert!(
        j.contains(
            "\"parties\":{\"by_id\":{\"1\":{\"agent_ids\":[11],\"display_name\":\"Red Guild [RG]\",\"is_defeated\":false,\"name\":\"Red Guild\""
        ),
        "{j}"
    );
    assert!(j.contains("\"kdr_str\":\"1.00\""), "{j}");
    // Bob's skill, with its id and name.
    assert!(j.contains("\"skill_ids_used\":[7]"), "{j}");
    assert!(j.contains("\"skill_id\":7}"), "{j}");
    assert!(
        j.contains(
            "\"skills\":{\"by_id\":{\"7\":{\"name\":\"Skill Seven\",\"skill_id\":7}},\"ids\":[7]}"
        ),
        "{j}"
    );
    assert!(j.contains("\"map\":{\"map_id\":55}"), "{j}");
    // The window's match information.
    assert!(j.contains("\"match_type\":\"MAT\""), "{j}");
    assert!(j.contains("\"mat_round\":\"Finals\""), "{j}");
    assert!(j.contains("\"match_date\":\"2026-10-31\""), "{j}");
}

/// A stored pick names its choice: 0 none, 1 the first, past the end
/// none. Catches an off-by-one.
#[test]
fn a_stored_pick_names_its_choice() {
    use super::{MAT_ROUNDS, MATCH_TYPES, picked};
    assert_eq!(picked(&MATCH_TYPES, 0), "");
    assert_eq!(picked(&MATCH_TYPES, 1), "AT A");
    assert_eq!(picked(&MATCH_TYPES, 4), "MAT");
    assert_eq!(picked(&MATCH_TYPES, 7), "");
    assert_eq!(picked(&MAT_ROUNDS, 5), "Finals");
}

/// A `YYYY-MM-DD` date is stored and comes back; other text is not.
/// Catches a swapped month/day or a loose parse.
#[test]
fn a_match_date_is_stored_as_its_digits() {
    use super::{date_text, date_value};
    assert_eq!(date_value("2026-02-22"), Some(20_260_222));
    assert_eq!(date_text(20_260_222).as_deref(), Some("2026-02-22"));
    assert_eq!(date_text(0), None);
    for bad in [
        "2026-13-01",
        "2026-02-32",
        "26-02-22",
        "2026/02/22",
        "2026-2-022",
        "today",
        "",
    ] {
        assert_eq!(date_value(bad), None, "{bad}");
    }
}

/// `ExportToJSON`'s name: `"` removed, spaces as `_`; `SanitiseFilename`:
/// the invalid and control characters dropped, a reserved device name
/// suffixed, trailing spaces and dots trimmed. Fails when the reserved check or
/// the trailing trim is dropped.
#[test]
fn file_names_are_sanitised_as_gwtoolbox_does() {
    assert_eq!(file_name("A \"b\" vs C"), "A_b_vs_C.json");
    assert_eq!(sanitise_filename("a<b>c:d/e\\f|g?h*i\u{1}"), "abcdefghi");
    assert_eq!(sanitise_filename("con"), "con_");
    assert_eq!(sanitise_filename("Lpt9"), "Lpt9_");
    assert_eq!(sanitise_filename("team.. "), "team");
    assert_eq!(file_name(""), ".json");
}

/// `exported_at_local` and `match_date` from a local `FILETIME`
/// (2026-10-31 09:45:33). Fails when the date's `-` is written as `/`.
#[test]
fn the_stamp_is_gwtoolboxs_local_time_format() {
    let (at, date) = stamp(134_379_135_330_000_000);
    assert_eq!(at, "2026-10-31T09-45-33");
    assert_eq!(date, "2026-10-31");
}

/// The writer: strings escaped, objects sorted, compact.
#[test]
fn json_text_is_escaped_and_compact() {
    let v = Json::object([
        (
            "b",
            Json::Array(vec![Json::Int(-1), Json::Null, Json::Bool(true)]),
        ),
        ("a", Json::Str("q\"\\\n\u{1}".to_owned())),
    ]);
    assert_eq!(
        v.text(),
        "{\"a\":\"q\\\"\\\\\\n\\u0001\",\"b\":[-1,null,true]}"
    );
}

/// `DisplayName` with "Trim henchman names"
/// cuts the first `[`..`]` span, then trims; off, only the trim. Catches the
/// switch doing nothing.
#[test]
fn trim_hench_names_cuts_the_bracketed_span() {
    assert_eq!(super::display_name(" Devona [Henchman] ", true), "Devona");
    assert_eq!(
        super::display_name(" Devona [Henchman] ", false),
        "Devona [Henchman]"
    );
    assert_eq!(
        super::display_name("A ]b[ c", true),
        "A ]b[ c",
        "no span: kept"
    );
}
