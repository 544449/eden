use super::*;
use crate::game::ui_art::RichText;
use crate::game::widgets::tests::{BAR, click, scale, selected};

/// Two items of equal length draw at the one bar origin: the bar's text
/// generation moves when the shown item does (the info block's stale-level
/// bug, here for the bar), and holds on a redraw with no change.
#[test]
fn the_bar_band_moves_between_equal_length_items() {
    let mut t = Tree::new(scale());
    let items = ["Europe", "Russia"]
        .into_iter()
        .map(RichText::plain)
        .collect();
    let root = t.root();
    let id = t.add(
        root,
        crate::game::FrameSpec::new(BAR, Box::new(DropList::new(items, TextSource::None, 0))),
    );
    let mut res = crate::game::test_support::resources();
    let mut band = |t: &mut Tree| {
        let _ = t.frame(&mut res);
        let list = t.control_mut::<DropList>(id).unwrap();
        assert!(list.shown.get().is_some(), "the draw took the bar's band");
        list.band.get()
    };
    let first = band(&mut t);
    assert_eq!(band(&mut t), first, "no change, same band");
    t.control_mut::<DropList>(id).unwrap().set_selected(1);
    let second = band(&mut t);
    assert_ne!(second, first);
    t.control_mut::<DropList>(id).unwrap().set_selected(0);
    let third = band(&mut t);
    assert!(third != first && third != second, "never an old band");
}

/// A 40-row drop list that fits neither below nor
/// above opens inside the screen, cut, its rows scrolled by a bar (as the
/// client's height-capped list): the current row is scrolled into view, and a
/// click on a shown row picks that row. Fails when the list is left at its full
/// height (past the screen's edge).
#[test]
fn a_long_list_opens_inside_the_screen_and_scrolls() {
    let mut t = Tree::new(scale());
    let items = (0..40)
        .map(|i| RichText::from_text(&format!("Hero {i}")))
        .collect();
    let root = t.root();
    let bar = Rect::new(100.0, 300.0, 200.0, 32.0);
    let id = t.add(
        root,
        crate::game::FrameSpec::new(bar, Box::new(DropList::new(items, TextSource::None, 30))),
    );
    click(&mut t, [150.0, 310.0]);
    let popup = t.popup_of(id).expect("open");
    let r = t.abs_rect(popup).unwrap();
    assert!(r.y >= -1e-3 && r.bottom() <= 800.0 + 1e-3, "{r:?}");
    let p = t.control_mut::<DropListPopup>(popup).unwrap();
    let body = p.body(r);
    assert!(p.scroll.shows_bar(body.h), "a bar");
    // Row 30, the current one, is in view.
    let rows = p.rows_rect(r);
    let row30 = row_rect(rows, 30);
    assert!(
        row30.y >= body.y - 1e-3 && row30.bottom() <= body.bottom() + 1e-3,
        "{row30:?} in {body:?}"
    );
    let n = click(&mut t, [row30.x + 5.0, row30.y + 5.0]);
    assert!(n.is_empty(), "the same row: no change");
    assert_eq!(selected(&mut t, id), 30);
}

/// The client's bar puts its label 1 unit below the middle of its 32-unit
/// bar (the border's 11 over 9); under the toolbox look the label centres on
/// the bar, keeping the border's sides (the arrow).
#[test]
fn a_toolbox_bar_centres_its_label_on_the_bar() {
    let bar = Rect::new(10.0, 40.0, 200.0, 32.0);
    let client = bar_text_rect(bar, false);
    assert_eq!(client, Rect::new(24.0, 51.0, 150.0, 12.0));
    let short = Rect { h: 20.0, ..bar };
    assert_eq!(
        bar_text_rect(short, true),
        Rect::new(24.0, 40.0, 150.0, 20.0)
    );
}

/// A list with a height cap opens no taller than the cap even with room
/// on screen, snapped down to whole rows, and its rows scroll behind a bar (the party window's hero
/// picker, capped at 150). Fails with no cap (the list is as tall as its rows
/// and shows no bar).
#[test]
fn a_capped_list_opens_at_its_cap_with_a_bar() {
    let mut t = Tree::new(scale());
    let items = (0..20)
        .map(|i| RichText::from_text(&format!("Hero {i}")))
        .collect();
    let root = t.root();
    let bar = Rect::new(100.0, 100.0, 200.0, 32.0);
    let id = t.add(
        root,
        crate::game::FrameSpec::new(
            bar,
            Box::new(DropList::new(items, TextSource::None, 0).with_max_height(150.0)),
        ),
    );
    click(&mut t, [150.0, 110.0]);
    let popup = t.popup_of(id).expect("open");
    let r = t.abs_rect(popup).unwrap();
    // 6 border + 4 margins + 10 rows (10 x 14 - 2) = 148: whole rows only.
    assert!((r.h - 148.0).abs() < 1e-3, "{r:?}");
    assert!(r.y > bar.y, "below the bar: {r:?}");
    let p = t.control_mut::<DropListPopup>(popup).unwrap();
    let body = p.body(r);
    assert!(p.scroll.shows_bar(body.h), "a bar");
}

/// A finger's swipe over a long open list scrolls it and picks nothing; the
/// list stays open, and a tap then picks the row under it.
/// Fails when the open list does not tell that it scrolls.
#[test]
fn a_swipe_over_an_open_list_scrolls_it() {
    use crate::game::GameInput;
    let mut t = Tree::new(scale());
    t.set_touch_slop(Some(12.0));
    let items = (0..40)
        .map(|i| RichText::from_text(&format!("Hero {i}")))
        .collect();
    let root = t.root();
    let bar = Rect::new(100.0, 300.0, 200.0, 32.0);
    let id = t.add(
        root,
        crate::game::FrameSpec::new(bar, Box::new(DropList::new(items, TextSource::None, 0))),
    );
    click(&mut t, [150.0, 310.0]);
    let popup = t.popup_of(id).expect("open");
    let r = t.abs_rect(popup).unwrap();
    let mut at = [150.0, r.y + r.h / 2.0];
    let button = |pos, pressed| GameInput::PointerButton {
        pos,
        primary: true,
        pressed,
    };
    t.input(button(at, true));
    for _ in 0..3 {
        at[1] -= 20.0;
        t.input(GameInput::PointerMoved(at));
    }
    assert_eq!(t.input(button(at, false)), []);
    assert_eq!(t.popup_of(id), Some(popup), "still open");
    let p = t.control_mut::<DropListPopup>(popup).unwrap();
    assert_eq!(p.scroll.pos(), 60);
    assert!(p.scroll.bar().range().max_pos() > 60, "short of its end");
    let row = row_rect(p.rows_rect(r), 12);
    click(&mut t, [row.x + 5.0, row.y + 5.0]);
    assert_eq!(selected(&mut t, id), 12);
}

/// An open list under a narrow bar grows to its longest row and the scroll
/// bar beside it, stays on the screen, and a list with room keeps its width.
///
/// Fails when the scroll bar is not counted.
#[test]
fn an_open_list_is_as_wide_as_its_longest_row() {
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let mut t = Tree::new(scale());
    let screen = t.scale().screen[0];
    let mut names: Vec<String> = (0..40).map(|i| format!("Hero {i}")).collect();
    names.push("Mo/Me20 A Hero With A Very Long Name".into());
    let items: Vec<RichText> = names.iter().map(|n| RichText::from_text(n)).collect();
    for (bar, room) in [(120.0, false), (screen - 40.0, true)] {
        let root = t.root();
        let rect = Rect::new(screen - bar - 10.0, 100.0, bar, 32.0);
        let list = DropList::new(items.clone(), TextSource::None, 0).with_max_height(150.0);
        let id = t.add(root, crate::game::FrameSpec::new(rect, Box::new(list)));
        assert_eq!(route(&mut t, Notify::Activated(id)), None);
        let open = t.popup_of(id).expect("open");
        let before = t.rect(open).unwrap();
        widen_open(&mut t, &mut res, id);
        let after = t.rect(open).unwrap();
        if room {
            assert_eq!(after, before);
            continue;
        }
        let scale = *t.scale();
        let p = t.control_mut::<DropListPopup>(open).unwrap();
        let widest = p.label_width(&mut res, &scale).expect("measured");
        let rows = p.rows_rect_for_test(after);
        assert!(rows.w < after.w, "it scrolls");
        assert!(rows.w >= widest - 0.01, "{rows:?} for {widest}");
        assert!(after.x + after.w <= screen + 0.01, "{after:?}");
        assert_eq!([after.y, after.h], [before.y, before.h]);
        widen_open(&mut t, &mut res, id);
        assert_eq!(t.rect(open), Some(after), "once");
        t.close_popup(open);
    }
}
