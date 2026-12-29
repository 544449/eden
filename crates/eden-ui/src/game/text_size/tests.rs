#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    clippy::many_single_char_names,
    reason = "test fixtures"
)]

use std::sync::Arc;

use eden_client::options::TimerPrefs;
use eden_client::ui_art::{UiGlyph, UiGlyphFace};

use super::*;
use crate::game::line_widget::{HEALTH_RECT, LineWidget};
use crate::game::notepad::NotepadWindow;
use crate::game::scale::{ScaleInputs, UiScaleLevel};
use crate::game::timer_widget::{TIMER_RECT, TimerWidget};
use crate::game::widgets::countdown::{Format, StepCache};
use crate::game::widgets::edit_box::EditBox;
use crate::game::{DrawList, FrameId, Rect, Tree};

/// The largest step faced (`countdown`'s `MAX_EXTRA_STEPS`).
const STEPS: i32 = 16;

fn scale() -> UiScale {
    UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &crate::game::test_support::heights(),
        [1280, 800],
    )
}

/// Faces whose cell grows 4 px a step (step 0: 10 px) and whose glyphs are
/// as tall as the cell less 2: a size picks a step, and the step shows in
/// the ink.
fn res() -> Resources {
    let mut res = crate::game::test_support::resources();
    let base = scale().text_step();
    for step in 0..=STEPS {
        let cell = 10 + 4 * u16::try_from(step).unwrap();
        let h = u32::from(cell - 2);
        let glyph = UiGlyph {
            atlas: [0, 0, 5, u16::try_from(h).unwrap()],
            bearing_y: 0,
            advance: 5,
            kern_left: [0; 4],
            kern_width: [5; 4],
            kerned: false,
        };
        let face = Arc::new(UiGlyphFace {
            language: 0,
            size_step: u32::try_from(step).unwrap(),
            face: 0,
            extra_scale: 1.0,
            cell_height: cell,
            letter_spacing: 1,
            space_gap: 3,
            atlas_size: [8, h],
            coverage: Arc::from(vec![255_u8; 8 * h as usize]),
            glyphs: ('!'..='~').map(|c| (c, glyph)).collect(),
        });
        for f in 0..8 {
            res.insert_face(0, base + step, f, Arc::clone(&face));
        }
    }
    res
}

/// Each frame's ink height, device px (`Tree::paint_text_inks`).
fn ink(tree: &mut Tree, res: &mut Resources, frame: FrameId) -> f32 {
    tree.paint_text_inks(res)
        .iter()
        .filter(|i| i.frame == frame)
        .map(|i| i.visible.h)
        .fold(0.0, f32::max)
}

/// Each line of a qol widget draws at its own GWToolbox
/// size, the line taking the size plus the item spacing; "not drawn" takes
/// no room and no ink; a new size restacks at once. Catches a line drawn in the
/// frame's style whatever its size, or a size read only at open.
#[test]
fn a_qol_widgets_lines_draw_at_their_sizes() {
    let mut res = res();
    let mut t = Tree::new(scale());
    let mut w = LineWidget::new(HEALTH_RECT, "QolHealth");
    w.set(
        &mut t,
        &["Health".to_owned(), "50%".to_owned(), "1/2".to_owned()],
    );
    w.set_sizes(&mut t, &[16, 48, 24]);
    let [a, b, c] = [w.lines[0], w.lines[1], w.lines[2]];
    let (small, big) = (ink(&mut t, &mut res, a), ink(&mut t, &mut res, b));
    assert!(
        small > 0.0 && big > 2.0 * small,
        "16 px {small}, 48 px {big}"
    );
    let h = |t: &Tree, f| t.rect(f).unwrap().h;
    assert_eq!((h(&t, a), h(&t, b)), (20.0, 52.0));
    assert_eq!(t.rect(c).unwrap().y, 72.0, "stacked under both");
    w.set_sizes(&mut t, &[48, NOT_DRAWN, 24]);
    let swapped = ink(&mut t, &mut res, a);
    assert!((swapped - big).abs() < 0.5, "live: {swapped} vs {big}");
    assert_eq!(ink(&mut t, &mut res, b), 0.0, "not drawn");
    assert_eq!(h(&t, b), 0.0);
    assert_eq!(t.rect(c).unwrap().y, 52.0);
}

/// The Timer's lines take their sizes as the qol widgets do.
/// Catches the timer lines left in the frame's style.
#[test]
fn a_timer_widgets_lines_draw_at_their_sizes() {
    let mut res = res();
    let mut t = Tree::new(scale());
    let mut w = TimerWidget::new(TIMER_RECT, "TimerWidget");
    let white = [0xff; 4];
    w.set(
        &mut t,
        &[("0:12:34".to_owned(), white), ("Urgoz 7".to_owned(), white)],
    );
    w.set_sizes(&mut t, &[48, 16]);
    let body = w.body_frame().unwrap();
    let lines: Vec<FrameId> = t.children(body).to_vec();
    let (big, small) = (
        ink(&mut t, &mut res, lines[0]),
        ink(&mut t, &mut res, lines[1]),
    );
    assert!(
        small > 0.0 && big > 2.0 * small,
        "48 px {big}, 16 px {small}"
    );
    assert_eq!(t.rect(lines[1]).unwrap().y, 52.0);
}

/// A line widget's line grows with the interface: its ink and its height in
/// device px keep their share of the interface's factor (same in frame units).
/// Catches the old fixed device px.
#[test]
fn a_line_widgets_lines_grow_with_the_interface() {
    let mut res = res();
    let mut draw = |level| {
        let s = UiScale::new(
            ScaleInputs::desktop(level),
            &crate::game::test_support::heights(),
            [1280, 800],
        );
        let chrome = s.chrome;
        let mut t = Tree::new(s);
        let mut w = LineWidget::new(HEALTH_RECT, "QolHealth");
        w.set(&mut t, &["50%".to_owned()]);
        w.set_sizes(&mut t, &[24]);
        let line = w.lines[0];
        let h = t.rect(line).unwrap().h;
        (ink(&mut t, &mut res, line) / chrome, h)
    };
    let (normal, normal_h) = draw(UiScaleLevel::Normal);
    let (larger, larger_h) = draw(UiScaleLevel::Level4);
    assert!(normal > 0.0, "drawn");
    assert!(
        (larger / normal - 1.0).abs() < 0.2,
        "ink over the factor: {normal} vs {larger}"
    );
    assert!(
        (larger_h - normal_h).abs() < 0.01,
        "{normal_h} vs {larger_h}"
    );
}

/// The Notepad's text grows with the interface as the line widgets' does: its
/// ink over the interface's factor is the same at Normal and Level4. Catches
/// the old fixed device px.
#[test]
fn the_notepads_text_grows_with_the_interface() {
    let mut res = res();
    let mut draw = |level| {
        let s = UiScale::new(
            ScaleInputs::desktop(level),
            &crate::game::test_support::heights(),
            [1280, 800],
        );
        let chrome = s.chrome;
        let mut t = Tree::new(s);
        let mut notes = eden_client::qol::notepad::Notes::default();
        notes.add("", None);
        notes.tabs[0].text = "a note".encode_utf16().collect();
        let w = NotepadWindow::open(&mut t, "Notepad", notes, 0);
        w.set_text_px(&mut t, 24);
        ink(&mut t, &mut res, w.edit) / chrome
    };
    let normal = draw(UiScaleLevel::Normal);
    let level4 = draw(UiScaleLevel::Level4);
    assert!(normal > 0.0, "drawn");
    assert!(
        (level4 / normal - 1.0).abs() < 0.2,
        "ink over the factor: {normal} vs {level4}"
    );
}

/// The Notepad's text draws at its size, changed live. Catches the edit drawing
/// in the frame's style whatever its size.
#[test]
fn the_notepads_text_draws_at_its_size() {
    let mut res = res();
    let mut t = Tree::new(scale());
    let mut notes = eden_client::qol::notepad::Notes::default();
    notes.add("", None);
    notes.tabs[0].text = "a note".encode_utf16().collect();
    let w = NotepadWindow::open(&mut t, "Notepad", notes, 0);
    w.set_text_px(&mut t, 16);
    let small = ink(&mut t, &mut res, w.edit);
    w.set_text_px(&mut t, 48);
    let big = ink(&mut t, &mut res, w.edit);
    assert!(
        small > 0.0 && big > 2.0 * small,
        "16 px {small}, 48 px {big}"
    );
    assert!(t.control_mut::<EditBox>(w.edit).is_some());
}

/// The skill fill takes the long / medium /
/// short colours set; the countdown draws four outline copies while the
/// outline colour has alpha, none without; the slot overlay carries the
/// prefs' colours. Catches the fixed colours back, or the outline drawn at
/// alpha 0 (or never).
#[test]
fn the_skill_bar_takes_its_colours() {
    use eden_client::qol::colour::{SkillColours, rgba};
    let c = SkillColours {
        long: 0x1122_3344,
        short: 0x5566_7788,
        ..SkillColours::default()
    };
    assert_eq!(
        countdown::uptime_colour(9_000, 5_000, 2_500, &c),
        rgba(c.long)
    );
    let near_zero = countdown::uptime_colour(1, 5_000, 2_500, &c);
    assert!(near_zero[3].abs_diff(0x55) <= 1, "{near_zero:?}");
    let mut res = res();
    let s = scale();
    let icon = Rect::new(100.0, 100.0, 64.0, 64.0);
    let inks = |res: &mut Resources, outline: [u8; 4]| {
        let mut list = DrawList::recording(s.to_device(Rect::new(0.0, 0.0, 1280.0, 800.0)));
        let view = FrameView::new(FrameId(3), icon, &s);
        let label = ("12".to_owned(), 12);
        let text = countdown::SkillText {
            label: &label,
            px: 24,
            colours: [0xff; 4],
            outline,
        };
        countdown::draw_skill(&mut list, res, &view, icon, &text, &StepCache::default());
        list.take_text_inks().len()
    };
    let plain = inks(&mut res, [0; 4]);
    assert_eq!(inks(&mut res, [0, 0, 0, 0xff]), plain * 5);
    let mut prefs = eden_client::options::OptionsPrefs::new();
    prefs.set(
        eden_client::options::PrefId::Eden(eden_client::options::EdenPref::SkillColourBorder),
        0x0102_0304,
    );
    let overlay = crate::game::skillbar::slot::SlotOverlay::from_prefs(&prefs.timers(), 0);
    assert_eq!(overlay.colours.border, 0x0102_0304);
}

/// The effect monitor's countdown takes `font_effects`, clamped to
/// 16–48 as `LoadSettings` does. Catches the old fixed 18 px.
#[test]
fn the_effect_countdown_draws_at_its_size() {
    let mut res = res();
    let s = scale();
    let icon = Rect::new(100.0, 100.0, 300.0, 300.0);
    let draw = |res: &mut Resources, px: u32| {
        let mut list = DrawList::recording(s.to_device(Rect::new(0.0, 0.0, 1280.0, 800.0)));
        let view = FrameView::new(FrameId(3), icon, &s);
        let cache = StepCache::default();
        let label = ("12".to_owned(), 12);
        countdown::draw_effect(&mut list, res, &view, icon, &label, px, None, &cache);
        list.take_text_inks()
            .iter()
            .map(|i| i.visible.h)
            .fold(0.0, f32::max)
    };
    let (small, big) = (draw(&mut res, 16), draw(&mut res, 48));
    assert!(
        small > 0.0 && big > 2.0 * small,
        "16 px {small}, 48 px {big}"
    );
    assert!((draw(&mut res, 4) - small).abs() < 0.5, "clamped to 16");
    let mut p = TimerPrefs {
        effect_durations: true,
        ..eden_client::options::OptionsPrefs::new().timers()
    };
    p.effect_text_px = 40;
    assert_eq!(Format::effect(&p).unwrap().text_px, 40);
}

/// The effect countdown grows with the interface as its icon does: the text
/// over the icon's side is the same at Normal and Larger. Catches the old fixed
/// device px.
#[test]
fn the_effect_countdown_grows_with_the_interface() {
    let mut res = res();
    let ratio = |res: &mut Resources, level| {
        let s = UiScale::new(
            ScaleInputs::desktop(level),
            &crate::game::test_support::heights(),
            [1280, 800],
        );
        let icon = Rect::new(100.0, 100.0, 60.0, 60.0);
        let mut list = DrawList::recording(s.to_device(Rect::new(0.0, 0.0, 1280.0, 800.0)));
        let view = FrameView::new(FrameId(3), icon, &s);
        let label = ("12".to_owned(), 12);
        countdown::draw_effect(
            &mut list,
            res,
            &view,
            icon,
            &label,
            18,
            None,
            &StepCache::default(),
        );
        let ink = list
            .take_text_inks()
            .iter()
            .map(|i| i.visible.h)
            .fold(0.0, f32::max);
        ink / s.to_device(icon).h
    };
    let normal = ratio(&mut res, UiScaleLevel::Normal);
    let larger = ratio(&mut res, UiScaleLevel::Larger);
    assert!(normal > 0.0, "drawn");
    assert!(
        (larger / normal - 1.0).abs() < 0.35,
        "the text keeps its share of the icon: {normal} vs {larger}"
    );
}
