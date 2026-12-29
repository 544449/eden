//! GWToolbox's account-inventory recap in the item tooltip
//! (`ItemTooltipModule.cpp` `AppendAccountInventoryInfo`, setting
//! `show_account_inventory`, default off; `AccountInventoryWindow.cpp`
//! `GetItemInventoryData`). It reads Eden's account inventory
//! (`crate::account_inv`) and sends nothing.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`recap`] | `GetItemInventoryData`: every stack matching the hovered item counts; the chest's into `storage` too; each character's bags but the equipped items (`Bag::Equipped_Items`) into its own count; the per-character list only when `total > 1` |
//! | [`lines`] | `AppendAccountInventoryInfo`: nothing at 0; `"Account quantity: 1"` at 1; else `"Account quantity: {total} (Storage: {storage})"` and a grey `" - {name}: {qty}"` line per character |
//!
//! **Eden's match**: GWToolbox matches a stack by `model_id` and the encoded
//! **description**; Eden's account file keeps each item's model file id and
//! coded **name** (`account_inv::SavedItem`), so a stack matches by those two
//! ([`key`]). Two items with one name and one model file but different mods
//! count together here. Not ported: the heroes' bags (Eden's file has none).
//! The ground items' name tags: [`super::item_tag`].
//!
//! Source: transcribed from GWToolbox++ `ItemTooltipModule.cpp` and
//! `AccountInventoryWindow.cpp`.

use eden_text::TERM_FINAL;

use crate::account_inv::{AccountInventory, EQUIPPED};
use crate::eden_text::{EdenText, resolve, resolve_words};
use crate::inventory::Item;
use crate::inventory::naming::{self, coded_name};
use crate::ui_strings::Language;

/// What `GetItemInventoryData` adds up for one item.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recap {
    /// Every matching stack's count.
    pub total: u32,
    /// The account storage's part.
    pub storage: u32,
    /// Each character's part, by name (only when `total > 1`).
    pub characters: Vec<(Vec<u16>, u32)>,
}

/// One tooltip line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecapLine {
    /// The text (an `EncodedLiteral`).
    pub text: String,
    /// In `Colors::Grey` (a character's line), else in `price_color`.
    pub grey: bool,
}

/// The account file's key of `item`: its model file id and coded name, as
/// `account_inv` saves them (the name ends in `TERM_FINAL`). `None` without
/// a name yet.
#[must_use]
pub fn key(item: &Item) -> Option<(u32, Vec<u16>)> {
    let name = coded_name(item, naming::flag::ALL, 0)?;
    let mut units = name.units().to_vec();
    if units.last() != Some(&TERM_FINAL) {
        units.push(TERM_FINAL);
    }
    Some((item.data.file_id, units))
}

/// `GetItemInventoryData` for the item whose [`key`] is `(model, name)`.
#[must_use]
pub fn recap(inv: &AccountInventory, model: u32, name: &[u16]) -> Recap {
    let matches = |i: &crate::account_inv::SavedItem| i.model == model && i.name == name;
    let mut out = Recap::default();
    for i in inv.chest.iter().filter(|i| matches(i)) {
        out.total = out.total.saturating_add(u32::from(i.quantity));
        out.storage = out.storage.saturating_add(u32::from(i.quantity));
    }
    let mut characters = Vec::new();
    for (character, items) in &inv.characters {
        let n = items
            .iter()
            .filter(|i| i.bag != EQUIPPED && matches(i))
            .fold(0u32, |n, i| n.saturating_add(u32::from(i.quantity)));
        if n > 0 {
            out.total = out.total.saturating_add(n);
            characters.push((character.clone(), n));
        }
    }
    if out.total > 1 {
        out.characters = characters;
    }
    out
}

/// `AppendAccountInventoryInfo`'s lines for `r`, in `language`.
#[must_use]
pub fn lines(r: &Recap, language: Language) -> Vec<RecapLine> {
    let plain = |text: String| RecapLine { text, grey: false };
    match r.total {
        0 => Vec::new(),
        1 => vec![plain(resolve(EdenText::AccountQuantity, Some(1), language))],
        total => std::iter::once(plain(resolve_words(
            EdenText::AccountQuantityStorage,
            [total, r.storage, 0],
            ["", ""],
            language,
        )))
        .chain(r.characters.iter().map(|(name, n)| {
            let name: String =
                char::decode_utf16(name.iter().copied().filter(|&u| u != TERM_FINAL))
                    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                    .collect();
            RecapLine {
                text: format!("  - {name}: {n}"),
                grey: true,
            }
        }))
        .collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Recap, recap};
    use crate::account_inv::{AccountInventory, EQUIPPED, SavedItem};

    const MODEL: u32 = 0x1234;

    fn lines(r: &Recap) -> Vec<super::RecapLine> {
        super::lines(r, crate::ui_strings::Language::ENGLISH)
    }

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn item(bag: u8, model: u32, name: &str, quantity: u16) -> SavedItem {
        SavedItem {
            bag,
            slot: 0,
            model,
            quantity,
            name: units(name),
            ..SavedItem::default()
        }
    }

    fn inventory() -> AccountInventory {
        let mut characters = BTreeMap::new();
        characters.insert(
            units("Bravo"),
            vec![
                item(1, MODEL, "Ecto", 3),
                item(EQUIPPED, MODEL, "Ecto", 50),
                item(2, MODEL, "Other", 9),
            ],
        );
        characters.insert(units("Alpha"), vec![item(3, MODEL, "Ecto", 2)]);
        characters.insert(units("Charlie"), vec![item(1, MODEL + 1, "Ecto", 4)]);
        AccountInventory {
            chest: vec![item(8, MODEL, "Ecto", 10)],
            characters,
            ..AccountInventory::default()
        }
    }

    /// The chest counts into total and storage, each character's bags but
    /// the equipped items into its own line, sorted by name; another model
    /// or name does not match. Fails when the equipped items are counted.
    #[test]
    fn the_recap_adds_the_chest_and_each_characters_bags() {
        let r = recap(&inventory(), MODEL, &units("Ecto"));
        assert_eq!(
            r,
            Recap {
                total: 15,
                storage: 10,
                characters: vec![(units("Alpha"), 2), (units("Bravo"), 3)],
            }
        );
        let text: Vec<(String, bool)> = lines(&r).into_iter().map(|l| (l.text, l.grey)).collect();
        assert_eq!(
            text,
            [
                ("Account quantity: 15 (Storage: 10)".to_owned(), false),
                ("  - Alpha: 2".to_owned(), true),
                ("  - Bravo: 3".to_owned(), true),
            ]
        );
    }

    /// One item: the single line, no storage, no characters; none: nothing.
    /// Fails when the `total == 1` arm is dropped (the long form).
    #[test]
    fn one_item_is_one_line_and_none_is_nothing() {
        let r = recap(&inventory(), MODEL, &units("Other"));
        assert_eq!(r.total, 9);
        let mut inv = inventory();
        inv.characters.clear();
        inv.chest = vec![item(8, MODEL, "Ecto", 1)];
        let one = recap(&inv, MODEL, &units("Ecto"));
        assert_eq!(one.characters, []);
        let text: Vec<String> = lines(&one).into_iter().map(|l| l.text).collect();
        assert_eq!(text, ["Account quantity: 1"]);
        assert_eq!(lines(&Recap::default()), []);
    }
}
