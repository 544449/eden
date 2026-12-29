#![allow(clippy::float_cmp)] // integer-valued units, compared exactly

use super::*;

/// Serial → preference-window id through the client's window-info table
/// (id `0x37` serial 68, `0x4b` 85, `0x4d` 16; id 74 LOCAL, id 97 the
/// character's), the two non-account windows skipped, a stretch anchor
/// skipped, the edges kept. Fails when the location filter is dropped.
#[test]
fn wire_windows_seed_account_rows_by_serial() {
    assert_eq!(account_window_of_serial(68), Some(WindowKey(0x37)));
    assert_eq!(account_window_of_serial(85), Some(WindowKey(0x4b)));
    assert_eq!(account_window_of_serial(16), Some(WindowKey(0x4d)));
    assert_eq!(account_window_of_serial(94), None, "id 97: the character's");
    assert_eq!(account_window_of_serial(66), None, "id 74: local");
    assert_eq!(account_window_of_serial(200), None);
    assert!(is_local_window(WindowKey(74)) && !is_local_window(WindowKey(97)));
    let file = layout_from_wire([
        (68, 0x0d, [100, -20, 400, 180]),
        (85, 0x14 | 0x10, [0; 4]),
        (94, 0x0c, [1, 2, 3, 4]),
    ]);
    assert_eq!(file.rows.len(), 1, "{:?}", file.rows);
    let row = file.rows[&WindowKey(0x37)];
    assert_eq!(
        (row.h, row.v, row.visible, row.at_default),
        (HAnchor::Left, VAnchor::Top, true, false)
    );
    assert_eq!(row.edges, [100, -20, 400, 180]);
    let back = wire_from_layout(&file, |_| true);
    assert_eq!(
        back.iter().map(|w| w.0).collect::<Vec<_>>(),
        [68],
        "the window's serial"
    );
}

// Non-square screens, in frame units.
const WIDE: [Unit; 2] = [1600.0, 900.0];
const NARROW: [Unit; 2] = [1200.0, 900.0];
const MIN: [Unit; 2] = [200.0, 150.0];

#[test]
fn nearer_right_edge_keeps_its_offset_on_a_narrower_screen() {
    let r = Rect::new(1600.0 - 20.0 - 300.0, 100.0, 300.0, 200.0);
    let p = to_placement(r, WIDE, false);
    assert_eq!((p.h, p.v), (HAnchor::Right, VAnchor::Top));
    let got = resolve(&p, NARROW, MIN);
    assert_eq!(got, Rect::new(1200.0 - 20.0 - 300.0, 100.0, 300.0, 200.0));
}

#[test]
fn off_screen_window_is_not_clamped_on_restore() {
    let r = Rect::new(1500.0, 700.0, 300.0, 250.0); // 200 past the right, 50 past the bottom
    let p = to_placement(r, WIDE, false);
    assert_eq!((p.h, p.v), (HAnchor::Right, VAnchor::Bottom));
    let got = resolve(&p, NARROW, MIN);
    assert_eq!(got, Rect::new(1100.0, 700.0, 300.0, 250.0));
    let short = resolve(&p, [1200.0, 600.0], MIN);
    assert_eq!(
        short.y, 400.0,
        "bottom offset kept, window still 50 past the bottom"
    );
}

#[test]
fn centred_window_on_an_odd_width_screen_stays_centred() {
    let screen = [1601.0, 901.0];
    let r = Rect::new(650.5, 350.5, 300.0, 200.0);
    let p = to_placement(r, screen, false);
    assert_eq!((p.h, p.v), (HAnchor::Centre, VAnchor::Centre));
    assert_eq!(p.edges, [150, 100, 150, 100]);
    assert_eq!(resolve(&p, screen, MIN), r);
    let got = resolve(&p, [1201.0, 701.0], MIN);
    assert_eq!(got, Rect::new(450.5, 250.5, 300.0, 200.0));
}

#[test]
fn below_minimum_size_grows_from_left_and_bottom() {
    let p = WindowPlacement {
        h: HAnchor::Left,
        v: VAnchor::Top,
        visible: true,
        pinned: false,
        at_default: false,
        edges: [100, 100, 150, 140], // 50 × 40, under 200 × 150
    };
    let got = resolve(&p, WIDE, MIN);
    assert_eq!(got, Rect::new(100.0, 140.0 - 150.0, 200.0, 150.0));
}

#[test]
fn inverted_span_collapses_then_takes_the_minimum() {
    let p = WindowPlacement {
        edges: [300, 100, 200, 400],
        ..to_placement(Rect::new(0.0, 0.0, 10.0, 10.0), WIDE, true)
    };
    assert_eq!((p.h, p.v), (HAnchor::Left, VAnchor::Top));
    let got = resolve(&p, WIDE, [0.0, 0.0]);
    assert_eq!((got.x, got.w), (200.0, 0.0));
}

#[test]
fn anchor_rule_is_the_clients() {
    // Exact tie between the two edges → left / bottom.
    assert_eq!(
        save_anchor([100.0, 100.0], [1400.0, 700.0], WIDE, true),
        (HAnchor::Left, VAnchor::Bottom)
    );
    // x = 100, w = 400 on 1600: near 100, far 1100, centre |300 − 800| = 500 → Left.
    assert_eq!(
        save_anchor([100.0, 350.0], [400.0, 200.0], WIDE, false).0,
        HAnchor::Left
    );
    // x = 550, w = 300: near 550, far 750, centre |700 − 800| = 100 → Centre.
    assert_eq!(
        save_anchor([550.0, 350.0], [300.0, 200.0], WIDE, false).0,
        HAnchor::Centre
    );
    // force_edge never picks the centre.
    assert_eq!(
        save_anchor([650.0, 350.0], [300.0, 200.0], WIDE, true).0,
        HAnchor::Left
    );
    // Nearer the top in y-down → Top.
    assert_eq!(
        save_anchor([0.0, 10.0], [100.0, 100.0], WIDE, false).1,
        VAnchor::Top
    );
    // Edge distance equal to the centre distance: x = 400, w = 0 → near 400, centre 400.
    assert_eq!(
        save_anchor([400.0, 0.0], [0.0, 10.0], WIDE, false).0,
        HAnchor::Left
    );
}

#[test]
fn prefwindow_to_frame_position_bits() {
    // PW 0x04 → FP 0x02, 0x10 → 0x08, 0x08 → 0x10, 0x20 → 0x04.
    for (pw, fp) in [
        (0x04, 0x02),
        (0x10, 0x08),
        (0x08, 0x10),
        (0x20, 0x04),
        (0x02, 0x01),
        (0x40, 0x20),
    ] {
        let p = WindowPlacement::from_pref_flags(pw, [0; 4]).map(|p| p.frame_position_flags());
        assert_eq!(p, Some(fp), "PW {pw:#x}");
    }
    assert_eq!(WindowPlacement::from_pref_flags(0x04 | 0x10, [0; 4]), None);
    assert_eq!(WindowPlacement::from_pref_flags(0x80, [0; 4]), None);
}

#[test]
fn child_position_follows_its_parent() {
    use frame_flags::{BOTTOM, LEFT, RIGHT, TOP};
    let design = [400.0, 280.0];
    let r = Rect::new(20.0, 200.0, 100.0, 24.0);
    let at = |flags, size| FramePosition::from_rect(r, design, flags).resolve(size);
    // Stretch: both margins kept (20 left, 280 right).
    assert_eq!(
        at(LEFT | RIGHT | TOP, [500.0, 280.0]),
        Rect::new(20.0, 200.0, 200.0, 24.0)
    );
    // Right-anchored: the right margin (280) is kept.
    assert_eq!(
        at(RIGHT | TOP, [500.0, 280.0]),
        Rect::new(120.0, 200.0, 100.0, 24.0)
    );
    // Bottom-anchored: the bottom margin (56) is kept.
    assert_eq!(
        at(LEFT | BOTTOM, [400.0, 330.0]),
        Rect::new(20.0, 250.0, 100.0, 24.0)
    );
    // Vertical stretch: top 200 and bottom 56 kept.
    assert_eq!(
        at(LEFT | TOP | BOTTOM, [400.0, 330.0]),
        Rect::new(20.0, 200.0, 100.0, 74.0)
    );
    // Centred: the centre offsets (−130, +72) are kept.
    assert_eq!(at(0, [500.0, 330.0]), Rect::new(70.0, 225.0, 100.0, 24.0));
    // A stretch squeezed past zero collapses onto its far edge (x1 = max(a, W − c) = a).
    assert_eq!(
        at(LEFT | RIGHT | TOP, [100.0, 280.0]),
        Rect::new(20.0, 200.0, 0.0, 24.0)
    );
}

#[test]
fn child_position_round_trips_every_anchor() {
    use frame_flags::{BOTTOM, LEFT, RIGHT, TOP};
    let size = [401.0, 283.0];
    let r = Rect::new(17.5, 33.0, 120.0, 40.0);
    for fx in [0, LEFT, RIGHT, LEFT | RIGHT] {
        for fy in [0, TOP, BOTTOM, TOP | BOTTOM] {
            let got = FramePosition::from_rect(r, size, fx | fy).resolve(size);
            assert_eq!(got, r, "flags {:#x}", fx | fy);
        }
    }
}

#[test]
fn reset_row_keeps_visibility_and_default_flags() {
    let r = WindowPlacement::reset(true);
    assert_eq!(
        r.pref_flags(),
        pref_flags::VISIBLE | pref_flags::AT_DEFAULTS
    );
    assert_eq!(r.edges, [0; 4]);
    assert_eq!(
        WindowPlacement::reset(false).pref_flags(),
        pref_flags::AT_DEFAULTS
    );
}

#[test]
fn resize_mode_persists_and_old_files_load() {
    let mut f = LayoutFile::default();
    assert_eq!(f.resize_mode, ResizeMode::Client);
    f.resize_mode = ResizeMode::Edges;
    let text = f.encode();
    assert!(text.contains("\nresize edges\n"), "{text}");
    assert_eq!(
        LayoutFile::decode(&text).map(|g| g.resize_mode),
        Ok(ResizeMode::Edges)
    );
    // A file from before the resize mode has no resize line.
    let old = "eden-ui-layout 1\nw e000 0d 1 2 3 4\n";
    assert_eq!(
        LayoutFile::decode(old).map(|g| g.resize_mode),
        Ok(ResizeMode::Client)
    );
    let h = "eden-ui-layout 1\n";
    assert_eq!(
        LayoutFile::decode(&format!("{h}resize sideways\n")),
        Err(LayoutError::Malformed(2))
    );
    assert_eq!(
        LayoutFile::decode(&format!("{h}resize edges extra\n")),
        Err(LayoutError::Malformed(2))
    );
    assert_eq!(
        LayoutFile::decode(&format!("{h}resize edges\nresize client\n")),
        Err(LayoutError::Malformed(3)),
        "at most one"
    );
}

#[test]
fn file_round_trip() {
    let mut f = LayoutFile::default();
    f.rows.insert(
        WindowKey(0xE000),
        to_placement(Rect::new(1500.0, 700.0, 300.0, 250.0), WIDE, false),
    );
    f.rows
        .insert(WindowKey(0x42), WindowPlacement::reset(false));
    let text = f.encode();
    assert!(text.starts_with("eden-ui-layout 1\n"));
    assert_eq!(LayoutFile::decode(&text), Ok(f));
}

#[test]
fn decode_refuses_bad_input_and_keeps_off_screen_values() {
    assert_eq!(LayoutFile::decode(""), Ok(LayoutFile::default()));
    assert_eq!(
        LayoutFile::decode("eden-ui-layout 2\n"),
        Err(LayoutError::Malformed(1))
    );
    let h = "eden-ui-layout 1\n";
    assert_eq!(
        LayoutFile::decode(&format!("{h}w e000 0d 1 2 3\n")),
        Err(LayoutError::Malformed(2))
    );
    assert_eq!(
        LayoutFile::decode(&format!("{h}w e000 0d 1 2 3 4 5\n")),
        Err(LayoutError::Malformed(2))
    );
    assert_eq!(
        LayoutFile::decode(&format!("{h}x e000 0d 1 2 3 4\n")),
        Err(LayoutError::Malformed(2))
    );
    assert_eq!(
        LayoutFile::decode(&format!("{h}w 10000 0d 1 2 3 4\n")),
        Err(LayoutError::Malformed(2))
    );
    assert_eq!(
        LayoutFile::decode(&format!("{h}w e000 0d 1 2 3 99999999999\n")),
        Err(LayoutError::Malformed(2))
    );
    assert_eq!(
        LayoutFile::decode(&format!("{h}w e000 0d 1 2 3 98303\n")),
        Err(LayoutError::Range(2))
    );
    assert_eq!(
        LayoutFile::decode(&format!("{h}w e000 15 1 2 3 4\n")),
        Err(LayoutError::Range(2)),
        "left|right"
    );
    assert_eq!(
        LayoutFile::decode(&format!("{h}w e000 80 1 2 3 4\n")),
        Err(LayoutError::Range(2))
    );
    assert_eq!(
        LayoutFile::decode(&format!(
            "{h}w e000 0d 1 2 3 4\n\n# note\nw e000 0d 1 2 3 4\n"
        )),
        Err(LayoutError::Malformed(5)),
        "repeated key"
    );
    // Far off any screen, but within the bound: kept as written.
    let f = LayoutFile::decode(&format!("{h}w e000 0d -90000 -5 98302 7\n"))
        .map(|f| f.rows[&WindowKey(0xE000)].edges);
    assert_eq!(f, Ok([-90000, -5, 98302, 7]));
}
