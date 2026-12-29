//! The skill list's eight groupings: each maps a skill to `(code, sortKey,
//! name, entrySort)`. The groups order by the sort key, then the string compare
//! of the names; every grouping's entry sort is the one name sort.
//!
//! | Method | code | sort key | name |
//! |---|---|---|---|
//! | 0 attribute | attribute / title + `0x34` / `0x33` | kind 0 / 1 / 2 | attribute, title, `0x376` |
//! | 1 chapter | campaign | = code | `0x378` / the campaign name |
//! | 2 cost | `0x20000` + energy / `0x10000` + strikes / 0 | = code | `0xe624` / `0xe623` / `0x37c`, `%num1%` |
//! | 3 elite | not elite | = code | `0xe9dd` / `0xe9de` |
//! | 4 profession | profession | category 0–4 | — |
//! | 5 recharge | recharge | = code | `0xe625` / `0xe626` / `0xe627 {n}` |
//! | 6 skill type | type, its split, `0xb` | 0 | The skill type's base text |
//! | 7 warm-up | activation · 1000 | = code | `0xe628` / `0xe629 {mixed}` |

use crate::guild_window::{Arg, coded};
use crate::skill::{
    ATTRIBUTE_NONE, DescribeContext, SkillData, SkillFlags, SkillRecord, SkillType, TITLE_NONE,
    TYPE_TEXT_MISSING, skill_type_text_id,
};
use crate::skillbar::view::mixed_quarters;

/// The skill list's sort method (pref `0x11`), the grouping functions' order.
///
pub mod sort {
    /// By attribute.
    pub const ATTRIBUTE: u32 = 0;
    /// By chapter (campaign).
    pub const CHAPTER: u32 = 1;
    /// By cost.
    pub const COST: u32 = 2;
    /// By elite status.
    pub const ELITE: u32 = 3;
    /// By profession.
    pub const PROFESSION: u32 = 4;
    /// By recharge.
    pub const RECHARGE: u32 = 5;
    /// By skill type.
    pub const SKILL_TYPE: u32 = 6;
    /// By warm-up (activation).
    pub const WARMUP: u32 = 7;
}

/// The attribute grouping's no-attribute code (attribute `0x33`, the attribute
/// count); the attributes' codes are below it.
pub const NO_ATTRIBUTE_CODE: u32 = 0x33;
/// A title group's code is the title plus this.
const TITLE_CODE_BASE: u32 = 0x34;
/// The attribute grouping's kinds (its sort key).
const KIND_ATTRIBUTE: u32 = 0;
const KIND_TITLE: u32 = 1;
const KIND_NONE: u32 = 2;

/// The group names' string ids.
pub mod text {
    /// The no-attribute group (the encoding `(0x376)`).
    pub const NO_ATTRIBUTE: u32 = 0x376;
    /// The core chapter (campaign 0).
    pub const CORE_CHAPTER: u32 = 0x378;
    /// The encoding `(0xe624, 1, energy)`.
    pub const ENERGY_COST: u32 = 0xe624;
    /// The encoding `(0xe623, 1, strikes)`.
    pub const ADRENALINE_COST: u32 = 0xe623;
    /// The encoding `(0x37c, 1, 0)`: neither.
    pub const NO_COST: u32 = 0x37c;
    /// Elite (`0xe9de - 1`).
    pub const ELITE: u32 = 0xe9dd;
    /// Not elite.
    pub const NOT_ELITE: u32 = 0xe9de;
    /// Recharge 0.
    pub const NO_RECHARGE_TIME: u32 = 0xe625;
    /// Recharge `0x7fffffff` (none).
    pub const NEVER_RECHARGES: u32 = 0xe626;
    /// The encoding `(0xe627, 1, seconds)`.
    pub const RECHARGE_SECONDS: u32 = 0xe627;
    /// Activation 0.
    pub const NO_WARMUP: u32 = 0xe628;
    /// The encoding `(0xe629, 10, mixed_number(v))` (the skill text's mixed number).
    pub const WARMUP_SECONDS: u32 = 0xe629;
    /// The profession categories' names, by category row (row 4 takes the
    /// profession's name as `%str1%`).
    pub const PROFESSION_CATEGORY: [u32; 5] = [0xe1da, 0xe1dc, 0xe1de, 0xe1db, 0xe1dd];
    /// Each chapter's campaign name, by chapter (7 chapters).
    pub const CAMPAIGN: [u32; 7] = [0x869, 0x86b, 0x9fdc, 0x9fde, 0xe229, 0x1_1b82, 0x1_8f05];
    /// The mixed number's whole part, the encoding `(4, 1, n)`.
    pub const NUMBER: u32 = 4;
    /// … its empty whole part, the encoding `(1)`.
    pub const EMPTY: u32 = 1;
    /// … its fraction, the encoding concat `(…, 8, 7, glyph)`.
    pub const FRACTION: u32 = 8;
}

/// The mixed number's glyphs by quarter.
const QUARTER_GLYPHS: [Option<u16>; 4] = [None, Some(0xBC), Some(0xBD), Some(0xBE)];

/// The string encoder's `%num1%` tag.
const NUM1: u8 = 1;
/// A literal `%str1%`.
const LITERAL1: u8 = 7;
/// A coded `%str1%`.
const CODED1: u8 = 10;

/// A group's name as its grouping function encodes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GroupName {
    /// The encoding `(id)`.
    Id(u32),
    /// The encoding `(id, 1, num)`.
    Numbered {
        /// The template.
        id: u32,
        /// `%num1%`.
        num: u32,
    },
    /// The encoding `(id, 10, encode(inner))`.
    Nested {
        /// The template.
        id: u32,
        /// `%str1%`'s string.
        inner: u32,
    },
    /// The encoding `(id, 10, mixed_number(v))` with `v` in
    /// quarters ([`mixed_quarters`]).
    Mixed {
        /// The template.
        id: u32,
        /// The whole seconds.
        whole: u32,
        /// The quarter, `0..4`.
        quarter: u32,
    },
}

impl GroupName {
    /// The name's template (a placeholder until a composed name lands).
    #[must_use]
    pub const fn id(self) -> u32 {
        match self {
            Self::Id(id)
            | Self::Numbered { id, .. }
            | Self::Nested { id, .. }
            | Self::Mixed { id, .. } => id,
        }
    }

    /// The name as coded units, terminated; `None` when they do not
    /// validate.
    #[must_use]
    pub fn units(self) -> Option<Vec<u16>> {
        match self {
            Self::Id(id) => coded(id, &[]),
            Self::Numbered { id, num } => coded(id, &[(NUM1, Arg::Num(num))]),
            Self::Nested { id, inner } => coded(id, &[(CODED1, Arg::Table(inner))]),
            Self::Mixed { id, whole, quarter } => {
                let mixed = mixed_number(whole, quarter)?;
                coded(id, &[(CODED1, Arg::Coded(&mixed))])
            }
        }
    }

    /// A list group's header around this name: `encode(heading, 10,
    /// name, 1, count)`.
    #[must_use]
    pub fn heading_units(self, heading: u32, count: u32) -> Option<Vec<u16>> {
        let name = self.units()?;
        coded(
            heading,
            &[(CODED1, Arg::Coded(&name)), (NUM1, Arg::Num(count))],
        )
    }
}

/// The mixed number: the encoding `(4, 1, whole)` (the encoding `(1)` for 0),
/// then the quarter's glyph as the encoding concat `(…, 8, 7, glyph)`.
fn mixed_number(whole: u32, quarter: u32) -> Option<Vec<u16>> {
    let mut units = if whole == 0 {
        coded(text::EMPTY, &[])?
    } else {
        coded(text::NUMBER, &[(NUM1, Arg::Num(whole))])?
    };
    let glyph = usize::try_from(quarter)
        .ok()
        .and_then(|q| QUARTER_GLYPHS.get(q).copied())
        .flatten();
    if let Some(glyph) = glyph {
        let tail = coded(text::FRACTION, &[(LITERAL1, Arg::Literal(&[glyph]))])?;
        units.pop();
        units.push(eden_text::CONCAT_CODED);
        units.extend(tail);
    }
    Some(units)
}

/// The list's agent and its professions (the agent's primary /
/// secondary profession).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Owner {
    /// The agent (0: none).
    pub agent: u32,
    /// The primary profession.
    pub primary: u8,
    /// The secondary profession.
    pub secondary: u8,
}

/// One skill's group under a grouping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grouping {
    /// The group's code (its identity).
    pub code: u32,
    /// The sort key.
    pub sort_key: u32,
    /// The name.
    pub name: GroupName,
}

/// The grouping for `sort` (Eden groups an unknown method by attribute).
#[must_use]
pub fn group(
    data: &SkillData,
    r: &SkillRecord,
    sort: u32,
    who: Owner,
    ctx: DescribeContext,
) -> Grouping {
    match sort {
        sort::CHAPTER => by_chapter(r),
        sort::COST => by_cost(data, r),
        sort::ELITE => by_elite(r),
        sort::PROFESSION => by_profession(r, who),
        sort::RECHARGE => by_recharge(r),
        sort::SKILL_TYPE => by_skill_type(r, ctx),
        sort::WARMUP => by_warmup(r),
        _ => by_attribute(data, r),
    }
}

/// Grouping by attribute: the attribute, else the title + `0x34`, else `0x33`;
/// the key is the kind.
fn by_attribute(data: &SkillData, r: &SkillRecord) -> Grouping {
    if r.attribute != ATTRIBUTE_NONE {
        Grouping {
            code: u32::from(r.attribute),
            sort_key: KIND_ATTRIBUTE,
            name: GroupName::Id(
                data.attribute_name_id(r.attribute)
                    .unwrap_or(text::NO_ATTRIBUTE),
            ),
        }
    } else if r.title != TITLE_NONE {
        Grouping {
            code: u32::from(r.title).saturating_add(TITLE_CODE_BASE),
            sort_key: KIND_TITLE,
            name: GroupName::Id(data.title_name_id(r.title).unwrap_or(text::NO_ATTRIBUTE)),
        }
    } else {
        Grouping {
            code: NO_ATTRIBUTE_CODE,
            sort_key: KIND_NONE,
            name: GroupName::Id(text::NO_ATTRIBUTE),
        }
    }
}

/// Grouping by chapter: the campaign (below 6); 0 is `0x378`.
fn by_chapter(r: &SkillRecord) -> Grouping {
    let name = if r.campaign == 0 {
        text::CORE_CHAPTER
    } else {
        usize::try_from(r.campaign)
            .ok()
            .and_then(|c| text::CAMPAIGN.get(c).copied())
            .unwrap_or(TYPE_TEXT_MISSING)
    };
    Grouping {
        code: r.campaign,
        sort_key: r.campaign,
        name: GroupName::Id(name),
    }
}

/// Grouping by cost: the energy, else the adrenaline strikes (`ceil(adrenaline
/// / 25)`), else none.
fn by_cost(data: &SkillData, r: &SkillRecord) -> Grouping {
    /// The energy groups' code base.
    const ENERGY_BASE: u32 = 0x2_0000;
    /// The adrenaline groups' code base.
    const ADRENALINE_BASE: u32 = 0x1_0000;
    /// Adrenaline per strike (rounded up).
    const PER_STRIKE: u32 = 25;
    let energy = data.energy_cost(r.id).unwrap_or(0);
    let adrenaline = r.adrenaline & u32::from(u16::MAX);
    let (code, id, num) = if energy != 0 {
        (
            ENERGY_BASE.saturating_add(energy),
            text::ENERGY_COST,
            energy,
        )
    } else if adrenaline != 0 {
        let strikes = adrenaline.div_ceil(PER_STRIKE);
        (
            ADRENALINE_BASE.saturating_add(strikes),
            text::ADRENALINE_COST,
            strikes,
        )
    } else {
        (0, text::NO_COST, 0)
    };
    Grouping {
        code,
        sort_key: code,
        name: GroupName::Numbered { id, num },
    }
}

/// Grouping by elite status: `~(flags >> 2) & 1`, elite first.
fn by_elite(r: &SkillRecord) -> Grouping {
    let elite = r.flags.has(SkillFlags::ELITE);
    let code = u32::from(!elite);
    Grouping {
        code,
        sort_key: code,
        name: GroupName::Id(if elite { text::ELITE } else { text::NOT_ELITE }),
    }
}

/// Grouping by profession: code = the profession; the key is its category — 0
/// none, 4 without an agent, 1 the primary, 2 the secondary, 3 another.
fn by_profession(r: &SkillRecord, who: Owner) -> Grouping {
    /// No profession.
    const NONE: u32 = 0;
    const PRIMARY: u32 = 1;
    const SECONDARY: u32 = 2;
    const OTHER: u32 = 3;
    /// No agent: named after the profession.
    const NO_AGENT: u32 = 4;
    let p = r.profession;
    let category = if p == 0 {
        NONE
    } else if who.agent == 0 {
        NO_AGENT
    } else if p == who.primary {
        PRIMARY
    } else if p == who.secondary {
        SECONDARY
    } else {
        OTHER
    };
    let id = usize::try_from(category)
        .ok()
        .and_then(|c| text::PROFESSION_CATEGORY.get(c).copied())
        .unwrap_or(TYPE_TEXT_MISSING);
    let name = if category == NO_AGENT {
        GroupName::Nested {
            id,
            inner: crate::labels::profession_string_id(p).unwrap_or(TYPE_TEXT_MISSING),
        }
    } else {
        GroupName::Id(id)
    };
    Grouping {
        code: u32::from(p),
        sort_key: category,
        name,
    }
}

/// The skill grouping by recharge: the recharge in seconds.
fn by_recharge(r: &SkillRecord) -> Grouping {
    /// The "never" recharge.
    const NEVER: u32 = 0x7fff_ffff;
    let name = match r.recharge {
        0 => GroupName::Numbered {
            id: text::NO_RECHARGE_TIME,
            num: 0,
        },
        NEVER => GroupName::Numbered {
            id: text::NEVER_RECHARGES,
            num: 0,
        },
        n => GroupName::Numbered {
            id: text::RECHARGE_SECONDS,
            num: n,
        },
    };
    Grouping {
        code: r.recharge,
        sort_key: r.recharge,
        name,
    }
}

/// Grouping by skill type: code `(hi << 28) + (mid << 16) + (type << 8) + lo`
/// (the client's): `hi` 4 (an attack's combo), `mid` 0 (an enchantment's
/// `0x80_0000` flag, an attack's `attackCompat`), type 16 as 10, `lo` `0xb` (a
/// ritual's profession); key 0, the name the encoding `(skill_type_text(skill,
/// 1))`.
fn by_skill_type(r: &SkillRecord, ctx: DescribeContext) -> Grouping {
    /// `hi` by default.
    const HI: u32 = 4;
    /// `lo` by default.
    const LO: u32 = 0xb;
    let ty = r.skill_type;
    let (mut hi, mut mid, mut lo, mut kind) = (HI, 0u32, LO, ty.0);
    if ty == SkillType::SKILL2 {
        kind = SkillType::SKILL.0;
    } else if ty == SkillType::ENCHANTMENT {
        mid = u32::from(r.flags.has(SkillFlags::ALT_ENCHANTMENT_LINE));
    } else if ty == SkillType::ATTACK {
        mid = r.attack_compat;
        hi = u32::from(r.combo);
    } else if ty == SkillType::RITUAL {
        lo = u32::from(r.profession);
    }
    let code = hi
        .wrapping_shl(28)
        .wrapping_add(mid.wrapping_shl(16))
        .wrapping_add(kind.wrapping_shl(8))
        .wrapping_add(lo);
    Grouping {
        code,
        sort_key: 0,
        name: GroupName::Id(skill_type_text_id(r, true, ctx).unwrap_or(TYPE_TEXT_MISSING)),
    }
}

/// Grouping by warmup time: `v` = the activation, code = key = the
/// float-to-unsigned of `v * 1000`.
fn by_warmup(r: &SkillRecord) -> Grouping {
    /// Milliseconds per second (`v * 1000.0`).
    const MS: f32 = 1000.0;
    let v = r.activation;
    let code = eden_compat::table_math::f32_to_u32(v * MS);
    let name = match mixed_quarters(v) {
        Some((whole, quarter)) => GroupName::Mixed {
            id: text::WARMUP_SECONDS,
            whole,
            quarter,
        },
        None => GroupName::Id(text::NO_WARMUP),
    };
    Grouping {
        code,
        sort_key: code,
        name,
    }
}

#[cfg(test)]
mod tests;
