#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;

fn tree() -> Tree {
    crate::game::test_support::tree([1280, 800])
}

fn view() -> MercView {
    MercView {
        slots: vec![true, true, false],
        selected: 2,
        state: SlotState::Open,
        personality: 0,
    }
}

/// `[GmView-MercenaryRoster]`: the doll under the picker; Register, Remove
/// and Cancel side by side; the slots square, less the bar, only the
/// roster's shown. An open slot: Register on, Remove off, the
/// spinner shown.
///
/// Fails when every slot is placed at x 0.
#[test]
fn the_desktop_form_places() {
    let mut t = tree();
    let w = MercenaryRosterWindow::open(&mut t, None, &view(), None);
    let r = |id| t.rect(id).expect("placed");
    let (register, remove, cancel) = (r(w.register), r(w.remove), r(w.cancel));
    assert!(register.right() <= remove.x && remove.right() <= cancel.x);
    let body = t.rect(w.window).expect("placed");
    let picker = r(w.picker);
    assert!(picker.right() <= body.right(), "{picker:?}");
    assert!(picker.w > picker.h && r(w.preview).y >= picker.bottom());
    let (first, second) = (r(w.tiles[0]), r(w.tiles[1]));
    assert_eq!(first.w, first.h, "square");
    assert!(first.h < picker.h, "less the bar");
    assert_eq!(second.x - first.x, first.w, "side by side");
    assert!(t.visible(w.tiles[2]) && !t.visible(w.tiles[3]));
    assert!(t.is_enabled(w.register) && !t.is_enabled(w.remove));
    assert!(t.visible(w.spinner));
}

/// On the mobile interface the `…Mobile` form places it: no Cancel, the
/// picker a column, its slots two a row.
///
/// Fails when mobile places by `[GmView-MercenaryRoster]`.
#[test]
fn the_mobile_form_places() {
    let mut t = tree();
    t.set_mobile_places(&[]);
    let w = MercenaryRosterWindow::open(&mut t, None, &view(), None);
    assert!(!t.visible(w.cancel), "no Cancel on mobile");
    let picker = t.rect(w.picker).expect("placed");
    assert!(picker.h > picker.w, "{picker:?}");
    let (first, third) = (t.rect(w.tiles[0]).unwrap(), t.rect(w.tiles[2]).unwrap());
    assert_eq!(
        (third.x, third.y),
        (first.x, first.y + first.h),
        "slot 2 starts the second row"
    );
}

/// A registered slot: Remove on, Register off, the spinner hidden; the
/// buttons, the spinner and a slot map to their notifies.
#[test]
fn the_controls_map_to_their_notifies() {
    let mut t = tree();
    let mut v = view();
    v.state = SlotState::Registered;
    let name = CharacterName::new("Invented Name".to_owned());
    let w = MercenaryRosterWindow::open(&mut t, None, &v, Some(&name));
    assert!(!t.is_enabled(w.register) && t.is_enabled(w.remove));
    assert!(!t.visible(w.spinner));
    let n = |n| w.notify(n);
    assert_eq!(n(Notify::Activated(w.register)), Some(MercNotify::Register));
    assert_eq!(n(Notify::Activated(w.remove)), Some(MercNotify::Remove));
    assert_eq!(n(Notify::Activated(w.cancel)), Some(MercNotify::Close));
    assert_eq!(n(Notify::Activated(w.tiles[1])), Some(MercNotify::Pick(1)));
    let up = Notify::Selected {
        id: w.spinner,
        index: spin::UP,
    };
    assert_eq!(n(up), Some(MercNotify::Personality(true)));
}

/// The delete box: Delete enables only when the guard passes the typed text;
/// its buttons map to their notifies.
///
/// Fails when Delete is enabled regardless.
#[test]
fn the_delete_box_enables_by_the_guard() {
    fn exact(name: &CharacterName, typed: &[u16]) -> bool {
        name.matches_typed(typed)
    }
    let mut t = tree();
    let mut w = MercenaryRosterWindow::open(&mut t, None, &view(), None);
    w.open_delete(&mut t, CharacterName::new("Ab Cd".to_owned()));
    let d = w.delete.expect("open");
    let name = CharacterName::new("Ab Cd".to_owned());
    assert!(!t.is_enabled(d.delete), "created disabled");
    for ch in "Ab C".chars() {
        let _ = t.text(ch);
    }
    assert!(!w.delete_passes(&mut t, &name, exact));
    assert!(!t.is_enabled(d.delete));
    let _ = t.text('d');
    assert!(w.delete_passes(&mut t, &name, exact));
    assert!(t.is_enabled(d.delete));
    assert_eq!(
        w.notify(Notify::Activated(d.delete)),
        Some(MercNotify::DeleteConfirm)
    );
    assert_eq!(
        w.notify(Notify::Activated(d.cancel)),
        Some(MercNotify::DeleteCancel)
    );
}

/// The spinner wraps over the fourteen personalities both ways.
#[test]
fn the_personality_wraps() {
    assert_eq!(next_personality(0, false), PERSONALITIES - 1);
    assert_eq!(next_personality(PERSONALITIES - 1, true), 0);
    assert_eq!(next_personality(3, true), 4);
}

/// A screen lower than the dialog row's least size lays out by the mobile
/// form, its parts shrunk to stay inside the window.
///
/// Fails when `compact` covers the mobile interface alone.
#[test]
fn a_small_screen_takes_the_compact_form() {
    let mut t = Tree::new(crate::game::UiScale::new(
        crate::game::ScaleInputs::desktop(crate::game::UiScaleLevel::Level4),
        &crate::game::test_support::heights(),
        [1280, 800],
    ));
    let w = MercenaryRosterWindow::open(&mut t, None, &view(), None);
    let frame = t.rect(w.window).expect("placed");
    let p = t.rect(w.picker).expect("placed");
    assert!(p.h > p.w, "the mobile form's column");
    for id in [w.picker, w.preview, w.register, w.remove, w.spinner] {
        let r = t.rect(id).expect("placed");
        assert!(
            r.bottom() <= frame.bottom() + 0.5,
            "inside the window: {r:?} {frame:?}"
        );
        assert!(
            r.right() <= frame.right() + 0.5,
            "inside the window: {r:?} {frame:?}"
        );
    }
}
