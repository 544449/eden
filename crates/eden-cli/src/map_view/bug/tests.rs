//! The bug report's grab: both pictures from one frame.

use super::{BugState, Captured, Stage, scene_picture};

/// A 1x1 frame of `value`.
fn shot(value: u8) -> eden_render::Screenshot {
    eden_render::Screenshot {
        extent: [1, 1],
        rgba: vec![value, value, value, u8::MAX],
    }
}

/// With the interface hidden each grab writes one archive and opens nothing:
/// the stage stays Idle, a second press works, and the chat line names the
/// last one once. A report open since before stays open. Catches a press
/// ignored, an archive not written, or the open report lost.
#[test]
fn a_grab_with_the_interface_hidden_writes_its_archive_at_once() {
    let dir = std::env::temp_dir().join(format!("eden-bug-hidden-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut bug = BugState::default();
    let press = |bug: &mut BugState, stamp: &str| {
        assert!(bug.may_grab(true), "{stamp}: the press is taken");
        bug.grab_started(true);
        assert!(bug.grabbing(), "{stamp}: the capture is the report's");
        let captured = Captured {
            stamp: stamp.to_owned(),
            text: "the triage text\n".to_owned(),
            ui: Ok(shot(7)),
            scene: scene_picture(true, None),
            mark: None,
            login: false,
        };
        bug.save_hidden(&dir, &captured);
        assert!(!bug.grabbing(), "{stamp}: done");
        assert!(dir.join(crate::bug_report::archive_name(stamp)).is_file());
    };
    press(&mut bug, "first");
    assert!(matches!(bug.stage, Stage::Idle), "no window");
    press(&mut bug, "second");
    assert!(matches!(bug.stage, Stage::Idle), "no window");
    let notice = bug.take_hidden_notice().expect("the last archive's line");
    assert!(notice.contains("eden-bug-second.zip"), "{notice}");
    assert_eq!(bug.take_hidden_notice(), None, "once");

    bug.stage = Stage::Open;
    assert!(!bug.may_grab(false), "shown: one report at a time");
    press(&mut bug, "third");
    assert!(matches!(bug.stage, Stage::Open), "the open report stays");
    bug.forget_report();
    assert!(
        bug.take_hidden_notice().is_some(),
        "closing it keeps the line"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A grab whose map was unloaded before its frame came back leaves the stage
/// Idle, so the next press works; an open report stays open. Catches the stage
/// stuck on the lost grab.
#[test]
fn a_lost_grab_lets_the_next_press_work() {
    let mut bug = BugState::default();
    bug.grab_started(false);
    assert!(bug.grabbing() && !bug.may_grab(false));
    bug.grab_lost();
    assert!(!bug.grabbing() && bug.may_grab(false));
    bug.stage = Stage::Open;
    bug.grab_lost();
    assert!(matches!(bug.stage, Stage::Open), "the open report stays");
}

/// A mark made once another map is up is kept for the archive, and the text
/// stays the grab's: there is nothing left to read the new map with. **Fails
/// if** the map change keeps the grab, or the mark needs it.
#[test]
fn a_mark_after_a_map_change_keeps_the_grabs_text() {
    use crate::bug_report::Mark;
    use eden_render::controls::{Orbit, OrbitBasis};
    let basis = OrbitBasis::new([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]).expect("a basis");
    let orbit = Orbit::new(basis, [0.0; 3], 0.0, 0.4, 400.0).expect("an orbit");
    let mut bug = BugState {
        stage: Stage::Open,
        captured: Some(Captured {
            stamp: "grab".to_owned(),
            text: "the old map".to_owned(),
            ui: Ok(shot(7)),
            scene: scene_picture(true, None),
            mark: None,
            login: false,
        }),
        grab: Some(crate::triage::Pending {
            unix_ms: 0,
            pixel: None,
            orbit,
            fov_y: 1.0,
            extent: [1, 1],
            pixels_per_point: 1.0,
            depth: None,
            screenshot: None,
            frames: 0,
            aimed: "",
            ui_hidden: false,
            anim_t: None,
            lights: None,
        }),
        ..BugState::default()
    };
    bug.map_changed();
    assert!(bug.mark(Mark::Point([0, 0])).is_none(), "nothing to read");
    let kept = bug.captured.expect("the report stays open");
    assert!(kept.mark.is_some(), "the mark is kept");
    assert_eq!(kept.text, "the old map");
}
