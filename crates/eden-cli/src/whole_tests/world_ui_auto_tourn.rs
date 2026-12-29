//! From `world_ui/hud/auto_tourn.rs`.

#![allow(clippy::expect_used, clippy::indexing_slicing, reason = "a test")]

use eden_client::ui_strings::{StringKey, StringService};
use eden_ui::game::auto_tourn::ROW_H;
use eden_ui::game::{Rect, Tree};

use crate::world_ui::hud::auto_tourn::{AutoTournHost, SHOT_LIST_PAGE};
use eden_client::auto_tourn::text;

/// Rows are 32 tall in the list; the detail docked under the list only while it
/// fits in half the list frame; View left of Close at the bottom right, at
/// least 120 wide; the title the NPC's coded name once known. Real sizes: the
/// client's text styles, faces and ticket table (`crate::ui_demo::real_data`).
#[test]
fn the_list_lays_out_as_the_client_frames() {
    let Some(res) = crate::ui_demo::real_data::resources() else {
        return;
    };
    let mut tree = Tree::new(eden_ui::game::UiScale::new(
        eden_ui::game::ScaleInputs::desktop(eden_ui::game::UiScaleLevel::Normal),
        &res.heights(0),
        [1280, 1024],
    ));
    let mut service = StringService::unavailable();
    let mut host = AutoTournHost::default();
    host.open_shot(SHOT_LIST_PAGE);
    host.npc = Some(7);
    host.name_npc(|_| eden_client::agent_text::names::hero_name(text::TITLE));
    host.frame(&mut tree, &mut service);
    let window = host.window.as_ref().expect("open");
    let (id, rows) = (window.window, window.tournament_rows());
    let title = tree
        .control_mut::<eden_ui::game::widgets::window_frame::Window>(id)
        .and_then(|w| w.title_key());
    assert!(
        matches!(title, Some(StringKey::Wire(_))),
        "the NPC's name titles it"
    );
    let r0 = tree.rect(rows[0]).expect("row");
    assert_eq!((r0.y, r0.h), (0.0, ROW_H));
    assert_eq!(tree.rect(rows[1]).expect("row").y, ROW_H);
    let view = window
        .view_button()
        .and_then(|b| tree.rect(b))
        .expect("View");
    let close = window
        .close_button()
        .and_then(|b| tree.rect(b))
        .expect("Close");
    assert!(close.w >= 120.0 && view.w >= 120.0);
    assert_eq!(view.right(), close.x, "View sits left of Close");
    assert_eq!(view.bottom(), close.bottom());
    let mut sized = |tree: &mut Tree, host: &mut AutoTournHost, h: f32| {
        let r = tree.rect(id).expect("window");
        tree.set_rect(id, Rect::new(r.x, 0.0, 735.0, h));
        host.frame(tree, &mut service);
        host.window.as_ref().expect("open").detail_name(tree)
    };
    assert!(
        sized(&mut tree, &mut host, 1000.0).is_some(),
        "a tall window shows the detail"
    );
    assert!(
        sized(&mut tree, &mut host, 300.0).is_none(),
        "a short one hides it"
    );
}
