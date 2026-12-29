#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "test fixtures; the sizes are whole units"
)]

use super::*;
use crate::game::GameInput;
use crate::game::test_support::unit_tree as tree;

fn view(lit: [bool; 3]) -> MainView {
    let labels = [
        EdenText::BuildsTitle,
        EdenText::TravelTitle,
        EdenText::CompletionTitle,
    ];
    MainView {
        buttons: labels
            .into_iter()
            .zip(lit)
            .map(|(label, lit)| MainButtonView { label, lit })
            .collect(),
        icons: true,
        centre: false,
        dragging: true,
    }
}

fn pointer(t: &mut Tree, at: [f32; 2], pressed: Option<bool>) -> Vec<Notify> {
    match pressed {
        Some(pressed) => t.input(GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed,
        }),
        None => t.input(GameInput::PointerMoved(at)),
    }
}

fn click(t: &mut Tree, at: [f32; 2]) -> Vec<Notify> {
    let mut out = t.input(GameInput::PointerMoved(at));
    out.extend(crate::game::test_support::click(t, at));
    out
}

/// The window is a client dialog at the
/// place and size; one `ROW_HEIGHT` row per entry stacked top first with
/// nothing between, across the client width; a click on a row reports its
/// index. Catches rows not stacked, a frame not at the place, or a click
/// reported for the wrong row.
#[test]
fn the_rows_stack_in_the_menus_content_and_a_click_names_its_row() {
    let mut t = tree();
    let w = MainWindow::open(&mut t, DEFAULT_PLACE, &view([false; 3]));
    let [left, top, right, _] = client_border(STYLE);
    let frame = Rect::new(60.0, 60.0, 240.0, 300.0);
    assert_eq!(t.rect(w.window), Some(frame));
    assert_eq!(t.find_child_by_name(t.root(), FRAME_NAME), Some(w.window));
    let rects: Vec<Rect> = w
        .buttons()
        .iter()
        .map(|&b| t.abs_rect(b).unwrap())
        .collect();
    assert_eq!(rects.len(), 3);
    for (r, i) in rects.iter().zip([0.0_f32, 1.0, 2.0]) {
        let want = Rect::new(
            frame.x + left,
            frame.y + top + i * ROW_HEIGHT,
            frame.w - left - right,
            ROW_HEIGHT,
        );
        assert_eq!(*r, want, "row {i}");
    }
    let mid = |r: Rect| [r.x + r.w / 2.0, r.y + r.h / 2.0];
    let got: Vec<MainNotify> = click(&mut t, mid(rects[1]))
        .into_iter()
        .map(|n| w.notify(n))
        .filter(|n| !matches!(n, MainNotify::Pass(_)))
        .collect();
    assert_eq!(got, [MainNotify::Press(1)]);
}

/// A lit row keeps its frames (only the lit state changes) while a new
/// list rebuilds them; the frame keeps its size (the player
/// sizes it). Catches a lit change that rebuilds the rows, or a frame resized
/// by its rows.
#[test]
fn lit_changes_keep_the_rows_and_a_new_list_resizes_the_menu() {
    let mut t = tree();
    let mut w = MainWindow::open(&mut t, DEFAULT_PLACE, &view([false; 3]));
    let before = w.buttons().to_vec();
    w.update(&mut t, &view([false, true, false]));
    assert_eq!(w.buttons(), before.as_slice());
    assert!(w.view().buttons[1].lit);
    let mut fewer = view([false; 3]);
    fewer.buttons.pop();
    w.update(&mut t, &fewer);
    assert_eq!(w.buttons().len(), 2);
    assert_eq!(t.rect(w.window).map(|r| r.h), Some(300.0));
}

/// The Start menu's rules: a row's press that slides ≥ 4
/// units drags its icon out — its release is a drop at the pointer, not a
/// press of the row; the placed button reports a click, and a press on it
/// that slides ≥ 8 units is a move whose release is a drop, not a click
/// (the host removes a button dropped back on the menu). Catches a drag that
/// also presses the row, a button that toggles when moved, or a drop that is
/// not reported.
#[test]
fn a_row_drags_out_and_its_button_clicks_moves_and_drops() {
    let mut t = tree();
    let w = MainWindow::open(&mut t, DEFAULT_PLACE, &view([false; 3]));
    let row = t.abs_rect(w.buttons()[1]).unwrap();
    let from = [row.x + 30.0, row.y + 12.0];
    let out = [from[0] + 300.0, from[1] + 40.0];
    let mut notifies = pointer(&mut t, from, None);
    notifies.extend(pointer(&mut t, from, Some(true)));
    notifies.extend(pointer(&mut t, out, None));
    assert_eq!(w.dragging(&mut t), Some((1, out)));
    notifies.extend(pointer(&mut t, out, Some(false)));
    assert!(
        notifies
            .iter()
            .all(|&n| matches!(w.notify(n), MainNotify::Pass(_))),
        "a drag out presses no row: {notifies:?}"
    );
    assert_eq!(w.take_dropped(&mut t), Some((1, out)));
    assert_eq!(w.take_dropped(&mut t), None, "taken once");
    // The placed button: a click, then a move.
    let at = [out[0] - PLACED_SIZE[0] / 2.0, out[1] - PLACED_SIZE[1] / 2.0];
    let icon = place_icon(&mut t, EdenText::TravelTitle, false, at);
    let clicks = click(&mut t, out);
    assert_eq!(clicks, [Notify::Activated(icon)]);
    let taken = |t: &mut Tree| {
        let c = t.control_mut::<MainIcon>(icon).unwrap();
        (c.take_clicked(), c.take_dropped())
    };
    assert_eq!(taken(&mut t), (true, None));
    let back = [row.x + 10.0, row.y + 5.0];
    pointer(&mut t, out, None);
    pointer(&mut t, out, Some(true));
    pointer(&mut t, back, None);
    let drop = pointer(&mut t, back, Some(false));
    assert_eq!(drop, [Notify::Activated(icon)]);
    assert_eq!(taken(&mut t), (false, Some(back)), "a move is not a click");
    assert!(
        t.abs_rect(w.window).unwrap().hit(back),
        "dropped on the menu"
    );
}

/// A dragged button snaps to a screen edge, to
/// touch or line up with a button beside it, not to one far off on the other
/// axis, and with Shift to the grid, all within one step (the button's side
/// over the divisions: 12 at the default 2, 6 at 4); it stays on the screen.
/// Catches an edge missed, the wrong side picked, a far button's edge taken, a
/// grid off its origin, the step not following the divisions.
#[test]
fn a_dragged_button_snaps_to_edges_buttons_and_the_grid() {
    let screen = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let [w, h] = PLACED_SIZE;
    let at = |x: Unit, y: Unit| Rect::new(x, y, w, h);
    let half = snap_step(2);
    assert_eq!([half, snap_step(3), snap_step(4)], [12.0, 8.0, 6.0]);
    // The screen's left and bottom edges.
    let r = snap_rect(at(5.0, 800.0 - h - 6.0), screen, &[], false, half);
    assert_eq!([r.x, r.y], [0.0, 800.0 - h]);
    // A quarter step: 6, so 8 away is too far.
    let r = snap_rect(at(8.0, 300.0), screen, &[], false, snap_step(4));
    assert_eq!([r.x, r.y], [8.0, 300.0]);
    // Nothing near: unchanged.
    let r = snap_rect(at(300.0, 300.0), screen, &[], false, half);
    assert_eq!([r.x, r.y], [300.0, 300.0]);
    // Beside a button: touching its right side, its top lined up.
    let other = at(400.0, 300.0);
    let r = snap_rect(at(400.0 + w + 5.0, 303.0), screen, &[other], false, half);
    assert_eq!([r.x, r.y], [400.0 + w, 300.0]);
    // The same x far below it: no snap to its side.
    let r = snap_rect(at(400.0 + w + 5.0, 500.0), screen, &[other], false, half);
    assert_eq!([r.x, r.y], [400.0 + w + 5.0, 500.0]);
    // Shift: the grid from the screen's corner, kept on the screen.
    let r = snap_rect(at(37.0, 25.0), screen, &[other], true, half);
    assert_eq!([r.x, r.y], [36.0, 24.0]);
    let r = snap_rect(at(1279.0, -9.0), screen, &[], true, half);
    assert_eq!([r.x, r.y], [1280.0 - w, 0.0]);
}

/// [`view`] with twelve buttons.
fn many_view() -> MainView {
    let labels = [
        EdenText::BuildsTitle,
        EdenText::TravelTitle,
        EdenText::CompletionTitle,
    ];
    let mut many = view([false; 3]);
    many.buttons = labels
        .iter()
        .cycle()
        .take(12)
        .map(|&label| MainButtonView { label, lit: false })
        .collect();
    many
}

/// the window's least height is one column's rows at what the screen allows,
/// not every row in one column, so its grip makes it shorter; then the rows
/// take more columns and the window grows wide enough for them, every row
/// inside it. Fails when the least height is every row.
#[test]
fn the_main_window_shrinks_in_height_and_takes_columns() {
    let mut t = tree();
    let many = many_view();
    let mut w = MainWindow::open(&mut t, DEFAULT_PLACE, &many);
    let tall = t.rect(w.window).unwrap();
    let [left, top, right, bottom] = client_border(STYLE);
    assert!(t.resize_min(w.window)[1] < top + 12.0 * ROW_HEIGHT + bottom);
    let short = Rect {
        h: top + 4.0 * ROW_HEIGHT + bottom,
        ..tall
    };
    t.set_window_rect(w.window, short);
    w.update(&mut t, &many);
    let now = t.rect(w.window).unwrap();
    assert_eq!(now.h, short.h, "{now:?}");
    assert!(
        now.w >= left + 3.0 * MIN_CLIENT[0] + right,
        "three columns: {now:?}"
    );
    for &b in w.buttons() {
        let r = t.rect(b).unwrap();
        assert!(
            r.x + r.w <= now.w - right + 0.01 && r.y + r.h <= now.h - bottom + 0.01,
            "{r:?} in {now:?}"
        );
    }
}

///A window wider than the
/// screen (a size kept from a smaller interface size) takes only the
/// columns the screen holds and stays on it, every row inside. Fails when the
/// client is not capped at the screen's width.
#[test]
fn a_main_window_wider_than_the_screen_fits_it() {
    let mut t = tree();
    let many = many_view();
    let mut w = MainWindow::open(&mut t, DEFAULT_PLACE, &many);
    let screen = t.scale().screen;
    let r = t.rect(w.window).unwrap();
    t.set_window_rect(
        w.window,
        Rect {
            x: 0.0,
            w: screen[0] + 400.0,
            ..r
        },
    );
    w.update(&mut t, &many);
    let now = t.rect(w.window).unwrap();
    assert!(
        now.x >= -0.01 && now.right() <= screen[0] + 0.01,
        "{now:?} on {screen:?}"
    );
    for &b in w.buttons() {
        let b = t.rect(b).unwrap();
        assert!(b.x + b.w <= now.w + 0.01, "{b:?} in {now:?}");
    }
}

/// A new button's place covers no open window or
/// other button: the free `desired` stays, a covered one moves to the
/// nearest free spot, on the screen. Fails when `free_spot` returns `desired`.
#[test]
fn a_new_breakout_button_stands_clear_of_open_windows() {
    let screen = Rect::new(0.0, 0.0, 800.0, 600.0);
    let window = Rect::new(100.0, 100.0, 400.0, 300.0);
    let free = free_spot([600.0, 80.0], screen, &[window]);
    assert_eq!(free, [600.0, 80.0]);
    let [w, h] = PLACED_SIZE;
    let other = Rect::new(500.0, 80.0, w, h);
    let at = free_spot([300.0, 200.0], screen, &[window, other]);
    let r = Rect::new(at[0], at[1], w, h);
    for t in [window, other] {
        assert!(
            r.x >= t.right() || t.x >= r.right() || r.y >= t.bottom() || t.y >= r.bottom(),
            "{r:?} over {t:?}"
        );
    }
    assert!(
        r.x >= 0.0 && r.right() <= 800.0 && r.y >= 0.0 && r.bottom() <= 600.0,
        "{r:?}"
    );
}
