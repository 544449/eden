//! GWToolbox's `Modules/VendorFix.cpp` (`origin/dev`
//! `090f4ef59`) works around a client defect: a collector or crafter window
//! just created does not see an inventory item past the 56th until that
//! item's slot is updated, so `VendorFix` replays `kInventorySlotCleared` /
//! `kInventorySlotUpdated` for every item of the backpack, the belt pouch,
//! both bags and the equipped items on the window's create (`RefreshVendorItems`
//! 16–48, hooked on the collector and crafter page create callbacks
//! 75–86).
//!
//! **Eden has no such window cache to repair.** Its crafter and collector
//! read the inventory store directly at every use: the crafter's material
//! counts are `vendor::craft::ElementCache::of`, a walk over every basic bag
//! slot, and the collector's stacks come from the same store. So the fix is a
//! test, not code: an item at any place in the bags, the 57th and the last
//! included, is counted the moment the window asks.
//!
//! Source: behaviour read from GWToolbox++ (MIT).

#[cfg(test)]
mod tests {
    use crate::inventory::bag_type;
    use crate::inventory::{
        BagId, HighDetail, InventoryStore, InventoryUpdate, ItemData, PLAYER_INVENTORY_KIND,
    };
    use crate::vendor::craft::{ElementCache, MATERIAL_TYPE};

    const INV: u16 = 1;
    /// The four carried bags' slots and sizes (backpack, belt pouch, bag 1,
    /// bag 2): 20 + 5 + 20 + 20 = 65 places.
    const BAGS: [(u8, u8); 4] = [(0, 20), (1, 5), (2, 20), (3, 20)];
    /// The item element's code id.
    const ELEMENT_CODE: u32 = 0x250;
    /// A material's element (any in the table).
    const ELEMENT: u32 = 3;

    /// A store whose four bags are full: every item a plain item but the
    /// last, a material of [`ELEMENT`] at place 65 (well past the 56th).
    fn full_bags() -> InventoryStore {
        let mut s = InventoryStore::default();
        assert!(s.apply(InventoryUpdate::Create {
            inventory: INV,
            kind: PLAYER_INVENTORY_KIND,
        }));
        let mut id = 0_u32;
        let total: u32 = BAGS.iter().map(|&(_, n)| u32::from(n)).sum();
        for (index, slots) in BAGS {
            let bag = BagId(u16::from(index) + 1);
            assert!(s.apply(InventoryUpdate::AddBag {
                inventory: INV,
                bag_type: bag_type::INVENTORY,
                index,
                bag,
                slots,
                item: 0,
            }));
            for slot in 0..slots {
                id = id.saturating_add(1);
                let material = id == total;
                let codes = if material {
                    vec![(ELEMENT_CODE << 20) | (ELEMENT << 8)]
                } else {
                    Vec::new()
                };
                assert!(s.apply(InventoryUpdate::Detail {
                    item: id,
                    data: ItemData {
                        file_id: 1,
                        item_type: if material { MATERIAL_TYPE } else { 0 },
                        material: 0,
                        color: 0,
                        value: 0,
                        flags: 0,
                    },
                    formula: 0,
                    salvageable: 0,
                    high: Some(HighDetail {
                        model_id: 0,
                        count: 1,
                        name: None,
                        codes,
                    }),
                }));
                assert!(s.apply(InventoryUpdate::Place {
                    inventory: INV,
                    item: id,
                    bag,
                    slot,
                }));
            }
        }
        s
    }

    /// `VendorFix`'s case: an item past the 56th (here the 65th, the last
    /// place of bag 2) is seen by the crafter's material walk as soon as it
    /// is asked, with no slot refresh.
    #[test]
    fn an_item_past_the_56th_is_counted_at_once() {
        let store = full_bags();
        let cache = ElementCache::of(&store);
        assert_eq!(cache.stacks_of(ELEMENT).len(), 1, "the 65th item");
        assert_eq!(cache.stacks_of(ELEMENT)[0].0, 65);
    }
}
