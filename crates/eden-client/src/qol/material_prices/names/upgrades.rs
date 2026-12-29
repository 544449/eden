//! The runes', insignias' and dyes' names as the game writes them, built by
//! the item namer from what a price id holds: the item type, the model id
//! and the code that makes the item.

use eden_text::TERM_FINAL;

use crate::inventory::naming::{coded_name, flag, has_tables};
use crate::inventory::{HighDetail, Item, ItemData, NO_PROFESSION};
use crate::ui_strings::WireText;

/// The item type of a rune or insignia.
const UPGRADE: u8 = 8;
/// The item type of a dye.
const DYE: u8 = 10;
/// "Vial of Dye".
const DYE_BASE: &[u16] = &[0x285a];

/// `(first, last model id, base name)`: a profession's runes ("Mesmer Rune")
/// or insignias, sorted by id.
#[rustfmt::skip]
const BASES: [(u16, u16, &[u16]); 30] = [
    (0x0382, 0x0382, &[0x22b5]), // any profession
    (0x0383, 0x0383, &[0x22b6]), // Mesmer
    (0x0384, 0x0384, &[0x22b7]), // Necromancer
    (0x0385, 0x0385, &[0x22b8]), // Elementalist
    (0x0386, 0x0386, &[0x22b9]), // Monk
    (0x0387, 0x0387, &[0x22ba]), // Warrior
    (0x0388, 0x0388, &[0x22bb]), // Ranger
    (0x0e1c, 0x0e1c, &[0x22b6]),
    (0x15ad, 0x15ad, &[0x22b6]),
    (0x15ae, 0x15af, &[0x22b5]),
    (0x15b0, 0x15b1, &[0x22b7]),
    (0x15b2, 0x15b3, &[0x22b8]),
    (0x15b4, 0x15b5, &[0x22b9]),
    (0x15b6, 0x15b7, &[0x22ba]),
    (0x15b8, 0x15b9, &[0x22bb]),
    (0x18b4, 0x18b6, &[0x55bf]), // Assassin
    (0x18b7, 0x18b9, &[0x55c0]), // Ritualist
    (0x3cb9, 0x3cbb, &[0x8101, 0x1c71]), // Dervish
    (0x3cbc, 0x3cbe, &[0x8101, 0x1c72]), // Paragon
    // The insignias.
    (0x4ab4, 0x4ab7, &[0x8101, 0x593b]), // Assassin
    (0x4ab8, 0x4aba, &[0x8101, 0x593c]), // Mesmer
    (0x4abb, 0x4ac1, &[0x8101, 0x593d]), // any profession
    (0x4ac2, 0x4ac7, &[0x8101, 0x59b8]), // Necromancer
    (0x4ac8, 0x4acc, &[0x8101, 0x593f]), // Elementalist
    (0x4acd, 0x4acf, &[0x8101, 0x5940]), // Monk
    (0x4ad0, 0x4ad4, &[0x8101, 0x5941]), // Warrior
    (0x4ad5, 0x4ada, &[0x8101, 0x5942]), // Ranger
    (0x4adb, 0x4adc, &[0x8101, 0x5943]), // Dervish
    (0x4add, 0x4adf, &[0x8101, 0x5944]), // Ritualist
    (0x4ae0, 0x4ae0, &[0x8101, 0x5945]), // Paragon
];

/// The code that stands before a price id's own one and names the item, for
/// the ids whose code only says what the item does.
const fn naming_code(code: u32) -> Option<u32> {
    match code {
        0x27e8_02a9 => Some(0x2530_0414), // Bloodstained
        0x27e8_02b6 => Some(0x2530_0410), // Lieutenant's
        0x27e8_02b7 => Some(0x2530_0412), // Stonefist
        // A ranked rune: its slot, its own code names it.
        _ if matches!(code >> 20, 0x21e | 0x27e) => Some(0x2530_015f),
        _ => None,
    }
}

/// The name of the rune, insignia or dye with price id `id`; `None` for
/// another item, or before the game's item tables are there.
pub(super) fn name(id: &str) -> Option<WireText> {
    let item = item(id)?;
    has_tables().then(|| coded_name(&item, flag::NONE, 1))?
}

/// The item a price id stands for, as far as its name needs it.
fn item(id: &str) -> Option<Item> {
    let hex = |at: std::ops::Range<usize>| u32::from_str_radix(id.get(at)?, 16).ok();
    let item_type = u8::try_from(hex(0..2)?).ok()?;
    let model = hex(2..6)?;
    let code = hex(6..14)?;
    let base = match item_type {
        DYE => DYE_BASE,
        UPGRADE => {
            let model = u16::try_from(model).ok()?;
            BASES.iter().find(|b| (b.0..=b.1).contains(&model))?.2
        }
        _ => return None,
    };
    let mut units = base.to_vec();
    units.push(TERM_FINAL);
    Some(Item {
        data: ItemData {
            item_type,
            ..ItemData::default()
        },
        quantity: 1,
        formula: 0,
        salvageable: 0,
        high: Some(HighDetail {
            model_id: model,
            count: 1,
            name: Some(WireText::from_wire(units)),
            codes: naming_code(code).into_iter().chain([code]).collect(),
        }),
        at: None,
        profession: NO_PROFESSION,
        customized: false,
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::{TABS, Tab, entries};
    use super::*;

    /// Every rune, insignia and dye of the lists stands for an item with a
    /// base name, and no material does. Catches a model id left out of the
    /// bases, or an id read at the wrong place.
    #[test]
    fn every_upgrade_and_dye_has_a_base_name() {
        for tab in TABS {
            for e in entries(tab) {
                let item = item(e.info.id);
                let named = matches!(tab, Tab::Runes | Tab::Dyes);
                assert_eq!(item.is_some(), named, "{}", e.info.name);
                if let Some(high) = item.and_then(|i| i.high) {
                    assert_eq!(high.codes.last(), Some(&e.info.modifier));
                }
            }
        }
        assert!(item("08").is_none() && item("0838").is_none() && item("").is_none());
    }
}
