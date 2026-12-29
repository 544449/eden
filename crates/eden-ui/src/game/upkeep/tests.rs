//! The window in a tree: the art each icon draws (and no timer), and the
//! three cases through the tree's own double-click flag.

#![allow(clippy::float_cmp, reason = "integer-valued units, compared exactly")]

use eden_client::buffs::{AgentId, BuffEvent, BuffId, BuffStore, SkillId, UpkeepAction};
use eden_client::skill::{SkillData, SkillFlags, SkillRecord};

use super::{UpkeepFrame, UpkeepUi};
use crate::game::scale::{ScaleInputs, UiScaleLevel};
use crate::game::skillbar::slot::art;
use crate::game::tree::{Tree, control::Control, control::FrameView, input::GameInput};
use crate::game::ui_art::UiImage;
use crate::game::{DrawList, Rect, UiScale, WHITE};

const ME: AgentId = AgentId(10);
const ALLY: AgentId = AgentId(20);
const OTHER: AgentId = AgentId(30);
/// Skill `i`'s icon file is `ICON + i`.
const ICON: u32 = 5000;
/// The elite skill of the synthetic table.
const ELITE_SKILL: u32 = 6;

fn scale() -> UiScale {
    UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &crate::game::test_support::heights(),
        [1024, 768],
    )
}

/// Skills 0..8; skill 6 elite.
fn skills() -> SkillData {
    let rec = |i: u32| SkillRecord {
        id: SkillId(i),
        icon_file_id: ICON.wrapping_add(i),
        flags: SkillFlags(if i == ELITE_SKILL {
            SkillFlags::ELITE
        } else {
            0
        }),
        ..SkillRecord::default()
    };
    SkillData::from_parts(
        (0..8).map(rec).collect(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

fn add(target: AgentId, skill: u32, buff: u32) -> BuffEvent {
    BuffEvent::SourceAdd {
        target,
        agent: ME,
        skill: SkillId(skill),
        value: 0,
        buff_id: BuffId(buff),
    }
}

/// The 416 × 32 window at (100, 700): icon `i` at units `[100 + 32 i, 700]`.
fn window(store: &mut BuffStore, adds: &[BuffEvent]) -> (Tree, UpkeepUi) {
    let mut t = Tree::new(scale());
    let root = t.root();
    let ui = UpkeepUi::open(&mut t, root, Rect::new(100.0, 700.0, 416.0, 32.0), skills());
    ui.set_agent(&mut t, Some(ME), store);
    for ev in adds {
        if let Some(b) = store.apply(*ev) {
            ui.on_broadcast(&mut t, &b);
        }
    }
    (t, ui)
}

/// A primary press and release at the centre of slot `i`, `dx` device px off.
fn click(t: &mut Tree, i: u8, dx: f32) {
    let k = t.scale().px_per_unit;
    let at = [(116.0 + 32.0 * f32::from(i)) * k + dx, 716.0 * k];
    let _ = t.input(GameInput::PointerMoved(at));
    for pressed in [true, false] {
        let _ = t.input(GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed,
        });
    }
}

fn image(file_id: u32) -> UiImage {
    UiImage {
        file_id,
        width: 4,
        height: 4,
        rgba: std::sync::Arc::from([255_u8; 4 * 4 * 4].as_slice()),
    }
}

/// Each icon draws its skill icon (the empty-skill art for an unknown skill)
/// and the PLAIN border cell (1 for the elite skill), and nothing else: two
/// quads per icon, no solid (untextured) quad, so no expiration bar.
#[test]
fn icons_draw_the_plain_border_and_no_timer() {
    let mut store = BuffStore::new();
    let (mut t, ui) = window(
        &mut store,
        &[add(ALLY, 3, 1), add(ALLY, ELITE_SKILL, 2), add(ALLY, 99, 3)],
    );
    let f = t.control_mut::<UpkeepFrame>(ui.frame).expect("frame");
    let models: Vec<_> = f
        .list()
        .icons()
        .iter()
        .map(|i| f.icon_model(i))
        .map(|m| (m.icon, m.border_cell))
        .collect();
    assert_eq!(
        models,
        [
            (Some(ICON + 3), 0),
            (Some(ICON + ELITE_SKILL), 1),
            (None, 0)
        ]
    );

    let mut res = crate::game::test_support::resources();
    for id in [ICON + 3, ICON + ELITE_SKILL, art::EMPTY, art::FRAMES] {
        res.insert_image(image(id));
    }
    let s = scale();
    let mut out = DrawList::new(s.to_device(Rect::new(0.0, 0.0, 1024.0, 768.0)));
    let view = FrameView::new(ui.frame, Rect::new(100.0, 700.0, 416.0, 32.0), &s);
    f.draw(&view, &mut out, &mut res);
    let quads: usize = out
        .draws()
        .iter()
        .map(|d| d.mesh.vertices.len().div_euclid(4))
        .sum();
    // A black underlay at the model alpha, the icon, its border.
    assert_eq!(quads, 9, "underlay + icon + border per icon");
    let white = WHITE.texture_id();
    let solid: usize = out
        .draws()
        .iter()
        .filter(|d| d.mesh.texture_id == white)
        .map(|d| d.mesh.vertices.len().div_euclid(4))
        .sum();
    assert_eq!(solid, 3, "the solid quads are the underlays: no timer bar");
}

/// The click rules through the tree: one click selects the icon's target; a second
/// click inside the tree's double-click window drops its `buffId`.
#[test]
fn a_click_selects_and_a_double_click_drops() {
    let mut store = BuffStore::new();
    let (mut t, ui) = window(&mut store, &[add(ALLY, 3, 101)]);
    click(&mut t, 0, 0.0);
    assert_eq!(
        ui.take_actions(&mut t, false, |_| true),
        [UpkeepAction::SelectTarget(ALLY)]
    );
    let _ = t.advance(0.2);
    click(&mut t, 0, 1.0);
    assert_eq!(
        ui.take_actions(&mut t, false, |_| true),
        [UpkeepAction::Drop(BuffId(101))]
    );
    assert!(
        ui.take_actions(&mut t, false, |_| true).is_empty(),
        "drained"
    );
}

/// The double-click rule through the tree: the first press on the empty cell, the icon arriving
/// (`StoC` 63), the second press inside the window drops it. Adversarial: the
/// same sequence with the second press after the window selects instead.
#[test]
fn the_first_press_before_the_icon_drops_it() {
    for (wait, want) in [
        (0.3, UpkeepAction::Drop(BuffId(202))),
        (0.6, UpkeepAction::SelectTarget(OTHER)),
    ] {
        let mut store = BuffStore::new();
        let (mut t, ui) = window(&mut store, &[add(ALLY, 3, 101)]);
        click(&mut t, 1, 0.0);
        assert_eq!(ui.take_actions(&mut t, false, |_| true), []);
        if let Some(b) = store.apply(add(OTHER, 4, 202)) {
            ui.on_broadcast(&mut t, &b);
        }
        assert_eq!(ui.take_pops(&mut t), [BuffId(101), BuffId(202)]);
        let _ = t.advance(wait);
        click(&mut t, 1, 0.0);
        assert_eq!(
            ui.take_actions(&mut t, false, |_| true),
            [want],
            "wait {wait}"
        );
    }
}

/// The window justifies its icons by the screen half its centre is on: the
/// first icon at the left edge in the left half, at the right edge in the
/// right half, after a move (the host re-lays it out each frame).
#[test]
fn icons_grow_from_the_side_of_the_screen() {
    use crate::game::layout::{FramePosition, frame_flags};
    let mut store = BuffStore::new();
    let (mut t, ui) = window(&mut store, &[add(ALLY, 3, 101), add(OTHER, 4, 102)]);
    let screen = t.scale().screen;
    for (x, right) in [(10.0, false), (screen[0] - 426.0, true)] {
        let at = Rect::new(x, 700.0, 416.0, 32.0);
        let flags = frame_flags::LEFT | frame_flags::TOP;
        t.set_position(ui.frame, FramePosition::from_rect(at, screen, flags));
        ui.relayout(&mut t);
        let first = ui.icon_rect(&mut t, 0).expect("the first icon");
        if right {
            assert_eq!(first.right(), x + 416.0, "right half: from the right edge");
        } else {
            assert_eq!(first.x, x, "left half: from the left edge");
        }
    }
}

/// The pop's scale: the monitor's icons peak at 4, the icons of a pet panel's
/// upkeep row at 1.6; both start at 0.25 and
/// settle at 1 by 0.3 s. Fails when the nested row uses the monitor's keys.
#[test]
fn a_nested_rows_icons_pop_smaller() {
    use super::{pop_scale, pop_scale_nested};
    assert_eq!(
        [pop_scale(0.0), pop_scale(0.2), pop_scale(0.3)],
        [0.25, 4.0, 1.0]
    );
    assert_eq!(
        [
            pop_scale_nested(0.0),
            pop_scale_nested(0.2),
            pop_scale_nested(0.3)
        ],
        [0.25, 1.6, 1.0]
    );
    assert!(pop_scale_nested(0.1) < pop_scale(0.1));
}
