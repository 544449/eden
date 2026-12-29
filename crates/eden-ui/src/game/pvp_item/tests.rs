#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;
use crate::game::FrameId;
use crate::game::scale::{ScaleInputs, UiScale, UiScaleLevel};

fn scale() -> UiScale {
    UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &crate::game::test_support::stepped_heights(),
        [1280, 800],
    )
}

fn row(locked: bool) -> RowFrame {
    RowFrame {
        row: PvpRowView {
            index: 1,
            name: StringKey::Id(text::NONE_ROW),
            desc: None,
            icon: None,
            locked,
        },
        selected: false,
        icon: ICON_SIZE[1],
        inset: 0.0,
        sounds: Vec::new(),
    }
}

fn close(a: Rect, b: Rect) -> bool {
    [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h]
        .iter()
        .all(|d| d.abs() < 1e-3)
}

/// Every press sounds; only an unlocked row notifies.
#[test]
fn a_press_sounds_and_a_locked_row_stays_quiet() {
    let scale = scale();
    let view = FrameView::new(FrameId(1), Rect::new(0.0, 0.0, 10.0, 10.0), &scale);
    for (locked, notify) in [(false, Some(Notify::Activated(FrameId(1)))), (true, None)] {
        let mut r = row(locked);
        assert_eq!(r.event(&view, FrameEvent::Press([1.0, 1.0])), notify);
        let mut out = Vec::new();
        r.take_sounds(&mut out);
        assert_eq!(out, [SOUND_ROW_PRESS]);
    }
}

/// A staff's page (three upgrade lists and the
/// strip): the instruction over a 2 × 2 grid of `W/2 − t/2` × `H/2 − t/2`
/// cells — Items top-left, Staff Heads top-right, Staff Wrappings
/// bottom-right, Inscriptions bottom-left, raised `t/2` over the strip
/// (`0.1` of a cell) at the bottom-left.
///
/// On the mobile interface the dye strip is `0.2` of a cell tall, not `0.1`.
///
/// Fails when the upgrade lists are stacked down the right, or `0.1` is kept on
/// mobile.
#[test]
fn a_staff_page_is_the_clients_two_by_two_grid() {
    let p = page_parts(
        Rect::new(0.0, 0.0, 400.0, 300.0),
        14.0,
        [true; 3],
        true,
        false,
    );
    assert!(close(p.instruction, Rect::new(0.0, 0.0, 400.0, 14.0)));
    assert!(close(p.items, Rect::new(0.0, 14.0, 193.0, 136.0)));
    assert!(close(
        p.lists[0].unwrap(),
        Rect::new(207.0, 14.0, 193.0, 136.0)
    ));
    assert!(close(
        p.lists[1].unwrap(),
        Rect::new(207.0, 164.0, 193.0, 136.0)
    ));
    assert!(
        close(p.lists[2].unwrap(), Rect::new(0.0, 164.0, 193.0, 115.4)),
        "{:?}",
        p.lists[2]
    );
    assert!(close(p.strip.unwrap(), Rect::new(0.0, 286.4, 193.0, 13.6)));
    let frame = Rect::new(0.0, 0.0, 400.0, 300.0);
    let mobile = page_parts(frame, 14.0, [true; 3], true, true);
    assert!(close(
        mobile.strip.unwrap(),
        Rect::new(0.0, 272.8, 193.0, 27.2)
    ));
}

/// Fewer lists free their cells: with two, Items runs down the left over
/// the strip and the second list takes the bottom-right; with the
/// inscriptions alone and no strip, it fills the right.
#[test]
fn fewer_lists_free_their_cells() {
    let frame = Rect::new(0.0, 0.0, 400.0, 300.0);
    let p = page_parts(frame, 14.0, [true, false, true], true, false);
    assert!(close(
        p.items,
        Rect::new(0.0, 14.0, 193.0, 286.0 - 13.6 - 7.0)
    ));
    assert!(close(
        p.lists[0].unwrap(),
        Rect::new(207.0, 14.0, 193.0, 136.0)
    ));
    assert_eq!(p.lists[1], None);
    assert!(close(
        p.lists[2].unwrap(),
        Rect::new(207.0, 164.0, 193.0, 136.0)
    ));
    let p = page_parts(frame, 14.0, [false, false, true], false, false);
    assert!(close(p.items, Rect::new(0.0, 14.0, 193.0, 286.0)));
    assert!(close(
        p.lists[2].unwrap(),
        Rect::new(207.0, 14.0, 193.0, 286.0)
    ));
    assert_eq!(p.strip, None);
}

/// The portraits on top, `t/2`, the page;
/// Create bottom-right at least 120 wide with the page ending on its top;
/// the check `t/2` in from the left and the bottom.
///
/// Fails when the portraits' height is dropped.
#[test]
fn the_portraits_sit_over_the_tabs_and_create_under_them() {
    let o = outer_parts(
        Rect::new(8.0, 30.0, 700.0, 500.0),
        14.0,
        [360.0, 67.5],
        [350.0, 18.0],
        [100.0, 32.0],
        false,
    );
    assert!(close(o.posse, Rect::new(8.0, 30.0, 360.0, 67.5)));
    assert!(close(o.create, Rect::new(588.0, 498.0, 120.0, 32.0)));
    assert!(close(o.check, Rect::new(15.0, 505.0, 350.0, 18.0)));
    assert!(close(o.page, Rect::new(8.0, 104.5, 700.0, 393.5)));
}

/// On the mobile interface the
/// portraits are a column down the left at the client's height, `t/2`, then the
/// check, Create and the page right of it.
///
/// Fails when the portraits stay on top on mobile.
#[test]
fn on_mobile_the_portraits_are_a_column_beside_the_tabs() {
    let o = outer_parts(
        Rect::new(8.0, 30.0, 700.0, 500.0),
        14.0,
        [40.0, 500.0],
        [300.0, 18.0],
        [100.0, 32.0],
        true,
    );
    assert!(close(o.posse, Rect::new(8.0, 30.0, 40.0, 500.0)));
    assert!(close(o.check, Rect::new(62.0, 505.0, 300.0, 18.0)));
    assert!(close(o.create, Rect::new(588.0, 498.0, 120.0, 32.0)));
    assert!(close(o.page, Rect::new(55.0, 30.0, 653.0, 468.0)));
}

/// A row is as tall as its icon or its name over its
/// stat lines, plus `t/2`; Items' icons are `52 × 64`, an upgrade's
/// `26 × 32`; the list's header sits inside the panel's margins, `t` over
/// the view.
#[test]
#[allow(clippy::many_single_char_names, reason = "fixture rects")]
fn rows_grow_with_their_stat_lines() {
    assert_eq!(ICON_SIZE, [[52.0, 64.0], [26.0, 32.0]]);
    assert_eq!(row_height(64.0, 14.0, 70.0, 14.0), 91.0);
    assert_eq!(row_height(32.0, 14.0, 14.0, 14.0), 39.0);
    assert_eq!(row_height(32.0, 14.0, 0.0, 14.0), 39.0);
    let (h, v) = list_parts(Rect::new(0.0, 0.0, 200.0, 150.0), 14.0, 20.0);
    let [l, t, r, b] = art::PANEL_MARGINS;
    assert!(close(h, Rect::new(l, t, 200.0 - l - r, 20.0)));
    assert!(close(
        v,
        Rect::new(l, t + 34.0, 200.0 - l - r, 150.0 - t - b - 34.0)
    ));
}

fn rv(index: u32, name: u32, desc: Option<u32>) -> PvpRowView {
    PvpRowView {
        index,
        name: StringKey::Id(name),
        desc: desc.map(StringKey::Id),
        icon: None,
        locked: false,
    }
}

fn view() -> PvpItemView {
    let list = |shown: bool, header: Option<u32>| PvpListView {
        rows: vec![rv(0, text::NONE_ROW, None), rv(3, 0x100, Some(0x101))],
        selected: Some(1),
        header: header.map(StringKey::Id),
        shown,
    };
    PvpItemView {
        posse: PosseView {
            agents: vec![10, 11],
            selected: Some(10),
        },
        tab: 0,
        base: list(true, Some(text::BASE_HEADER)),
        unlocks: [
            list(true, Some(0x21b3)),
            list(false, None),
            list(true, Some(0x9be2)),
        ],
        dye: 2,
        create_enabled: true,
        equip_checked: true,
        equip_shown: true,
    }
}

fn key(tree: &mut Tree, id: FrameId) -> Option<StringKey> {
    tree.control_mut::<Label>(id).and_then(|l| l.text_key())
}

/// The window from a view: each shown list's panel with its caption, a
/// list without entries hidden, each row's name over its stat lines (the
/// "(none)" row without), the portraits and the dye strip notify.
///
/// Fails when an empty list's panel is never hidden.
#[test]
fn the_window_shows_captions_stat_lines_portraits_and_dyes() {
    let mut tree = Tree::new(scale());
    let v = view();
    let w = PvpItemWindow::open(&mut tree, &v);
    assert!(tree.visible(w.lists[1].panel));
    assert!(!tree.visible(w.lists[2].panel), "an empty list hides");
    assert!(tree.visible(w.lists[3].panel));
    let header = w.lists[1].header;
    assert_eq!(key(&mut tree, header), Some(StringKey::Id(0x21b3)));
    let header = w.lists[3].header;
    assert_eq!(key(&mut tree, header), Some(StringKey::Id(0x9be2)));
    let base = &w.lists[0];
    let (none_desc, desc) = (base.rows[0].desc, base.rows[1].desc);
    assert!(!tree.visible(none_desc));
    assert!(tree.visible(desc));
    assert_eq!(key(&mut tree, desc), Some(StringKey::Id(0x101)));
    // Two lists: Items down the left, Staff Heads top-right, Inscriptions
    // under it (the second list's cell freed).
    let items = tree.rect(w.lists[0].panel).unwrap();
    let heads = tree.rect(w.lists[1].panel).unwrap();
    let insc = tree.rect(w.lists[3].panel).unwrap();
    assert!(heads.x > items.x + items.w && (heads.y - items.y).abs() < 1e-3);
    assert!(insc.y > heads.y + heads.h && (insc.x - heads.x).abs() < 1e-3);
    assert!(items.h > heads.h * 1.5, "Items runs down the left");
    // The portraits above the tabs.
    let posse = tree.rect(w.posse.frame).unwrap();
    let tab = tree.rect(w.tabs[0]).unwrap();
    assert!(posse.y + posse.h <= tab.y);
    let cell = tree.children(w.posse.frame)[1];
    assert_eq!(
        w.notify(&tree, Notify::Activated(cell)),
        PvpNotify::Agent(11)
    );
    let strip = Notify::Selected {
        id: w.strip,
        index: 4,
    };
    assert_eq!(w.notify(&tree, strip), PvpNotify::Dye(4));
    let r = base.rows[1].frame;
    assert_eq!(w.notify(&tree, Notify::Activated(r)), PvpNotify::Base(1));
}

/// The scroll to selection: a tab whose pick is far down opens scrolled to it;
/// a pick already in view keeps the scroll; a tab with none selected goes back
/// to the top.
///
/// Fails when it never scrolls.
#[test]
fn a_tab_shows_its_selected_row() {
    let mut tree = Tree::new(scale());
    let mut v = view();
    v.base.rows = (0..120).map(|i| rv(i, 0x100, None)).collect();
    let mut w = PvpItemWindow::open(&mut tree, &view());
    // Tall enough that a few rows show.
    let r = tree.rect(w.window).unwrap();
    tree.set_rect(w.window, Rect::new(r.x, r.y, r.w, 1200.0));
    let pos = |tree: &mut Tree, w: &PvpItemWindow| {
        tree.control_mut::<ScrollView>(w.lists[0].view)
            .map(|s| s.pos())
    };
    v.tab = 2;
    v.base.selected = Some(50);
    w.update(&mut tree, &v);
    let row = tree.rect(w.lists[0].rows[50].frame).unwrap();
    let p = pos(&mut tree, &w).unwrap();
    assert!(p > 0, "scrolled down");
    #[allow(clippy::cast_precision_loss, reason = "test")]
    let top = p as Unit;
    assert!((row.y - top).abs() < 1.0, "the pick at the top");
    let shown = tree.rect(w.lists[0].view).unwrap();
    assert!(shown.h > row.h * 3.0, "rows 50..=52 show");
    v.base.selected = Some(51);
    w.update(&mut tree, &v);
    assert_eq!(pos(&mut tree, &w), Some(p), "a shown pick keeps the scroll");
    v.tab = 3;
    v.base.selected = Some(0);
    w.update(&mut tree, &v);
    assert_eq!(pos(&mut tree, &w), Some(0), "the top");
}

/// Lands `lines` lines of text for `key` in `res`'s strings.
fn land_lines(res: &mut Resources, key: StringKey, lines: usize) {
    use eden_client::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};
    let rich = RichText {
        runs: (0..lines)
            .map(|i| TextRun {
                content: RunContent::Text("line".chars().collect()),
                style: RunStyle::default(),
                break_before: if i == 0 { Break::None } else { Break::Line },
                indent: 0,
                bullet: false,
            })
            .collect(),
        anchors: Vec::new(),
    };
    let strings = res.strings();
    let _ = strings.get(key);
    crate::game::test_support::land(strings, key, rich);
}

/// A row is as tall as the description it shows, also when its key changes
/// to a text that lands later: the label shows the old text until then, and
/// the row is measured again when the new text replaces it. **Fails if** a
/// measure keeps the held text's height for the new text.
#[test]
fn a_row_grows_when_its_new_description_lands() {
    let mut tree = Tree::new(scale());
    let mut res = crate::game::test_support::stepped_resources();
    // Every glyph 5 wide, cell 12, so a text measures by its lines.
    crate::game::test_support::insert_ascii_faces_at(&mut res, scale().text_step(), 12);
    for id in [
        text::NONE_ROW,
        0x100,
        0x101,
        text::BASE_HEADER,
        0x21b3,
        0x9be2,
    ] {
        land_lines(&mut res, StringKey::Id(id), 1);
    }
    let mut v = view();
    let mut w = PvpItemWindow::open(&mut tree, &v);
    w.measure(&mut tree, &mut res);
    let desc = w.lists[0].rows[1].desc;
    let short = tree.rect(desc).expect("measured").h;
    assert!(short > 0.0, "one line measured: {short}");
    // The row's description becomes another key, not landed yet: the
    // label holds "Short" meanwhile.
    v.base.rows[1].desc = Some(StringKey::Id(0x102));
    w.update(&mut tree, &v);
    w.measure(&mut tree, &mut res);
    land_lines(&mut res, StringKey::Id(0x102), 5);
    w.measure(&mut tree, &mut res);
    let long = tree.rect(desc).expect("measured").h;
    assert!(
        long > short,
        "the row grew with its text: {short} -> {long}"
    );
}
