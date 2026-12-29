//! The crafter page's rules:
//! the formula table, the material counts, what
//! a recipe can be made of, and the craft order.
//!
//! | Here | Client |
//! |---|---|
//! | [`FormulaTable`], [`load_formulas`] | 24-byte rows, the formula bounded by the table |
//! | [`element`] | the item's value for code `0x250`, else `0x29` |
//! | [`ElementCache`] | the material cache: reset, count, enumerate |
//! | [`max_affordable`] | the affordable maximum and its caps |
//! | [`craft_order`] | the Craft click |
//! | [`super::VendorSession::craft`] | the same, the page's pending bit |
//!
//! The cache's stacks are in bag order (the basic bags, each by slot;
//! assumed: the client uses the same order).
//!
//! Binary parsing ([`FormulaTable::from_image`]): the minimum valid input is
//! a PE whose formula accessor locates a table of 24-byte rows; each row's
//! materials pointer is read from the image (at most [`MAX_MATERIALS`] × 16
//! bytes). A row whose materials do not read is an error, never a panic. Rows:
//! at most `ITEM_FORMULAS`.

use std::path::Path;
use std::sync::OnceLock;

use eden_exedata::idiom::{self, FindOptions};
use eden_exedata::pe::PeImage;

use super::trader::{PRICE_CHECK_ITEMS, find_rval2};
use super::{BUY_MAX_SINGLE, BUY_MAX_STACKED, FLAG_BUY_250, TransactCommand};
use crate::inventory::{BASIC_BAG_SLOTS, BagSlot, InventoryStore, Item};

/// The file suffix the formula table is searched by …
const FORMULA_FILE: &str = "ConstItem.cpp";
/// … and the expression.
const FORMULA_ASSERT: &str = "formula < ITEM_FORMULAS";
/// A formula row's length.
pub const FORMULA_ROW_LEN: usize = 0x18;
/// A material entry's length (`{element, count, f32, f32}`).
const MATERIAL_LEN: usize = 0x10;
/// The most materials a row has (the window's four cells).
pub const MAX_MATERIALS: usize = 4;

/// The row's fields.
mod row {
    /// Gold per unit.
    pub(super) const GOLD: usize = 4;
    /// Character stat [`super::CRAFT_STAT`] per unit.
    pub(super) const STAT: usize = 8;
    /// The material count.
    pub(super) const MATERIAL_COUNT: usize = 0xc;
    /// The materials' address.
    pub(super) const MATERIALS: usize = 0x10;
    /// The repeat count.
    pub(super) const REPEAT: usize = 0x14;
}

/// The crafter page's transaction id.
pub const SERVICE: u8 = 3;
/// The item type of a crafting material (the cache keeps only it).
pub const MATERIAL_TYPE: u8 = 0xb;
/// The element's item-value code …
const ELEMENT_OPCODE: u32 = 0x250;
/// … and its default.
pub const ELEMENT_NONE: u32 = 0x29;
/// Item element values (`0..=0x29`).
pub const ELEMENTS: usize = 0x2a;
/// Character stat 13, the second cost (assumed skill points, label `0x304`).
pub const CRAFT_STAT: usize = 0xd;
/// `ItemData.flags & 2`: one at a time.
pub const FLAG_CRAFT_ONE: u32 = 2;
/// The Craft click: the give list holds at most this many stacks.
pub const MAX_GIVE_STACKS: usize = PRICE_CHECK_ITEMS;
/// … else the error box says so (string `0x3d0`).
pub const TOO_MANY_STACKS_TEXT: u32 = 0x3d0;
/// The page's error box.
pub const ERROR_CHILD: u32 = 7;
/// The success sound.
pub const SOUND_SUCCESS: u32 = 144_760;
/// The quantity given per stack when the order names none.
pub const GIVE_QTY: u8 = 1;

/// One material of a recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Material {
    /// The item element.
    pub element: u32,
    /// Per unit, before the item's multiplier.
    pub count: u32,
}

/// One row of the formula table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormulaDef {
    /// Gold per unit.
    pub gold: u32,
    /// [`CRAFT_STAT`] per unit.
    pub stat: u32,
    /// The materials.
    pub materials: Vec<Material>,
    /// Read from the row; not used.
    pub repeat: u32,
}

/// The build's formula table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormulaTable {
    defs: Vec<FormulaDef>,
}

/// Why [`FormulaTable::from_image`] read nothing. A kind, safe to log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FormulaError {
    /// The exe would not read.
    #[error("Gw.exe will not read")]
    Read,
    /// It is not a PE image.
    #[error("Gw.exe is not a PE")]
    NotPe,
    /// The accessor is missing or ambiguous.
    #[error("the formula table is not located")]
    NotLocated,
    /// A row is not the documented shape.
    #[error("formula {0} is not the documented shape")]
    Shape(usize),
}

/// The `u32` at `at` in `bytes`.
fn word(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..)
        .and_then(|r| r.first_chunk::<4>())
        .map_or(0, |b| u32::from_le_bytes(*b))
}

impl FormulaTable {
    /// The table out of `image` (module docs).
    ///
    /// # Errors
    ///
    /// [`FormulaError::NotLocated`] / [`FormulaError::Shape`].
    pub fn from_image(image: &PeImage<'_>) -> Result<Self, FormulaError> {
        let found = idiom::find_by_assertion(image, FORMULA_FILE, FORMULA_ASSERT, FORMULA_FIND);
        Self::from_found(image, found)
    }

    /// The table out of `found`, its locate in `image`.
    fn from_found(
        image: &PeImage<'_>,
        found: Result<idiom::ConstTable<'_>, idiom::IdiomError>,
    ) -> Result<Self, FormulaError> {
        let table = found.map_err(|_| FormulaError::NotLocated)?;
        if usize::try_from(table.stride).ok() != Some(FORMULA_ROW_LEN) {
            return Err(FormulaError::NotLocated);
        }
        let (rows, rest) = table.bytes.as_chunks::<FORMULA_ROW_LEN>();
        if !rest.is_empty() {
            return Err(FormulaError::NotLocated);
        }
        let defs = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let n = usize::try_from(word(r, row::MATERIAL_COUNT))
                    .ok()
                    .filter(|&n| n <= MAX_MATERIALS)
                    .ok_or(FormulaError::Shape(i))?;
                let materials = if n == 0 {
                    Vec::new()
                } else {
                    let len = u32::try_from(n.saturating_mul(MATERIAL_LEN))
                        .map_err(|_| FormulaError::Shape(i))?;
                    let bytes = image
                        .read_va(u64::from(word(r, row::MATERIALS)), len)
                        .map_err(|_| FormulaError::Shape(i))?;
                    bytes
                        .as_chunks::<MATERIAL_LEN>()
                        .0
                        .iter()
                        .map(|m| Material {
                            element: word(m, 0),
                            count: word(m, 4),
                        })
                        .collect()
                };
                Ok(FormulaDef {
                    gold: word(r, row::GOLD),
                    stat: word(r, row::STAT),
                    materials,
                    repeat: word(r, row::REPEAT),
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { defs })
    }

    /// `formula`'s row (the client's index, not the wire's `+ 1`).
    #[must_use]
    pub fn get(&self, formula: u32) -> Option<&FormulaDef> {
        self.defs.get(usize::try_from(formula).ok()?)
    }

    /// How many rows (`ITEM_FORMULAS`).
    #[must_use]
    pub const fn len(&self) -> usize {
        self.defs.len()
    }

    /// No rows.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }
}

static FORMULAS: OnceLock<FormulaTable> = OnceLock::new();

/// One relocation per row (the materials pointer), followed by the read.
const FORMULA_FIND: FindOptions = FindOptions {
    allow_relocations: true,
};

/// Reads the build's formula table from `game_exe` on the first call; later
/// calls keep what the first read. One process reads one exe.
///
/// # Errors
///
/// [`FormulaError`]; [`formula_def`] then answers `None`.
pub fn load_formulas(game_exe: &Path) -> Result<(), FormulaError> {
    if FORMULAS.get().is_some() {
        return Ok(());
    }
    let program = eden_exedata::program::open(game_exe).map_err(|e| match e {
        eden_exedata::program::ProgramError::Parse(_) => FormulaError::NotPe,
        _ => FormulaError::Read,
    })?;
    let found = program.find_by_assertion(FORMULA_FILE, FORMULA_ASSERT, FORMULA_FIND);
    let table = FormulaTable::from_found(program.image(), found)?;
    FORMULAS.get_or_init(|| table);
    Ok(())
}

/// The formula's row from the loaded table.
#[must_use]
pub fn formula_def(formula: u32) -> Option<&'static FormulaDef> {
    FORMULAS.get()?.get(formula)
}

/// An item's formula: Eden keeps the wire's `formula + 1`, 0 for
/// none.
#[must_use]
pub fn formula_of(item: &Item) -> Option<u32> {
    item.formula.checked_sub(1).map(u32::from)
}

/// An item's formula multiplier (Eden's `Item::salvageable`), 0 without a
/// formula.
#[must_use]
pub fn formula_multiplier(item: &Item) -> u32 {
    if item.formula == 0 {
        0
    } else {
        u32::from(item.salvageable)
    }
}

/// An item's element: the code `0x250`'s second value, else
/// [`ELEMENT_NONE`] (also without high detail).
#[must_use]
pub fn element(item: &Item) -> u32 {
    let codes = item.high.as_ref().map_or(&[][..], |h| h.codes.as_slice());
    find_rval2(codes, ELEMENT_OPCODE, ELEMENT_NONE)
}

/// The material stacks of the player's basic bags by element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementCache {
    stacks: Vec<Vec<(u32, u32)>>,
}

impl Default for ElementCache {
    fn default() -> Self {
        Self {
            stacks: vec![Vec::new(); ELEMENTS],
        }
    }
}

impl ElementCache {
    /// Built from `store`'s basic bags: each item of [`MATERIAL_TYPE`] under
    /// its [`element`] (an element past the table is left out).
    #[must_use]
    pub fn of(store: &InventoryStore) -> Self {
        let mut cache = Self::default();
        for slot in (0..BASIC_BAG_SLOTS).map(BagSlot) {
            let Some(items) = store.bag_items(slot) else {
                continue;
            };
            for &id in items.iter().flatten() {
                if let Some(item) = store.item(id) {
                    cache.add(id, item);
                }
            }
        }
        cache
    }

    /// The cache add: `item` under its element when it is a
    /// material.
    pub fn add(&mut self, id: u32, item: &Item) {
        if item.data.item_type != MATERIAL_TYPE {
            return;
        }
        let at = usize::try_from(element(item)).ok();
        if let Some(stacks) = at.and_then(|e| self.stacks.get_mut(e)) {
            stacks.push((id, u32::from(item.quantity)));
        }
    }

    /// The cache count for `element`: the summed quantity.
    #[must_use]
    pub fn count(&self, element: u32) -> u32 {
        self.stacks_of(element)
            .iter()
            .fold(0u32, |n, &(_, q)| n.saturating_add(q))
    }

    /// The cache enumeration for `element`: the stacks `(item, quantity)` in
    /// order.
    #[must_use]
    pub fn stacks_of(&self, element: u32) -> &[(u32, u32)] {
        usize::try_from(element)
            .ok()
            .and_then(|e| self.stacks.get(e))
            .map_or(&[], Vec::as_slice)
    }
}

/// What the player owns that a recipe costs.
#[derive(Clone, Copy, Debug)]
pub struct Funds<'a> {
    /// The character's gold.
    pub gold: u32,
    /// Character stat [`CRAFT_STAT`].
    pub stat: u32,
    /// The material counts.
    pub cache: &'a ElementCache,
}

/// The affordable maximum for `(formula, multiplier)`, then the
/// caps: units of `def` the `funds` pay for — gold, the stat, each material
/// `count · multiplier` — then 1 with [`FLAG_CRAFT_ONE`], else 250 with
/// [`FLAG_BUY_250`], else 10. A material at a zero per-unit count affords
/// nothing.
#[must_use]
pub fn max_affordable(def: &FormulaDef, multiplier: u32, funds: &Funds<'_>, flags: u32) -> u32 {
    let mut max = funds.gold.checked_div(def.gold).unwrap_or(u32::MAX);
    if let Some(n) = funds.stat.checked_div(def.stat) {
        max = max.min(n);
    }
    for m in &def.materials {
        let per = m.count.saturating_mul(multiplier);
        max = max.min(funds.cache.count(m.element).checked_div(per).unwrap_or(0));
    }
    let cap = if flags & FLAG_CRAFT_ONE != 0 {
        1
    } else if flags & FLAG_BUY_250 != 0 {
        BUY_MAX_STACKED
    } else {
        BUY_MAX_SINGLE
    };
    max.min(cap)
}

/// The Craft click's outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CraftClick {
    /// The order (`CtoS 77`).
    Order(TransactCommand),
    /// More than [`MAX_GIVE_STACKS`] stacks: the error box
    /// ([`TOO_MANY_STACKS_TEXT`]), nothing sent.
    TooManyStacks,
}

/// The Craft click for `quantity` of `item` (`def` its formula's row,
/// `multiplier` the item's): gold `def.gold · quantity`; per material, whole
/// cached stacks in order until they hold `count · multiplier · quantity`.
#[must_use]
pub fn craft_order(
    item: u32,
    quantity: u8,
    def: &FormulaDef,
    multiplier: u32,
    cache: &ElementCache,
) -> CraftClick {
    let units = multiplier.saturating_mul(u32::from(quantity));
    let mut stacks = Vec::new();
    for m in &def.materials {
        let need = m.count.saturating_mul(units);
        let mut held = 0u32;
        for &(id, q) in cache.stacks_of(m.element) {
            if held >= need {
                break;
            }
            stacks.push(id);
            held = held.saturating_add(q);
        }
    }
    if stacks.len() > MAX_GIVE_STACKS {
        return CraftClick::TooManyStacks;
    }
    let mut give = [0u32; MAX_GIVE_STACKS];
    for (slot, id) in give.iter_mut().zip(&stacks) {
        *slot = *id;
    }
    CraftClick::Order(TransactCommand::Craft {
        item,
        quantity,
        gold: def.gold.saturating_mul(u32::from(quantity)),
        stacks: give,
        count: u8::try_from(stacks.len()).unwrap_or(u8::MAX),
    })
}

#[cfg(test)]
mod tests;
