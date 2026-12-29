use super::*;
use crate::inventory::{HighDetail, InventoryUpdate, ItemData, PLAYER_INVENTORY_KIND, bag_type};

const INV: u16 = 1;

/// A store with the Backpack (slot 0) and the Equipment Pack (slot 4),
/// two slots each.
fn store() -> InventoryStore {
    let mut s = InventoryStore::default();
    assert!(s.apply(InventoryUpdate::Create {
        inventory: INV,
        kind: PLAYER_INVENTORY_KIND,
    }));
    for index in [0, LAST_BAG_PACK] {
        assert!(s.apply(InventoryUpdate::AddBag {
            inventory: INV,
            bag_type: bag_type::INVENTORY,
            index,
            bag: BagId(10 + u16::from(index)),
            slots: 2,
            item: 0,
        }));
    }
    s
}

fn put(s: &mut InventoryStore, id: u32, item_type: u8, bag: u8) {
    assert!(s.apply(InventoryUpdate::Detail {
        item: id,
        data: ItemData {
            file_id: id,
            item_type,
            ..ItemData::default()
        },
        formula: 0,
        salvageable: 0,
        high: Some(HighDetail {
            model_id: id,
            count: 1,
            name: None,
            codes: Vec::new(),
        }),
    }));
    assert!(s.apply(InventoryUpdate::Place {
        inventory: INV,
        item: id,
        bag: BagId(10 + u16::from(bag)),
        slot: 0,
    }));
}

/// Catches `sort_equipment_pack` off still sorting the pack, or on leaving it
/// out (its salvage kit not moved to the Backpack's first slot).
#[test]
fn the_equipment_pack_is_sorted_only_when_asked() {
    let mut s = store();
    put(&mut s, 1, t::AXE, 0);
    put(&mut s, 2, t::SALVAGE, LAST_BAG_PACK);
    assert_eq!(
        SortJob::new(false).step(&s, 0),
        Step::Done,
        "the Backpack is in order"
    );
    let Step::SendAll(orders) = SortJob::new(true).step(&s, 0) else {
        panic!("moves expected");
    };
    assert!(
        orders.iter().any(|o| matches!(
            o,
            ItemOrder::Move { item: 2, slot: 0, bag } if *bag == BagId(10)
        )),
        "{orders:?}"
    );
}
