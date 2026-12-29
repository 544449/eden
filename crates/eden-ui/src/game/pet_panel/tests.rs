#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "test fixtures")]

use super::*;
use crate::game::test_support::unit_tree as tree;

fn view(mode: Option<u32>) -> PetView {
    PetView {
        agent: 31,
        name: StringKey::Id(0),
        mode,
        health: StatView::unavailable(),
        fight_tip: None,
        fight_enabled: true,
    }
}

/// The panel opens at the 1024 × 768 rect moved with the screen's centre,
/// under its frame code and name; the doll is a square of the client height
/// 3 in from the left, the three buttons squares of that height less 24 side
/// by side after it, 2 below the top, the health under them to the right
/// edge. Fails with the buttons sized from the whole height (no 2 + 2 trim).
#[test]
fn the_pet_panel_lays_out_as_the_clients_size_handler() {
    let mut tree = tree();
    let panel = PetPanel::open(&mut tree, 0, &view(Some(1)));
    let r = tree.rect(panel.window).unwrap();
    assert_eq!([r.x, r.y, r.w, r.h], [188.0, 106.0, 159.0, 85.0]);
    let [left, top, right, bottom] = client_border(style());
    let h = 85.0 - top - bottom;
    let w = 159.0 - left - right;
    let doll = tree.rect(panel.doll).unwrap();
    assert_eq!([doll.x, doll.y, doll.w, doll.h], [left + 3.0, top, h, h]);
    let side = (h - 4.0 - 20.0).max(0.0);
    for (i, k) in [0.0, 1.0, 2.0].into_iter().enumerate() {
        let b = tree.rect(panel.mode_button(i).unwrap()).unwrap();
        assert_eq!(
            [b.x, b.y, b.w, b.h],
            [left + 3.0 + h + k * side, top + 2.0, side, side]
        );
    }
    let hp = tree.rect(panel.health).unwrap();
    assert_eq!(hp.x, left + 3.0 + h);
    assert_eq!(hp.y, top + 2.0 + side + 2.0);
    assert_eq!(hp.x + hp.w, left + w);
    assert_eq!(hp.y + hp.h, top + h - 2.0);
}

/// The title ("Pet N: name", `0xf727`) is the window's own title, so the
/// shared title draw stops it short of the close box and cuts one wider than
/// its band; an update with a new name moves it on.
/// Fails when `update` does not call `set_title_key`.
#[test]
fn the_title_is_the_windows_own() {
    let mut tree = tree();
    let mut v = view(None);
    v.name = StringKey::Id(7);
    let mut panel = PetPanel::open(&mut tree, 0, &v);
    let id = panel.window;
    let title = |t: &Tree| t.window_chrome(id).and_then(Window::title_key);
    assert_eq!(title(&tree), Some(StringKey::Id(7)));
    v.name = StringKey::Id(8);
    panel.update(&mut tree, &v);
    assert_eq!(title(&tree), Some(StringKey::Id(8)));
}

/// The selected mode's button shows its second cell; each button tips its
/// mode's string; a click is that mode for the pet and the close box closes.
/// Fails with the cell left at `mode·2` after an update. The effects on the pet
/// sit over the frame, the frame's width, 12 above it (no upkeep row) and one
/// 26-unit line per row of icons; an empty row takes no height. Fight takes a
/// click only when the host says it may; Guard and Avoid Combat always.
///
/// Fails with the row laid inside the frame (y from the frame's top down).
#[test]
fn the_effects_row_sits_over_the_frame_and_fight_follows_its_rule() {
    use eden_client::effects::{BuffStore, BuffUpdate, EffectList};
    use eden_client::skillbar::{SkillId, SkillRow, SkillRows};
    use eden_client::world::AgentId;
    struct NoRows;
    impl SkillRows for NoRows {
        fn row(&self, _: SkillId) -> Option<SkillRow> {
            None
        }
        fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
            None
        }
    }
    let mut tree = tree();
    let mut panel = PetPanel::open(&mut tree, 0, &view(Some(1)));
    let frame = tree.rect(panel.window).unwrap();
    let row = panel.effects_row();
    assert_eq!(tree.rect(row).unwrap().h, 0.0, "no effects: no height");

    let mut store = BuffStore::default();
    for (buff_id, skill) in [(1, 10), (2, 11)] {
        let _ = store.apply(
            BuffUpdate::TargetAddTimed {
                agent: AgentId(31),
                skill: SkillId(skill),
                level: 0,
                buff_id,
                duration: 30.0,
            },
            0,
        );
    }
    let mut list = EffectList::default();
    list.set_agent(Some(AgentId(31)), &store, &NoRows, 0);
    panel.set_effects(&mut tree, &list, &NoRows);
    let r = tree.rect(row).unwrap();
    assert_eq!(
        (r.x, r.w, r.h),
        (0.0, 2.0 * ROW_ICON, ROW_ICON),
        "its native size"
    );
    assert!(r.w < frame.w);
    assert_eq!(r.y, -12.0 - ROW_ICON, "12 over the frame's top");
    assert_eq!(
        row_size(7, 159.0),
        [6.0 * ROW_ICON, 2.0 * ROW_ICON],
        "six to a 159-wide line"
    );
    assert_eq!(row_size(0, 159.0), [0.0; 2], "nothing while empty");

    let enabled = |tree: &mut Tree, panel: &PetPanel| {
        [0, 1, 2].map(|i| {
            let id = panel.mode_button(i).unwrap();
            tree.control_mut::<PetModeButton>(id)
                .unwrap()
                .button
                .enabled
        })
    };
    assert_eq!(enabled(&mut tree, &panel), [true; 3]);
    let alone = PetView {
        fight_enabled: false,
        ..view(Some(1))
    };
    panel.update(&mut tree, &alone);
    assert_eq!(enabled(&mut tree, &panel), [false, true, true]);
}

/// The buffs the pet maintains (the upkeep row) sit 9 over the frame
/// at their native size, and the effects row 3 over them; another agent's
/// upkeep shows nothing, and a dropped one leaves. Fails with the effects row
/// placed 12 over the frame whatever the upkeep row holds.
#[test]
fn the_upkeep_row_sits_under_the_effects_row() {
    use eden_client::buffs::{BuffEvent, BuffId, SkillId};
    use eden_client::effects::{BuffStore as Effects, BuffUpdate, EffectList};
    use eden_client::skillbar::{SkillRow, SkillRows};
    struct NoRows;
    impl SkillRows for NoRows {
        fn row(&self, _: SkillId) -> Option<SkillRow> {
            None
        }
        fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
            None
        }
    }
    let source = |agent: u32, buff: u32| BuffEvent::SourceAdd {
        target: AgentId(1),
        agent: AgentId(agent),
        skill: SkillId(5),
        value: 0,
        buff_id: BuffId(buff),
    };
    let mut tree = tree();
    let mut panel = PetPanel::open(&mut tree, 0, &view(Some(1)));
    let mut store = BuffStore::new();
    let _ = store.apply(source(77, 1));
    panel.set_upkeep(&mut tree, &store, None);
    let upkeep = panel.upkeep_row().frame;
    assert_eq!(tree.rect(upkeep).unwrap().h, 0.0, "another agent's: none");

    for buff in [2, 3] {
        let _ = store.apply(source(31, buff));
    }
    panel.set_upkeep(&mut tree, &store, None);
    let u = tree.rect(upkeep).unwrap();
    assert_eq!(
        [u.x, u.y, u.w, u.h],
        [0.0, -9.0 - ROW_ICON, 2.0 * ROW_ICON, ROW_ICON]
    );

    let mut effects = Effects::default();
    let _ = effects.apply(
        BuffUpdate::TargetAddTimed {
            agent: AgentId(31),
            skill: SkillId(10),
            level: 0,
            buff_id: 9,
            duration: 30.0,
        },
        0,
    );
    let mut list = EffectList::default();
    list.set_agent(Some(AgentId(31)), &effects, &NoRows, 0);
    panel.set_effects(&mut tree, &list, &NoRows);
    let e = tree.rect(panel.effects_row()).unwrap();
    assert_eq!(
        [e.x, e.y, e.w, e.h],
        [0.0, u.y - 3.0 - ROW_ICON, ROW_ICON, ROW_ICON]
    );

    // The row sits over the window, outside its rect, and still takes the
    // pointer (the window does not clip its children's hits).
    let icon = panel.upkeep_row().icon_rect(&mut tree, 0).unwrap();
    let window = tree.abs_rect(panel.window).unwrap();
    assert!(icon.bottom() <= window.y, "{icon:?} over {window:?}");
    tree.input(crate::game::GameInput::PointerMoved([
        icon.x + icon.w * 0.5,
        icon.y + icon.h * 0.5,
    ]));
    assert_eq!(tree.hovered(), Some(upkeep), "the upkeep row is hovered");

    let _ = store.apply(BuffEvent::SourceRemove {
        agent: AgentId(31),
        buff_id: BuffId(2),
    });
    panel.set_upkeep(&mut tree, &store, None);
    assert_eq!(panel.upkeep_row().len(&mut tree), 1);
    assert_eq!(tree.rect(upkeep).unwrap().w, ROW_ICON);
}

#[test]
fn the_buttons_show_the_mode_and_report_their_clicks() {
    let mut tree = tree();
    let mut panel = PetPanel::open(&mut tree, 0, &view(None));
    let cells = |tree: &mut Tree, panel: &PetPanel| {
        [0, 1, 2].map(|i| {
            let id = panel.mode_button(i).unwrap();
            tree.control_mut::<PetModeButton>(id).unwrap().cell()
        })
    };
    assert_eq!(cells(&mut tree, &panel), [0, 2, 4]);
    panel.update(&mut tree, &view(Some(2)));
    assert_eq!(cells(&mut tree, &panel), [0, 2, 5]);
    let tips = [0, 1, 2].map(|i| {
        let id = panel.mode_button(i).unwrap();
        tree.control_mut::<PetModeButton>(id).unwrap().tip()
    });
    assert_eq!(tips, MODE_TIPS.map(|id| Some(StringKey::Id(id))));
    let guard = panel.mode_button(1).unwrap();
    assert_eq!(
        panel.action(Notify::Activated(guard)),
        Some(PetAction::Mode { agent: 31, mode: 1 })
    );
    assert_eq!(
        panel.action(Notify::CloseClicked(panel.window)),
        Some(PetAction::Closed { agent: 31 })
    );
    assert_eq!(panel.action(Notify::Activated(panel.health)), None);
}
