#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "tests"
)]

use std::path::PathBuf;

use super::*;

/// A fresh folder for one test.
fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("eden-pb-editor-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A new playbook is unsaved and dirty; its commit writes it under the
/// title's stem; a title change renames the file on the next commit; a
/// taken title keeps it unsaved.
///
/// Fails when a changed title is written under the old name.
#[test]
fn a_new_playbook_saves_under_its_title_and_renames() {
    let dir = folder("save");
    let mut e = Editor::new_for(42, &[], |_| false);
    assert!(e.is_new && e.dirty && e.loaded);
    assert_eq!(e.playbook.map_id, 42);
    assert!(e.commit(&dir, &[]));
    assert_eq!(e.file_name, "New playbook.json");
    assert!(dir.join("New playbook.json").exists());
    e.apply(Edit::Title("Bridge: run".to_owned()));
    assert!(e.dirty);
    assert!(e.commit(&dir, &[]));
    assert_eq!(e.file_name, "Bridge- run.json");
    assert!(!dir.join("New playbook.json").exists());
    let other = Entry {
        file_name: "Other.json".to_owned(),
        playbook: Playbook {
            title: "Other".to_owned(),
            ..Playbook::default()
        },
    };
    let library = [other];
    e.apply(Edit::Title("other".to_owned()));
    assert_eq!(
        e.problem(&library, |_| false),
        Some(TitleProblem::Taken("other".to_owned()))
    );
    e.apply(Edit::Title("Free".to_owned()));
    assert_eq!(
        e.problem(&library, |f| f == "Free.json"),
        Some(TitleProblem::FileExists("Free.json".to_owned()))
    );
    e.apply(Edit::Title("other".to_owned()));
    assert!(!e.commit(&dir, &library));
    assert!(e.dirty);
    e.apply(Edit::Title(" ".to_owned()));
    assert_eq!(e.problem(&library, |_| false), Some(TitleProblem::Empty));
    // Reset reads the file again.
    e.reset(&dir, &library, |_| false);
    assert_eq!(e.playbook.title, "Bridge: run");
    assert!(!e.dirty);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The party bounds hold min 1..max and max min..12.
///
/// Fails when the clamp on the upper bound is dropped.
#[test]
fn the_party_bounds_hold_each_other() {
    let mut e = Editor::new_for(1, &[], |_| false);
    e.apply(Edit::TeamMax(4));
    e.apply(Edit::TeamMin(9));
    assert_eq!((e.playbook.min_team, e.playbook.max_team), (4, 4));
    e.apply(Edit::TeamMax(2));
    assert_eq!(e.playbook.max_team, 4);
    e.apply(Edit::TeamMax(40));
    assert_eq!(e.playbook.max_team, 12);
    e.apply(Edit::TeamMin(0));
    assert_eq!(e.playbook.min_team, 1);
}

/// Entries: added "New entry" at the point and opened; a header toggles
/// it; a polygon keeps three corners; the text splits by line; removing
/// closes the list. The shape answers say when the list is rebuilt.
///
/// Fails when a polygon can drop below three corners.
#[test]
fn entries_add_open_edit_and_remove() {
    let mut e = Editor::new_for(1, &[], |_| false);
    e.dirty = false;
    assert!(e.apply(Edit::AddEntry([10.0, -5.0])));
    assert!(e.dirty);
    assert_eq!(e.selected, Some(0));
    let c = &e.playbook.cards[0];
    assert_eq!((c.name.as_str(), c.location), (NEW_ENTRY, [10.0, -5.0]));
    assert!(e.apply(Edit::Select(0)));
    assert_eq!(e.selected, None);
    assert!(!e.apply(Edit::Lines(0, "one\ntwo".to_owned())));
    assert_eq!(e.playbook.cards[0].lines, ["one", "two"]);
    assert_eq!(lines_text(&e.playbook.cards[0]), "one\ntwo");
    e.playbook.cards[0].kind = EntryKind::Polygon;
    e.playbook.cards[0].points = vec![[0.0; 2], [1.0, 0.0], [0.0, 1.0]];
    assert!(!e.apply(Edit::RemoveCorner(0, 1)));
    assert_eq!(e.playbook.cards[0].points.len(), 3);
    assert!(e.apply(Edit::AddCorner(0)));
    assert_eq!(e.playbook.cards[0].points[3], [0.0, 1.0]);
    let at = Coord {
        card: 0,
        point: Some(3),
        axis: 0,
    };
    e.apply(Edit::Coord(at, 7.0));
    assert_eq!(e.playbook.cards[0].points[3], [7.0, 1.0]);
    assert!(e.apply(Edit::RemoveCorner(0, 1)));
    e.apply(Edit::Thickness(0, 900));
    assert_eq!(e.playbook.cards[0].thickness, THICKNESS_RANGE[1]);
    assert!(e.apply(Edit::Remove(0)));
    assert!(e.playbook.cards.is_empty(), "{:?}", e.playbook.cards);
}

/// The map's edits: a click opens (no change to the file), a drag moves
/// and dirties, a plotted drawing is added and opened, the colour is kept.
#[test]
fn the_maps_edits_open_move_add_and_colour() {
    let mut e = Editor::new_for(1, &[], |_| false);
    e.dirty = false;
    e.apply(Edit::AddEntry([10.0, 20.0]));
    e.dirty = false;
    e.selected = None;
    assert!(e.apply(Edit::Open(0)));
    assert_eq!(e.selected, Some(0));
    assert!(!e.apply(Edit::Open(5)));
    assert!(!e.dirty);
    assert!(e.apply(Edit::Move(0, [1.0, -1.0])));
    assert_eq!(e.playbook.cards[0].location, [11.0, 19.0]);
    assert!(e.dirty);
    let card = Card {
        kind: EntryKind::Line,
        points: vec![[0.0; 2], [1.0, 1.0]],
        ..Card::default()
    };
    assert!(e.apply(Edit::AddCard(card.clone())));
    assert_eq!((e.selected, &e.playbook.cards[1]), (Some(1), &card));
    e.apply(Edit::Colour(1, 0x8000_ff00));
    assert_eq!(e.playbook.cards[1].colour, 0x8000_ff00);
    // A corner drag sets that corner only, and refreshes the list.
    assert!(e.apply(Edit::Corner(1, 1, [5.0, 6.0])));
    assert_eq!(e.playbook.cards[1].points, vec![[0.0; 2], [5.0, 6.0]]);
    assert!(!e.apply(Edit::Corner(1, 9, [5.0, 6.0])));
}

/// The arrow and draw rows: "Draw on map" writes `draw`, "Direction
/// arrows" shows or hides the arrow rows (a list rebuild), size and
/// spacing are clamped to their drags' ranges.
#[test]
fn the_arrow_and_draw_rows_edit_the_entry() {
    let mut e = Editor::new_for(1, &[], |_| false);
    e.apply(Edit::AddCard(Card {
        kind: EntryKind::Polygon,
        points: vec![[0.0; 2], [1.0, 0.0], [1.0, 1.0]],
        ..Card::default()
    }));
    e.apply(Edit::Draw(0, false));
    assert_eq!(e.playbook.cards[0].draw, Some(false));
    assert!(e.apply(Edit::Direction(0, true)));
    assert!(!e.apply(Edit::Direction(0, true)), "unchanged: no rebuild");
    e.apply(Edit::ArrowSize(0, -4.0));
    e.apply(Edit::ArrowSpacing(0, 1e9));
    let c = &e.playbook.cards[0];
    assert_eq!(
        (c.direction, c.arrow_size, c.arrow_spacing),
        (true, 0.0, ARROW_SPACING_RANGE[1])
    );
    // Filling a polygon hides its arrow rows.
    assert!(e.apply(Edit::Filled(0, true)));
}

/// An editor that cannot stay open is saved whatever its title: a taken one
/// gets the first free number, an empty one its file's name or "New
/// playbook", one that makes no file "New playbook"; a title nothing refuses
/// is kept, and an unchanged playbook is not written.
/// **Fails if** any of them writes nothing or overwrites another playbook.
#[test]
fn a_leaving_editor_is_saved_under_a_free_name() {
    let dir = folder("leaving");
    let leave = |e: &mut Editor| {
        let (library, _) = super::super::library(&dir);
        assert!(e.commit_leaving(&dir, &library), "{:?}", e.error);
        assert!(!e.dirty);
        e.file_name.clone()
    };
    let new = |title: &str| {
        let mut e = Editor::new_for(42, &[], |_| false);
        e.apply(Edit::Title(title.to_owned()));
        e
    };
    assert_eq!(leave(&mut new("Bridge")), "Bridge.json");
    assert_eq!(leave(&mut new("bridge")), "bridge (2).json");
    assert_eq!(leave(&mut new("Bridge")), "Bridge (3).json");
    assert_eq!(leave(&mut new(" ")), "New playbook.json");
    assert_eq!(leave(&mut new(&"x".repeat(400))), "New playbook (2).json");
    let mut e = Editor::open(&dir, "Bridge.json");
    e.apply(Edit::Title(String::new()));
    e.apply(Edit::Author("a".to_owned()));
    assert_eq!(leave(&mut e), "Bridge.json");
    assert_eq!(load(&dir, "Bridge.json").unwrap().author, "a");
    std::fs::remove_file(dir.join("Bridge.json")).unwrap();
    assert_eq!(leave(&mut e), "Bridge.json");
    assert!(!dir.join("Bridge.json").exists(), "unchanged: not written");
    let _ = std::fs::remove_dir_all(&dir);
}
