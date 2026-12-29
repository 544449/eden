//! The Inventory dialog's docked bag survives a close and a new
//! session (value preference `9 InventoryBag`).

use eden_client::inventory::{BagId, InventoryUpdate, PLAYER_INVENTORY_KIND, bag_type};
use eden_client::ui_forms::UiForms;
use eden_ui::game::{FaceHeights, Resources, ScaleInputs, Tree, UiScale, UiScaleLevel};

use super::InventoryHost;

const FORMS: &str = "[Inventory-Equipment]\nDefSize=239,300\n[Inventory-Bags]\nDefSize=239,40\n";
const INV: u16 = 1;

fn tree() -> Tree {
    let res = Resources::synthetic(FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    });
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        [1280, 800],
    ))
}

/// A host carrying a backpack (slot 0) and a belt pouch (slot 1).
fn host() -> InventoryHost {
    let mut host = InventoryHost::default();
    assert!(host.store.apply(InventoryUpdate::Create {
        inventory: INV,
        kind: PLAYER_INVENTORY_KIND,
    }));
    for index in 0..2u8 {
        assert!(host.store.apply(InventoryUpdate::AddBag {
            inventory: INV,
            bag_type: bag_type::INVENTORY,
            index,
            bag: BagId(u16::from(index) + 5),
            slots: 10,
            item: 0,
        }));
    }
    host
}

fn docked(host: &InventoryHost) -> Option<usize> {
    host.equip
        .as_ref()
        .and_then(eden_ui::game::inventory::equipment::EquipmentWindow::docked_bag)
}

/// **Fails if** docking a bag writes no pref, undocking clears it (the client
/// keeps it), the dialog reopens without the bag, or a new host seeded from the
/// pref does not dock it.
#[test]
fn the_docked_bag_is_kept_across_closes_and_sessions() {
    let forms = UiForms::parse(FORMS.as_bytes()).expect("forms");
    let mut t = tree();
    let mut h = host();
    assert_eq!(h.sync_attached_bag(0), None, "nothing owed at first");
    h.toggle_equipment(&mut t, Some(&forms));
    assert_eq!(docked(&h), None, "pref 0: no bag");
    h.toggle_docked(1);
    assert_eq!(
        h.sync_attached_bag(0),
        Some(2),
        "pref value 9 set to bag + 1"
    );
    h.toggle_docked(1);
    assert_eq!(docked(&h), None);
    assert_eq!(h.sync_attached_bag(2), None, "undocking writes nothing");
    h.toggle_docked(1);
    h.toggle_equipment(&mut t, Some(&forms));
    h.toggle_equipment(&mut t, Some(&forms));
    assert_eq!(docked(&h), Some(1), "reopened with the bag docked");
    // A new session: the pref read in, the dialog opened.
    let mut next = host();
    let mut t2 = tree();
    assert_eq!(next.sync_attached_bag(2), None);
    next.toggle_equipment(&mut t2, Some(&forms));
    assert_eq!(docked(&next), Some(1));
    // A bag no longer carried is not docked.
    let mut gone = InventoryHost::default();
    assert_eq!(gone.sync_attached_bag(2), None);
    gone.toggle_equipment(&mut t2, Some(&forms));
    assert_eq!(docked(&gone), None);
}

/// A basic bag's page is titled with its bag item's coded name; a slot without
/// a bag item, or a bag whose item has no details yet, has none; the name is
/// composed once.
///
/// Fails if `bag_view` leaves out the title.
#[test]
fn a_carried_bags_header_names_its_bag() {
    use eden_client::inventory::{BagSlot, HighDetail, ItemData};
    use eden_client::ui_strings::{StringKey, StringService};
    const BAG_ITEM: u32 = 50;
    let mut t = tree();
    let mut service = StringService::unavailable();
    let mut h = InventoryHost::default();
    assert!(h.store.apply(InventoryUpdate::Create {
        inventory: INV,
        kind: PLAYER_INVENTORY_KIND,
    }));
    for (index, item) in [(0u8, BAG_ITEM), (1, 0), (2, BAG_ITEM + 1)] {
        assert!(h.store.apply(InventoryUpdate::AddBag {
            inventory: INV,
            bag_type: bag_type::INVENTORY,
            index,
            bag: BagId(u16::from(index) + 5),
            slots: 10,
            item,
        }));
    }
    h.store.apply(InventoryUpdate::Detail {
        item: BAG_ITEM,
        data: ItemData::default(),
        formula: 1,
        salvageable: 0,
        high: Some(HighDetail {
            model_id: 0,
            count: 1,
            name: eden_client::guild_window::coded_wire(0x2c2, &[]),
            codes: Vec::new(),
        }),
    });
    h.name_bags(&mut t, None, &mut service);
    let title = |h: &InventoryHost, slot| h.bag_view(BagSlot(slot)).and_then(|v| v.title);
    assert!(
        matches!(title(&h, 0), Some(StringKey::Wire(_))),
        "the backpack's name"
    );
    assert_eq!(title(&h, 1), None, "no bag item");
    assert_eq!(title(&h, 2), None, "no details yet");
    let first = title(&h, 0);
    h.name_bags(&mut t, None, &mut service);
    assert_eq!(title(&h, 0), first, "composed once");
}
