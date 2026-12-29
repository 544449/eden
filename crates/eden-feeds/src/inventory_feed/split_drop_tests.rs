//! Drops into the bags and the storage: whole, or with Shift a part.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use eden_client::inventory::{
    BagId, HighDetail, InventoryUpdate, ItemData, ItemOrder, MATERIALS_SLOT, PLAYER_INVENTORY_KIND,
    bag_type,
};
use eden_client::ui_forms::UiForms;
use eden_ui::game::inventory::storage::StoragePlace;
use eden_ui::game::{GameInput, Notify, Tree};

use super::InventoryHost;

const INV: u16 = 1;
const BACKPACK: BagId = BagId(5);
const POUCH: BagId = BagId(6);
const PANE: BagId = BagId(7);
const NEXT_PANE: BagId = BagId(8);
const MATERIALS: BagId = BagId(9);
/// Ten dyes, backpack slot 0.
const DYES: u32 = 40;
/// One item that takes a dye, backpack slot 1.
const CHEST: u32 = 41;
/// Ten of material [`ELEMENT`], backpack slot 2.
const CLOTH: u32 = 42;
/// Seven stored of another material, on its own slot.
const STORED: u32 = 43;
const ELEMENT: u8 = 11;
const STORED_ELEMENT: u8 = 2;
/// The item modifier that names the material.
const MATERIAL_CODE: u32 = 9480 << 16;

fn host(t: &mut Tree) -> InventoryHost {
    let mut h = InventoryHost::default();
    let mut updates = vec![InventoryUpdate::Create {
        inventory: INV,
        kind: PLAYER_INVENTORY_KIND,
    }];
    updates.extend(
        [
            (bag_type::INVENTORY, 0, BACKPACK, 10),
            (bag_type::INVENTORY, 1, POUCH, 10),
            (bag_type::STORAGE, 7, PANE, 25),
            (bag_type::STORAGE, 8, NEXT_PANE, 25),
            (bag_type::MATERIALS, 0, MATERIALS, 42),
        ]
        .map(|(bag_type, index, bag, slots)| InventoryUpdate::AddBag {
            inventory: INV,
            bag_type,
            index,
            bag,
            slots,
            item: 0,
        }),
    );
    for (item, item_type, quantity, element, bag, slot) in [
        (DYES, 10, 10, None, BACKPACK, 0),
        (CHEST, 0x13, 1, None, BACKPACK, 1),
        (CLOTH, 11, 10, Some(ELEMENT), BACKPACK, 2),
        (
            STORED,
            11,
            7,
            Some(STORED_ELEMENT),
            MATERIALS,
            STORED_ELEMENT,
        ),
    ] {
        updates.push(InventoryUpdate::Detail {
            item,
            data: ItemData {
                file_id: item,
                item_type,
                ..ItemData::default()
            },
            formula: 0,
            salvageable: 0,
            high: Some(HighDetail {
                model_id: item,
                count: 1,
                name: None,
                codes: element
                    .map(|e| MATERIAL_CODE | u32::from(e) << 8)
                    .into_iter()
                    .collect(),
            }),
        });
        updates.push(InventoryUpdate::Count { item, quantity });
        updates.push(InventoryUpdate::Place {
            inventory: INV,
            item,
            bag,
            slot,
        });
    }
    for u in updates {
        h.store.apply(u);
    }
    h.toggle(t);
    assert!(h.toggle_storage(t));
    h
}

fn tree() -> Tree {
    eden_ui::game::test_support::tree([1600, 1200])
}

/// Every point, 4 units apart, at which `at` holds.
fn points(mut at: impl FnMut([f32; 2]) -> bool) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    for y in 0..300_u16 {
        for x in 0..400_u16 {
            let p = [f32::from(x) * 4.0, f32::from(y) * 4.0];
            if at(p) {
                out.push(p);
            }
        }
    }
    out
}

/// A point on `slot` of `bag`.
fn on_slot(h: &InventoryHost, t: &mut Tree, bag: BagId, slot: u8) -> [f32; 2] {
    let all = points(|p| h.bag_slot_under(t, p) == Some((bag, slot)));
    *all.get(all.len().div_euclid(2)).expect("the slot is shown")
}

/// A point on `pane`'s tab.
fn on_tab(h: &InventoryHost, t: &mut Tree, pane: u8) -> [f32; 2] {
    let storage = h.storage.as_ref().expect("open");
    let to = StoragePlace {
        pane,
        slot: None,
        tab: true,
    };
    let all = points(|p| storage.place_under(t, p) == Some(to));
    *all.first().expect("the tab is shown")
}

fn shift(h: &mut InventoryHost, held: bool) {
    h.set_shift(held);
}

fn sent(h: &mut InventoryHost) -> Vec<ItemOrder> {
    std::mem::take(&mut h.commands)
}

const fn whole(item: u32, bag: BagId, slot: u8) -> ItemOrder {
    ItemOrder::Move { item, bag, slot }
}

const fn part(item: u32, quantity: u32, bag: BagId, slot: u8) -> ItemOrder {
    ItemOrder::MoveQuantity {
        item,
        quantity,
        bag,
        slot,
    }
}

/// Presses the open prompt's button: 0 Max, 1 OK, 2 Cancel.
fn press(h: &mut InventoryHost, t: &mut Tree, button: usize) {
    let window = *t.children(t.root()).last().expect("the prompt");
    let buttons = t.children(window).last_chunk::<3>().expect("three buttons");
    let n = Notify::Activated(buttons[button]);
    assert_eq!(h.on_notify(t, None, n), None, "the prompt's");
}

/// Drags from `from` to `to` with the pointer.
fn drag(h: &mut InventoryHost, t: &mut Tree, from: [f32; 2], to: [f32; 2]) {
    let button = |pos, pressed| GameInput::PointerButton {
        pos,
        primary: true,
        pressed,
    };
    for input in [
        GameInput::PointerMoved(from),
        button(from, true),
        GameInput::PointerMoved(to),
        button(to, false),
    ] {
        for n in t.input(input) {
            let _ = h.on_notify(t, None, n);
        }
    }
}

/// A dye stack dragged with Shift onto an empty slot asks, sends nothing, then
/// 3 of 10 go to that slot. **Fails if** the whole stack moves, the prompt
/// loses its place, or a count is ignored.
#[test]
fn a_shift_drag_splits_a_dye_stack_onto_the_slot() {
    let mut t = tree();
    let mut h = host(&mut t);
    let from = on_slot(&h, &mut t, BACKPACK, 0);
    let to = on_slot(&h, &mut t, POUCH, 4);
    shift(&mut h, true);
    drag(&mut h, &mut t, from, to);
    assert_eq!(h.split_item(), Some(DYES));
    assert_eq!(sent(&mut h), [], "it asks first");
    h.accept_split(&mut t, 3);
    assert_eq!(sent(&mut h), [part(DYES, 3, POUCH, 4)]);
    assert!(h.take_split_moves().is_empty(), "not the click's");
    // Max: all of it is the whole move; OK as it opens: one.
    drag(&mut h, &mut t, from, to);
    press(&mut h, &mut t, 0);
    press(&mut h, &mut t, 1);
    assert_eq!(sent(&mut h), [whole(DYES, POUCH, 4)]);
    drag(&mut h, &mut t, from, to);
    press(&mut h, &mut t, 1);
    assert_eq!(sent(&mut h), [part(DYES, 1, POUCH, 4)]);
    drag(&mut h, &mut t, from, to);
    press(&mut h, &mut t, 2);
    assert_eq!((h.split_item(), sent(&mut h)), (None, vec![]), "cancelled");
}

/// No Shift moves the stack at once, one item never asks, the own slot is no
/// move, and a dye on an item it can colour still dyes. **Fails if** any of
/// them asks or sends another order.
#[test]
fn only_a_stack_with_shift_asks() {
    let mut t = tree();
    let mut h = host(&mut t);
    let dyes = on_slot(&h, &mut t, BACKPACK, 0);
    let chest = on_slot(&h, &mut t, BACKPACK, 1);
    let empty = on_slot(&h, &mut t, POUCH, 4);
    drag(&mut h, &mut t, dyes, empty);
    assert_eq!(sent(&mut h), [whole(DYES, POUCH, 4)]);
    shift(&mut h, true);
    drag(&mut h, &mut t, chest, empty);
    assert_eq!(sent(&mut h), [whole(CHEST, POUCH, 4)]);
    drag(&mut h, &mut t, dyes, [dyes[0] + 8.0, dyes[1]]);
    assert_eq!((h.split_item(), sent(&mut h)), (None, vec![]), "own slot");
    drag(&mut h, &mut t, dyes, chest);
    assert_eq!((h.split_item(), sent(&mut h)), (None, vec![]));
    assert!(h.dye_open(), "the dye still dyes");
}

/// Both ways between the bags and a pane, and a tab with "any slot", which
/// Shift also opens. **Fails if** a storage drop never asks or a part goes
/// elsewhere.
#[test]
fn the_storage_splits_both_ways_and_on_its_tabs() {
    let mut t = tree();
    let mut h = host(&mut t);
    let slot = on_slot(&h, &mut t, PANE, 6);
    let bag = on_slot(&h, &mut t, BACKPACK, 0);
    let tab = on_tab(&h, &mut t, 8);
    shift(&mut h, true);
    drag(&mut h, &mut t, bag, slot);
    h.accept_split(&mut t, 4);
    assert_eq!(sent(&mut h), [part(DYES, 4, PANE, 6)]);
    drag(&mut h, &mut t, bag, tab);
    assert_eq!(h.open_storage_pane(), Some(8), "the tab opens");
    h.accept_split(&mut t, 4);
    assert_eq!(sent(&mut h), [part(DYES, 4, NEXT_PANE, 0xff)]);
    // The other way: the stack lies in the shown pane.
    assert!(h.store.apply(InventoryUpdate::Place {
        inventory: INV,
        item: DYES,
        bag: NEXT_PANE,
        slot: 0,
    }));
    h.refresh_storage(&mut t);
    let stored = on_slot(&h, &mut t, NEXT_PANE, 0);
    drag(&mut h, &mut t, stored, bag);
    h.accept_split(&mut t, 2);
    assert_eq!(sent(&mut h), [part(DYES, 2, BACKPACK, 0)]);
    let next = on_slot(&h, &mut t, NEXT_PANE, 3);
    drag(&mut h, &mut t, stored, next);
    h.accept_split(&mut t, 2);
    assert_eq!(sent(&mut h), [part(DYES, 2, NEXT_PANE, 3)]);
    shift(&mut h, false);
    let first = on_tab(&h, &mut t, 7);
    drag(&mut h, &mut t, stored, first);
    assert_eq!(sent(&mut h), [whole(DYES, PANE, 0xff)]);
    assert_eq!(h.open_storage_pane(), Some(8), "without Shift it stays");
}

/// The strip's bag takes a drop into any of its slots.
#[test]
fn a_bags_own_button_takes_a_drop() {
    let forms = UiForms::parse(
        b"[Inventory-Equipment]\nDefSize=239,300\n[Inventory-Bags]\nDefSize=239,40\nSlot1=4,4,30,30,lt\nSlot2=40,4,30,30,lt\n",
    )
    .expect("forms");
    let mut t = tree();
    let mut h = host(&mut t);
    h.toggle(&mut t);
    h.toggle_storage(&mut t);
    h.toggle_equipment(&mut t, Some(&forms));
    let strip = h.equip.as_ref().expect("open");
    let on = points(|p| strip.strip_bag_under(&t, p) == Some(1));
    let to = *on.first().expect("the pouch's button");
    h.drop_item(&mut t, None, DYES, to);
    assert_eq!(sent(&mut h), [whole(DYES, POUCH, 0xff)]);
    shift(&mut h, true);
    h.drop_item(&mut t, None, DYES, to);
    h.accept_split(&mut t, 3);
    assert_eq!(sent(&mut h), [part(DYES, 3, POUCH, 0xff)]);
}

/// The prompt follows its stack: fewer lower the most, the stack gone or
/// another map closes it, and no more than the count is ever sent.
#[test]
fn the_move_prompt_follows_its_stack() {
    let mut t = tree();
    let mut h = host(&mut t);
    shift(&mut h, true);
    let to = on_slot(&h, &mut t, POUCH, 4);
    h.drop_item(&mut t, None, DYES, to);
    let fewer = InventoryUpdate::Count {
        item: DYES,
        quantity: 4,
    };
    h.store.apply(fewer);
    h.follow_split_prompts(&mut t);
    let most = |h: &InventoryHost| h.storage_click.split.as_ref().map(|b| b.model.max);
    assert_eq!(most(&h), Some(4));
    h.accept_split(&mut t, 9);
    assert_eq!(sent(&mut h), [], "more than there are");
    h.drop_item(&mut t, None, DYES, to);
    h.store.apply(InventoryUpdate::Remove {
        inventory: INV,
        item: DYES,
    });
    h.follow_split_prompts(&mut t);
    assert_eq!(h.split_item(), None, "gone");
    h.drop_item(&mut t, None, CLOTH, to);
    assert_eq!(h.split_item(), Some(CLOTH));
    h.new_instance(&mut t);
    assert_eq!((h.split_item(), sent(&mut h)), (None, vec![]));
}

/// All of the material page takes a material into its own slot: over a gap,
/// another material's slot and the page's edge; so does its tab. **Fails
/// if** the slot under the pointer is asked.
#[test]
fn the_material_page_takes_a_material_anywhere() {
    let mut t = tree();
    let mut h = host(&mut t);
    let tab = on_tab(&h, &mut t, MATERIALS_SLOT);
    drag_from_bag(
        &mut h,
        &mut t,
        CLOTH,
        tab,
        &[whole(CLOTH, MATERIALS, ELEMENT)],
    );
    h.drop_item(&mut t, None, CHEST, tab);
    assert_eq!(sent(&mut h), [], "no material on the tab");
    let storage = h.storage.as_mut().expect("open");
    storage.open_pane(&mut t, MATERIALS_SLOT);
    h.refresh_storage(&mut t);

    let storage = h.storage.as_ref().expect("open");
    let page = points(|p| storage.on_materials(&t, p));
    let gap = *page
        .iter()
        .find(|&&p| p[0] > page[0][0] + 20.0 && storage.slot_under(&mut t, p).is_none())
        .expect("a gap");
    let other = *page
        .iter()
        .find(|&&p| storage.slot_under(&mut t, p) == Some(usize::from(STORED_ELEMENT)))
        .expect("another slot");
    let ends = [page[0], *page.last().expect("a page")];
    for at in [gap, other, ends[0], ends[1]] {
        assert_ne!(storage_slot(&h, &mut t, at), Some(usize::from(ELEMENT)));
        assert_eq!(h.material_under(&t, CLOTH, at), Some(usize::from(ELEMENT)));
        drag_from_bag(
            &mut h,
            &mut t,
            CLOTH,
            at,
            &[whole(CLOTH, MATERIALS, ELEMENT)],
        );
        // No material: nothing, and no slot lights.
        assert_eq!(h.material_under(&t, CHEST, at), None);
        drag_from_bag(&mut h, &mut t, CHEST, at, &[]);
        // From the page onto the page: nothing, with Shift too.
        for held in [false, true] {
            shift(&mut h, held);
            drag(&mut h, &mut t, other, at);
            assert_eq!((h.split_item(), sent(&mut h)), (None, vec![]));
        }
        drag_from_bag(&mut h, &mut t, CLOTH, at, &[]);
        h.accept_split(&mut t, 6);
        assert_eq!(sent(&mut h), [part(CLOTH, 6, MATERIALS, ELEMENT)]);
        shift(&mut h, false);
    }
}

fn storage_slot(h: &InventoryHost, t: &mut Tree, at: [f32; 2]) -> Option<usize> {
    h.storage.as_ref()?.slot_under(t, at)
}

/// Drags the backpack's `item` to `to` and checks what was sent.
fn drag_from_bag(
    h: &mut InventoryHost,
    t: &mut Tree,
    item: u32,
    to: [f32; 2],
    orders: &[ItemOrder],
) {
    let slot = h.store.item(item).and_then(|i| i.at).expect("placed").2;
    let from = on_slot(h, t, BACKPACK, slot);
    drag(h, t, from, to);
    assert_eq!(sent(h), orders);
}
