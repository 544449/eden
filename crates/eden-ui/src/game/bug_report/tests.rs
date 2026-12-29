use super::mark::{Mark, fit, frame_pixel, mark_from_drag, mark_rect};
use super::*;
use crate::game::{Control, FrameEvent, test_support};

/// A grabbed frame of `extent`, one grey.
fn frame(extent: [u32; 2]) -> Vec<u8> {
    let bytes = extent[0].saturating_mul(extent[1]).saturating_mul(4);
    vec![128; usize::try_from(bytes).expect("small")]
}

/// On the login screen the window offers no Mark the spot, and Save as in the
/// world. Catches a mark button with no map to read under it.
#[test]
fn the_login_s_window_has_nothing_to_mark() {
    let mut tree = test_support::tree([1280, 720]);
    let mut res = test_support::resources();
    let pixels = frame([64, 36]);
    let w = BugReportWindow::open(
        &mut tree,
        &mut res,
        BugPlace::Login,
        Some((&pixels, [64, 36])),
    );
    assert!(w.mark_button.is_none());
    let save = w.save.expect("Save");
    assert_eq!(w.notify(Notify::Activated(save)), Some(BugAction::Save));
}

/// Save hands the host the note as typed; once saved, Save, Cancel and
/// Mark the spot are gone and Open folder, Copy path and Close answer.
/// Catches a Save without the note, or a saved window still offering Save.
#[test]
fn save_carries_the_note_and_saved_offers_the_folder() {
    let mut tree = test_support::tree([1280, 720]);
    let mut res = test_support::resources();
    let pixels = frame([64, 36]);
    let mut w = BugReportWindow::open(
        &mut tree,
        &mut res,
        BugPlace::World,
        Some((&pixels, [64, 36])),
    );
    assert_eq!(tree.key_focus(), Some(w.note), "the note takes the focus");
    let typed: Vec<u16> = "trees flicker near the gate".encode_utf16().collect();
    if let Some(e) = tree.control_mut::<EditBox>(w.note) {
        assert!(e.set_text(&typed));
    }
    let save = w.save.expect("Save");
    assert_eq!(w.notify(Notify::Activated(save)), Some(BugAction::Save));
    assert_eq!(w.note(&mut tree), "trees flicker near the gate");
    let cancel = w.cancel.expect("Cancel");
    assert_eq!(w.notify(Notify::Activated(cancel)), Some(BugAction::Closed));
    let mark = w.mark_button.expect("Mark the spot");
    assert_eq!(w.notify(Notify::Activated(mark)), Some(BugAction::Mark));
    // The opt-ins start off; a tick is read back, and its notify is the
    // window's (no action).
    assert_eq!(w.opt_ins(&mut tree), OptIns::default());
    if let Some(c) = tree.control_mut::<CheckBox>(w.opt_ins[0]) {
        c.set_checked(true);
    }
    assert_eq!(
        w.opt_ins(&mut tree),
        OptIns {
            log: true,
            settings: false
        }
    );
    assert!(w.owns(Notify::CheckedOn(w.opt_ins[0])));
    assert_eq!(w.notify(Notify::CheckedOn(w.opt_ins[0])), None);

    w.set_saved(&mut tree, "eden-bug-20261214_120000_000.zip");
    assert!(w.save.is_none() && w.cancel.is_none() && w.mark_button.is_none());
    assert!(!w.owns(Notify::Activated(save)), "Save is gone");
    let [open, copy, close] = w.saved.expect("the saved buttons");
    assert_eq!(
        w.notify(Notify::Activated(open)),
        Some(BugAction::OpenFolder)
    );
    assert_eq!(w.notify(Notify::Activated(copy)), Some(BugAction::CopyPath));
    assert_eq!(w.notify(Notify::Activated(close)), Some(BugAction::Closed));
    assert_eq!(
        w.notify(Notify::CloseClicked(w.window)),
        Some(BugAction::Closed)
    );
    w.close(&mut tree, &mut res);
}

/// A click is a point at the frame pixel under it, a drag the rectangle it
/// spans; marking hides the window and brings it back with the mark, a
/// cancel keeps the last mark. Catches a mark in screen units instead of frame
/// pixels, a drag read as a point, or a cancel that drops the mark.
#[test]
fn a_click_marks_a_point_and_a_drag_a_rectangle_in_frame_pixels() {
    // A 1280-unit-wide screen showing a 1920 x 1080 frame: 1.5 px a unit.
    let size = [1280.0, 720.0];
    let extent = [1920, 1080];
    assert_eq!(frame_pixel([100.0, 200.0], size, extent), [150, 300]);
    assert_eq!(
        frame_pixel([-5.0, 9000.0], size, extent),
        [0, 1079],
        "clamped"
    );
    assert_eq!(
        mark_from_drag([100.0, 200.0], [102.0, 201.0], size, extent),
        Mark::Point([153, 301]),
        "under the click slop: a point at the release"
    );
    assert_eq!(
        mark_from_drag([300.0, 400.0], [100.0, 200.0], size, extent),
        Mark::Rect([150, 300, 451, 601]),
        "either direction, the far edge excluded"
    );

    let mut tree = test_support::tree([1280, 720]);
    let mut res = test_support::resources();
    let pixels = frame([64, 36]);
    let mut w = BugReportWindow::open(
        &mut tree,
        &mut res,
        BugPlace::World,
        Some((&pixels, [64, 36])),
    );
    w.start_mark(&mut tree, &mut res, Arc::from(pixels.clone()));
    assert!(!tree.shown(w.window), "the window steps aside");
    let overlay = w.overlay.expect("the overlay");
    let scale = *tree.scale();
    if let Some(o) = tree.control_mut::<mark::MarkOverlay>(overlay) {
        let view = crate::game::FrameView::new(overlay, Rect::new(0.0, 0.0, 1280.0, 720.0), &scale);
        assert_eq!(o.event(&view, FrameEvent::Press([640.0, 360.0])), None);
        assert_eq!(
            o.event(&view, FrameEvent::Release { inside: true }),
            Some(Notify::Activated(overlay))
        );
    }
    assert_eq!(
        w.notify(Notify::Activated(overlay)),
        Some(BugAction::MarkDone)
    );
    assert_eq!(
        w.finish_mark(&mut tree, &mut res),
        Some(Mark::Point([32, 18]))
    );
    assert!(tree.shown(w.window), "the window comes back");
    assert_eq!(w.mark(), Some(Mark::Point([32, 18])));

    // Cancelled: the last mark stays.
    w.start_mark(&mut tree, &mut res, Arc::from(pixels));
    let overlay = w.overlay.expect("the overlay");
    let scale = *tree.scale();
    if let Some(o) = tree.control_mut::<mark::MarkOverlay>(overlay) {
        let view = crate::game::FrameView::new(overlay, Rect::new(0.0, 0.0, 1280.0, 720.0), &scale);
        let esc = crate::game::KeyEvent {
            key: crate::game::UiKey::Escape,
            pressed: true,
            mods: crate::game::Modifiers::default(),
            repeat: false,
        };
        assert!(matches!(
            o.key(&view, esc),
            crate::game::KeyOutcome::Consumed(Some(_))
        ));
    }
    assert_eq!(w.finish_mark(&mut tree, &mut res), None);
    assert_eq!(w.mark(), Some(Mark::Point([32, 18])));
    w.close(&mut tree, &mut res);
}

/// The preview fits the frame's aspect in its area and draws the mark
/// where it lies on the frame: a 1920 x 1080 frame in a 424 x 200 area
/// shows 355.6 x 200 from x 34.2, so pixel 960 lands at its middle.
/// Catches a stretched preview or a mark not scaled with it.
#[test]
fn the_preview_draws_the_mark_where_it_lies_at_its_scale() {
    let area = Rect::new(8.0, 40.0, 424.0, 200.0);
    let extent = [1920, 1080];
    let image = fit(area, extent);
    assert!((image.h - 200.0).abs() < 1e-3 && (image.w - 200.0 * 16.0 / 9.0).abs() < 1e-3);
    assert!((image.x - (8.0 + (424.0 - image.w) / 2.0)).abs() < 1e-3);
    let s = image.w / 1920.0;
    let r = mark_rect(image, extent, Mark::Rect([960, 540, 1440, 810]));
    assert!((r.x - (image.x + 960.0 * s)).abs() < 1e-3);
    assert!((r.y - (image.y + 540.0 * s)).abs() < 1e-3);
    assert!((r.w - 480.0 * s).abs() < 1e-3 && (r.h - 270.0 * s).abs() < 1e-3);
    let p = mark_rect(image, extent, Mark::Point([0, 0]));
    assert!((p.x - (image.x + 0.5 * s)).abs() < 1e-3 && p.w == 0.0);
    assert_eq!(
        shrink(&frame([1920, 1080]), [1920, 1080], 640).1,
        [640, 360]
    );
}

/// On a screen too short for the whole window the upper rows scroll and the
/// window fits, its Save and Cancel inside the screen; on a tall one the
/// window keeps its whole height. Catches the buttons pushed off a short
/// screen.
#[test]
fn a_short_screen_keeps_the_buttons_in_reach() {
    let mut res = test_support::resources();
    let pixels = frame([64, 36]);
    let mut tall = test_support::tree([1280, 1024]);
    let w = BugReportWindow::open(
        &mut tall,
        &mut res,
        BugPlace::World,
        Some((&pixels, [64, 36])),
    );
    let full = tall.rect(w.window).expect("the window").h;
    let mut short = test_support::tree([1280, 400]);
    let w = BugReportWindow::open(
        &mut short,
        &mut res,
        BugPlace::World,
        Some((&pixels, [64, 36])),
    );
    let screen = short.rect(short.root()).expect("the screen");
    let win = short.rect(w.window).expect("the window");
    assert!(win.h < full, "{} < {full}", win.h);
    assert!(win.y + win.h <= screen.h + 0.5, "{win:?} in {screen:?}");
    for id in [w.save, w.cancel].into_iter().flatten() {
        let b = short.rect(id).expect("a button");
        assert!(win.y + b.y + b.h <= screen.h + 0.5, "{b:?} under {win:?}");
    }
}

/// Cut rows go down to a gap above the buttons; once there is a status they
/// end a gap above it, and a view scrolled to its end stays where it is.
/// Fails when the status line's room is kept free from the start, or the view
/// is not shortened for it.
#[test]
fn cut_rows_reach_the_buttons_until_there_is_a_status() {
    let mut res = test_support::resources();
    let mut t = test_support::tree([1280, 400]);
    let mut w = BugReportWindow::open(&mut t, &mut res, BugPlace::World, None);
    let view = t
        .children(w.window)
        .to_vec()
        .into_iter()
        .find(|&c| t.control_mut::<ScrollView>(c).is_some())
        .expect("the scrolled part");
    let end = |t: &Tree| t.rect(view).expect("its rect").bottom();
    let save = t.rect(w.save.expect("Save")).expect("its rect");
    assert!(
        (save.y - end(&t) - GAP).abs() < 0.01,
        "{save:?} {}",
        end(&t)
    );
    let v = t.control_mut::<ScrollView>(view).expect("the view");
    v.set_pos(10_000);
    let pos = v.pos();
    assert!(pos > 0);

    w.set_failed(&mut t, "why");
    assert!((w.status_y - end(&t) - GAP).abs() < 0.01, "{}", end(&t));
    let v = t.control_mut::<ScrollView>(view).expect("the view");
    assert_eq!(v.pos(), pos, "nothing moved");
    v.set_pos(10_000);
    assert!(v.pos() > pos, "the last rows are one scroll further");
}
