#![allow(clippy::expect_used, reason = "test fixtures")]

use eden_client::ui_strings::StringKey;

use super::super::party::{BarFill, BarView};
use super::super::test_support;
use super::super::widgets::window_frame::Window;
use super::super::{Notify, Unit};
use super::{
    MINION, MinionNotify, MinionView, MinionWindow, SPIRIT, Section, layout, section, window_height,
};

fn row(agent: u32) -> BarView {
    BarView {
        fill: BarFill::Placeholder,
        tag: None,
        name: StringKey::Id(0),
        agent: Some(agent),
        absent: false,
    }
}

fn view(minions: &[u32], spirits: &[u32]) -> MinionView {
    MinionView {
        sections: [
            minions.iter().map(|&a| row(a)).collect(),
            spirits.iter().map(|&a| row(a)).collect(),
        ],
        selected: None,
    }
}

/// The spirit bit picks list 2 (also with the minion bit), the minion bit list
/// 1, neither no row. Fails when the minion bit is tested first (the both-bits
/// case lands in list 1).
#[test]
fn the_class_bits_pick_the_list() {
    assert_eq!(section(MINION), Some(Section::Minions));
    assert_eq!(section(SPIRIT), Some(Section::Spirits));
    assert_eq!(section(MINION | SPIRIT), Some(Section::Spirits));
    assert_eq!(section(0x30), None);
    assert_eq!(section(0), None);
}

/// Each non-empty list's header, then its bars while open; an empty list takes
/// no room; a closed one only its header. Fails when an empty list's header is
/// laid out (the spirits' header moves down).
#[test]
fn the_lists_stack_header_first() {
    let h: Unit = 25.0;
    let bar = super::bar::BAR_HEIGHT;
    let l = layout([2, 1], [false, false], 180.0, h);
    assert_eq!(l.sections[0].0.map(|r| r.y), Some(0.0));
    assert_eq!(l.sections[0].1.len(), 2);
    assert_eq!(l.sections[1].0.map(|r| r.y), Some(h + 2.0 * bar));
    assert_eq!(l.height, 2.0 * h + 3.0 * bar);
    let empty = layout([0, 1], [false, false], 180.0, h);
    assert_eq!(empty.sections[0].0, None);
    assert_eq!(empty.sections[1].0.map(|r| r.y), Some(0.0));
    let closed = layout([2, 1], [true, false], 180.0, h);
    assert_eq!(closed.sections[0].1, Vec::<super::Rect>::new());
    assert_eq!(closed.height, 2.0 * h + bar);
    assert!(window_height(0.0) >= super::EMPTY_HEIGHT);
}

/// The window: the client's form (name, code, title, style); a header
/// shown only while its list has rows; the window's height follows the
/// rows; a header's press closes its list; the close box asks to close.
/// Fails with the header left visible when empty, or the resize dropped (the
/// height stays).
#[test]
fn the_window_follows_its_rows() {
    let mut tree = test_support::tree([1024, 768]);
    let mut w = MinionWindow::open(&mut tree, &view(&[10, 11], &[]));
    assert_eq!(tree.name(w.window), Some("PartyMinions"));
    assert!(
        tree.control_mut::<Window>(w.window)
            .is_some_and(|c| c.style() == super::WINDOW_STYLE)
    );
    assert!(tree.visible(w.header(Section::Minions)));
    assert!(!tree.visible(w.header(Section::Spirits)));
    assert_eq!(w.bars(Section::Minions).len(), 2);
    let before = tree.rect(w.window).expect("placed").h;
    w.update(&mut tree, &view(&[10, 11], &[20]));
    assert!(tree.visible(w.header(Section::Spirits)));
    let after = tree.rect(w.window).expect("placed").h;
    assert!(after > before, "{after} > {before}");
    let head = w.header(Section::Minions);
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(head)),
        MinionNotify::Consumed
    );
    assert!(w.bars(Section::Minions).iter().all(|&b| !tree.visible(b)));
    w.update(&mut tree, &view(&[], &[20]));
    assert!(!tree.visible(w.header(Section::Minions)));
    let window = w.window;
    assert_eq!(
        w.notify(&mut tree, Notify::CloseClicked(window)),
        MinionNotify::Closed
    );
    w.close(&mut tree);
    assert_eq!(tree.rect(window), None);
}
