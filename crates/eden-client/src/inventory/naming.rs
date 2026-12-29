//! An item's coded name: the client's coded item name `(item, flags, quantity)`
//! over the client's name composer and its name step.
//!
//! - the base name is the one the high-detail add copies from
//!   `353`/`354`'s inline string (the message's name), with the message's
//!   count;
//! - `(flags & 3) == 3` with no quantity returns the cached complete name
//!   (the composer's `0xff` complete name); otherwise `flags & 2` picks the
//!   counted name (the count unless given) and its absence the name of 1; item
//!   type `0x14` counts its value instead;
//! - the name of `n` with no affixes: `n < 2` (and no forced count, flags
//!   `0x400`) is the base name itself, else string `0x935` with `1 n, 10 base`;
//! - `flags & 1` wraps it in a rarity colour template ([`colour`]) by the
//!   item's flags: `0x10` → green `ItemUnique` (red `ItemUniquePvp` with
//!   `0x1000_0000`), else `0x20000` → gold `ItemRare`, else `0x40_0000` →
//!   purple `ItemUncommon`, else the composer's blue bit → blue `ItemEnhance`,
//!   else white `ItemCommon`. That bit is set by the composer's statement
//!   finalize on a colour-2 description statement — [`enhanced`] transcribes
//!   which codes and flags write one. GWToolbox agrees on the order
//!   (`ToolboxUtils.cpp` `GetRarity`: flags `0x10`, `0x40_0000`, `0x20000`,
//!   then `single_item_name[0] == 0xA3F`, i.e. the `0x93f` template's first
//!   unit).
//!
//! The description, the composer's statements, is [`describe`].
//!
//! **Named** (the name step,
//! its rune arm):
//! [`coded_name_with`] takes the code stream's affixes
//! (opcodes `7`/`0x253` → the table through
//! [`ItemTables::rune_name`]) into the `0x930`–`0x93a` templates, and
//! type 8's own name (`0xdbc5` over its special text). [`coded_name`] is
//! [`coded_name_with`] over the exe's tables ([`set_tables`]), and a dye's colour fills
//! the second affix ([`AffixB::Dye`]). **Pending**: the `0x11831` tail (flags `8`).
//!
//! **A customised item's base name may carry a character name**: the name stays a sealed
//! [`WireText`] and is never logged.

use eden_text::{TERM_FINAL, TERM_INTERMEDIATE, encode_u32};

pub mod describe;
mod enhance;
#[cfg(test)]
mod name_tests;
pub mod readout;
#[cfg(test)]
mod survey_tests;
pub mod texts;
pub use describe::{AffixB, ItemTables, NameParts, NoTables, coded_description, name_parts};
pub use enhance::enhanced;
pub use texts::ItemTexts;

use super::Item;
use crate::chat::line::valid;
use crate::ui_strings::WireText;

/// The name step's counted form: string `0x935` with `1 n, 10 base`.
pub const COUNTED: u32 = 0x935;
/// The rarity colour templates (the name step's tail), each `<c=@Name>%str1%</c>`
/// (decoded from the English table; RGBA as Eden's parser
/// resolves the named colour).
pub mod colour {
    /// `<c=@ItemCommon>`, white: no rarity bit.
    pub const ITEM_COMMON: u32 = 0x93d;
    /// `<c=@ItemEnhance>`, `#A0F5F8` (blue items): the composer's blue bit, set
    /// by a colour-2 description statement ([`super::enhanced`]).
    pub const ITEM_ENHANCE: u32 = 0x93f;
    /// `<c=@ItemRare>`, `#FFD24F` gold: item flags `0x20000`.
    pub const ITEM_RARE: u32 = 0x940;
    /// `<c=@ItemUncommon>`, `#B38AEC` purple: item flags `0x40_0000`.
    pub const ITEM_UNCOMMON: u32 = 0x942;
    /// `<c=@ItemUnique>`, `#00FF00` green: item flags `0x10`.
    pub const ITEM_UNIQUE: u32 = 0x943;
    /// `<c=@ItemUniquePvp>`, `#ED1C24` red: item flags `0x10` with
    /// `0x1000_0000`.
    pub const ITEM_UNIQUE_PVP: u32 = 0x1011c;
}

/// The item flag bits the name step's colour reads.
mod rarity {
    /// Green (unique).
    pub(super) const UNIQUE: u32 = 0x10;
    /// With [`UNIQUE`]: red (`PvP` unique).
    pub(super) const UNIQUE_PVP: u32 = 0x1000_0000;
    /// Gold.
    pub(super) const RARE: u32 = 0x2_0000;
    /// Purple.
    pub(super) const UNCOMMON: u32 = 0x40_0000;
}

/// The coded name's flag bits read here.
pub mod flag {
    /// The drop confirm's: the singular base name.
    pub const NONE: u32 = 0;
    /// The trash's and the target bar's (`0xff`).
    pub const ALL: u32 = 0xff;
    /// Wrap the name in its colour template.
    pub const COLOUR: u32 = 0x1;
    /// Name the count, not one.
    pub const COUNT: u32 = 0x2;
    /// Force the counted form.
    pub const FORCE_COUNT: u32 = 0x400;
}

/// The item type whose composer count is its value.
pub const TYPE_VALUE_COUNTED: u8 = 0x14;

/// One string-encode parameter.
enum Param<'a> {
    /// Kind 1, `%num1%`.
    Num(u32),
    /// Kind 10, `%str1%`, a nested coded string.
    Str(&'a WireText),
    /// Kind 11, `%str2%`.
    Str2(&'a WireText),
    /// Kind 12, `%str3%`.
    Str3(&'a WireText),
}

/// The name step's affix templates: `[plain, dyed]`.
pub mod affix {
    /// `%str1%` base, `%str2%` the A affix.
    pub const A: u32 = 0x930;
    /// base, A, `%str3%` the B affix.
    pub const AB: [u32; 2] = [0x931, 0x932];
    /// base, `%str2%` the B affix.
    pub const B: [u32; 2] = [0x933, 0x934];
    /// `%num1%` count, base, A.
    pub const COUNTED_A: u32 = 0x936;
    /// count, base, A, B.
    pub const COUNTED_AB: [u32; 2] = [0x937, 0x938];
    /// count, base, B.
    pub const COUNTED_B: [u32; 2] = [0x939, 0x93a];
    /// Type 8's own name: `%str1%` the special text.
    pub const UPGRADE: u32 = 0xdbc5;
    /// The dye colour's wrapper in the B affix (`%str1%` the colour).
    pub const DYE: u32 = 8;
    /// A ranked attribute's pair, `%str1%` the attribute,
    /// `%str2%` the rank word (`0x98b`, drawn rank first).
    pub const RANKED: u32 = 0x98b;
}

/// The item type whose name is its suffix rune's.
pub const TYPE_UPGRADE: u8 = 8;

/// The string encode of `template` with `params`, terminated; `None` when the result does
/// not validate.
fn encode(template: u32, params: &[Param<'_>]) -> Option<WireText> {
    /// `%num1%`'s unit (`0x100 + kind 1`).
    const NUM1: u16 = 0x101;
    let mut units = encode_u32(template);
    for p in params {
        let (tag, s) = match p {
            Param::Num(n) => {
                units.push(NUM1);
                units.extend(encode_u32(*n));
                continue;
            }
            Param::Str(s) => (eden_text::PARAM_SEGMENT_FIRST, s),
            Param::Str2(s) => (eden_text::PARAM_SEGMENT_FIRST + 1, s),
            Param::Str3(s) => (eden_text::PARAM_SEGMENT_FIRST + 2, s),
        };
        let inner = s.units();
        let inner = match inner.split_last() {
            Some((&TERM_FINAL, rest)) => rest,
            _ => inner,
        };
        units.push(tag);
        units.extend_from_slice(inner);
        units.push(TERM_INTERMEDIATE);
    }
    units.push(TERM_FINAL);
    valid(&units).then(|| WireText::from_wire(units))
}

/// The name step's colour template for item flags `item_flags`, the composer's
/// blue bit clear (the merchant filter's gold test).
#[must_use]
pub const fn rarity_colour(item_flags: u32) -> u32 {
    colour_of(item_flags, false)
}

/// The name step's colour template for item flags `item_flags`; `enhanced`: the
/// composer's blue bit ([`enhanced`]).
const fn colour_of(item_flags: u32, enhanced: bool) -> u32 {
    if item_flags & rarity::UNIQUE != 0 {
        if item_flags & rarity::UNIQUE_PVP != 0 {
            colour::ITEM_UNIQUE_PVP
        } else {
            colour::ITEM_UNIQUE
        }
    } else if item_flags & rarity::RARE != 0 {
        colour::ITEM_RARE
    } else if item_flags & rarity::UNCOMMON != 0 {
        colour::ITEM_UNCOMMON
    } else if enhanced {
        colour::ITEM_ENHANCE
    } else {
        colour::ITEM_COMMON
    }
}

/// The exe's item tables every [`coded_name`] composes with
/// (the client reads its own exe's; Eden's are the same exe's, handed over
/// once loaded, [`set_tables`]).
static TABLES: std::sync::RwLock<Option<crate::skill::SkillData>> = std::sync::RwLock::new(None);

/// Hands the exe's tables (rune / inscription names, attributes)
/// to every [`coded_name`] (`StringService::set_skills` does).
pub fn set_tables(tables: crate::skill::SkillData) {
    if let Ok(mut t) = TABLES.write() {
        *t = Some(tables);
    }
}

/// Whether the exe's tables are there ([`set_tables`]).
pub(crate) fn has_tables() -> bool {
    TABLES.read().is_ok_and(|t| t.is_some())
}

/// The client's coded item name `(item, flags, quantity)` (`quantity` 0: the count):
/// the one item-name path. [`coded_name_with`] over the exe's tables
/// ([`set_tables`]; without them the runes' and inscriptions' names are left out).
/// `None` without high detail or a base name (the client requires both).
#[must_use]
pub fn coded_name(item: &Item, flags: u32, quantity: u16) -> Option<WireText> {
    let tables = TABLES.read().ok().and_then(|t| t.clone());
    match tables.as_ref() {
        Some(t) => coded_name_with(item, flags, quantity, t),
        None => coded_name_with(item, flags, quantity, &NoTables),
    }
}

/// The cached description (the coded name `(item, 0xff, 0, 0, …)`'s, the item
/// tip's) over the exe's tables, as [`coded_name`].
#[must_use]
pub fn tip_description(item: &Item) -> Option<WireText> {
    let tables = TABLES.read().ok();
    match tables.as_ref().and_then(|t| t.as_ref()) {
        Some(t) => coded_description(item, flag::ALL, 0, 0, t),
        None => coded_description(item, flag::ALL, 0, 0, &NoTables),
    }
}

/// A string id as a coded string.
fn text_id(id: u32) -> Option<WireText> {
    let mut units = encode_u32(id);
    units.push(TERM_FINAL);
    valid(&units).then(|| WireText::from_wire(units))
}

/// `n` of `base`: the base name itself below 2, else string [`COUNTED`].
pub(crate) fn counted(base: &WireText, n: u32) -> Option<WireText> {
    if n < 2 {
        Some(base.clone())
    } else {
        encode(COUNTED, &[Param::Num(n), Param::Str(base)])
    }
}

/// The coded name with the composer's name parts ([`name_parts`]
/// through `tables`): type 8's own name, else the base name with its
/// affixes (the name step), counted and coloured as
/// [`coded_name`].
#[must_use]
pub fn coded_name_with(
    item: &Item,
    flags: u32,
    quantity: u16,
    tables: &dyn ItemTables,
) -> Option<WireText> {
    let high = item.high.as_ref()?;
    let base = high.name.as_ref()?;
    let parts = name_parts(item, flags, tables);
    if item.data.item_type == TYPE_UPGRADE
        && let Some(special) = parts.special
    {
        // String `0xdbc5` with `10` the special text, uncoloured.
        return encode(affix::UPGRADE, &[Param::Str(&text_id(special)?)]);
    }
    let count = if quantity == 0 {
        item.quantity
    } else {
        quantity
    };
    let n = if flags & flag::COUNT == 0 {
        1
    } else if item.data.item_type == TYPE_VALUE_COUNTED {
        item.data.value
    } else {
        u32::from(count)
    };
    let a = parts.affix_a.map(text_id).transpose_none()?;
    let b = parts
        .affix_b
        .map(|b| match b {
            AffixB::Rune(id) | AffixB::Text(id) => text_id(id),
            // String `8` with `10` the colour string; `0x242`'s
            // skill name the same.
            AffixB::Dye(id) | AffixB::Skill(id) => encode(affix::DYE, &[Param::Str(&text_id(id)?)]),
            // String `8` with `10` string `0x98b` (`10 attribute, 11 rank`)
            // ("%str2% %str1%": "Minor Fast Casting").
            AffixB::Ranked { rank, attribute } => {
                let pair = encode(
                    affix::RANKED,
                    &[
                        Param::Str(&text_id(attribute)?),
                        Param::Str2(&text_id(rank)?),
                    ],
                )?;
                encode(affix::DYE, &[Param::Str(&pair)])
            }
        })
        .transpose_none()?;
    let dyed = usize::from(parts.dyed);
    let name = if n < 2 && flags & flag::FORCE_COUNT == 0 {
        match (&a, &b) {
            (Some(a), Some(b)) => encode(
                *affix::AB.get(dyed)?,
                &[Param::Str(base), Param::Str2(a), Param::Str3(b)],
            )?,
            (Some(a), None) => encode(affix::A, &[Param::Str(base), Param::Str2(a)])?,
            (None, Some(b)) => encode(*affix::B.get(dyed)?, &[Param::Str(base), Param::Str2(b)])?,
            (None, None) => base.clone(),
        }
    } else {
        match (&a, &b) {
            (Some(a), Some(b)) => encode(
                *affix::COUNTED_AB.get(dyed)?,
                &[
                    Param::Num(n),
                    Param::Str(base),
                    Param::Str2(a),
                    Param::Str3(b),
                ],
            )?,
            (Some(a), None) => encode(
                affix::COUNTED_A,
                &[Param::Num(n), Param::Str(base), Param::Str2(a)],
            )?,
            (None, Some(b)) => encode(
                *affix::COUNTED_B.get(dyed)?,
                &[Param::Num(n), Param::Str(base), Param::Str2(b)],
            )?,
            (None, None) => encode(COUNTED, &[Param::Num(n), Param::Str(base)])?,
        }
    };
    if flags & flag::COLOUR == 0 {
        return Some(name);
    }
    let blue = enhanced(item.data.item_type, item.data.flags, &high.codes);
    encode(colour_of(item.data.flags, blue), &[Param::Str(&name)])
}

/// `Option<Option<T>>`-free: a present id that will not encode fails the
/// name (`?`), an absent one is `Some(None)`.
#[allow(
    clippy::option_option,
    reason = "the nesting is the point: absent vs present-but-unencodable"
)]
trait TransposeNone<T> {
    fn transpose_none(self) -> Option<Option<T>>;
}

impl<T> TransposeNone<T> for Option<Option<T>> {
    fn transpose_none(self) -> Option<Option<T>> {
        match self {
            None => Some(None),
            Some(None) => None,
            Some(Some(v)) => Some(Some(v)),
        }
    }
}
