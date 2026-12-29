#![allow(clippy::expect_used, reason = "test fixtures")]

use eden_client::ui_strings::StringKey;

use super::super::test_support;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::super::widgets::window_frame::{Window, client_border};
use super::super::{Notify, Rect};
use super::{AnnouncementWindow, CHILD_CODE, DEFAULT_RECT, WINDOW_STYLE, wrap_width};

/// The text wraps at the view's width until it is taller than the view,
/// then at the width less the bar. Fails when the whole width is kept.
#[test]
fn the_text_makes_room_for_the_bar() {
    assert_eq!(wrap_width(280.0, 300.0, 120.0), 280.0);
    assert_eq!(wrap_width(280.0, 300.0, 300.0), 280.0);
    assert_eq!(
        wrap_width(280.0, 300.0, 301.0),
        280.0 - BAR_WIDTH - CONTENT_GAP
    );
}

/// The dialog shown: the row's name, child code, style and default size; the
/// view fills the client; the close box is the window's. Fails with the view at
/// the frame's rect.
#[test]
fn the_dialog_opens_from_its_row() {
    let mut tree = test_support::tree([1024, 768]);
    let w = AnnouncementWindow::open(&mut tree, StringKey::Id(0x337));
    assert_eq!(tree.name(w.window), Some("Announcement"));
    assert_eq!(tree.code(w.window), Some(CHILD_CODE));
    assert_eq!(
        tree.find_child_by_name(tree.root(), "Announcement"),
        Some(w.window)
    );
    assert!(
        tree.control_mut::<Window>(w.window)
            .is_some_and(|c| c.style() == WINDOW_STYLE)
    );
    let frame = tree.rect(w.window).expect("placed");
    assert_eq!([frame.w, frame.h], [DEFAULT_RECT.w, DEFAULT_RECT.h]);
    let [left, top, right, bottom] = client_border(WINDOW_STYLE);
    assert_eq!(
        tree.rect(w.view),
        Some(Rect::new(
            left,
            top,
            frame.w - left - right,
            frame.h - top - bottom
        ))
    );
    assert_eq!(w.key(), StringKey::Id(0x337));
    assert!(w.close_clicked(Notify::CloseClicked(w.window)));
    assert!(!w.close_clicked(Notify::CloseClicked(w.text_frame())));
    let window = w.window;
    w.close(&mut tree);
    assert_eq!(tree.rect(window), None);
}
