//! The tree's placement tests: saving, restoring and resetting a window's place.

use super::*;

#[test]
fn anchored_default_stays_on_screen_at_every_scale_and_on_reset() {
    use crate::game::layout::frame_flags::{RIGHT, TOP};
    let mut t = tree();
    // 20 units from the right edge of 1600, 30 from the top.
    let w = window(&mut t, Rect::new(1180.0, 30.0, 400.0, 280.0));
    t.set_default_anchor(w, RIGHT | TOP);
    assert_eq!(t.rect(w), Some(Rect::new(1180.0, 30.0, 400.0, 280.0)));
    // Level 4 on 1600 × 900: the screen is 1600 / (26/12) units wide.
    t.set_scale(scale(UiScaleLevel::Level4, [1600, 900]));
    let sw = t.scale().screen[0];
    let r = t.rect(w).unwrap_or_default();
    assert!(
        (r.right() - (sw - 20.0)).abs() < 1e-3 && r.y == 30.0,
        "{r:?} on {sw}"
    );
    // A caption drag saves a row, and the row wins over the default ...
    let k = t.scale().px_per_unit; // input is in device pixels
    down(&mut t, [(r.x + 100.0) * k, 40.0 * k]);
    mv(&mut t, [(r.x + 50.0) * k, 60.0 * k]);
    up(&mut t, [(r.x + 50.0) * k, 60.0 * k]);
    assert_ne!(t.rect(w), Some(r));
    // ... until a reset, which re-resolves the anchored default on this screen.
    assert!(t.reset_window(KEY));
    let back = t.rect(w).unwrap_or_default();
    assert!(
        (back.right() - (sw - 20.0)).abs() < 1e-3 && back.y == 30.0,
        "{back:?}"
    );
}

#[test]
fn plain_drag_keeps_the_saved_anchor() {
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    let h = |t: &Tree| t.placements().rows.get(&KEY).map(|r| r.h);
    // First save of a window at defaults derives the anchor: nearer the right edge.
    down(&mut t, [200.0, 110.0]);
    mv(&mut t, [1280.0, 110.0]);
    up(&mut t, [1280.0, 110.0]);
    assert_eq!(h(&t), Some(HAnchor::Right));
    // Dragged beside the left edge: a plain drop keeps Right.
    down(&mut t, [1280.0, 110.0]);
    mv(&mut t, [110.0, 110.0]);
    up(&mut t, [110.0, 110.0]);
    assert_eq!(t.rect(w).map(|r| r.x), Some(10.0));
    let row = t.placements().rows.get(&KEY).copied();
    assert_eq!(
        row.map(|r| (r.h, r.edges[0], r.edges[2])),
        Some((HAnchor::Right, 1590, 1190))
    );
    // A resize keeps it too.
    down(&mut t, [408.0, 250.0]);
    mv(&mut t, [458.0, 250.0]);
    up(&mut t, [458.0, 250.0]);
    assert_eq!(h(&t), Some(HAnchor::Right));
    // After a reset the window is at defaults again, and the next save derives.
    t.reset_window(KEY);
    down(&mut t, [200.0, 110.0]);
    mv(&mut t, [150.0, 110.0]);
    up(&mut t, [150.0, 110.0]);
    assert_eq!(h(&t), Some(HAnchor::Left));
}

/// A row written at another screen size that would open the window off the
/// screen (here left of it and below it, 1600 x 900) opens it in view; the
/// saved row is left as it is. A saved row taller than the screen (written at a
/// larger one) opens cut to the screen and in view; the row is kept. Fails
/// without the clamp or the cut in `place_window`.
#[test]
fn a_row_larger_than_the_screen_is_cut_to_it() {
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    let text = "eden-ui-layout 1
w e000 0d 216 42 1084 997
";
    let file = LayoutFile::decode(text).unwrap_or_default();
    t.apply_placements(&file);
    assert_eq!(t.rect(w), Some(Rect::new(216.0, 0.0, 868.0, 900.0)));
    assert_eq!(
        t.placements().rows.get(&KEY).map(|r| r.edges),
        Some([216, 42, 1084, 997])
    );
}

#[test]
fn restore_keeps_the_window_in_view_and_reset_restores_the_default() {
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    let text = "eden-ui-layout 1\nw e000 0d -900 1200 -500 1480\n";
    let file = LayoutFile::decode(text).unwrap_or_default();
    t.apply_placements(&file);
    assert_eq!(
        t.rect(w),
        Some(Rect::new(0.0, 620.0, 400.0, 280.0)),
        "moved into view"
    );
    assert_eq!(
        t.placements().rows.get(&KEY).map(|r| r.edges),
        Some([-900, 1200, -500, 1480]),
        "the row is kept"
    );
    assert!(t.reset_window(KEY));
    assert_eq!(t.rect(w), Some(Rect::new(100.0, 100.0, 400.0, 280.0)));
    assert!(!t.reset_window(KEY), "unchanged: no broadcast");
    assert!(
        !t.reset_window(WindowKey(1)),
        "absent row is already default"
    );
}

/// A hidden window's row keeps the bit; a row saved hidden (a party window
/// saved closed) places a window without hiding it: the row is its
/// position only. Fails when the placement hides the frame from the row's bit.
#[test]
fn hidden_window_is_saved_hidden_and_a_hidden_row_does_not_hide() {
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    t.set_visible(w, false);
    assert_eq!(
        t.placements().rows.get(&KEY).map(|r| r.visible),
        Some(false)
    );
    let mut t2 = tree();
    let w2 = window(&mut t2, Rect::new(100.0, 100.0, 400.0, 280.0));
    t2.apply_placements(t.placements());
    assert!(t2.visible(w2), "a saved-closed row places, never hides");
    let mut t3 = tree();
    t3.apply_placements(t.placements());
    let w3 = window(&mut t3, Rect::new(100.0, 100.0, 400.0, 280.0));
    assert!(t3.visible(w3), "opened after the rows: shown");
    assert!(t2.reset_window(KEY));
    assert!(t2.visible(w2));
}

/// The mobile interface's places win over a saved row of a HUD piece and of
/// a window, a window without one stands at its default, nothing is written
/// to the rows (a drop, a customized piece), and the dropped window keeps
/// its place through a re-scale. Without it the same rows place both.
///
/// Fails when `save_placement` lacks the `mobile` return (rows) or `place_hud`
/// reads the row first (the piece).
#[test]
fn mobile_places_neither_read_nor_write_the_rows() {
    use crate::game::layout::{frame_flags as f, hud, to_placement};
    const OTHER: WindowKey = WindowKey(0xE001);
    let saved = Rect::new(700.0, 400.0, 300.0, 200.0);
    let at = Rect::new(40.0, 50.0, 300.0, 200.0);
    for mobile in [false, true] {
        let mut t = tree();
        let w = window(&mut t, Rect::new(100.0, 100.0, 300.0, 200.0));
        let root = t.root();
        let piece = t.add_anchored(
            root,
            FrameSpec::new(Rect::new(10.0, 10.0, 60.0, 20.0), probe(2)),
            f::LEFT | f::TOP,
        );
        t.set_hud_key_outset(piece, hud::COMPASS, [1.0, 2.0, 3.0, 4.0]);
        let mut file = LayoutFile::default();
        for key in [KEY, hud::COMPASS, OTHER] {
            file.rows
                .insert(key, to_placement(saved, [1600.0, 900.0], false));
        }
        t.apply_placements(&file);
        if !mobile {
            assert_eq!(t.rect(w), Some(saved));
            assert!(!t.is_mobile());
            continue;
        }
        t.set_mobile_places(&[(hud::COMPASS, at)]);
        assert!(t.is_mobile());
        assert_eq!(t.rect(piece), Some(Rect::new(39.0, 48.0, 304.0, 206.0)));
        assert_eq!(
            t.rect(w),
            Some(Rect::new(100.0, 100.0, 300.0, 200.0)),
            "its default"
        );
        let moved = Rect::new(200.0, 150.0, 300.0, 200.0);
        t.set_window_rect(w, moved);
        let position = t.position(piece).expect("anchored");
        t.save_hud_position(piece, position, false);
        assert_eq!(*t.placements(), file, "no row written");
        let same = *t.scale();
        t.set_scale(same);
        assert_eq!(t.rect(w), Some(moved), "stays where it was dropped");
    }
}

/// A frame that only moves is not laid out again, the same place twice does
/// nothing, and one the layout places is still put back by it.
///
/// Fails when `move_rect` calls `set_rect` (a pass is counted) or lacks
/// `placed_by_layout` (the anchored and the code-laid frame stay where they
/// were moved).
#[test]
fn a_move_lays_nothing_out_but_what_the_layout_places() {
    use crate::game::layout_engine::{LayoutH as H, LayoutV as V};
    let mut t = tree();
    let free = t.add(
        ROOT,
        FrameSpec::new(Rect::new(10.0, 10.0, 80.0, 20.0), probe(1)),
    );
    let child = t.add(
        free,
        FrameSpec::new(Rect::new(2.0, 3.0, 5.0, 5.0), probe(1)),
    );
    t.settle_layout();
    let passes = t.layout_passes();
    let to = Rect::new(40.0, 50.0, 80.0, 20.0);
    for _ in 0..2 {
        t.move_rect(free, to);
        t.settle_layout();
        assert_eq!(t.layout_passes(), passes);
    }
    assert_eq!(t.rect(free), Some(to));
    assert_eq!(t.abs_rect(child), Some(Rect::new(42.0, 53.0, 5.0, 5.0)));
    t.move_rect(free, Rect::new(40.0, 50.0, 90.0, 20.0));
    t.settle_layout();
    assert_eq!(t.layout_passes(), passes + 1, "another size is laid out");

    let anchored = t.add_anchored(
        ROOT,
        FrameSpec::new(Rect::new(10.0, 10.0, 30.0, 30.0), probe(1)),
        crate::game::layout::frame_flags::LEFT | crate::game::layout::frame_flags::TOP,
    );
    let row = t.add(
        free,
        FrameSpec::new(Rect::new(0.0, 0.0, 10.0, 10.0), probe(1)),
    );
    t.set_identity(row, Some(1), None);
    let mut l = ControlLayout::new();
    l.row(H::Right, V::Bottom, true);
    l.child(1, H::Left, V::Top, true);
    l.end();
    assert!(t.set_code_layout(free, Some(l)).is_ok());
    t.settle_layout();
    for id in [anchored, row] {
        let laid = t.rect(id).expect("laid");
        t.move_rect(id, laid.translate([7.0, 9.0]));
        t.settle_layout();
        assert_eq!(t.rect(id), Some(laid), "the layout places it");
    }
}
