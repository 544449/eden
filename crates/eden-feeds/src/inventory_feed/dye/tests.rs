#![allow(clippy::unwrap_used, clippy::expect_used)]

use eden_client::game_order::GameOrder;
use eden_client::inventory::{ItemOrder, PLAYER_INVENTORY_KIND, bag_type};
use eden_link::game::{ItemDetailHigh, ItemDetailLow, ItemMessage};
use eden_ui::game::{FaceHeights, Notify, Resources, ScaleInputs, Tree, UiScale, UiScaleLevel};

use super::super::InventoryHost;

const INV: u16 = 1;
const BACKPACK: u16 = 5;
const DYE: u32 = 0x40;
const OTHER_DYE: u32 = 0x41;
const CHEST: u32 = 0x42;
/// Chest armour's item type.
const CHEST_TYPE: u8 = 0x13;
/// Blue (2) as the dye's colour code.
const BLUE: u32 = 0x24e << 20 | 2;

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

fn low(item: u32, item_type: u8) -> ItemDetailLow {
    ItemDetailLow {
        item,
        file_id: 1,
        item_type,
        material: 0,
        field_22: 0,
        formula: 0,
        salvageable: 0,
        flags: 0,
        value: 0,
    }
}

fn dye(item: u32) -> ItemMessage {
    ItemMessage::DetailAll(
        low(item, 10),
        ItemDetailHigh {
            field_28: 0,
            field_2c: 1,
            name: Vec::new(),
            codes: vec![BLUE],
        },
    )
}

fn place(item: u32, slot: u8) -> ItemMessage {
    ItemMessage::Place {
        moved: false,
        inventory: INV,
        item,
        bag_id: BACKPACK,
        slot,
    }
}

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
            ItemMessage::AddBag {
                inventory: INV,
                bag_type: bag_type::INVENTORY,
                index: 0,
                bag_id: BACKPACK,
                slots: 20,
                item: 0,
            },
            dye(DYE),
            dye(OTHER_DYE),
            ItemMessage::DetailLow(low(CHEST, CHEST_TYPE)),
            place(DYE, 0),
            place(OTHER_DYE, 1),
            place(CHEST, 2),
        ],
    );
    h
}

/// A dye dropped on a chest piece opens the dialog with the dye in
/// `Dye1`; blue on an undyed piece warns of nothing, so Apply sends the
/// dye order (one dye) and closes. A dye on a dye, or on nothing, moves.
///
/// Fails if a dye dropped on a dye opens the dialog.
#[test]
fn a_dye_on_an_item_opens_the_dialog_and_apply_sends() {
    let mut t = tree();
    let mut h = joined(&mut t);
    assert!(!h.dye_drop(&mut t, None, DYE, Some(OTHER_DYE)));
    assert!(!h.dye_drop(&mut t, None, DYE, None));
    assert!(h.dye.is_none());
    assert!(h.dye_drop(&mut t, None, DYE, Some(CHEST)));
    let host = h.dye.as_ref().expect("open");
    assert_eq!(host.state.dyes, [DYE, 0, 0, 0]);
    let preview = h.dye_preview().expect("a colour");
    assert_eq!(preview.color, 2);
    let apply = host.window.apply;
    assert!(t.is_enabled(apply));
    assert_eq!(h.dye_notify(&mut t, Notify::Activated(apply)), Some(()));
    assert!(h.dye.is_none(), "closed");
    assert_eq!(
        h.take_commands(),
        [ItemOrder::Game(GameOrder::Dye {
            item: CHEST,
            count: 1,
            dyes: [DYE, 0, 0, 0],
        })]
    );
}

/// An item whose type has no equip slot is dyed at once with the one dye
/// (no dialog); an item outside the player's inventory (a hero's) takes
/// no dye.
///
/// Fails if the dialog opens for the no-slot item, or without the inventory
/// test.
#[test]
fn a_no_slot_item_dyes_at_once_and_a_heros_item_refuses() {
    /// An item type with equip slot 9.
    const NO_SLOT_TYPE: u8 = 0x1d;
    const NO_SLOT_ITEM: u32 = 0x43;
    const HERO_INV: u16 = 2;
    const HERO_BAG: u16 = 6;
    const HERO_CHEST: u32 = 0x44;
    let mut t = tree();
    let mut h = joined(&mut t);
    h.pump(
        &mut t,
        None,
        vec![
            ItemMessage::DetailLow(low(NO_SLOT_ITEM, NO_SLOT_TYPE)),
            place(NO_SLOT_ITEM, 3),
            ItemMessage::Create {
                inventory: HERO_INV,
                kind: PLAYER_INVENTORY_KIND + 1,
            },
            ItemMessage::AddBag {
                inventory: HERO_INV,
                bag_type: bag_type::INVENTORY,
                index: 0,
                bag_id: HERO_BAG,
                slots: 20,
                item: 0,
            },
            ItemMessage::DetailLow(low(HERO_CHEST, CHEST_TYPE)),
            ItemMessage::Place {
                moved: false,
                inventory: HERO_INV,
                item: HERO_CHEST,
                bag_id: HERO_BAG,
                slot: 0,
            },
        ],
    );
    let _ = h.take_commands();
    assert!(!h.dye_drop(&mut t, None, DYE, Some(HERO_CHEST)));
    assert!(h.dye_drop(&mut t, None, DYE, Some(NO_SLOT_ITEM)));
    assert!(h.dye.is_none(), "no dialog");
    assert_eq!(
        h.take_commands(),
        [ItemOrder::Game(GameOrder::Dye {
            item: NO_SLOT_ITEM,
            count: 1,
            dyes: [DYE, 0, 0, 0],
        })]
    );
}

/// Pressing the only filled slot empties it: no colour, Apply held.
///
/// Fails if the slot's notify is ignored.
#[test]
fn emptying_the_slot_holds_apply() {
    let mut t = tree();
    let mut h = joined(&mut t);
    assert!(h.dye_drop(&mut t, None, DYE, Some(CHEST)));
    let slot = h.dye.as_ref().expect("open").window.slots[0];
    assert_eq!(h.dye_notify(&mut t, Notify::Activated(slot)), Some(()));
    let host = h.dye.as_ref().expect("still open");
    assert_eq!(host.state.dyes, [0; 4]);
    assert!(!t.is_enabled(host.window.apply));
    assert_eq!(h.dye_preview().map(|p| p.color), Some(0), "as it is");
}
