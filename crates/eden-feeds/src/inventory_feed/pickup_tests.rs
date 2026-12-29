//! Two pickups: `345` then `320` / `318`.

use eden_client::inventory::{
    BagId, BagSlot, HighDetail, InventoryUpdate, ItemData, PLAYER_INVENTORY_KIND, bag_type,
};
use eden_link::game::ItemMessage;
use eden_ui::game::{FaceHeights, Resources, ScaleInputs, Tree, UiScale, UiScaleLevel};

use super::InventoryHost;

const INV: u16 = 1;
const BACKPACK: u16 = 5;
const ME: u32 = 7;
const SWORD: u32 = 0x37;
const GOLD_ITEM: u32 = 0x36;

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

/// **A pickup the server granted shows**: `345` (the player's) queues
/// the pickup sound (the sword's row, then gold's), `320` raises the gold
/// counter by its amount, and `318` puts the item in the backpack slot it
/// names. A `345` for another agent queues nothing. **Fails if** there is no
/// sound for the player's pickup, a sound for another's, the gold unchanged, or
/// the slot empty.
#[test]
fn a_granted_pickup_sounds_counts_and_fills_the_slot() {
    let mut t = tree();
    let mut h = InventoryHost::default();
    let s = &mut h.store;
    assert!(s.apply(InventoryUpdate::Create {
        inventory: INV,
        kind: PLAYER_INVENTORY_KIND,
    }));
    assert!(s.apply(InventoryUpdate::AddBag {
        inventory: INV,
        bag_type: bag_type::INVENTORY,
        index: 0,
        bag: BagId(BACKPACK),
        slots: 20,
        item: 0,
    }));
    for (item, item_type) in [(SWORD, 27u8), (GOLD_ITEM, 20)] {
        assert!(s.apply(InventoryUpdate::Detail {
            item,
            data: ItemData {
                item_type,
                ..ItemData::default()
            },
            formula: 0,
            salvageable: 0,
            high: Some(HighDetail::default()),
        }));
    }
    h.set_posse(&mut t, None, Some(ME), Vec::new());
    let me = u16::try_from(ME).expect("small");
    h.pump(
        &mut t,
        None,
        vec![
            ItemMessage::Pickup {
                item: GOLD_ITEM,
                agent: me,
            },
            ItemMessage::Gold {
                inventory: INV,
                account: false,
                add: true,
                amount: 1,
            },
        ],
    );
    h.pump(
        &mut t,
        None,
        vec![
            ItemMessage::Pickup {
                item: SWORD,
                agent: me,
            },
            ItemMessage::Place {
                moved: false,
                inventory: INV,
                item: SWORD,
                bag_id: BACKPACK,
                slot: 4,
            },
            ItemMessage::Pickup {
                item: 0x99,
                agent: me + 1,
            },
        ],
    );
    assert_eq!(h.take_pickup_sounds(), [91_611, 91_618]);
    assert_eq!(h.store.gold().0, 1);
    assert_eq!(
        h.store
            .bag_items(BagSlot(0))
            .and_then(|b| b.get(4).copied().flatten()),
        Some(SWORD)
    );
}

/// `351`/`354` reach the store as `DetailReset` (the item table's
/// free first), `350`/`353` as `Detail`. **Fails if** a reset is folded into
/// the plain detail.
#[test]
fn the_detail_resets_reach_the_store_as_resets() {
    use eden_link::game::{ItemDetailHigh, ItemDetailLow};
    let lo = ItemDetailLow {
        item: SWORD,
        file_id: 1,
        item_type: 2,
        material: 0,
        field_22: 0,
        formula: 0,
        salvageable: 0,
        flags: 0,
        value: 0,
    };
    let hi = ItemDetailHigh {
        field_28: 0,
        field_2c: 1,
        name: Vec::new(),
        codes: Vec::new(),
    };
    let reset = |m| matches!(super::update(&m), Some(InventoryUpdate::DetailReset { .. }));
    let plain = |m| matches!(super::update(&m), Some(InventoryUpdate::Detail { .. }));
    assert!(plain(ItemMessage::DetailLow(lo)));
    assert!(plain(ItemMessage::DetailAll(lo, hi.clone())));
    assert!(reset(ItemMessage::DetailLowReset(lo)));
    assert!(reset(ItemMessage::DetailAllReset(lo, hi)));
}
