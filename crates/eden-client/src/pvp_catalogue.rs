//! The `PvP` equipment catalogue and the filter the `PvP` equipment window
//! lists it with.
//!
//! **Read at run time from the game executable beside the archive, never shipped**:
//! the two arrays are located by their accessors' assertions (`index <
//! ITEM_PVP_ITEM_COUNT`, `unlockIndex < ITEM_PVP_UNLOCK_COUNT`, file
//! `ConstItemPvp.cpp`) through
//! `eden_exedata::idiom::find_by_assertion`, with their one relocation per
//! record (the mod code-stream pointer) allowed. The
//! pointer is followed, and each record's code stream is kept
//! ([`PvpCatalogue::item_codes`], [`PvpCatalogue::unlock_codes`]): the name
//! composer and the stat lines are built from it.
//!
//! | Here | Client |
//! |---|---|
//! | [`PvpItemDef`] | The item record: 36 B, model `+0`, name `+4`, item type `+8`, material `+0xc`, profession `+0x10`, chapter `+0x14`, flags `+0x18` |
//! | [`PvpUnlockDef`] | The unlock record: 40 B, model `+0`, name `+4`, type `+8`, chapter `+0xc`, family `+0x10`, flags `+0x14`, profession `+0x18` |
//! | [`PvpCatalogue::base_items`] / [`PvpCatalogue::unlocks`] | The base-item and upgrade lists |
//! | [`test_equip_slot`] | Whether a type belongs on a tab |
//! | [`equip_slot`] | The equip slot by item type |
//! | [`TAB_TO_SLOT`] | The slot each tab creates into |
//! | [`accepts_upgrade`] | The upgrades a base item's type takes |
//!
//! An item's name is composed from its name id, type, flags less bit 0 and code
//! stream (count `+0x1c`, pointer `+0x20`). An unlock's is composed as item
//! type 8 with the family mask `+0x10` less bit 0, its count `+0x20` and codes
//! `+0x24`. Its hide flag is `+0x14`.
//!
//! Binary parsing: the minimum valid input is a PE whose two accessors
//! locate; the tables are borrowed from the image and copied into
//! `343 + 390` small records (under 40 KiB); a missing or wrongly shaped
//! table is an [`PvpCatalogueError`], never a panic.

use std::path::Path;

use eden_exedata::idiom::FindOptions;

use crate::ui_art::{ITEM_DYE_MODE, ItemDye};

/// The item records.
pub const ITEM_COUNT: usize = 343;
/// The unlock records.
pub const UNLOCK_COUNT: usize = 390;
/// The item record's size.
pub const ITEM_STRIDE: usize = 36;
/// The unlock record's size.
pub const UNLOCK_STRIDE: usize = 40;
/// `0xb`: no profession restriction (and the "neither" agent).
pub const ANY_PROFESSION: u32 = 0xb;
/// The equip slot "none" (9).
pub const NO_SLOT: u32 = 9;
/// The item type's unset sentinel (`0x2e`): every upgrade fits.
pub const TYPE_UNSET: u32 = 0x2e;
/// A def's flag bit 0: the row is hidden.
const HIDDEN: u32 = 1;
/// The longest code stream kept (OURS: the tables' are a handful of words).
pub const MAX_CODES: u32 = 64;
/// The item def's code count and stream pointer.
const ITEM_CODE_COUNT: usize = 0x1c;
const ITEM_CODE_STREAM: usize = 0x20;
/// The unlock def's, likewise.
const UNLOCK_CODE_COUNT: usize = 0x20;
const UNLOCK_CODE_STREAM: usize = 0x24;

/// The tabs (PvP item categories 0–7).
pub const TABS: usize = 8;
/// The equip slot each tab creates into (tabs 0 and 1 share slot 0).
pub const TAB_TO_SLOT: [u32; TABS] = [0, 0, 1, 4, 2, 6, 3, 5];

/// The three upgrade lists' family masks, in list order.
pub const UNLOCK_FAMILIES: [u32; 3] = [0x0001_0000, 0x0010_0000, 0x0400_0000];

/// The equip slot by item type.
const EQUIP_SLOT_BY_TYPE: [u8; 46] = [
    2, 0, 0, 9, 5, 0, 0, 2, 9, 9, 9, 9, 1, 6, 9, 0, 4, 9, 9, 3, 9, 9, 0, 9, 1, 2, 0, 0, 0, 9, 9, 9,
    0, 9, 9, 0, 0, 9, 9, 9, 9, 9, 0, 9, 7, 8,
];

/// The equip slot of `item_type`: [`NO_SLOT`] past the table.
#[must_use]
pub fn equip_slot(item_type: u32) -> u32 {
    usize::try_from(item_type)
        .ok()
        .and_then(|t| EQUIP_SLOT_BY_TYPE.get(t))
        .map_or(NO_SLOT, |&s| u32::from(s))
}

/// Whether a base item of `item_type` belongs on `tab`.
#[must_use]
pub fn test_equip_slot(tab: usize, item_type: u32) -> bool {
    let bit = |base: u32, mask: u32| {
        item_type
            .checked_sub(base)
            .filter(|&d| d < 32)
            .is_some_and(|d| mask >> d & 1 != 0)
    };
    match tab {
        0 => bit(5, 0x4820_0401),
        1 => matches!(item_type, 2 | 0x16 | 0x1b | 0x1c | 0x24),
        2 => bit(0xc, 0x0800_1001),
        3 => item_type == 0x10,
        4 => item_type == 7,
        5 => item_type == 0xd,
        6 => item_type == 0x13,
        7 => item_type == 4,
        _ => false,
    }
}

/// The string an upgrade list's header shows ("Staff Heads", "Inscriptions"…)
/// for a base item of `base_type`, `mask` one of [`UNLOCK_FAMILIES`]; `None`
/// for no string (the header hides).
#[must_use]
pub fn unlock_description(base_type: u32, mask: u32) -> Option<u32> {
    const FIRST: u32 = UNLOCK_FAMILIES[0];
    const SECOND: u32 = UNLOCK_FAMILIES[1];
    if mask & UNLOCK_FAMILIES[2] != 0 {
        return Some(0x9be2);
    }
    let pair = |a: u32, b: u32| {
        if mask & FIRST != 0 {
            Some(a)
        } else if mask & SECOND != 0 {
            Some(b)
        } else {
            None
        }
    };
    match base_type {
        0 | 4 | 7 | 0xd | 0x10 | 0x13 => Some(if mask & FIRST != 0 { 0xd1d5 } else { 0x21b5 }),
        2 => pair(0x21b0, 0x21bc),
        5 => pair(0x21b1, 0x21bd),
        0xf => pair(0x21b2, 0x21be),
        0x1a => pair(0x21b3, 0x21bf),
        0x1b => pair(0x21b4, 0x21c0),
        0x20 => pair(0x54be, 0x54c1),
        0x23 => pair(0x9a6f, 0x9a73),
        0x24 => pair(0x9a70, 0x9a74),
        0xc => (mask & SECOND != 0).then_some(0x9aeb),
        0x16 => (mask & SECOND != 0).then_some(0x9aec),
        0x18 => (mask & SECOND != 0).then_some(0x9aed),
        _ => None,
    }
}

/// Whether an upgrade of `upgrade_type` fits a base item of `base_type`
/// ([`TYPE_UNSET`]: anything). Each arm's set is tried first, then every arm
/// falls through to `upgrade_type == base_type` (the staff heads and wrappings
/// are `0x1a`, the staff's own type; the arms alone listed none).
#[must_use]
pub fn accepts_upgrade(base_type: u32, upgrade_type: u32) -> bool {
    let set = match base_type {
        2 | 5 | 15 | 27 | 32 | 35 | 36 => matches!(upgrade_type, 0x25 | 0x26 | 0x28),
        4 | 7 | 13 | 16 | 19 => upgrade_type == 0,
        12 | 24 | 39 => matches!(upgrade_type, 0x27 | 0x28),
        22 | 26 => matches!(upgrade_type, 0x25 | 0x28 | 0x29),
        TYPE_UNSET => true,
        _ => false,
    };
    set || upgrade_type == base_type
}

/// One `PvP` base item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PvpItemDef {
    /// `+0x00`: the model file id (the row's icon; 0 = not listed).
    pub model_file: u32,
    /// `+0x04`: the base name's string id.
    pub name_id: u32,
    /// `+0x08`: the item type.
    pub item_type: u32,
    /// `+0x0c`: the icon composite's material.
    pub material: u32,
    /// `+0x10`: the profession restriction ([`ANY_PROFESSION`]).
    pub profession: u32,
    /// `+0x14`: the chapter.
    pub chapter: u32,
    /// `+0x18`: flags / dye word (bit 0 hides the row).
    pub flags: u32,
}

/// One upgrade unlock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PvpUnlockDef {
    /// `+0x00`: the model file id (0 = not listed).
    pub model_file: u32,
    /// `+0x04`: the base name's string id.
    pub name_id: u32,
    /// `+0x08`: the upgrade's item type.
    pub item_type: u32,
    /// `+0x0c`: the chapter.
    pub chapter: u32,
    /// `+0x10`: the upgrade family mask ([`UNLOCK_FAMILIES`]).
    pub family: u32,
    /// `+0x14`: flags (bit 0 hides).
    pub flags: u32,
    /// `+0x18`: the profession restriction.
    pub profession: u32,
}

/// Why the catalogue would not read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PvpCatalogueError {
    /// The game executable would not read or parse.
    #[error("Gw.exe: {0}")]
    Exe(String),
    /// A table was not found by its assertion, or is not shaped like it.
    #[error("Gw.exe: the ConstItemPvp {0} table not found by its assertion, or misshapen")]
    Shape(&'static str),
}

/// The account and character state the lists filter by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PvpFilter {
    /// The chapter mask pvp (`StoC 380`'s second value).
    pub chapter_mask: u32,
    /// The agent's profession (`0xb` when neither the player nor a hero).
    pub profession: u32,
}

impl PvpFilter {
    fn admits(self, model: u32, flags: u32, chapter: u32, profession: u32) -> bool {
        model != 0
            && flags & HIDDEN == 0
            && 1u32.checked_shl(chapter).unwrap_or(0) & self.chapter_mask != 0
            && (profession == ANY_PROFESSION || profession == self.profession)
    }
}

/// Both tables.
#[derive(Clone, Debug, Default)]
pub struct PvpCatalogue {
    items: Vec<PvpItemDef>,
    unlocks: Vec<PvpUnlockDef>,
    /// Per item, its code stream (empty when not read).
    item_codes: Vec<Vec<u32>>,
    /// Per unlock, its code stream.
    unlock_codes: Vec<Vec<u32>>,
}

/// Each `stride`-byte record's code stream: `count` at `count_at`, the
/// stream's address at `stream_at`, read through `read` (`va`, bytes);
/// a count past [`MAX_CODES`] or an unreadable stream is empty.
fn code_streams(
    table: &[u8],
    stride: usize,
    (count_at, stream_at): (usize, usize),
    read: &dyn Fn(u64, u32) -> Option<Vec<u8>>,
) -> Vec<Vec<u32>> {
    table
        .chunks_exact(stride)
        .map(|r| {
            let count = word(r, count_at);
            let va = word(r, stream_at);
            if count == 0 || count > MAX_CODES || va == 0 {
                return Vec::new();
            }
            read(u64::from(va), count.saturating_mul(4)).map_or_else(Vec::new, |bytes| {
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    .collect()
            })
        })
        .collect()
}

/// An item the composer can name: `name_id` as its coded base name.
fn composable(name_id: u32, item_type: u8, flags: u32, codes: Vec<u32>) -> crate::inventory::Item {
    use crate::inventory::{HighDetail, Item, ItemData, NO_PROFESSION};
    let mut units = eden_text::encode_u32(name_id);
    units.push(eden_text::TERM_FINAL);
    Item {
        data: ItemData {
            item_type,
            flags,
            ..ItemData::default()
        },
        quantity: 1,
        formula: 0,
        salvageable: 0,
        high: Some(HighDetail {
            name: Some(crate::ui_strings::WireText::from_wire(units)),
            codes,
            ..HighDetail::default()
        }),
        at: None,
        profession: NO_PROFESSION,
        customized: false,
    }
}

/// The `u32` at `at` in `row`.
fn word(row: &[u8], at: usize) -> u32 {
    row.get(at..)
        .and_then(|r| r.first_chunk::<4>())
        .map_or(0, |b| u32::from_le_bytes(*b))
}

impl PvpCatalogue {
    /// Reads both tables out of `game_exe`.
    ///
    /// # Errors
    ///
    /// [`PvpCatalogueError`] when the exe will not parse or a table is not
    /// found, or is not `count × stride` as expected.
    pub fn open(game_exe: &Path) -> Result<Self, PvpCatalogueError> {
        let program = eden_exedata::program::open(game_exe)
            .map_err(|e| PvpCatalogueError::Exe(e.to_string()))?;
        // One relocation per record: the code-stream pointer, not followed.
        let options = FindOptions {
            allow_relocations: true,
        };
        let items = program
            .find_by_assertion("ConstItemPvp.cpp", "index < ITEM_PVP_ITEM_COUNT", options)
            .map_err(|_| PvpCatalogueError::Shape("item"))?;
        let unlocks = program
            .find_by_assertion(
                "ConstItemPvp.cpp",
                "unlockIndex < ITEM_PVP_UNLOCK_COUNT",
                options,
            )
            .map_err(|_| PvpCatalogueError::Shape("unlock"))?;
        let image = program.image();
        let read = |va: u64, len: u32| image.read_va(va, len).ok().map(<[u8]>::to_vec);
        Ok(Self::from_bytes(items.bytes, unlocks.bytes)?.with_codes(
            code_streams(
                items.bytes,
                ITEM_STRIDE,
                (ITEM_CODE_COUNT, ITEM_CODE_STREAM),
                &read,
            ),
            code_streams(
                unlocks.bytes,
                UNLOCK_STRIDE,
                (UNLOCK_CODE_COUNT, UNLOCK_CODE_STREAM),
                &read,
            ),
        ))
    }

    /// The code streams, per item and per unlock ([`Self::open`]'s).
    #[must_use]
    pub fn with_codes(mut self, items: Vec<Vec<u32>>, unlocks: Vec<Vec<u32>>) -> Self {
        self.item_codes = items;
        self.unlock_codes = unlocks;
        self
    }

    /// Item `index`'s code stream (empty when not read).
    #[must_use]
    pub fn item_codes(&self, index: u32) -> &[u32] {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.item_codes.get(i))
            .map_or(&[], Vec::as_slice)
    }

    /// Unlock `index`'s code stream.
    #[must_use]
    pub fn unlock_codes(&self, index: u32) -> &[u32] {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.unlock_codes.get(i))
            .map_or(&[], Vec::as_slice)
    }

    /// Item `index` as the composer reads it: the base name `+4`, type `+8`,
    /// item flags `+0x18 & ~1`, the code stream; for
    /// [`crate::inventory::naming::coded_name_with`] and `coded_description`.
    #[must_use]
    pub fn item_entry(&self, index: u32) -> Option<crate::inventory::Item> {
        let d = self.item(index)?;
        Some(composable(
            d.name_id,
            u8::try_from(d.item_type).ok()?,
            d.flags & !HIDDEN,
            self.item_codes(index).to_vec(),
        ))
    }

    /// Unlock `index` as the composer reads it: the base name `+4`, type 8,
    /// item flags `+0x10 & ~1`, the code stream.
    #[must_use]
    pub fn unlock_entry(&self, index: u32) -> Option<crate::inventory::Item> {
        let d = self.unlock(index)?;
        Some(composable(
            d.name_id,
            crate::inventory::naming::TYPE_UPGRADE,
            d.family & !HIDDEN,
            self.unlock_codes(index).to_vec(),
        ))
    }

    /// Item `index`'s icon in the dye `color` (the client reads the colour as a
    /// dye whatever the flags say); `None` without a model.
    #[must_use]
    pub fn item_icon(&self, index: u32, color: u16) -> Option<(u32, ItemDye)> {
        let d = self.item(index).filter(|d| d.model_file != 0)?;
        let dye = ItemDye {
            flags: d.flags | ITEM_DYE_MODE,
            color,
            material: u8::try_from(d.material).unwrap_or(0),
        };
        Some((d.model_file, dye))
    }

    /// Unlock `index`'s icon (undyed); `None` without a model.
    #[must_use]
    pub fn unlock_icon(&self, index: u32) -> Option<(u32, ItemDye)> {
        let d = self.unlock(index).filter(|d| d.model_file != 0)?;
        let dye = ItemDye {
            flags: d.family | ITEM_DYE_MODE,
            color: 0,
            material: 0,
        };
        Some((d.model_file, dye))
    }

    /// The two tables' bytes.
    ///
    /// # Errors
    ///
    /// [`PvpCatalogueError::Shape`] unless they are whole records of the
    /// documented sizes and counts.
    pub fn from_bytes(items: &[u8], unlocks: &[u8]) -> Result<Self, PvpCatalogueError> {
        if items.len() != ITEM_COUNT * ITEM_STRIDE {
            return Err(PvpCatalogueError::Shape("item"));
        }
        if unlocks.len() != UNLOCK_COUNT * UNLOCK_STRIDE {
            return Err(PvpCatalogueError::Shape("unlock"));
        }
        let items = items
            .as_chunks::<ITEM_STRIDE>()
            .0
            .iter()
            .map(|r| PvpItemDef {
                model_file: word(r, 0),
                name_id: word(r, 4),
                item_type: word(r, 8),
                material: word(r, 0xc),
                profession: word(r, 0x10),
                chapter: word(r, 0x14),
                flags: word(r, 0x18),
            })
            .collect();
        let unlocks = unlocks
            .as_chunks::<UNLOCK_STRIDE>()
            .0
            .iter()
            .map(|r| PvpUnlockDef {
                model_file: word(r, 0),
                name_id: word(r, 4),
                item_type: word(r, 8),
                chapter: word(r, 0xc),
                family: word(r, 0x10),
                flags: word(r, 0x14),
                profession: word(r, 0x18),
            })
            .collect();
        Ok(Self {
            items,
            unlocks,
            item_codes: Vec::new(),
            unlock_codes: Vec::new(),
        })
    }

    /// Item `index`.
    #[must_use]
    pub fn item(&self, index: u32) -> Option<&PvpItemDef> {
        self.items.get(usize::try_from(index).ok()?)
    }

    /// Unlock `index`.
    #[must_use]
    pub fn unlock(&self, index: u32) -> Option<&PvpUnlockDef> {
        self.unlocks.get(usize::try_from(index).ok()?)
    }

    /// The base-item list of `tab` (kind 0): indices `1..` that pass the
    /// filter, sit in the tab's equip slot and pass [`test_equip_slot`]. Index 0
    /// (the "(none)" row) is the caller's.
    #[must_use]
    pub fn base_items(&self, tab: usize, filter: &PvpFilter) -> Vec<u32> {
        let slot = TAB_TO_SLOT.get(tab).copied().unwrap_or(NO_SLOT);
        (1..self.items.len())
            .filter_map(|i| {
                let d = self.items.get(i)?;
                (filter.admits(d.model_file, d.flags, d.chapter, d.profession)
                    && equip_slot(d.item_type) == slot
                    && test_equip_slot(tab, d.item_type))
                .then(|| u32::try_from(i).ok())
                .flatten()
            })
            .collect()
    }

    /// An upgrade list (kind 1) of `family` for a base item of `base_type`
    /// ([`TYPE_UNSET`] while none is selected).
    #[must_use]
    pub fn unlocks(&self, family: u32, base_type: u32, filter: &PvpFilter) -> Vec<u32> {
        (1..self.unlocks.len())
            .filter_map(|i| {
                let d = self.unlocks.get(i)?;
                (filter.admits(d.model_file, d.flags, d.chapter, d.profession)
                    && family & d.family != 0
                    && accepts_upgrade(base_type, d.item_type))
                .then(|| u32::try_from(i).ok())
                .flatten()
            })
            .collect()
    }
}

/// The account's unlock bits: `25` sets an index at once, `26` stages it until
/// `27` commits the staged set, `17` clears one. An item is locked while its
/// bit is not set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnlockBits {
    committed: Vec<u32>,
    staged: Vec<u32>,
}

impl UnlockBits {
    fn set(words: &mut Vec<u32>, index: u16, on: bool) {
        let w = usize::from(index >> 5);
        if words.len() <= w {
            if !on {
                return;
            }
            words.resize(w + 1, 0);
        }
        if let Some(word) = words.get_mut(w) {
            let bit = 1u32 << (index & 31);
            if on {
                *word |= bit;
            } else {
                *word &= !bit;
            }
        }
    }

    /// `25 UnlockedItem`.
    pub fn unlock(&mut self, index: u16) {
        Self::set(&mut self.committed, index, true);
    }

    /// `26 UnlockedItemInit`.
    pub fn stage(&mut self, index: u16) {
        Self::set(&mut self.staged, index, true);
    }

    /// `27 UnlockedItemInitFinalize`.
    pub fn commit(&mut self) {
        self.committed = std::mem::take(&mut self.staged);
    }

    /// `17 LockedItem`.
    pub fn lock(&mut self, index: u16) {
        Self::set(&mut self.committed, index, false);
    }

    /// Whether item `index` is locked.
    #[must_use]
    pub fn locked(&self, index: u32) -> bool {
        let w = usize::try_from(index >> 5).unwrap_or(usize::MAX);
        self.committed
            .get(w)
            .is_none_or(|word| word >> (index & 31) & 1 == 0)
    }
}

#[cfg(test)]
pub(crate) mod tests;
