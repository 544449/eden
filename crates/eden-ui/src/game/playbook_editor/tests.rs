#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "tests"
)]

use eden_client::qol::playbook::Card;

use super::*;

fn playbook() -> Playbook {
    Playbook {
        title: "Bridge".to_owned(),
        map_id: 7,
        cards: vec![
            Card {
                name: "Pull".to_owned(),
                lines: vec!["one".to_owned(), "two".to_owned()],
                ..Card::default()
            },
            Card {
                name: String::new(),
                kind: EntryKind::Polygon,
                points: vec![[0.0; 2], [10.0, 0.0], [0.0, 10.0]],
                ..Card::default()
            },
        ],
        ..Playbook::default()
    }
}

fn open(t: &mut Tree, selected: Option<usize>) -> PlaybookEditor {
    PlaybookEditor::open(t, MapCatalog::from(Vec::new()), &playbook(), selected)
}

/// The fields of an open entry are built by its kind: a polygon's three
/// corners (two boxes and an "x" each) and "Add corner"; a closed list has
/// only the headers and boxes. Each field answers with its edit.
///
/// Fails when no corner rows are built.
#[test]
fn an_open_entry_shows_its_kinds_fields() {
    let mut t = crate::game::test_support::tree([1280, 1024]);
    let mut e = open(&mut t, None);
    assert_eq!(e.fields.len(), 4, "two boxes, two headers");
    let polygon = playbook();
    e.rebuild(&mut t, &polygon, Some(1));
    let corners = e
        .fields
        .iter()
        .filter(|(_, f)| matches!(f, Field::RemoveCorner(1, _)))
        .count();
    assert_eq!(corners, 3);
    let add = e
        .fields
        .iter()
        .find(|(_, f)| *f == Field::AddCorner(1))
        .unwrap()
        .0;
    assert_eq!(
        e.on_notify(&mut t, Notify::Activated(add)),
        Some(EditorEvent::Edit(Edit::AddCorner(1)))
    );
    let header = e
        .fields
        .iter()
        .find(|(_, f)| *f == Field::Header(0))
        .unwrap()
        .0;
    assert_eq!(
        e.on_notify(&mut t, Notify::Activated(header)),
        Some(EditorEvent::Edit(Edit::Select(0)))
    );
    let boxed = e
        .fields
        .iter()
        .find(|(_, f)| *f == Field::Enabled(1))
        .unwrap()
        .0;
    assert_eq!(
        e.on_notify(&mut t, Notify::CheckedOff(boxed)),
        Some(EditorEvent::Edit(Edit::Enabled(1, false)))
    );
    assert_eq!(e.on_notify(&mut t, Notify::Activated(e.window)), None);
}

/// Reset opens its confirm: OK resets (once, the box closed), Cancel does
/// not; Save and Reset are held while clean, Save also while the title has
/// a problem, whose text shows.
///
/// Both, and the map's view reset, are GWToolbox's icon buttons.
///
/// Fails when Reset acts on its press.
#[test]
fn reset_asks_its_confirm_and_save_waits_for_a_title() {
    let mut t = crate::game::test_support::tree([1280, 1024]);
    let mut e = open(&mut t, Some(0));
    e.show(&mut t, &EditorState::default());
    assert!(!t.is_enabled(e.save) && !t.is_enabled(e.reset));
    assert!(!t.visible(e.problem));
    e.show(
        &mut t,
        &EditorState {
            dirty: true,
            problem: Some(TitleProblem::Empty),
            save_failed: false,
            shown_title: "Bridge".to_owned(),
        },
    );
    assert_eq!(e.caption, "Playbook: Bridge");
    assert!(!t.is_enabled(e.save) && t.is_enabled(e.reset));
    assert!(t.visible(e.problem));
    let reset = e.reset;
    let resets = |e: &mut PlaybookEditor, t: &mut Tree| {
        e.take_map_events(t)
            .into_iter()
            .filter(|ev| *ev == EditorEvent::Reset)
            .count()
    };
    assert_eq!(
        e.on_notify(&mut t, Notify::Activated(reset)),
        Some(EditorEvent::Consumed)
    );
    assert_eq!(resets(&mut e, &mut t), 0, "asked, not answered");
    e.confirm
        .as_ref()
        .expect("the confirm")
        .press_for_test(&mut t, true);
    assert_eq!(resets(&mut e, &mut t), 1);
    assert!(e.confirm.is_none(), "closed on OK");
    assert_eq!(resets(&mut e, &mut t), 0);
    let _ = e.on_notify(&mut t, Notify::Activated(reset));
    e.confirm
        .as_ref()
        .expect("the confirm")
        .press_for_test(&mut t, false);
    assert_eq!(resets(&mut e, &mut t), 0, "Cancel");
    assert!(e.confirm.is_none(), "closed on Cancel");
    // GWToolbox's icons: Reset and the map's view reset undo, Save save.
    for (id, want) in [
        (e.reset, Glyph::Undo),
        (e.save, Glyph::Save),
        (e.fit, Glyph::Undo),
    ] {
        let glyph = t.control_mut::<GlyphButton>(id).map(|b| b.glyph());
        assert_eq!(glyph, Some(want));
    }
}

/// A title problem names the stem or the file (`TitleProblem`'s texts); a
/// file that will not read shows only its failure.
///
/// Fails when the fields stay shown on a failure.
#[test]
fn problems_name_the_file_and_a_failed_read_shows_only_that() {
    let mut t = crate::game::test_support::tree([1280, 1024]);
    let mut e = open(&mut t, None);
    e.show(
        &mut t,
        &EditorState {
            problem: Some(TitleProblem::FileExists("Bridge.json".to_owned())),
            ..EditorState::default()
        },
    );
    let named = t.control_mut::<Label>(e.problem).is_some_and(|l| {
        matches!(Label::text(l), LabelText::Authored(r)
            if *r == RichText::from_text("A file called Bridge.json already exists"))
    });
    assert!(named);
    e.fail(&mut t);
    assert!(!t.visible(e.list));
    assert!(e.failed.is_some_and(|f| t.visible(f)));
    e.show(&mut t, &EditorState::default());
    assert!(!t.visible(e.problem));
}

/// Dragged wider, the map and the entries' headers take the extra width and
/// every other frame stays, for entries built while it is wide too; back at
/// the opening size every frame is where it opened and the map shows the
/// same view.
///
/// Fails when the map and the headers are anchored at the left only, or the
/// map's zoom comes from its last size.
#[test]
fn the_map_and_the_headers_follow_a_dragged_width() {
    use eden_client::qol::playbook::map_view::MapGeometry;
    let mut t = crate::game::test_support::tree([1600, 1200]);
    let p = playbook();
    let mut e = open(&mut t, Some(0));
    let geometry = MapGeometry {
        quads: Vec::new(),
        // Wider than the pane: the fit is by the width.
        bounds: Some([0.0, 0.0, 9000.0, 1000.0]),
    };
    e.set_map_data(&mut t, MapData::Ready(std::sync::Arc::new(geometry)));
    let zoom = |t: &mut Tree, e: &PlaybookEditor| {
        let size = t.rect(e.map_pane).map(|r| [r.w, r.h]).unwrap();
        let c = t.control_mut::<MapCanvas>(e.map_pane).unwrap();
        c.resize(size);
        c.zoom()
    };
    let all = |t: &Tree, e: &PlaybookEditor| -> Vec<Rect> {
        let fixed = [e.title, e.save, e.professions, e.count, e.add, e.map_pane];
        let frames = fixed.iter().chain(&e.entry_frames);
        frames.map(|&id| t.rect(id).unwrap()).collect()
    };
    let headers = |e: &PlaybookEditor| -> Vec<usize> {
        let is_header = |id| {
            let mut fields = e.fields.iter();
            fields.any(|&(f, field)| f == id && matches!(field, Field::Header(_)))
        };
        let frames = e.entry_frames.iter().enumerate();
        frames
            .filter(|&(_, &id)| is_header(id))
            .map(|(i, _)| i + 6)
            .collect()
    };
    let (opened, opened_zoom) = (all(&t, &e), zoom(&mut t, &e));
    let r = t.rect(e.window).unwrap();
    for rebuilt in [false, true] {
        for step in [100.0, 200.0, 300.0] {
            t.set_rect(e.window, Rect::new(r.x, r.y, r.w + step, r.h));
            zoom(&mut t, &e);
        }
        if rebuilt {
            e.rebuild(&mut t, &p, Some(0));
        }
        let wide_headers = headers(&e);
        assert_eq!(wide_headers.len(), 2);
        for (i, (a, b)) in opened.iter().zip(all(&t, &e)).enumerate() {
            let dw = if i == 5 || wide_headers.contains(&i) {
                300.0
            } else {
                0.0
            };
            let near = (b.w - a.w - dw).abs() < 0.01 && (b.x - a.x).abs() < 0.01;
            assert!(near, "{i}: {a:?} {b:?}");
        }
        for step in [150.0, 0.0] {
            t.set_rect(e.window, Rect::new(r.x, r.y, r.w + step, r.h));
            zoom(&mut t, &e);
        }
        assert_eq!(all(&t, &e), opened);
        let back = zoom(&mut t, &e);
        assert!((back - opened_zoom).abs() < 1e-6, "{back} {opened_zoom}");
    }
}

/// A drawing's fields end with its colour swatch, an instruction has none;
/// the entries' headers are the client's collapsing group headers.
///
/// Fails when the swatch is built for every kind.
#[test]
fn a_drawing_has_a_colour_swatch_and_headers_collapse() {
    let mut t = crate::game::test_support::tree([1280, 1024]);
    let p = playbook();
    let mut e = open(&mut t, Some(0));
    assert!(!e.fields.iter().any(|(_, f)| matches!(f, Field::Colour(_))));
    e.rebuild(&mut t, &p, Some(1));
    let swatch = e
        .fields
        .iter()
        .find(|(_, f)| *f == Field::Colour(1))
        .unwrap()
        .0;
    assert!(t.control_mut::<ColourButton>(swatch).is_some());
    let header = e
        .fields
        .iter()
        .find(|(_, f)| *f == Field::Header(1))
        .unwrap()
        .0;
    assert!(t.control_mut::<GroupHeader>(header).is_some_and(|h| h.open));
}
