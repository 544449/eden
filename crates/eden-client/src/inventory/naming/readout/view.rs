//! The readout as a window shows it (the Target Info window): per slot the
//! item's name in its rarity colour, its lines, and the raw values apart
//! from them. The words around the values are the window's own.

use std::collections::BTreeSet;

use super::super::{Param, encode};
use super::{CodeUse, Facts, Profession, Read, Readout, Shown, slot_number};
use crate::armory::EquipSlot;
use crate::inventory::NO_PROFESSION;
use crate::ui_strings::WireText;

/// A number and the game's name for it, if it has one.
pub type Named = (u32, Option<String>);

/// One slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotView {
    /// The slot.
    pub slot: EquipSlot,
    /// Its number in the equipment messages.
    pub number: usize,
    /// The item id sent for it; 0: empty.
    pub id: u32,
    /// The item; `None`: no detail of it came.
    pub item: Option<ItemView>,
}

/// One item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemView {
    /// Its name, coloured by its rarity; `None`: none was sent or looked up.
    pub name: Option<WireText>,
    /// The name is the game's `PvP` item table's, not one that was sent.
    pub looked_up: bool,
    /// What it does, line by line.
    pub lines: Vec<String>,
    /// Its values as sent.
    pub raw: RawView,
}

/// An item's values as sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawView {
    /// The type.
    pub item_type: Named,
    /// The profession; `None`: not sent.
    pub profession: Option<Named>,
    /// The profession of its row in the game's `PvP` item table, for an item
    /// looked up there.
    pub table_profession: Option<Named>,
    /// The model file.
    pub file: u32,
    /// The model id; `None`: not sent.
    pub model: Option<u32>,
    /// The dye word's bytes.
    pub dye: [u8; 2],
    /// Its colours' names.
    pub dyes: Vec<String>,
    /// The material.
    pub material: u8,
    /// The value.
    pub value: u32,
    /// The flags.
    pub flags: u32,
    /// The modifier words, in order.
    pub words: Vec<WordView>,
}

/// One modifier word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordView {
    /// The word.
    pub code: u32,
    /// What the item gains with it: new lines, a new name.
    pub gains: Vec<String>,
    /// The game's describer has no meaning for it.
    pub unknown: bool,
}

impl Facts {
    /// The name shown, in its rarity's colour template.
    fn coloured(&self) -> Option<WireText> {
        let sent = self.shown().and_then(|s| s.name.as_ref());
        let name = sent.or_else(|| self.table.as_ref().map(|t| &t.name))?;
        encode(self.rarity, &[Param::Str(name)])
    }

    fn view(&self, read: &Read<'_>) -> ItemView {
        let named = |p: &Profession| (p.id, p.name.as_ref().map(read));
        let d = &self.data;
        let words = self.sent.as_ref().map_or_default(|sent| {
            let mut before: &Shown = &sent.bare;
            let mut out = Vec::with_capacity(sent.words.len());
            for word in &sent.words {
                let (mut gains, name) = word.gained(before, read);
                gains.extend(name);
                out.push(WordView {
                    code: word.code,
                    unknown: word.used == CodeUse::Unknown,
                    gains,
                });
                before = &word.shown;
            }
            out
        });
        let description = self.shown().and_then(|s| s.description.as_ref());
        ItemView {
            name: self.coloured(),
            looked_up: self.table.is_some()
                && self.shown().is_none_or(|shown| shown.name.is_none()),
            lines: description
                .map_or_default(read)
                .lines()
                .map(str::to_owned)
                .collect(),
            raw: RawView {
                item_type: (u32::from(d.item_type), self.kind.as_ref().map(read)),
                profession: (self.profession.id != u32::from(NO_PROFESSION))
                    .then(|| named(&self.profession)),
                table_profession: self.table.as_ref().map(|t| named(&t.profession)),
                file: d.file_id,
                model: self.sent.as_ref().map(|s| s.model_id),
                dye: d.color.to_le_bytes(),
                dyes: self.dyes.iter().map(read).collect(),
                material: d.material,
                value: d.value,
                flags: d.flags,
                words,
            },
        }
    }
}

impl Readout {
    /// Every coded string [`Self::slots`] reads or hands on.
    #[must_use]
    pub fn window_texts(&self) -> BTreeSet<WireText> {
        let mut out = self.texts();
        out.extend(
            self.blocks
                .iter()
                .filter_map(|b| b.facts.as_ref()?.coloured()),
        );
        out
    }

    /// The slots, in their order. `text` is a coded string's text; one not
    /// in yet reads as nothing.
    #[must_use]
    pub fn slots(&self, text: &dyn Fn(&WireText) -> Option<String>) -> Vec<SlotView> {
        let read = |t: &WireText| text(t).unwrap_or_default();
        self.blocks
            .iter()
            .map(|b| SlotView {
                slot: b.slot,
                number: slot_number(b.slot),
                id: b.id,
                item: b.facts.as_ref().map(|f| f.view(&read)),
            })
            .collect()
    }
}
