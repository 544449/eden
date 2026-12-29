//! The demo inventory (Eden-only demo content, never sent and never the
//! client's): the in-game composite shot and the doll shot pages fill the store
//! with it, so the Inventory Bags window, the Inventory dialog's slots and
//! strip, the item icons and the gold are seen populated.
//!
//! It goes in as the link's own messages (`324` create, `319` bags, `350`
//! detail, `318` place, `313` count, `320` gold), through
//! [`InventoryHost::pump`], so the store and the windows take the path a
//! live session does. The items' model file ids, types, materials, dye words,
//! flags and values are those of `ITEM_GENERAL_INFO` (`StoC 353`) rows; which
//! slot holds what, the item ids, the bag sizes, the counts and the gold are
//! invented. The bags' own items are type-3 (`Bag`) rows.
//!
//! The Options switch "Show item rarity border" (pref flag `0x58`) keeps the
//! client's default, off: the demo does not force it on.
//!
//! Eden-original.

use eden_client::inventory::{PLAYER_INVENTORY_KIND, bag_type};
use eden_client::ui_forms::UiForms;
use eden_link::game::{ItemDetailLow, ItemMessage};
use eden_ui::game::Tree;

use super::InventoryHost;

/// The demo's inventory id.
const INVENTORY: u16 = 1;
/// The character's gold.
const GOLD: u32 = 4_250;

/// One item row: model file id, item type, item material, colour word, flags,
/// value.
#[derive(Clone, Copy)]
struct Row {
    file_id: u32,
    item_type: u8,
    material: u8,
    color: u16,
    flags: u32,
    value: u32,
}

const fn row(file_id: u32, item_type: u8, material: u8, color: u16, flags: u32, value: u32) -> Row {
    Row {
        file_id,
        item_type,
        material,
        color,
        flags,
        value,
    }
}

/// A bag: its slot (bag slot), capacity, its own item row, and its
/// contents as `(slot, row, count)`.
struct DemoBag {
    slot: u8,
    capacity: u8,
    item: Row,
    contents: &'static [(u8, Row, u32)],
}

/// The carried bags: backpack, belt pouch, bag 1, bag 2 (empty).
const BAGS: [DemoBag; 4] = [
    DemoBag {
        slot: 0,
        capacity: 20,
        item: row(2_147_833_724, 3, 1, 0, 0x2000_0001, 50),
        contents: &[
            // Wand, gold tint.
            (0, row(176_543, 22, 2, 0, 0x2e12_0441, 204), 1),
            // Shield, purple tint.
            (1, row(301_837, 24, 3, 0, 0x2c50_0441, 194), 1),
            // Shield, green tint.
            (2, row(337_487, 24, 1, 0, 0x2000_c211, 35), 1),
            // Focus, white.
            (3, row(87_278, 12, 0, 0, 0x2000_0340, 32), 1),
            // Staff, gold tint.
            (4, row(341_846, 26, 4, 0xc, 0x2e33_0441, 244), 1),
            // Spear, purple tint.
            (5, row(231_230, 36, 3, 0, 0x2e51_0441, 14), 1),
            // A material stack.
            (6, row(2_147_570_174, 11, 0, 0xe038, 0x0008_0221, 3), 87),
            // A kit.
            (7, row(2_147_637_618, 29, 0, 0, 0x2100_0201, 232), 1),
            // Dye.
            (8, row(2_147_493_031, 10, 0, 0x6, 0x2108_0041, 1), 3),
        ],
    },
    DemoBag {
        slot: 1,
        capacity: 5,
        item: row(2_147_595_574, 3, 1, 0, 0x2000_1000, 5),
        contents: &[
            (0, row(2_147_853_601, 9, 0, 0x5, 0x210a_0201, 0), 5),
            (1, row(2_147_659_288, 30, 0, 0, 0x2008_1611, 0), 12),
            (2, row(2_147_637_614, 31, 0, 0, 0x2108_0201, 100), 2),
        ],
    },
    DemoBag {
        slot: 2,
        capacity: 10,
        item: row(2_147_595_577, 3, 1, 0, 0x2000_0001, 50),
        contents: &[
            // Hammer, gold tint.
            (0, row(176_492, 15, 2, 0, 0x2233_0041, 320), 1),
            // Bow, white.
            (1, row(9_507, 5, 4, 0, 0x2220_0140, 44), 1),
            // Focus, gold tint.
            (2, row(230_856, 12, 3, 0x6c, 0x2c12_0441, 216), 1),
        ],
    },
    DemoBag {
        slot: 3,
        capacity: 5,
        item: row(2_147_595_578, 3, 1, 0, 0x2000_0001, 50),
        contents: &[],
    },
];

/// The equipped items by equip slot: sword, shield, chest, legs,
/// helm, boots, gloves (one armour set).
const EQUIPPED: [(u8, Row); 7] = [
    (0, row(285_090, 27, 0, 0, 0x2200_0100, 0)),
    (1, row(302_185, 24, 0, 0, 0x2000_0100, 0)),
    (2, row(2_147_484_125, 7, 8, 0x9, 0x3011_1106, 0)),
    (3, row(2_147_484_127, 19, 8, 0x9, 0x3011_1106, 0)),
    (4, row(2_147_537_859, 16, 9, 0, 0x3011_1302, 0)),
    (5, row(2_147_484_124, 4, 8, 0x9, 0x3011_1106, 0)),
    (6, row(2_147_484_126, 13, 8, 0x9, 0x3011_1106, 0)),
];
/// The equipped bag's capacity (`ITEM_EQUIP_SLOTS`).
const EQUIP_CAPACITY: u8 = 9;
/// The equipped bag's id (after the carried bags').
const EQUIP_BAG: u16 = 10;

/// The item ids of [`InventoryHost::equip_demo`]'s, past the demo's own.
const HELD_ITEMS: u32 = 1_000;

/// The messages, in the order a session sends them.
fn messages() -> Vec<ItemMessage> {
    let mut out = vec![ItemMessage::Create {
        inventory: INVENTORY,
        kind: PLAYER_INVENTORY_KIND,
    }];
    let mut next_item: u32 = 100;
    let mut item = |out: &mut Vec<ItemMessage>, r: Row, count: u32| {
        next_item = next_item.saturating_add(1);
        out.push(ItemMessage::DetailLow(ItemDetailLow {
            item: next_item,
            file_id: r.file_id,
            item_type: r.item_type,
            material: r.material,
            field_22: r.color,
            formula: 0,
            salvageable: 0,
            flags: r.flags,
            value: r.value,
        }));
        if count > 1 {
            out.push(ItemMessage::Count {
                item: next_item,
                quantity: count,
            });
        }
        next_item
    };
    for bag in &BAGS {
        let bag_id = u16::from(bag.slot) + 1;
        let own = item(&mut out, bag.item, 1);
        out.push(ItemMessage::AddBag {
            inventory: INVENTORY,
            bag_type: bag_type::INVENTORY,
            index: bag.slot,
            bag_id,
            slots: bag.capacity,
            item: own,
        });
        for &(slot, r, count) in bag.contents {
            let id = item(&mut out, r, count);
            out.push(ItemMessage::Place {
                moved: false,
                inventory: INVENTORY,
                item: id,
                bag_id,
                slot,
            });
        }
    }
    out.push(ItemMessage::AddBag {
        inventory: INVENTORY,
        bag_type: bag_type::EQUIPPED,
        index: 0,
        bag_id: EQUIP_BAG,
        slots: EQUIP_CAPACITY,
        item: 0,
    });
    for (slot, r) in EQUIPPED {
        let id = item(&mut out, r, 1);
        out.push(ItemMessage::Place {
            moved: false,
            inventory: INVENTORY,
            item: id,
            bag_id: EQUIP_BAG,
            slot,
        });
    }
    out.push(ItemMessage::Gold {
        inventory: INVENTORY,
        account: false,
        add: true,
        amount: GOLD,
    });
    out
}

impl InventoryHost {
    /// Fills the store with the demo inventory (module docs); open windows
    /// follow. The rarity tint stays as pref flag `0x58` has it (the client's
    /// default is off). Once: nothing when the store already has
    /// a player inventory (an earlier fill, or a live one).
    pub fn fill_demo(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        if self.store.player().is_some() {
            return;
        }
        self.pump(tree, forms, messages());
    }

    /// A shot page's own items in the demo's equip slots, by slot.
    pub fn equip_demo(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        slots: &[Option<eden_client::inventory::ItemData>],
    ) {
        let mut out = Vec::new();
        for (slot, data) in (0u8..EQUIP_CAPACITY).zip(slots) {
            let Some(data) = data.filter(|data| data.file_id != 0) else {
                continue;
            };
            let item = HELD_ITEMS + u32::from(slot);
            out.push(ItemMessage::DetailLow(ItemDetailLow {
                item,
                file_id: data.file_id,
                item_type: data.item_type,
                material: data.material,
                field_22: data.color,
                formula: 0,
                salvageable: 0,
                flags: data.flags,
                value: data.value,
            }));
            out.push(ItemMessage::Place {
                moved: false,
                inventory: INVENTORY,
                item,
                bag_id: EQUIP_BAG,
                slot,
            });
        }
        self.pump(tree, forms, out);
    }
}
