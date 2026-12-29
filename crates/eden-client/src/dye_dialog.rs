//! The Dye dialog's rules: four dye slots over one item, the colour word
//! they mix to, the warning that holds Apply back and the order Apply
//! sends. The window is `eden_ui::game::dye`; the host feeds the item
//! table through [`DyeItems`].
//!
//! - [`DyeDialog::set_dye`]: a slot already holding that dye is left alone; else every other
//!   slot holding the same dye past the stack's count is emptied, then the slot takes it.
//! - [`DyeDialog::mix`]: each filled slot's dye colour, nibble by nibble from the lowest,
//!   shifted in after the word so far (`word << 4 | nibble`), masked to 16 bits.
//! - [`DyeDialog::warning`]: the first that holds: no item, no colour, a many-colour dye mixed
//!   with a one-colour dye, a mix of one colour repeated, the item already that colour; Apply
//!   is enabled only without one.
//! - [`DyeDialog::order`]: the filled slots in order, zero-padded to four, their count
//!   (`CtoS 106`).
//!
//! A dye item's colour is its mod code `0x24e`'s value
//! ([`dye_colour`]); a dyed item's colour word and its flag
//! [`ITEM_DYED`] are its item data's.

use eden_orders::{DYE_ITEMS, GameOrder, ItemOrder};

/// The item code that carries a dye's colour.
pub const DYE_CODE: u32 = 0x24e;
/// The item type of a dye.
pub const DYE_TYPE: u8 = 10;
/// Item data flag: the item's colour word is a dye mix.
pub const ITEM_DYED: u32 = 0x2000_0000;

/// The client's texts.
pub mod text {
    /// The dialog's title.
    pub const TITLE: u32 = 0xdc4f;
    /// `Apply`.
    pub const APPLY: u32 = 0xdbdb;
    /// `Cancel`.
    pub const CANCEL: u32 = 0x18;
    /// Warning: no item to dye.
    pub const NO_ITEM: u32 = 0xdc83;
    /// Warning: no colour.
    pub const NO_COLOUR: u32 = 0xdc82;
    /// Warning: a many-colour dye mixed with a one-colour dye.
    pub const MIXED_KINDS: u32 = 0xdc50;
    /// Warning: already that colour.
    pub const SAME_AS_ITEM: u32 = 0xdc84;
    /// Warning: one colour repeated.
    pub const ONE_COLOUR: u32 = 0xdc85;
    /// The tip's start (an empty text).
    pub const TIP_START: u32 = 1;
    /// The tip's joiner (`, `).
    pub const TIP_JOIN: u32 = 9;
    /// The item colours' names by colour 0..13 (Identity, Mixed, Blue,
    /// Green, Purple, Red, Yellow, Brown, Orange, Silver, Black, Gray, White,
    /// Pink).
    pub const COLOUR_NAMES: [u32; 14] = [
        0x86c, 0x86d, 0x86e, 0x86f, 0x870, 0x871, 0x872, 0x873, 0x874, 0x875, 0x876, 0xcfef,
        0xd191, 0x1_689e,
    ];
}

/// The colour of a dye whose mod codes are `codes`: code [`DYE_CODE`]'s
/// value, 0 without one.
#[must_use]
pub fn dye_colour(codes: &[u32]) -> u32 {
    crate::agent_model::wield::find_rvals(codes, DYE_CODE, 0)
}

/// A dye slot's tip for a dye of `colour`: the start text, then each
/// nibble's colour name from the lowest, joined by `, `; a colour past the
/// names is `None`.
#[must_use]
pub fn colour_tip(colour: u32) -> Option<crate::ui_strings::WireText> {
    use crate::friends::cat;
    use crate::guild_window::{coded, seal};
    let mut units = coded(text::TIP_START, &[])?;
    let mut rest = colour;
    while rest != 0 {
        let name = *text::COLOUR_NAMES.get(usize::try_from(rest & 0xf).ok()?)?;
        units = cat(&units, &coded(name, &[])?);
        rest >>= 4;
        if rest != 0 {
            units = cat(&units, &coded(text::TIP_JOIN, &[])?);
        }
    }
    seal(units)
}

/// What the dialog reads of the item table.
pub trait DyeItems {
    /// `dye`'s colour ([`dye_colour`]); 0 unknown.
    fn colour(&self, dye: u32) -> u32;
    /// `dye`'s stack count.
    fn count(&self, dye: u32) -> u32;
    /// The item's data flags and colour word.
    fn item(&self, item: u32) -> Option<(u32, u16)>;
}

/// The dialog's state: the four slots' dye items and the item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DyeDialog {
    /// The slots' dye items, 0 empty.
    pub dyes: [u32; DYE_ITEMS],
    /// The item to dye, 0 none.
    pub item: u32,
}

impl DyeDialog {
    /// A new dialog: `dye` in the first slot, `item` to dye.
    #[must_use]
    pub const fn new(dye: u32, item: u32) -> Self {
        Self {
            dyes: [dye, 0, 0, 0],
            item,
        }
    }

    /// Puts `dye` (0 empties) in `slot`.
    pub fn set_dye(&mut self, slot: usize, dye: u32, items: &impl DyeItems) {
        let Some(&old) = self.dyes.get(slot) else {
            return;
        };
        if old == dye {
            return;
        }
        if dye != 0 {
            let count = items.count(dye);
            let mut used = 1;
            for d in &mut self.dyes {
                if *d == dye {
                    if used >= count {
                        *d = 0;
                    }
                    used = used.saturating_add(1);
                }
            }
        }
        if let Some(d) = self.dyes.get_mut(slot) {
            *d = dye;
        }
    }

    /// The colour word the slots mix to.
    #[must_use]
    pub fn mix(&self, items: &impl DyeItems) -> u32 {
        let mut word: u32 = 0;
        for &dye in self.dyes.iter().filter(|&&d| d != 0) {
            let mut c = items.colour(dye);
            while c != 0 {
                word = word << 4 | c & 0xf;
                c >>= 4;
            }
        }
        word & 0xffff
    }

    /// The warning's text, `None` when Apply may go.
    #[must_use]
    pub fn warning(&self, items: &impl DyeItems) -> Option<u32> {
        if self.item == 0 {
            return Some(text::NO_ITEM);
        }
        let mix = self.mix(items);
        if mix == 0 {
            return Some(text::NO_COLOUR);
        }
        let colours = self
            .dyes
            .iter()
            .filter(|&&d| d != 0)
            .map(|&d| items.colour(d));
        let (mut many, mut one) = (false, false);
        for c in colours {
            many |= c > 0xf;
            one |= c < 0x10;
        }
        if many && one {
            return Some(text::MIXED_KINDS);
        }
        if mix > 0xf && one_colour(mix) {
            return Some(text::ONE_COLOUR);
        }
        let (flags, worn) = items.item(self.item)?;
        if flags & ITEM_DYED != 0 && counts(u32::from(worn)) == counts(mix) {
            return Some(text::SAME_AS_ITEM);
        }
        None
    }

    /// Apply's order: the filled slots in order; `None` without an item or
    /// a dye.
    #[must_use]
    pub fn order(&self) -> Option<ItemOrder> {
        let mut dyes = [0; DYE_ITEMS];
        let mut n = 0;
        for &d in self.dyes.iter().filter(|&&d| d != 0) {
            if let Some(slot) = dyes.get_mut(n) {
                *slot = d;
                n = n.saturating_add(1);
            }
        }
        (self.item != 0 && n > 0).then(|| {
            ItemOrder::Game(GameOrder::Dye {
                item: self.item,
                count: u8::try_from(n).unwrap_or(0),
                dyes,
            })
        })
    }
}

/// The warning's same-colour walk over `mix` (more than one nibble): from
/// the lowest nibble, a zero next nibble or one equal to the current
/// nibble steps on; the word running out means one colour.
fn one_colour(mix: u32) -> bool {
    let mut v = mix;
    loop {
        if v == 0 {
            return true;
        }
        let next = v >> 4;
        let n = next & 0xf;
        if n != 0 && v & 0xf != n {
            return false;
        }
        v = next;
    }
}

/// Per colour, how many nibbles of `word` name it (two bits a colour; a fourth carries into the
/// next colour's bits), down to the word's last non-zero nibble.
fn counts(word: u32) -> u32 {
    let mut out: u32 = 0;
    let mut v = word;
    while v != 0 {
        let shift = (v & 0xf).saturating_mul(2);
        let n = (out >> shift & 3).saturating_add(1);
        out = out & !(3 << shift) | n.wrapping_shl(shift);
        v >>= 4;
    }
    out
}

#[cfg(test)]
mod tests;
