//! Two equips (`CtoS 48`), each answered by `338 InventorySwap` then `159` /
//! `162` and no `318` / `331`.

use eden_client::inventory::{BagSlot, InventoryUpdate, PLAYER_INVENTORY_KIND, bag_type};
use eden_client::weapon_bar::EquipSets;
use eden_link::game::{ItemDetailLow, ItemMessage};
use eden_ui::game::{FaceHeights, Resources, ScaleInputs, Tree, UiScale, UiScaleLevel};

use super::InventoryHost;

const INV: u16 = 1;
const BACKPACK: u16 = 5;
const EQUIPPED: u16 = 6;
const STORAGE: u16 = 7;
const SWORD: u32 = 0x37;
const AXE: u32 = 0x38;
const STORED: u32 = 0x39;
/// The backpack slot the sword starts in.
const SLOT: u8 = 4;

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

fn detail(item: u32) -> ItemMessage {
    ItemMessage::DetailLow(ItemDetailLow {
        item,
        file_id: 1,
        item_type: 2,
        material: 0,
        field_22: 0,
        formula: 0,
        salvageable: 0,
        flags: 0,
        value: 0,
    })
}

fn bag(bag_type: u8, index: u8, bag_id: u16, slots: u8) -> ItemMessage {
    ItemMessage::AddBag {
        inventory: INV,
        bag_type,
        index,
        bag_id,
        slots,
        item: 0,
    }
}

fn place(item: u32, bag_id: u16, slot: u8) -> ItemMessage {
    ItemMessage::Place {
        moved: false,
        inventory: INV,
        item,
        bag_id,
        slot,
    }
}

/// The join: the inventory, a backpack, the equipped bag, a storage pane;
/// the axe in the lead hand, the sword in the backpack, an item in storage.
fn joined(t: &mut Tree) -> InventoryHost {
    let mut h = InventoryHost::default();
    h.pump(
        t,
        None,
        vec![
            ItemMessage::Create {
                inventory: INV,
                kind: PLAYER_INVENTORY_KIND,
            },
            bag(bag_type::INVENTORY, 0, BACKPACK, 20),
            bag(bag_type::EQUIPPED, 0, EQUIPPED, 9),
            bag(bag_type::STORAGE, 8, STORAGE, 20),
            detail(SWORD),
            detail(AXE),
            detail(STORED),
            place(AXE, EQUIPPED, 0),
            place(SWORD, BACKPACK, SLOT),
            place(STORED, STORAGE, 0),
        ],
    );
    h
}

/// One equip's tick: `338 {key, a, b}`, then `159` / `162` for the player.
fn equip_tick(key: u16, a: u32, b: u32) -> Vec<ItemMessage> {
    let notify = |float| ItemMessage::AgentNotify {
        id: 1,
        agent: 7,
        src: 0,
        value: 0,
        float,
    };
    vec![
        ItemMessage::Swap {
            inventory: key,
            a,
            b,
        },
        notify(false),
        notify(true),
    ]
}

fn backpack_slot(h: &InventoryHost) -> Option<u32> {
    h.store
        .bag_items(BagSlot(0))
        .and_then(|b| b.get(usize::from(SLOT)).copied().flatten())
}

/// **Two equips**: the first `338` puts the sword in the lead hand and the axe
/// in the sword's backpack slot; the second trades them back; the hands the
/// weapon set takes (`weapon_hands` → `EquipSets::hands_changed`) follow each.
/// With the `338`'s key equal to the `324` id and with another key (the client
/// never compares it). **Fails if** a hand or the slot is unchanged after a
/// swap, or the weapon set's active pair keeps the old item.
#[test]
fn two_equips_land_in_the_hands_and_the_weapon_set() {
    for key in [INV, INV + 1] {
        let mut t = tree();
        let mut h = joined(&mut t);
        let mut sets = EquipSets::default();
        assert!(sets.update(0, AXE, 0));
        assert_eq!(h.weapon_hands(), [Some(AXE), None]);

        let before = h.weapon_hands();
        h.pump(&mut t, None, equip_tick(key, SWORD, AXE));
        let hands = h.weapon_hands();
        assert_eq!(hands, [Some(SWORD), None], "key {key}");
        assert_eq!(backpack_slot(&h), Some(AXE), "key {key}");
        assert_ne!(hands, before);
        sets.hands_changed(hands[0], hands[1]);
        assert_eq!(sets.pairs[0].lead, Some(SWORD));

        h.pump(&mut t, None, equip_tick(key, AXE, SWORD));
        let hands = h.weapon_hands();
        assert_eq!(hands, [Some(AXE), None], "key {key}");
        assert_eq!(backpack_slot(&h), Some(SWORD), "key {key}");
        sets.hands_changed(hands[0], hands[1]);
        assert_eq!(sets.pairs[0].lead, Some(AXE));
        assert!(
            h.take_set_removals().is_empty(),
            "no storage bag in these swaps"
        );
    }
}

/// **A swap with storage**: the inventory's swap
/// removes from every equip set the item going into the storage bag (type
/// 4): the axe, swapped from the hand into the storage slot, leaves the
/// sets (`EquipSets::remove_item`); the stored item comes out to the hand.
/// **Fails if** the axe stays in a set, or the item leaving storage is removed.
#[test]
fn a_swap_into_storage_takes_the_item_out_of_the_weapon_sets() {
    let mut t = tree();
    let mut h = joined(&mut t);
    let mut sets = EquipSets::default();
    assert!(sets.update(0, AXE, 0));
    assert!(sets.update(1, SWORD, AXE));
    h.pump(&mut t, None, equip_tick(INV, STORED, AXE));
    assert_eq!(h.weapon_hands(), [Some(STORED), None]);
    let removed = h.take_set_removals();
    assert_eq!(removed, [AXE]);
    for item in removed {
        assert!(sets.remove_item(item));
    }
    assert_eq!(sets.pairs[0].lead, None);
    assert_eq!((sets.pairs[1].lead, sets.pairs[1].off), (Some(SWORD), None));
    assert!(!sets.remove_item(AXE), "nothing left to remove");
    // An item in no slot: Eden refuses.
    assert!(!h.store.apply(InventoryUpdate::Swap {
        inventory: INV,
        a: 0x99,
        b: SWORD,
    }));
}

/// `/chest` closing the storage window closes its gold prompt too, as the
/// close box does: the prompt's OK would still send a transfer. **Fails if**
/// the toggle leaves the prompt open.
#[test]
fn the_chest_toggle_closes_the_gold_prompt() {
    let mut t = tree();
    let mut inv = InventoryHost::default();
    assert!(inv.toggle_storage(&mut t), "the window opens");
    let forms = eden_client::ui_forms::UiForms::parse(
        b"[GmGoldSplit]\nDefSize=300,150\n[GmGoldEdit]\nDefSize=200,24\n",
    )
    .expect("forms");
    let prompt = eden_ui::game::inventory::gold::GoldSplit::open(&mut t, &forms, 1, 2, 100)
        .expect("the prompt");
    inv.split = Some((prompt, super::Transfer::Deposit));
    assert!(!inv.toggle_storage(&mut t), "the window closes");
    assert!(inv.split.is_none(), "the prompt with it");
}
