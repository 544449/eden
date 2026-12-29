#![allow(clippy::expect_used)]

use eden_client::session::flow::PartyCommand;
use eden_ui::game::party::mission::FLAG_SELECT;
use eden_ui::game::{FaceHeights, Notify, ScaleInputs, Tree, UiScale, UiScaleLevel};

use super::super::PartyHost;

fn tree() -> Tree {
    let heights = FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    };
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights,
        [1280, 720],
    ))
}

fn selector() -> PartyHost {
    PartyHost {
        mission: Some((0, FLAG_SELECT)),
        ..PartyHost::default()
    }
}

/// On a selector map the button asks for the list (`CtoS 154`) and greys
/// until the list comes; `471` opens the dialog; a row and Enter send
/// `CtoS 166` and keep the button grey until the server's `485`.
///
/// Fails if a selector map sends Enter Mission (`165`).
#[test]
fn select_mission_asks_lists_and_sends_the_pick() {
    let mut t = tree();
    let mut host = selector();
    assert!(host.mission_enabled());
    host.mission_click(&mut t);
    assert_eq!(host.take_commands(), [PartyCommand::GetRedirectList]);
    assert!(!host.mission_enabled(), "awaiting the list");
    host.select_list(&mut t, &[7, 9], &[[11, 0x200, 0x201]]);
    let w = host.select.window.as_ref().expect("open");
    let (row, enter) = (w.row(2).expect("mission 9's row"), w.enter);
    assert!(host.select_notify(&mut t, Notify::Activated(row)));
    assert!(host.select_notify(&mut t, Notify::Activated(enter)));
    // Option 0 is a random pick of the one option.
    assert_eq!(
        host.take_commands(),
        [PartyCommand::SelectMission {
            mission: 9,
            value: 11,
        }]
    );
    assert!(host.select.window.is_none(), "closed");
    assert!(!host.mission_enabled(), "the pick pending");
    host.select_answered();
    assert!(host.mission_enabled());
}

/// The list the party table holds opens at once on the next click (no
/// second `CtoS 154`); Cancel re-enables the button.
///
/// Fails if it asks again with a list held.
#[test]
fn a_held_list_opens_at_once() {
    let mut t = tree();
    let mut host = selector();
    host.select_list(&mut t, &[7], &[]);
    assert!(host.select.window.is_none(), "not asked for");
    host.mission_click(&mut t);
    assert_eq!(host.take_commands(), []);
    let cancel = host.select.window.as_ref().expect("open").cancel;
    assert!(host.select_notify(&mut t, Notify::Activated(cancel)));
    assert!(host.select.window.is_none());
    assert!(host.mission_enabled());
}
