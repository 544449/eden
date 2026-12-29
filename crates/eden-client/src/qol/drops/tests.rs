//! The drop tracker's rules on synthetic items.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures"
)]

use super::*;
use crate::inventory::{HighDetail, ItemData};

fn item(item_type: u8, flags: u32, quantity: u16, value: u32, codes: Vec<u32>) -> Item {
    let data = ItemData {
        item_type,
        value,
        flags,
        ..ItemData::default()
    };
    let high = HighDetail {
        model_id: 1,
        count: quantity,
        name: crate::agent_text::names::literal_name("Thing"),
        codes,
    };
    Item {
        quantity,
        ..Item::detailed(data, high)
    }
}

const NOON: (u64, u64, u64) = (12, 0, 0);

#[test]
fn a_drop_is_logged_once_per_map_while_tracking_and_never_a_bundle() {
    let axe = item(item_type::AXE, 0, 1, 50, Vec::new());
    let flag = item(item_type::BUNDLE, 0, 1, 0, Vec::new());
    let mut log = DropLog::default();
    assert!(!log.observe(false, 1, 10, Some(&axe), Some(7), NOON), "off");
    assert!(
        !log.observe(true, 2, 11, Some(&flag), Some(7), NOON),
        "bundle"
    );
    assert!(!log.observe(true, 3, 12, None, Some(7), NOON), "no record");
    assert!(log.observe(true, 1, 10, Some(&axe), Some(7), NOON));
    assert!(!log.observe(true, 1, 10, Some(&axe), Some(7), NOON), "seen");
    log.map_loaded();
    assert!(
        log.observe(true, 1, 10, Some(&axe), Some(8), NOON),
        "new map"
    );
    assert_eq!(log.drops().len(), 2);
    assert_eq!(log.drops()[1].map, Some(8));
    log.clear();
    assert!(log.drops().is_empty(), "cleared");
}

#[test]
fn rarity_reads_green_purple_gold_then_the_enhanced_colour() {
    let r = |flags| Rarity::of(&item(item_type::SWORD, flags, 1, 0, Vec::new()));
    assert_eq!(r(0x10 | 0x40_0000 | 0x2_0000), Rarity::Green);
    assert_eq!(r(0x40_0000 | 0x2_0000), Rarity::Purple);
    assert_eq!(r(0x2_0000), Rarity::Gold);
    assert_eq!(r(0x80_0000), Rarity::Blue);
    assert_eq!(r(0), Rarity::White);
}

#[test]
fn the_modifiers_give_damage_type_and_requirement() {
    // `0xa7a8`: arg1 max 22, arg2 min 15; `0x24b8`: arg1 slashing (2);
    // `0x2798`: arg1 attribute 20, arg2 9 (low four bits).
    let codes = vec![0xa7a8_160f, 0x24b8_0200, 0x2798_1419];
    let d = Drop::of(5, &item(item_type::SWORD, 0, 1, 80, codes), None, NOON);
    assert_eq!(d.damage, Some((15, 22)));
    assert_eq!(d.damage_type, Some(2));
    assert_eq!(d.requirement, Some((20, 9)));
    assert_eq!(d.weapon(), Some((item_type::SWORD, Some(2))));
    let none = Drop::of(6, &item(item_type::TROPHY, 0, 3, 5, Vec::new()), None, NOON);
    assert_eq!(
        (none.damage, none.requirement, none.weapon()),
        (None, None, None)
    );
}

#[test]
fn the_gold_total_counts_coins_by_value_and_items_by_quantity() {
    let mut log = DropLog::default();
    // A coin's quantity does not count (its value is the amount).
    let coins = item(item_type::GOLD_COIN, 0, 3, 120, Vec::new());
    let bones = item(item_type::MATERIALS, 0, 4, 10, Vec::new());
    log.observe(true, 1, 1, Some(&coins), None, NOON);
    log.observe(true, 2, 2, Some(&bones), None, NOON);
    assert_eq!(log.total_gold_value(), 120 + 40);
}

#[test]
fn the_groups_sum_and_order_as_gwtoolbox_names_them() {
    let mut log = DropLog::default();
    let sword = |min: u32, max: u32, value| {
        item(
            item_type::SWORD,
            0x2_0000,
            1,
            value,
            vec![0xa7a8_0000 | max << 8 | min, 0x24b8_0200, 0x2798_1409],
        )
    };
    log.observe(true, 1, 1, Some(&sword(15, 22, 100)), Some(1), NOON);
    log.observe(true, 2, 2, Some(&sword(11, 28, 50)), Some(1), NOON);
    log.observe(
        true,
        3,
        3,
        Some(&item(item_type::TROPHY, 0, 3, 5, Vec::new())),
        Some(2),
        NOON,
    );
    // Rarity by English name: "Gold" before "White".
    let rarity = log.groups(GroupMode::Rarity);
    assert_eq!(rarity.len(), 2);
    assert_eq!((rarity[0].count, rarity[0].total_quantity), (2, 2));
    assert!(matches!(rarity[0].key, GroupKey::Rarity(_, Rarity::Gold)));
    assert_eq!(rarity[1].total_quantity, 3);
    // Weapon: "Non-Weapon" before "Sword (Slashing)".
    let weapon = log.groups(GroupMode::Weapon);
    assert_eq!(weapon[0].key, GroupKey::Weapon("Non-Weapon".into(), None));
    let swords = &weapon[1];
    assert_eq!(
        swords.key,
        GroupKey::Weapon("Sword (Slashing)".into(), Some((item_type::SWORD, Some(2))))
    );
    assert_eq!(swords.damage, Some((11, 28)));
    assert_eq!(swords.requirements, vec![(20, 9), (20, 9)]);
    assert_eq!(swords.average_value, 75);
    assert!(log.groups(GroupMode::None).is_empty(), "no grouping");
    assert_eq!(log.groups(GroupMode::Map).len(), 2);
}

#[test]
fn the_group_button_steps_through_the_combo() {
    let mut m = GroupMode::default();
    let mut seen = Vec::new();
    for _ in 0..GroupMode::ALL.len() {
        seen.push(m);
        m = m.next();
    }
    assert_eq!(seen, GroupMode::ALL);
    assert_eq!(m, GroupMode::None);
}

/// Catches a drop losing its icon's model file or dye, or an item with no model
/// file getting one (`GetIcon` returns none).
#[test]
fn a_drop_keeps_its_icon_inputs() {
    let mut it = item(item_type::SWORD, 0x40, 1, 10, Vec::new());
    it.data.file_id = 0x1234;
    it.data.color = 7;
    it.data.material = 3;
    let d = Drop::of(1, &it, None, (0, 0, 0));
    assert_eq!(
        d.icon,
        Some(DropIcon {
            file_id: 0x1234,
            flags: 0x40,
            color: 7,
            material: 3,
        })
    );
    it.data.file_id = 0;
    assert_eq!(Drop::of(1, &it, None, (0, 0, 0)).icon, None);
    assert_eq!((ICON_SIZE_DEFAULT, ICON_SIZE_MAX), (48, 64));
}

/// The log keeps at most `MAX_DROPS` drops, the oldest going first. Before,
/// it grew for the whole session (and every frame scanned its unnamed ones).
#[test]
fn the_log_keeps_its_newest_drops() {
    let axe = item(item_type::AXE, 0, 1, 50, Vec::new());
    let mut log = DropLog::default();
    for k in (0_u32..).take(MAX_DROPS + 5) {
        assert!(log.observe(true, k, k, Some(&axe), None, NOON));
    }
    assert_eq!(log.drops().len(), MAX_DROPS);
    assert_eq!(log.drops()[0].item, 5, "the five oldest went");
}
