//! The profession tags and the hero picker's labels.

use super::text;
use eden_client::ui_strings::StringKey;

/// The abbreviation's string id by profession id (none, W, R, Mo, N, Me, E, A,
/// Rt, P, D).
pub const PROFESSION_ABBREVIATIONS: [u32; 11] = [
    0x801, 0x802, 0x803, 0x804, 0x805, 0x806, 0x807, 0x808, 0x809, 0x7b41, 0x7b42,
];
/// The profession tag text's templates: two professions, one, the level
/// alone.
pub mod tag {
    /// `%str1%/%str2%` and the level.
    pub const PAIR: u32 = 0x33a;
    /// `%str1%` and the level.
    pub const ONE: u32 = 0x339;
    /// The level alone.
    pub const LEVEL: u32 = 0x2c1;
}

/// The profession tag: "W/A20". `None` for a profession past the table.
pub fn profession_tag(primary: u8, secondary: u8, level: u32) -> Option<StringKey> {
    let abbr = |p: u8| PROFESSION_ABBREVIATIONS.get(usize::from(p)).copied();
    match (primary, secondary) {
        (0, _) => StringKey::numbered(tag::LEVEL, &[level]),
        (p, 0) => StringKey::nested_numbered(tag::ONE, &[abbr(p)?], level),
        (p, s) => StringKey::nested_numbered(tag::PAIR, &[abbr(p)?, abbr(s)?], level),
    }
}

/// One hero picker entry's label: string `0x4c6` with the name and the tag
/// [`profession_tag`] builds. `None` for a profession past the table.
pub fn hero_pick_label(primary: u8, secondary: u8, level: u32, name: u32) -> Option<StringKey> {
    let abbr = |p: u8| PROFESSION_ABBREVIATIONS.get(usize::from(p)).copied();
    let (tag, abbrs, abbr_count) = match (primary, secondary) {
        (0, _) => (tag::LEVEL, [0, 0], 0),
        (p, 0) => (tag::ONE, [abbr(p)?, 0], 1),
        (p, s) => (tag::PAIR, [abbr(p)?, abbr(s)?], 2),
    };
    Some(StringKey::HeroPick {
        id: text::HERO_PICK,
        tag,
        abbrs,
        abbr_count,
        level,
        name,
    })
}
