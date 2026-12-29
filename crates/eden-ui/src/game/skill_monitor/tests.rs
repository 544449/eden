//! The skill monitor's rows.

use super::*;

#[test]
fn a_monitor_row_puts_the_icon_square_left() {
    // The bar is its native height, centred, right of the icon.
    let (icon, bar) = MonitorFrame::split(Rect::new(0.0, 0.0, 224.0, 32.0), 14.0);
    assert_eq!(icon, Rect::new(0.0, 0.0, 32.0, 32.0));
    assert_eq!(bar, Rect::new(32.0, 9.0, 192.0, 14.0));
}

fn row(skill: u32, boost_row: bool) -> (RowView, TextSlot) {
    let view = RowView {
        skill: SkillId(skill),
        icon: None,
        border_cell: 0,
        name: 0,
        fraction: 0.0,
        skin: EntrySkin::Casting,
        alpha: 1.0,
        boost_row,
        flash: 0.0,
    };
    (view, TextSlot::new(StringKey::Id(0)))
}

/// A press names the topmost row under it (the newest; an instant row sits at
/// `(s/2, s/2)`), and a press off every row names none.
#[test]
fn a_monitor_press_names_the_topmost_row_under_it() {
    use crate::game::scale::{ScaleInputs, UiScale, UiScaleLevel};
    let scale = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &crate::game::test_support::heights(),
        [800, 600],
    );
    let view = FrameView::new(FrameId(3), Rect::new(400.0, 54.0, 224.0, 32.0), &scale);
    let mut m = MonitorFrame {
        rows: vec![row(1, false), row(2, true)],
        pressed: None,
        size: Some([224.0, 32.0]),
    };
    // Inside both rows: the newer (instant) one.
    assert_eq!(
        m.event(&view, FrameEvent::Press([20.0, 20.0])),
        Some(Notify::Activated(FrameId(3)))
    );
    assert_eq!(m.pressed, Some(SkillId(2)));
    // The warmup row alone (left of the instant row's `x + 16`).
    let _ = m.event(&view, FrameEvent::Press([4.0, 4.0]));
    assert_eq!(m.pressed, Some(SkillId(1)));
    // Below both: nothing.
    assert_eq!(m.event(&view, FrameEvent::Press([4.0, 60.0])), None);
    assert_eq!(m.pressed, None);
    assert_eq!(m.event(&view, FrameEvent::Enter), None);
}

/// With only a boost (instant) row the frame grows to cover it, the
/// row's far corner is pressed through the tree, and the frame's empty
/// top-left lets the press reach the world (no frame under it).
/// **Fails if** the frame keeps its warmup size (the corner misses) or
/// claims every point (the empty corner swallows the press).
#[test]
fn a_boost_rows_whole_area_is_the_monitors_and_its_empty_corner_is_not() {
    use super::super::{GameInput, ScaleInputs, Tree, UiScale, UiScaleLevel};
    let heights = crate::game::test_support::heights();
    let scale = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights,
        [1280, 800],
    );
    let mut tree = Tree::new(scale);
    let monitor = MonitorWindow::open(&mut tree);
    let (boost, _) = row(7, true);
    monitor.sync(&mut tree, &[boost]);
    let r = tree.abs_rect(monitor.rows).expect("placed");
    let [w, h] = MONITOR_SIZE;
    let half = w.min(h) * 0.5;
    assert_eq!((r.w, r.h), (w + half, h + half), "room for a boost row");
    let at = |x: f32, y: f32| {
        let d = scale.to_device(Rect::new(x, y, 0.0, 0.0));
        [d.x, d.y]
    };
    // The boost row's bottom-right corner, past the warmup size.
    let corner = at(r.x + w + half - 2.0, r.y + h + half - 2.0);
    let notifies = tree.input(GameInput::PointerButton {
        pos: corner,
        primary: true,
        pressed: true,
    });
    assert!(
        notifies.contains(&Notify::Activated(monitor.rows)),
        "{notifies:?}"
    );
    assert_eq!(
        monitor.pressed(&mut tree, Notify::Activated(monitor.rows)),
        Some(SkillId(7))
    );
    let _ = tree.input(GameInput::PointerButton {
        pos: corner,
        primary: true,
        pressed: false,
    });
    assert!(
        !tree.frame_under([r.x + 2.0, r.y + 2.0]),
        "the empty corner is the world's"
    );
}

/// A resized monitor's rows take its rectangle: the icon is as high as the
/// rectangle, a boost row half a row further. **Fails if** the rows keep
/// their default size.
#[test]
fn a_resized_monitors_icon_is_as_high_as_its_rectangle() {
    use super::super::layout::{FramePosition, frame_flags};
    let mut tree = crate::game::test_support::tree([1280, 800]);
    let monitor = MonitorWindow::open(&mut tree);
    let screen = tree.content_size(tree.root());
    let placed = Rect::new(100.0, 60.0, 400.0, 80.0);
    tree.set_position(
        monitor.frame,
        FramePosition::from_rect(placed, screen, frame_flags::LEFT | frame_flags::TOP),
    );
    monitor.sync(&mut tree, &[row(1, false).0, row(2, true).0]);
    let frame = tree.abs_rect(monitor.rows).expect("placed");
    let base = tree
        .control_mut::<MonitorFrame>(monitor.rows)
        .expect("the rows")
        .base(frame);
    let (icon, _) = MonitorFrame::split(MonitorFrame::row_rect(base, false), 14.0);
    assert_eq!(icon, Rect::new(100.0, 60.0, 80.0, 80.0));
    let (boost, _) = MonitorFrame::split(MonitorFrame::row_rect(base, true), 14.0);
    assert_eq!(boost, Rect::new(140.0, 100.0, 80.0, 80.0));
}

/// A monitor row's skill name is placed by the face's cap band
/// (`text::ink_centring`), as the toolbox's buttons are, not by the face's line
/// box, which left it high on its bar: with a face whose capitals stand high in
/// the line, the name draws lower than the line box would put it, by the cap
/// band's offset. Fails without `ink_centring` in `draw_row`.
#[test]
fn a_monitor_rows_name_is_centred_on_its_bar_by_its_cap_band() {
    use crate::game::text::{self, LayoutFlags, TextRequest, effect};
    use crate::game::{DrawList, FrameId, FrameView, ScaleInputs, UiScale, UiScaleLevel};
    use eden_client::ui_art::{UiGlyph, UiGlyphFace};
    use std::sync::Arc;
    let mut res = crate::game::test_support::resources();
    // Capitals 8 tall from row 1 of a 16-high cell (room for descenders).
    let glyphs = ('!'..='~')
        .map(|ch| {
            let g = UiGlyph {
                atlas: [0, 0, 5, 8],
                bearing_y: 1,
                advance: 5,
                kern_left: [0; 4],
                kern_width: [5; 4],
                kerned: false,
            };
            (ch, g)
        })
        .collect();
    let face = Arc::new(UiGlyphFace {
        language: 0,
        size_step: 0,
        face: 0,
        extra_scale: 1.0,
        cell_height: 16,
        letter_spacing: 1,
        space_gap: 3,
        atlas_size: [8, 8],
        coverage: Arc::from(vec![255_u8; 64]),
        glyphs,
    });
    for f in 0..8 {
        res.insert_face(0, 0, f, Arc::clone(&face));
    }
    let scale = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &crate::game::test_support::heights(),
        [1280, 800],
    );
    let base = Rect::new(100.0, 100.0, 224.0, 32.0);
    let (row, _) = row(1, false);
    let key = StringKey::Eden {
        text: eden_client::eden_text::EdenText::RerollTitle,
        num: None,
    };
    let name = TextSlot::new(key);
    let view = FrameView::new(FrameId(3), base, &scale);
    let screen = scale.to_device(Rect::new(0.0, 0.0, 1280.0, 800.0));
    let mut out = DrawList::recording(screen);
    for _ in 0..2 {
        MonitorFrame::draw_row(&row, &name, base, &view, &mut out, &mut res);
    }
    let drawn = out
        .take_text_inks()
        .last()
        .map(|i| i.visible)
        .expect("drawn");
    // The same name by the line box alone.
    let bar_h = crate::game::screens::char_select::text_height(u32::MAX, &scale) + 2.0;
    let (_, bar) = MonitorFrame::split(base, bar_h);
    let rich = eden_client::ui_art::RichText::from_text("Reroll");
    let req = TextRequest {
        text: &rich,
        rect: bar,
        style: u32::MAX,
        extra_effects: effect::SOFT_SHADOW,
        colour: Some([0xf0; 4]),
        flags: LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots: &[],
        frame: FrameId(3),
        generation: 0,
    };
    let [_, dy] = text::ink_centring(&mut res, &req, &scale);
    assert!(dy > 0.5, "the face's caps stand high: {dy}");
    let mut plain = DrawList::recording(screen);
    let _ = text::frame_text(&mut plain, &mut res, &req, &view);
    let line_box = plain
        .take_text_inks()
        .last()
        .map(|i| i.visible)
        .expect("drawn");
    let moved = drawn.y - line_box.y;
    assert!(
        (moved - dy * scale.px_per_unit).abs() <= 1.0,
        "moved {moved} px, the cap band asks {dy}"
    );
}
