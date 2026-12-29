//! The bag pages' hover and drag feedback (`page_feedback`): the hand over
//! an item, the dragged slot's light cell, the accepting slot's frame, the
//! drag cursors.

#![allow(clippy::unwrap_used, reason = "test fixtures")]

use super::*;
use crate::game::cursor::CursorTarget;
use crate::game::test_support::unit_scale as scale;
use crate::game::{GameInput, ScaleInputs, UiScaleLevel};

/// An item in slot 0 of a five-slot bag.
fn view() -> InventoryView {
    let item = SlotItem {
        file_id: 1,
        quantity: 1,
        flags: 0,
        color: 0,
        material: 0,
        highlight: None,
        rarity_border: false,
    };
    InventoryView {
        bags: vec![BagView {
            slots: vec![Some(item), None, None, None, None],
            title: None,
        }],
    }
}

/// Slot `i`'s centre, absolute.
fn centre(t: &Tree, page: FrameId, i: usize) -> [f32; 2] {
    let at = t.abs_rect(page).unwrap();
    let r = slot_rect(i, MIN_COLUMNS).translate([at.x, at.y]);
    [r.x + r.w * 0.5, r.y + r.h * 0.5]
}

fn own_cursor(t: &Tree) -> Option<CursorKind> {
    match t.cursor_target() {
        CursorTarget::Client { own } => own,
        _ => None,
    }
}

fn button(t: &mut Tree, p: [f32; 2], pressed: bool) {
    t.input(GameInput::PointerButton {
        pos: p,
        primary: true,
        pressed,
    });
}

#[test]
fn hover_shows_the_hand_over_an_item_only() {
    let mut t = Tree::new(scale());
    let w = InventoryBags::open(&mut t, &view());
    let page = w.pages()[0];
    t.input(GameInput::PointerMoved(centre(&t, page, 0)));
    assert!(page_feedback(&mut t, w.pages()).is_none());
    assert_eq!(own_cursor(&t), Some(HOVER_CURSOR));
    t.input(GameInput::PointerMoved(centre(&t, page, 1)));
    page_feedback(&mut t, w.pages());
    assert_eq!(own_cursor(&t), None, "an empty slot: the default");
}

/// A drag whose slot changes under it (the stack used up) ends at the
/// update; an update that leaves the slot alone keeps it. Fails if the
/// press survives: its release would move whatever the slot now holds.
#[test]
fn a_drag_ends_when_its_slot_changes() {
    let mut t = Tree::new(scale());
    let mut w = InventoryBags::open(&mut t, &view());
    let page = w.pages()[0];
    let from = centre(&t, page, 0);
    t.input(GameInput::PointerMoved(from));
    button(&mut t, from, true);
    t.input(GameInput::PointerMoved(centre(&t, page, 2)));
    w.update(&mut t, &view());
    assert!(
        t.control_mut::<BagFrame>(page).unwrap().dragging,
        "unchanged"
    );
    let mut gone = view();
    gone.bags[0].slots[0] = None;
    w.update(&mut t, &gone);
    let f = t.control_mut::<BagFrame>(page).unwrap();
    assert!(f.press.is_none() && !f.dragging);
}

#[test]
fn a_drag_lights_its_source_and_the_slot_it_would_land_on() {
    let mut t = Tree::new(scale());
    let w = InventoryBags::open(&mut t, &view());
    let page = w.pages()[0];
    let from = centre(&t, page, 0);
    t.input(GameInput::PointerMoved(from));
    button(&mut t, from, true);
    // Under `DRAG_START`: still a press.
    t.input(GameInput::PointerMoved([from[0] + 1.0, from[1]]));
    assert!(page_feedback(&mut t, w.pages()).is_none());
    t.input(GameInput::PointerMoved(centre(&t, page, 2)));
    let image = page_feedback(&mut t, w.pages());
    assert_eq!(image.map(|i| i.item.file_id), Some(1));
    let f = t.control_mut::<BagFrame>(page).unwrap();
    assert_ne!(f.slot_style(0) & style::LIGHT, 0, "the source is light");
    assert_ne!(f.slot_style(2) & style::LIT, 0, "the target is lit");
    assert_eq!(f.slot_style(1) & (style::LIT | style::LIGHT), 0);
    assert_eq!(own_cursor(&t), Some(DRAG_ACCEPT_CURSOR));
    // Back over its own slot: nothing takes it.
    t.input(GameInput::PointerMoved(from));
    page_feedback(&mut t, w.pages());
    assert_eq!(t.control_mut::<BagFrame>(page).unwrap().lit, None);
    assert_eq!(own_cursor(&t), Some(DRAG_REFUSE_CURSOR));
    button(&mut t, from, false);
    assert!(page_feedback(&mut t, w.pages()).is_none());
    let f = t.control_mut::<BagFrame>(page).unwrap();
    assert_eq!(f.slot_style(0), SLOT_IMAGE_FLAGS, "the drag ended");
}

#[test]
fn overlay_and_background_cells_follow_the_style_word() {
    assert_eq!(overlay_state(SLOT_IMAGE_FLAGS), 0);
    assert_eq!(overlay_state(style::LIT), 1);
    assert_eq!(overlay_state(DRAG_IMAGE_STYLE), 2, "the drag image: faded");
    assert_eq!(overlay_state(style::RED | style::LIT), 3);
    assert_eq!(
        background_offset(style::LIGHT),
        [BG_HALF_TEXEL, 0.5 + BG_HALF_TEXEL]
    );
}

/// A kit's tool drag: the kit's slot light, the accepting slot lit, the
/// start sound queued on the page, the source's cursor over everything.
#[test]
fn a_tool_drag_marks_its_kit_and_target() {
    let mut t = Tree::new(scale());
    let w = InventoryBags::open(&mut t, &view());
    let page = w.pages()[0];
    set_tool_marks(&mut t, page, Some(0), Some(2));
    play_on_page(&mut t, page, UiSound { file_id: 91_621 });
    let art = CursorKind::Art {
        file_id: 111_825,
        hotspot: [0, 0],
    };
    t.set_drag_cursor(Some(art));
    let p = centre(&t, page, 2);
    assert_eq!(page_slot_at(&mut t, page, p), Some(2));
    let f = t.control_mut::<BagFrame>(page).unwrap();
    assert_ne!(f.slot_style(0) & style::LIGHT, 0, "the kit is light");
    assert_ne!(f.slot_style(2) & style::LIT, 0, "the target is lit");
    let mut sounds = Vec::new();
    f.take_sounds(&mut sounds);
    assert_eq!(sounds, [UiSound { file_id: 91_621 }]);
    let mut res = crate::game::test_support::resources();
    assert_eq!(t.frame(&mut res).cursor, art, "anywhere, without a capture");
    set_tool_marks(&mut t, page, None, None);
    t.set_drag_cursor(None);
    let f = t.control_mut::<BagFrame>(page).unwrap();
    assert_eq!(f.slot_style(0), SLOT_IMAGE_FLAGS, "the drag ended");
}

/// A press released on an item before [`DRAG_START`] is a
/// click on its slot; past it, the drag's drop; an empty slot reports none.
#[test]
fn a_press_released_in_place_is_a_click_on_the_item() {
    let mut t = Tree::new(scale());
    let w = InventoryBags::open(&mut t, &view());
    let page = w.pages()[0];
    let from = centre(&t, page, 0);
    t.input(GameInput::PointerMoved(from));
    button(&mut t, from, true);
    let notifies = t.input(GameInput::PointerButton {
        pos: from,
        primary: true,
        pressed: false,
    });
    let got: Vec<InventoryNotify> = notifies.into_iter().map(|n| w.notify(&mut t, n)).collect();
    assert!(
        got.contains(&InventoryNotify::Click { bag: 0, slot: 0 }),
        "{got:?}"
    );
    let empty = centre(&t, page, 1);
    t.input(GameInput::PointerMoved(empty));
    button(&mut t, empty, true);
    let notifies = t.input(GameInput::PointerButton {
        pos: empty,
        primary: true,
        pressed: false,
    });
    let got: Vec<InventoryNotify> = notifies.into_iter().map(|n| w.notify(&mut t, n)).collect();
    assert!(
        !got.iter()
            .any(|n| matches!(n, InventoryNotify::Click { .. })),
        "{got:?}"
    );
}

/// The slot menu grows to its widest label (a long translation of
/// "Identify All Gold Items"), never shrinks below its own width, and stays
/// on screen. **Fails if** the long label's end runs past the menu's edge.
#[test]
fn the_slot_menu_is_as_wide_as_its_widest_label() {
    use eden_client::ui_art::RichText;
    let long = "Alle goldenen Gegenstaende identifizieren, alle violetten dazu";
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    for (text, grows) in [("Sort", false), (long, true)] {
        let mut t = Tree::new(scale());
        let w = InventoryBags::open(&mut t, &view());
        let page = w.pages()[0];
        let at = t.abs_rect(page).unwrap();
        let slot = Rect::new(at.x, at.y, 40.0, 40.0);
        w.open_menu(
            &mut t,
            0,
            slot,
            vec![LabelText::Authored(RichText::plain(text))],
        );
        let open = t.popup_of(page).expect("open");
        let before = t.rect(open).unwrap();
        w.measure_menu(&mut t, &mut res);
        let after = t.rect(open).unwrap();
        let need = t
            .control_mut::<DropListPopup>(open)
            .and_then(|p| p.label_width(&mut res, &scale()))
            .expect("measured");
        if grows {
            assert!(
                need > before.w,
                "the label outgrows the menu ({need} <= {before:?})"
            );
            assert!((after.w - need).abs() < 0.5, "{after:?}, needs {need}");
        } else {
            assert_eq!(after, before, "a short label keeps the width");
        }
        assert!(after.right() <= scale().screen[0], "{after:?} on screen");
    }
}

/// The window's grip drag grows it up to [`WINDOW_MAX`]'s width and no
/// further.
///
/// Fails without the window's maximum (the drag runs to 839 wide).
#[test]
fn the_grip_stops_at_the_maximum_width() {
    let mut t = Tree::new(scale());
    let w = InventoryBags::open(&mut t, &view());
    let r = t.rect(w.window).unwrap();
    let corner = [r.x + r.w - 2.0, r.y + r.h - 2.0];
    let button = |pos, pressed| GameInput::PointerButton {
        pos,
        primary: true,
        pressed,
    };
    t.input(button(corner, true));
    t.input(GameInput::PointerMoved([corner[0] + 100.0, corner[1]]));
    assert_eq!(t.rect(w.window).unwrap().w, r.w + 100.0, "the grip drags");
    let far = [corner[0] + 600.0, corner[1]];
    t.input(GameInput::PointerMoved(far));
    t.input(button(far, false));
    let end = t.rect(w.window).unwrap();
    assert_eq!(end.w, WINDOW_MAX[0]);
    assert_eq!(end.x, r.x, "the left stays");
}

/// A saved size past [`WINDOW_MAX`] (a row saved before the maximum) is cut
/// to it on restore, the top left kept; one inside it is kept.
///
/// Fails without the restore's cut (the window opens 900 x 790).
#[test]
fn a_saved_size_past_the_maximum_is_cut_on_restore() {
    let mut t = Tree::new(scale());
    let w = InventoryBags::open(&mut t, &view());
    let key = t.window_key(w.window).expect("a placed window");
    let screen = scale().screen;
    let restore = |t: &mut Tree, rect: Rect| {
        let mut file = t.placements().clone();
        file.rows
            .insert(key, crate::game::layout::to_placement(rect, screen, false));
        t.apply_placements(&file);
        t.rect(w.window).unwrap()
    };
    let big = restore(&mut t, Rect::new(100.0, 10.0, 900.0, 790.0));
    assert_eq!([big.w, big.h], WINDOW_MAX);
    assert_eq!((big.x, big.y), (100.0, 10.0), "the top left stays");
    let small = restore(&mut t, Rect::new(100.0, 10.0, 400.0, 500.0));
    assert_eq!(
        (small.w, small.h),
        (400.0, 500.0),
        "inside the maximum: kept"
    );
}

/// Empty bags of `slots` slots each.
fn bags(slots: &[usize]) -> InventoryView {
    let bag = |&n: &usize| BagView {
        slots: vec![None; n],
        title: None,
    };
    InventoryView {
        bags: slots.iter().map(bag).collect(),
    }
}

/// Drags the window's bottom right corner by `by`, laid out at each step.
fn drag_corner(t: &mut Tree, w: &InventoryBags, by: [Unit; 2]) {
    let r = t.rect(w.window).unwrap();
    let px = t.scale().px_per_unit;
    let corner = [r.right() - 2.0, r.bottom() - 2.0];
    let at = |part: f32| [0, 1].map(|i| (corner[i] + by[i] * part) * px);
    button(t, at(0.0), true);
    for part in [0.5, 1.0] {
        t.input(GameInput::PointerMoved(at(part)));
        w.layout(t);
    }
    button(t, at(1.0), false);
    w.layout(t);
}

/// Whether the bags' view shows its scroll bar.
fn scrolls(t: &mut Tree, w: &InventoryBags) -> bool {
    let h = t.rect(w.view).unwrap().h;
    t.control_mut::<ScrollView>(w.view).unwrap().shows_bar(h)
}

/// Bags of 20, 10, 15 and 15 fit the client's maximum (the gap after the
/// last bag does not count); 20, 10, 20 and 20 raise it. Opened, dragged
/// back up after a cut and restored, no scroll bar shows at any interface size.
///
/// Fails when [`max_height`] is always the client's 765 (the bags with 14 rows)
/// or the last gap counts (the bags with 12).
#[test]
fn every_bag_fits_without_a_scroll_bar() {
    let heights = crate::game::FaceHeights {
        per_step: vec![12, 13, 15, 17, 19],
        base: 12,
    };
    for level in UiScaleLevel::ALL {
        for (slots, tall) in [([20, 10, 15, 15], 762.0), ([20, 10, 20, 20], 862.0)] {
            let at = format!("{level:?} {slots:?}");
            let scale = UiScale::new(ScaleInputs::desktop(level), &heights, [3840, 2160]);
            let mut t = Tree::new(scale);
            let w = InventoryBags::open(&mut t, &bags(&slots));
            assert!((t.rect(w.window).unwrap().h - tall).abs() < 0.1, "{at}");
            assert!(!scrolls(&mut t, &w), "{at}: opened");
            drag_corner(&mut t, &w, [0.0, -200.0]);
            assert!(scrolls(&mut t, &w), "{at}: too low");
            drag_corner(&mut t, &w, [0.0, 400.0]);
            assert!(!scrolls(&mut t, &w), "{at}: dragged");
            let end = t.rect(w.window).unwrap().h;
            assert!((end - tall.max(WINDOW_MAX[1])).abs() < 0.1, "{at}: {end}");
            let file = t.placements().clone();
            w.close(&mut t);
            // The bags come after the window: the saved height comes back.
            let mut w = InventoryBags::open(&mut t, &bags(&[]));
            t.apply_placements(&file);
            w.update(&mut t, &bags(&slots));
            assert!(!scrolls(&mut t, &w), "{at}: restored");
        }
    }
}

/// Fewer rows in a wider window leave its height alone, and a screen lower
/// than the bags keeps the scroll bar.
///
/// Fails when the maximum ignores the window's own height (862 becomes 765
/// while the drag runs).
#[test]
fn a_wider_window_keeps_its_height_and_a_low_screen_its_bar() {
    let slots = [20, 10, 20, 20];
    let mut t = crate::game::test_support::tree([1920, 1080]);
    let w = InventoryBags::open(&mut t, &bags(&slots));
    let before = t.rect(w.window).unwrap();
    drag_corner(&mut t, &w, [200.0, 0.0]);
    let after = t.rect(w.window).unwrap();
    assert_eq!([after.w, after.h], [before.w + 200.0, before.h]);
    let mut t = crate::game::test_support::tree([1280, 800]);
    let w = InventoryBags::open(&mut t, &bags(&slots));
    let r = t.rect(w.window).unwrap();
    assert!(r.y >= 0.0 && r.bottom() <= 800.0, "{r:?}");
    assert!(scrolls(&mut t, &w));
}

/// A right press on the bags is theirs: its release opens the item's menu.
#[test]
fn the_bags_keep_the_right_button() {
    assert!(BagFrame::new(true).takes_other_buttons());
}
