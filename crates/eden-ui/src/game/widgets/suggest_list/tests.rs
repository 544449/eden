//! Where the list goes.

use super::{DESKTOP_PITCH, MAX_ROWS, height, place};
use crate::game::Rect;

const SCREEN: [f32; 2] = [1024.0, 768.0];

fn edit(y: f32) -> Rect {
    Rect::new(44.0, y, 454.0, 20.0)
}

/// Below with room: every row up to the cap, right under the edit.
#[test]
fn it_opens_down() {
    let p = place(edit(100.0), (3, true), DESKTOP_PITCH, SCREEN).expect("placed");
    assert!(!p.above);
    assert!((p.rect.y - 120.0).abs() < 0.01);
    assert!((p.rect.h - height(3, true, DESKTOP_PITCH)).abs() < 0.01);
    let p = place(edit(100.0), (100, false), DESKTOP_PITCH, SCREEN).expect("placed");
    assert!((p.rect.h - height(MAX_ROWS, false, DESKTOP_PITCH)).abs() < 0.01);
}

/// Little room below, much above: still below, with whole rows only.
#[test]
fn with_little_room_below_it_is_shorter() {
    let room = height(4, true, DESKTOP_PITCH) + 5.0;
    let y = SCREEN[1] - 20.0 - room;
    let p = place(edit(y), (100, true), DESKTOP_PITCH, SCREEN).expect("placed");
    assert!(!p.above);
    assert!((p.rect.h - height(4, true, DESKTOP_PITCH)).abs() < 0.01);
}

/// Not even one row below: above, its lower edge on the edit.
#[test]
fn with_no_room_below_it_opens_up() {
    let room = height(1, true, DESKTOP_PITCH) - 1.0;
    let y = SCREEN[1] - 20.0 - room;
    let p = place(edit(y), (100, true), DESKTOP_PITCH, SCREEN).expect("placed");
    assert!(p.above);
    assert!((p.rect.bottom() - y).abs() < 0.01);
    assert_eq!(
        place(edit(5.0), (1, true), DESKTOP_PITCH, [1024.0, 30.0]),
        None
    );
}
