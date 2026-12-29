//! `AccountInventoryWindow.cpp`'s rules and Eden's file.

use eden_text::{TERM_FINAL, encode_u32};

use super::{
    AccountInventory, Captured, DecodeError, EQUIPPED, HEADER, Location, MAX_NAME_UNITS, SavedItem,
    is_chest, saved,
};
use crate::inventory::{HighDetail, Item, ItemData, NO_PROFESSION};
use crate::ui_strings::WireText;

/// A name: string `id`, terminated.
fn coded(id: u32) -> Vec<u16> {
    let mut u = encode_u32(id);
    u.push(TERM_FINAL);
    u
}

fn item(bag: u8, slot: u8, id: u32) -> SavedItem {
    SavedItem {
        bag,
        slot,
        model: 1000_u32.saturating_add(id),
        quantity: 1,
        name: coded(id),
        ..SavedItem::default()
    }
}

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Catches a storage pane or material storage counted as the character's, or a
/// carried bag as the account's.
#[test]
fn storage_and_materials_are_the_account_s() {
    assert!(is_chest(5), "material storage");
    assert!(is_chest(7) && is_chest(20), "panes 1 and 14");
    assert!(!is_chest(0) && !is_chest(4), "backpack, equipment pack");
    assert!(!is_chest(6), "unclaimed items");
    assert!(!is_chest(21) && !is_chest(EQUIPPED));
}

/// Catches a slot emptied since the last snapshot kept, or another character's
/// items lost by an update.
#[test]
fn an_update_replaces_the_character_and_the_chest() {
    let mut inv = AccountInventory::default();
    let (a, b) = (units("Alpha"), units("Beta"));
    inv.update(
        &a,
        Captured {
            character: vec![item(0, 0, 1), item(0, 1, 2)],
            chest: vec![item(7, 0, 3)],
        },
    );
    inv.update(
        &b,
        Captured {
            character: vec![item(1, 0, 4)],
            chest: vec![item(7, 0, 3), item(7, 1, 5)],
        },
    );
    inv.update(
        &a,
        Captured {
            character: vec![item(0, 1, 2)],
            chest: vec![item(7, 1, 5)],
        },
    );
    assert_eq!(inv.characters[&a], [item(0, 1, 2)]);
    assert_eq!(inv.characters[&b], [item(1, 0, 4)]);
    assert_eq!(inv.chest, [item(7, 1, 5)]);
}

/// Catches the file losing a field, a section, or a character.
#[test]
fn the_file_reads_back_what_it_wrote() {
    let mut inv = AccountInventory::default();
    inv.update(
        &units("Alpha"),
        Captured {
            character: vec![item(0, 3, 1), item(EQUIPPED, 2, 9)],
            chest: vec![item(5, 10, 3)],
        },
    );
    inv.update(&units("Ünïcode"), Captured::default());
    let text = inv.encode();
    assert!(text.starts_with(HEADER));
    assert_eq!(AccountInventory::decode(&text), Ok(inv));
}

/// The character's and the storage's gold read back; a file
/// without gold lines (an older file) loads with none known; a gold line before
/// any section or not a number is skipped; unknown storage keeps the last.
/// Fails when the chest's gold line is not written.
#[test]
fn the_gold_reads_back_and_is_optional() {
    let mut inv = AccountInventory::default();
    let (a, b) = (units("Alpha"), units("Beta"));
    inv.update(&a, Captured::default());
    inv.update(&b, Captured::default());
    inv.set_gold(&a, 1234, Some(50_000));
    inv.set_gold(&b, 0, None);
    assert_eq!(
        inv.chest_gold,
        Some(50_000),
        "unknown storage keeps the last"
    );
    let back = AccountInventory::decode(&inv.encode()).expect("the header");
    assert_eq!(back.chest_gold, Some(50_000));
    assert_eq!(back.gold.get(&a), Some(&1234));
    assert_eq!(back.gold.get(&b), Some(&0));
    assert_eq!(back, inv);
    let old = format!("{HEADER}\nchest\ni 7 0 5 2 0108\ncharacter 0041\ni 0 0 1 1 0108\n");
    let old = AccountInventory::decode(&old).expect("the header");
    assert_eq!((old.chest_gold, old.gold.len()), (None, 0));
    assert_eq!(old.characters.len(), 1);
    let bad = format!("{HEADER}\ng 5\nchest\ng x\ncharacter 0041\ng -1\n");
    let bad = AccountInventory::decode(&bad).expect("the header");
    assert_eq!((bad.chest_gold, bad.gold.len()), (None, 0));
}

/// Catches another format read as this one, a bad line failing the whole file,
/// an item before any section kept, or a name past the bound kept.
#[test]
fn a_bad_file_is_refused_and_bad_lines_are_skipped() {
    assert_eq!(
        AccountInventory::decode("{\"id\":1}"),
        Err(DecodeError::Header)
    );
    assert_eq!(AccountInventory::decode(""), Err(DecodeError::Header));
    let long = "0041".repeat(MAX_NAME_UNITS + 1);
    let text = format!(
        "{HEADER}\ni 0 0 1 1 0108\nchest\ni 7 0 5 2 0108\ni x 0 5 2 0108\ni 7 0 5 2 01\n\
         i 7 1 5 2 {long}\ni 300 0 1 1 0108\ncharacter zz\ni 0 0 1 1 0108\ncharacter 0041\n\
         i 0 0 1 1 0108\n"
    );
    let inv = AccountInventory::decode(&text).expect("the header");
    assert_eq!(inv.chest.len(), 1, "{inv:?}");
    assert_eq!(inv.chest[0].quantity, 2);
    assert_eq!(inv.characters.len(), 1);
    assert_eq!(inv.characters[&units("A")].len(), 1);
}

/// Catches the storage not first, an item without its location (the
/// character's, a hero's after the character's own, "(Chest)"), its icon inputs
/// or its description, or items out of bag order.
#[test]
fn the_rows_are_the_chest_then_each_character_in_bag_order() {
    let mut inv = AccountInventory::default();
    inv.update(&units("Alpha"), Captured::default());
    let mut hero = item(EQUIPPED, 0, 5);
    hero.hero = 9;
    let mut described = item(1, 0, 4);
    described.desc = coded(0x44);
    described.color = 3;
    inv.update(
        &units("Beta"),
        Captured {
            character: vec![hero, described, item(0, 5, 2)],
            chest: vec![item(7, 0, 3)],
        },
    );
    let rows = inv.rows();
    let at: Vec<(&Location, Vec<u16>)> = rows
        .iter()
        .map(|r| (&r.location, r.name.units().to_vec()))
        .collect();
    let Location::Character(beta) = at[1].0.clone() else {
        panic!("a character's: {at:?}");
    };
    assert_eq!(
        at,
        [
            (&Location::Chest, coded(3)),
            (&Location::Character(beta.clone()), coded(2)),
            (&Location::Character(beta), coded(4)),
            (&Location::Hero(9), coded(5)),
        ],
        "bag 0 before bag 1, the hero's last"
    );
    assert_eq!(
        rows[2].desc.as_ref().map(|d| d.units().to_vec()),
        Some(coded(0x44))
    );
    assert_eq!(rows[2].icon, (1004, 3, 0, 0));
    assert_eq!(rows[1].desc, None);
}

/// Catches the hero, icon inputs or description lost through the file, or an
/// older line (five words) no longer read.
#[test]
fn the_new_words_round_trip_and_an_old_line_reads() {
    let mut inv = AccountInventory::default();
    let mut it = item(EQUIPPED, 2, 7);
    it.hero = 12;
    it.color = 0x1234;
    it.flags = 0x20;
    it.material = 4;
    it.desc = coded(0x99);
    inv.update(
        &units("A"),
        Captured {
            character: vec![it.clone(), item(0, 0, 1)],
            chest: Vec::new(),
        },
    );
    let back = AccountInventory::decode(&inv.encode()).expect("the header");
    assert_eq!(back, inv);
    let old = format!("{HEADER}\nchest\ni 8 0 5 1 01550000\n");
    let read = AccountInventory::decode(&old).expect("the header");
    assert_eq!(read.chest.len(), 1);
    assert_eq!((read.chest[0].hero, read.chest[0].desc.len()), (0, 0));
}

/// Catches an item without its high detail kept (no name to show), or the count
/// or model not taken.
#[test]
fn an_item_is_kept_with_its_coded_name() {
    let mut it = Item {
        data: ItemData {
            file_id: 77,
            ..ItemData::default()
        },
        quantity: 3,
        formula: 0,
        salvageable: 0,
        high: None,
        at: None,
        profession: NO_PROFESSION,
        customized: false,
    };
    assert!(saved(0, 0, &it).is_none());
    it.high = Some(HighDetail {
        name: Some(WireText::from_wire(coded(0x155))),
        ..HighDetail::default()
    });
    let s = saved(2, 4, &it).expect("a name");
    assert_eq!((s.bag, s.slot, s.model, s.quantity), (2, 4, 77, 3));
    assert_eq!(s.name.last(), Some(&TERM_FINAL));
}

/// **The Options filters reach the window's rows**. At their
/// defaults the prefs hide nothing (GWToolbox's defaults, all off); each
/// hides only its own bag: the equipped items, the equipment pack (slot 4),
/// the unclaimed items (slot 6). Fails on a pref wired to the wrong filter or
/// bag.
#[test]
fn the_options_filters_reach_the_rows() {
    use crate::options::{EdenPref as P, OptionsPrefs, PrefId};
    let mut inv = AccountInventory::default();
    inv.update(
        &units("Alpha"),
        Captured {
            character: vec![
                item(1, 0, 1),
                item(EQUIPPED, 0, 2),
                item(4, 0, 3),
                item(6, 0, 4),
            ],
            chest: Vec::new(),
        },
    );
    let names = |f: super::RowFilter| -> Vec<Vec<u16>> {
        inv.rows_filtered(f)
            .iter()
            .map(|r| r.name.units().to_vec())
            .collect()
    };
    let prefs = OptionsPrefs::new();
    let base = super::RowFilter::from_prefs(|p| prefs.get(PrefId::Eden(p)));
    assert_eq!(base, super::RowFilter::default());
    assert_eq!(names(base).len(), 4);
    for (pref, gone) in [
        (P::AccountInvHideEquipment, 2),
        (P::AccountInvHideEquipmentPack, 3),
        (P::AccountInvHideUnclaimed, 4),
    ] {
        let f = super::RowFilter::from_prefs(|p| u32::from(p == pref));
        let left = names(f);
        assert_eq!(left.len(), 3, "{pref:?}");
        assert!(!left.contains(&coded(gone)), "{pref:?}");
    }
}

/// `hide_hero_armor` (`IsHeroArmor`): a hero's item in slot 2
/// or past goes; the hero's weapon (slot 0) and the character's own armor
/// stay. Fails when the hero test is dropped.
#[test]
fn hide_hero_armor_hides_only_a_heros_armor() {
    use crate::options::EdenPref as P;
    let hero = |slot, id| SavedItem {
        hero: 3,
        ..item(EQUIPPED, slot, id)
    };
    let mut inv = AccountInventory::default();
    inv.update(
        &units("Alpha"),
        Captured {
            character: vec![item(EQUIPPED, 2, 1), hero(0, 2), hero(2, 3), hero(5, 4)],
            chest: Vec::new(),
        },
    );
    let f = super::RowFilter::from_prefs(|p| u32::from(p == P::AccountInvHideHeroArmor));
    let left: Vec<Vec<u16>> = inv
        .rows_filtered(f)
        .iter()
        .map(|r| r.name.units().to_vec())
        .collect();
    assert_eq!(left, [coded(1), coded(2)]);
}

/// The model id and the single name go through the file (an older
/// line reads them as none); `window_rows` lists the other accounts after
/// this one, marked foreign, unless `hide_other_accounts`; `merge_stacks`
/// sums the stacks of one model id and single name into the first's row,
/// shown by the single name with the total, and keeps a stack without a
/// single name by its own name. **Fails if** a word is lost, another
/// account is listed while hidden, or stacks of another model merge.
#[test]
fn other_accounts_and_merged_stacks() {
    use super::{RowFilter, merge_stacks};
    let stack = |bag, slot, model_id, quantity, single: u32| SavedItem {
        model_id,
        quantity,
        single: coded(single),
        name: coded(single.saturating_add(u32::from(quantity))),
        ..item(bag, slot, 1)
    };
    let mut own = AccountInventory::default();
    own.update(
        &units("A"),
        Captured {
            character: vec![stack(1, 0, 930, 5, 0x200), stack(1, 1, 931, 2, 0x300)],
            chest: vec![stack(8, 0, 930, 250, 0x200)],
        },
    );
    let back = AccountInventory::decode(&own.encode()).expect("the header");
    assert_eq!(back, own, "the model id and the single name round-trip");
    let mut other = AccountInventory::default();
    let mut unnamed = stack(1, 0, 930, 7, 0x200);
    unnamed.single.clear();
    other.update(
        &units("B"),
        Captured {
            character: vec![stack(1, 2, 930, 1, 0x200), unnamed],
            chest: Vec::new(),
        },
    );
    let others = [other];
    let all = own.window_rows(&others, RowFilter::default());
    assert_eq!(all.len(), 5);
    assert_eq!(all.iter().filter(|r| r.foreign).count(), 2);
    let hidden = RowFilter {
        hide_other_accounts: true,
        ..RowFilter::default()
    };
    assert!(own.window_rows(&others, hidden).iter().all(|r| !r.foreign));
    let merged = own.window_rows(
        &others,
        RowFilter {
            merge_stacks: true,
            ..RowFilter::default()
        },
    );
    let summary: Vec<(u32, u32, Option<u32>, bool)> = merged
        .iter()
        .map(|r| (r.model_id, r.quantity, r.count, r.foreign))
        .collect();
    // The chest's 250 first, then A's 5 and B's 1 into it; 931 apart; B's
    // stack without a single name by its own.
    assert_eq!(
        summary,
        [
            (930, 256, Some(256), false),
            (931, 2, Some(2), false),
            (930, 7, None, true)
        ]
    );
    assert_eq!(merged[0].name.units(), coded(0x200).as_slice());
    assert_eq!(merge_stacks(Vec::new()), Vec::new());
}

/// GWToolbox's "Location / Hero" text: a
/// chest item its bag's name, a character's own "(Player)", a hero's none
/// (its name). **Fails if** the bag names are off by one.
#[test]
fn a_row_carries_gwtoolboxs_location_text() {
    use super::bag_location;
    use crate::eden_text::{EdenText as T, resolve};
    use crate::ui_strings::Language;
    let en = |p: Option<(T, Option<u32>)>| p.map(|(t, n)| resolve(t, n, Language::ENGLISH));
    assert_eq!(
        en(bag_location(true, 5, 0)).as_deref(),
        Some("Material Storage")
    );
    assert_eq!(en(bag_location(true, 7, 0)).as_deref(), Some("Storage 1"));
    assert_eq!(en(bag_location(true, 20, 0)).as_deref(), Some("Storage 14"));
    assert_eq!(
        en(bag_location(true, EQUIPPED, 0)).as_deref(),
        Some("Equipped Items")
    );
    assert_eq!(en(bag_location(false, 0, 0)).as_deref(), Some("(Player)"));
    assert_eq!(bag_location(false, EQUIPPED, 3), None);
    assert_eq!(bag_location(true, 21, 0), None, "no such bag");
}
