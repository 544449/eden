//! The storage window opens on the page chosen last (value preference
//! `20 StorageBagPage`).

#![allow(clippy::expect_used, reason = "test fixtures")]

use eden_client::inventory::{
    BagId, InventoryUpdate, MATERIALS_SLOT, PLAYER_INVENTORY_KIND, bag_type,
};
use eden_ui::game::Tree;
use eden_ui::game::inventory::storage::StoragePlace;
use eden_ui::game::test_support::{click, tree};

use super::InventoryHost;

const INV: u16 = 1;
/// The first two panes' bag slots.
const PANES: [u8; 2] = [7, 8];

/// A host with two panes and material storage.
fn host() -> InventoryHost {
    let mut host = InventoryHost::default();
    assert!(host.store.apply(InventoryUpdate::Create {
        inventory: INV,
        kind: PLAYER_INVENTORY_KIND,
    }));
    for (bag_type, index, bag, slots) in [
        (bag_type::STORAGE, PANES[0], 7, 25),
        (bag_type::STORAGE, PANES[1], 8, 25),
        (bag_type::MATERIALS, 0, 9, 42),
    ] {
        assert!(host.store.apply(InventoryUpdate::AddBag {
            inventory: INV,
            bag_type,
            index,
            bag: BagId(bag),
            slots,
            item: 0,
        }));
    }
    host
}

/// Clicks `pane`'s tab.
fn pick(h: &mut InventoryHost, t: &mut Tree, pane: u8) {
    let storage = h.storage.as_ref().expect("open");
    let want = StoragePlace {
        pane,
        slot: None,
        tab: true,
    };
    let points = (0..300_u16).flat_map(|y| (0..400_u16).map(move |x| [x, y]));
    let at = points
        .map(|p| p.map(|v| f32::from(v) * 4.0))
        .find(|&p| storage.place_under(t, p) == Some(want))
        .expect("the tab is shown");
    for n in click(t, at) {
        let _ = h.on_notify(t, None, n);
    }
}

/// **Fails if** the storage opens on its first page again after a close or in
/// a new session, a page not there is opened or forgotten, or opening alone
/// writes the preference.
#[test]
fn the_storage_opens_on_the_page_chosen_last() {
    let mut t = tree([1600, 1200]);
    let mut h = host();
    assert_eq!(h.sync_storage_pane(0), None);
    assert!(h.toggle_storage(&mut t));
    assert_eq!(h.open_storage_pane(), Some(PANES[0]));
    assert_eq!(h.sync_storage_pane(0), None, "opening writes nothing");
    pick(&mut h, &mut t, PANES[1]);
    assert_eq!(h.sync_storage_pane(0), Some(1));
    assert!(!h.toggle_storage(&mut t));
    assert!(h.toggle_storage(&mut t));
    assert_eq!(h.open_storage_pane(), Some(PANES[1]), "opened again");
    pick(&mut h, &mut t, MATERIALS_SLOT);
    assert_eq!(h.sync_storage_pane(1), Some(14));

    // New sessions: material storage, then a pane that is locked.
    for (pref, pane) in [(14, MATERIALS_SLOT), (5, PANES[0])] {
        let mut t = tree([1600, 1200]);
        let mut next = host();
        assert_eq!(next.sync_storage_pane(pref), None);
        assert!(next.toggle_storage(&mut t));
        assert_eq!(next.open_storage_pane(), Some(pane), "{pref}");
        assert_eq!(next.sync_storage_pane(pref), None, "{pref} stays kept");
    }
}
