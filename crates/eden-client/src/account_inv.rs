//! GWToolbox's Account Inventory (`Windows/AccountInventoryWindow.cpp`):
//! a snapshot of every character's bags and the account's storage, kept in
//! a local file per account, listed in a window. **OURS** in Eden (an Eden
//! feature ported from GWToolbox); it reads the inventory store
//! (`crate::inventory`) and sends nothing.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`is_chest`] | `IsChestBag` `:150`: material storage and storage panes 1–14 belong to the account |
//! | [`capture`] | `PostMapLoad` `:1820`–`:1946`: every bag of the player's inventory, the equipped items (`Equipped_Items`), each item's model, count and coded description |
//! | [`AccountInventory::update`] | the character's and the chest's slots replaced by what is there now (`ClearMissingItem` for an empty slot) |
//! | [`AccountInventory::encode`] / [`AccountInventory::decode`] | one file per account (`AccountIniPath` `:960`, `inventories/tmp<guid>.json`): `AccountJson` `:86` — chest bags, characters' bags; the description as concatenated 4-hex code units, as GWToolbox writes it |
//! | [`AccountInventory::set_gold`] | GWToolbox's gold update (`c0e9d26d7`): the character's gold and the storage's, the JSON's optional `"g"` on a character and on the chest |
//! | [`AccountInventory::rows`] | the items table's character column ("(Chest)" for the account's storage) and description (`Draw` `:1975`) |
//!
//! Eden's file is a line format, not GWToolbox's JSON (no JSON crate in
//! `eden-client`): the same content per item (bag, slot, model file id,
//! count, coded name). It is named by a digest of the account `Guid` (the
//! chat log's key), never by a name or the `Guid`. Character names are kept
//! in the file (the window lists them, as GWToolbox's does) and are never
//! logged.
//!
//! "Gather Inventories" (every character played once, on the player's own
//! press) is [`gather`]. The heroes' equipped items (`PostMapLoad`'s hero
//! pass), each item's icon inputs and its tip description are kept; a row is an
//! item with its location (`ItemRef`'s character or hero, "(Chest)" for the
//! storage). Not ported: merge stacks, the free-slots table, the column sort
//! and filters, the click that jumps to an item's character.
//!
//! # Parsing (untrusted: a file on disk)
//!
//! - Minimum valid input: the [`HEADER`] line.
//! - Most it can allocate: [`MAX_ITEMS`] items of at most [`MAX_NAME_UNITS`]
//!   units over at most [`MAX_CHARACTERS`] characters (the caller reads at
//!   most [`MAX_FILE_BYTES`]).
//! - A line that does not parse, a name past the bound, an item past the
//!   item bound or before any section is skipped; a missing or unknown
//!   header is an error (no partial read of another format).
//!
//! Source: behaviour from GWToolbox++ `AccountInventoryWindow.cpp`
//! (`origin/dev` `090f4ef59`, MIT). Bags are the client's bag slot ids;
//! GWCA names are labels only.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use eden_text::TERM_FINAL;

use crate::chat::line::valid;
use crate::hex_units;
use crate::inventory::naming::{self, coded_name};
use crate::inventory::{BagSlot, InventoryStore, Item, MATERIALS_SLOT, STORAGE_FIRST};
use crate::ui_strings::WireText;

pub mod gather;
#[cfg(test)]
mod tests;

/// The file's first line (format and version).
pub const HEADER: &str = "eden-account-inventory 1";
/// The most bytes a caller reads of a file.
pub const MAX_FILE_BYTES: u64 = 4 << 20;
/// The most items kept.
pub const MAX_ITEMS: usize = 20_000;
/// The most characters kept.
pub const MAX_CHARACTERS: usize = 100;
/// The most units in a name.
pub const MAX_NAME_UNITS: usize = 512;
/// The last storage pane's slot (panes 1–14 are 7–20).
pub const STORAGE_LAST: u8 = 20;
/// The equipped items' bag in the file (GWToolbox's `Bag::Equipped_Items`;
/// Eden keeps them in a bag of type 2, not at a bag slot).
pub const EQUIPPED: u8 = 0xff;
/// The section line of the account's storage.
const CHEST_LINE: &str = "chest";
/// The section line of a character (then its name).
const CHARACTER_TAG: &str = "character";
/// An item line's tag.
const ITEM_TAG: &str = "i";
/// A gold line's tag (the section's gold; GWToolbox's `"g"`).
const GOLD_TAG: &str = "g";
/// An item line's description word for none.
const NO_DESC: &str = "-";

/// GWToolbox's `AccountInventoryWindow` filters Eden can
/// apply (`.h` 23–26, `Draw` 908–911), all off by default. Not built (no
/// row): `detailed_view` (Eden lists, no icon grid). Built:
/// `hide_hero_armor` (`IsHeroArmor` 171–174: a hero's item in slot 2 or
/// past). Also (`e5189c58c` `SortAndFilterInventory` 885–946):
/// `hide_other_accounts` and `merge_stacks` ([`AccountInventory::window_rows`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "GWToolbox's independent filters"
)]
pub struct RowFilter {
    /// `hide_equipment`: the equipped items ([`EQUIPPED`]). GWToolbox also
    /// hides an item flagged `equipped` in a bag (a weapon set); Eden keeps no
    /// such flag.
    pub hide_equipment: bool,
    /// `hide_equipment_pack`: the equipment pack's contents.
    pub hide_equipment_pack: bool,
    /// `hide_unclaimed_items`: the unclaimed items' bag.
    pub hide_unclaimed: bool,
    /// `hide_hero_armor`: a hero's armor ([`HERO_ARMOR_SLOT`]
    /// and past).
    pub hide_hero_armor: bool,
    /// `hide_other_accounts`: only the logged-in account's items.
    pub hide_other_accounts: bool,
    /// `merge_stacks`: one row per model id and single name, its count
    /// the stacks' sum ([`merge_stacks`]).
    pub merge_stacks: bool,
}

/// `IsHeroArmor`'s first slot (`slot >= 2`: past the weapon and offhand).
pub const HERO_ARMOR_SLOT: u8 = 2;

/// The equipment pack's bag slot (`Bag::Equipment_Pack`).
const EQUIPMENT_PACK_SLOT: u8 = 4;
/// The unclaimed items' bag slot (`Bag::Unclaimed_Items`).
const UNCLAIMED_SLOT: u8 = 6;

impl RowFilter {
    /// The filters out of the Options rows (`EdenPref::AccountInvHide*`).
    #[must_use]
    pub fn from_prefs(get: impl Fn(crate::options::EdenPref) -> u32) -> Self {
        use crate::options::EdenPref as P;
        Self {
            hide_equipment: get(P::AccountInvHideEquipment) != 0,
            hide_equipment_pack: get(P::AccountInvHideEquipmentPack) != 0,
            hide_unclaimed: get(P::AccountInvHideUnclaimed) != 0,
            hide_hero_armor: get(P::AccountInvHideHeroArmor) != 0,
            hide_other_accounts: get(P::AccountInvHideOtherAccounts) != 0,
            merge_stacks: get(P::AccountInvMergeStacks) != 0,
        }
    }

    /// Whether `item` is left out: by its bag ([`Self::hides`]), or a
    /// hero's armor (`IsHeroArmor(hero_id, slot)`).
    #[must_use]
    pub const fn hides_item(self, item: &SavedItem) -> bool {
        self.hides(item.bag)
            || (self.hide_hero_armor && item.hero != 0 && item.slot >= HERO_ARMOR_SLOT)
    }

    /// Whether an item in `bag` is left out.
    #[must_use]
    pub const fn hides(self, bag: u8) -> bool {
        (self.hide_equipment && bag == EQUIPPED)
            || (self.hide_equipment_pack && bag == EQUIPMENT_PACK_SLOT)
            || (self.hide_unclaimed && bag == UNCLAIMED_SLOT)
    }
}

/// `IsChestBag`: material storage or a storage pane.
#[must_use]
pub const fn is_chest(bag: u8) -> bool {
    bag == MATERIALS_SLOT || (bag >= STORAGE_FIRST && bag <= STORAGE_LAST)
}

/// One kept item.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SavedItem {
    /// Its bag slot, or [`EQUIPPED`].
    pub bag: u8,
    /// Its slot in the bag.
    pub slot: u8,
    /// The model file id (`ItemData::file_id`).
    pub model: u32,
    /// The count.
    pub quantity: u16,
    /// The coded name with its count and colour (the coded item name `(item,
    /// all, 0)`, GWToolbox's description), terminated.
    pub name: Vec<u16>,
    /// The hero (`EHero`) it is equipped on; 0: the character's own.
    pub hero: u16,
    /// The icon's inputs (`ItemData` colour, flags, material; GWToolbox's
    /// `GetItemImage(model_file_id, interaction, dyes)`).
    pub color: u16,
    /// See [`Self::color`].
    pub flags: u32,
    /// See [`Self::color`].
    pub material: u8,
    /// The tip's coded description, terminated; empty: none.
    pub desc: Vec<u16>,
    /// The model id (GWToolbox's `model_id`: its "Model ID" filter); 0: not
    /// kept (an older file).
    pub model_id: u32,
    /// The single coded name in its colour, no count
    /// (the item coded name `(item, all but count, 0)`: GWToolbox merges by
    /// `single_item_name`), terminated; empty: not kept.
    pub single: Vec<u16>,
}

impl std::fmt::Debug for SavedItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A customised item's name may carry a character's: lengths only.
        write!(
            f,
            "SavedItem({}/{} hero {} model {} x{}, [{} units])",
            self.bag,
            self.slot,
            self.hero,
            self.model,
            self.quantity,
            self.name.len()
        )
    }
}

/// What [`capture`] read: the character's items and the account's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Captured {
    /// The bags and equipped items.
    pub character: Vec<SavedItem>,
    /// The storage panes and material storage.
    pub chest: Vec<SavedItem>,
}

/// One item as kept, `None` without its high detail (no name yet).
fn saved(bag: u8, slot: usize, item: &Item) -> Option<SavedItem> {
    let name = coded_name(item, naming::flag::ALL, 0)?;
    let mut units = name.units().to_vec();
    if units.last() != Some(&TERM_FINAL) {
        units.push(TERM_FINAL);
    }
    let terminated = |t: WireText| {
        let mut units = t.units().to_vec();
        if units.last() != Some(&TERM_FINAL) {
            units.push(TERM_FINAL);
        }
        units
    };
    let desc = naming::tip_description(item).map_or_default(terminated);
    let single =
        coded_name(item, naming::flag::ALL & !naming::flag::COUNT, 0).map_or_default(terminated);
    Some(SavedItem {
        bag,
        slot: u8::try_from(slot).ok()?,
        model: item.data.file_id,
        quantity: item.quantity,
        name: units,
        hero: 0,
        color: item.data.color,
        flags: item.data.flags,
        material: item.data.material,
        desc,
        model_id: item.high.as_ref().map_or(0, |h| h.model_id),
        single,
    })
}

/// `PostMapLoad`'s pass over the player's inventory: every bag's items,
/// the equipped ones; `None` without the player's inventory (nothing
/// loaded, nothing to replace).
#[must_use]
pub fn capture(store: &InventoryStore) -> Option<Captured> {
    let inventory = store.player()?;
    let mut out = Captured::default();
    for bag in &inventory.bags {
        let Some(BagSlot(at)) = bag.slot else {
            continue;
        };
        for (slot, id) in bag.items.iter().enumerate() {
            let Some(item) = id.and_then(|id| store.item(id)) else {
                continue;
            };
            let Some(s) = saved(at, slot, item) else {
                continue;
            };
            if is_chest(at) {
                out.chest.push(s);
            } else {
                out.character.push(s);
            }
        }
    }
    for (slot, id) in store.equipped().unwrap_or_default().iter().enumerate() {
        if let Some(s) = id
            .and_then(|id| store.item(id))
            .and_then(|i| saved(EQUIPPED, slot, i))
        {
            out.character.push(s);
        }
    }
    // Each hero's equipped items (`PostMapLoad`'s hero pass), by hero.
    let mut heroes: Vec<_> = store.heroes().map(|(_, h)| h).collect();
    heroes.sort_by_key(|h| h.hero);
    for h in heroes {
        for (slot, id) in store
            .equipped_in(h.inventory)
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            if let Some(mut s) = id
                .and_then(|id| store.item(id))
                .and_then(|i| saved(EQUIPPED, slot, i))
            {
                s.hero = h.hero;
                out.character.push(s);
            }
        }
    }
    Some(out)
}

/// The `account_inventory` shot page's snapshot (**invented**: two
/// characters, one's hero and the storage, literal item names and
/// descriptions; the price viewer's icons for the materials and the dye).
#[must_use]
pub fn shot_inventory() -> AccountInventory {
    // Real items' model files and flags (an item always carries its model file:
    // the cell draws its icon).
    const TOME: (u32, u16, u32) = (281_720, 0, 0x2108_1201);
    const SALVAGE_KIT: (u32, u16, u32) = (153_971, 0, 0x2100_0201);
    const LOCKPICK: (u32, u16, u32) = (284_860, 0, 0x2108_2201);
    const BOW: (u32, u16, u32) = (9380, 0, 0);
    let literal = |s: &str| {
        let mut units = crate::qol::lines::literal_body(s).unwrap_or_default();
        units.push(TERM_FINAL);
        units
    };
    let item = |bag: u8, slot: u8, name: &str| SavedItem {
        bag,
        slot,
        quantity: 1,
        name: literal(name),
        desc: literal("Invented description"),
        ..SavedItem::default()
    };
    let with_icon = |mut i: SavedItem, (file, color, flags): (u32, u16, u32)| {
        (i.model, i.color, i.flags) = (file, color, flags);
        i
    };
    let bow = || with_icon(item(EQUIPPED, 0, "Bow"), BOW);
    let mut hero_bow = bow();
    hero_bow.hero = 1;
    let mut inv = AccountInventory::default();
    let name = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    inv.update(
        &name("Alpha"),
        Captured {
            character: vec![
                with_icon(item(0, 0, "Tome"), TOME),
                with_icon(item(1, 2, "Superior Salvage Kit"), SALVAGE_KIT),
            ],
            chest: Vec::new(),
        },
    );
    inv.update(
        &name("Beta"),
        Captured {
            character: vec![with_icon(item(0, 4, "Lockpick"), LOCKPICK), bow(), hero_bow],
            chest: vec![
                // The stack's count (the grid draws it on the cell).
                SavedItem {
                    quantity: 250,
                    ..with_icon(
                        item(MATERIALS_SLOT, 0, "250 Iron Ingots"),
                        (19672, 0, 0x2008_0221),
                    )
                },
                with_icon(item(STORAGE_FIRST, 3, "Dye"), (9383, 2, 0x2108_0041)),
            ],
        },
    );
    inv
}

/// Where a row's item is (GWToolbox's `ItemRef` character and location, one
/// column).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    /// The account's storage ("(Chest)").
    Chest,
    /// A character's own: the name as literal text.
    Character(WireText),
    /// A hero's (`EHero`), of the character before it.
    Hero(u16),
}

/// One row of the window: an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvRow {
    /// Where it is.
    pub location: Location,
    /// Its coded name.
    pub name: WireText,
    /// Its tip's description, `None`: none.
    pub desc: Option<WireText>,
    /// Its icon's inputs: model file id, colour, flags, material.
    pub icon: (u32, u16, u32, u8),
    /// Its model id (0: not kept).
    pub model_id: u32,
    /// Its count (merged: the stacks' sum).
    pub quantity: u32,
    /// The count a merged row shows beside its single name (GWToolbox's
    /// `"{quantity} {description}"` past 1).
    pub count: Option<u32>,
    /// Another account's (GWToolbox greys it).
    pub foreign: bool,
    /// The single name ([`SavedItem::single`]), the merge key.
    pub single: Option<WireText>,
    /// GWToolbox's "Location / Hero" text
    /// ([`bag_location`]); `None`: a hero's (its name, the host's). An
    /// Eden text and its number, resolved in the UI language by the host.
    pub place: Option<(crate::eden_text::EdenText, Option<u32>)>,
}

/// GWToolbox's `BAG_NAME`
/// (`AccountInventoryWindow.cpp` 117–118), by bag slot (GWCA's `Bag`
/// less one): the backpack … the unclaimed items; the storage panes 1–14
/// follow (`STORAGE_FIRST..=STORAGE_LAST`). Eden's own translations:
/// Eden texts, every language.
pub const BAG_NAMES: [crate::eden_text::EdenText; 7] = {
    use crate::eden_text::EdenText as T;
    [
        T::AccountInvBagBackpack,
        T::AccountInvBagBeltPouch,
        T::AccountInvBagBag1,
        T::AccountInvBagBag2,
        T::AccountInvBagEquipmentPack,
        T::AccountInvBagMaterialStorage,
        T::AccountInvBagUnclaimed,
    ]
};

/// `RebuildItemRefs`' `location` (798–845): the chest's item its bag's
/// name, a character's own `"(Player)"`, a hero's `None` (its name);
/// as an Eden text and its number (a storage pane's).
#[must_use]
pub fn bag_location(
    chest: bool,
    bag: u8,
    hero: u16,
) -> Option<(crate::eden_text::EdenText, Option<u32>)> {
    use crate::eden_text::EdenText as T;
    if hero != 0 {
        None
    } else if !chest {
        Some((T::AccountInvBagPlayer, None))
    } else if bag == EQUIPPED {
        Some((T::AccountInvBagEquipped, None))
    } else if (STORAGE_FIRST..=STORAGE_LAST).contains(&bag) {
        Some((
            T::AccountInvBagStorage,
            Some(u32::from(
                bag.saturating_sub(STORAGE_FIRST).saturating_add(1),
            )),
        ))
    } else {
        BAG_NAMES.get(usize::from(bag)).map(|&t| (t, None))
    }
}

/// (`SortAndFilterInventory` 933–941): rows of one model
/// id and one single name become the first's row, showing that name and
/// the summed count; a row without a kept single name merges by its own
/// name and keeps it. GWToolbox's key is the model id and the decoded single
/// name plus its shorthand description; Eden's single name carries the
/// composer's affixes, not the description.
#[must_use]
pub fn merge_stacks(rows: Vec<InvRow>) -> Vec<InvRow> {
    let mut out: Vec<InvRow> = Vec::new();
    let mut at: BTreeMap<(u32, Vec<u16>), usize> = BTreeMap::new();
    for row in rows {
        let key = (
            row.model_id,
            row.single.as_ref().unwrap_or(&row.name).units().to_vec(),
        );
        if let Some(merged) = at.get(&key).and_then(|&i| out.get_mut(i)) {
            merged.quantity = merged.quantity.saturating_add(row.quantity);
        } else {
            at.insert(key, out.len());
            out.push(row);
        }
    }
    for row in &mut out {
        if let Some(single) = row.single.clone() {
            row.name = single;
            row.count = (row.quantity > 1).then_some(row.quantity);
        }
    }
    out
}

/// One account's snapshot.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AccountInventory {
    /// The storage panes and material storage.
    pub chest: Vec<SavedItem>,
    /// Each character's items, by name (UTF-16).
    pub characters: BTreeMap<Vec<u16>, Vec<SavedItem>>,
    /// The storage's gold (`Account::chest_gold`), `None` until known.
    pub chest_gold: Option<u32>,
    /// Each known character's gold (`Character::gold`), by name.
    pub gold: BTreeMap<Vec<u16>, u32>,
}

impl std::fmt::Debug for AccountInventory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountInventory")
            .field("chest", &self.chest.len())
            .field("characters", &self.characters.len())
            .finish_non_exhaustive()
    }
}

/// Why a file was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// The first line is not [`HEADER`].
    #[error("not an Eden account inventory file (or another version)")]
    Header,
}

/// An optional hex word ([`NO_DESC`] or absent: none).
fn hex_word(word: Option<&str>) -> Vec<u16> {
    word.filter(|w| *w != NO_DESC)
        .and_then(|w| hex_units::decode(w, MAX_NAME_UNITS))
        .unwrap_or_default()
}

/// `name` (a literal) as coded text.
fn literal(name: &[u16]) -> Option<WireText> {
    let mut units = crate::qol::lines::literal_body(&String::from_utf16_lossy(name))?;
    units.push(TERM_FINAL);
    valid(&units).then(|| WireText::from_wire(units))
}

impl AccountInventory {
    /// `character`'s items and the account's storage replaced by
    /// `captured` (a slot no longer filled is gone: `ClearMissingItem`).
    pub fn update(&mut self, character: &[u16], captured: Captured) {
        if !self.characters.contains_key(character) && self.characters.len() >= MAX_CHARACTERS {
            return;
        }
        self.chest = captured.chest;
        self.characters
            .insert(character.to_vec(), captured.character);
    }

    /// The gold update: `character`'s gold, and the storage's when `storage`
    /// is known (Eden: in an outpost, as the storage panes). A character
    /// past [`MAX_CHARACTERS`] is not added.
    pub fn set_gold(&mut self, character: &[u16], gold: u32, storage: Option<u32>) {
        if self.characters.contains_key(character) || self.characters.len() < MAX_CHARACTERS {
            self.characters.entry(character.to_vec()).or_default();
            self.gold.insert(character.to_vec(), gold);
        }
        if storage.is_some() {
            self.chest_gold = storage;
        }
    }

    /// `since`'s records laid over these: its characters and gold, and its
    /// storage when it knows any.
    pub fn overlay(&mut self, since: Self) {
        for (name, items) in since.characters {
            if self.characters.contains_key(&name) || self.characters.len() < MAX_CHARACTERS {
                if let Some(&gold) = since.gold.get(&name) {
                    self.gold.insert(name.clone(), gold);
                }
                self.characters.insert(name, items);
            }
        }
        if !since.chest.is_empty() {
            self.chest = since.chest;
        }
        self.chest_gold = since.chest_gold.or(self.chest_gold);
    }

    /// The file's text.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut out = format!("{HEADER}\n{CHEST_LINE}\n");
        if let Some(g) = self.chest_gold {
            let _ = writeln!(out, "{GOLD_TAG} {g}");
        }
        let item = |out: &mut String, i: &SavedItem| {
            // Hero, icon inputs and description after the name (a reader of the
            // five words skips them).
            let word = |units: &[u16]| {
                if units.is_empty() {
                    NO_DESC.to_owned()
                } else {
                    hex_units::encode(units)
                }
            };
            let (desc, single) = (word(&i.desc), word(&i.single));
            // The model id and the single name after the description.
            let _ = writeln!(
                out,
                "{ITEM_TAG} {} {} {} {} {} {} {} {} {} {desc} {} {single}",
                i.bag,
                i.slot,
                i.model,
                i.quantity,
                hex_units::encode(&i.name),
                i.hero,
                i.color,
                i.flags,
                i.material,
                i.model_id,
            );
        };
        for i in &self.chest {
            item(&mut out, i);
        }
        for (name, items) in &self.characters {
            let _ = writeln!(out, "{CHARACTER_TAG} {}", hex_units::encode(name));
            if let Some(g) = self.gold.get(name) {
                let _ = writeln!(out, "{GOLD_TAG} {g}");
            }
            for i in items {
                item(&mut out, i);
            }
        }
        out
    }

    /// A file's text back (module docs: the bounds).
    ///
    /// # Errors
    ///
    /// [`DecodeError::Header`] when the first line is not [`HEADER`].
    pub fn decode(text: &str) -> Result<Self, DecodeError> {
        let mut lines = text.lines();
        if lines.next().map(str::trim_end) != Some(HEADER) {
            return Err(DecodeError::Header);
        }
        let mut out = Self::default();
        let mut section: Option<Option<Vec<u16>>> = None;
        let mut count = 0usize;
        for line in lines {
            let mut words = line.split_ascii_whitespace();
            match words.next() {
                Some(CHEST_LINE) => section = Some(None),
                Some(CHARACTER_TAG) => {
                    section = words
                        .next()
                        .and_then(|w| hex_units::decode(w, MAX_NAME_UNITS))
                        .filter(|n| !n.is_empty())
                        .and_then(|n| {
                            (out.characters.contains_key(&n)
                                || out.characters.len() < MAX_CHARACTERS)
                                .then(|| {
                                    out.characters.entry(n.clone()).or_default();
                                    Some(n)
                                })
                        });
                }
                Some(ITEM_TAG) if count < MAX_ITEMS => {
                    let Some(at) = section.as_ref() else {
                        continue;
                    };
                    let mut num = || words.next().and_then(|w| w.parse::<u32>().ok());
                    let (Some(bag), Some(slot), Some(model), Some(quantity)) =
                        (num(), num(), num(), num())
                    else {
                        continue;
                    };
                    let (Ok(bag), Ok(slot), Ok(quantity)) = (
                        u8::try_from(bag),
                        u8::try_from(slot),
                        u16::try_from(quantity),
                    ) else {
                        continue;
                    };
                    let Some(name) = words
                        .next()
                        .and_then(|w| hex_units::decode(w, MAX_NAME_UNITS))
                    else {
                        continue;
                    };
                    // The optional words (absent in an older file: the
                    // defaults).
                    let mut word = || words.next().and_then(|w| w.parse::<u32>().ok());
                    let hero = word().and_then(|v| u16::try_from(v).ok()).unwrap_or(0);
                    let color = word().and_then(|v| u16::try_from(v).ok()).unwrap_or(0);
                    let flags = word().unwrap_or(0);
                    let material = word().and_then(|v| u8::try_from(v).ok()).unwrap_or(0);
                    let desc = hex_word(words.next());
                    // The model id and the single name (absent: 0, none).
                    let model_id = words
                        .next()
                        .and_then(|w| w.parse::<u32>().ok())
                        .unwrap_or(0);
                    let single = hex_word(words.next());
                    let item = SavedItem {
                        bag,
                        slot,
                        model,
                        quantity,
                        name,
                        hero,
                        color,
                        flags,
                        material,
                        desc,
                        model_id,
                        single,
                    };
                    match at {
                        None => out.chest.push(item),
                        Some(n) => out.characters.entry(n.clone()).or_default().push(item),
                    }
                    count = count.saturating_add(1);
                }
                Some(GOLD_TAG) => {
                    let (Some(at), Some(g)) = (
                        section.as_ref(),
                        words.next().and_then(|w| w.parse::<u32>().ok()),
                    ) else {
                        continue;
                    };
                    match at {
                        None => out.chest_gold = Some(g),
                        Some(n) => {
                            out.gold.insert(n.clone(), g);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// The window's rows: the storage's items, then each character's by
    /// name (its own, then each hero's), in bag and slot order; an item
    /// whose name does not validate is left out.
    #[must_use]
    pub fn rows(&self) -> Vec<InvRow> {
        self.rows_filtered(RowFilter::default())
    }

    /// [`Self::rows`] without the items `filter` hides
    /// (`AccountInventoryWindow` 908–911).
    #[must_use]
    pub fn rows_filtered(&self, filter: RowFilter) -> Vec<InvRow> {
        let items = |list: &[SavedItem], own: Option<&WireText>, out: &mut Vec<InvRow>| {
            let mut sorted: Vec<&SavedItem> = list.iter().collect();
            sorted.sort_by_key(|i| (i.hero, i.bag, i.slot));
            out.extend(
                sorted
                    .into_iter()
                    .filter(|i| valid(&i.name) && !filter.hides_item(i))
                    .map(|i| InvRow {
                        location: match (i.hero, own) {
                            (0, Some(n)) => Location::Character(n.clone()),
                            (0, None) => Location::Chest,
                            (h, _) => Location::Hero(h),
                        },
                        name: WireText::from_wire(i.name.clone()),
                        desc: valid(&i.desc).then(|| WireText::from_wire(i.desc.clone())),
                        icon: (i.model, i.color, i.flags, i.material),
                        model_id: i.model_id,
                        quantity: u32::from(i.quantity),
                        count: None,
                        foreign: false,
                        single: valid(&i.single).then(|| WireText::from_wire(i.single.clone())),
                        place: bag_location(own.is_none(), i.bag, i.hero),
                    }),
            );
        };
        let mut out = Vec::new();
        items(&self.chest, None, &mut out);
        for (name, list) in &self.characters {
            if let Some(n) = literal(name) {
                items(list, Some(&n), &mut out);
            }
        }
        out
    }

    /// The window's rows: this account's ([`Self::rows_filtered`]),
    /// then each of `others`' unless `hide_other_accounts`, merged when
    /// `merge_stacks` (across the accounts, as GWToolbox's).
    #[must_use]
    pub fn window_rows(&self, others: &[Self], filter: RowFilter) -> Vec<InvRow> {
        let mut rows = self.rows_filtered(filter);
        if !filter.hide_other_accounts {
            for other in others {
                rows.extend(
                    other
                        .rows_filtered(filter)
                        .into_iter()
                        .map(|r| InvRow { foreign: true, ..r }),
                );
            }
        }
        if filter.merge_stacks {
            rows = merge_stacks(rows);
        }
        rows
    }
}
