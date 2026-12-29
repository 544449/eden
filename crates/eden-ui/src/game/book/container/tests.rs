#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use super::*;
use crate::game::test_support;

fn model(n: u32) -> ContainerModel {
    ContainerModel {
        title: LabelText::client(0x14f),
        cells: (1..=n)
            .map(|page| ContainerCell {
                page,
                icon: Some(page.saturating_add(100)),
                owned: page % 2 == 1,
                tip: (page == 1).then_some(StringKey::Id(0x14f)),
            })
            .collect(),
    }
}

/// Seven pages: three to a row from the top, the grid (`192 × 192`)
/// centred in the `256 × 256` client, the backdrop filling it; the close box
/// closes. **Fails if** the grid runs other than three across or leaves
/// the centre.
#[test]
fn the_pages_sit_three_across_centred_in_the_client() {
    let mut t = test_support::tree([1280, 800]);
    let w = ContainerWindow::open(&mut t, &model(7));
    let [left, top, ..] = client_border(WINDOW_STYLE);
    let back = t.rect(w.backdrop).expect("backdrop");
    assert_eq!((back.x, back.y, back.w, back.h), (left, top, 256.0, 256.0));
    let r = |i: usize| t.rect(w.cells()[i]).expect("cell");
    let first = r(0);
    assert_eq!((first.x, first.y), (left + 32.0, top + 32.0));
    assert_eq!((r(2).x - first.x, r(2).y), (128.0, first.y));
    assert_eq!((r(3).x, r(3).y - first.y), (first.x, 64.0));
    assert_eq!((r(6).x, r(6).y - first.y), (first.x, 128.0));
    assert_eq!((first.w, first.h), (CELL[0], CELL[1]));
    assert_eq!(w.tip(0), Some(StringKey::Id(0x14f)));
    assert_eq!(w.tip(1), None);
    assert_eq!(w.notify(Notify::CloseClicked(w.window)), BookNotify::Close);
    assert_eq!(w.notify(Notify::Activated(w.window)), BookNotify::Pass);
}

fn button(t: &mut Tree, p: [Unit; 2], pressed: bool) {
    t.input(crate::game::GameInput::PointerButton {
        pos: p,
        primary: true,
        pressed,
    });
}

/// A page in the book pressed and moved past `DRAG_START` drags (its
/// picture), and let go it drops where the pointer is, once; a page not in
/// the book never drags. **Fails if** a short press drops, or an unowned
/// page leaves the book.
#[test]
fn an_owned_page_drags_out_and_drops_where_let_go() {
    let mut t = test_support::tree([1280, 800]);
    let w = ContainerWindow::open(&mut t, &model(4));
    let centre = |t: &Tree, i: usize| {
        let r = t.abs_rect(w.cells()[i]).expect("cell");
        [r.x + r.w * 0.5, r.y + r.h * 0.5]
    };
    let from = centre(&t, 0);
    t.input(crate::game::GameInput::PointerMoved(from));
    button(&mut t, from, true);
    t.input(crate::game::GameInput::PointerMoved([
        from[0] + 1.0,
        from[1],
    ]));
    assert_eq!(w.dragged(&mut t), None, "under DRAG_START: a press");
    let to = [from[0] + 400.0, from[1] + 10.0];
    t.input(crate::game::GameInput::PointerMoved(to));
    assert_eq!(w.dragged(&mut t), Some((1, Some(101))));
    let n = t.input(crate::game::GameInput::PointerButton {
        pos: to,
        primary: true,
        pressed: false,
    });
    assert!(n.contains(&Notify::Activated(w.cells()[0])), "{n:?}");
    assert!(w.holds_cell(w.cells()[0]) && !w.holds_cell(w.window));
    assert_eq!(w.take_drop(&mut t, w.cells()[0]), Some((1, to)));
    assert_eq!(w.take_drop(&mut t, w.cells()[0]), None, "taken once");
    assert_eq!(w.dragged(&mut t), None);
    // Page 2 is not in the book.
    let from = centre(&t, 1);
    t.input(crate::game::GameInput::PointerMoved(from));
    button(&mut t, from, true);
    t.input(crate::game::GameInput::PointerMoved(to));
    assert_eq!(w.dragged(&mut t), None);
    button(&mut t, to, false);
    assert_eq!(w.take_drop(&mut t, w.cells()[1]), None);
}
