use eden_client::instance::{EXPLORABLE, OUTPOST};
use eden_client::start_menu::Context;
use eden_ui::game::layout::{REMEMBERED_DIALOGS, is_remembered_dialog};
use eden_ui::game::{FrameSpec, LayoutFile, Rect, Tree, WindowKey, WindowPlacement};

use super::{MAP_WINDOW, REOPEN, due, to_open};

const FRIENDS: WindowKey = WindowKey(0x3e);
const OBSERVE_SELECT: WindowKey = WindowKey(0x48);
const SCORE_CHART: WindowKey = WindowKey(0x55);

fn ctx(map: u32) -> Context {
    Context {
        map,
        party: true,
        ..Context::default()
    }
}

/// `keys` left open (visible bit set), `shut` closed (bit clear).
fn rows(keys: &[WindowKey], shut: &[WindowKey]) -> LayoutFile {
    let mut file = LayoutFile::default();
    for (list, visible) in [(keys, true), (shut, false)] {
        for &k in list {
            file.rows.insert(k, WindowPlacement::reset(visible));
        }
    }
    file
}

/// Every reopened dialog is a remembered one, and every remembered one but
/// the hero panels and `PartyMinions` (no Start menu item) is reopened.
/// Catches the table and the remembered set drifting apart.
#[test]
fn the_reopened_dialogs_are_the_remembered_ones_with_a_start_menu_item() {
    for (key, _) in REOPEN {
        assert!(is_remembered_dialog(key), "{key:?}");
    }
    let others: Vec<&str> = REMEMBERED_DIALOGS
        .iter()
        .filter(|(k, _)| REOPEN.iter().all(|r| r.0 != *k))
        .map(|(_, n)| *n)
        .collect();
    assert_eq!(
        others,
        [
            "AgentCommander0",
            "AgentCommander1",
            "AgentCommander2",
            "AgentCommander3",
            "AgentCommander4",
            "AgentCommander5",
            "AgentCommander6",
            "PartyMinions",
        ]
    );
}

/// The bit set reopens, the bit clear or no row does not; the Start menu
/// item's conditions hold: Observe (`ObserveSelect`) only in an outpost,
/// the score chart only in a battle. Catches a dialog reopened with its bit
/// clear, or where its item cannot execute.
#[test]
fn a_dialog_reopens_when_its_bit_is_set_and_its_item_can_execute() {
    let open = rows(&[FRIENDS, OBSERVE_SELECT, SCORE_CHART], &[]);
    let shut = rows(&[], &[FRIENDS]);
    for map in [OUTPOST, EXPLORABLE] {
        assert!(due(&open, FRIENDS, &ctx(map)), "Friends anywhere");
        assert!(!due(&shut, FRIENDS, &ctx(map)), "bit clear");
        assert!(!due(&LayoutFile::default(), FRIENDS, &ctx(map)), "no row");
    }
    assert!(due(&open, OBSERVE_SELECT, &ctx(OUTPOST)));
    assert!(!due(&open, OBSERVE_SELECT, &ctx(EXPLORABLE)));
    assert!(!due(&open, SCORE_CHART, &ctx(OUTPOST)));
    let battle = Context {
        mission_flags: 0x0004_0000,
        ..ctx(EXPLORABLE)
    };
    assert!(due(&open, SCORE_CHART, &battle), "in a battle");
    // A remembered dialog with no item (a hero panel) is not this rule's.
    assert!(!due(
        &rows(&[WindowKey(0x37)], &[]),
        WindowKey(0x37),
        &ctx(OUTPOST)
    ));
}

/// The reopen runs in the dialog table's order (the remembered list's), so
/// the last one opened ends on top: Inventory before its aggregate. Catches the
/// aggregate reopened first, under the others.
#[test]
fn the_reopen_runs_in_the_dialog_table_order() {
    let table: Vec<WindowKey> = REMEMBERED_DIALOGS
        .iter()
        .map(|&(k, _)| k)
        .filter(|k| REOPEN.iter().any(|r| r.0 == *k))
        .collect();
    let reopen: Vec<WindowKey> = REOPEN.iter().map(|r| r.0).collect();
    assert_eq!(reopen, table);
    let mut tree = eden_ui::game::test_support::tree([1280, 720]);
    let inv_aggregate = WindowKey(0x44);
    let inventory = WindowKey(0x42);
    let attributes = WindowKey(0x3a);
    tree.apply_placements(&rows(&[inv_aggregate, inventory, attributes], &[]));
    let items: Vec<u8> = to_open(&tree, &ctx(OUTPOST))
        .iter()
        .map(|i| i.index())
        .collect();
    assert_eq!(items, [1, 7, 0], "Attributes, Inventory, InvAggregate");
}

/// The world's reopen list: the due dialogs, not the map window (the map
/// host opens it with the map), not one already open. Catches an open dialog
/// toggled shut by its reopen.
#[test]
fn the_reopen_skips_the_map_window_and_an_open_dialog() {
    let mut tree = eden_ui::game::test_support::tree([1280, 720]);
    tree.apply_placements(&rows(&[FRIENDS, MAP_WINDOW, WindowKey(0x53)], &[]));
    let items = |t: &Tree| -> Vec<u8> {
        to_open(t, &ctx(OUTPOST))
            .iter()
            .map(|i| i.index())
            .collect()
    };
    assert_eq!(items(&tree), [4, 15], "Friends and Quest");
    let root = tree.root();
    let quest = tree.add(
        root,
        FrameSpec::new(
            Rect::new(10.0, 10.0, 200.0, 100.0),
            Box::new(eden_ui::game::widgets::panel::Panel::new(0, None)),
        ),
    );
    tree.anchor_window(quest, WindowKey(0x53), 0);
    assert_eq!(items(&tree), [4], "the open Quest stays as it is");
}
