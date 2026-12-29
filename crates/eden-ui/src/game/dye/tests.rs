#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;
use crate::game::GameInput;

fn tree() -> Tree {
    crate::game::test_support::tree([1280, 800])
}

fn dye() -> SlotItem {
    SlotItem::model_image(0x1_2345)
}

/// `[GmView-Dye]`: the four slots stacked at the body's left, the doll right
/// of them, Apply left of Cancel, both at the bottom, the warning between the
/// doll and the buttons.
///
/// Fails if every slot is placed at `Dye1`.
#[test]
fn the_parts_place_by_the_form() {
    let mut t = tree();
    let w = DyeWindow::open(&mut t, None, &DyeView::default());
    let r = |id| t.rect(id).expect("placed");
    let slots = w.slots.map(r);
    for (a, b) in slots.iter().zip(slots.iter().skip(1)) {
        assert!(b.y >= a.y + a.h, "{a:?} over {b:?}");
        assert_eq!((a.x, a.w, a.h), (b.x, b.w, b.h));
    }
    let doll = r(w.preview);
    assert!(doll.x >= slots[0].x + slots[0].w);
    let (apply, cancel, warn) = (r(w.apply), r(w.cancel), r(w.warning));
    assert!(cancel.x >= apply.x + apply.w);
    assert!(warn.y >= doll.y + doll.h && warn.y + warn.h <= apply.y + 0.5);
    let body = r(w.window);
    assert!(apply.y + apply.h <= body.h, "inside the window");
}

/// A warning shows in red and holds Apply; none enables it.
///
/// Fails if Apply is left enabled.
#[test]
fn a_warning_holds_apply() {
    let mut t = tree();
    let view = DyeView {
        slots: [Some(dye()), None, None, None],
        warning: Some(eden_client::dye_dialog::text::NO_ITEM),
    };
    let w = DyeWindow::open(&mut t, None, &view);
    assert!(!t.is_enabled(w.apply));
    assert!(t.visible(w.warning));
    w.update(
        &mut t,
        &DyeView {
            warning: None,
            ..view
        },
    );
    assert!(t.is_enabled(w.apply));
    assert!(!t.visible(w.warning));
}

/// The notifies: a slot's press empties it; Apply, Cancel and the close
/// box; a drop point finds its slot or the doll.
///
/// Fails without the slot arm.
#[test]
fn the_buttons_and_slots_notify() {
    let mut t = tree();
    let view = DyeView {
        slots: [None, Some(dye()), None, None],
        ..DyeView::default()
    };
    let w = DyeWindow::open(&mut t, None, &view);
    assert_eq!(
        w.notify(&mut t, Notify::Activated(w.slots[1])),
        Some(DyeNotify::Empty(1))
    );
    assert_eq!(
        w.notify(&mut t, Notify::Activated(w.apply)),
        Some(DyeNotify::Apply)
    );
    assert_eq!(
        w.notify(&mut t, Notify::Activated(w.cancel)),
        Some(DyeNotify::Close)
    );
    assert_eq!(
        w.notify(&mut t, Notify::CloseClicked(w.window)),
        Some(DyeNotify::Close)
    );
    let slot = t.abs_rect(w.slots[2]).expect("placed");
    assert_eq!(w.slot_under(&t, [slot.x + 1.0, slot.y + 1.0]), Some(2));
    let doll = t.abs_rect(w.preview).expect("placed");
    assert!(w.preview_under(&t, [doll.x + 5.0, doll.y + 5.0]));
    assert_eq!(w.slot_under(&t, [doll.x + 5.0, doll.y + 5.0]), None);
}

/// The grip drag grows the window up to [`MAX_SIZE`] and no further.
///
/// Fails without the window's maximum (the drag runs to 600 wide).
#[test]
fn the_grip_stops_at_the_maximum_size() {
    let mut t = tree();
    let w = DyeWindow::open(&mut t, None, &DyeView::default());
    let r = t.rect(w.window).expect("placed");
    let corner = [r.x + r.w - 2.0, r.y + r.h - 2.0];
    let button = |pos, pressed| GameInput::PointerButton {
        pos,
        primary: true,
        pressed,
    };
    t.input(button(corner, true));
    t.input(GameInput::PointerMoved([
        corner[0] + 60.0,
        corner[1] + 100.0,
    ]));
    let mid = t.rect(w.window).expect("placed");
    assert_eq!((mid.w, mid.h), (r.w + 60.0, r.h + 100.0), "the grip drags");
    let far = [corner[0] + 300.0, corner[1] + 400.0];
    t.input(GameInput::PointerMoved(far));
    t.input(button(far, false));
    let end = t.rect(w.window).expect("placed");
    assert_eq!([end.w, end.h], MAX_SIZE);
    assert_eq!((end.x, end.y), (r.x, r.y), "the top left stays");
}

/// A press on a filled slot lifts its dye into a drag (the drag image)
/// until the release; an empty slot's press does nothing.
///
/// Fails if the dye is kept after the release.
#[test]
fn a_slot_drags_its_dye_out() {
    let mut t = tree();
    let view = DyeView {
        slots: [Some(dye()), None, None, None],
        ..DyeView::default()
    };
    let w = DyeWindow::open(&mut t, None, &view);
    let scale = *t.scale();
    let send = |t: &mut Tree, slot: usize, ev| {
        let id = w.slots[slot];
        let rect = t.abs_rect(id).expect("placed");
        let v = FrameView::new(id, rect, &scale);
        t.control_mut::<DyeSlot>(id).expect("a slot").event(&v, ev)
    };
    assert_eq!(send(&mut t, 1, FrameEvent::Press([1.0, 1.0])), None);
    assert_eq!(w.carried(&mut t), None);
    assert_eq!(
        send(&mut t, 0, FrameEvent::Press([1.0, 1.0])),
        Some(Notify::Activated(w.slots[0]))
    );
    assert_eq!(w.carried(&mut t), Some(dye()));
    send(&mut t, 0, FrameEvent::Release { inside: false });
    assert_eq!(w.carried(&mut t), None);
}
