//! An item's coded description: the name composer's `desc`
//! plus two tails.
//!
//! **The composer** writes *statements*.
//! A statement is a text with a priority (0–2), a colour and an optional
//! *condition* (its parts joined by `0x9ab` ","). A finished statement is
//! appended to its priority's buffer:
//! - a line break (`2`) first when that buffer is not empty;
//! - colour 2 sets the blue bit (`super::enhanced`) and becomes the item's
//!   rarity colour (flags `0x10` → 6, or 7 with `0x1000_0000`; `0x40_0000` → 4;
//!   `0x2_0000` → 5; else 3);
//! - with the colour flag (compose flags bit 0) the text is wrapped in the
//!   colour's template ([`COLOURS`]);
//! - a condition follows as `0x9a8` " ({0})", wrapped in `0x941` for an unmet
//!   requirement, else `0x93e`.
//!
//! Composing is a first pass, one pass per code group (a code with bit
//! `0x80000` ends one), then a last pass. The description is buffer 0, then
//! buffers 1 and 2, each after a line break when something precedes it.
//! The name's affixes and the suffix rune's name are kept apart: [`name_parts`]
//! hands them to the name ([`super::coded_name_with`]).
//!
//! **Cached:** with `(flags & 0xfd) == 0xfd` and no quantity the description
//! is composed with level 0 and flags `0xff`; the item tip takes this path.
//!
//! **Exe tables** ([`super::texts`], through `SkillData`): the rune
//! suffix's name (`7`/`0x253`, the attribute text table)
//! and `0x278`'s (the description text table).
//! `0x25b`'s type names are [`TYPE_NAMES`]. The selling price and the custom name
//! (the `0x9c7` "Customized for" tail) are not kept by Eden's item table, so those
//! lines never show.
//!
//! Untrusted input: the codes are the wire's; one pass per group plus the
//! client's forward scans (bounded by the stream). A lookup the client would
//! fail on writes nothing here.

use super::Item;
use crate::friends::cat;
use crate::guild_window::{Arg, coded};
use crate::skill::{SkillData, SkillId, SkillRecord, skill_param_value};
use crate::ui_strings::WireText;

/// The lookups the composer makes outside its own tables.
pub trait ItemTables {
    /// The attribute's name (the attribute table).
    fn attribute_name(&self, attribute: u32) -> Option<u32>;
    /// The skill's record.
    fn skill(&self, skill: u32) -> Option<&SkillRecord>;
    /// The rune / inscription name: the attribute text table.
    fn rune_name(&self, _rune: u32) -> Option<u32> {
        None
    }
    /// `0x278`'s text: the description text table.
    fn upgrade_text(&self, _index: u32) -> Option<u32> {
        None
    }
}

impl ItemTables for SkillData {
    fn attribute_name(&self, attribute: u32) -> Option<u32> {
        self.attribute_name_id(u8::try_from(attribute).ok()?)
    }

    fn skill(&self, skill: u32) -> Option<&SkillRecord> {
        self.get(SkillId(skill))
    }

    fn rune_name(&self, rune: u32) -> Option<u32> {
        self.item_texts().attribute_text(rune)
    }

    fn upgrade_text(&self, index: u32) -> Option<u32> {
        self.item_texts().description_text(index)
    }
}

/// No tables: every lookup misses (its line is left out).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoTables;

impl ItemTables for NoTables {
    fn attribute_name(&self, _attribute: u32) -> Option<u32> {
        None
    }

    fn skill(&self, _skill: u32) -> Option<&SkillRecord> {
        None
    }
}

/// The "no string" id ([`crate::ui_strings::NO_STRING`]), which ends a list
/// and marks a missing table entry.
const NO_TEXT: u32 = crate::ui_strings::NO_STRING;

/// String-encode parameter tags.
mod tag {
    pub(super) const NUM1: u8 = 1;
    pub(super) const NUM2: u8 = 2;
    pub(super) const STR1: u8 = 10;
    pub(super) const STR2: u8 = 11;
}

/// The composer's string ids, named by their English text (decoded from
/// the retail table; `{0}`/`{1}` the coded parameters, numbers
/// dropped).
pub mod text {
    /// `"\n"`: between two statements, and between the buffers.
    pub const LINE_BREAK: u32 = 2;
    /// `"{0}"`.
    pub const ONLY: u32 = 8;
    /// `"{0} -"`.
    pub const MINUS: u32 = 0x97e;
    /// `"{0} -%"`.
    pub const MINUS_PERCENT: u32 = 0x97f;
    /// `"Halves {0} of spells"`.
    pub const HALVES: u32 = 0x980;
    /// `"Halves {0} of {1} spells"`.
    pub const HALVES_OF: u32 = 0x981;
    /// `"{0} +"`.
    pub const PLUS: u32 = 0x984;
    /// `"{0} +%"`.
    pub const PLUS_PERCENT: u32 = 0x985;
    /// `"{0}: "` and a number.
    pub const VALUE: u32 = 0x986;
    /// `"{0}: %"`.
    pub const VALUE_PERCENT: u32 = 0x987;
    /// `"{0}: -"`: a range.
    pub const RANGE: u32 = 0x988;
    /// `"{1} {0}: -"`: a typed range.
    pub const TYPED_RANGE: u32 = 0x989;
    /// `"{0}: {1}"`.
    pub const LABELLED: u32 = 0x98a;
    /// `"{1} {0}"`.
    pub const PAIR: u32 = 0x98b;
    /// `" ({0})"`: a statement's condition.
    pub const CONDITION: u32 = 0x9a8;
    /// `"Requires {0}"`: rank, attribute.
    pub const REQUIRES: u32 = 0x9a9;
    /// `"Requires {0} "`: `Level`, a number.
    pub const REQUIRES_LEVEL: u32 = 0x9aa;
    /// `","`: between two conditions.
    pub const CONDITION_JOIN: u32 = 0x9ab;
    /// `"vs. {0} damage"`.
    pub const VS_DAMAGE: u32 = 0x9ac;
    /// `"vs. elemental damage"`.
    pub const VS_ELEMENTAL: u32 = 0x9ad;
    /// `"vs. Hexed foes"`.
    pub const VS_HEXED: u32 = 0x9ae;
    /// `"vs. {0}"`.
    pub const VS: u32 = 0x9af;
    /// `"vs. physical damage"`.
    pub const VS_PHYSICAL: u32 = 0x9b0;
    /// `"Stacking"`.
    pub const STACKING: u32 = 0x9b1;
    /// `"Non-stacking"`.
    pub const NON_STACKING: u32 = 0x9b2;
    /// `"while {0} is below "`.
    pub const WHILE_BELOW: u32 = 0x9b3;
    /// `"while attacking"`.
    pub const WHILE_ATTACKING: u32 = 0x9b4;
    /// `"while casting"`.
    pub const WHILE_CASTING: u32 = 0x9b5;
    /// `"while Enchanted"`.
    pub const WHILE_ENCHANTED: u32 = 0x9b7;
    /// `"while Hexed"`.
    pub const WHILE_HEXED: u32 = 0x9b8;
    /// `"while holding an item"`.
    pub const WHILE_HOLDING: u32 = 0x9b9;
    /// `"while in a Stance"`.
    pub const WHILE_STANCE: u32 = 0x9ba;
    /// `"while {0} is below %"`.
    pub const WHILE_BELOW_PERCENT: u32 = 0x9bb;
    /// `"while {0} is above %"`.
    pub const WHILE_ABOVE_PERCENT: u32 = 0x9bc;
    /// `"while using {0}"`.
    pub const WHILE_USING: u32 = 0x9be;
    /// `"while using a Preparation"`.
    pub const WHILE_PREPARATION: u32 = 0x9bf;
    /// `"while activating skills"`.
    pub const WHILE_ACTIVATING: u32 = 0x9c0;
    /// `"% chance while using skills"`.
    pub const CHANCE_USING_SKILLS: u32 = 0x9c1;
    /// `" gold"`.
    pub const GOLD: u32 = 0x9c2;
    /// `" platinum"`.
    pub const PLATINUM: u32 = 0x9c3;
    /// `" platinum, gold"`.
    pub const PLATINUM_GOLD: u32 = 0x9c4;
    /// `" platinum and gold"`.
    pub const PLATINUM_AND_GOLD: u32 = 0x9c5;
    /// `"Customized for {0}"`.
    pub const CUSTOMIZED_FOR: u32 = 0x9c7;
    /// `"Infused"`.
    pub const INFUSED: u32 = 0x9c9;
    /// `"Armor"`.
    pub const ARMOR: u32 = 0x944;
    /// `"Armor penetration"`.
    pub const ARMOR_PENETRATION: u32 = 0x945;
    /// `"Attack speed"`.
    pub const ATTACK_SPEED: u32 = 0x946;
    /// `"casting time"`.
    pub const CASTING_TIME: u32 = 0x947;
    /// `"Chance"`.
    pub const CHANCE: u32 = 0x948;
    /// `"Uses remaining"`.
    pub const USES_REMAINING: u32 = 0x949;
    /// `"Color"`.
    pub const COLOR: u32 = 0x94a;
    /// `"Critical hit"`.
    pub const CRITICAL_HIT: u32 = 0x94b;
    /// `"Damage"`.
    pub const DAMAGE: u32 = 0x94c;
    /// `"Dmg"`.
    pub const DMG: u32 = 0x94e;
    /// `"Energy"`.
    pub const ENERGY: u32 = 0x94f;
    /// `"Energy gain on hit"`.
    pub const ENERGY_ON_HIT: u32 = 0x950;
    /// `"Energy regeneration"`.
    pub const ENERGY_REGENERATION: u32 = 0x951;
    /// `"Health"`.
    pub const HEALTH: u32 = 0x952;
    /// `"Health regeneration"`.
    pub const HEALTH_REGENERATION: u32 = 0x953;
    /// `"Life Draining"`.
    pub const LIFE_DRAINING: u32 = 0x954;
    /// `"Level"`.
    pub const LEVEL: u32 = 0x955;
    /// `"Levels"`.
    pub const LEVELS: u32 = 0x956;
    /// `"Miss chance"`.
    pub const MISS_CHANCE: u32 = 0x957;
    /// `"skill recharge"`.
    pub const SKILL_RECHARGE: u32 = 0x958;
    /// `"Value"`.
    pub const VALUE_LABEL: u32 = 0x959;
    /// `"Energy"` (the attribute row's).
    pub const ATTRIB_ENERGY: u32 = 0x817;
    /// `"Energy recovery"`.
    pub const ATTRIB_ENERGY_RECOVERY: u32 = 0x818;
    /// `"Health"` (the attribute row's).
    pub const ATTRIB_HEALTH: u32 = 0x815;
    /// `"Regeneration"`.
    pub const ATTRIB_REGENERATION: u32 = 0x816;
    /// `"Gives your Hero an additional skill point"` … the type lines.
    pub const SALVAGE_ITEM: u32 = 0x99d;
    /// `"Upgrade component"`.
    pub const UPGRADE_COMPONENT: u32 = 0x996;
    /// `"Rare crafting material"`.
    pub const RARE_MATERIAL: u32 = 0x999;
    /// `"Common crafting material"`.
    pub const COMMON_MATERIAL: u32 = 0x99a;
    /// `"Quest item"`.
    pub const QUEST_ITEM: u32 = 0x99c;
    /// `"Both hands"`.
    pub const BOTH_HANDS: u32 = 0x993;
    /// `"Two-handed"`.
    pub const TWO_HANDED: u32 = 0x994;
    /// `"Unidentified"`.
    pub const UNIDENTIFIED: u32 = 0x995;
    /// `"Inscription: None"`.
    pub const INSCRIPTION_NONE: u32 = 0xd81f;
    /// `"Cannot be upgraded with an insignia"`.
    pub const NO_INSIGNIA: u32 = 0x11386;
    /// `"Use Salvage Kits, to produce crafting materials and upgrade
    /// components."`.
    pub const USE_SALVAGE_KITS: u32 = 0x99e;
    /// `"Use to apply to another item."` (upgrades).
    pub const APPLY_UPGRADE: u32 = 0x997;
    /// `"Use to apply to another item."` (type 10).
    pub const APPLY: u32 = 0x998;
    /// `"Use to purchase a Guild Hall"`.
    pub const GUILD_HALL: u32 = 0x99b;
    /// `"Use to activate. One use only."`.
    pub const ONE_USE: u32 = 0x99f;
    /// `"Use to open."`.
    pub const USE_TO_OPEN: u32 = 0x303;
    /// `"Use to take out or put away."`.
    pub const TAKE_OUT: u32 = 0x302;
    /// `"Selling price"`.
    pub const SELLING_PRICE: u32 = 0x11830;
    /// `"Dedicated at Hall of Monuments"`.
    pub const DEDICATED: u32 = 0x12e96;
    /// `"Holds items"`.
    pub const HOLDS_ITEMS: u32 = 0x9a0;
    /// `"Double adrenaline gain"`.
    pub const DOUBLE_ADRENALINE: u32 = 0x9a1;
    /// `"Enchantments last % longer"`.
    pub const ENCHANTMENTS_LONGER: u32 = 0x9a2;
    /// `"Fast skill recharge"`.
    pub const FAST_RECHARGE: u32 = 0x9a3;
    /// `"Lengthens {0} duration on foes by 33%"`.
    pub const LENGTHENS: u32 = 0x9a4;
    /// `"Highly salvageable"`.
    pub const HIGHLY_SALVAGEABLE: u32 = 0x9a5;
    /// `"Improved sale value"`.
    pub const IMPROVED_SALE: u32 = 0x9a6;
    /// `"Reduces {0} duration on you by 20%"`.
    pub const REDUCES: u32 = 0x9a7;
    /// `"while you control or more minions"`.
    pub const MINIONS: u32 = 0x6c4e;
    /// `"while you control or more Spirits"`.
    pub const SPIRITS: u32 = 0x7c82;
    /// `"Attaches to: {0}"`.
    pub const ATTACHES_TO: u32 = 0x921c;
    /// `0x25b`'s wrapper of the type name for an upgrade with
    /// flag `0x0400_0000` (string `0xdc2b` with `10 name`).
    pub const ATTACHES_FLAGGED: u32 = 0xdc2b;
    /// `"depends on level"`.
    pub const DEPENDS_ON_LEVEL: u32 = 0xc7db;
    /// `"on chest armor"`.
    pub const ON_CHEST: u32 = 0xca67;
    /// `"on leg armor"`.
    pub const ON_LEGS: u32 = 0xca68;
    /// `"on other armor"`.
    pub const ON_OTHER: u32 = 0xca69;
    /// `"while your pet is alive"`.
    pub const PET_ALIVE: u32 = 0xcb5e;
    /// `"while recharging or more skills"`.
    pub const RECHARGING_SKILLS: u32 = 0xcb5f;
    /// `"while affected by a Shout, Echo, or Chant"`.
    pub const AFFECTED_BY_SHOUT: u32 = 0xcb60;
    /// `"while affected by a {0}"`.
    pub const AFFECTED_BY: u32 = 0xcb9c;
    /// `"while not affected by a {0}"`.
    pub const NOT_AFFECTED_BY: u32 = 0xcb9d;
    /// `"while affected by or more {0}"`.
    pub const AFFECTED_BY_MORE: u32 = 0xcb9e;
    /// `"{0} damage you receive increased by "`.
    pub const DAMAGE_RECEIVED_UP: u32 = 0xd1e1;
    /// `"for each equipped Signet"`.
    pub const PER_SIGNET: u32 = 0xd1e2;
    /// `"Received physical damage"`.
    pub const RECEIVED_PHYSICAL: u32 = 0xdb4f;
    /// `"Halves {0} on spells of item's attribute"`.
    pub const HALVES_ITEM_ATTRIBUTE: u32 = 0xdbc4;
    /// `"Inscription: {0}"`.
    pub const INSCRIPTION: u32 = 0xdbc5;
    /// `"Inscribable {0}"`.
    pub const INSCRIBABLE: u32 = 0xdc2b;
    /// `"Item's attribute"`.
    pub const ITEMS_ATTRIBUTE: u32 = 0xdc86;
    /// `"Two-handed {0}"`.
    pub const TWO_HANDED_OF: u32 = 0x10f27;
    /// `"if your rank is lower. No effect in PvP."`.
    pub const RANK_LOWER: u32 = 0x135a8;
    /// `"Infinite"`.
    pub const INFINITE: u32 = 0x13b5e;
    /// The condition's colour for an unmet requirement.
    pub const CONDITION_UNMET: u32 = 0x941;
    /// The condition's colour otherwise.
    pub const CONDITION_MET: u32 = 0x93e;
    /// The fallback past the damage types (string `3`).
    pub const DAMAGE_TYPE_FALLBACK: u32 = 3;
}

/// Statement colour → its template; colour 2 is remapped by rarity before use.
pub const COLOURS: [u32; 9] = [
    0x93e, 0x93b, NO_TEXT, 0x93c, 0x942, 0x940, 0x943, 0x1011c, 0x1182f,
];

/// Damage type names (14 rows: Blunt,
/// Piercing, Slashing, Cold, Lightning, Fire, Chaos, Dark, Holy, Nature,
/// Sacrifice, Earth, Generic, Dark).
const DAMAGE_TYPES: [u32; 14] = [
    0x7de, 0x7df, 0x7e0, 0x7e1, 0x7e3, 0x7e4, 0x7e5, 0x7e6, 0x7e7, 0x7e9, 0x7ea, 0x7e2, 0x7e8,
    0x7e6,
];
/// Foe kinds for "vs. {0}" (12 rows).
const SPECIES: [u32; 12] = [
    0x7f7, 0x7ec, 0x7f6, 0x7f3, 0x7f4, 0x7f1, 0x7ef, 0x7f5, 0x7ed, 0x7ee, 0x7f0, 0x7f2,
];
/// Condition names (9 rows: Bleeding …
/// Weakness).
const CONDITIONS: [u32; 9] = [
    0x6188, 0x618a, 0x618c, 0x618e, 0x6190, 0x6192, 0x6194, 0x6196, 0x6198,
];
/// Dye names (14 rows).
const DYES: [u32; 14] = [
    0x86c, 0x86d, 0x86e, 0x86f, 0x870, 0x871, 0x872, 0x873, 0x874, 0x875, 0x876, 0xcfef, 0xd191,
    0x1689e,
];

/// The skill type names by type, the rest
/// [`NO_TEXT`].
const fn skill_type_name(kind: u32) -> u32 {
    match kind {
        1 => 0x84f4,
        2 => 0x3a3,
        3 => 0x3bc,
        4 => 0x3b4,
        5 => 0x3b2,
        6 => 0x3b6,
        7 => 0x3a8,
        8 => 0x3ac,
        9 => 0x7de0,
        10 => 0x3c0,
        0xb => 0x7dde,
        0xc => 0x3b8,
        0xe => 0x38f,
        0xf => 0x3b0,
        0x10 => 0x3ae,
        0x13 => 0x39b,
        0x14 => 0x3aa,
        0x15 => 0x3be,
        0x17 => 0x7ddb,
        0x18 => 0x7ddc,
        0x19 => 0x3ba,
        0x1a => 0x97cf,
        0x1b => 0x8e1e,
        0x1c => 0x4812,
        0x1d => 0xca3d,
        _ => NO_TEXT,
    }
}

/// The composer's small static tables, one
/// array: the arms index it from their own bases, which overlap.
#[rustfmt::skip]
const STATIC: [u32; 71] = [
    // rows::MINION_COUNTS
    1, 3, 5, 0,
    // rows::SPIRIT_COUNTS
    1, 2, 3, 0,
    // rows::AFFECTED_COUNTS
    1, 2, 3, 4, 0,
    // rows::HEALTH_PERCENTS
    80, 60, 40, 20, 0,
    // rows::ARMOR_ATTRIBUTES
    0x82e, 0x830, 0x834, 0x836, NO_TEXT,
    // rows::GROUP_2D (5), GROUP_2E (4), GROUP_30 (5), GROUP_31 (4), GROUP_2F (4), GROUP_32 (4)
    0x838, 0x81e, 0x82c, 0x832, 0x862,
    0x81e, 0x820, 0x822, 0x824,
    0x832, 0x82e, 0x830, 0x834, 0x836,
    0x838, 0x83a, 0x83e, 0x83c,
    0x82c, 0x826, 0x82a, 0x828,
    0x860, 0x864, 0x866, 0x862,
    // on: the overlapping text tables (rows::TABLE_263 …)
    NO_TEXT, 0x95a, 0x95b, 0x95c, NO_TEXT, 0x98c, 0x98d, 0x98e, 0x990, 0x991, 0x992, 0x98f,
    0x123c2, 0x123cb, NO_TEXT, 0x149cf, 0x149d0, 0x10f28, 0x10f29, 0x10f2a, 0x10f2b, 0x10f2c,
];

/// Where each of [`STATIC`]'s sub-tables starts: the index of its first row.
mod rows {
    /// `0x26e` / `0x272`'s counts, zero-terminated.
    pub(super) const MINION_COUNTS: usize = 0;
    /// `0x26f`'s.
    pub(super) const SPIRIT_COUNTS: usize = 4;
    /// `0x271`'s.
    pub(super) const AFFECTED_COUNTS: usize = 8;
    /// `0x273`'s health percents.
    pub(super) const HEALTH_PERCENTS: usize = 13;
    /// `0x270`'s attribute names, [`super::NO_TEXT`]-terminated.
    pub(super) const ARMOR_ATTRIBUTES: usize = 18;
    /// `0x27a` / `0x27c`'s names for attribute `0x2d`.
    pub(super) const GROUP_2D: usize = 23;
    /// For `0x2e`.
    pub(super) const GROUP_2E: usize = 28;
    /// For `0x30`.
    pub(super) const GROUP_30: usize = 32;
    /// For `0x31`.
    pub(super) const GROUP_31: usize = 37;
    /// For `0x2f`.
    pub(super) const GROUP_2F: usize = 41;
    /// For `0x32`.
    pub(super) const GROUP_32: usize = 45;
    /// `0x263`'s texts, by `hi`.
    pub(super) const TABLE_263: usize = 53;
    /// `0x267`'s templates, by `lo`.
    pub(super) const TABLE_267: usize = 55;
    /// `0x25e`'s texts, by `hi`.
    pub(super) const TABLE_25E: usize = 56;
    /// `0x261`'s bow kinds, by `hi`.
    pub(super) const TABLE_261: usize = 66;
}

/// `STATIC[base + index]`, `None` past the array.
fn static_entry(base: usize, index: u32) -> Option<u32> {
    STATIC
        .get(base.checked_add(usize::try_from(index).ok()?)?)
        .copied()
}

/// A zero-terminated list in [`STATIC`] from `base`.
fn static_list(base: usize, end: u32) -> impl Iterator<Item = u32> {
    STATIC
        .get(base..)
        .unwrap_or_default()
        .iter()
        .copied()
        .take_while(move |&v| v != end)
}

/// The five / four attribute names a `0x27a` with a requirement attribute in
/// `0x2d..=0x32` writes one line each for.
fn attribute_group(attribute: u32) -> Option<&'static [u32]> {
    let (base, len) = match attribute {
        0x2d => (rows::GROUP_2D, 5),
        0x2e => (rows::GROUP_2E, 4),
        0x30 => (rows::GROUP_30, 5),
        0x31 => (rows::GROUP_31, 4),
        0x2f => (rows::GROUP_2F, 4),
        0x32 => (rows::GROUP_32, 4),
        _ => return None,
    };
    STATIC.get(base..base.checked_add(len)?)
}

/// The composer's bits.
mod bit {
    /// A colour-2 statement was finalised (the name's blue).
    pub(super) const BLUE: u32 = 0x1;
    /// `0x24b` right after a prefix rune.
    pub(super) const PREFIX_ATTRIBUTE: u32 = 0x2;
    /// Wrap statements in their colour (compose flags bit 0).
    pub(super) const COLOUR: u32 = 0x4;
    /// The rune suffix was seen.
    pub(super) const RUNE_SUFFIX: u32 = 0x10;
    /// The rune prefix was seen.
    pub(super) const RUNE_PREFIX: u32 = 0x20;
    /// The inscription was seen.
    pub(super) const RUNE_INSCRIPTION: u32 = 0x40;
    /// Type `0x11`: the codes are not processed.
    pub(super) const SKIP_CODES: u32 = 0x80;
    /// The post-process' selling price line.
    pub(super) const SELLING_PRICE: u32 = 0x100;
    /// The requirement is not met (compose flags `0x200`).
    pub(super) const UNMET: u32 = 0x200;
    /// A requirement condition is pending.
    pub(super) const REQUIREMENT: u32 = 0x400;
    /// The post-process' type line (compose flags `0x20`).
    pub(super) const TYPE_LINE: u32 = 0x800;
    /// Runes are skipped (compose flags `0x100`).
    pub(super) const NO_RUNES: u32 = 0x1000;
    /// A dye colour was named.
    pub(super) const DYED: u32 = 0x2000;
}

/// The compose flag bits read here (the caller's).
pub mod flag {
    /// Colours.
    pub const COLOUR: u32 = 0x1;
    /// The pre-process: with a selling price, its line.
    pub const SELLING_PRICE: u32 = 0x8;
    /// The type line.
    pub const TYPE_LINE: u32 = 0x20;
    /// The pre-process' type statements.
    pub const TYPE_STATEMENT: u32 = 0x40;
    /// The post-process' value line.
    pub const VALUE: u32 = 0x80;
    /// Skip runes.
    pub const NO_RUNES: u32 = 0x100;
    /// The requirement is unmet.
    pub const UNMET: u32 = 0x200;
    /// The coded name: the "Customized for" tail.
    pub const CUSTOMIZED: u32 = 0x4;
    /// The coded name: the Hall of Monuments tail.
    pub const DEDICATED: u32 = 0x10;
    /// The cached form's mask: `(flags & CACHED) == CACHED`.
    pub const CACHED: u32 = 0xfd;
    /// The flags of the cached form.
    pub const ALL: u32 = 0xff;
}

/// Item flag bits the composer reads; those the item readout names too are open
/// to it.
pub(super) mod item_flag {
    pub(in crate::inventory::naming) const VALUED: u32 = 0x1;
    pub(in crate::inventory::naming) const TWO_HANDS: u32 = crate::inventory::ITEM_FLAG_TWO_HANDED;
    pub(in crate::inventory::naming) const UNIDENTIFIED: u32 = 0x80_0000;
    pub(super) const INSCRIPTION_MASK: u32 = 0xc00_0000;
    pub(super) const INSCRIPTION_NONE: u32 = 0x800_0000;
    pub(super) const NO_INSIGNIA: u32 = 0x4002;
    pub(super) const MATERIAL_EXCLUDED: u32 = 0x2_0100;
    pub(in crate::inventory::naming) const MATERIAL_COMMON: u32 = 0x20;
    pub(in crate::inventory::naming) const UNIQUE: u32 = 0x10;
    pub(in crate::inventory::naming) const UNIQUE_PVP: u32 = 0x1000_0000;
    pub(in crate::inventory::naming) const UNCOMMON: u32 = 0x40_0000;
    pub(in crate::inventory::naming) const RARE: u32 = 0x2_0000;
    pub(in crate::inventory::naming) const DEDICATED: u32 = 0x4000_0000;
}

/// Item types the composer tests: the inventory's, and those it alone reads.
mod item_type {
    pub(super) use crate::inventory::tools::item_type::{
        BOOTS, BOW, CC_SHARDS, CHESTPIECE, DAGGERS, GLOVES, HEADPIECE, LEGGINGS, MATERIALS_ZCOINS,
        QUEST_ITEM, SALVAGE,
    };
    pub(super) const BAG: u8 = 3;
    pub(super) const UPGRADE: u8 = 8;
    pub(super) const DYE: u8 = 10;
    pub(super) const GUILD_HALL: u8 = 14;
    pub(super) const GOLD: u8 = 20;
    pub(super) const ONE_USE: u8 = 31;
    pub(super) const CONTAINER: u8 = 33;
    pub(super) const MINIPET: u8 = 34;
}

/// A code's opcode, `code >> 20 & 0x3ff`.
const fn opcode(code: u32) -> u32 {
    code >> 20 & 0x3ff
}

/// `code >> 8 & 0x3ff`.
const fn hi(code: u32) -> u32 {
    code >> 8 & 0x3ff
}

/// `code & 0xff`.
const fn lo(code: u32) -> u32 {
    code & 0xff
}

/// [`hi`] sign-extended from bit 9.
const fn hi_signed(code: u32) -> i32 {
    let v = hi(code);
    (if v & 0x200 != 0 { v | 0xffff_fe00 } else { v }).cast_signed()
}

/// The group-end bit.
const GROUP_END: u32 = 0x8_0000;
/// `0x279`'s opcode: the requirement (the pre-process' scan).
const REQUIREMENT_OP: u32 = 0x279;
/// The attribute "none" (the requirement attribute's initial value).
const ATTRIBUTE_NONE: u32 = 0x33;
/// The damage type "none" (the damage type's initial value).
const DAMAGE_TYPE_NONE: u32 = 0xe;
/// `0x245`'s count meaning "infinite".
const USES_INFINITE: u32 = 0xff;
/// `0x249`'s value above which it shows (the excess).
const DAMAGE_OVER: u32 = 100;
/// `0x23d`'s scale: `min + (max - min) · level / 20`.
const LEVEL_SCALE: u32 = 20;
/// `0x277` / `0x285`'s "no condition".
const NO_CONDITION: u32 = 9;
/// Gold per platinum.
const GOLD_PER_PLATINUM: u32 = 1000;

/// A coded buffer; empty = no text yet.
#[derive(Clone, Debug, Default)]
struct Buffer(Vec<u16>);

impl Buffer {
    const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The string concatenation of `piece` onto `buffer`; onto an empty buffer, the piece.
    fn cat(&mut self, piece: Vec<u16>) {
        self.0 = if self.0.is_empty() {
            piece
        } else {
            cat(&self.0, &piece)
        };
    }

    fn take(&mut self) -> Vec<u16> {
        std::mem::take(&mut self.0)
    }
}

/// String `id`, encoded.
fn id(id: u32) -> Option<Vec<u16>> {
    coded(id, &[])
}

/// String `template` with `STR1 s`.
fn wrap(template: u32, s: &[u16]) -> Option<Vec<u16>> {
    coded(template, &[(tag::STR1, Arg::Coded(s))])
}

/// String `template` with `STR1 s, NUM1 n`.
fn str_num(template: u32, s: &[u16], n: u32) -> Option<Vec<u16>> {
    coded(
        template,
        &[(tag::STR1, Arg::Coded(s)), (tag::NUM1, Arg::Num(n))],
    )
}

/// String `template` with `STR1 a, STR2 b`.
fn str_str(template: u32, a: &[u16], b: &[u16]) -> Option<Vec<u16>> {
    coded(
        template,
        &[(tag::STR1, Arg::Coded(a)), (tag::STR2, Arg::Coded(b))],
    )
}

/// The gold sum as platinum and gold.
fn gold_text(gold: u32) -> Option<Vec<u16>> {
    let platinum = gold.wrapping_div(GOLD_PER_PLATINUM);
    let rest = gold.wrapping_rem(GOLD_PER_PLATINUM);
    if platinum == 0 {
        coded(text::GOLD, &[(tag::NUM1, Arg::Num(rest))])
    } else if rest == 0 {
        coded(text::PLATINUM, &[(tag::NUM1, Arg::Num(platinum))])
    } else {
        coded(
            text::PLATINUM_GOLD,
            &[(tag::NUM1, Arg::Num(platinum)), (tag::NUM2, Arg::Num(rest))],
        )
    }
}

/// The name composer's description half.
struct Composer<'t> {
    tables: &'t dyn ItemTables,
    /// `0x279`'s rank.
    requirement_rank: u32,
    /// `0x279`'s attribute.
    requirement_attribute: u32,
    /// The statement's colour.
    colour: u32,
    /// `0x24b`'s damage type.
    damage_type: u32,
    /// The composer's bits.
    flags: u32,
    /// The item's flags.
    item_flags: u32,
    /// The item's type.
    item_type: u8,
    /// The level.
    level: u32,
    /// What `8`, `0x243` and `0x258` leave for a later code.
    held: [u32; 2],
    /// The statement's priority.
    priority: usize,
    /// The statement's condition.
    condition: Buffer,
    /// The statement's text.
    statement: Buffer,
    /// The priority buffers.
    out: [Buffer; 3],
    /// A lookup or an encode failed: the description is dropped.
    broken: bool,
    /// The A affix: the prefix rune's name.
    affix_a: Option<u32>,
    /// The B affix: the inscription-slot rune's name or the dye's colour (code
    /// `0x24d`), whichever wrote first.
    affix_b: Option<AffixB>,
    /// The suffix rune's name (type 8's own name in the name step).
    special: Option<u32>,
}

/// What the code processing wrote into the B affix (each writer only while it
/// is empty and the item is not a non-`PvP` unique).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AffixB {
    /// An inscription-slot rune's name (`code & 0x2_0001 == 1`), string id.
    Rune(u32),
    /// Code `0x24d`'s dye colour, the colour string's
    /// string id, written as string `8` with `10` the colour string (the code processing):
    /// "Vial of Dye \[Blue\]" through the name step's `0x934`.
    Dye(u32),
    /// `0x21e` / `0x21f` after an inscription-slot rune with no
    /// text of its own: string `8` with `10` the encoding `(0x98b, 10
    /// attribute, 11 rank)` , the rank word [`RANKS`]`[code & 0xff]` (1–3) and
    /// the attribute's name (`code >> 8 & 0x3ff`): "Mesmer Rune of Minor Fast
    /// Casting". `0x27e` the same for a skill: the skill's name (of skill `code
    /// & 0xffff`) and rank `(code >> 16 & 3) + 1`: "Rune of Minor Vigor".
    Ranked {
        /// The rank word's string id.
        rank: u32,
        /// The attribute's (or the skill's) name id.
        attribute: u32,
    },
    /// String `id`, a plain string: `0x241`'s attribute name (the attribute's name
    /// of `code >> 8 & 0x3ff`, after an inscription-slot rune), `0x28a`'s
    /// profession suffix ([`PROFESSION_SUFFIX`], likewise) and `0x222` / `0x224`'s
    /// slaying name after a `vs.` code 8 ([`SLAYING`]).
    Text(u32),
    /// `0x242` after an inscription-slot rune:
    /// string `8` with `10` the skill name; the skill `code & 0x3ffff` (the
    /// [`Self::Dye`] wrapper).
    Skill(u32),
}

/// `0x28a`'s profession suffix by attribute (`code >> 8 & 0x3ff`): `(attribute,
/// string id)`, "the Mesmer" … "the Dervish"; other attributes write nothing.
pub const PROFESSION_SUFFIX: [(u32, u32); 10] = [
    (0, 0x135ac),
    (6, 0x135ad),
    (16, 0x135ae),
    (12, 0x135af),
    (17, 0x135b0),
    (23, 0x135b1),
    (35, 0x135b2),
    (36, 0x135b3),
    (40, 0x135b4),
    (44, 0x135b5),
];

/// The client's type names by item type, the `{type}` of an
/// upgrade's "Attaches to: {type}". `None`: the type has no name, and no
/// "Attaches to" line is written.
#[rustfmt::skip]
pub const TYPE_NAMES: [Option<u32>; 46] = [
    Some(0x91a4), None, Some(0x91a5), None, // 0-3
    Some(0x91a7), Some(0x91a8), None, Some(0x91a9), // 4-7
    Some(0x91aa), Some(0x91ab), Some(0x91ac), Some(0x91ad), // 8-11
    Some(0x91ae), Some(0x91af), None, Some(0x91b1), // 12-15
    Some(0x91bc), Some(0x91bd), Some(0x91be), Some(0x91bf), // 16-19
    Some(0x91c0), Some(0x91c1), Some(0x91c2), None, // 20-23
    Some(0x91c4), None, Some(0x91c5), Some(0x91c6), // 24-27
    Some(0x91c7), Some(0x91c8), Some(0x91ca), Some(0x9203), // 28-31
    Some(0x9204), None, Some(0x9205), Some(0x9206), // 32-35
    Some(0x9207), Some(0x9213), Some(0x9208), Some(0x921b), // 36-39
    Some(0x9215), Some(0xdafd), Some(0xe234), Some(0x10f26), // 40-43
    Some(0x15bc7), Some(0x15bc8), // 44-45
];

/// The character-kind slaying table
/// (`kind < 12`).
pub const SLAYING: [u32; 12] = [
    0x968, 0x95d, 0x967, 0x964, 0x965, 0x962, 0x960, 0x966, 0x95e, 0x95f, 0x961, 0x963,
];

/// The rank words by an attribute rune's bonus
/// (row 0 the "no string" id): +1 `0x95a`, +2 `0x95b`, +3
/// `0x95c` ("Minor", "Major", "Superior").
pub const RANKS: [u32; 4] = [NO_TEXT, 0x95a, 0x95b, 0x95c];

/// What the code processing leaves for the name step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NameParts {
    /// The A affix: written by a prefix rune (`code & 0x2_0001 == 0`) unless
    /// the item is a non-`PvP` unique (`item flags & 0x1000_0010 == 0x10`).
    pub affix_a: Option<u32>,
    /// The B affix: written by an inscription-slot rune (`code & 0x2_0001 ==
    /// 1`) or a dye colour (code `0x24d`), under the same test, first wins.
    pub affix_b: Option<AffixB>,
    /// The suffix rune's name (`code & 0x2_0000`).
    pub special: Option<u32>,
    /// A dye colour was named (the name step's `0x932` / `0x934` / `0x938` /
    /// `0x93a` variants).
    pub dyed: bool,
}

/// The compose's pass over the codes up to the name step: the name's parts.
#[must_use]
pub fn name_parts(item: &Item, compose_flags: u32, tables: &dyn ItemTables) -> NameParts {
    let mut c = Composer::new(item, compose_flags, 0, tables);
    let Some(high) = item.high.as_ref() else {
        return NameParts::default();
    };
    let codes = high.codes.as_slice();
    c.pre_process(compose_flags, codes, 0);
    c.process_groups(codes);
    NameParts {
        affix_a: c.affix_a,
        affix_b: c.affix_b,
        special: c.special,
        dyed: c.flags & bit::DYED != 0,
    }
}

impl<'t> Composer<'t> {
    fn new(item: &Item, compose_flags: u32, level: u32, tables: &'t dyn ItemTables) -> Self {
        let mut flags = 0;
        if compose_flags & flag::COLOUR != 0 {
            flags |= bit::COLOUR;
        }
        if compose_flags & flag::UNMET != 0 {
            flags |= bit::UNMET;
        }
        if compose_flags & flag::NO_RUNES != 0 {
            flags |= bit::NO_RUNES;
        }
        Self {
            tables,
            requirement_rank: 0,
            requirement_attribute: ATTRIBUTE_NONE,
            colour: 1,
            damage_type: DAMAGE_TYPE_NONE,
            flags,
            item_flags: item.data.flags,
            item_type: item.data.item_type,
            level,
            held: [0; 2],
            priority: 2,
            condition: Buffer::default(),
            statement: Buffer::default(),
            out: Default::default(),
            broken: false,
            affix_a: None,
            affix_b: None,
            special: None,
        }
    }

    /// Records an encode failure.
    fn ok<T>(&mut self, v: Option<T>) -> Option<T> {
        if v.is_none() {
            self.broken = true;
        }
        v
    }

    /// Sets the statement's priority and colour and appends `piece`.
    fn say(&mut self, priority: usize, colour: u32, piece: Option<Vec<u16>>) {
        self.priority = priority;
        self.colour = colour;
        if let Some(p) = self.ok(piece) {
            self.statement.cat(p);
        }
    }

    /// Appends a condition part, after `0x9ab` "," when one is there.
    fn condition(&mut self, piece: Option<Vec<u16>>) {
        let Some(p) = self.ok(piece) else {
            return;
        };
        if !self.condition.is_empty()
            && let Some(join) = id(text::CONDITION_JOIN)
        {
            self.condition.cat(join);
        }
        self.condition.cat(p);
    }

    /// A requirement condition (`REQUIRES`, rank, attribute name).
    fn requirement(&mut self, attribute: u32, rank: u32) {
        if let Some(name) = self.tables.attribute_name(attribute) {
            let piece = id(name).and_then(|s| str_num(text::REQUIRES, &s, rank));
            self.condition(piece);
            self.flags |= bit::REQUIREMENT;
        }
    }

    /// Ends the statement.
    fn finalize(&mut self) {
        if self.statement.is_empty() {
            return;
        }
        let priority = self.priority.min(self.out.len().saturating_sub(1));
        if !self.out.get(priority).is_none_or(Buffer::is_empty)
            && let Some(lb) = id(text::LINE_BREAK)
            && let Some(out) = self.out.get_mut(priority)
        {
            out.cat(lb);
        }
        if self.colour == 2 {
            self.flags |= bit::BLUE;
            self.colour = rarity_colour(self.item_flags);
        }
        let statement = self.statement.take();
        let piece = match COLOURS.get(self.colour as usize) {
            Some(&template) if self.flags & bit::COLOUR != 0 => wrap(template, &statement),
            _ => Some(statement),
        };
        if let Some(p) = self.ok(piece)
            && let Some(out) = self.out.get_mut(priority)
        {
            out.cat(p);
        }
        if !self.condition.is_empty() {
            let condition = self.condition.take();
            let mut piece = wrap(text::CONDITION, &condition);
            if self.flags & bit::COLOUR != 0 {
                let tint = if self.flags & (bit::UNMET | bit::REQUIREMENT)
                    == bit::UNMET | bit::REQUIREMENT
                {
                    text::CONDITION_UNMET
                } else {
                    text::CONDITION_MET
                };
                piece = piece.and_then(|c| wrap(tint, &c));
            }
            if let Some(p) = self.ok(piece)
                && let Some(out) = self.out.get_mut(priority)
            {
                out.cat(p);
            }
            self.flags &= !bit::REQUIREMENT;
        }
    }

    /// A finished statement: say, then finalise.
    fn line(&mut self, priority: usize, colour: u32, piece: Option<Vec<u16>>) {
        self.say(priority, colour, piece);
        self.finalize();
    }

    /// The first pass: what the item's flags and type say.
    fn pre_process(&mut self, compose_flags: u32, codes: &[u32], extra: u32) {
        if compose_flags & flag::SELLING_PRICE != 0 && extra != 0 {
            self.flags |= bit::SELLING_PRICE;
        }
        if compose_flags & flag::TYPE_LINE != 0 {
            self.flags |= bit::TYPE_LINE;
        }
        if self.item_flags & item_flag::UNIDENTIFIED != 0 {
            self.line(1, 2, id(text::UNIDENTIFIED));
        }
        if self.item_flags & item_flag::INSCRIPTION_MASK == item_flag::INSCRIPTION_NONE {
            self.line(2, 2, id(text::INSCRIPTION_NONE));
        }
        if self.item_flags & item_flag::NO_INSIGNIA == item_flag::NO_INSIGNIA
            && self.item_type != item_type::SALVAGE
        {
            self.line(2, 1, id(text::NO_INSIGNIA));
        }
        let typed = compose_flags & flag::TYPE_STATEMENT != 0;
        match self.item_type {
            item_type::SALVAGE if typed => self.say(0, 1, id(text::SALVAGE_ITEM)),
            item_type::UPGRADE if typed => self.say(0, 1, id(text::UPGRADE_COMPONENT)),
            item_type::MATERIALS_ZCOINS
                if typed && self.item_flags & item_flag::MATERIAL_EXCLUDED == 0 =>
            {
                let t = if self.item_flags & item_flag::MATERIAL_COMMON == 0 {
                    text::RARE_MATERIAL
                } else {
                    text::COMMON_MATERIAL
                };
                self.say(0, 1, id(t));
            }
            item_type::CC_SHARDS => {
                if typed {
                    self.say(0, 1, id(text::SALVAGE_ITEM));
                }
                self.flags |= bit::SKIP_CODES;
            }
            item_type::QUEST_ITEM if typed => self.say(0, 1, id(text::QUEST_ITEM)),
            _ => {}
        }
        self.finalize();
        if self.item_flags & item_flag::TWO_HANDS != 0 && self.item_type != item_type::BOW {
            let t = if self.item_type == item_type::DAGGERS {
                text::BOTH_HANDS
            } else {
                text::TWO_HANDED
            };
            self.line(2, 0, id(t));
        }
        for &code in codes {
            if opcode(code) == REQUIREMENT_OP {
                self.requirement_rank = lo(code);
                self.requirement_attribute = hi(code);
            }
        }
    }

    /// The last pass: the value, selling price and type lines.
    fn post_process(&mut self, count: u32, compose_flags: u32, value: u32, extra: u32) {
        if compose_flags & flag::VALUE != 0
            && value != 0
            && self.item_type != item_type::GOLD
            && self.item_type != item_type::BAG
            && self.item_flags & item_flag::VALUED != 0
        {
            let piece = gold_text(count.wrapping_mul(value))
                .and_then(|g| id(text::VALUE_LABEL).and_then(|s| str_str(text::LABELLED, &s, &g)));
            self.line(2, 0, piece);
        }
        if self.flags & bit::SELLING_PRICE != 0 {
            let piece = gold_text(extra).and_then(|g| {
                id(text::SELLING_PRICE).and_then(|s| str_str(text::LABELLED, &s, &g))
            });
            self.line(2, 8, piece);
        }
        if self.flags & bit::TYPE_LINE != 0 {
            let t = match self.item_type {
                item_type::SALVAGE | item_type::CC_SHARDS => Some(text::USE_SALVAGE_KITS),
                item_type::UPGRADE => Some(text::APPLY_UPGRADE),
                item_type::DYE => Some(text::APPLY),
                item_type::GUILD_HALL => Some(text::GUILD_HALL),
                item_type::ONE_USE => Some(text::ONE_USE),
                item_type::CONTAINER => Some(text::USE_TO_OPEN),
                item_type::MINIPET => Some(text::TAKE_OUT),
                _ => None,
            };
            if let Some(t) = t {
                self.say(2, 0, id(t));
            }
        }
        self.finalize();
    }

    /// The text of a table string id; `None` for [`NO_TEXT`].
    fn name(table_id: Option<u32>) -> Option<Vec<u16>> {
        table_id.filter(|&t| t != NO_TEXT).and_then(id)
    }

    /// `+ v` or `- |v|` of `label` (`MINUS`/`PLUS` by sign).
    fn signed(label: u32, v: i32, minus: u32, plus: u32) -> Option<Vec<u16>> {
        let template = if v < 0 { minus } else { plus };
        id(label).and_then(|s| str_num(template, &s, v.unsigned_abs()))
    }

    /// `label +n` (or the template given) at priority 1, colour 2.
    fn modifier(&mut self, template: u32, label: u32, n: u32) {
        let piece = id(label).and_then(|s| str_num(template, &s, n));
        self.say(1, 2, piece);
    }

    /// `label +v` or `label -|v|` at priority 1, colour 2.
    fn signed_line(&mut self, label: u32, v: i32) {
        self.say(1, 2, Self::signed(label, v, text::MINUS, text::PLUS));
    }

    /// A condition of one id.
    fn condition_id(&mut self, t: u32) {
        self.condition(id(t));
    }

    /// Per armour piece (`type` 7 ×3, `0x13` ×2, the other
    /// armour ×1, anything else all three, each with its piece).
    fn per_piece(&mut self, template: u32, label: &[u16], n: u32) {
        let one = |c: &mut Self, n: u32, cond: Option<u32>| {
            c.say(1, 2, str_num(template, label, n));
            if let Some(t) = cond {
                c.condition_id(t);
            }
            c.finalize();
        };
        match self.item_type {
            item_type::CHESTPIECE => one(self, n.wrapping_mul(3), None),
            item_type::LEGGINGS => one(self, n.wrapping_mul(2), None),
            item_type::BOOTS | item_type::GLOVES | item_type::HEADPIECE => one(self, n, None),
            _ => {
                one(self, n.wrapping_mul(3), Some(text::ON_CHEST));
                one(self, n.wrapping_mul(2), Some(text::ON_LEGS));
                one(self, n, Some(text::ON_OTHER));
            }
        }
    }

    /// One line per list entry, each with
    /// its condition (`cond_str` the condition's `%str1%` when given).
    fn per_entry(
        &mut self,
        label: &[u16],
        n: u32,
        cond_template: u32,
        cond_str: Option<&[u16]>,
        list: impl Iterator<Item = u32>,
    ) {
        for x in list {
            self.say(1, 2, str_num(text::PLUS, label, n));
            let piece = match cond_str {
                Some(s) => str_num(cond_template, s, x),
                None => coded(cond_template, &[(tag::NUM1, Arg::Num(x))]),
            };
            self.condition(piece);
            self.finalize();
        }
    }

    /// `Dmg: a-b`, typed by the damage type (`0x248`'s first half).
    fn damage_range(&mut self, a: u32, b: u32) {
        let nums = [(tag::NUM1, Arg::Num(a)), (tag::NUM2, Arg::Num(b))];
        if self.damage_type == DAMAGE_TYPE_NONE {
            let piece = id(text::DMG).and_then(|s| {
                coded(
                    text::RANGE,
                    &[(tag::STR1, Arg::Coded(&s)), nums[0], nums[1]],
                )
            });
            self.say(0, 1, piece);
        } else {
            let kind = Self::name(DAMAGE_TYPES.get(self.damage_type as usize).copied());
            let colour = if self.flags & bit::PREFIX_ATTRIBUTE != 0 {
                2
            } else {
                1
            };
            let piece = kind.zip(id(text::DMG)).and_then(|(k, s)| {
                coded(
                    text::TYPED_RANGE,
                    &[
                        (tag::STR1, Arg::Coded(&s)),
                        (tag::STR2, Arg::Coded(&k)),
                        nums[0],
                        nums[1],
                    ],
                )
            });
            self.say(0, colour, piece);
        }
    }

    /// The range, then "Requires" with `name`, finalised.
    fn damage_requirement(&mut self, a: u32, b: u32, name: u32) {
        self.damage_range(a, b);
        let piece = id(name).and_then(|s| str_num(text::REQUIRES, &s, self.requirement_rank));
        self.condition(piece);
        self.flags |= bit::REQUIREMENT;
        self.finalize();
    }

    /// A skill's description line.
    fn skill_line(&mut self, skill: u32, rank_arg: u32) {
        let Some(rec) = self.tables.skill(skill).copied() else {
            return;
        };
        let stacking = if rec.flags.0 & 0x1_0000 != 0 {
            Some(text::STACKING)
        } else if rec.flags.0 & 0x2_0000 != 0 {
            Some(text::NON_STACKING)
        } else {
            None
        };
        if let Some(t) = stacking {
            self.condition(id(t).and_then(|s| wrap(text::ONLY, &s)));
        }
        let rank = if rank_arg == 0 {
            0
        } else {
            rank_arg.wrapping_mul(15).wrapping_sub(15)
        }
        .wrapping_add(1)
            >> 1;
        let v = skill_param_value(rank, rec.param1.at_rank0, rec.param1.at_rank15);
        let piece = coded(rec.description_id, &[(tag::NUM1, Arg::Num(v))])
            .and_then(|d| wrap(text::ONLY, &d));
        self.line(1, 2, piece);
    }

    /// The rune arm: the flags, the
    /// name's affixes (each only when empty and the item is not a non-`PvP`
    /// unique), the suffix's name, and its "Inscription: {0}" line.
    fn rune(&mut self, code: u32, seen: &mut u32) {
        let rune = code >> 1 & 0xffff;
        if code & 0x2_0000 == 0 {
            if code & 1 == 0 {
                *seen |= 2;
                if self.flags & bit::RUNE_PREFIX == 0 {
                    if let Some(name) = self.tables.rune_name(rune)
                        && self.takes_affix()
                        && self.affix_a.is_none()
                    {
                        self.affix_a = Some(name);
                    }
                    self.flags |= bit::RUNE_PREFIX;
                }
            } else {
                *seen |= 4;
                if self.flags & bit::RUNE_INSCRIPTION == 0 {
                    if let Some(name) = self.tables.rune_name(rune) {
                        self.write_b(AffixB::Rune(name));
                    }
                    self.flags |= bit::RUNE_INSCRIPTION;
                }
            }
        } else {
            *seen |= 1;
            if self.flags & bit::RUNE_SUFFIX == 0 {
                let name_id = self.tables.rune_name(rune);
                self.special = name_id;
                if self.item_type != item_type::UPGRADE
                    && let Some(name) = Self::name(name_id)
                {
                    self.line(1, 2, wrap(text::INSCRIPTION, &name));
                }
                self.flags |= bit::RUNE_SUFFIX;
            }
        }
    }

    /// Whether a code after `at` (to the stream's end) has opcode `op`.
    fn later(codes: &[u32], at: usize, op: u32) -> bool {
        codes
            .get(at.saturating_add(1)..)
            .unwrap_or_default()
            .iter()
            .any(|&c| opcode(c) == op)
    }

    /// The code processing over each group of `codes`, unless the pre-process
    /// says to skip them.
    fn process_groups(&mut self, codes: &[u32]) {
        if self.flags & bit::SKIP_CODES != 0 {
            return;
        }
        let mut start = 0;
        while start < codes.len() {
            let end = codes
                .get(start..)
                .unwrap_or_default()
                .iter()
                .position(|&code| code & GROUP_END != 0)
                .map_or(codes.len(), |p| start.saturating_add(p).saturating_add(1));
            self.process_codes(codes, start, end);
            start = end;
        }
    }

    /// One group: `codes[start..end]`, scans to the stream's end.
    fn process_codes(&mut self, codes: &[u32], start: usize, end: usize) {
        let mut seen = 0u32;
        let mut rune_life = 0u8;
        let mut i = start;
        while i < end {
            let Some(&code) = codes.get(i) else {
                break;
            };
            if code >> 30 == 3 || code & 0x4_0000 != 0 {
                i = i.saturating_add(1);
                continue;
            }
            let op = opcode(code);
            if matches!(op, 7 | 0x253) && self.flags & bit::NO_RUNES == 0 {
                self.rune(code, &mut seen);
                rune_life = 1;
                i = i.saturating_add(1);
                continue;
            }
            if matches!(op, 7 | 0x253) {
                // The next code is skipped with the rune.
                i = i.saturating_add(1);
            } else {
                self.arm(codes, i, code, seen);
            }
            if rune_life > 0 {
                rune_life = rune_life.saturating_sub(1);
                if rune_life == 0 {
                    seen = 0;
                }
            }
            i = i.saturating_add(1);
        }
        self.finalize();
    }

    /// One code; `false` when nothing is done with it
    /// ([`code_use`]).
    #[allow(
        clippy::too_many_lines,
        clippy::match_same_arms,
        reason = "the client's switch, arm by arm"
    )]
    fn arm(&mut self, codes: &[u32], at: usize, code: u32, seen: u32) -> bool {
        use text as t;
        let (h, l) = (hi(code), lo(code));
        let attr = |c: &Self, a: u32| Self::name(c.tables.attribute_name(a));
        match opcode(code) {
            0x201 => {
                self.condition_id(t::WHILE_ATTACKING);
                self.modifier(t::MINUS, t::ARMOR, l);
            }
            1 => {
                if let Some(s) = attr(self, h) {
                    self.condition(str_num(t::REQUIRES, &s, l));
                    self.flags |= bit::REQUIREMENT;
                }
            }
            3 => self.condition_id(t::VS_ELEMENTAL),
            4 => self.condition_id(t::VS_PHYSICAL),
            5 => {
                let kind = if h < 0xe {
                    DAMAGE_TYPES.get(h as usize).copied()
                } else {
                    Some(t::DAMAGE_TYPE_FALLBACK)
                };
                if let Some(s) = Self::name(kind) {
                    self.condition(wrap(t::VS_DAMAGE, &s));
                }
            }
            6 => {
                if code >> 30 == 2 {
                    let piece = id(t::LEVELS).and_then(|s| str_num(t::REQUIRES, &s, h));
                    self.condition(piece);
                    self.flags |= bit::REQUIREMENT;
                } else {
                    let piece = id(t::LEVEL).and_then(|s| str_num(t::REQUIRES_LEVEL, &s, h));
                    self.say(2, 0, piece);
                }
            }
            8 => {
                if let Some(s) = Self::name(SPECIES.get(h as usize).copied()) {
                    self.condition(wrap(t::VS, &s));
                    self.held[0] = h;
                }
            }
            9 => self.condition_id(t::WHILE_ATTACKING),
            10 => self.condition_id(t::WHILE_ACTIVATING),
            0xb | 0x14 => {
                if let Some(s) = Self::name(Some(skill_type_name(h))) {
                    let template = if opcode(code) == 0xb {
                        t::AFFECTED_BY
                    } else {
                        t::NOT_AFFECTED_BY
                    };
                    self.condition(wrap(template, &s));
                    self.flags |= bit::REQUIREMENT;
                }
            }
            0xc => self.condition_id(t::WHILE_HOLDING),
            0xd => self.condition_id(t::WHILE_PREPARATION),
            0xe => {
                if let Some(s) = attr(self, h) {
                    self.condition(str_num(t::WHILE_BELOW, &s, l));
                    self.flags |= bit::REQUIREMENT;
                }
            }
            0xf => self.condition(coded(t::MINIONS, &[(tag::NUM1, Arg::Num(h))])),
            0x10 => self.condition(coded(t::SPIRITS, &[(tag::NUM1, Arg::Num(h))])),
            0x11 => self.condition_id(t::WHILE_STANCE),
            0x12 => self.condition_id(t::PET_ALIVE),
            0x13 => self.condition_id(t::AFFECTED_BY_SHOUT),
            0x202 => {
                self.condition_id(t::WHILE_CASTING);
                self.modifier(t::MINUS, t::ARMOR, l);
            }
            0x203 => self.modifier(t::MINUS_PERCENT, t::ATTACK_SPEED, 100u32.wrapping_sub(h)),
            0x204 => self.modifier(t::MINUS_PERCENT, t::CASTING_TIME, 100u32.wrapping_sub(h)),
            0x205 => self.modifier(t::MINUS_PERCENT, t::CRITICAL_HIT, l),
            0x206 => self.modifier(t::MINUS_PERCENT, t::DAMAGE, l),
            0x207 => {
                self.chance(h);
                self.modifier(t::MINUS, t::RECEIVED_PHYSICAL, l);
            }
            0x208..=0x20a => {
                self.condition_id(match opcode(code) {
                    0x208 => t::WHILE_ENCHANTED,
                    0x209 => t::WHILE_HEXED,
                    _ => t::WHILE_STANCE,
                });
                self.modifier(t::MINUS, t::RECEIVED_PHYSICAL, l);
            }
            0x20b => self.modifier(t::MINUS, t::ENERGY, l),
            0x20c => self.modifier(t::MINUS, t::ENERGY_REGENERATION, l),
            0x20d => self.modifier(t::MINUS, t::HEALTH, l),
            0x20e => self.modifier(t::MINUS, t::HEALTH_REGENERATION, l),
            0x20f => self.signed_line(t::ARMOR, hi_signed(code)),
            0x210 => self.modifier(t::PLUS, t::ARMOR, l),
            0x211 => {
                if let Some(s) = Self::name(DAMAGE_TYPES.get(h as usize).copied()) {
                    self.condition(wrap(t::VS_DAMAGE, &s));
                    self.modifier(t::PLUS, t::ARMOR, l);
                }
            }
            0x212 | 0x213 => {
                self.condition_id(t::VS_ELEMENTAL);
                self.modifier(t::PLUS, t::ARMOR, l);
            }
            0x214 => {
                if let Some(s) = Self::name(SPECIES.get(h as usize).copied()) {
                    self.condition(wrap(t::VS, &s));
                    self.modifier(t::PLUS, t::ARMOR, l);
                }
            }
            0x215 | 0x216 => {
                self.condition_id(t::VS_PHYSICAL);
                self.modifier(t::PLUS, t::ARMOR, l);
            }
            0x217 | 0x218 | 0x219 | 0x21c => {
                self.condition_id(match opcode(code) {
                    0x217 => t::WHILE_ATTACKING,
                    0x218 => t::WHILE_CASTING,
                    0x219 => t::WHILE_ENCHANTED,
                    _ => t::WHILE_HEXED,
                });
                self.modifier(t::PLUS, t::ARMOR, l);
            }
            0x21a | 0x21b => {
                self.health_condition(code, h);
                self.modifier(t::PLUS, t::ARMOR, l);
            }
            0x21d => self.modifier(t::PLUS_PERCENT, t::ATTACK_SPEED, h),
            0x21e | 0x21f => {
                // After an inscription-slot rune with no text of
                // its own (`seen & 4`), "<rank> <attribute>" into the B affix
                // (the rank only for a bonus of 1–3): "Mesmer Rune of Minor
                // Fast Casting".
                if seen & 4 != 0
                    && let Some(&rank) = RANKS.get(l as usize).filter(|_| (1..=3).contains(&l))
                    && let Some(attribute) = self.tables.attribute_name(h)
                {
                    self.write_b(AffixB::Ranked { rank, attribute });
                }
                self.condition_id(if opcode(code) == 0x21e {
                    t::NON_STACKING
                } else {
                    t::STACKING
                });
                if let Some(s) = attr(self, h) {
                    self.say(1, 2, str_num(t::PLUS, &s, l));
                }
            }
            0x220 => {
                self.chance(h);
                self.say(1, 2, id(t::CASTING_TIME).and_then(|s| wrap(t::HALVES, &s)));
            }
            0x221 | 0x239 => {
                self.chance(h);
                let what = if opcode(code) == 0x221 {
                    t::CASTING_TIME
                } else {
                    t::SKILL_RECHARGE
                };
                if let Some(a) = attr(self, l) {
                    self.say(1, 2, id(what).and_then(|w| str_str(t::HALVES_OF, &w, &a)));
                }
            }
            0x222 => {
                self.slaying(codes, at);
                self.signed_line(t::DMG, hi_signed(code));
            }
            0x223 => self.modifier(t::PLUS_PERCENT, t::DAMAGE, l),
            0x224 => {
                self.slaying(codes, at);
                self.say(
                    1,
                    2,
                    Self::signed(t::DMG, hi_signed(code), t::MINUS_PERCENT, t::PLUS_PERCENT),
                );
            }
            0x225 | 0x226 | 0x229 | 0x22a => {
                self.condition_id(match opcode(code) {
                    0x225 => t::VS_HEXED,
                    0x226 => t::WHILE_ENCHANTED,
                    0x229 => t::WHILE_HEXED,
                    _ => t::WHILE_STANCE,
                });
                self.modifier(t::PLUS_PERCENT, t::DAMAGE, l);
            }
            0x227 | 0x228 => {
                self.health_condition(code, h);
                self.modifier(t::PLUS_PERCENT, t::DAMAGE, l);
            }
            0x22b => {
                let piece = coded(t::ENCHANTMENTS_LONGER, &[(tag::NUM1, Arg::Num(l))]);
                self.say(1, 2, piece);
            }
            0x22c => {
                if !Self::later(codes, at, 0x22c) {
                    let piece = Self::signed(t::ATTRIB_ENERGY, hi_signed(code), t::MINUS, t::PLUS);
                    self.say(0, 1, piece);
                }
            }
            0x22d => self.modifier(t::PLUS, t::ENERGY, l),
            0x22e => self.signed_line(t::ATTRIB_ENERGY_RECOVERY, hi_signed(code)),
            0x22f | 0x232 => {
                self.condition_id(if opcode(code) == 0x22f {
                    t::WHILE_ENCHANTED
                } else {
                    t::WHILE_HEXED
                });
                self.modifier(t::PLUS, t::ENERGY, l);
            }
            0x230 | 0x231 => {
                self.health_condition(code, h);
                self.modifier(t::PLUS, t::ENERGY, l);
            }
            0x233 => self.signed_line(t::ATTRIB_HEALTH, hi_signed(code)),
            0x234 => self.modifier(t::PLUS, t::HEALTH, h),
            0x235 => self.signed_line(t::ATTRIB_REGENERATION, hi_signed(code)),
            0x236..=0x238 => {
                self.condition_id(match opcode(code) {
                    0x236 => t::WHILE_ENCHANTED,
                    0x237 => t::WHILE_HEXED,
                    _ => t::WHILE_STANCE,
                });
                self.modifier(t::PLUS, t::HEALTH, h);
            }
            0x23a => {
                self.chance(h);
                let (priority, colour) = if l == 1 { (0, 1) } else { (1, 2) };
                self.say(
                    priority,
                    colour,
                    id(t::SKILL_RECHARGE).and_then(|s| wrap(t::HALVES, &s)),
                );
            }
            0x23b | 0x25a => {
                self.chance(l);
                let what = if opcode(code) == 0x23b {
                    t::DOUBLE_ADRENALINE
                } else {
                    t::FAST_RECHARGE
                };
                self.say(1, 2, id(what));
            }
            0x23c => {
                if !Self::later(codes, at, 0x23c) {
                    let piece = id(t::ARMOR).and_then(|s| str_num(t::VALUE, &s, h));
                    self.say(0, 1, piece);
                }
            }
            0x23d => {
                let piece = if self.level == 0 {
                    id(t::ARMOR).and_then(|s| {
                        coded(
                            t::RANGE,
                            &[
                                (tag::STR1, Arg::Coded(&s)),
                                (tag::NUM1, Arg::Num(l)),
                                (tag::NUM2, Arg::Num(h)),
                            ],
                        )
                    })
                } else {
                    let n = h
                        .wrapping_sub(l)
                        .wrapping_mul(self.level)
                        .wrapping_div(LEVEL_SCALE)
                        .wrapping_add(l);
                    id(t::ARMOR).and_then(|s| str_num(t::VALUE, &s, n))
                };
                self.say(0, 1, piece);
                self.condition_id(t::DEPENDS_ON_LEVEL);
            }
            0x23e => self.modifier(t::PLUS_PERCENT, t::ARMOR_PENETRATION, l),
            0x23f => {
                self.chance(h);
                self.modifier(t::PLUS_PERCENT, t::ARMOR_PENETRATION, l);
            }
            0x241 => {
                // After an inscription-slot rune, the attribute's
                // name as the B affix ("… of Swordsmanship").
                if seen & 4 != 0
                    && let Some(name) = self.tables.attribute_name(h)
                {
                    self.write_b(AffixB::Text(name));
                }
                self.condition(coded(t::CHANCE_USING_SKILLS, &[(tag::NUM1, Arg::Num(l))]));
                if let Some(a) = attr(self, h) {
                    self.say(1, 2, str_num(t::PLUS, &a, 1));
                }
            }
            0x242 => {
                // After an inscription-slot rune, the skill's
                // name in the `8` wrapper.
                if seen & 4 != 0
                    && let Some(name) = self.tables.skill(code & 0x3ffff).map(|r| r.name_id)
                {
                    self.write_b(AffixB::Skill(name));
                }
                if let Some(s) = self.skill_name(code & 0x3ffff) {
                    self.condition(wrap(t::WHILE_USING, &s));
                    let [n, a] = self.held;
                    if let Some(a) = attr(self, a) {
                        self.say(1, 2, str_num(t::PLUS, &a, n));
                    }
                }
            }
            0x243 => self.held = [l, h],
            0x244 => self.say(0, 1, coded(t::HOLDS_ITEMS, &[(tag::NUM1, Arg::Num(h))])),
            0x245 => {
                let v = code & 0x3ffff;
                if v == USES_INFINITE {
                    let piece = id(t::INFINITE)
                        .zip(id(t::USES_REMAINING))
                        .and_then(|(inf, uses)| str_str(t::LABELLED, &uses, &inf));
                    self.say(1, 0, piece);
                } else {
                    let piece = id(t::USES_REMAINING).and_then(|s| str_num(t::VALUE, &s, v));
                    self.say(1, 0, piece);
                }
            }
            0x246 | 0x247 => {
                self.condition_id(t::STACKING);
                if let Some(s) = self.skill_name(code & 0x3ffff) {
                    let template = if opcode(code) == 0x246 {
                        t::LENGTHENS
                    } else {
                        t::REDUCES
                    };
                    self.say(1, 2, wrap(template, &s));
                }
            }
            0x248 => {
                if !Self::later(codes, at, 0x248) {
                    self.damage_range(l, h);
                    self.flags &= !bit::PREFIX_ATTRIBUTE;
                }
            }
            0x249 => {
                if h > DAMAGE_OVER {
                    self.say(
                        1,
                        1,
                        id(t::DAMAGE).and_then(|s| {
                            str_num(t::PLUS_PERCENT, &s, h.wrapping_sub(DAMAGE_OVER))
                        }),
                    );
                }
            }
            0x24b => {
                self.damage_type = h;
                if seen & 2 != 0 {
                    self.flags |= bit::PREFIX_ATTRIBUTE;
                }
                if self.item_type == item_type::UPGRADE
                    && let Some(k) = Self::name(DAMAGE_TYPES.get(h as usize).copied())
                {
                    self.say(1, 2, id(t::DAMAGE).and_then(|s| str_str(t::PAIR, &s, &k)));
                }
            }
            0x24d => {
                if h != 0
                    && let Some(dye) = Self::name(DYES.get(h as usize).copied())
                {
                    if h == 1 {
                        self.say(
                            0,
                            1,
                            id(t::COLOR).and_then(|s| str_str(t::LABELLED, &s, &dye)),
                        );
                    }
                    // The colour as the B affix ([`Self::write_b`]); the flag
                    // either way.
                    if let Some(&colour) = DYES.get(h as usize) {
                        self.write_b(AffixB::Dye(colour));
                    }
                    self.flags |= bit::DYED;
                }
            }
            0x251 => self.modifier(t::VALUE, t::ENERGY_ON_HIT, l),
            0x252 => self.modifier(t::VALUE, t::LIFE_DRAINING, h),
            0x254 => self.modifier(t::VALUE_PERCENT, t::MISS_CHANCE, l),
            0x258 => {
                if Self::later(codes, at, 0x259) {
                    self.held[0] = code & 0x3ffff;
                } else {
                    self.skill_line(code & 0x3ffff, 1);
                }
            }
            0x259 => self.skill_line(self.held[0], (code & 0x3ffff).wrapping_add(1)),
            0x25e if self.flags & bit::TYPE_LINE != 0 => {
                if let Some(s) = static_entry(rows::TABLE_25E, h).filter(|&v| v != NO_TEXT) {
                    self.say(2, 0, id(s));
                }
            }
            // A component's target: the type name of `hi`, skipped for the "no
            // string" id; an upgrade with flag `0x0400_0000` wraps it in
            // `0xdc2b`; then wrapped in `0x921c` at priority 2, colour 0:
            // "Attaches to: Armor".
            0x25b => {
                if let Some(name) = TYPE_NAMES.get(h as usize).copied().flatten() {
                    let flagged =
                        self.item_type == item_type::UPGRADE && self.item_flags & 0x0400_0000 != 0;
                    let target = if flagged {
                        id(name).and_then(|s| wrap(t::ATTACHES_FLAGGED, &s))
                    } else {
                        id(name)
                    };
                    self.say(2, 0, target.and_then(|s| wrap(t::ATTACHES_TO, &s)));
                }
            }
            0x25f => self.say(1, 2, id(t::IMPROVED_SALE)),
            0x260 => self.say(1, 2, id(t::HIGHLY_SALVAGEABLE)),
            0x261 => {
                if self.item_type == item_type::BOW
                    && let Some(s) = Self::name(static_entry(rows::TABLE_261, h))
                {
                    self.say(2, 0, wrap(t::TWO_HANDED_OF, &s));
                }
            }
            0x262 => self.say(1, 1, id(t::INFUSED)),
            0x263 => {
                if let Some(s) = static_entry(rows::TABLE_263, h).filter(|&v| v != NO_TEXT) {
                    self.say(2, 0, id(s));
                }
            }
            0x265 => self.signed_line(t::ATTRIB_ENERGY, hi_signed(code)),
            0x267 => {
                if let Some(template) = static_entry(rows::TABLE_267, l).filter(|&v| v != NO_TEXT) {
                    self.say(2, 1, coded(template, &[(tag::NUM1, Arg::Num(h))]));
                }
            }
            0x26b => self.signed_line(t::RECEIVED_PHYSICAL, hi_signed(code)),
            0x26c | 0x26d => {
                let (label, n) = if opcode(code) == 0x26c {
                    (t::ENERGY, l)
                } else {
                    (t::HEALTH, h)
                };
                if let Some(s) = self.ok(id(label)) {
                    self.per_piece(t::PLUS, &s, n);
                }
            }
            0x26e | 0x26f | 0x272 => {
                let (cond, list) = match opcode(code) {
                    0x26e => (t::MINIONS, rows::MINION_COUNTS),
                    0x26f => (t::SPIRITS, rows::SPIRIT_COUNTS),
                    _ => (t::RECHARGING_SKILLS, rows::MINION_COUNTS),
                };
                if let Some(s) = self.ok(id(t::ARMOR)) {
                    self.per_entry(&s, h, cond, None, static_list(list, 0));
                }
            }
            0x270 => {
                let armor = self.ok(id(t::ARMOR));
                for a in static_list(rows::ARMOR_ATTRIBUTES, NO_TEXT) {
                    if let Some(s) = armor.as_deref() {
                        self.say(1, 2, str_num(t::PLUS, s, h));
                    }
                    self.condition(id(a).and_then(|n| str_num(t::REQUIRES, &n, l)));
                    self.finalize();
                }
            }
            0x271 => {
                if let Some(kind) = Self::name(Some(skill_type_name(l)))
                    && let Some(s) = self.ok(id(t::ARMOR))
                {
                    self.per_entry(
                        &s,
                        h,
                        t::AFFECTED_BY_MORE,
                        Some(&kind),
                        static_list(rows::AFFECTED_COUNTS, 0),
                    );
                }
            }
            0x273 => {
                if let Some(health) = self.ok(id(t::HEALTH))
                    && let Some(s) = self.ok(id(t::ARMOR))
                {
                    self.per_entry(
                        &s,
                        h,
                        t::WHILE_BELOW_PERCENT,
                        Some(&health),
                        static_list(rows::HEALTH_PERCENTS, 0),
                    );
                }
            }
            0x274 => {
                self.condition_id(t::PER_SIGNET);
                self.modifier(t::PLUS, t::ARMOR, h);
            }
            0x275 | 0x286 => {
                if let Some(s) = Self::name(DAMAGE_TYPES.get(l as usize).copied()) {
                    self.per_piece(t::DAMAGE_RECEIVED_UP, &s, h);
                }
            }
            0x277 => {
                if l != NO_CONDITION && h != NO_CONDITION {
                    for (n, c) in [l, h].into_iter().enumerate() {
                        if n > 0 {
                            self.finalize();
                        }
                        self.condition_id(t::NON_STACKING);
                        if let Some(s) = Self::name(CONDITIONS.get(c as usize).copied()) {
                            self.say(1, 2, wrap(t::REDUCES, &s));
                        }
                    }
                }
            }
            0x278 => {
                if let Some(s) = self.tables.upgrade_text(code & 0x3ffff) {
                    self.say(2, 0, id(s));
                }
            }
            0x27a => {
                match attribute_group(self.requirement_attribute) {
                    Some(names) => {
                        for &name in names {
                            self.damage_requirement(l, h, name);
                        }
                    }
                    None => {
                        if let Some(name) = self.tables.attribute_name(self.requirement_attribute) {
                            self.damage_requirement(l, h, name);
                        }
                    }
                }
                self.flags &= !bit::PREFIX_ATTRIBUTE;
            }
            0x27b => {
                self.say(0, 1, id(t::ARMOR).and_then(|s| str_num(t::VALUE, &s, h)));
                self.requirement(self.requirement_attribute, self.requirement_rank);
            }
            0x27c => {
                let piece = Self::signed(t::ATTRIB_ENERGY, hi_signed(code), t::MINUS, t::PLUS);
                match attribute_group(self.requirement_attribute) {
                    Some(names) if self.requirement_attribute == 0x2d => {
                        for &name in names {
                            self.say(0, 1, piece.clone());
                            let rank = self.requirement_rank;
                            self.condition(id(name).and_then(|n| str_num(t::REQUIRES, &n, rank)));
                            self.flags |= bit::REQUIREMENT;
                            self.finalize();
                        }
                    }
                    _ => {
                        self.say(0, 1, piece);
                        self.requirement(self.requirement_attribute, self.requirement_rank);
                    }
                }
            }
            0x27d => {
                let piece = Self::signed(t::ATTRIB_HEALTH, hi_signed(code), t::MINUS, t::PLUS);
                self.say(0, 1, piece);
                self.requirement(self.requirement_attribute, self.requirement_rank);
            }
            0x27e => {
                // A skill rune: skill `code & 0xffff`, rank
                // `(code >> 16 & 3) + 1`. After an
                // inscription-slot rune with no text (`seen & 4`) and a rank
                // of 1–3, "<rank> <skill>" into the B affix.
                let rank = (code >> 16 & 3).wrapping_add(1);
                if seen & 4 != 0
                    && let Some(&word) =
                        RANKS.get(rank as usize).filter(|_| (1..=3).contains(&rank))
                    && let Some(name) = self.tables.skill(code & 0xffff).map(|r| r.name_id)
                {
                    self.write_b(AffixB::Ranked {
                        rank: word,
                        attribute: name,
                    });
                }
                self.skill_line(code & 0xffff, ((code & 0x3ffff) >> 16).wrapping_add(1));
            }
            0x27f => self.modifier(t::MINUS, t::RECEIVED_PHYSICAL, h),
            0x280 | 0x282 => {
                self.chance(h);
                let what = if opcode(code) == 0x280 {
                    t::CASTING_TIME
                } else {
                    t::SKILL_RECHARGE
                };
                if self.requirement_attribute == ATTRIBUTE_NONE {
                    self.say(
                        1,
                        2,
                        id(what).and_then(|w| wrap(t::HALVES_ITEM_ATTRIBUTE, &w)),
                    );
                } else if let Some(a) = attr(self, self.requirement_attribute) {
                    self.say(1, 2, id(what).and_then(|w| str_str(t::HALVES_OF, &w, &a)));
                }
            }
            0x281 => {
                self.signed_line(t::ARMOR, hi_signed(code));
                self.requirement(self.requirement_attribute, self.requirement_rank);
            }
            0x283 => {
                self.chance(h);
                let label = if self.requirement_attribute == ATTRIBUTE_NONE {
                    id(t::ITEMS_ATTRIBUTE)
                } else {
                    attr(self, self.requirement_attribute)
                };
                if let Some(s) = label {
                    self.say(1, 2, str_num(t::PLUS, &s, 1));
                }
            }
            0x284 => {
                let found = codes
                    .get(at.saturating_add(1)..)
                    .unwrap_or_default()
                    .iter()
                    .find(|&&c| opcode(c) == 0x21e);
                self.condition_id(t::STACKING);
                let label = match found {
                    Some(&c) => attr(self, hi(c)),
                    None => id(t::ITEMS_ATTRIBUTE),
                };
                if let Some(s) = label {
                    self.say(1, 2, str_num(t::PLUS, &s, l));
                }
            }
            0x285 => {
                if h != NO_CONDITION {
                    self.condition_id(t::STACKING);
                    if let Some(s) = Self::name(CONDITIONS.get(h as usize).copied()) {
                        self.say(1, 2, wrap(t::REDUCES, &s));
                    }
                }
            }
            0x289 => {
                let v = code & 0x3ffff;
                let v = (if v & 0x2_0000 != 0 {
                    v | 0xfffe_0000
                } else {
                    v
                })
                .cast_signed();
                self.signed_line(t::ATTRIB_HEALTH, v);
            }
            0x28a => {
                // After an inscription-slot rune, the profession
                // suffix of the attribute ("… of the Ranger").
                if seen & 4 != 0
                    && let Some(&(_, suffix)) = PROFESSION_SUFFIX.iter().find(|&&(a, _)| a == h)
                {
                    self.write_b(AffixB::Text(suffix));
                }
                self.condition_id(t::RANK_LOWER);
                if let Some(a) = attr(self, h) {
                    self.say(1, 2, str_num(t::VALUE, &a, l));
                }
            }
            _ => return false,
        }
        true
    }

    /// `(item flags & 0x1000_0010) != 0x10`: not a non-`PvP` unique.
    const fn takes_affix(&self) -> bool {
        self.item_flags & 0x1000_0010 != 0x10
    }

    /// The B affix writers' common test: only while the slot is empty and the
    /// item is not a non-`PvP` unique; the first writer keeps it.
    fn write_b(&mut self, b: AffixB) {
        if self.takes_affix() && self.affix_b.is_none() {
            self.affix_b = Some(b);
        }
    }

    /// `0x222` / `0x224` right after a `vs.` code 8 (the code before has opcode
    /// 8): the slaying name of the kind code 8 left (its `hi`), as the B affix.
    fn slaying(&mut self, codes: &[u32], at: usize) {
        let Some(&prev) = at.checked_sub(1).and_then(|i| codes.get(i)) else {
            return;
        };
        if opcode(prev) != 8 {
            return;
        }
        if let Some(&name) = SLAYING.get(hi(prev) as usize) {
            self.write_b(AffixB::Text(name));
        }
    }

    /// `Chance: n%` as a condition (`0x948` in `0x987`).
    fn chance(&mut self, n: u32) {
        self.condition(id(text::CHANCE).and_then(|s| str_num(text::VALUE_PERCENT, &s, n)));
    }

    /// "while Health is above/below n%" (`0x21a`/`0x227`/`0x230` above,
    /// the odd opcodes below).
    fn health_condition(&mut self, code: u32, n: u32) {
        let template = if matches!(opcode(code), 0x21a | 0x227 | 0x230) {
            text::WHILE_ABOVE_PERCENT
        } else {
            text::WHILE_BELOW_PERCENT
        };
        self.condition(id(text::HEALTH).and_then(|s| str_num(template, &s, n)));
    }

    /// The skill's name text.
    fn skill_name(&self, skill: u32) -> Option<Vec<u16>> {
        self.tables.skill(skill).and_then(|r| id(r.name_id))
    }

    /// The description: the groups, then the buffers joined.
    fn compose(mut self, item: &Item, compose_flags: u32, count: u32) -> Option<WireText> {
        let high = item.high.as_ref()?;
        let codes = high.codes.as_slice();
        // No selling price is kept (module docs).
        let extra = 0;
        self.pre_process(compose_flags, codes, extra);
        self.process_groups(codes);
        self.post_process(count, compose_flags, item.data.value, extra);
        if self.broken {
            return None;
        }
        let [mut first, second, third] = self.out;
        for buffer in [second, third] {
            if !buffer.is_empty() {
                if !first.is_empty()
                    && let Some(lb) = id(text::LINE_BREAK)
                {
                    first.cat(lb);
                }
                first.cat(buffer.0);
            }
        }
        (!first.is_empty()).then(|| WireText::from_wire(first.0))
    }
}

/// What the composer does with one code (the item readout, `super::readout`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CodeUse {
    /// Not looked at: its top two bits are set, or bit `0x4_0000`.
    Skipped,
    /// Read: a rune, the requirement, or an arm of the switch.
    Read,
    /// The switch has no arm for it.
    Unknown,
}

/// What the composer does with `code` on `item`.
pub(super) fn code_use(item: &Item, code: u32) -> CodeUse {
    if code >> 30 == 3 || code & 0x4_0000 != 0 {
        return CodeUse::Skipped;
    }
    let mut c = Composer::new(item, flag::ALL, 0, &NoTables);
    c.flags |= bit::TYPE_LINE;
    if matches!(opcode(code), 7 | 0x253 | REQUIREMENT_OP) || c.arm(&[code], 0, code, 0) {
        CodeUse::Read
    } else {
        CodeUse::Unknown
    }
}

/// The rarity colour a colour-2 statement takes.
const fn rarity_colour(item_flags: u32) -> u32 {
    if item_flags & item_flag::UNIQUE != 0 {
        if item_flags & item_flag::UNIQUE_PVP != 0 {
            7
        } else {
            6
        }
    } else if item_flags & item_flag::UNCOMMON != 0 {
        4
    } else if item_flags & item_flag::RARE != 0 {
        5
    } else {
        3
    }
}

/// The item's coded description;
/// `None` without high detail or when nothing is written. The cached form
/// (module docs) composes with level 0 and flags `0xff`.
#[must_use]
pub fn coded_description(
    item: &Item,
    flags: u32,
    quantity: u16,
    level: u32,
    tables: &dyn ItemTables,
) -> Option<WireText> {
    let (compose_flags, level) = if flags & flag::CACHED == flag::CACHED && quantity == 0 {
        (flag::ALL, 0)
    } else {
        (flags, level)
    };
    // The count: the quantity, else the item's count (`Item::quantity`, which a
    // `313` keeps current; the detail's count is only its first).
    let count = if quantity == 0 {
        item.quantity
    } else {
        quantity
    };
    let desc = Composer::new(item, compose_flags, level, tables).compose(
        item,
        compose_flags,
        u32::from(count),
    );
    // `flags & 4`'s custom name tail: not kept (module docs).
    if flags & flag::DEDICATED != 0 && item.data.flags & item_flag::DEDICATED != 0 {
        let tail = id(text::DEDICATED)?;
        let units = match desc {
            Some(d) => cat(&cat(d.units(), &id(text::LINE_BREAK)?), &tail),
            None => tail,
        };
        return Some(WireText::from_wire(units));
    }
    desc
}

/// Whether the composer sets the blue bit, for the tests of
/// [`super::enhanced`].
#[cfg(test)]
fn composer_blue(item: &Item, tables: &dyn ItemTables) -> bool {
    let mut c = Composer::new(item, flag::ALL, 0, tables);
    let Some(high) = item.high.as_ref() else {
        return false;
    };
    c.pre_process(flag::ALL, &high.codes, 0);
    c.process_groups(&high.codes);
    c.flags & bit::BLUE != 0
}

#[cfg(test)]
mod tests;
