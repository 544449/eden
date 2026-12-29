//! `/withdraw` and `/deposit` on synthetic gold and a synthetic inventory.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::assert_is_empty,
    reason = "test fixtures"
)]

use std::collections::BTreeMap;

use super::*;
use crate::inventory::{Bag, BagId, BagSlot, HighDetail, ItemData};

fn words(s: &str) -> Vec<String> {
    s.split(' ').map(str::to_owned).collect()
}

/// `CmdGoldItemCommand`'s forms. **Fails if** the suffix, the bound, `max`
/// / `all`, or the item form is read differently.
#[test]
fn the_arguments_read_as_gwtoolbox_reads_them() {
    assert_eq!(parse(&[]), None, "the syntax line");
    assert_eq!(parse(&words("max")), Some(GoldItemArg::Gold(0)));
    assert_eq!(parse(&words("all")), Some(GoldItemArg::Gold(0)));
    assert_eq!(parse(&words("500")), Some(GoldItemArg::Gold(500)));
    assert_eq!(parse(&words("5k")), Some(GoldItemArg::Gold(5000)));
    assert_eq!(parse(&words("5p")), Some(GoldItemArg::Gold(5000)));
    assert_eq!(parse(&words("65536")), None, "past 0xFFFF");
    assert_eq!(parse(&words("x")), None);
    assert_eq!(
        parse(&words("250 921 929")),
        Some(GoldItemArg::Items {
            quantity: 250,
            models: vec![921, 929]
        })
    );
    assert_eq!(parse(&words("250 x")), None);
}

/// GWCA's limits. **Fails if** a limit, the "max" amount or a direction is
/// wrong.
#[test]
fn gold_moves_within_gwca_limits() {
    assert_eq!(
        deposit(0, (30_000, 990_000)),
        Some((20_000, 1_000_000)),
        "max fits"
    );
    assert_eq!(deposit(5_000, (30_000, 0)), Some((25_000, 5_000)));
    assert_eq!(deposit(40_000, (30_000, 0)), None, "more than carried");
    assert_eq!(deposit(1, (30_000, 1_000_000)), None, "storage full");
    assert_eq!(
        withdraw(0, (95_000, 50_000)),
        Some((100_000, 45_000)),
        "max fits"
    );
    assert_eq!(
        withdraw(10_000, (95_000, 50_000)),
        None,
        "past 100k carried"
    );
    assert_eq!(withdraw(10_000, (0, 5_000)), None, "more than stored");
    assert_eq!(withdraw(0, (0, 0)), None, "nothing moves");
    assert_eq!(
        transfer((1, 2)),
        ItemOrder::TransferGold {
            character: 1,
            storage: 2
        }
    );
    assert!(can_access_storage(true, false, false));
    assert!(!can_access_storage(false, false, false), "explorable");
    assert!(!can_access_storage(true, true, false), "pre-Searing");
    assert!(!can_access_storage(true, false, true), "Melandru's Accord");
}

fn stack(model: u32, quantity: u16) -> Item {
    let data = ItemData {
        file_id: model,
        flags: 0x8_0000,
        ..ItemData::default()
    };
    let high = HighDetail {
        model_id: model,
        count: quantity,
        name: crate::agent_text::names::literal_name("stack"),
        codes: Vec::new(),
    };
    Item {
        quantity,
        ..Item::detailed(data, high)
    }
}

fn bag(slot: u8, items: &[(usize, u32)]) -> Bag {
    let mut v = vec![None; 5];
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

/// `RefillUpToQuantity` tops 40 carried up to 100 from storage (60 moved);
/// `StoreItems` puts up to 30 of the carried stack in storage; another
/// model is left alone. **Fails if** the carried count is ignored (100
/// moved), the quantity is not capped, or a wrong model moves.
#[test]
fn the_item_half_refills_and_stores_by_model() {
    const DUST: u32 = 929;
    let items: BTreeMap<u32, Item> = [
        (1, stack(DUST, 40)),
        (2, stack(DUST, 200)),
        (3, stack(7, 5)),
    ]
    .into();
    let inv = Inventory {
        kind: 1,
        bags: vec![
            bag(bag_slot::BACKPACK, &[(0, 1), (1, 3)]),
            bag(bag_slot::STORAGE_1, &[(0, 2)]),
        ],
        gold: 0,
        gold_account: 0,
    };
    let lookup = |i: u32| items.get(&i);
    let prefs = StoragePrefs::default();
    let refill = refill_up_to(
        (100, &[DUST]),
        &inv,
        &lookup,
        (prefs, storage_move::MATERIAL_STACK_MAX),
    );
    let moved: u32 = refill
        .iter()
        .map(|o| match o {
            ItemOrder::MoveQuantity {
                item: 2, quantity, ..
            } => *quantity,
            ItemOrder::Move { item: 2, .. } => 200,
            other => panic!("{other:?}"),
        })
        .sum();
    assert_eq!(moved, 60);
    let store = store_items(
        (30, &[DUST]),
        &inv,
        &lookup,
        (None, prefs),
        storage_move::MATERIAL_STACK_MAX,
    );
    assert!(!store.is_empty(), "expected some");
    assert!(store.iter().all(|o| matches!(
        o,
        ItemOrder::MoveQuantity { item: 1, .. } | ItemOrder::Move { item: 1, .. }
    )));
}

/// Catches `WithdrawItemsByName` ignoring the carried count, moving more than
/// asked, or moving an item of another name.
#[test]
fn a_withdraw_by_name_tops_up_from_storage() {
    let named = |name: &str, quantity: u16| Item {
        high: Some(HighDetail {
            name: crate::agent_text::names::literal_name(name),
            ..stack(1, quantity).high.unwrap_or_else(|| unreachable!())
        }),
        ..stack(1, quantity)
    };
    let items: BTreeMap<u32, Item> = [
        (1, named("Iris", 4)),
        (2, named("Iris", 20)),
        (3, named("Other", 50)),
    ]
    .into();
    let inv = Inventory {
        kind: 1,
        bags: vec![
            bag(bag_slot::BACKPACK, &[(0, 1)]),
            bag(bag_slot::STORAGE_1, &[(0, 3), (1, 2)]),
        ],
        gold: 0,
        gold_account: 0,
    };
    let lookup = |i: u32| items.get(&i);
    let name = crate::agent_text::names::literal_name("Iris").expect("name");
    let sizing = (StoragePrefs::default(), storage_move::MATERIAL_STACK_MAX);
    let orders = withdraw_by_name((15, name.units()), &inv, &lookup, sizing);
    let moved: Vec<(u32, u32)> = orders
        .iter()
        .map(|o| match o {
            ItemOrder::MoveQuantity { item, quantity, .. } => (*item, *quantity),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        moved.iter().map(|m| m.1).sum::<u32>(),
        11,
        "15 less the 4 carried"
    );
    assert!(moved.iter().all(|m| m.0 == 2), "{moved:?}");
    assert!(withdraw_by_name((4, name.units()), &inv, &lookup, sizing).is_empty());
}
