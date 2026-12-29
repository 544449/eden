#![allow(
    clippy::expect_used,
    clippy::float_cmp,
    reason = "test fixtures; the pop's end values, compared exactly"
)]

use std::sync::Arc;

use super::{
    EffectListFrame, HARD_MODE_ART, HARD_MODE_SKILL, HardModeTask, ICON_OVERLAYS, IconModel,
    MINION_ART, end_pops,
};
use crate::game::upkeep::POP_SECONDS;
use crate::game::{Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, UiScale};
use eden_client::skill::SkillId;
use eden_client::ui_art::UiImage;

/// An icon of `skill` with a bar, its last pop the list's `popped`th.
fn icon(skill: SkillId, popped: u32) -> IconModel {
    IconModel {
        skill,
        rank: 0,
        icon: None,
        border_cell: 0,
        alpha: 1.0,
        bar: Some((0.5, [1, 2, 3, 0xff])),
        source: None,
        remaining: None,
        popped,
    }
}

const AT: Rect = Rect::new(0.0, 0.0, 312.0, 104.0);

fn scale() -> UiScale {
    *crate::game::test_support::tree([1600, 900]).scale()
}

/// `frame` after `dt` seconds.
fn tick(frame: &mut EffectListFrame, dt: f32) {
    let scale = scale();
    let view = FrameView::new(FrameId(1), AT, &scale);
    let _ = frame.advance(&view, dt);
}

/// What `frame` draws: each piece of a picture in order as `(file, width,
/// alpha)`, 0 for any other; and how many texts.
fn draw(frame: &EffectListFrame) -> (Vec<(u32, f32, u8)>, usize) {
    let mut res: Resources = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let files = [
        (HARD_MODE_ART, 128, 64),
        (MINION_ART, 64, 64),
        (ICON_OVERLAYS, 256, 128),
    ];
    for (file_id, width, height) in files {
        res.insert_image(UiImage {
            file_id,
            width,
            height,
            rgba: Arc::from(
                vec![0xff_u8; 256 * 128 * 4]
                    .get(..file_bytes(width, height))
                    .expect("fits"),
            ),
        });
    }
    let scale = scale();
    let view = FrameView::new(FrameId(1), AT, &scale);
    let mut list = DrawList::recording(scale.to_device(AT));
    frame.draw(&view, &mut list, &mut res);
    let texts = list.take_text_inks().len();
    let mut drawn = Vec::new();
    for d in list.draws() {
        let file = files
            .iter()
            .map(|f| f.0)
            .find(|&f| res.image(f).expect("a picture").0.texture_id() == d.mesh.texture_id)
            .unwrap_or(0);
        for quad in d.mesh.vertices.as_chunks::<4>().0 {
            let w = quad[3].pos.x - quad[0].pos.x;
            drawn.push((file, w, quad[0].color.a()));
        }
    }
    (drawn, texts)
}

fn file_bytes(width: u32, height: u32) -> usize {
    usize::try_from(width.saturating_mul(height).saturating_mul(4)).expect("small")
}

/// The widest piece of `file`.
fn width(drawn: &[(u32, f32, u8)], file: u32) -> f32 {
    let of = drawn.iter().filter(|d| d.0 == file).map(|d| d.1);
    of.fold(0.0, f32::max)
}

/// The hard-mode icon's number and bar are hidden while its picture pops; the
/// picture starts unseen, is widest over its neighbours, and rests in its
/// cell. A panel's row pops lower.
///
/// Fails if the number and the bar are drawn all along, or if the panel's row
/// uses the monitor's keys.
#[test]
fn the_hard_mode_icon_pops_alone() {
    for (monitor, peak) in [(true, 4.0), (false, 1.6)] {
        let mut frame = EffectListFrame {
            icons: vec![icon(HARD_MODE_SKILL, 1)],
            vanquish: (3, 9),
            hard_mode: HardModeTask::Vanquish,
            monitor,
            ..EffectListFrame::default()
        };
        frame.follow_pops();
        assert_eq!(frame.next_tick(), Some(0.0));
        let (start, texts) = draw(&frame);
        assert_eq!((start.len(), texts), (1, 0), "{start:?}");
        assert_eq!(start.first().map(|d| d.2), Some(0), "unseen");
        tick(&mut frame, 0.2);
        let (top, texts) = draw(&frame);
        assert_eq!((top.len(), texts), (1, 0), "{top:?}");
        assert!(
            (width(&top, HARD_MODE_ART) - peak * 52.0).abs() < 1.0,
            "{top:?}"
        );
        tick(&mut frame, POP_SECONDS);
        assert_eq!(frame.next_tick(), None);
        let (rest, texts) = draw(&frame);
        assert_eq!(texts, 1);
        assert_eq!(width(&rest, HARD_MODE_ART), 52.0);
        assert!(rest.len() > 1, "the bar: {rest:?}");
    }
}

/// A skill icon pops without its bar; the minion icon keeps its number.
///
/// Fails if a skill's bar is drawn all along, or the minions' number is hidden.
#[test]
fn a_skill_icon_pops_without_its_bar_and_the_minions_with_their_number() {
    let mut skill = EffectListFrame {
        icons: vec![icon(SkillId(1), 1)],
        monitor: true,
        ..EffectListFrame::default()
    };
    let rest = draw(&skill).0.len();
    skill.follow_pops();
    tick(&mut skill, 0.1);
    assert_eq!(draw(&skill).0.len() + 2, rest, "no ground, no fill");

    let mut minions = EffectListFrame {
        minions: 4,
        stat_popped: [0, 1],
        monitor: true,
        ..EffectListFrame::default()
    };
    minions.follow_pops();
    tick(&mut minions, 0.2);
    let (drawn, texts) = draw(&minions);
    assert_eq!(texts, 1);
    assert!((width(&drawn, MINION_ART) - 208.0).abs() < 1.0, "{drawn:?}");
}

/// Another number is another pop, but not while one runs; the cell last to
/// pop is drawn last, so over the others.
///
/// Fails if a running pop begins again, or the cells are drawn in display
/// order.
#[test]
fn a_running_pop_is_not_begun_again_and_the_last_is_on_top() {
    let mut frame = EffectListFrame {
        icons: vec![icon(HARD_MODE_SKILL, 1)],
        minions: 2,
        stat_popped: [0, 2],
        monitor: true,
        ..EffectListFrame::default()
    };
    let on_top = |frame: &EffectListFrame| draw(frame).0.last().map(|d| d.0);
    frame.follow_pops();
    tick(&mut frame, 0.2);
    assert_eq!(on_top(&frame), Some(ICON_OVERLAYS), "the minions'");
    let set = |frame: &mut EffectListFrame, number| {
        frame.icons = vec![icon(HARD_MODE_SKILL, number)];
        frame.follow_pops();
    };
    set(&mut frame, 3);
    assert_eq!(on_top(&frame), Some(HARD_MODE_ART));
    tick(&mut frame, 0.11);
    assert_eq!(frame.next_tick(), None, "over at its own end");
    set(&mut frame, 3);
    assert_eq!(frame.next_tick(), None, "the same pop");
    set(&mut frame, 4);
    assert_eq!(frame.next_tick(), Some(0.0), "another");
}

/// The hard-mode icon pops once when the last foe is killed, not at any other
/// count.
///
/// Fails if it pops whenever none is left (the same counts come every frame).
#[test]
fn the_last_foe_pops_the_hard_mode_icon() {
    let mut tree = crate::game::test_support::tree([1600, 900]);
    let root = tree.root();
    let mut made = EffectListFrame {
        icons: vec![icon(HARD_MODE_SKILL, 1)],
        ..EffectListFrame::default()
    };
    made.follow_pops();
    let id = tree.add(root, FrameSpec::new(AT, Box::new(made)));
    end_pops(&mut tree, id);
    let frame = tree.control_mut::<EffectListFrame>(id).expect("the list");
    let task = HardModeTask::Vanquish;
    for counts in [(0, 0), (0, 9), (8, 1)] {
        frame.set_foes(counts, task);
        assert_eq!(frame.next_tick(), None, "{counts:?}");
    }
    frame.set_foes((9, 0), task);
    assert_eq!(frame.next_tick(), Some(0.0));
    tick(frame, POP_SECONDS);
    frame.set_foes((9, 0), task);
    assert_eq!(frame.next_tick(), None, "once");
}
