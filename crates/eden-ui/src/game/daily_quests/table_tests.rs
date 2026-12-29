//! The shared table's columns grow to their text,
//! a header drag sizes one and is saved, a saved width opens with the
//! window, the side bar shows while the columns pass the view, every other
//! row has a band; a moved window and a changed cell cost only their own
//! text.

#![allow(clippy::unwrap_used, clippy::float_cmp)]
#![allow(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on small fixtures"
)]

use eden_client::eden_text::EdenText;
use eden_client::ui_strings::StringKey;

use super::{CellText, Column, DailyQuestsWindow, DailyView, DayRow, GridFrame};
use crate::game::layout::{LayoutError, WindowKey};
use crate::game::text::LAYOUTS;
use crate::game::toolbox::key::DAILY_QUESTS;
use crate::game::widgets::scroll_bar::BAR_WIDTH;
use crate::game::widgets::table_columns::{self, column_id};
use crate::game::{
    Control, DrawList, FrameId, FrameView, GameFrame, GameInput, LayoutFile, Rect, Resources,
    ScaleInputs, Tree, UiScale, UiScaleLevel,
};

fn row(date: &str, cells: Vec<Option<StringKey>>) -> DayRow {
    DayRow {
        day: None,
        date: date.into(),
        cells: cells.into_iter().map(|c| c.map(Into::into)).collect(),
        icon: None,
        skill_border: None,
        layers: Vec::new(),
        frame: 0,
    }
}

/// Columns `headers` at `width_px` each, `rows` dated rows.
fn view(headers: &[EdenText], width_px: u32, rows: usize) -> DailyView {
    DailyView {
        date_px: 120,
        columns: headers
            .iter()
            .map(|&header| Column { header, width_px })
            .collect(),
        rows: (0..rows)
            .map(|_| row("2026-11-27", vec![None; headers.len()]))
            .collect(),
        line_px: 0,
    }
}

/// The vertices `g` draws with its frame at `rect` in an 800 × 600 window.
pub(super) fn grid_vertices(g: &GridFrame, s: &UiScale, rect: Rect, res: &mut Resources) -> usize {
    let window = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut out = DrawList::new(s.to_device(window));
    let fv = FrameView {
        clip: window,
        ..FrameView::new(FrameId(3), rect, s)
    };
    g.draw(&fv, &mut out, res);
    out.draws().iter().map(|d| d.mesh.vertices.len()).sum()
}

const ZAISHEN: [EdenText; 4] = [
    EdenText::DailyZaishenMission,
    EdenText::DailyZaishenBounty,
    EdenText::DailyZaishenCombat,
    EdenText::DailyZaishenVanquish,
];

/// Three rows under the Zaishen headers, every column a unit wide, so the
/// window measures them.
fn narrow_view() -> DailyView {
    let mut v = view(&ZAISHEN, 1, 3);
    v.date_px = 1;
    v
}

/// The window's width after a frame showing `v`.
fn width_showing(w: &DailyQuestsWindow, t: &mut Tree, res: &mut Resources, v: &DailyView) -> f32 {
    w.update(t, v);
    let _ = t.frame(res);
    w.sync(t);
    t.rect(w.window).unwrap().w
}

/// Frame point `p` (units) in device pixels.
fn device(t: &Tree, p: [f32; 2]) -> [f32; 2] {
    let d = t.scale().to_device(Rect::new(p[0], p[1], 0.0, 0.0));
    [d.x, d.y]
}

fn press_drag_release(t: &mut Tree, from: [f32; 2], to: [f32; 2]) {
    let (from, to) = (device(t, from), device(t, to));
    crate::game::test_support::drag(t, from, to);
}

/// A column given 1 px grows to its header and the Date column to its
/// dates once drawn. **Fails if** the drawn
/// text no longer reaches the widths.
#[test]
fn a_column_grows_to_its_text_once_drawn() {
    let mut t = crate::game::test_support::tree([1600, 900]);
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let mut v = view(&[EdenText::DailyZaishenMission], 1, 3);
    v.date_px = 1;
    let w = DailyQuestsWindow::open(&mut t, &v);
    let unit = t.scale().px_per_unit;
    assert_eq!(w.cell_rect(&mut t, 0, 0).unwrap().w, 1.0 / unit);
    let _ = t.frame(&mut res);
    let cell = w.cell_rect(&mut t, 0, 0).unwrap();
    assert!(cell.w > table_columns::CELL_PAD + 10.0, "{cell:?}");
    assert!(
        cell.x > table_columns::CELL_PAD + 10.0,
        "the dates: {cell:?}"
    );
}

/// Once its columns are measured, a window with no saved place widens to
/// them (it opened at the given widths); one with a saved place keeps its
/// width. **Fails if** the window stays at the given widths.
#[test]
fn a_window_widens_once_to_its_measured_columns() {
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let v = narrow_view();
    for saved in [false, true] {
        let mut t = crate::game::test_support::tree([1600, 900]);
        if saved {
            let mut file = LayoutFile::default();
            file.rows
                .insert(DAILY_QUESTS, crate::game::WindowPlacement::reset(true));
            t.apply_placements(&file);
        }
        let w = DailyQuestsWindow::open(&mut t, &v);
        let before = t.rect(w.window).unwrap();
        let _ = t.frame(&mut res);
        w.sync(&mut t);
        let after = t.rect(w.window).unwrap();
        assert_eq!(after.w > before.w + 20.0, !saved, "{before:?} {after:?}");
    }
}

/// Text that lands after the first widen (names load late) widens the
/// window again; once the user sizes it, it keeps the user's width.
/// **Fails if** the window widens only at the first measure (the
/// Completion window's last header cut) or overrides the user's width.
#[test]
fn a_window_follows_late_text_until_the_user_sizes_it() {
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let mut t = crate::game::test_support::tree([1600, 900]);
    let mut v = narrow_view();
    let w = DailyQuestsWindow::open(&mut t, &v);
    let opened = t.rect(w.window).unwrap().w;
    let mut frame = |t: &mut Tree, v: &DailyView| width_showing(&w, t, &mut res, v);
    let first = frame(&mut t, &v);
    assert!(first > opened + 20.0, "{opened} {first}");
    v.rows[0].date = "a first column text that landed late".into();
    let later = frame(&mut t, &v);
    assert!(later > first + 20.0, "{first} {later}");
    let r = t.rect(w.window).unwrap();
    t.set_window_rect(w.window, Rect { w: r.w - 40.0, ..r });
    let user = t.rect(w.window).unwrap().w;
    v.rows[1].date = "a first column text that landed even later than that".into();
    assert_eq!(frame(&mut t, &v), user);
}

/// A window that reopened at a host's saved place (the Observer Parties
/// stacked after its side-by-side form) keeps that width only until the
/// host fits it to its columns: then it widens to them and follows late
/// text, until the user sizes it. **Fails if** the fit leaves it at the
/// saved width (a scroll bar over text that landed after the reopen).
/// Also fails when `narrow_to_columns` does not clear `placed`.
#[test]
fn a_host_fit_window_follows_its_columns_past_a_saved_place() {
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let mut t = crate::game::test_support::tree([1600, 900]);
    let mut file = LayoutFile::default();
    file.rows
        .insert(DAILY_QUESTS, crate::game::WindowPlacement::reset(true));
    t.apply_placements(&file);
    let mut v = narrow_view();
    let w = DailyQuestsWindow::open(&mut t, &v);
    let opened = t.rect(w.window).unwrap().w;
    let mut frame = |t: &mut Tree, v: &DailyView| width_showing(&w, t, &mut res, v);
    assert_eq!(frame(&mut t, &v), opened, "a saved place keeps its width");
    w.narrow_to_columns(&mut t);
    let fitted = t.rect(w.window).unwrap().w;
    assert!(fitted > opened + 20.0, "{opened} {fitted}");
    v.rows[0].date = "a first column text that landed late".into();
    let later = frame(&mut t, &v);
    assert!(later > fitted + 20.0, "{fitted} {later}");
    let r = t.rect(w.window).unwrap();
    t.set_window_rect(w.window, Rect { w: r.w - 40.0, ..r });
    let user = t.rect(w.window).unwrap().w;
    v.rows[1].date = "a first column text that landed even later than that".into();
    assert_eq!(frame(&mut t, &v), user);
}

/// A drag on the Date column's right edge sizes it by the pointer's move;
/// the next sync saves it in the layout file under the window's key.
/// **Fails if** the drag or the save is lost.
#[test]
fn a_header_drag_sizes_a_column_and_is_saved() {
    let mut t = crate::game::test_support::tree([1600, 900]);
    let w = DailyQuestsWindow::open(&mut t, &view(&[EdenText::DailyZaishenMission], 170, 3));
    let unit = t.scale().px_per_unit;
    let head = t.abs_rect(w.header).unwrap();
    let edge = head.x + 120.0 / unit;
    let y = head.y + head.h * 0.5;
    press_drag_release(&mut t, [edge - 1.0, y], [edge + 39.0, y]);
    let first = w.cell_rect(&mut t, 0, 0).unwrap();
    assert!((first.x - (120.0 / unit + 40.0)).abs() < 1e-2, "{first:?}");
    assert_eq!(
        t.column_width(DAILY_QUESTS, column_id(EdenText::DailyDate)),
        None
    );
    w.sync(&mut t);
    let saved = t.column_width(DAILY_QUESTS, column_id(EdenText::DailyDate));
    assert_eq!(saved, Some((120.0 / unit + 40.0).round()));
    assert!(t.placements().encode().contains("\nc e101 "));
}

/// A double click on an edge gives the column back its own width.
#[test]
fn a_double_click_on_an_edge_resets_the_column() {
    let cols = table_columns::Shared::default();
    cols.borrow_mut().set_user(1, Some(300.0));
    let spans = cols.borrow().spans(&[100.0, 50.0]);
    assert_eq!(spans, [(0.0, 100.0), (100.0, 300.0)]);
    table_columns::header_double(&cols, &spans, 401.0);
    assert_eq!(cols.borrow().user(1), None);
    assert!(cols.borrow_mut().take_dirty());
}

/// A saved width opens with the window.
#[test]
fn a_saved_width_opens_with_the_window() {
    let mut t = crate::game::test_support::tree([1600, 900]);
    t.set_column_width(
        DAILY_QUESTS,
        column_id(EdenText::DailyZaishenBounty),
        Some(333.0),
    );
    let headers = [EdenText::DailyZaishenMission, EdenText::DailyZaishenBounty];
    let w = DailyQuestsWindow::open(&mut t, &view(&headers, 170, 3));
    assert_eq!(w.cell_rect(&mut t, 0, 1).unwrap().w, 333.0);
}

/// Columns wider than the view show the side bar under the rows (the rows'
/// view shortened by it); narrower again, it goes. A wheel over it scrolls
/// the columns left. **Fails if** the bar never shows or stays.
#[test]
fn the_side_bar_shows_while_the_columns_pass_the_view() {
    let mut t = crate::game::test_support::tree([1600, 900]);
    t.set_column_width(
        DAILY_QUESTS,
        column_id(EdenText::DailyZaishenMission),
        Some(4000.0),
    );
    let w = DailyQuestsWindow::open(&mut t, &view(&[EdenText::DailyZaishenMission], 170, 40));
    let bar = t.rect(w.bar).unwrap();
    assert_eq!(bar.h, BAR_WIDTH, "{bar:?}");
    let rows = t.rect(w.view).unwrap();
    assert!((rows.bottom() - bar.y).abs() < 1e-3, "{rows:?} {bar:?}");
    let abs = t.abs_rect(w.bar).unwrap();
    let at = device(&t, [abs.x + abs.w * 0.5, abs.y + abs.h * 0.5]);
    t.input(GameInput::PointerMoved(at));
    t.input(GameInput::Wheel {
        pos: at,
        delta: -120.0,
    });
    for _ in 0..60 {
        t.advance(0.016);
    }
    assert!(w.cols.borrow().offset() > 0.0, "the wheel scrolls it");
    w.cols.borrow_mut().set_user(1, Some(50.0));
    w.sync(&mut t);
    assert_eq!(t.rect(w.bar).unwrap().h, 0.0);
    let back = t.rect(w.view).unwrap();
    assert!((back.h - rows.h - BAR_WIDTH).abs() < 1e-3, "{back:?}");
}

/// Every other line has the band (`ImGuiTableFlags_RowBg`): four empty
/// rows draw two quads. **Fails if** the bands go.
#[test]
fn every_other_row_has_a_band() {
    let mut res = crate::game::test_support::resources();
    let s = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        [800, 600],
    );
    let window = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut v = view(&[EdenText::DailyZaishenMission], 170, 4);
    for r in &mut v.rows {
        r.date.clear();
    }
    let g = GridFrame {
        view: v,
        ..GridFrame::default()
    };
    let vertices = grid_vertices(&g, &s, window, &mut res);
    assert_eq!(vertices, 2 * 4);
}

/// The layout file's `c` lines: written and read back; a zero width, a
/// short line or a repeated column refused.
#[test]
fn the_layout_file_keeps_column_widths() {
    let mut file = LayoutFile::default();
    file.columns.insert((WindowKey(0xE101), 0xdead_beef), 250);
    let text = file.encode();
    assert!(text.contains("\nc e101 deadbeef 250\n"), "{text}");
    assert_eq!(LayoutFile::decode(&text), Ok(file));
    let h = "eden-ui-layout 1\n";
    assert_eq!(
        LayoutFile::decode(&format!("{h}c e101 1 0\n")),
        Err(LayoutError::Range(2))
    );
    assert_eq!(
        LayoutFile::decode(&format!("{h}c e101 1\n")),
        Err(LayoutError::Malformed(2))
    );
    assert_eq!(
        LayoutFile::decode(&format!("{h}c e101 1 9\nc e101 1 9\n")),
        Err(LayoutError::Malformed(3))
    );
}

/// Three rows of a text and two numbers, each its own.
fn mixed_view() -> DailyView {
    let headers = [
        EdenText::ObsHeadName,
        EdenText::ObsHeadKills,
        EdenText::ObsHeadDeaths,
    ];
    let mut v = view(&headers, 60, 3);
    for (i, r) in (1_u32..).zip(&mut v.rows) {
        r.date = format!("day {i}");
        r.cells = vec![
            Some(CellText::Text(format!("text {i}"))),
            Some(number(i)),
            Some(number(i + 10)),
        ];
    }
    v
}

fn number(n: u32) -> CellText {
    CellText::Key(StringKey::Eden {
        text: EdenText::ObsNumber,
        num: Some(n),
    })
}

/// One frame of `w` as its host runs it, and how many texts it laid out.
fn frame(
    t: &mut Tree,
    res: &mut Resources,
    w: &DailyQuestsWindow,
    v: &DailyView,
) -> (GameFrame, usize) {
    let before = LAYOUTS.get();
    w.update(t, v);
    let f = t.frame(res);
    (f, LAYOUTS.get() - before)
}

/// A dragged table lays out no text and bakes no glyph band, whatever its
/// place, and its picture there is that of a window opened there. **Fails
/// if** a text's place is part of what is kept for it, or is kept from the
/// first draw.
#[test]
fn a_dragged_table_lays_out_and_bakes_nothing_and_is_the_one_opened_there() {
    let open = |at: Option<Rect>| {
        let mut res = crate::game::test_support::resources();
        crate::game::test_support::insert_ascii_faces(&mut res);
        let mut t = crate::game::test_support::tree([1600, 900]);
        let w = DailyQuestsWindow::open(&mut t, &mixed_view());
        if let Some(r) = at {
            t.set_window_rect(w.window, r);
        }
        for _ in 0..4 {
            frame(&mut t, &mut res, &w, &mixed_view());
        }
        (t, res, w)
    };
    let (mut t, mut res, w) = open(None);
    let start = t.rect(w.window).unwrap();
    let button = |pos, pressed| GameInput::PointerButton {
        pos,
        primary: true,
        pressed,
    };
    let mut at = device(&t, [start.x + 60.0, start.y + 10.0]);
    t.input(GameInput::PointerMoved(at));
    t.input(button(at, true));
    for step in 0..12 {
        at = [at[0] + 3.0, at[1] + 2.0];
        t.input(GameInput::PointerMoved(at));
        let (f, laid) = frame(&mut t, &mut res, &w, &mixed_view());
        assert_eq!((laid, f.uploads.len()), (0, 0), "step {step}");
    }
    t.input(button(at, false));
    let there = t.rect(w.window).unwrap();
    assert!(there.x > start.x + 20.0, "{start:?} {there:?}");
    let away = [1590.0, 890.0];
    // Without the texture ids: two registries number them apart.
    let picture = |t: &mut Tree, res: &mut Resources, w: &DailyQuestsWindow| -> Vec<String> {
        t.input(GameInput::PointerMoved(away));
        let (f, _) = frame(t, res, w, &mixed_view());
        f.draws
            .iter()
            .map(|d| format!("{:?} {:?} {:?}", d.clip, d.blend, d.mesh.vertices))
            .collect()
    };
    let moved = picture(&mut t, &mut res, &w);
    let (mut t, mut res, w) = open(Some(there));
    assert_eq!(t.rect(w.window), Some(there));
    assert_eq!(moved, picture(&mut t, &mut res, &w));
}

/// One changed cell, a text or a number, or one changed date bakes one glyph
/// band. **Fails if** a change of the view bakes the other cells' again.
#[test]
fn one_changed_cell_bakes_one_band() {
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let mut t = crate::game::test_support::tree([1600, 900]);
    let mut v = mixed_view();
    let w = DailyQuestsWindow::open(&mut t, &v);
    for _ in 0..4 {
        frame(&mut t, &mut res, &w, &v);
    }
    let mut bakes = |v: &DailyView| frame(&mut t, &mut res, &w, v).0.uploads.len();
    assert_eq!(bakes(&v), 0, "nothing changed");
    v.rows[1].cells[0] = Some(CellText::Text("new".into()));
    assert_eq!(bakes(&v), 1, "a text");
    v.rows[1].cells[1] = Some(number(77));
    assert_eq!(bakes(&v), 1, "a number");
    v.rows[2].date = "day 9".into();
    assert_eq!(bakes(&v), 1, "a date");
}

/// `fit_height` makes the window as tall as its
/// rows (the rows' view shows them all, no empty band), grows with a row
/// added, and keeps a height the user gave it. Fails when `fit_height` is a
/// no-op.
#[test]
fn a_fitted_table_is_as_tall_as_its_rows_until_sized() {
    let mut t = crate::game::test_support::tree([1600, 900]);
    let three = view(&[EdenText::ObsHeadKills], 40, 3);
    let w = DailyQuestsWindow::open_titled(
        &mut t,
        &three,
        [EdenText::DailyTitle, EdenText::DailyDate],
        "EdenObserverParties",
    );
    let tall = t.rect(w.window).unwrap().h;
    w.fit_height(&mut t);
    let fitted = t.rect(w.window).unwrap().h;
    assert!(fitted < tall, "{tall} -> {fitted}");
    let rows_view = t.rect(w.view).unwrap().h;
    let content = t.rect(w.grid).unwrap().h;
    assert!(
        (rows_view - content).abs() < 1.0,
        "view {rows_view}, rows {content}"
    );
    w.update(&mut t, &view(&[EdenText::ObsHeadKills], 40, 6));
    w.fit_height(&mut t);
    let more = t.rect(w.window).unwrap().h;
    assert!(more > fitted, "{fitted} -> {more}");
    let r = t.rect(w.window).unwrap();
    t.set_window_rect(w.window, Rect { h: r.h + 50.0, ..r });
    w.fit_height(&mut t);
    assert_eq!(
        t.rect(w.window).unwrap().h,
        r.h + 50.0,
        "the user's height kept"
    );
}

/// The last row is drawn wherever the window stands, at every interface
/// size. **Fails if** a row is left out because its lower edge and the
/// grid's, summed differently, are apart by a rounding.
#[test]
fn the_last_row_is_drawn_at_every_place_and_size() {
    let mut res = crate::game::test_support::resources();
    let mut v = view(&[EdenText::DailyZaishenMission], 170, 4);
    for r in &mut v.rows {
        r.date.clear();
    }
    let g = GridFrame {
        view: v,
        ..GridFrame::default()
    };
    for level in [
        UiScaleLevel::Small,
        UiScaleLevel::Normal,
        UiScaleLevel::Large,
        UiScaleLevel::Larger,
        UiScaleLevel::Level3,
    ] {
        let s = UiScale::new(ScaleInputs::desktop(level), &res.heights(0), [1600, 1200]);
        let unit = s.px_per_unit;
        let tall = g.slots(300.0 * unit).1 / unit;
        for step in 0_u8..200 {
            let y = f32::from(step) * 0.37;
            let rect = Rect::new(0.0, y, 300.0, tall);
            let vertices = grid_vertices(&g, &s, rect, &mut res);
            assert_eq!(vertices, 2 * 4, "{level:?} at {y}");
        }
    }
}
