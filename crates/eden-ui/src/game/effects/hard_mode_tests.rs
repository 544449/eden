#![allow(
    clippy::expect_used,
    clippy::float_cmp,
    reason = "test fixtures; whole units, compared exactly"
)]

use std::sync::Arc;

use super::{
    EffectListFrame, EffectMonitor, Entry, HARD_MODE_ART, HARD_MODE_SKILL, HardModeTask,
    HoveredEffect, IconModel, TASK_DONE, TASK_OPEN,
};
use crate::game::widgets::countdown::OverlayColours;
use crate::game::{Control, DrawList, FrameId, FrameView, GameInput, Rect, Resources, WHITE};
use eden_client::skill::SkillId;
use eden_client::ui_art::UiImage;

fn icon(skill: SkillId) -> IconModel {
    IconModel {
        skill,
        rank: 0,
        icon: None,
        border_cell: 0,
        alpha: 1.0,
        bar: None,
        source: None,
        remaining: None,
        popped: 0,
    }
}

/// What a frame with the hard-mode icon alone draws.
#[derive(Debug)]
struct Drawn {
    /// The picture's cell.
    cell: u32,
    /// How many texts.
    texts: usize,
    /// The bar's black ground's width, device px.
    ground: f32,
    /// Its filled part's, and the colour.
    bar: Option<(f32, [u8; 4])>,
    /// Boxes under a text.
    boxes: usize,
}

fn draw(vanquish: (u32, u32), hard_mode: HardModeTask, counter_px: Option<u32>) -> Drawn {
    const BOX: [u8; 4] = [1, 2, 3, 0x80];
    let mut res: Resources = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    res.insert_image(UiImage {
        file_id: HARD_MODE_ART,
        width: 128,
        height: 64,
        rgba: Arc::from(vec![0xff_u8; 128 * 64 * 4]),
    });
    let art = res.image(HARD_MODE_ART).expect("the picture").0;
    let frame = EffectListFrame {
        icons: vec![icon(HARD_MODE_SKILL)],
        vanquish,
        hard_mode,
        counter_px,
        colours: OverlayColours {
            text: [0xff; 4],
            shadow: [0; 4],
            background: BOX,
        },
        ..EffectListFrame::default()
    };
    let scale = *crate::game::test_support::tree([1600, 900]).scale();
    let at = Rect::new(0.0, 0.0, 312.0, 104.0);
    let view = FrameView::new(FrameId(1), at, &scale);
    let mut list = DrawList::recording(scale.to_device(at));
    frame.draw(&view, &mut list, &mut res);
    let mut drawn = Drawn {
        cell: u32::MAX,
        texts: list.take_text_inks().len(),
        ground: 0.0,
        bar: None,
        boxes: 0,
    };
    for d in list.draws() {
        for quad in d.mesh.vertices.as_chunks::<4>().0 {
            if d.mesh.texture_id == art.texture_id() {
                drawn.cell = u32::from(quad[0].uv.x > 0.4);
            } else if d.mesh.texture_id == WHITE.texture_id() {
                let colour = quad[0].color.to_array();
                let w = quad[3].pos.x - quad[0].pos.x;
                match colour {
                    BOX => drawn.boxes = drawn.boxes.saturating_add(1),
                    [0, 0, 0, 0xff] => drawn.ground = w,
                    _ => drawn.bar = Some((w, colour)),
                }
            }
        }
    }
    drawn
}

/// The hard-mode icon says how many foes are killed while some are left, its
/// bar the share of them inside its black ground; GWToolbox's counter takes
/// the number's place, and neither is there once none is left.
///
/// Fails if the number is drawn with the counter too, or at 0 left; if the
/// share is of the foes left; or if the first cell shows once none is left.
#[test]
fn the_hard_mode_icon_counts_the_foes() {
    for counter in [None, Some(18)] {
        let open = draw((50, 150), HardModeTask::Vanquish, counter);
        assert_eq!((open.cell, open.texts), (0, 1), "{open:?}");
        assert_eq!(open.boxes, usize::from(counter.is_some()));
        let (w, colour) = open.bar.expect("a bar");
        assert_eq!(open.ground, 44.0, "0.85 of 52 px");
        assert_eq!(w, 11.0, "a quarter of the 42 px inside");
        assert_eq!(colour, TASK_OPEN);

        let done = draw((201, 0), HardModeTask::Vanquish, counter);
        assert_eq!((done.cell, done.texts, done.boxes), (1, 0, 0), "{done:?}");
        let (w, colour) = done.bar.expect("a bar");
        assert_eq!(w, 42.0);
        assert_eq!(colour, TASK_DONE);

        let none = draw((0, 0), HardModeTask::Vanquish, counter);
        assert_eq!((none.cell, none.texts), (1, 0), "{none:?}");
        assert!(none.bar.is_none(), "{none:?}");
    }
}

/// In a mission's outpost, where no foes are counted, the picture is the
/// mission's: the first cell until it is done in hard mode.
///
/// Fails if the cell is taken from the foes left.
#[test]
fn a_mission_s_outpost_shows_whether_it_is_done() {
    for medals in [false, true] {
        let cell = |done| draw((0, 0), HardModeTask::Mission { medals, done }, None).cell;
        assert_eq!((cell(false), cell(true)), (0, 1));
    }
    assert_eq!(draw((0, 0), HardModeTask::Nothing, None).cell, 1);
}

/// The hard-mode icon's tip is its task's text, not a skill's.
///
/// Fails without its own arm in `tip_at`.
#[test]
fn the_hard_mode_icon_s_tip_is_its_task() {
    let mut tree = crate::game::test_support::tree([1600, 900]);
    let monitor = EffectMonitor::open(&mut tree);
    let task = HardModeTask::Vanquish;
    monitor.set_vanquish(&mut tree, (12, 3), task, None);
    let frame = tree
        .control_mut::<EffectListFrame>(monitor.frame)
        .expect("the list");
    frame.icons = vec![icon(HARD_MODE_SKILL), icon(SkillId(1))];
    let r = tree.abs_rect(monitor.frame).expect("placed");
    let k = tree.scale().px_per_unit;
    let mut hovered = |column: f32| {
        let x = r.x + super::CELL * (column + 0.5);
        let at = GameInput::PointerMoved([x * k, (r.y + super::CELL * 0.5) * k]);
        let _ = tree.input(at);
        monitor.hovered(&mut tree, false)
    };
    let Some(HoveredEffect::Stat { text, .. }) = hovered(0.0) else {
        panic!("a text tip");
    };
    assert_eq!(Some(text), task.tip(12, 3));
    assert!(matches!(hovered(1.0), Some(HoveredEffect::Skill { .. })));
}

/// The hard-mode icon is before the morale icon, then the minion icon, then
/// every other.
///
/// Fails if `entries` puts the morale icon first.
#[test]
fn the_morale_icon_stands_after_the_hard_mode_icon() {
    let mut frame = EffectListFrame {
        icons: vec![icon(HARD_MODE_SKILL), icon(SkillId(1)), icon(SkillId(2))],
        morale: Some(110),
        minions: 9,
        ..EffectListFrame::default()
    };
    let order = |frame: &EffectListFrame| -> Vec<u32> {
        frame
            .entries()
            .map(|e| match e {
                Entry::Icon(m) => m.skill.0,
                Entry::Morale(n) | Entry::Minions(n) => n,
            })
            .collect()
    };
    assert_eq!(order(&frame), [HARD_MODE_SKILL.0, 110, 9, 1, 2]);
    assert_eq!(frame.len(), 5);
    frame.icons.remove(0);
    assert_eq!(order(&frame), [110, 9, 1, 2]);
}
