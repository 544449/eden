//! Worn items printed as the server sent them (the bug report's "target
//! equipment"): each equip slot, every field of its item, and every modifier
//! word raw beside the text the item's name and description gain with it.
//!
//! [`Readout::of`] is one function over the slots' item data. Its texts are
//! coded strings ([`Readout::texts`]): the caller resolves them (the string
//! service, so in the game's own words) and [`Readout::lines`] prints them.
//! Every literal run in them, a customized item's player name, is replaced
//! by `<name>` first ([`without_literals`]).
//!
//! Nothing is tidied: a slot holds whatever item was sent for it, an item
//! sent without a name or words says so, and a word the describer has no arm
//! for is "unknown" ([`super::describe`]'s switch itself decides).
//!
//! Eden-original (diagnostics).

use std::collections::BTreeSet;

use super::describe::{CodeUse, ItemTables, TYPE_NAMES, code_use, item_flag};
use super::{
    coded_description, coded_name_with, colour, colour_of, describe, enhanced, flag, text_id,
};
use crate::agent_model::dress::ITEM_FLAG_COMPOSITE;
use crate::armory::EquipSlot;
use crate::dye_dialog::{ITEM_DYED, text::COLOUR_NAMES};
use crate::inventory::census::without_literals;
use crate::inventory::use_tool::upgrade_flag;
use crate::inventory::{Item, ItemData, NO_PROFESSION};
use crate::labels::profession_string_id;
use crate::pvp_catalogue::ANY_PROFESSION;
use crate::ui_strings::WireText;

/// The item flag bits Eden has a meaning for; any other set bit prints as
/// "unknown".
const FLAGS: [(u32, &str); 22] = [
    (item_flag::VALUED, "its value is shown"),
    (0x2, "armor"),
    (ITEM_FLAG_COMPOSITE, "drawn as part of the body"),
    (item_flag::UNIQUE, "unique"),
    (item_flag::MATERIAL_COMMON, "common material"),
    (0x100, "salvage offers no upgrades"),
    (upgrade_flag::SUFFIX_BASE, "a base that takes a suffix"),
    (0x1000, "salvage offers no upgrades"),
    (upgrade_flag::NO_PREFIX, "takes no prefix"),
    (upgrade_flag::NO_SUFFIX, "takes no suffix"),
    (upgrade_flag::PREFIX, "has a prefix (armor: an insignia)"),
    (item_flag::RARE, "rare"),
    (upgrade_flag::SUFFIX, "has a suffix (armor: a rune)"),
    (item_flag::TWO_HANDS, "two-handed"),
    (item_flag::UNCOMMON, "uncommon"),
    (item_flag::UNIDENTIFIED, "unidentified"),
    (0x200_0000, "weapon"),
    (upgrade_flag::INSCRIPTION, "has an inscription"),
    (upgrade_flag::INSCRIBABLE, "takes an inscription"),
    (item_flag::UNIQUE_PVP, "PvP item, never salvaged"),
    (ITEM_DYED, "dyed"),
    (item_flag::DEDICATED, "dedicated at the Hall of Monuments"),
];

/// The table's columns.
const COLUMNS: &str = "item no. | slot | item | rarity | type | profession | file | model | dye | \
                       material | value | flags | mods";
/// An item that came without modifier words.
const NO_WORDS: &str = "no modifier words sent";
/// An item id no detail came for.
const NO_DATA: &str = "no item data sent";

/// One equip slot, as the equipment messages filled it.
#[derive(Clone, Copy, Debug)]
pub struct WornSlot<'a> {
    /// The slot.
    pub slot: EquipSlot,
    /// The item id in it; 0: empty.
    pub id: u32,
    /// The item; `None`: no detail of it came.
    pub item: Option<&'a Item>,
    /// For an item sent without a name: the row of the game's `PvP` item
    /// table with its model file and type.
    pub table: Option<TableRow>,
}

/// What a row of the game's `PvP` item table says of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableRow {
    /// Its number.
    pub row: u32,
    /// Its name's string id.
    pub name_id: u32,
    /// The profession it is for ([`ANY_PROFESSION`]: any).
    pub profession: u32,
}

/// The print of a set of slots ([`Readout::of`]).
#[derive(Clone, Debug, Default)]
pub struct Readout {
    blocks: Vec<Block>,
}

/// One slot's print.
#[derive(Clone, Debug)]
struct Block {
    slot: EquipSlot,
    id: u32,
    facts: Option<Facts>,
}

/// One item's.
#[derive(Clone, Debug)]
struct Facts {
    data: ItemData,
    quantity: u16,
    formula: u16,
    salvageable: u8,
    /// The one sent for it; [`NO_PROFESSION`]: none was.
    profession: Profession,
    customized: bool,
    /// The template the game colours its name with ([`colour`]), an item
    /// sent without a name included.
    rarity: u32,
    /// The type's name.
    kind: Option<WireText>,
    /// The dye word's colours' names, lowest nibble first; none when the
    /// word is not a dye mix ([`ITEM_DYED`]).
    dyes: Vec<WireText>,
    sent: Option<Sent>,
    table: Option<Table>,
}

/// [`TableRow`], its names coded.
#[derive(Clone, Debug)]
struct Table {
    row: u32,
    name: WireText,
    profession: Profession,
}

/// A profession's number and name.
#[derive(Clone, Debug)]
struct Profession {
    id: u32,
    /// `None`: the game has none for the number.
    name: Option<WireText>,
}

impl Profession {
    fn of(id: u32) -> Self {
        let name = u8::try_from(id).ok().and_then(profession_string_id);
        Self {
            id,
            name: name.and_then(text_id),
        }
    }

    /// "Mesmer (5)"; a number without a name alone, in hex.
    fn words(&self, read: &Read<'_>) -> String {
        self.name.as_ref().map_or_else(
            || format!("0x{:x}", self.id),
            |name| format!("{} ({})", read(name), self.id),
        )
    }
}

/// The high detail's half.
#[derive(Clone, Debug)]
struct Sent {
    model_id: u32,
    count: u16,
    /// The coded name's units, literals as `<name>`.
    units: Option<String>,
    /// The name and description before the first word.
    bare: Shown,
    words: Vec<Word>,
}

/// An item's name and description.
#[derive(Clone, Debug, Default)]
struct Shown {
    name: Option<WireText>,
    description: Option<WireText>,
}

/// One modifier word.
#[derive(Clone, Debug)]
struct Word {
    code: u32,
    used: CodeUse,
    /// What the item shows with the words up to this one.
    shown: Shown,
}

impl Shown {
    /// `item` with only its first `n` words.
    fn after(item: &Item, n: usize, tables: &dyn ItemTables) -> Self {
        let mut part = item.clone();
        if let Some(high) = part.high.as_mut() {
            high.codes.truncate(n);
        }
        let clean = |t: Option<WireText>| t.as_ref().and_then(without_literals);
        Self {
            name: clean(coded_name_with(&part, flag::NONE, 0, tables)),
            description: clean(coded_description(&part, describe::flag::ALL, 0, 0, tables)),
        }
    }
}

impl Facts {
    fn of(item: &Item, table: Option<TableRow>, tables: &dyn ItemTables) -> Self {
        let sent = item.high.as_ref().map(|high| Sent {
            model_id: high.model_id,
            count: high.count,
            units: high.name.as_ref().map(WireText::redacted_words),
            bare: Shown::after(item, 0, tables),
            words: (1..)
                .zip(&high.codes)
                .map(|(n, &code)| Word {
                    code,
                    used: code_use(item, code),
                    shown: Shown::after(item, n, tables),
                })
                .collect(),
        });
        let dyes = (item.data.flags & ITEM_DYED != 0)
            .then(|| [0, 4, 8, 12].map(|shift| usize::from(item.data.color >> shift & 0xf)))
            .into_iter()
            .flatten()
            .filter(|&colour| colour != 0)
            .filter_map(|colour| text_id(*COLOUR_NAMES.get(colour)?))
            .collect();
        let (item_type, flags) = (item.data.item_type, item.data.flags);
        let codes = item.high.as_ref().map_or(&[][..], |high| &high.codes);
        Self {
            data: item.data,
            rarity: colour_of(flags, enhanced(item_type, flags, codes)),
            quantity: item.quantity,
            formula: item.formula,
            salvageable: item.salvageable,
            profession: Profession::of(item.profession.into()),
            customized: item.customized,
            kind: TYPE_NAMES
                .get(usize::from(item.data.item_type))
                .copied()
                .flatten()
                .and_then(text_id),
            dyes,
            sent,
            table: table.and_then(|t| {
                Some(Table {
                    row: t.row,
                    name: text_id(t.name_id)?,
                    profession: Profession::of(t.profession),
                })
            }),
        }
    }

    /// What the item shows with all its words.
    fn shown(&self) -> Option<&Shown> {
        let sent = self.sent.as_ref()?;
        Some(sent.words.last().map_or(&sent.bare, |w| &w.shown))
    }

    /// Its name: the one sent, else the table's, marked as looked up.
    fn title(&self, read: &Read<'_>) -> String {
        match (self.shown().and_then(|s| s.name.as_ref()), &self.table) {
            (Some(name), _) => read(name),
            (None, Some(table)) => format!("{} (looked up, not sent)", read(&table.name)),
            (None, None) => "an item sent without a name".to_owned(),
        }
    }

    /// Its profession as sent, and the table's beside it, marked.
    fn profession_words(&self, read: &Read<'_>) -> String {
        let mut out = if self.profession.id == u32::from(NO_PROFESSION) {
            format!("not sent (0x{NO_PROFESSION:x})")
        } else {
            self.profession.words(read)
        };
        if let Some(Table { profession, .. }) = &self.table {
            out.push_str(", table: ");
            if profession.id == ANY_PROFESSION {
                out.push_str("any (0xb)");
            } else {
                out.push_str(&profession.words(read));
            }
        }
        out
    }

    fn dye_words(&self, read: &Read<'_>) -> String {
        if self.data.flags & ITEM_DYED == 0 {
            return "no dye mix".to_owned();
        }
        let names: Vec<String> = self.dyes.iter().map(read).collect();
        if names.is_empty() {
            "undyed".to_owned()
        } else {
            names.join(" + ")
        }
    }

    /// The table's cells from the item's name on ([`COLUMNS`]).
    fn cells(&self, read: &Read<'_>) -> String {
        let d = &self.data;
        let kind = self
            .kind
            .as_ref()
            .map_or_else(|| "no name in the game".to_owned(), read);
        let model = self.sent.as_ref().map(|s| s.model_id.to_string());
        let [low, high] = d.color.to_le_bytes();
        let mods = match self.shown().and_then(|s| s.description.as_ref()) {
            _ if self.sent.as_ref().is_none_or(|s| s.words.is_empty()) => NO_WORDS.to_owned(),
            Some(description) => read(description).replace('\n', "; "),
            None => "no line from the words sent".to_owned(),
        };
        format!(
            "{} | {} | {} {kind} | {} | {} (0x{:X}) | {} | {low:02x} {high:02x} {} | {} | {} | \
             0x{:08X} | {mods}",
            self.title(read),
            rarity_word(self.rarity),
            d.item_type,
            self.profession_words(read),
            d.file_id,
            d.file_id,
            model.as_deref().unwrap_or("not sent"),
            self.dye_words(read),
            d.material,
            d.value,
            d.flags,
        )
    }

    /// Everything the table has no column for, and the words raw.
    fn raw(&self, read: &Read<'_>, out: &mut Vec<String>) {
        let d = &self.data;
        out.push(format!(
            "  dye word 0x{:04X}, count {}, quantity {}, formula {}, salvageable {}, \
             customized {}",
            d.color,
            self.sent
                .as_ref()
                .map_or_else(|| "not sent".to_owned(), |s| s.count.to_string()),
            self.quantity,
            self.formula,
            self.salvageable,
            if self.customized { "yes" } else { "no" },
        ));
        out.push(format!("  flags {}", flag_words(d.flags)));
        let Some(sent) = self.sent.as_ref() else {
            out.push("  no coded name sent".to_owned());
            if let Some(table) = &self.table {
                out.push(format!(
                    "  looked up in the game's PvP item table by model file and type: row {}, {}",
                    table.row,
                    read(&table.name)
                ));
            }
            out.push(format!("  {NO_WORDS}"));
            return;
        };
        out.push(format!(
            "  coded name {}",
            sent.units.as_deref().unwrap_or("empty or not valid")
        ));
        if sent.words.is_empty() {
            out.push(format!("  {NO_WORDS}"));
        }
        let mut before = &sent.bare;
        for (n, word) in (1..).zip(&sent.words) {
            out.push(format!(
                "  word {n:>2}: {:08x} (op 0x{:03x}, {}, {}): {}",
                word.code,
                word.code >> 20 & 0x3ff,
                word.code >> 8 & 0x3ff,
                word.code & 0xff,
                word.text(before, read)
            ));
            before = &word.shown;
        }
    }
}

impl Word {
    /// What the item gains with this word, `before` being what it showed
    /// without it: new description lines, and a new name.
    fn gained(&self, before: &Shown, read: &Read<'_>) -> (Vec<String>, Option<String>) {
        let all = |t: &Option<WireText>| t.as_ref().map_or_default(read);
        let old = all(&before.description);
        let mut old: Vec<&str> = old.lines().collect();
        let new = all(&self.shown.description);
        let mut gained: Vec<String> = Vec::new();
        for line in new.lines() {
            match old.iter().position(|&o| o == line) {
                Some(at) => {
                    old.remove(at);
                }
                None => gained.push(line.to_owned()),
            }
        }
        let name = (self.shown.name != before.name).then(|| all(&self.shown.name));
        (gained, name)
    }

    /// [`Self::gained`] in the report's words; else what the describer does
    /// with the word.
    fn text(&self, before: &Shown, read: &Read<'_>) -> String {
        let (mut gained, name) = self.gained(before, read);
        gained.extend(name.map(|name| format!("the name becomes {name}")));
        if !gained.is_empty() {
            return gained.join("; ");
        }
        match self.used {
            CodeUse::Skipped => "skipped by the game's describer",
            CodeUse::Read => "no line of its own",
            CodeUse::Unknown => "unknown",
        }
        .to_owned()
    }
}

/// A coded string's text.
type Read<'a> = dyn Fn(&WireText) -> String + 'a;

/// The set bits of `flags`, each with its meaning.
fn flag_words(flags: u32) -> String {
    let bits: Vec<String> = (0..u32::BITS)
        .map(|n| 1_u32 << n)
        .filter(|bit| flags & bit != 0)
        .map(|bit| {
            let name = FLAGS.iter().find(|&&(b, _)| b == bit);
            format!("0x{bit:X} {}", name.map_or("unknown", |&(_, name)| name))
        })
        .collect();
    if bits.is_empty() {
        "none set".to_owned()
    } else {
        bits.join("; ")
    }
}

/// The colour of a rarity template.
const fn rarity_word(template: u32) -> &'static str {
    match template {
        colour::ITEM_ENHANCE => "blue",
        colour::ITEM_UNCOMMON => "purple",
        colour::ITEM_RARE => "gold",
        colour::ITEM_UNIQUE => "green",
        colour::ITEM_UNIQUE_PVP => "red",
        _ => "common",
    }
}

/// `slot`'s number in the equipment messages.
fn slot_number(slot: EquipSlot) -> usize {
    let mut order = EquipSlot::BY_CHAR_SLOT.into_iter();
    order.position(|s| s == slot).unwrap_or(slot.index())
}

/// `slot` in the report's words.
const fn slot_words(slot: EquipSlot) -> &'static str {
    match slot {
        EquipSlot::RightHand => "right hand",
        EquipSlot::LeftHand => "left hand",
        EquipSlot::Chest => "chest",
        EquipSlot::Legs => "legs",
        EquipSlot::Head => "head",
        EquipSlot::Boots => "feet",
        EquipSlot::Gloves => "hands",
        EquipSlot::CostumeBody => "costume",
        EquipSlot::CostumeHead => "costume head",
    }
}

impl Readout {
    /// The print of `slots`, in their order, with the names and lines the
    /// game composes from `tables`.
    #[must_use]
    pub fn of(slots: &[WornSlot<'_>], tables: &dyn ItemTables) -> Self {
        Self {
            blocks: slots
                .iter()
                .map(|s| Block {
                    slot: s.slot,
                    id: s.id,
                    facts: s
                        .item
                        .filter(|_| s.id != 0)
                        .map(|item| Facts::of(item, s.table, tables)),
                })
                .collect(),
        }
    }

    /// Every coded string [`Self::lines`] reads.
    #[must_use]
    pub fn texts(&self) -> BTreeSet<WireText> {
        let mut out = BTreeSet::new();
        for facts in self.blocks.iter().filter_map(|b| b.facts.as_ref()) {
            out.extend(facts.kind.iter().cloned());
            out.extend(facts.dyes.iter().cloned());
            out.extend(facts.profession.name.iter().cloned());
            if let Some(table) = &facts.table {
                out.insert(table.name.clone());
                out.extend(table.profession.name.iter().cloned());
            }
            if let Some(sent) = facts.sent.as_ref() {
                for shown in std::iter::once(&sent.bare).chain(sent.words.iter().map(|w| &w.shown))
                {
                    out.extend(shown.name.iter().chain(&shown.description).cloned());
                }
            }
        }
        out
    }

    /// The print: one line of all names, the table ([`COLUMNS`], a row per
    /// slot), then what each item was sent with, raw. `text` is a coded
    /// string's text; `None` prints its coded words.
    #[must_use]
    pub fn lines(&self, text: &dyn Fn(&WireText) -> Option<String>) -> Vec<String> {
        let read = |t: &WireText| {
            text(t).unwrap_or_else(|| format!("<text not read: {}>", t.redacted_words()))
        };
        let short: Vec<String> = self
            .blocks
            .iter()
            .filter(|b| b.id != 0)
            .map(|b| {
                let item = b.facts.as_ref().map_or_else(
                    || NO_DATA.to_owned(),
                    |f| format!("{} [{}]", f.title(&read), f.dye_words(&read)),
                );
                format!("{}: {item}", slot_words(b.slot))
            })
            .collect();
        let mut out = vec![if short.is_empty() {
            "every slot is empty".to_owned()
        } else {
            short.join(", ")
        }];
        out.push(COLUMNS.to_owned());
        for block in &self.blocks {
            let cells = match block.facts.as_ref() {
                _ if block.id == 0 => "empty".to_owned(),
                None => NO_DATA.to_owned(),
                Some(facts) => facts.cells(&read),
            };
            out.push(format!(
                "{} | {} {} | {cells}",
                block.id,
                slot_number(block.slot),
                slot_words(block.slot)
            ));
        }
        for block in &self.blocks {
            if let Some(facts) = block.facts.as_ref() {
                out.push(format!(
                    "slot {} ({}), item {}, raw:",
                    slot_number(block.slot),
                    slot_words(block.slot),
                    block.id
                ));
                facts.raw(&read, &mut out);
            }
        }
        out
    }
}

pub mod view;

#[cfg(test)]
mod tests;
