//! Windows that resize as their source does: GWToolbox's Alcohol, Favor and
//! Title Tracker widgets resize both ways (`window_styles::GWTB`, down to
//! `ImGui`'s 32-px least size) and draw in their frame's rect; the Templates
//! Load / Save / Manage dialogs take their client rows, at least their design
//! size, and their list takes what a grip drag adds.

#![allow(clippy::unwrap_used, reason = "test fixtures")]

use super::alcohol::{AlcoholView, AlcoholWidget};
use super::favor::{FavorValue, FavorView, FavorWidget};
use super::templates::{Dialog, TYPE_EQUIPMENT, TYPE_SKILL, TemplatesDialog};
use super::title_track::TitleTrackWidget;
use super::toolbox::drag_grip;
use super::{FrameId, Tree};

fn tree() -> Tree {
    crate::game::test_support::tree([1280, 1024])
}

/// The widest child of `window`.
fn widest(t: &Tree, window: FrameId) -> f32 {
    t.children(window)
        .iter()
        .filter_map(|&c| t.rect(c))
        .map(|r| r.w)
        .fold(0.0, f32::max)
}

/// Each widget: both axes, a grip drag grows it, the least size holds.
/// Fails when a widget is left at `resizable: [false, false]`.
#[test]
fn the_gwtoolbox_widgets_resize_both_ways() {
    let mut t = tree();
    let alcohol = AlcoholWidget::open(
        &mut t,
        &AlcoholView {
            timer: "1:00".to_owned(),
        },
    )
    .frame;
    let favor = FavorWidget::open(
        &mut t,
        &FavorView {
            label: None,
            value: FavorValue::Plain("3/20".to_owned()),
            text_px: super::favor::TEXT_PX,
            colour: [0xff; 4],
        },
    )
    .frame;
    let titles = TitleTrackWidget::open(&mut t, &[], 16.0).frame;
    for (name, id) in [("alcohol", alcohol), ("favor", favor), ("titles", titles)] {
        t.raise_top_level(id);
        // Room on screen to grow (the grip stops at its edge).
        let r = t.rect(id).unwrap();
        t.set_rect(id, super::Rect::new(100.0, 100.0, r.w, r.h));
        assert_eq!(t.resizable(id), [true, true], "{name}");
        let [r0, r1] = drag_grip(&mut t, id, [60.0, 40.0]);
        assert!((r1.w - r0.w - 60.0).abs() < 1e-3, "{name}: {r1:?}");
        assert!((r1.h - r0.h - 40.0).abs() < 1e-3, "{name}: {r1:?}");
        let [_, small] = drag_grip(&mut t, id, [-2000.0, -2000.0]);
        assert!(
            small.w >= 32.0 - 1e-3 && small.h >= 32.0 - 1e-3,
            "{name}: {small:?}"
        );
    }
}

/// Load / Save / Manage (made-up rows, both axes): never below the design;
/// after a grip drag `follow_resize` lays the list out again 100 wider.
/// Code takes its own row (fixed in the client's table: the retail check
/// in `window_styles`). Fails when the layout comes from the design size alone
/// (the list keeps its width) or `follow_resize` is a no-op.
#[test]
fn the_template_dialogs_resize_and_their_list_follows() {
    for (dialog, kind) in [
        (Dialog::Load, TYPE_SKILL),
        (Dialog::Save, TYPE_EQUIPMENT),
        (Dialog::Manage, TYPE_SKILL),
    ] {
        let mut t = tree();
        let d = TemplatesDialog::open(&mut t, dialog, kind, 0);
        let id = d.window();
        assert_eq!(t.resizable(id), [true, true], "{dialog:?}");
        let before = widest(&t, id);
        let [r0, r1] = drag_grip(&mut t, id, [100.0, 60.0]);
        assert!((r1.w - r0.w - 100.0).abs() < 1e-3, "{dialog:?}: {r1:?}");
        d.follow_resize(&mut t);
        let after = widest(&t, id);
        assert!(
            (after - before - 100.0).abs() < 1e-3,
            "{dialog:?}: {before} -> {after}"
        );
        let [_, small] = drag_grip(&mut t, id, [-2000.0, -2000.0]);
        assert_eq!(
            [small.w, small.h],
            [r0.w, r0.h],
            "{dialog:?}: the design is the least"
        );
    }
    let mut t = tree();
    let code = TemplatesDialog::open(&mut t, Dialog::Code, TYPE_SKILL, 0);
    assert_eq!(
        t.resizable(code.window()),
        super::window_styles::dialog(0x43).resizable()
    );
}
