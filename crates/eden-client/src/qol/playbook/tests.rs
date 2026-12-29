#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "tests"
)]

use super::*;

/// A file as GWToolbox's glaze writer prettifies it: every member, three-space
/// indents, the colour `"0x%X"`, an unknown member it would ignore.
const GWTB_FILE: &str = r#"{
   "format": "gwtoolbox.playbook",
   "version": 1,
   "order": 2,
   "enabled": true,
   "map_id": 123,
   "min_team_size": 6,
   "max_team_size": 8,
   "title": "Deep Skipway (6man+)",
   "author": "Someone",
   "professions": [
      3,
      6
   ],
   "include_skills": [
      792
   ],
   "exclude_skills": [],
   "cards": [
      {
         "name": "Middle room",
         "enabled": true,
         "kind": "instruction",
         "location": {
            "x": -25390,
            "y": -940.5
         },
         "radius": 800,
         "thickness": 5,
         "points": [],
         "filled": false,
         "direction": false,
         "arrow_size": 0,
         "arrow_spacing": 0,
         "color": "0xFFFFFFFF",
         "lines": [
            "Wait behind the fire flower",
            "PING! MoP to spike, follow with all hexes"
         ]
      },
      {
         "name": "Gate",
         "enabled": false,
         "draw": true,
         "kind": "polygon",
         "location": {
            "x": 0,
            "y": 0
         },
         "radius": 1012,
         "thickness": 12,
         "points": [
            {
               "x": 1,
               "y": 2
            },
            {
               "x": 3,
               "y": 4
            },
            {
               "x": 5,
               "y": 6
            }
         ],
         "filled": true,
         "direction": true,
         "arrow_size": 40.5,
         "arrow_spacing": 300,
         "color": "0x80FFC83C",
         "lines": [],
         "future_member": 7
      }
   ]
}"#;

/// **A GWToolbox-written file reads with every member, and Eden writes it
/// back in the same shape**: the member order, the indents, the colour as
/// `"0x%X"` and the numbers as glaze writes them; the unknown member is
/// dropped. Fails on a renamed member, a default read where the file has a
/// value, or a writer that changes the layout.
#[test]
fn a_gwtoolbox_file_reads_and_writes_back_the_same() {
    let p = parse(GWTB_FILE).unwrap();
    assert_eq!((p.order, p.map_id, p.min_team, p.max_team), (2, 123, 6, 8));
    assert_eq!(
        (p.title.as_str(), p.author.as_str()),
        ("Deep Skipway (6man+)", "Someone")
    );
    assert_eq!(
        (p.professions.clone(), p.include_skills.clone()),
        (vec![3, 6], vec![792])
    );
    let [middle, gate] = &p.cards[..] else {
        panic!("two cards")
    };
    assert_eq!(middle.location, [-25390.0, -940.5]);
    assert_eq!(middle.radius, 800.0);
    assert_eq!(middle.lines.len(), 2);
    assert_eq!(
        (
            gate.kind,
            gate.enabled,
            gate.filled,
            gate.thickness,
            gate.colour
        ),
        (EntryKind::Polygon, false, true, 12, 0x80FF_C83C)
    );
    assert_eq!(gate.points, vec![[1.0, 2.0], [3.0, 4.0], [5.0, 6.0]]);
    // `draw` absent stays absent; the arrow members read.
    assert_eq!((middle.draw, gate.draw), (None, Some(true)));
    assert_eq!(
        (gate.direction, gate.arrow_size, gate.arrow_spacing),
        (true, 40.5, 300.0)
    );
    let written = to_json(&p);
    let expected = GWTB_FILE.replace(",\n         \"future_member\": 7", "");
    assert_eq!(written, expected);
    assert_eq!(parse(&written).unwrap(), p);
}

/// **Missing members take `Card`'s and `Playbook`'s defaults; the checks
/// refuse what `ParsePlaybook` refuses**: no format or another version, map
/// 0, team sizes outside 1..=12 or reversed. Fails if a default changes or a
/// check is dropped.
#[test]
fn defaults_and_refusals_follow_parse_playbook() {
    let p =
        parse(r#"{"format":"gwtoolbox.playbook","version":1,"map_id":9,"cards":[{}]}"#).unwrap();
    assert!(p.enabled);
    assert_eq!((p.min_team, p.max_team), (1, MAX_TEAM_PLAYERS));
    assert_eq!(p.cards[0], Card::default());
    assert_eq!(p.cards[0].radius, EARSHOT);
    let with = |extra: &str| {
        parse(&format!(
            r#"{{"format":"gwtoolbox.playbook","version":1,"map_id":9{extra}}}"#
        ))
    };
    assert_eq!(
        parse(r#"{"version":1,"map_id":9}"#),
        Err(PlaybookError::Format)
    );
    assert_eq!(
        parse(r#"{"format":"gwtoolbox.playbook","version":2,"map_id":9}"#),
        Err(PlaybookError::Format)
    );
    assert_eq!(
        parse(r#"{"format":"gwtoolbox.playbook","version":1}"#),
        Err(PlaybookError::NoMap)
    );
    assert_eq!(with(r#","min_team_size":0"#), Err(PlaybookError::TeamSize));
    assert_eq!(with(r#","max_team_size":13"#), Err(PlaybookError::TeamSize));
    assert_eq!(
        with(r#","min_team_size":5,"max_team_size":4"#),
        Err(PlaybookError::TeamSize)
    );
    assert!(matches!(parse("{"), Err(PlaybookError::Json(_))));
}

/// **Titles, file stems and new playbooks**: forbidden characters become
/// `-`, spaces are trimmed; a title is refused when empty, taken by another
/// playbook (case folded) or by another file; a new playbook takes the first
/// free "New playbook (n)" and the last order.
#[test]
fn titles_stems_and_new_playbooks() {
    assert_eq!(file_stem_for("  a/b:c  "), "a-b-c");
    assert_eq!(file_stem_for("   "), "");
    let entry = |file: &str, title: &str| Entry {
        file_name: file.to_owned(),
        playbook: Playbook {
            title: title.to_owned(),
            ..Playbook::default()
        },
    };
    let lib = [
        entry("New playbook.json", "New playbook"),
        entry("x.json", "Other"),
    ];
    let none = |_: &str| false;
    assert!(title_problem(" ", "", &lib, none).is_some());
    assert!(title_problem("OTHER", "", &lib, none).is_some());
    assert_eq!(
        title_problem("Other", "x.json", &lib, none),
        None,
        "its own title"
    );
    assert!(title_problem("Free", "", &lib, |f: &str| f == "Free.json").is_some());
    let p = new_playbook(7, &lib, none);
    assert_eq!(
        (p.title.as_str(), p.order, p.map_id),
        ("New playbook (2)", 2, 7)
    );
    assert_eq!((p.format.as_str(), p.version), (FORMAT, VERSION));
}

/// **The library on disk**: saved files list by `order` then name, a file
/// that does not parse is reported beside it, a rename moves the file and
/// refuses a taken or forbidden name, a delete removes it. Fails if the order
/// or the refusals change.
#[test]
fn the_library_lists_saves_renames_and_deletes() {
    let dir = std::env::temp_dir().join(format!("eden-playbook-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let book = |title: &str, order: u32| Playbook {
        title: title.to_owned(),
        order,
        ..new_playbook(1, &[], |_: &str| false)
    };
    save(&dir, "b.json", &book("B", 0)).unwrap();
    save(&dir, "a.json", &book("A", 1)).unwrap();
    std::fs::write(dir.join("bad.json"), "{").unwrap();
    std::fs::write(dir.join("notes.txt"), "x").unwrap();
    let (lib, refused) = library(&dir);
    let names: Vec<&str> = lib.iter().map(|e| e.file_name.as_str()).collect();
    assert_eq!(names, ["b.json", "a.json"], "by order, then name");
    assert_eq!(refused.len(), 1);
    assert_eq!(rename(&dir, "a.json", "C").unwrap(), "C.json");
    assert!(rename(&dir, "C.json", "b").is_err(), "taken");
    assert!(rename(&dir, "C.json", "x/y").is_err(), "forbidden");
    delete(&dir, "C.json").unwrap();
    assert_eq!(list_files(&dir), ["b.json", "bad.json"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **`FindPlaybooks`' rule**: enabled, the map, explorable only, the
/// players in range, the primary among the professions (none: any), an
/// include skill on the bar (none: no limit) and no exclude skill. Fails if any
/// arm is dropped.
#[test]
fn a_playbook_applies_by_map_party_profession_and_skills() {
    let p = Playbook {
        map_id: 5,
        min_team: 2,
        max_team: 4,
        professions: vec![3],
        include_skills: vec![10, 11],
        exclude_skills: vec![20],
        ..Playbook::default()
    };
    let bar = [11, 1];
    let here = Here {
        map_id: 5,
        explorable: true,
        players: 3,
        primary: 3,
        skills: &bar,
    };
    assert!(applies(&p, &here));
    assert!(
        !applies(
            &p,
            &Here {
                explorable: false,
                ..here.clone()
            }
        ),
        "an outpost"
    );
    assert!(!applies(
        &p,
        &Here {
            map_id: 6,
            ..here.clone()
        }
    ));
    assert!(!applies(
        &p,
        &Here {
            players: 5,
            ..here.clone()
        }
    ));
    assert!(!applies(
        &p,
        &Here {
            primary: 4,
            ..here.clone()
        }
    ));
    assert!(
        !applies(
            &p,
            &Here {
                skills: &[1],
                ..here.clone()
            }
        ),
        "no include skill"
    );
    assert!(
        !applies(
            &p,
            &Here {
                skills: &[11, 20],
                ..here.clone()
            }
        ),
        "an exclude skill"
    );
    assert!(!applies(
        &Playbook {
            enabled: false,
            ..p.clone()
        },
        &here
    ));
    // The window's green cells: map, team, professions, skills.
    let outside = Here {
        players: 5,
        primary: 4,
        ..here.clone()
    };
    assert_eq!(matches(&p, &outside), [true, false, false, true]);
    let any = Playbook {
        professions: Vec::new(),
        include_skills: Vec::new(),
        ..p
    };
    assert!(applies(
        &any,
        &Here {
            primary: 9,
            skills: &[],
            ..here
        }
    ));
}

/// **The nearest instruction in range, and `<` `>` cycling**: only enabled
/// instructions whose circle holds the player, nearest first; a cycle wraps
/// both ways from the selected card (the nearest when none). Fails if a drawing
/// or a disabled card counts, or the order is not by distance.
#[test]
fn the_cards_in_range_go_nearest_first_and_cycle() {
    let card = |x: f32, radius: f32| Card {
        location: [x, 0.0],
        radius,
        ..Card::default()
    };
    let entry = Entry {
        file_name: "a.json".to_owned(),
        playbook: Playbook {
            cards: vec![
                card(100.0, 500.0),
                card(10.0, 500.0),
                Card {
                    kind: EntryKind::Circle,
                    ..card(0.0, 500.0)
                },
                Card {
                    enabled: false,
                    ..card(0.0, 500.0)
                },
                card(1000.0, 500.0),
            ],
            ..Playbook::default()
        },
    };
    let applicable = [&entry];
    let valid = in_range(&applicable, [0.0, 0.0]);
    let order: Vec<usize> = valid.iter().map(|v| v.index).collect();
    assert_eq!(order, [1, 0]);
    assert_eq!(valid[0].square_distance, 100.0);
    assert_eq!(cycle(&valid, None, true), Some(("a.json", 0)));
    assert_eq!(
        cycle(&valid, Some(("a.json", 0)), true),
        Some(("a.json", 1)),
        "wraps"
    );
    assert_eq!(
        cycle(&valid, None, false),
        Some(("a.json", 0)),
        "back from the nearest"
    );
    assert_eq!(selected_position(&valid, Some(("b.json", 0))), 0);
    assert_eq!(cycle(&[], None, true), None);
}

/// **The drawings on the maps and the ground**: enabled lines, circles and
/// polygons only (an instruction, a disabled card, a two-corner polygon
/// none), filled as their card; on the ground a filled area comes before
/// its outline. Fails if an instruction or disabled card draws, or the fill
/// follows the outline.
#[test]
fn drawings_are_the_enabled_lines_circles_and_polygons() {
    let card = |kind, points: Vec<[f32; 2]>, filled, enabled| Card {
        kind,
        points,
        filled,
        enabled,
        location: [5.0, 6.0],
        radius: 50.0,
        colour: 0x8011_2233,
        ..Card::default()
    };
    let entry = Entry {
        file_name: "a.json".to_owned(),
        playbook: Playbook {
            cards: vec![
                card(EntryKind::Instruction, Vec::new(), false, true),
                card(EntryKind::Line, vec![[0.0, 0.0], [1.0, 1.0]], true, true),
                card(EntryKind::Circle, Vec::new(), true, true),
                card(EntryKind::Polygon, vec![[0.0, 0.0], [1.0, 0.0]], true, true),
                card(
                    EntryKind::Polygon,
                    vec![[0.0, 0.0], [4.0, 0.0], [0.0, 4.0]],
                    false,
                    true,
                ),
                card(EntryKind::Circle, Vec::new(), true, false),
            ],
            ..Playbook::default()
        },
    };
    let d = drawings(&[&entry]);
    assert_eq!(d.len(), 3);
    assert!(matches!(&d[0], OverlayPrim::Polyline(l) if l.points.len() == 2));
    assert!(
        matches!(&d[1], OverlayPrim::Ring(r) if r.filled && r.centre.map(f32::to_bits) == [5.0_f32, 6.0].map(f32::to_bits))
    );
    // An unfilled polygon is an open path (`CardOutline`).
    assert!(matches!(&d[2], OverlayPrim::Polyline(l) if l.points.len() == 3));
    let g = ground(&d);
    let kinds: Vec<bool> = g.iter().map(|s| s.filled).collect();
    assert_eq!(kinds, vec![false, true, false, false]);
}

/// **`IsDrawn`**: absent `draw` hides instructions and shows lines, circles
/// and polygons; a ticked instruction draws its circle on the maps, an
/// unticked drawing nothing. Fails if the default flips or `draw` is ignored.
#[test]
fn is_drawn_defaults_and_overrides() {
    use geometry::is_drawn;
    let kinds = [
        EntryKind::Instruction,
        EntryKind::Line,
        EntryKind::Circle,
        EntryKind::Polygon,
    ];
    let of = |kind, draw| Card {
        draw,
        kind,
        ..Card::default()
    };
    let defaults: Vec<bool> = kinds.iter().map(|&k| is_drawn(&of(k, None))).collect();
    assert_eq!(defaults, vec![false, true, true, true]);
    assert!(kinds.iter().all(|&k| is_drawn(&of(k, Some(true)))));
    assert!(kinds.iter().all(|&k| !is_drawn(&of(k, Some(false)))));
    // An old file without `draw` reads as absent.
    let old = r#"{"format":"gwtoolbox.playbook","version":1,"map_id":9,"cards":[{"kind":"line"}]}"#;
    let p = parse(old).unwrap();
    assert_eq!(p.cards[0].draw, None);
    assert!(!to_json(&p).contains("\"draw\""));
    let entry = Entry {
        file_name: "a.json".to_owned(),
        playbook: Playbook {
            cards: vec![
                Card {
                    location: [7.0, 8.0],
                    ..of(EntryKind::Instruction, Some(true))
                },
                of(EntryKind::Circle, Some(false)),
            ],
            ..Playbook::default()
        },
    };
    let d = drawings(&[&entry]);
    assert_eq!(d.len(), 1);
    let bits = [7.0_f32, 8.0].map(f32::to_bits);
    assert!(
        matches!(&d[0], OverlayPrim::Ring(r) if r.centre.map(f32::to_bits) == bits && !r.filled)
    );
}

/// **Arrows**: spacing 0 puts one at each segment's middle, pointing to the
/// next corner; spacing `s` puts one every `s` from `s / 2`; size 0 is three
/// times the thickness; filled shapes, circles and non-directional entries
/// get none; the overlays carry them as outline-less fills. Fails if the count,
/// the default size or the direction changes.
#[test]
fn arrows_follow_size_and_spacing() {
    use geometry::{arrow_triangles, arrows};
    // An L: 1000 east, then 500 north.
    let path = [[0.0, 0.0], [1000.0, 0.0], [1000.0, 500.0]];
    let per_segment = arrow_triangles(&path, 10.0, 0.0);
    assert_eq!(per_segment.len(), 2);
    let [tip, left, right] = per_segment[0];
    assert_eq!(tip, [510.0, 0.0], "the tip is size ahead of the middle");
    assert_eq!((left, right), ([490.0, 5.0], [490.0, -5.0]));
    assert_eq!(per_segment[1][0], [1000.0, 260.0]);
    // 1500 long, every 400 from 200: 200, 600, 1000, 1400.
    assert_eq!(arrow_triangles(&path, 10.0, 400.0).len(), 4);
    assert_eq!(arrow_triangles(&path, 10.0, 5000.0).len(), 0);
    assert_eq!(arrow_triangles(&path, 0.0, 0.0).len(), 0);
    assert_eq!(
        arrow_triangles(&path, 10.0, 1e-6).len(),
        geometry::MAX_ARROWS
    );
    let polygon = Card {
        kind: EntryKind::Polygon,
        points: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]],
        direction: true,
        thickness: 4,
        ..Card::default()
    };
    // Unfilled: an open path, two segments; size 3 x 4 = 12.
    let a = arrows(&polygon);
    assert_eq!(a.len(), 2);
    assert_eq!(a[0][0], [62.0, 0.0]);
    let filled = Card {
        filled: true,
        ..polygon.clone()
    };
    assert_eq!(arrows(&filled), Vec::<geometry::Triangle>::new());
    let circle = Card {
        kind: EntryKind::Circle,
        direction: true,
        ..Card::default()
    };
    assert_eq!(arrows(&circle), Vec::<geometry::Triangle>::new());
    let line = Card {
        kind: EntryKind::Line,
        points: vec![[0.0, 0.0], [0.0, 100.0]],
        direction: true,
        arrow_size: 20.0,
        ..Card::default()
    };
    assert_eq!(arrows(&line)[0][0], [0.0, 70.0]);
    let entry = Entry {
        file_name: "a.json".to_owned(),
        playbook: Playbook {
            cards: vec![polygon, line],
            ..Playbook::default()
        },
    };
    let d = drawings(&[&entry]);
    // The path, its two arrows, the line, its arrow.
    assert_eq!(d.len(), 5);
    let fills: Vec<&OverlayPrim> = d.iter().filter(|p| p.fill().is_some()).collect();
    assert_eq!(fills.len(), 3);
    // The path is as wide as its card, 4 game units, on a surface.
    let on = |scale: f32| {
        let place = move |p: [f32; 2]| Some(p.map(|v| v * scale));
        crate::maps::overlay::on_frame(&d, &place, &|_| None)[0].width_px
    };
    assert!((on(2.0) - 8.0).abs() < 1e-3, "{}", on(2.0));
    assert!((on(0.01) - 1.0).abs() < 1e-3, "zoomed out: a pixel");
    assert!(fills.iter().all(|p| p.outline().is_none()));
    let on_ground = ground(&d);
    assert_eq!(on_ground.iter().filter(|s| s.filled).count(), 3);
    // On the ground too, whatever the quest line's width.
    assert_eq!(on_ground[0].width, Some(4.0));
}
