//! The Ctrl+click storage moves on a synthetic inventory.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use std::collections::BTreeMap;

use super::*;
use crate::inventory::{Bag, BagId, HighDetail, ItemData};

fn item(file_id: u32, item_type: u8, flags: u32, quantity: u16, codes: Vec<u32>) -> Item {
    let data = ItemData {
        file_id,
        item_type,
        flags,
        ..ItemData::default()
    };
    let high = HighDetail {
        model_id: 1,
        count: quantity,
        name: crate::agent_text::names::literal_name(&format!("f{file_id}")),
        codes,
    };
    Item {
        quantity,
        ..Item::detailed(data, high)
    }
}

/// A bag at `slot` (bag id `100 + slot`) of `capacity` with `items`.
fn bag(slot: u8, capacity: usize, items: &[(usize, u32)]) -> Bag {
    let mut v = vec![None; capacity];
    for &(at, id) in items {
        v[at] = Some(id);
    }
    Bag {
        bag_type: 0,
        slot: Some(BagSlot(slot)),
        id: BagId(100 + u16::from(slot)),
        item: 0,
        items: v,
    }
}

fn inv(bags: Vec<Bag>) -> Inventory {
    Inventory {
        kind: 1,
        bags,
        gold: 0,
        gold_account: 0,
    }
}

const STACKS: u32 = 0x8_0000;
const BONE_FILE: u32 = 900;
/// Modifier `9480` with `arg1` = material slot 0 (Bone).
const BONE_SLOT: u32 = 9480 << 16;

fn run(id: u32, inv: &Inventory, items: &BTreeMap<u32, Item>, open: Option<u8>) -> Vec<ItemOrder> {
    let lookup = |i: u32| items.get(&i);
    let prefs = StoragePrefs {
        ctrl_click: true,
        ..StoragePrefs::default()
    };
    plan(id, inv, &lookup, open, prefs)
}

#[test]
fn a_ctrl_click_moves_only_with_its_switch_in_an_outpost() {
    let p = StoragePrefs::default();
    assert!(!p.ctrl_click && p.to_current_pane && !p.materials_to_current_pane);
    let on = StoragePrefs {
        ctrl_click: true,
        ..p
    };
    assert!(on.moves_on_click(true, true));
    assert!(!on.moves_on_click(false, true));
    assert!(!on.moves_on_click(true, false));
    assert!(!p.moves_on_click(true, true));
}

#[test]
fn a_stack_completes_storage_stacks_then_takes_an_empty_slot() {
    // 30 of a stackable item in the backpack; storage pane 1 holds 240 of
    // it in slot 2.
    let items = BTreeMap::from([
        (1, item(50, 30, STACKS, 30, Vec::new())),
        (2, item(50, 30, STACKS, 240, Vec::new())),
    ]);
    let inv = inv(vec![
        bag(bag_slot::BACKPACK, 5, &[(0, 1)]),
        bag(bag_slot::STORAGE_1, 5, &[(2, 2)]),
    ]);
    let orders = run(1, &inv, &items, None);
    assert_eq!(
        orders,
        vec![
            ItemOrder::MoveQuantity {
                item: 1,
                quantity: 10,
                bag: BagId(107),
                slot: 2
            },
            ItemOrder::MoveQuantity {
                item: 1,
                quantity: 20,
                bag: BagId(107),
                slot: 0
            },
        ]
    );
}

#[test]
fn a_whole_item_goes_to_the_open_pane_first_with_one_move() {
    let items = BTreeMap::from([(1, item(60, 2, 0, 1, Vec::new()))]);
    let inv = inv(vec![
        bag(bag_slot::BACKPACK, 5, &[(0, 1)]),
        bag(bag_slot::STORAGE_1, 5, &[]),
        bag(bag_slot::STORAGE_1 + 1, 5, &[(0, 9)]),
    ]);
    // Closed storage: the first empty slot of pane 1.
    assert_eq!(
        run(1, &inv, &items, None),
        vec![ItemOrder::Move {
            item: 1,
            bag: BagId(107),
            slot: 0
        }]
    );
    // Pane 2 open: its first empty slot (`move_item_to_current_storage_pane`).
    assert_eq!(
        run(1, &inv, &items, Some(bag_slot::STORAGE_1 + 1)),
        vec![ItemOrder::Move {
            item: 1,
            bag: BagId(108),
            slot: 1
        }]
    );
}

#[test]
fn a_material_goes_to_its_material_storage_slot() {
    let items = BTreeMap::from([
        (1, item(BONE_FILE, 11, STACKS, 20, vec![BONE_SLOT])),
        (2, item(BONE_FILE, 11, STACKS, 240, vec![BONE_SLOT])),
    ]);
    let inv = inv(vec![
        bag(bag_slot::BACKPACK, 5, &[(0, 1)]),
        bag(bag_slot::MATERIAL_STORAGE, 36, &[(0, 2)]),
        bag(bag_slot::STORAGE_1, 5, &[]),
    ]);
    // 10 fill the material slot to 250; the rest to storage.
    assert_eq!(
        run(1, &inv, &items, None),
        vec![
            ItemOrder::MoveQuantity {
                item: 1,
                quantity: 10,
                bag: BagId(105),
                slot: 0
            },
            ItemOrder::MoveQuantity {
                item: 1,
                quantity: 10,
                bag: BagId(107),
                slot: 0
            },
        ]
    );
}

#[test]
fn a_storage_item_goes_to_the_carried_bags_and_the_unclaimed_rest_to_storage() {
    let items = BTreeMap::from([
        (1, item(70, 2, 0, 1, Vec::new())),
        (2, item(71, 2, 0, 1, Vec::new())),
        (3, item(72, 2, 0, 1, Vec::new())),
    ]);
    // The backpack is full; bag 1 has a free slot 1.
    let full = inv(vec![
        bag(bag_slot::BACKPACK, 1, &[(0, 3)]),
        bag(bag_slot::BACKPACK + 2, 2, &[]),
        bag(bag_slot::STORAGE_1, 2, &[(0, 1)]),
        bag(bag_slot::UNCLAIMED, 2, &[(0, 2)]),
    ]);
    assert_eq!(
        run(1, &full, &items, None),
        vec![ItemOrder::Move {
            item: 1,
            bag: BagId(102),
            slot: 0
        }]
    );
    // No carried room: an unclaimed item goes to storage instead.
    let none = inv(vec![
        bag(bag_slot::BACKPACK, 1, &[(0, 3)]),
        bag(bag_slot::STORAGE_1, 2, &[(0, 1)]),
        bag(bag_slot::UNCLAIMED, 2, &[(0, 2)]),
    ]);
    assert_eq!(
        run(2, &none, &items, None),
        vec![ItemOrder::Move {
            item: 2,
            bag: BagId(107),
            slot: 1
        }]
    );
    assert!(
        run(1, &none, &items, None).is_empty(),
        "no room: nothing sent"
    );
}

#[test]
fn a_birthday_present_is_refused() {
    let items = BTreeMap::from([(1, item(BIRTHDAY_PRESENT_FILE, 9, 0, 1, Vec::new()))]);
    let inv = inv(vec![
        bag(bag_slot::BACKPACK, 2, &[(0, 1)]),
        bag(bag_slot::STORAGE_1, 2, &[]),
    ]);
    assert!(run(1, &inv, &items, None).is_empty(), "nothing moves");
}

// --- storage: the extras -------------------------------------------------

/// GWCA's `GetMaterialStorageStackSize`: 250 per upgrade on 250; an
/// upgraded material slot takes past 250, and Shift+Ctrl's quantity caps
/// the move. Catches the upgrade ignored, the size off by one upgrade, or the
/// quantity ignored.
#[test]
fn an_upgraded_material_slot_holds_more_and_a_split_moves_its_part() {
    assert_eq!(material_stack_size(0), 250);
    assert_eq!(material_stack_size(1), 500);
    assert_eq!(material_stack_size(9), 2500);
    assert_eq!(material_stack_size(u32::MAX), u16::MAX);
    let items = BTreeMap::from([
        (1, item(BONE_FILE, 11, STACKS, 20, vec![BONE_SLOT])),
        (2, item(BONE_FILE, 11, STACKS, 240, vec![BONE_SLOT])),
    ]);
    let inv = inv(vec![
        bag(bag_slot::BACKPACK, 5, &[(0, 1)]),
        bag(bag_slot::MATERIAL_STORAGE, 36, &[(0, 2)]),
        bag(bag_slot::STORAGE_1, 5, &[]),
    ]);
    let lookup = |i: u32| items.get(&i);
    let prefs = StoragePrefs {
        ctrl_click: true,
        ..StoragePrefs::default()
    };
    let size = |quantity, total| Sizing {
        quantity,
        material_max: material_stack_size(total),
    };
    assert_eq!(
        plan_sized(1, &inv, &lookup, None, prefs, size(u16::MAX, 1)),
        vec![ItemOrder::Move {
            item: 1,
            bag: BagId(105),
            slot: 0
        }],
        "all 20 into the 500 slot"
    );
    assert_eq!(
        plan_sized(1, &inv, &lookup, None, prefs, size(5, 0)),
        vec![ItemOrder::MoveQuantity {
            item: 1,
            quantity: 5,
            bag: BagId(105),
            slot: 0
        }],
        "the prompt's 5"
    );
}

/// `ItemClickCallback`'s order: Ctrl on a kit runs its job (only with its
/// switch), else Ctrl moves in an outpost (Shift on a stack asks first);
/// Alt offers only with its switch and an outpost trade; the double click
/// offers by default. Catches a kit job without its switch, the move before the
/// kits, Shift ignored or asking for one item, Alt offering without a trade, or
/// the double click off by default.
#[test]
fn a_click_runs_gwtoolboxs_extras_in_order() {
    let ctrl = ClickMods {
        ctrl: true,
        ..ClickMods::default()
    };
    let shift = ClickMods {
        shift: true,
        ..ctrl
    };
    let alt = ClickMods {
        alt: true,
        ..ClickMods::default()
    };
    let off = StoragePrefs::default();
    let on = StoragePrefs {
        ctrl_click: true,
        identify_all_on_ctrl_click: true,
        salvage_all_on_ctrl_click: true,
        trade_on_alt_click: true,
        ..off
    };
    let c = |p, kit, m, outpost, q, trade| on_click(p, kit, m, outpost, q, trade);
    assert_eq!(
        c(off, KitKind::Identify, ctrl, true, 1, false),
        ClickAction::None
    );
    assert_eq!(
        c(on, KitKind::Identify, ctrl, false, 1, false),
        ClickAction::IdentifyAll
    );
    assert_eq!(
        c(on, KitKind::Salvage, ctrl, false, 1, false),
        ClickAction::SalvageAll
    );
    assert_eq!(
        c(on, KitKind::Other, ctrl, true, 5, false),
        ClickAction::Move
    );
    assert_eq!(
        c(on, KitKind::Other, ctrl, false, 5, false),
        ClickAction::None
    );
    assert_eq!(
        c(on, KitKind::Other, shift, true, 5, false),
        ClickAction::SplitPrompt
    );
    assert_eq!(
        c(on, KitKind::Other, shift, true, 1, false),
        ClickAction::Move
    );
    assert_eq!(
        c(on, KitKind::Other, alt, true, 1, true),
        ClickAction::Offer
    );
    assert_eq!(
        c(on, KitKind::Other, alt, true, 1, false),
        ClickAction::None
    );
    assert_eq!(
        c(off, KitKind::Other, alt, true, 1, true),
        ClickAction::None
    );
    assert!(off.trade_on_double_click && !off.trade_on_alt_click);
    assert!(offers_on_double_click(off, true, true));
    assert!(!offers_on_double_click(off, false, true));
    assert!(!offers_on_double_click(off, true, false));
}

/// The trade offer's first step: a storage item moves whole to the first
/// empty carried slot; an inventory item needs nothing first. Catches an
/// inventory item moved, or a storage item offered from storage.
#[test]
fn a_storage_item_comes_to_the_bags_before_its_offer() {
    let items = BTreeMap::from([
        (1, item(70, 2, 0, 3, Vec::new())),
        (2, item(71, 2, 0, 1, Vec::new())),
    ]);
    let inv = inv(vec![
        bag(bag_slot::BACKPACK, 2, &[(0, 2)]),
        bag(bag_slot::STORAGE_1, 2, &[(1, 1)]),
    ]);
    let lookup = |i: u32| items.get(&i);
    assert_eq!(to_carried_for_trade(2, &inv, &lookup), None);
    assert_eq!(
        to_carried_for_trade(1, &inv, &lookup),
        Some(vec![ItemOrder::Move {
            item: 1,
            bag: BagId(100),
            slot: 1
        }])
    );
}

/// `CanOfferToTrade`: a tradable item while the trade is
/// open, not already offered, fewer than seven offered; the `0x100` bit
/// refuses it. Catches `IsTradable` dropped, or the offered / seven checks.
#[test]
fn only_a_tradable_item_not_yet_offered_goes_to_the_trade() {
    use crate::inventory::trade::{MAX_OFFER_ITEMS, TradeItem, TradeSession};
    let free = item(10, 0, 0, 1, Vec::new());
    let bound = item(11, 0, NOT_TRADABLE, 1, Vec::new());
    let mut trade = TradeSession::default();
    trade.open = true;
    assert!(can_offer_to_trade(1, &free, &trade));
    assert!(!can_offer_to_trade(2, &bound, &trade), "not tradable");
    trade.mine.items.push(TradeItem {
        item: 1,
        quantity: 1,
    });
    assert!(!can_offer_to_trade(1, &free, &trade), "already offered");
    assert!(can_offer_to_trade(3, &free, &trade));
    trade.mine.items = (100..)
        .take(MAX_OFFER_ITEMS)
        .map(|item| TradeItem { item, quantity: 1 })
        .collect();
    assert!(!can_offer_to_trade(3, &free, &trade), "seven offered");
    trade.mine.items.clear();
    trade.open = false;
    assert!(!can_offer_to_trade(3, &free, &trade), "no trade");
}

/// Deposit All Materials moves each carried material stack whole to its own
/// slot, in bag order, onto an empty, a partial or a full slot alike;
/// nothing without a carried material or without material storage.
/// Catches a planner that splits by the room left, skips a full slot, takes a
/// stored material or an item with no element.
#[test]
fn deposit_all_materials_moves_every_carried_material_whole() {
    let material = |slot: u32, quantity| {
        let codes = vec![BONE_SLOT | slot << 8];
        item(BONE_FILE + slot, TYPE_MATERIALS, STACKS, quantity, codes)
    };
    let items = BTreeMap::from([
        (1, material(0, 250)),
        (2, item(50, 30, STACKS, 30, Vec::new())),
        (3, material(5, 20)),
        (4, material(9, 7)),
        (5, material(0, 250)),
        (6, material(5, 240)),
    ]);
    let lookup = |i: u32| items.get(&i);
    let storage = || bag(bag_slot::MATERIAL_STORAGE, 41, &[(0, 5), (5, 6)]);
    let carried = || {
        vec![
            bag(bag_slot::BACKPACK, 5, &[(0, 1), (1, 2)]),
            bag(bag_slot::EQUIPMENT_PACK, 5, &[(4, 3)]),
            bag(bag_slot::STORAGE_1, 5, &[(0, 4)]),
        ]
    };
    let mut bags = carried();
    bags.push(storage());
    let to = |item, slot| ItemOrder::Move {
        item,
        bag: BagId(105),
        slot,
    };
    assert_eq!(
        deposit_materials(&inv(bags), &lookup),
        vec![to(1, 0), to(3, 5)]
    );
    assert_eq!(deposit_materials(&inv(carried()), &lookup), vec![]);
    let none = vec![bag(bag_slot::BACKPACK, 5, &[(1, 2)]), storage()];
    assert_eq!(deposit_materials(&inv(none), &lookup), vec![]);
}

/// GWCA's `MaterialSlot::BronzeZCoin` is 38: Amber Chunk (36) and Jadeite
/// Shard (37) have a material storage slot, a Z-coin's 38 has none.
#[test]
fn amber_and_jadeite_have_a_material_slot_and_a_zcoin_has_none() {
    let at = |slot: u32| {
        item(
            BONE_FILE,
            TYPE_MATERIALS,
            STACKS,
            1,
            vec![BONE_SLOT | slot << 8],
        )
    };
    assert_eq!(material_slot(&at(36)), Some(36));
    assert_eq!(material_slot(&at(37)), Some(37));
    assert_eq!(material_slot(&at(38)), None);
}
