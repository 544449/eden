#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use super::*;
use crate::game::test_support::unit_tree as tree;

fn editor(t: &mut Tree, id: ListId, context: ListContext) -> ListEditor {
    let root = t.root();
    let frame = t.add(
        root,
        FrameSpec::new(Rect::new(0.0, 0.0, 700.0, 400.0), ListEditor::area()),
    );
    ListEditor::build(t, frame, id, &lists::defaults(id), context)
}

fn type_into(t: &mut Tree, e: &mut ListEditor, row: usize, col: usize, text: &str) -> ListEvent {
    let f = e.cell_frame(row, col).expect("a cell");
    let units: Vec<u16> = text.encode_utf16().collect();
    let _ = t
        .control_mut::<EditBox>(f)
        .expect("an edit")
        .set_text(&units);
    e.notify(t, Notify::EditChanged(f))
}

/// GWToolbox's table editing (`HealthWidget.cpp` 140–166): "Add" appends
/// its new entry, a row's down / delete move and remove it, a typed number
/// is taken once it reads (clamped), a check box sets its cell; the first
/// row has no up, the last no down. Fails when the move swaps the wrong way or
/// a non-number is stored.
#[test]
fn edits_adds_moves_and_deletes_change_the_rows() {
    let mut t = tree();
    let mut e = editor(&mut t, ListId::HealthThresholds, ListContext::default());
    assert_eq!(e.rows().len(), 2);
    let [up, down, delete] = e.row_buttons(0);
    assert!(up.is_none() && down.is_some() && delete.is_some());
    assert!(e.row_buttons(1)[1].is_none(), "no down on the last row");
    let [add, sort, reset] = e.list_buttons();
    assert!(sort.is_none() && reset.is_none());
    assert_eq!(
        e.notify(&mut t, Notify::Activated(add.expect("add"))),
        ListEvent::Changed
    );
    assert_eq!(e.rows().len(), 3);
    assert_eq!(e.rows()[2][1], "<name>");
    let first = e.rows()[0].clone();
    let down = e.row_buttons(0)[1].expect("down");
    assert_eq!(
        e.notify(&mut t, Notify::Activated(down)),
        ListEvent::Changed
    );
    assert_eq!(e.rows()[1], first, "moved down");
    let delete = e.row_buttons(0)[2].expect("delete");
    assert_eq!(
        e.notify(&mut t, Notify::Activated(delete)),
        ListEvent::Changed
    );
    assert_eq!(e.rows().len(), 2);
    assert_eq!(e.rows()[0], first);
    assert_eq!(type_into(&mut t, &mut e, 0, 5, "-"), ListEvent::Handled);
    assert_eq!(e.rows()[0][5], first[5], "not a number yet");
    assert_eq!(type_into(&mut t, &mut e, 0, 5, "77"), ListEvent::Changed);
    assert_eq!(e.rows()[0][5], "77");
    let check = e.cell_frame(1, 0).expect("the box");
    assert_eq!(
        e.notify(&mut t, Notify::CheckedOff(check)),
        ListEvent::Changed
    );
    assert_eq!(e.rows()[1][0], "0");
    assert!(matches!(
        e.notify(&mut t, Notify::Activated(FrameId(9999))),
        ListEvent::Pass(_)
    ));
}

/// "Reset to defaults" (GWToolbox's `ConfirmButton`): the first press only
/// arms it, the second restores the list's defaults; another press between
/// disarms it. Fails when the first press resets.
#[test]
fn reset_asks_for_a_second_press() {
    let mut t = tree();
    let mut e = editor(&mut t, ListId::TravelAliases, ListContext::default());
    let delete = e.row_buttons(0)[2].expect("delete");
    assert_eq!(
        e.notify(&mut t, Notify::Activated(delete)),
        ListEvent::Changed
    );
    assert_eq!(e.rows().len(), 18);
    let reset = e.list_buttons()[2].expect("reset");
    assert_eq!(
        e.notify(&mut t, Notify::Activated(reset)),
        ListEvent::Handled
    );
    assert_eq!(e.rows().len(), 18, "armed only");
    let typed = type_into(&mut t, &mut e, 0, 0, "x");
    assert_eq!(typed, ListEvent::Changed);
    let check = e.cell_frame(0, 2).expect("a drop list");
    let _ = e.notify(&mut t, Notify::Activated(check));
    let reset = e.list_buttons()[2].expect("reset");
    assert_eq!(
        e.notify(&mut t, Notify::Activated(reset)),
        ListEvent::Handled,
        "disarmed: armed again"
    );
    assert_eq!(
        e.notify(&mut t, Notify::Activated(reset)),
        ListEvent::Changed
    );
    assert_eq!(e.rows(), lists::defaults(ListId::TravelAliases).as_slice());
}

/// A drop list's pick sets its cell to the row (the district list's), and
/// a map cell shows the host's name for its id ("Any map" for 0 where 0 is
/// any), following a typed id. Fails when the name is not refreshed on an edit.
#[test]
fn a_pick_and_a_map_id_set_their_cells() {
    let mut t = tree();
    let mut names = vec![None; 900];
    names[449] = Some(StringKey::Id(0x1234));
    names[138] = Some(StringKey::Id(0x4321));
    let mut e = editor(
        &mut t,
        ListId::TravelDestinations,
        ListContext { map_names: names },
    );
    let drop = e.cell_frame(0, 1).expect("the district list");
    t.control_mut::<DropList>(drop)
        .expect("a drop list")
        .set_selected(5);
    let picked = e.notify(&mut t, Notify::Selected { id: drop, index: 5 });
    assert_eq!(picked, ListEvent::Changed);
    assert_eq!(e.rows()[0][1], "5");
    let Some(Cell::Map { name, .. }) = e.row_frames[0].cells.first().copied() else {
        panic!("a map cell");
    };
    assert!(t.visible(name), "Temple of the Ages is named");
    assert_eq!(type_into(&mut t, &mut e, 0, 0, "449"), ListEvent::Changed);
    let key = t.control_mut::<Label>(name).map(|l| l.text_key());
    assert_eq!(key, Some(Some(StringKey::Id(0x1234))));
    assert_eq!(type_into(&mut t, &mut e, 0, 0, "0"), ListEvent::Changed);
    assert!(!t.visible(name), "a travel map 0 is no map");
}

/// The layout: the header line, one row per entry, the list buttons; the
/// fixed columns at their widths, the sharing one taking the rest. Fails when
/// the rows are not stacked.
#[test]
#[allow(clippy::many_single_char_names, reason = "fixture tree and rects")]
fn the_layout_stacks_the_rows_under_the_header() {
    let mut t = tree();
    let e = editor(&mut t, ListId::TravelDestinations, ListContext::default());
    let h = e.layout(&mut t, 600.0);
    let rows = 6.0;
    let button_h = crate::game::widgets::button::native_height(t.scale()).min(ROW_H);
    assert!(
        (h - (HEADER_H + GAP + rows * (ROW_H + GAP) + button_h)).abs() < 0.01,
        "{h}"
    );
    let a = t.rect(e.cell_frame(0, 1).expect("cell")).expect("placed");
    let b = t.rect(e.cell_frame(1, 1).expect("cell")).expect("placed");
    assert!((b.y - a.y - (ROW_H + GAP)).abs() < 0.01);
    assert!((a.w - 160.0).abs() < 0.01, "the district column");
}

/// Every list fits the Options page's editor width (482 units at the
/// largest interface size, 504 below it): a row too wide for its buttons
/// beside its cells puts them on a line under the cells, right-aligned.
/// Fails when the buttons stay beside the cells (the Health widget thresholds'
/// delete buttons past the edge).
#[test]
fn every_list_fits_the_options_page_width() {
    for width in [482.0, 504.0] {
        for id in ListId::ALL {
            let mut t = tree();
            let e = editor(&mut t, id, ListContext::default());
            let h = e.layout(&mut t, width);
            let e = &e;
            let frames = (0..e.rows().len()).flat_map(|r| {
                let cells = (0..id.spec().columns.len()).filter_map(move |c| e.cell_frame(r, c));
                cells.chain(e.row_buttons(r).into_iter().flatten())
            });
            for f in frames {
                let r = t.rect(f).expect("placed");
                assert!(
                    r.x + r.w <= width + 0.01 && r.y + r.h <= h + 0.01,
                    "{id:?} at {width}: {r:?} past {width} x {h}"
                );
            }
        }
    }
}

/// A row too wide for its buttons beside it (the Health widget's
/// thresholds at the Options page's width) stacks them under its cells;
/// at a wide width they stay beside the cells. Fails when the second line is
/// not added to the height.
#[test]
fn a_narrow_list_puts_its_row_buttons_under_the_cells() {
    let mut t = tree();
    let e = editor(&mut t, ListId::HealthThresholds, ListContext::default());
    let cell = |t: &Tree| {
        t.rect(e.cell_frame(0, 1).expect("the name"))
            .expect("placed")
    };
    let delete = |t: &Tree| {
        t.rect(e.row_buttons(0)[2].expect("delete"))
            .expect("placed")
    };
    let wide = e.layout(&mut t, 900.0);
    assert!((delete(&t).y - cell(&t).y).abs() < ROW_H, "beside");
    let narrow = e.layout(&mut t, 504.0);
    assert!(delete(&t).y >= cell(&t).y + cell(&t).h, "under");
    assert!(
        (delete(&t).x + delete(&t).w - 504.0).abs() < 0.01,
        "right-aligned"
    );
    assert!(
        (narrow - wide - 2.0 * (ROW_H + GAP)).abs() < 0.01,
        "{narrow} {wide}"
    );
}

/// A loot rule's rarities are ONE drop list of check
/// boxes (GWToolbox's `MultiSelectCombo`), every rarity on in a new rule; a
/// row of its open list flips that rarity's bit into the cell and leaves
/// the list open. At the Options page's 504 units the item name gets
/// GWToolbox's 160. Fails when the cell is set from the drop list's `selected`
/// (the plain path).
#[test]
fn a_loot_rules_rarities_are_one_drop_list_of_check_boxes() {
    let mut t = tree();
    let mut e = editor(&mut t, ListId::LootBeacons, ListContext::default());
    let [add, _, _] = e.list_buttons();
    assert_eq!(
        e.notify(&mut t, Notify::Activated(add.expect("Add"))),
        ListEvent::Changed
    );
    e.layout(&mut t, 504.0);
    let name = t.rect(e.cell_frame(0, 1).expect("name")).expect("placed");
    assert!((name.w - 160.0).abs() < 0.01, "the name box {}", name.w);
    let drop = e.cell_frame(0, 3).expect("the rarities");
    assert_eq!(t.control_mut::<DropList>(drop).unwrap().checks(), Some(31));
    assert_eq!(
        e.notify(&mut t, Notify::Activated(drop)),
        ListEvent::Handled
    );
    let popup = t.popup_of(drop).expect("open");
    let rect = t.abs_rect(popup).expect("placed");
    // Row 1 (Blue): a press and release over it.
    let row = crate::game::widgets::drop_list::row_rect(rect, 1);
    let p = [row.x + 5.0, row.y + 5.0];
    let mut events = Vec::new();
    for pressed in [true, false] {
        t.input(crate::game::GameInput::PointerMoved(p));
        let n = t.input(crate::game::GameInput::PointerButton {
            pos: p,
            primary: true,
            pressed,
        });
        events.extend(n.into_iter().map(|n| e.notify(&mut t, n)));
    }
    assert!(events.contains(&ListEvent::Changed), "{events:?}");
    assert_eq!(e.rows()[0][3], "29", "blue off");
    assert_eq!(t.popup_of(drop), Some(popup), "the list stays open");
}

/// A pattern row's cell says why it is skipped (a
/// pattern `regex` rejects, a syntax flag) and says nothing for a good one;
/// the row is stored as typed. Fails when the note is not refreshed on a
/// change.
#[test]
fn a_pattern_cell_shows_why_its_row_is_skipped() {
    let mut t = tree();
    let mut e = editor(&mut t, ListId::ChatPatterns, ListContext::default());
    let [add, _, _] = e.list_buttons();
    assert_eq!(
        e.notify(&mut t, Notify::Activated(add.expect("add"))),
        ListEvent::Changed
    );
    let note = e.cell_note(0, 0).expect("a pattern cell");
    assert!(!t.visible(note), "an empty row is fine");
    assert_eq!(type_into(&mut t, &mut e, 0, 0, "(bad"), ListEvent::Changed);
    assert!(t.visible(note), "rejected");
    assert_eq!(e.rows()[0], ["(bad"]);
    type_into(&mut t, &mut e, 0, 0, "/^lfg$/i");
    assert!(!t.visible(note), "a good one");
    type_into(&mut t, &mut e, 0, 0, "/abc/g");
    assert!(t.visible(note), "grep syntax");
}

/// The transmo list alone has "Add current target",
/// after "Add Entry"; disabled without an NPC target, kept across a
/// rebuild; its press asks the host, whose row then joins the list.
/// Fails when the press is not answered (`Pass`).
#[test]
fn add_current_target_is_the_transmo_lists_and_asks_the_host() {
    let mut t = tree();
    let none = editor(&mut t, ListId::HealthThresholds, ListContext::default());
    assert_eq!(none.add_target_button(), None);
    let mut e = editor(&mut t, ListId::Transmo, ListContext::default());
    let b = e.add_target_button().expect("the button");
    assert!(!t.is_enabled(b), "no target");
    e.set_target_available(&mut t, true);
    assert!(t.is_enabled(b));
    e.layout(&mut t, 700.0);
    let [add, ..] = e.list_buttons();
    let (add, at) = (t.rect(add.unwrap()).unwrap(), t.rect(b).unwrap());
    assert_eq!((at.x, at.y), (add.right() + GAP, add.y), "after Add Entry");
    assert_eq!(e.notify(&mut t, Notify::Activated(b)), ListEvent::AddTarget);
    let rows = e.rows().len();
    let row: Row = ["moa", "504", "100", "16689", "0", "98820"]
        .iter()
        .map(|&c| c.to_owned())
        .collect();
    assert_eq!(e.push_row(&mut t, row.clone()), ListEvent::Changed);
    assert_eq!(e.rows().len(), rows + 1);
    assert_eq!(e.rows()[rows], row);
    let b = e.add_target_button().expect("rebuilt");
    assert!(t.is_enabled(b), "kept across the rebuild");
}

/// The Reroll list's profession column lists the client's ten names,
/// Warrior (`0x7f9`) first, Dervish last. Catches a shifted index.
#[test]
fn the_profession_choice_is_the_client_s_ten_names() {
    let labels = choice_labels(lists::Choices::Professions);
    assert_eq!(labels.len(), lists::Choices::Professions.len());
    let id = |l: &LabelText| match l {
        LabelText::Client(slot) => Some(slot.key()),
        LabelText::Authored(_) | LabelText::Piece(_) => None,
    };
    assert_eq!(id(&labels[0]), Some(StringKey::Id(0x7f9)));
    assert_eq!(id(&labels[9]), Some(StringKey::Id(0x7b3d)));
}

/// No text runs out of its box: every header and cell text of every list
/// (a map's name, a fixed label, a pattern's note) clips at its own rect.
/// Fails when `cell_label` has no `.clipped()`.
#[test]
fn every_header_and_cell_text_clips_at_its_box() {
    let mut t = tree();
    for id in ListId::ALL {
        let e = editor(&mut t, id, ListContext::default());
        for child in t.children(e.frame()).to_vec() {
            if let Some(label) = t.control_mut::<Label>(child) {
                assert!(
                    label.clips_self(),
                    "{}: a label that does not clip",
                    id.spec().key
                );
            }
        }
    }
}
