use super::{Group, builds_json, hero_builds_json, parse_groups, parse_preferred};
use crate::qol::builds::{parse_builds, parse_hero_builds};

/// `builds.json` as glaze writes it (`prettify`: 3-space indent, members in
/// `BuildsWindow.h`'s order), an escape in a name, an empty pcons list.
const BUILDS: &str = r#"{
   "preferred_skill_orders": [
      "OQhkAqCalIPvQLDBbSXjHOgbNA"
   ],
   "teambuilds": [
      {
         "name": "Team \"A\"",
         "ui_id": "0x1f",
         "show_numbers": false,
         "builds": [
            {
               "name": "Mo/Me",
               "code": "OwAT043A5gjwzEAAAAAAAA",
               "pcons": [
                  "pcons_cons",
                  "pcons_alcohol"
               ]
            },
            {
               "name": "Back\\slash",
               "code": "",
               "pcons": []
            }
         ]
      }
   ]
}"#;

/// `herobuilds.json` as glaze writes it (`HeroBuildsWindow.h`'s order).
const HERO_BUILDS: &str = r#"{
   "teambuilds": [
      {
         "name": "HB",
         "ui_id": "7",
         "mode": 2,
         "group": "Farm",
         "builds": [
            {
               "name": "Me",
               "code": "OwAT043A5gjwzEAAAAAAAA",
               "hero_id": 0,
               "show_panel": false,
               "behavior": 1,
               "disabled_skills": 0
            },
            {
               "name": "Hero",
               "code": "",
               "hero_id": 25,
               "show_panel": true,
               "behavior": 2,
               "disabled_skills": 5
            }
         ]
      }
   ],
   "groups": [
      {
         "name": "Farm",
         "sort_order": 3
      }
   ]
}"#;

/// A file GWToolbox wrote reads and writes back byte for byte (its
/// format). Fails on a 2-space indent, members out of order, or dropped
/// escapes.
#[test]
fn builds_json_round_trips_in_gwtoolboxs_format() {
    let teams = parse_builds(BUILDS).expect("parses");
    let preferred = parse_preferred(BUILDS).expect("parses");
    assert_eq!(preferred, ["OQhkAqCalIPvQLDBbSXjHOgbNA"]);
    assert_eq!(teams[0].name, "Team \"A\"");
    assert_eq!(builds_json(&preferred, &teams), BUILDS);
}

/// The same for `herobuilds.json`, its groups kept. Fails when `groups` is not
/// written, or `hero_id` is a string.
#[test]
fn hero_builds_json_round_trips_in_gwtoolboxs_format() {
    let teams = parse_hero_builds(HERO_BUILDS).expect("parses");
    let groups = parse_groups(HERO_BUILDS).expect("parses");
    assert_eq!(
        groups,
        [Group {
            name: "Farm".to_owned(),
            sort_order: 3
        }]
    );
    assert_eq!(hero_builds_json(&teams, &groups), HERO_BUILDS);
}

/// Nothing held: empty arrays (`[]`), and a control character as `\u00XX`.
#[test]
fn an_empty_file_and_a_control_character() {
    assert_eq!(
        builds_json(&[], &[]),
        "{\n   \"preferred_skill_orders\": [],\n   \"teambuilds\": []\n}"
    );
    let odd = builds_json(&["a\u{1}b".to_owned()], &[]);
    assert!(odd.contains(r#""a\u0001b""#), "{odd}");
    assert_eq!(parse_preferred(&odd).expect("parses"), ["a\u{1}b"]);
}
