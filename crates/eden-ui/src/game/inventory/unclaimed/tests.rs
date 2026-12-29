use super::*;
use crate::game::inventory::SlotItem;

fn bag(n: usize) -> BagView {
    BagView {
        slots: (0..n)
            .map(|i| {
                (i % 2 == 0).then(|| {
                    SlotItem::model_image(u32::try_from(i).unwrap_or(0).saturating_add(100))
                })
            })
            .collect(),
        title: None,
    }
}

/// The slot rows: four slots 41 apart, each row 50 under the
/// last. Fails with five columns (the bag pages' least).
#[test]
fn the_slots_stand_four_to_a_row() {
    assert_eq!(slot_rect(0), Rect::new(0.0, 0.0, 39.0, 48.0));
    assert_eq!(slot_rect(3), Rect::new(123.0, 0.0, 39.0, 48.0));
    assert_eq!(slot_rect(4), Rect::new(0.0, 50.0, 39.0, 48.0));
    assert_eq!(slot_rect(9), Rect::new(41.0, 100.0, 39.0, 48.0));
}

/// The dialog at its `[GmView-Dialog]` rect (`rt` at 1024 × 768), Accept
/// All by the form at the client area's bottom right; its press is the
/// move-all, anything else passes. Fails without the form placement: Accept All
/// at the origin.
#[test]
fn the_dialog_opens_at_its_row_with_accept_all_at_the_bottom_right() {
    let mut tree = crate::game::test_support::tree([1024, 768]);
    let w = UnclaimedWindow::open(&mut tree, None, &bag(6));
    let at = tree.rect(w.window).expect("placed");
    assert_eq!(at, DEFAULT_RECT);
    let [left, top, right, bottom] = client_border(WINDOW_STYLE);
    let accept = tree.abs_rect(w.accept()).expect("placed");
    let client_right = at.x + at.w - right;
    let client_bottom = at.y + at.h - bottom;
    assert!(
        (accept.y + accept.h - client_bottom).abs() < 0.5,
        "{accept:?} in {at:?}"
    );
    assert!((accept.x + accept.w - client_right).abs() < 0.5);
    let page = tree.abs_rect(w.page()).expect("placed");
    let first = slot_rect_in(&mut tree, &w, 0);
    assert_eq!([first.x, first.y], [at.x + left, at.y + top]);
    assert_eq!(
        [page.x, page.y],
        [first.x, first.y],
        "the page is the client area"
    );
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(w.accept())),
        UnclaimedNotify::AcceptAll
    );
    let other = Notify::Activated(w.window);
    assert_eq!(w.notify(&mut tree, other), UnclaimedNotify::Pass(other));
    w.close(&mut tree);
}

/// Slot `i`'s absolute rect as the page draws it.
fn slot_rect_in(tree: &mut Tree, w: &UnclaimedWindow, i: usize) -> Rect {
    let at = tree.abs_rect(w.page()).expect("placed");
    let f = tree.control_mut::<BagFrame>(w.page()).expect("page");
    f.rect(i).translate([at.x, at.y])
}

fn centre(r: Rect) -> [Unit; 2] {
    [r.x + r.w * 0.5, r.y + r.h * 0.5]
}

fn button(tree: &mut Tree, p: [Unit; 2], pressed: bool) -> Vec<Notify> {
    tree.input(crate::game::GameInput::PointerButton {
        pos: p,
        primary: true,
        pressed,
    })
}

/// A slot's item dragged out and released elsewhere is the dialog's drop
/// at that point; a click (no travel) does nothing; the slots take no
/// drop, so a drag over another slot lights nothing. Fails when the page is
/// left a drop target, or the drop is read as a click.
#[test]
fn an_item_drags_out_of_its_slot_and_drops_elsewhere() {
    let mut tree = crate::game::test_support::tree([1024, 768]);
    let w = UnclaimedWindow::open(&mut tree, None, &bag(6));
    let from = centre(slot_rect_in(&mut tree, &w, 0));
    let over = centre(slot_rect_in(&mut tree, &w, 1));
    // A click.
    tree.input(crate::game::GameInput::PointerMoved(from));
    button(&mut tree, from, true);
    for n in button(&mut tree, from, false) {
        assert_ne!(
            w.notify(&mut tree, n),
            UnclaimedNotify::AcceptAll,
            "a click is no order"
        );
    }
    // A drag over the next slot, then out to the left.
    button(&mut tree, from, true);
    tree.input(crate::game::GameInput::PointerMoved(over));
    let marks = super::super::page_marks(&mut tree, &[w.page()], None);
    assert!(marks.image.is_some(), "the drag image");
    assert!(!marks.accepted, "no slot of the dialog takes it");
    let out = [100.0, 300.0];
    tree.input(crate::game::GameInput::PointerMoved(out));
    let got: Vec<_> = button(&mut tree, out, false)
        .into_iter()
        .map(|n| w.notify(&mut tree, n))
        .collect();
    assert!(
        got.contains(&UnclaimedNotify::Drop {
            slot: 0,
            point: out
        }),
        "{got:?}"
    );
    w.close(&mut tree);
}
