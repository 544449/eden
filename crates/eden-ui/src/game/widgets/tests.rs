use super::check_box::{CheckBox, check_cell, check_rects};
use super::dialog_button::{
    DIALOG_BUTTON_HEIGHT, DIALOG_ICON_GAP, DIALOG_OUTLINE, DIALOG_OUTLINE_HOVER,
    DIALOG_OUTLINE_INSET, DialogButton, DialogIcon, dialog_button_look, dialog_button_rects,
    dialog_icon,
};
use super::drop_list::{
    DROP_BAR_BORDER, DropList, DropListPopup, ROW_COLOURS, list_place, list_rect, list_size, route,
    row_at, row_colour, row_rect, selection_rect,
};
use super::slider::{Slider, thumb_rect, track_rect, value_at};
use super::store_promo::{
    STORE_MARGIN, STORE_PROMO_SIZE, StorePromo, XUNLAI_STORAGE, build_store_promo,
    store_promo_rects,
};
use super::*;
pub(super) use crate::game::test_support::unit_scale as scale;
use crate::game::ui_art::RichText;
use crate::game::{Control, FrameEvent, FrameId, Notify, TextSource, Tree};

pub(super) const BAR: Rect = Rect {
    x: 100.0,
    y: 50.0,
    w: 200.0,
    h: 24.0,
};

/// A tree holding one 4-item drop list at `BAR`, showing item 3.
fn tree_with_list() -> (Tree, FrameId) {
    let mut t = Tree::new(scale());
    let items = ["None", "Terrain and Sky", "Default", "All"]
        .into_iter()
        .map(RichText::plain)
        .collect();
    let root = t.root();
    let id = t.add(
        root,
        crate::game::FrameSpec::new(BAR, Box::new(DropList::new(items, TextSource::None, 3))),
    );
    (t, id)
}

/// A primary click at `p` (device px = frame units here), through [`route`].
pub(super) fn click(t: &mut Tree, p: [f32; 2]) -> Vec<Notify> {
    let mut out = Vec::new();
    for pressed in [true, false] {
        t.input(crate::game::GameInput::PointerMoved(p));
        let n = t.input(crate::game::GameInput::PointerButton {
            pos: p,
            primary: true,
            pressed,
        });
        out.extend(n.into_iter().filter_map(|n| route(t, n)));
    }
    out
}

pub(super) fn selected(t: &mut Tree, id: FrameId) -> usize {
    t.control_mut::<DropList>(id).unwrap().selected()
}

#[test]
fn a_click_opens_the_list_under_the_bar_and_a_row_picks_and_closes() {
    let (mut t, id) = tree_with_list();
    assert!(
        click(&mut t, [150.0, 60.0]).is_empty(),
        "opening is consumed"
    );
    let popup = t.popup_of(id).expect("open");
    let list = t.abs_rect(popup).unwrap();
    // x + 4, width − 8, top 5 above the bar's bottom; `14n − 2` rows.
    assert_eq!(
        list,
        Rect {
            x: BAR.x + 4.0,
            y: BAR.y + BAR.h - 5.0,
            w: BAR.w - 8.0,
            h: 2.0 + 2.0 + 4.0 * 14.0 - 2.0 + 2.0 + 4.0
        }
    );
    // Row 1 of the list.
    let row1 = row_rect(list, 1);
    let n = click(&mut t, [row1.x + 5.0, row1.y + 5.0]);
    assert_eq!(n, vec![Notify::Activated(id)], "a change is passed on");
    assert_eq!(selected(&mut t, id), 1);
    assert_eq!(t.popup_of(id), None);
    // Re-picking the current row closes without a notify.
    click(&mut t, [150.0, 60.0]);
    let list = t.abs_rect(t.popup_of(id).unwrap()).unwrap();
    let row1 = row_rect(list, 1);
    assert_eq!(click(&mut t, [row1.x + 5.0, row1.y + 5.0]), []);
    assert_eq!(t.popup_of(id), None);
}

/// A drop list of check boxes (GWToolbox's
/// `MultiSelectCombo`): a row click flips that item's bit, is passed on, and
/// leaves the list open (`NoAutoClosePopups`); a second click flips it back.
/// Fails when the popup closes on a pick (the plain list's path).
#[test]
fn a_drop_list_of_check_boxes_flips_a_bit_and_stays_open() {
    let mut t = Tree::new(scale());
    let items = ["White", "Blue", "Purple", "Gold", "Green"]
        .into_iter()
        .map(RichText::plain)
        .collect();
    let root = t.root();
    let list = DropList::flags(items, TextSource::None, 0b1_0101, RichText::plain("None"));
    let id = t.add(root, crate::game::FrameSpec::new(BAR, Box::new(list)));
    click(&mut t, [150.0, 60.0]);
    let popup = t.popup_of(id).expect("open");
    let rect = t.abs_rect(popup).unwrap();
    let row1 = row_rect(rect, 1);
    let n = click(&mut t, [row1.x + 5.0, row1.y + 5.0]);
    assert_eq!(n, vec![Notify::Activated(id)], "a flip is passed on");
    let checks = |t: &mut Tree| t.control_mut::<DropList>(id).unwrap().checks();
    assert_eq!(checks(&mut t), Some(0b1_0111), "blue on");
    assert_eq!(t.popup_of(id), Some(popup), "the list stays open");
    let popup_checks = t.control_mut::<DropListPopup>(popup).unwrap().checks();
    assert_eq!(popup_checks, Some(0b1_0111), "its box ticks");
    let row0 = row_rect(rect, 0);
    click(&mut t, [row0.x + 5.0, row0.y + 5.0]);
    assert_eq!(checks(&mut t), Some(0b1_0110), "white off");
    let plain = DropList::new(vec![RichText::plain("A")], TextSource::None, 0);
    assert_eq!(plain.checks(), None);
}

#[test]
fn a_click_outside_or_esc_closes_the_list_without_a_change() {
    let (mut t, id) = tree_with_list();
    click(&mut t, [150.0, 60.0]);
    assert!(t.popup_of(id).is_some());
    assert_eq!(click(&mut t, [900.0, 700.0]), []);
    assert_eq!(t.popup_of(id), None, "outside closes");
    assert_eq!(selected(&mut t, id), 3);
    click(&mut t, [150.0, 60.0]);
    assert!(t.escape(), "Esc is consumed while a list is open");
    assert_eq!(t.popup_of(id), None);
    assert!(!t.escape());
    // A click on the bar while open closes it (a press outside the list).
    click(&mut t, [150.0, 60.0]);
    click(&mut t, [150.0, 60.0]);
    assert_eq!(t.popup_of(id), None);
    assert_eq!(selected(&mut t, id), 3);
}

#[test]
fn list_rows_and_the_selection_rect() {
    // No spacing after the last row (`14n − 2`).
    // The rows' margins (2 above, 2 below).
    assert_eq!(
        list_size(BAR, 4),
        [192.0, 2.0 + 2.0 + 4.0 * 14.0 - 2.0 + 2.0 + 4.0]
    );
    let list = Rect {
        x: 100.0,
        y: 74.0,
        w: 200.0,
        h: 66.0,
    };
    // The client border (4 left, 2 top) and the rows' margins (4, 2): the
    // text starts 8 in, 4 down.
    let row0 = row_rect(list, 0);
    assert_eq!((row0.x, row0.y, row0.w), (108.0, 78.0, 184.0));
    assert_eq!(row_at(list, 4, [150.0, 78.0 + 1.0]), Some(0));
    assert_eq!(row_at(list, 4, [150.0, 78.0 + 3.0 * 14.0 + 1.0]), Some(3));
    assert_eq!(row_at(list, 4, [150.0, 77.0]), None, "the top inset");
    assert_eq!(row_at(list, 4, [105.0, 80.0]), None, "the left inset");
    // Row 12 high, so the selection is 18.
    assert_eq!(
        selection_rect(row0),
        Rect {
            x: 103.0,
            y: 75.0,
            w: 196.0,
            h: 18.0
        }
    );
}

#[test]
fn a_slider_follows_a_drag_through_the_tree() {
    let mut t = Tree::new(scale());
    let r = Rect {
        x: 100.0,
        y: 100.0,
        w: 232.0,
        h: 32.0,
    };
    let root = t.root();
    let id = t.add(
        root,
        crate::game::FrameSpec::new(r, Box::new(Slider::new(0.0))),
    );
    let at = |t: &mut Tree, p: [f32; 2], pressed: Option<bool>| {
        t.input(crate::game::GameInput::PointerMoved(p));
        if let Some(pressed) = pressed {
            t.input(crate::game::GameInput::PointerButton {
                pos: p,
                primary: true,
                pressed,
            });
        }
    };
    // Grab the thumb 10 units in, drag 100 right: half of 200 travel.
    at(&mut t, [110.0, 116.0], Some(true));
    at(&mut t, [210.0, 116.0], None);
    assert_eq!(t.control_mut::<Slider>(id).unwrap().value(), 0.5);
    // Dragging far outside clamps; the capture holds.
    at(&mut t, [900.0, 500.0], None);
    assert_eq!(t.control_mut::<Slider>(id).unwrap().value(), 1.0);
    at(&mut t, [900.0, 500.0], Some(false));
    at(&mut t, [100.0, 116.0], None);
    assert_eq!(
        t.control_mut::<Slider>(id).unwrap().value(),
        1.0,
        "released"
    );
}

#[test]
fn check_box_click_toggles_and_disabled_ignores() {
    let s = scale();
    let mut b = CheckBox::new(RichText::plain("SSAO"), TextSource::None, false);
    let view = FrameView::new(FrameId(4), BAR, &s);
    let seq = [
        FrameEvent::Enter,
        FrameEvent::Press([1.0, 1.0]),
        FrameEvent::Release { inside: true },
    ];
    let got: Vec<_> = seq.iter().filter_map(|&e| b.event(&view, e)).collect();
    assert_eq!(got, vec![Notify::CheckedOn(FrameId(4))]);
    assert!(b.checked());
    let got: Vec<_> = seq.iter().filter_map(|&e| b.event(&view, e)).collect();
    assert_eq!(got, vec![Notify::CheckedOff(FrameId(4))]);
    let off = FrameView {
        enabled: false,
        ..FrameView::new(FrameId(4), BAR, &s)
    };
    assert!(seq.iter().all(|&e| b.event(&off, e).is_none()));
    assert!(!b.checked());
}

#[test]
fn slider_value_clamps_and_tracks_the_grab() {
    let r = Rect {
        x: 0.0,
        y: 0.0,
        w: 232.0,
        h: 32.0,
    };
    // 200 units of travel.
    assert_eq!(value_at(r, -50.0, 0.0), 0.0);
    assert_eq!(value_at(r, 500.0, 0.0), 1.0);
    assert_eq!(value_at(r, 100.0, 0.0), 0.5);
    let mut s = Slider::new(7.0);
    assert_eq!(s.value(), 1.0, "construction clamps");
    s.set_value(0.25);
    // Grab the thumb 10 units into it: dragging keeps that offset.
    s.press(r, [50.0 + 10.0, 16.0]);
    assert_eq!(s.value(), 0.25);
    s.drag(r, [110.0, 16.0]);
    assert_eq!(s.value(), 0.5);
    s.release();
    s.drag(r, [0.0, 16.0]);
    assert_eq!(s.value(), 0.5, "no drag after release");
    // A press on the track centres the thumb on the pointer.
    s.press(r, [216.0, 16.0]);
    assert_eq!(s.value(), 1.0);
    assert_eq!(thumb_rect(r, 1.0).x, 200.0);
    assert_eq!(track_rect(r).y, 8.0);
}

#[test]
fn check_cells_follow_the_client_table() {
    assert_eq!(check_cell(true, false, false), 0);
    assert_eq!(check_cell(true, false, true), 1);
    assert_eq!(check_cell(true, true, false), 2);
    assert_eq!(check_cell(true, true, true), 3);
    assert_eq!(check_cell(false, true, true), 4);
    assert_eq!(check_cell(false, false, false), 5);
    let (g, t) = check_rects(Rect {
        x: 10.0,
        y: 0.0,
        w: 200.0,
        h: 25.0,
    });
    // Glyph 18, gap 4.
    assert_eq!((g.x, g.y, g.w), (10.0, 3.5, 18.0));
    assert_eq!((t.x, t.w), (32.0, 178.0));
}

#[test]
fn dialog_icons_follow_the_client_table() {
    let icon = |large, cell| Some(DialogIcon { large, cell });
    assert_eq!(dialog_icon(0), icon(true, 20));
    assert_eq!(dialog_icon(3), icon(true, 2));
    assert_eq!(dialog_icon(11), icon(false, 0));
    assert_eq!(dialog_icon(16), icon(true, 0));
    assert_eq!(dialog_icon(28), icon(false, 16));
    assert_eq!(dialog_icon(12), None, "bit 12 clear");
    assert_eq!(dialog_icon(27), None, "0x1b: a skill image, not a cell");
    assert_eq!(dialog_icon(29), None);
}

#[test]
fn dialog_button_icons_sit_inside_the_border_and_labels_follow_them() {
    let r = Rect {
        x: 10.0,
        y: 20.0,
        w: 300.0,
        h: DIALOG_BUTTON_HEIGHT,
    };
    let m = DIALOG_OUTLINE_INSET;
    let inner = Rect {
        x: r.x + m,
        y: r.y + m,
        w: r.w - 2.0 * m,
        h: r.h - 2.0 * m,
    };
    let within = |i: Rect| {
        i.x >= inner.x - 1e-3
            && i.y >= inner.y - 1e-3
            && i.x + i.w <= inner.x + inner.w + 1e-3
            && i.y + i.h <= inner.y + inner.h + 1e-3
    };
    let mut columns = Vec::new();
    for kind in [0, 13, 3] {
        let (icon, text) = dialog_button_rects(r, dialog_icon(kind));
        let icon = icon.unwrap();
        let (icon_mid, button_mid) = (icon.y + icon.h / 2.0, r.y + r.h / 2.0);
        assert!((icon_mid - button_mid).abs() <= 0.5, "{kind}: {icon:?}");
        assert!(within(icon), "{kind}: {icon:?} outside {inner:?}");
        columns.push(text.x - r.x);
    }
    // Each label starts after its own icon and the gap: 32, 16, 32.
    let after = |size: Unit| m + size + DIALOG_ICON_GAP;
    assert_eq!(columns, [after(32.0), after(16.0), after(32.0)]);
    assert_eq!(dialog_button_rects(r, None).0, None);
}

#[test]
fn dialog_button_clicks_on_release() {
    let s = scale();
    let mut b = DialogButton::new(RichText::plain("Farewell."), TextSource::None, 13);
    let view = FrameView::new(FrameId(9), BAR, &s);
    let got: Vec<_> = [
        FrameEvent::Enter,
        FrameEvent::Press([1.0, 1.0]),
        FrameEvent::Release { inside: true },
    ]
    .iter()
    .filter_map(|&e| b.event(&view, e))
    .collect();
    assert_eq!(got, vec![Notify::Activated(FrameId(9))]);
    assert_eq!(b.icon(), dialog_icon(13));
}

#[test]
fn list_rows_are_all_one_colour_and_their_text_uses_the_list_inset() {
    // The list's selected row takes `ROW_COLOURS[2]`, even disabled;
    // the rest are one colour.
    assert_eq!(row_colour(true, true), ROW_COLOURS[2]);
    assert_eq!(row_colour(true, false), ROW_COLOURS[0]);
    assert_eq!(row_colour(false, true), ROW_COLOURS[2]);
    assert_eq!(row_colour(false, false), ROW_COLOURS[1]);
}

#[test]
fn a_narrow_bar_keeps_its_text_out_of_the_arrow() {
    let s = scale();
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let list = DropList::new(
        vec![RichText::plain("Monitor Refresh Rate")],
        TextSource::None,
        0,
    );
    let bar = Rect {
        x: 100.0,
        y: 50.0,
        w: 70.0,
        h: 32.0,
    };
    let window = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut out = DrawList::new(s.to_device(window));
    let view = FrameView {
        clip: window,
        ..FrameView::new(FrameId(3), bar, &s)
    };
    list.draw(&view, &mut out, &mut res);
    let arrow_left = bar.x + bar.w - DROP_BAR_BORDER[2];
    let text: Vec<_> = out
        .draws()
        .iter()
        .filter(|d| !matches!(d.mesh.texture_id, egui::epaint::TextureId::User(0)))
        .filter(|d| d.clip.w < window.w)
        .collect();
    assert!(!text.is_empty(), "the label draws");
    for d in text {
        assert!(
            d.clip.x + d.clip.w <= arrow_left + 1.0,
            "{:?} crosses {arrow_left}",
            d.clip
        );
    }
}

#[test]
fn the_open_list_draws_no_fill_under_its_rows() {
    // The client draws only the body template: no quad of Eden's own under it.
    let s = scale();
    let (mut t, id) = tree_with_list();
    let popup = t.control_mut::<DropList>(id).unwrap().popup(id);
    let list = Rect {
        x: 104.0,
        y: 69.0,
        w: 192.0,
        h: 60.0,
    };
    let mut res = crate::game::test_support::resources();
    let mut out = DrawList::new(crate::game::DeviceRect {
        x: 0.0,
        y: 0.0,
        w: 1280.0,
        h: 800.0,
    });
    popup.draw(&FrameView::new(FrameId(9), list, &s), &mut out, &mut res);
    assert!(
        out.draws()
            .iter()
            .all(|d| d.mesh.texture_id != crate::game::WHITE.texture_id()),
        "no untextured fill quad"
    );
}

#[test]
fn the_store_panel_draws_its_banner_cell_and_its_button_clicks() {
    let mut t = Tree::new(scale());
    let root = t.root();
    let at = Rect::new(900.0, 25.0, STORE_PROMO_SIZE[0], STORE_PROMO_SIZE[1]);
    let ids = build_store_promo(&mut t, root, at, XUNLAI_STORAGE);
    // Creation order: title, subtitle, button.
    assert_eq!(t.children(ids.frame), [ids.title, ids.subtitle, ids.button]);
    let [title, subtitle, button] = store_promo_rects(STORE_PROMO_SIZE, 12.0, |i, room| match i {
        2 => [120.0, 32.0],
        _ => [room[0], 12.0],
    });
    assert!(title.y + title.h <= subtitle.y && subtitle.y + subtitle.h <= button.y);
    assert_eq!(button.y + button.h, STORE_PROMO_SIZE[1] - STORE_MARGIN);
    // The banner: offset {6, 0}, extent {244, 256} of a 256 sheet.
    let mut res = crate::game::test_support::resources();
    res.insert_image(crate::game::UiImage {
        file_id: XUNLAI_STORAGE.art.file_id,
        width: 256,
        height: 256,
        rgba: std::sync::Arc::from(vec![7_u8; 256 * 256 * 4]),
    });
    let s = scale();
    let mut out = DrawList::new(s.to_device(Rect::new(0.0, 0.0, 1280.0, 800.0)));
    StorePromo::new(XUNLAI_STORAGE.art).draw(
        &FrameView::new(ids.frame, at, &s),
        &mut out,
        &mut res,
    );
    let us: Vec<f32> = out.draws()[0]
        .mesh
        .vertices
        .iter()
        .map(|v| v.uv.x)
        .collect();
    let lo = us.iter().copied().fold(f32::MAX, f32::min);
    let hi = us.iter().copied().fold(f32::MIN, f32::max);
    assert_eq!((lo, hi), (6.5 / 256.0, 249.5 / 256.0));
    // Enter Store: a click is `Activated(button)`, the screen's Purchase.
    let b = t.abs_rect(ids.button).unwrap();
    let notes = click(&mut t, [b.x + 5.0, b.y + 5.0]);
    assert_eq!(notes, vec![Notify::Activated(ids.button)]);
}

#[test]
fn client_string_items_and_labels_are_asked_for_by_id() {
    use eden_client::ui_strings::StringKey;
    let s = scale();
    let mut res = crate::game::test_support::resources();
    let mut out = DrawList::new(crate::game::DeviceRect {
        x: 0.0,
        y: 0.0,
        w: 1280.0,
        h: 800.0,
    });
    // `Sort`'s three items: the bar asks for the
    // shown one, the open list for the other rows (a key is asked once).
    let ids = [0x846d, 0x846f, 0x87cf];
    let list = DropList::new(
        ids.iter().map(|&id| LabelText::client(id)).collect(),
        TextSource::Authored(ids[0]),
        1,
    );
    list.draw(&FrameView::new(FrameId(3), BAR, &s), &mut out, &mut res);
    assert_eq!(res.strings().drain_requests(), vec![StringKey::Id(0x846f)]);
    let popup = list.popup(FrameId(3));
    let rows = list_rect(BAR, list_size(BAR, 3), false);
    popup.draw(&FrameView::new(FrameId(4), rows, &s), &mut out, &mut res);
    let mut asked = res.strings().drain_requests();
    asked.sort_by_key(|k| k.id());
    assert_eq!(asked, vec![StringKey::Id(ids[0]), StringKey::Id(ids[2])]);
    // A check box's label, as the login screen's remember boxes want.
    let check = CheckBox::new(LabelText::client(0xb2), TextSource::Authored(0xb2), false);
    check.draw(&FrameView::new(FrameId(5), BAR, &s), &mut out, &mut res);
    assert_eq!(res.strings().drain_requests(), vec![StringKey::Id(0xb2)]);
}

#[test]
fn dialog_button_outline_text_and_icon_follow_hover() {
    let icon = dialog_icon(0);
    assert_eq!(
        dialog_button_look(icon, false),
        (Some(DIALOG_OUTLINE), 3, Some(20))
    );
    assert_eq!(
        dialog_button_look(icon, true),
        (Some(DIALOG_OUTLINE_HOVER), 5, Some(21))
    );
    assert_eq!(dialog_button_look(None, true).2, None);
}

/// A list that fits below opens below; one that
/// does not opens above when it fits there; one that fits neither side is
/// cut to the side with more room. Fails when the list always takes its full
/// height below.
#[test]
fn a_list_is_placed_within_the_screen() {
    let bar = Rect::new(0.0, 500.0, 200.0, 32.0);
    assert_eq!(
        list_place(bar, [192.0, 100.0], 800.0),
        ([192.0, 100.0], false)
    );
    assert_eq!(
        list_place(bar, [192.0, 400.0], 800.0),
        ([192.0, 400.0], true)
    );
    let (size, above) = list_place(bar, [192.0, 900.0], 800.0);
    assert!(above && (size[1] - 505.0).abs() < 1e-3, "{size:?}");
    let low = Rect::new(0.0, 100.0, 200.0, 32.0);
    let (size, above) = list_place(low, [192.0, 900.0], 800.0);
    assert!(!above && (size[1] - 673.0).abs() < 1e-3, "{size:?}");
}
