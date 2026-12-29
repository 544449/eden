//! GWToolbox's "You have N Lockpicks" under a locked chest's name tag
//! (`GameSettings.cpp` 2497–2504, setting 1991, default off). The line is
//! the tag's title line (GWCA `AgentNameTagInfo::extra_info_enc`; the client's
//! title text), which GWToolbox's `OnAgentNameTag` hook fills for a locked
//! chest's tag that is not hovered (`!tag->underline`) ([`super::name_title`]).
//!
//! Source: transcribed from GWToolbox++ `GameSettings.cpp` and
//! `Constants/EncStrings.h` 82 (`origin/dev` `090f4ef59`). GWCA names are
//! labels only.

use eden_text::{TERM_FINAL, encode_u32};

use crate::ui_strings::WireText;

/// The lockpick's model id (GWCA's `ItemID::Lockpick`).
pub const LOCKPICK_MODEL: u32 = 22_751;

/// GWToolbox's `EncStrings::LockedChest`: the locked chest's coded name.
pub const LOCKED_CHEST_NAME: [u16; 5] = [0x8101, 0x6303, 0xf5ca, 0x9a4c, 0x71ff];

/// `CountItemByModelId(Lockpick, Backpack, Bag_2)`'s bags: GWCA's `Bag` 1
/// (backpack) through 4 (bag 2) are the wire's indices, bag slot 0
/// through 3 (`crate::inventory::BagSlot`, "the wire's is `+1`").
pub const COUNTED_BAGS: std::ops::RangeInclusive<u8> = 0..=3;

/// The line's template and its literal `%str1%` ("Lockpicks"), as GWToolbox
/// writes them: `\xa35\x101<n>\x10a\x8101\x730e\x1`.
const TEMPLATE: u16 = 0xa35;
/// `%num1%`.
const NUM1: u16 = 0x101;
/// The nested string "Lockpicks".
const LOCKPICKS: [u16; 2] = [0x8101, 0x730e];

/// Whether `name` (a coded name, terminated or not) is a locked chest's.
#[must_use]
pub fn is_locked_chest(name: &[u16]) -> bool {
    let name = name.strip_suffix(&[TERM_FINAL]).unwrap_or(name);
    name == LOCKED_CHEST_NAME
}

/// The lockpicks among `items` (`(model id, quantity)` of the counted bags'
/// items).
pub fn count(items: impl IntoIterator<Item = (u32, u16)>) -> u32 {
    items
        .into_iter()
        .filter(|&(model, _)| model == LOCKPICK_MODEL)
        .map(|(_, quantity)| u32::from(quantity))
        .fold(0, u32::saturating_add)
}

/// The tag's extra line for `n` lockpicks, terminated.
#[must_use]
pub fn line(n: u32) -> Vec<u16> {
    let mut units = vec![TEMPLATE, NUM1];
    units.extend(encode_u32(n));
    units.push(eden_text::PARAM_SEGMENT_FIRST);
    units.extend(LOCKPICKS);
    units.extend([eden_text::TERM_INTERMEDIATE, TERM_FINAL]);
    units
}

/// [`fn@line`] as the tag's title text; `None` if it does not validate.
#[must_use]
pub fn title(n: u32) -> Option<WireText> {
    let units = line(n);
    crate::chat::line::valid(&units).then(|| WireText::from_wire(units))
}

/// [`is_locked_chest`] of a tag's coded name.
#[must_use]
pub fn is_locked_chest_name(name: &WireText) -> bool {
    is_locked_chest(name.units())
}
