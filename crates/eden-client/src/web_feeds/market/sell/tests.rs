//! "Sell Item on GWMarket" on synthetic items.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures"
)]

use super::*;
use crate::inventory::{HighDetail, ItemData, NO_PROFESSION};
use crate::ui_art::{RichText, TextRun};

fn item(item_type: u8, flags: u32, formula: u16, codes: Vec<u32>) -> Item {
    Item {
        data: ItemData {
            item_type,
            flags,
            ..ItemData::default()
        },
        quantity: 1,
        formula,
        salvageable: 0,
        high: Some(HighDetail {
            model_id: 1,
            count: 1,
            name: crate::agent_text::names::literal_name("Thing"),
            codes,
        }),
        at: None,
        profession: NO_PROFESSION,
        customized: false,
    }
}

/// `CanSellItem`, `IsOldSchool` and the market's requirement reading.
/// **Fails if** a customised or untradable item is offered, an
/// inscribable sword counts as Old School, or the modifier's arguments are
/// read the drops' way round.
#[test]
fn the_items_facts_follow_gwtoolbox() {
    let sword = item(item_type::SWORD, PREFIX_FIXED, 10, vec![0x2798_1409]);
    assert!(sellable(&sword));
    assert!(old_school(&sword));
    assert_eq!(requirement(&sword), Some((0x09, 0x14 & 0xf)));
    let inscribable = item(item_type::SWORD, PREFIX_FIXED | INSCRIBABLE, 10, Vec::new());
    assert!(!old_school(&inscribable));
    let wand = item(item_type::WAND, PREFIX_FIXED, 10, Vec::new());
    assert!(!old_school(&wand), "a wand with a suffix slot");
    let mut custom = sword.clone();
    custom.customized = true;
    assert!(!sellable(&custom));
    assert!(!sellable(&item(
        item_type::SWORD,
        NOT_TRADABLE,
        10,
        Vec::new()
    )));
    let f = facts(&item(RUNE_MOD, 0, 0, Vec::new()));
    assert!(f.rune_mod && !f.weapon && !f.dye);
}

fn run(text: &str, colour: Option<[u8; 4]>, br: bool) -> TextRun {
    let mut r = RichText::from_text(text).runs.remove(0);
    r.style.colour = colour;
    if br {
        r.break_before = Break::Line;
    }
    r
}

/// A weapon's listing: the singular name, the damage / requirement lines
/// kept, a dull line dropped, "Old School", and 5 Platinum for 1.
/// **Fails if** the dull line survives (its tag not given back) or the
/// attribute's English name is not the weapon detail's.
#[test]
fn a_weapon_is_listed_as_gwtoolbox_lists_it() {
    let sword = item(item_type::SWORD, PREFIX_FIXED, 10, vec![0x2798_1409]);
    let rich = RichText {
        runs: vec![
            run("Slashing Dmg: 15-22", None, false),
            run("Fine craftsmanship", Some([0xa0, 0xa0, 0xa0, 0xff]), true),
            run("(Requires 9 Swordsmanship)", None, true),
        ],
        anchors: Vec::new(),
    };
    let description = marked_text(&UiText::from_rich(rich));
    assert_eq!(
        description,
        "Slashing Dmg: 15-22\n<c=@ItemDull>Fine craftsmanship\n(Requires 9 Swordsmanship)"
    );
    let texts = SellTexts {
        item: 7,
        asked: [
            Part::Name,
            Part::Complete,
            Part::Description,
            Part::Attribute,
        ]
        .into_iter()
        .map(|p| (p, StringKey::Id(1), None))
        .collect(),
        landed: vec![
            (Part::Name, "Long Sword".to_owned()),
            (Part::Complete, "Long Sword".to_owned()),
            (Part::Description, description),
            (Part::Attribute, "Swordsmanship".to_owned()),
        ],
    };
    let edit = texts.listing(&sword, false).expect("ready");
    assert_eq!(edit.name, "Long Sword");
    assert!(
        !edit.description.contains("craftsmanship"),
        "{}",
        edit.description
    );
    assert!(edit.description.contains("(Requires 9 Swordsmanship)"));
    assert!(
        edit.description.ends_with("Old School"),
        "{}",
        edit.description
    );
    let weapon = edit.item.item.weapon.expect("weapon details");
    assert_eq!(weapon.attribute, "Swordsmanship");
    assert_eq!(edit.item.item.quantity, 1);
    assert_eq!(edit.price.price, 5.0);
}
