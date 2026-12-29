//! The NPC service pages that are not `VendorWindow`
//! take the client's row (`window_styles`): resizable both ways at their
//! form's minimum, and after a grip drag their per-frame hook lays the page
//! out again so the content grows with the window.

#![allow(clippy::unwrap_used, reason = "test fixtures")]

use eden_client::skills_window::capture::text as capture_text;
use eden_client::ui_strings::StringKey;

use super::super::window_styles::{skill_capture, skill_tome, vendor};
use super::super::{FaceHeights, FrameId, Resources, ScaleInputs, Tree, UiScale, UiScaleLevel};
use super::guild_faction::{GuildFactionView, GuildFactionWindow};
use super::guild_service::{GuildServiceView, GuildServiceWindow};
use super::skill_capture::{SkillCaptureView, SkillCaptureWindow};
use super::skill_tome::{SkillTomeView, SkillTomeWindow};
use super::unlock_skill::{UnlockSkillView, UnlockSkillWindow};

fn heights() -> FaceHeights {
    crate::game::test_support::heights()
}

/// The widest child of `window` (its list or body pane).
fn widest(t: &Tree, window: FrameId) -> f32 {
    t.children(window)
        .iter()
        .filter_map(|&c| t.rect(c))
        .map(|r| r.w)
        .fold(0.0, f32::max)
}

/// Each page (made-up rows, both axes): the row's axes and its minimum in
/// the tree; a grip drag of +100 × +80 grows the window; the page's own
/// hook (`measure`) lays it out again and its widest pane grows by the
/// same 100. Fails when a builder is left at `resizable: [false, false]`, or the
/// hook does not lay out on a size change (the pane keeps its width).
#[test]
fn each_service_page_resizes_and_its_content_follows() {
    let mut t = Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights(),
        [1280, 1024],
    ));
    let mut res = Resources::synthetic(heights());
    let key = StringKey::Id(1);
    let mut tome = SkillTomeWindow::open(
        &mut t,
        &SkillTomeView {
            title: key,
            list_title: key,
            rows: Vec::new(),
            learn_enabled: false,
        },
    );
    let mut capture = SkillCaptureWindow::open(
        &mut t,
        &SkillCaptureView {
            message: capture_text::NONE,
            bosses: Vec::new(),
            list_title: key,
            rows: Vec::new(),
            accept_enabled: false,
            accept_tip: Some(key),
        },
    );
    let mut faction = GuildFactionWindow::open(
        &mut t,
        &GuildFactionView {
            title: key,
            greeting: key,
            cost: None,
            letter: None,
            sign_enabled: false,
        },
    );
    let mut unlock = UnlockSkillWindow::open(&mut t, None, &UnlockSkillView::empty());
    let mut service = GuildServiceWindow::open(
        &mut t,
        None,
        &GuildServiceView {
            title: key,
            rows: Vec::new(),
            selected: None,
            description: None,
            add_enabled: false,
        },
    );
    let windows = [
        ("SkillTome", tome.window, skill_tome().resizable()),
        (
            "DlgSkillCapture",
            capture.window,
            skill_capture().resizable(),
        ),
        ("guild faction", faction.window, vendor().resizable()),
        ("unlock skill", unlock.window, vendor().resizable()),
        ("guild service", service.window, vendor().resizable()),
    ];
    for (name, id, axes) in windows {
        assert_eq!(axes, [true, true], "{name}");
        assert_eq!(t.resizable(id), axes, "{name}");
        t.raise_top_level(id);
        let before = widest(&t, id);
        let [r0, r1] = super::super::toolbox::drag_grip(&mut t, id, [100.0, 80.0]);
        assert!((r1.w - r0.w - 100.0).abs() < 1e-3, "{name}: {r1:?}");
        tome.measure(&mut t, &mut res);
        capture.measure(&mut t, &mut res);
        faction.measure(&mut t, &mut res);
        unlock.measure(&mut t, &mut res);
        service.measure(&mut t, &mut res);
        let after = widest(&t, id);
        assert!(
            (after - before - 100.0).abs() < 1e-3,
            "{name}: widest pane {before} -> {after}"
        );
    }
    assert_eq!(t.resize_min(tome.window), skill_tome().min);
    assert_eq!(t.resize_min(capture.window), skill_capture().min);
}
