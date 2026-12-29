//! The merchant's list file on a world UI with no session (synthetic
//! items only).

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use eden_link::game::{ItemDetailLow, ItemMessage};

use crate::world_ui::WorldUi;
use crate::world_ui::test_support::stepped_1280x800 as tree;

/// `314 Customize` from the link marks the store's item customised;
/// `327`'s pair puts its lead and off-hand items in the merchant's
/// weapon-set list; a list file untouched is no change. Fails without the
/// feed's `314` arm, or with `set_items` without the off-hand.
#[test]
fn the_merchant_reads_customize_and_the_weapon_sets() {
    const SWORD: u32 = 300;
    let mut tree = tree();
    let mut ui = WorldUi::default();
    ui.inventory_host.pump(
        &mut tree,
        None,
        vec![ItemMessage::DetailLow(ItemDetailLow {
            item: SWORD,
            file_id: 5,
            item_type: 0,
            material: 0,
            field_22: 0,
            formula: 0,
            salvageable: 0,
            flags: 0,
            value: 10,
        })],
    );
    assert!(!ui.inventory_host.item(SWORD).unwrap().customized);
    ui.inventory_host.pump(
        &mut tree,
        None,
        vec![ItemMessage::ItemCustomize {
            item: SWORD,
            name: eden_network::game::typed::EncodedText::default(),
        }],
    );
    assert!(ui.inventory_host.item(SWORD).unwrap().customized);
    ui.hud.weapons.pump(&ItemMessage::EquipSet {
        inventory: 1,
        set: 2,
        lead: SWORD,
        off: 301,
    });
    assert_eq!(ui.hud.weapons.set_items(), [SWORD, 301]);
    assert!(!ui.qol_merchant_list(), "no file, no change");
}

/// Catches the hidden items lost to a list file that did not read, at the next
/// change or once the file reads again.
///
/// It fails if the write does not ask `Held`.
#[test]
fn an_unreadable_merchant_list_is_kept_and_taken_in_once_it_reads() {
    use eden_base::account_store::TEST_ROOT;

    use eden_base::account_store::set_test_root;
    let dir = set_test_root("merchant-held");
    let path = super::store().expect("the test's");
    let hide = |ui: &mut WorldUi, model| {
        ui.qol_merchant_list();
        ui.inventory_host.toggle_merchant_hidden(model);
        assert!(ui.qol_merchant_list());
    };
    hide(&mut WorldUi::default(), 7);
    assert_eq!(std::fs::read(&path).expect("created"), b"7\n");
    let bad = b"\xff\xfe7\0";
    std::fs::write(&path, bad).expect("write");
    let mut ui = WorldUi::default();
    hide(&mut ui, 8);
    assert_eq!(std::fs::read(&path).expect("read"), bad);
    std::fs::write(&path, "7\n").expect("write");
    hide(&mut ui, 9);
    assert_eq!(std::fs::read(&path).expect("read"), b"7\n8\n9\n");
    TEST_ROOT.set(None);
    let _ = std::fs::remove_dir_all(&dir);
}
