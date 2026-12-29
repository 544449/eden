use super::*;
use crate::game::{ScaleInputs, UiScale, UiScaleLevel};

const WORDS: Words<'static> = Words {
    title: "Packet Logger",
    checks: [
        "Enable Packet Logging",
        "Log Packet Content",
        "Auto ignore incoming packets",
        "Log NPC Dialogs",
    ],
    lists: ["Ignored Packets", "Blocked Packets", "Blocked CtoS"],
    buttons: ["Select All", "Deselect All"],
    log: ["Filter", "Pause", "Clear", "Copy"],
};

fn open(level: UiScaleLevel) -> (Tree, PacketLoggerWindow) {
    let mut t = crate::game::test_support::tree([1280, 800]);
    t.set_scale(UiScale::new(
        ScaleInputs::desktop(level),
        &crate::game::test_support::heights(),
        [1280, 800],
    ));
    let off = |_: List, _: u16| false;
    let state = LoggerState {
        switches: [false; 4],
        paused: false,
        counts: [500, 500, 100],
        on: &off,
    };
    let w = PacketLoggerWindow::open(&mut t, WORDS, &state);
    (t, w)
}

fn rect(t: &Tree, id: FrameId) -> Rect {
    t.rect(id).expect("a frame")
}

/// Opened at every interface size on a 1280 × 800 screen it is on the
/// screen whole, its least size too; every control sits in its client
/// area, the Filter row's controls and the tab row's do not overlap, and
/// a list's boxes stay in its view's width.
/// Fails with the least width at twelve columns (from Large up), without the
/// wrap of the first three boxes (a box past the edge), or with the tabs not
/// narrowed (a tab over Select All).
#[test]
#[allow(clippy::many_single_char_names, reason = "test fixtures")]
fn it_fits_the_screen_at_every_interface_size() {
    for level in UiScaleLevel::ALL {
        let (t, w) = open(level);
        let r = rect(&t, w.window);
        let [sw, sh] = t.scale().screen;
        assert!(
            r.x >= -1e-3 && r.y >= -1e-3 && r.right() <= sw + 1e-3 && r.bottom() <= sh + 1e-3,
            "{level:?}: {r:?} on {sw} x {sh}"
        );
        let min = t.resize_min(w.window);
        assert!(
            min[0] <= sw + 1e-3 && min[1] <= sh + 1e-3,
            "{level:?}: {min:?}"
        );
        let c = crate::game::toolbox::client(&t, w.window, WINDOW_STYLE).expect("client");
        let inside = |id: FrameId| {
            let f = rect(&t, id);
            assert!(
                f.x >= c.x - 1e-3
                    && f.y >= c.y - 1e-3
                    && f.right() <= c.right() + 1e-3
                    && f.bottom() <= c.bottom() + 1e-3,
                "{level:?}: {f:?} out of {c:?}"
            );
            f
        };
        for &id in &w.checks {
            inside(id);
        }
        let row = [w.filter_label, w.filter, w.pause, w.clear, w.copy].map(inside);
        let tabs_row = [w.tabs[0], w.tabs[1], w.tabs[2], w.buttons[0], w.buttons[1]].map(inside);
        for pair in row.windows(2).chain(tabs_row.windows(2)) {
            assert!(pair[0].right() <= pair[1].x + 1e-3, "{level:?}: {pair:?}");
        }
        let log = inside(w.log);
        assert!(
            log.h >= LINE_H * Unit::from(MIN_LOG_LINES) - 1e-3,
            "{level:?}: {log:?}"
        );
        assert!(log.bottom() <= tabs_row[0].y + 1e-3, "{level:?}");
        for frames in &w.lists {
            let view = inside(frames.view);
            assert!(view.y >= tabs_row[0].bottom() - 1e-3, "{level:?}");
            for &b in &frames.boxes {
                assert!(rect(&t, b).right() <= view.w + 1e-3, "{level:?}");
            }
        }
    }
}

/// At its opening size on the Normal interface it keeps GWToolbox's
/// twelve boxes to a row and the three boxes on one line; narrowed by the
/// grip to its least width, a row holds fewer and the third box wraps.
/// Fails without `relayout` after the drag.
#[test]
fn a_narrower_window_holds_fewer_columns() {
    let (mut t, w) = open(UiScaleLevel::Normal);
    let boxes = &w.lists[0].boxes;
    let [b11, b12] = [boxes[11], boxes[12]].map(|b| rect(&t, b));
    assert!(b12.y > b11.y && (b11.x - COLUMN_W * 11.0).abs() < 1e-3);
    let [first, _, third, _] = w.checks.map(|id| rect(&t, id));
    assert!((third.y - first.y).abs() < 1e-3);
    let before = rect(&t, w.window);
    crate::game::toolbox::drag_grip(&mut t, w.window, [-(before.w), 0.0]);
    w.relayout(&mut t);
    let after = rect(&t, w.window);
    assert!(after.w < before.w, "{after:?}");
    let b11 = rect(&t, w.lists[0].boxes[11]);
    assert!(b11.y > 0.0, "{b11:?}");
    let [first, _, third, _] = w.checks.map(|id| rect(&t, id));
    assert!(third.y > first.y);
}
