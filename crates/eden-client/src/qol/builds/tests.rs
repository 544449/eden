use super::json::{self, JsonError, Value};
use super::{Build, LoadTarget, NO_HERO, TeamBuild, can_load, parse_builds, parse_hero_builds};

/// A `builds.json` as glaze writes it (prettified, a field missing in the
/// second team).
const BUILDS: &str = r#"{
   "preferred_skill_orders": [],
   "teambuilds": [
      {
         "name": "Speed clear",
         "ui_id": "3",
         "show_numbers": false,
         "builds": [
            {"name": "Tank", "code": "OQAAAAA", "pcons": ["cupcake", "pie"]},
            {"name": "", "code": "", "pcons": []}
         ]
      },
      {"name": "Second", "ui_id": "4", "builds": [], "unknown": {"x": [1, 2]}}
   ]
}"#;

/// `LoadFromJson`: every team with its builds and pcons; a missing
/// `show_numbers` takes the struct's default (true); unknown keys ignored.
/// Fails when `show_numbers` defaults to false.
#[test]
fn builds_json_reads_as_gwtoolbox_writes_it() {
    let teams = parse_builds(BUILDS).expect("parses");
    assert_eq!(teams.len(), 2);
    let t = &teams[0];
    assert_eq!((t.name.as_str(), t.ui_id.as_str()), ("Speed clear", "3"));
    assert!(!t.show_numbers && !t.hero_slots);
    assert_eq!(t.builds[0].code, "OQAAAAA");
    assert_eq!(t.builds[0].pcons, ["cupcake", "pie"]);
    assert!(t.builds[0].is_player() && t.builds[0].is_loadable());
    assert!(!t.builds[1].is_loadable(), "no code, no hero");
    assert!(teams[1].show_numbers, "glaze's default");
}

/// `herobuilds.json`: `builds[0]` the player, heroes by `hero_id`, the hero
/// fields read, `behavior` 1 when missing. Fails when `behavior` defaults to 0.
#[test]
fn hero_builds_json_reads_heroes_and_their_fields() {
    let file = r#"{"teambuilds": [{"name": "HB", "ui_id": "1", "mode": 2,
        "group": "Farm", "builds": [
        {"name": "Me", "code": "OwAA", "hero_id": 0},
        {"name": "", "code": "OAhj", "hero_id": 25, "show_panel": true,
         "behavior": 2, "disabled_skills": 5},
        {"code": "OAhk", "hero_id": 14}]}], "groups": []}"#;
    let teams = parse_hero_builds(file).expect("parses");
    let t = &teams[0];
    assert!(t.hero_slots);
    assert_eq!((t.mode, t.group.as_str()), (2, "Farm"));
    assert_eq!(t.builds[0].hero, NO_HERO);
    let h = &t.builds[1];
    assert_eq!(
        (h.hero, h.show_panel, h.behavior, h.disabled_skills),
        (25, true, 2, 5)
    );
    assert_eq!(t.builds[2].behavior, 1);
}

/// A file that is not a build file gives an error, never a partial list.
#[test]
fn a_broken_file_is_refused() {
    assert!(parse_builds("[1]").is_err());
    assert!(parse_builds(r#"{"teambuilds": [{"name": "x""#).is_err());
    assert_eq!(parse_builds("{}").map(|t| t.len()), Ok(0));
}

/// `GetChatBuildCode`: `[name;code]` within 120 characters (the name cut),
/// the bare name without a code. Fails when the overhead is not subtracted.
#[test]
fn the_chat_code_fits_the_chat_line() {
    let b = Build {
        code: "OQBDAawDSvAIg5ZkAcQ".into(),
        ..Build::default()
    };
    assert_eq!(b.chat_code("Tank"), "[Tank;OQBDAawDSvAIg5ZkAcQ]");
    let long = "n".repeat(200);
    let line = b.chat_code(&long);
    assert_eq!(line.chars().count(), super::CHAT_MAX);
    assert!(line.ends_with(";OQBDAawDSvAIg5ZkAcQ]"));
    let bare = Build::default();
    assert_eq!(bare.chat_code(&long).chars().count(), super::CHAT_MAX);
}

/// `can_load`: a player build of the player's primary; another primary,
/// no primary, or a code that does not decode never; a hero build only onto
/// a hero of mine in the party. Fails when the primary test is dropped.
#[test]
fn a_build_loads_on_the_matching_profession_or_a_present_hero() {
    let player = Build {
        code: "x".into(),
        ..Build::default()
    };
    assert_eq!(
        can_load(&player, Some(1), 1, None),
        Some(LoadTarget::Player)
    );
    assert_eq!(can_load(&player, Some(2), 1, None), None);
    assert_eq!(can_load(&player, Some(1), 0, None), None);
    assert_eq!(can_load(&player, None, 1, None), None);
    let hero = Build { hero: 25, ..player };
    assert_eq!(
        can_load(&hero, Some(3), 1, Some(0x40)),
        Some(LoadTarget::Hero(0x40))
    );
    assert_eq!(can_load(&hero, Some(3), 1, None), None);
}

/// The JSON reader: escapes and surrogate pairs, numbers, nesting bound,
/// truncation, trailing text, a BOM. Fails when the depth check is off.
#[test]
fn the_json_reader_is_bounded_and_strict() {
    let v = json::parse(r#" {"a": "x\"\u00e9\ud83d\ude00", "n": [1, -2.5e1, true, null]} "#)
        .expect("parses");
    assert_eq!(
        v.get("a").and_then(Value::as_str),
        Some("x\"\u{e9}\u{1f600}")
    );
    assert_eq!(v.get("n").map(|n| n.items().len()), Some(4));
    assert_eq!(v.get("n").and_then(|n| n.items()[0].as_u32()), Some(1));
    assert_eq!(v.get("n").and_then(|n| n.items()[1].as_u32()), None);
    let deep = "[".repeat(json::MAX_DEPTH + 2);
    assert!(matches!(json::parse(&deep), Err(JsonError::TooDeep(_))));
    assert!(matches!(
        json::parse("{\"a\":"),
        Err(JsonError::Truncated(_))
    ));
    assert!(matches!(json::parse("{} x"), Err(JsonError::Trailing(_))));
    assert!(matches!(
        json::parse("\"\\q\""),
        Err(JsonError::Unexpected(_))
    ));
    assert_eq!(json::parse("\u{feff}{}"), Ok(Value::Object(Vec::new())));
}

/// By name sorts case-insensitively and keeps the file's order
/// on a tie; the profession filter leaves out only a team whose first build
/// decodes to another primary. Catches a case-sensitive sort or a team without
/// a decodable code left out.
#[test]
fn order_by_name_and_the_profession_filter() {
    let named = |n: &str| TeamBuild {
        name: n.into(),
        ..TeamBuild::default()
    };
    let mut teams = vec![
        named("beta"),
        named("Alpha"),
        named("alpha"),
        named("Gamma"),
    ];
    super::order_by_name(&mut teams);
    let ordered: Vec<&str> = teams.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(ordered, ["Alpha", "alpha", "beta", "Gamma"]);
    assert!(super::shown_by_profession(false, Some(2), 1), "off");
    assert!(super::shown_by_profession(true, Some(1), 1));
    assert!(!super::shown_by_profession(true, Some(2), 1));
    assert!(super::shown_by_profession(true, None, 1), "no code");
    assert!(super::shown_by_profession(true, Some(2), 0), "no player");
}

/// `LoadPcons`: a build naming pcons enables exactly
/// those (by their `ini` names), an unknown name left out; one naming none
/// leaves the set alone. **Fails if** the names are not the Pcons window's
/// keys or an empty list clears the set.
#[test]
fn a_loaded_build_enables_exactly_its_pcons() {
    use crate::pcons::Pcon;
    let b = Build {
        pcons: vec!["essence".into(), "grail".into(), "no-such".into()],
        ..Build::default()
    };
    assert_eq!(
        b.pcons_mask(),
        Some(Pcon::Essence.bit() | Pcon::Grail.bit())
    );
    assert_eq!(Build::default().pcons_mask(), None);
}

/// `SendPcons`' line: `[Pcons] ` and the build's
/// pcons in the window's order, GWToolbox's abbreviations; none named:
/// no line. **Fails if** the order or the abbreviations drift.
#[test]
fn the_pcons_line_follows_the_window_order() {
    use crate::pcons::Pcon;
    let b = Build {
        pcons: vec!["grail".into(), "essence".into()],
        ..Build::default()
    };
    let order = [Pcon::Essence, Pcon::Grail, Pcon::Armor];
    assert_eq!(
        b.pcons_line(&order).as_deref(),
        Some("[Pcons] Essence, Grail")
    );
    assert_eq!(Build::default().pcons_line(&order), None);
}

/// `Send(tbuild)`: the team's name, then each
/// build's template string (`[n - name;code]` with `show_numbers`, the
/// team's name and number without a name, the bare name without a code,
/// nothing with neither) and, with pcons on, its pcons line. Fails when the
/// numbered form is ignored, or the pcons line is sent with the switch off.
#[test]
fn a_team_send_lists_the_team_then_each_build() {
    use crate::pcons::Pcon;
    let build = |name: &str, code: &str, pcons: &[&str]| Build {
        name: name.into(),
        code: code.into(),
        pcons: pcons.iter().map(|&p| p.into()).collect(),
        ..Build::default()
    };
    let team = TeamBuild {
        name: "Qz Team".into(),
        show_numbers: true,
        builds: vec![
            build("Monk", "OwAT", &["essence"]),
            build("", "OgAT", &[]),
            build("Runner", "", &[]),
            build("", "", &[]),
        ],
        ..TeamBuild::default()
    };
    let order = [Pcon::Essence];
    assert_eq!(
        super::team_lines(&team, true, &order),
        [
            "Qz Team",
            "[1 - Monk;OwAT]",
            "[Pcons] Essence",
            "[Qz Team 2;OgAT]",
            "Runner",
        ]
    );
    let plain = TeamBuild {
        name: String::new(),
        show_numbers: false,
        ..team
    };
    assert_eq!(
        super::team_lines(&plain, false, &order),
        ["[Monk;OwAT]", "[ 2;OgAT]", "Runner"]
    );
}
