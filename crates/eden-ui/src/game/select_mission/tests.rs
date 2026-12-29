#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;

fn tree() -> Tree {
    crate::game::test_support::tree([1280, 800])
}

fn view() -> SelectMissionView {
    SelectMissionView {
        missions: vec![
            MissionEntry {
                mission: 7,
                name: 0x100,
                desc: 0x101,
                picture: 0x5000,
            },
            MissionEntry {
                mission: 9,
                name: 0x102,
                desc: 0x103,
                picture: 0x5001,
            },
        ],
        options: vec![
            OptionEntry {
                value: 11,
                name: 0x200,
                desc: 0x201,
            },
            OptionEntry {
                value: 12,
                name: 0x202,
                desc: 0x203,
            },
        ],
    }
}

/// Enter left of Cancel at the bottom right, 100 wide; the panel 160 high above
/// them; the list above it with "random" and one 100-high row per mission.
///
/// Fails with Enter right of Cancel.
#[test]
fn the_parts_place_as_the_size_handler() {
    let mut t = tree();
    let w = SelectMissionWindow::open(&mut t, &view());
    let r = |id| t.rect(id).expect("placed");
    let (enter, cancel, list) = (r(w.enter), r(w.cancel), r(w.list));
    assert_eq!(cancel.x - enter.x, BUTTON_W);
    assert_eq!((enter.w, cancel.w), (BUTTON_W, BUTTON_W));
    assert_eq!(enter.y, cancel.y);
    assert_eq!(enter.y - (list.y + list.h), PANEL_H);
    assert_eq!(w.rows.len(), 3);
    let rows: Vec<Rect> = w.rows.iter().map(|row| r(row.back)).collect();
    assert_eq!((rows[1].y, rows[1].h), (ROW_H, ROW_H));
    let drop = r(w.options);
    assert!(drop.y > list.y + list.h && drop.y + drop.h < enter.y);
}

/// Each row's picture is a row-high square at its left (row 0 the "?"
/// file, the others their mission's), the texts right of it.
///
/// Fails when row 0 has the first mission's file.
#[test]
fn a_row_shows_its_picture_left_of_its_texts() {
    let mut t = tree();
    let w = SelectMissionWindow::open(&mut t, &view());
    let files: Vec<u32> = w
        .rows
        .iter()
        .map(|row| {
            t.control_mut::<MissionPicture>(row.picture)
                .expect("picture")
                .file
        })
        .collect();
    assert_eq!(files, [RANDOM_PICTURE, 0x5000, 0x5001]);
    let r = |id| t.rect(id).expect("placed");
    let row = &w.rows[1];
    let (back, picture, name, desc) = (r(row.back), r(row.picture), r(row.name), r(row.desc));
    // In the row's own space.
    assert_eq!(
        (picture.x, picture.y, picture.w, picture.h),
        (0.0, 0.0, back.h, back.h)
    );
    assert!(name.x > picture.x + picture.w);
    assert_eq!(desc.x, name.x);
}

/// Measured, each button is at least 100 wide and Enter still sits just
/// left of Cancel; the drop list starts right of the measured label.
///
/// Fails, when Cancel grows, with Enter placed at `w - 2 * BUTTON_W` after
/// measuring.
#[test]
fn measured_buttons_keep_their_floor_and_order() {
    let mut t = tree();
    let mut res = crate::game::test_support::resources();
    let mut w = SelectMissionWindow::open(&mut t, &view());
    w.measure(&mut t, &mut res);
    let r = |id| t.rect(id).expect("placed");
    let (enter, cancel, label, drop) = (r(w.enter), r(w.cancel), r(w.option_label), r(w.options));
    assert!(enter.w >= BUTTON_W && cancel.w >= BUTTON_W);
    assert_eq!(enter.x + enter.w, cancel.x);
    assert!(drop.x > label.x + label.w);
}

/// Nothing picked: Enter off. A row's press picks it (Enter on); Enter
/// sends its mission with the picked option's value.
///
/// Fails with Enter on at the open.
#[test]
fn a_picked_row_enters_its_mission() {
    let mut t = tree();
    let mut w = SelectMissionWindow::open(&mut t, &view());
    assert!(!t.is_enabled(w.enter));
    let row = w.rows[2].back;
    assert_eq!(
        w.notify(&mut t, Notify::Activated(row), 0),
        Some(SelectNotify::Consumed)
    );
    assert!(t.is_enabled(w.enter));
    assert!(t.visible(w.picked_name));
    if let Some(d) = t.control_mut::<DropList>(w.options) {
        d.set_selected(1);
    }
    assert_eq!(
        w.notify(&mut t, Notify::Activated(w.enter), 0),
        Some(SelectNotify::Enter {
            mission: 9,
            value: 11,
        })
    );
    assert_eq!(
        w.notify(&mut t, Notify::Activated(w.cancel), 0),
        Some(SelectNotify::Close)
    );
}

/// A row's selection art: highlighted under the mouse, selected once
/// picked, both when the two meet; a row neither shows none. Picking
/// another row clears the first.
///
/// Fails when the hover shows the selected art.
#[test]
fn a_row_shows_the_selection_art() {
    let mut t = tree();
    let mut w = SelectMissionWindow::open(&mut t, &view());
    let backs: Vec<FrameId> = w.rows.iter().map(|r| r.back).collect();
    let art = |t: &mut Tree, row: usize, hovered| {
        t.control_mut::<RowBack>(backs[row])
            .expect("a row")
            .art(hovered)
    };
    assert_eq!(art(&mut t, 1, false), None);
    assert_eq!(art(&mut t, 1, true), Some(SELECTION[0]));
    w.pick(&mut t, 1);
    assert_eq!(art(&mut t, 1, false), Some(SELECTION[1]));
    assert_eq!(art(&mut t, 1, true), Some(SELECTION[2]));
    w.pick(&mut t, 2);
    assert_eq!(art(&mut t, 1, false), None);
    assert_eq!(art(&mut t, 2, false), Some(SELECTION[1]));
}

/// Row 0 and option 0 are random picks: the roll's low half picks the
/// mission, its high half the option.
///
/// Fails when row 0 is sent as mission 0.
#[test]
fn random_picks_from_the_roll() {
    let mut t = tree();
    let mut w = SelectMissionWindow::open(&mut t, &view());
    w.pick(&mut t, 0);
    let roll = 1 << 16 | 3;
    assert_eq!(
        w.notify(&mut t, Notify::Activated(w.enter), roll),
        Some(SelectNotify::Enter {
            mission: 9,
            value: 12,
        })
    );
}
