#![allow(clippy::expect_used, reason = "test fixtures")]

use super::*;

const ITEM: u32 = 7;
/// Profession id 2, Ranger.
const RANGER: u8 = 2;

fn detail(store: &mut InventoryStore) -> bool {
    store.apply(InventoryUpdate::Detail {
        item: ITEM,
        data: ItemData::default(),
        formula: 0,
        salvageable: 0,
        high: None,
    })
}

/// Adds bag `id` of `slots` slots at index 0.
fn add_bag(store: &mut InventoryStore, inventory: u16, bag_type: u8, id: u16, slots: u8) -> bool {
    store.apply(InventoryUpdate::AddBag {
        inventory,
        bag_type,
        index: 0,
        bag: BagId(id),
        slots,
        item: 0,
    })
}

/// The player's inventory `1` with these `(bag_type, id, slots)` bags.
fn store_with_bags(bags: &[(u8, u16, u8)]) -> InventoryStore {
    let mut store = InventoryStore::default();
    assert!(store.apply(InventoryUpdate::Create {
        inventory: 1,
        kind: PLAYER_INVENTORY_KIND,
    }));
    for &(bag_type, id, slots) in bags {
        assert!(add_bag(&mut store, 1, bag_type, id, slots), "bag {id}");
    }
    store
}

/// `346` sets the item's profession; a detail (the low-detail add) resets it to 0xb;
/// an unknown item is ignored.
#[test]
fn a_detail_resets_the_profession_346_sets() {
    let mut store = InventoryStore::default();
    let profession = |store: &InventoryStore| store.item(ITEM).expect("the item").profession;
    assert!(!store.apply(InventoryUpdate::Profession {
        item: ITEM,
        profession: RANGER,
    }));
    assert!(detail(&mut store));
    assert_eq!(profession(&store), NO_PROFESSION);
    assert!(store.apply(InventoryUpdate::Profession {
        item: ITEM,
        profession: RANGER,
    }));
    assert_eq!(profession(&store), RANGER);
    assert!(detail(&mut store));
    assert_eq!(profession(&store), NO_PROFESSION);
}

/// A `350`/`353` re-detail keeps a placed item's place; a `351`/`354` (the item
/// table's free before the low-detail add) leaves the fresh item placed
/// nowhere. Fails on the reset keeping the place, or the plain detail losing
/// it.
#[test]
fn a_detail_reset_frees_the_item_a_detail_keeps_it_placed() {
    let mut store = store_with_bags(&[(bag_type::INVENTORY, 10, 9)]);
    assert!(detail(&mut store));
    assert!(store.apply(InventoryUpdate::Place {
        inventory: 1,
        item: ITEM,
        bag: BagId(10),
        slot: 3,
    }));
    let at = |store: &InventoryStore| store.item(ITEM).expect("the item").at;
    assert_eq!(at(&store), Some((1, BagId(10), 3)));
    assert!(detail(&mut store));
    assert_eq!(at(&store), Some((1, BagId(10), 3)));
    assert!(store.apply(InventoryUpdate::DetailReset {
        item: ITEM,
        data: ItemData::default(),
        formula: 0,
        salvageable: 0,
        high: None,
    }));
    assert_eq!(at(&store), None);
    assert_eq!(store.item(ITEM).expect("the item").quantity, 1);
}

/// An item placed by `318` keeps its place through a re-detail; once its bag is
/// removed (`334`: the items leave the inventory but keep bag and slot) a
/// re-detail drops the place; placed again, it keeps it. Fails on the place
/// kept after `334` + detail, or lost while placed.
#[test]
fn a_detail_keeps_the_place_only_while_the_item_is_in_the_inventory() {
    let mut store = store_with_bags(&[(bag_type::INVENTORY, 10, 9)]);
    let place = |store: &mut InventoryStore| {
        store.apply(InventoryUpdate::Place {
            inventory: 1,
            item: ITEM,
            bag: BagId(10),
            slot: 3,
        })
    };
    let at = |store: &InventoryStore| store.item(ITEM).expect("the item").at;
    assert!(detail(&mut store));
    assert!(place(&mut store));
    assert!(detail(&mut store));
    assert_eq!(at(&store), Some((1, BagId(10), 3)));
    assert!(store.apply(InventoryUpdate::RemoveBag {
        inventory: 1,
        bag: BagId(10),
    }));
    assert_eq!(
        at(&store),
        Some((1, BagId(10), 3)),
        "334 keeps bag and slot"
    );
    assert!(detail(&mut store));
    assert_eq!(
        at(&store),
        None,
        "out of the inventory: the re-detail drops it"
    );
    assert!(add_bag(&mut store, 1, bag_type::INVENTORY, 10, 9));
    assert!(place(&mut store));
    assert!(detail(&mut store));
    assert_eq!(at(&store), Some((1, BagId(10), 3)));
}

/// **An equip slot lights for the item whose equip mask holds it.** A known
/// (high-detail) sword's mask is slot 0's bit, a chestpiece's slot 2's (the
/// equip slot table's column 0); a bag (not equippable) and a low-detail item
/// have none. Fails on a mask for an item the client's can-equip refuses, or
/// the wrong slot's bit.
#[test]
fn the_equip_mask_is_the_items_equip_slot() {
    use crate::agent_model::wield::item_type as t;
    /// GWCA `ItemType::Chestpiece`.
    const CHESTPIECE: u8 = 7;
    let item = |store: &mut InventoryStore, id: u32, item_type: u8, high: bool| {
        store.apply(InventoryUpdate::Detail {
            item: id,
            data: ItemData {
                item_type,
                ..ItemData::default()
            },
            formula: 0,
            salvageable: 0,
            high: high.then(HighDetail::default),
        })
    };
    let mut store = InventoryStore::default();
    assert!(item(&mut store, 1, t::SWORD, true));
    assert!(item(&mut store, 2, CHESTPIECE, true));
    assert!(item(&mut store, 3, tools::BAG_TYPE, true));
    assert!(item(&mut store, 4, t::SWORD, false));
    assert_eq!(tools::equip_mask(&store, 1), 1 << 0);
    assert_eq!(tools::equip_mask(&store, 2), 1 << 2);
    assert_eq!(tools::equip_mask(&store, 3), 0);
    assert_eq!(tools::equip_mask(&store, 4), 0);
}

/// **An equip answered by a `338` alone moves the item into the hand and the
/// old one into its bag slot**, as the inventory's swap trades the two items'
/// own slots whatever inventory the message names. A sword in the backpack and
/// an axe in the equipped bag's slot 0; the swap names another inventory key.
/// Fails on the swap refused for the key, or only one item moved.
#[test]
fn a_swap_trades_the_items_own_slots() {
    const SWORD: u32 = 5;
    const AXE: u32 = 6;
    let mut store = store_with_bags(&[(bag_type::INVENTORY, 10, 9), (bag_type::EQUIPPED, 11, 9)]);
    let place = |store: &mut InventoryStore, item, bag, slot| {
        store.apply(InventoryUpdate::Place {
            inventory: 1,
            item,
            bag: BagId(bag),
            slot,
        })
    };
    assert!(place(&mut store, SWORD, 10, 3));
    assert!(place(&mut store, AXE, 11, 0));
    assert!(store.apply(InventoryUpdate::Swap {
        inventory: 7,
        a: SWORD,
        b: AXE,
    }));
    assert_eq!(store.equipped().and_then(|e| e[0]), Some(SWORD));
    assert_eq!(
        store
            .bag_items(BagSlot(0))
            .and_then(|b| b.get(3).copied().flatten()),
        Some(AXE)
    );
}

/// Match, outpost, match: the second match's server gives its inventory the
/// first one's number, and the player's hands are the new one's. (With the
/// outpost's, Eden saw no weapon and followed a foe instead of attacking.)
///
/// Fails when a create of a number that is there is refused.
#[test]
fn an_inventory_number_given_out_again_is_the_players_new_inventory() {
    let mut store = InventoryStore::default();
    for (inventory, sword) in [(0x1a, 5), (0x25, 6), (0x1a, 7)] {
        assert!(store.apply(InventoryUpdate::Create {
            inventory,
            kind: PLAYER_INVENTORY_KIND,
        }));
        assert_eq!(store.equipped(), None, "nothing of the old one is left");
        assert!(add_bag(&mut store, inventory, bag_type::EQUIPPED, 11, 9));
        assert!(store.apply(InventoryUpdate::Place {
            inventory,
            item: sword,
            bag: BagId(11),
            slot: 0,
        }));
        assert_eq!(store.equipped().and_then(|e| e[0]), Some(sword));
    }
}

/// A swap whose second place does not exist (the sword's slot is past a bag
/// a `329` shrank) is refused whole: the axe stays in the hand, never left
/// in no slot.
#[test]
fn a_swap_that_cannot_finish_changes_nothing() {
    const SWORD: u32 = 5;
    const AXE: u32 = 6;
    let mut store = store_with_bags(&[(bag_type::INVENTORY, 10, 9), (bag_type::EQUIPPED, 11, 9)]);
    for (item, bag, slot) in [(SWORD, 10, 8), (AXE, 11, 0)] {
        assert!(store.apply(InventoryUpdate::Place {
            inventory: 1,
            item,
            bag: BagId(bag),
            slot,
        }));
    }
    assert!(store.apply(InventoryUpdate::GrowBag {
        inventory: 1,
        bag: BagId(10),
        slots: 3,
    }));
    assert!(!store.apply(InventoryUpdate::Swap {
        inventory: 1,
        a: SWORD,
        b: AXE,
    }));
    let at = |item| store.item(item).expect("the item").at;
    assert_eq!(at(AXE), Some((1, BagId(11), 0)));
    assert_eq!(at(SWORD), Some((1, BagId(10), 8)));
}

/// Slot-less bags with fresh ids stop at [`MAX_BAGS`]; a bag that replaces
/// one by its id is still taken.
#[test]
fn slot_less_bags_stop_at_the_bound() {
    let mut store = store_with_bags(&[]);
    let add = |store: &mut InventoryStore, id| add_bag(store, 1, bag_type::EQUIPPED, id, 1);
    for id in (1_u16..).take(MAX_BAGS) {
        assert!(add(&mut store, id), "bag {id}");
    }
    assert!(!add(&mut store, 1000), "one past the bound");
    assert!(add(&mut store, 1), "the same id again");
}

/// One detailed item: `data`, salvage formula 1, its modifier `codes` and
/// coded `name`.
fn tooled(store: &mut InventoryStore, id: u32, data: ItemData, codes: Vec<u32>, name: &[u16]) {
    assert!(store.apply(InventoryUpdate::Detail {
        item: id,
        data,
        formula: 1,
        salvageable: 1,
        high: Some(HighDetail {
            codes,
            name: Some(crate::ui_strings::WireText::from_wire(name.to_vec())),
            ..HighDetail::default()
        }),
    }));
}

/// GWToolbox's "Salvage Rare Materials" (off) and "Salvage Nicholas Items" (on)
/// decide whether Salvage All takes a rare material and a Nicholas item
/// (`GetNextUnsalvagedItem` 1729, 1738). Fails on a rare material taken at the
/// defaults, a Nicholas item skipped at the defaults, or either switch ignored.
#[test]
fn salvage_all_takes_rare_materials_and_nicholas_items_by_its_switches() {
    use tools::{SalvageFilter, SalvageRules, flag, item_type as t, salvage_takes};
    let mut store = InventoryStore::default();
    let identified = |item_type| ItemData {
        item_type,
        value: 10,
        flags: flag::IDENTIFIED,
        ..ItemData::default()
    };
    // `IsRareMaterial`: the material modifier 0x2508 with arg1 > 11.
    tooled(
        &mut store,
        1,
        identified(t::MATERIALS_ZCOINS),
        vec![0x2508_0c00],
        &[0x100],
    );
    let nicholas = crate::daily_quests::data::NICHOLAS[0].item;
    tooled(&mut store, 2, identified(t::SALVAGE), Vec::new(), nicholas);
    tooled(&mut store, 3, identified(t::SALVAGE), Vec::new(), &[0x100]);
    let takes = |id, rules| {
        salvage_takes(
            store.item(id).expect("an item"),
            SalvageFilter::GoldAndLower,
            rules,
        )
    };
    let defaults = SalvageRules::default();
    assert!(!takes(1, defaults), "rare materials off");
    assert!(takes(2, defaults), "Nicholas items on");
    assert!(takes(3, defaults));
    let flipped = SalvageRules {
        rare_mats: true,
        nicholas: false,
    };
    assert!(takes(1, flipped));
    assert!(!takes(2, flipped));
    assert!(takes(3, flipped), "a plain item either way");
}

/// "Identify green items" (on) lets Identify All take an unidentified green
/// (`GetNextUnidentifiedItem` 1027). Fails on the green taken with the switch
/// off, or skipped with it on.
#[test]
fn identify_all_takes_greens_only_with_its_switch() {
    use tools::{IdentifyAll, IdentifyFilter, Step, flag, item_type as t};
    let mut store = store_with_bags(&[(bag_type::INVENTORY, 10, 9)]);
    // An identification kit (modifier 0x25e8, arg1 1) and a green sword.
    let kit = ItemData {
        item_type: t::USABLE,
        flags: flag::IDENTIFIED,
        ..ItemData::default()
    };
    tooled(&mut store, 1, kit, vec![0x25e8_0100], &[0x100]);
    let green = ItemData {
        item_type: t::SWORD,
        value: 10,
        flags: flag::GREEN,
        ..ItemData::default()
    };
    tooled(&mut store, 2, green, Vec::new(), &[0x100]);
    for (item, slot) in [(1, 0), (2, 1)] {
        assert!(store.apply(InventoryUpdate::Place {
            inventory: 1,
            item,
            bag: BagId(10),
            slot,
        }));
    }
    let first = |greens| IdentifyAll::new(1, IdentifyFilter::All, greens).step(&store, 0);
    assert_eq!(first(false), Step::Done);
    assert_eq!(
        first(true),
        Step::Send(ItemOrder::Interact { tool: 1, item: 2 })
    );
}
