use super::*;
use crate::game::FrameId;
use crate::game::ui_art::RichText;
use crate::game::widgets::drop_list::row_rect;
use crate::game::widgets::tests::scale;

/// A list longer than its box scrolls, Up / Down and a
/// late `set_selected` keep the selected row inside the body, and a wheel
/// detent moves one row (the list's mouse wheel).
#[test]
fn a_long_list_box_keeps_its_selection_in_view() {
    let s = scale();
    let items: Vec<LabelText> = (0..30).map(|_| RichText::plain("Row").into()).collect();
    let mut list = ListBox::new(items);
    let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
    let view = FrameView::new(FrameId(3), rect, &s);
    let body = list_box_body(rect);
    let shown = |l: &ListBox| {
        let r = row_rect(l.rows_rect(rect), l.selected());
        r.y >= body.y - 0.5 && r.y + r.h <= body.y + body.h + 0.5
    };
    let key = |k| KeyEvent {
        key: k,
        pressed: true,
        mods: crate::game::Modifiers::default(),
        repeat: false,
    };
    for _ in 0..20 {
        list.key(&view, key(UiKey::Down));
    }
    assert_eq!(list.selected(), 20);
    assert!(list.scroll().pos() > 0, "scrolled down");
    assert!(shown(&list), "row 20 in view");
    for _ in 0..20 {
        list.key(&view, key(UiKey::Up));
    }
    assert_eq!((list.selected(), list.scroll().pos()), (0, 0));
    assert!(list.wheel(&view, -1.0), "the wheel scrolls a long list");
    for _ in 0..30 {
        list.advance(&view, 0.1);
    }
    #[expect(clippy::cast_possible_truncation, reason = "a small constant")]
    let row = ROW_PITCH as i32;
    assert_eq!(list.scroll().pos(), row, "one row a detent");
    list.set_selected(29);
    list.advance(&view, 0.0);
    assert!(shown(&list), "the last row revealed");
    let short = ListBox::new(vec![RichText::plain("One").into()]);
    assert!(
        !short.scroll().shows_bar(body.h),
        "a short list shows no bar"
    );
}
