#![allow(clippy::expect_used, reason = "test assertions")]

use std::sync::Arc;

use eden_client::ui_strings::{Landed, UiText};

use super::super::test_support::{insert_ascii_faces, resources};
use super::*;

const NAME: StringKey = StringKey::Id(101);
const STATUS: StringKey = StringKey::Id(102);

fn land(res: &mut Resources, key: StringKey, text: &str) {
    let _ = res.strings().get(key);
    let epoch = res.strings().epoch();
    res.strings().land(Landed {
        key,
        epoch,
        result: Ok(Arc::new(UiText::from_rich(RichText::from_text(text)))),
    });
}

/// The widget is as tall as its text: the marker's row alone until a text
/// lands, a row more for each step of the status, and more again when a
/// narrower widget wraps them; the user's width and place stay. **Fails if**
/// the status is drawn as one line (two steps as tall as one), a text that
/// lands late is cut off, or the text does not wrap at the widget's width.
#[test]
fn the_widget_is_as_tall_as_its_wrapped_steps() {
    let mut res = resources();
    insert_ascii_faces(&mut res);
    let mut tree = crate::game::test_support::tree([1280, 800]);
    let w = ActiveQuestWidget::open(&mut tree);
    let height = |tree: &mut Tree, res: &mut Resources| {
        w.fit(tree, res);
        tree.rect(w.frame).expect("open").h
    };
    let empty = height(&mut tree, &mut res);
    w.update(
        &mut tree,
        &ActiveQuestView {
            name: Some(NAME),
            steps: vec![ActiveStep::Status(STATUS)],
        },
    );
    assert_eq!(height(&mut tree, &mut res), empty, "nothing has landed");
    land(&mut res, NAME, "Quest");
    land(&mut res, STATUS, "{s}Find the sentinel.");
    let one = height(&mut tree, &mut res);
    assert!(one > empty, "{one} {empty}");
    land(
        &mut res,
        STATUS,
        "{sc}Find the sentinel.{s}Return to the captain.",
    );
    let two = height(&mut tree, &mut res);
    assert!(two > one, "a row for each step: {two} {one}");
    let r = tree.rect(w.frame).expect("open");
    tree.set_rect(w.frame, Rect::new(r.x, r.y, 110.0, r.h));
    let narrow = height(&mut tree, &mut res);
    assert!(narrow > two, "wrapped: {narrow} {two}");
    let now = tree.rect(w.frame).expect("open");
    assert_eq!((now.x, now.y, now.w), (r.x, r.y, 110.0));
}
