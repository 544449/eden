//! The skill description: the client's description encoder
//! and the type line it calls — **the one assembler**
//! every surface goes through.
//!
//! Where the client stops, Eden returns a [`DescribeError`].

use eden_text::CodedString;

use super::param::encode_skill_param;
use super::record::{ATTRIBUTE_NONE, SkillFlags, SkillRecord, SkillType};
use super::text::{CODED1, CODED2, CODED3, coded, encode};
use super::{SkillData, SkillId};

/// The encoding `(1)`: the empty string (no attribute line).
pub const EMPTY_STRING: u32 = 1;
/// `0x36c`: `%str1%` type line, `%str2%` body, `%str3%` attribute line.
pub const TYPE_BODY_ATTRIBUTE: u32 = 0x36c;
/// `0x36d`: `%str1%` body, `%str2%` attribute line (no type line).
pub const BODY_ATTRIBUTE: u32 = 0x36d;
/// `0x36e`: the attribute line, `%str1%` the attribute's name.
pub const ATTRIBUTE_LINE: u32 = 0x36e;
/// `0x17da6`: the title line of a title-scaled skill, `%str1%` the title's name.
pub const TITLE_LINE: u32 = 0x17da6;

/// The "no type line" id (types 17/18, a disguise in a costume mission): the
/// caller then uses [`BODY_ATTRIBUTE`].
pub const TYPE_TEXT_NONE: u32 = 1;
/// The type line's fallback for a type that has no string.
pub const TYPE_TEXT_MISSING: u32 = 3;

/// The rank a range description runs to for an attribute skill.
pub const RANGE_TOP_ATTRIBUTE: u32 = 12;
/// … for a title-scaled skill.
pub const RANGE_TOP_TITLE: u32 = 15;

/// The client state the description reads besides the skill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DescribeContext {
    /// Pref flag `0x32`, concise skill descriptions. **The type line reads the pref
    /// itself**, not the `concise` argument: without it, touch and half-range are
    /// dropped from the type line (the full text says them).
    pub concise_pref: bool,
    /// In a costume mission a disguise gets no type line.
    pub costume_mission: bool,
}

/// Why no description: the client would have stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DescribeError {
    /// The skill id is past the table.
    #[error("{0:?} is past this exe's skill table")]
    UnknownSkill(SkillId),
    /// The attribute has no table row.
    #[error("{skill:?}: attribute {attribute} has no attribute table row")]
    NoAttribute {
        /// The skill.
        skill: SkillId,
        /// Its attribute id.
        attribute: u8,
    },
    /// The title has no table row.
    #[error("{skill:?}: title {title} has no title table row")]
    NoTitle {
        /// The skill.
        skill: SkillId,
        /// Its title id.
        title: u8,
    },
    /// The type line refuses a flag its type cannot carry.
    #[error("{skill:?}: the type line is refused: {reason}")]
    TypeLine {
        /// The skill.
        skill: SkillId,
        /// Why.
        reason: &'static str,
    },
}

/// The body every skill surface shows. `concise` picks the concise text over the full
/// one and nothing else.
///
/// # Errors
///
/// [`DescribeError`]: each is a case the client stops on.
pub fn encode_skill_description(
    data: &SkillData,
    skill: SkillId,
    rank_a: u32,
    rank_b: u32,
    concise: bool,
    ctx: DescribeContext,
) -> Result<CodedString, DescribeError> {
    let rec = data.get(skill).ok_or(DescribeError::UnknownSkill(skill))?;
    let param = |p: super::ParamPair| encode_skill_param(p.at_rank0, p.at_rank15, rank_a, rank_b);
    let (p1, p2, p3) = (param(rec.param1), param(rec.param2), param(rec.param3));
    let attribute_line = if rec.is_title_scaled() {
        let name = data
            .title_name_id(rec.title)
            .ok_or(DescribeError::NoTitle {
                skill,
                title: rec.title,
            })?;
        encode(TITLE_LINE, vec![coded(CODED1, encode(name, Vec::new()))])
    } else if rec.attribute != ATTRIBUTE_NONE && rec.skill_type != SkillType::CONDITION {
        let name = data
            .attribute_name_id(rec.attribute)
            .ok_or(DescribeError::NoAttribute {
                skill,
                attribute: rec.attribute,
            })?;
        encode(
            ATTRIBUTE_LINE,
            vec![coded(CODED1, encode(name, Vec::new()))],
        )
    } else {
        encode(EMPTY_STRING, Vec::new())
    };
    let text_id = if concise {
        rec.concise_id
    } else {
        rec.description_id
    };
    let body = encode(
        text_id,
        vec![coded(CODED1, p1), coded(CODED2, p2), coded(CODED3, p3)],
    );
    let type_text = skill_type_text_id(rec, false, ctx)?;
    Ok(if type_text == TYPE_TEXT_NONE {
        encode(
            BODY_ATTRIBUTE,
            vec![coded(CODED1, body), coded(CODED2, attribute_line)],
        )
    } else {
        encode(
            TYPE_BODY_ATTRIBUTE,
            vec![
                coded(CODED1, encode(type_text, Vec::new())),
                coded(CODED2, body),
                coded(CODED3, attribute_line),
            ],
        )
    })
}

/// With no character context, so the numbers are ranges over [`range_ranks`];
/// concise per the pref.
///
/// # Errors
///
/// As [`encode_skill_description`].
pub fn describe_range(
    data: &SkillData,
    skill: SkillId,
    ctx: DescribeContext,
) -> Result<CodedString, DescribeError> {
    let rec = data.get(skill).ok_or(DescribeError::UnknownSkill(skill))?;
    let (a, b) = range_ranks(rec);
    encode_skill_description(data, skill, a, b, ctx.concise_pref, ctx)
}

/// One rank, concise per the pref.
///
/// # Errors
///
/// As [`encode_skill_description`].
pub fn describe_at_rank(
    data: &SkillData,
    skill: SkillId,
    rank: u32,
    ctx: DescribeContext,
) -> Result<CodedString, DescribeError> {
    encode_skill_description(data, skill, rank, rank, ctx.concise_pref, ctx)
}

/// Forced verbosity: ranges, `concise` given. The type line still reads the
/// pref.
///
/// # Errors
///
/// As [`encode_skill_description`].
pub fn describe_forced(
    data: &SkillData,
    skill: SkillId,
    concise: bool,
    ctx: DescribeContext,
) -> Result<CodedString, DescribeError> {
    let rec = data.get(skill).ok_or(DescribeError::UnknownSkill(skill))?;
    let (a, b) = range_ranks(rec);
    encode_skill_description(data, skill, a, b, concise, ctx)
}

/// Which client wrapper a description is: the three differ only in the ranks
/// and the `concise` they pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DescriptionKind {
    /// [`describe_range`].
    Range,
    /// [`describe_at_rank`].
    AtRank(u32),
    /// [`describe_forced`].
    Forced {
        /// The `concise` it forces.
        concise: bool,
    },
}

/// One description request, by value: what a UI surface holds and what
/// `ui_strings::StringKey::Description` carries. It names the inputs, never
/// a built string, so the only text that can reach markup is the tree
/// [`DescriptionKey::encode`] builds from the exe's tables and the client's
/// own literals.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DescriptionKey {
    /// The skill.
    pub skill: SkillId,
    /// The wrapper.
    pub kind: DescriptionKind,
    /// The pref and mission state it reads.
    pub ctx: DescribeContext,
}

impl DescriptionKey {
    /// The description, through the wrapper [`DescriptionKey::kind`] names.
    ///
    /// # Errors
    ///
    /// As [`encode_skill_description`].
    pub fn encode(&self, data: &SkillData) -> Result<CodedString, DescribeError> {
        match self.kind {
            DescriptionKind::Range => describe_range(data, self.skill, self.ctx),
            DescriptionKind::AtRank(rank) => describe_at_rank(data, self.skill, rank, self.ctx),
            DescriptionKind::Forced { concise } => {
                describe_forced(data, self.skill, concise, self.ctx)
            }
        }
    }
}

/// The ranks a context-free description spans: `(0, 12)`, or `(0, 15)` for a
/// title-scaled skill.
#[must_use]
pub const fn range_ranks(rec: &SkillRecord) -> (u32, u32) {
    if rec.is_title_scaled() {
        (0, RANGE_TOP_TITLE)
    } else {
        (0, RANGE_TOP_ATTRIBUTE)
    }
}

/// The rank the agent's skill is described at. A title-scaled skill:
/// `title_rank` of its title (`crate::titles::TitleBook::skill_rank`; 0 for a
/// hero). An attribute skill: the agent's level in it, negative → 0. Neither:
/// 0. Only the one the skill scales with is asked.
pub fn attributed_power_level(
    rec: &SkillRecord,
    attribute_level: impl FnOnce(u8) -> i32,
    title_rank: impl FnOnce(u8) -> u32,
) -> u32 {
    if rec.is_title_scaled() {
        title_rank(rec.title)
    } else if rec.attribute == ATTRIBUTE_NONE {
        0
    } else {
        attribute_level(rec.attribute).max(0).cast_unsigned()
    }
}

// ---------------------------------------------------------------------------
// skill_type_text
// ---------------------------------------------------------------------------

/// One type's line ids: `[normal, elite]` per variant. A variant that is
/// `None` is a flag the type cannot carry (the client refuses it).
#[derive(Clone, Copy)]
struct Line {
    normal: u32,
    elite: Option<u32>,
    touch: Option<[u32; 2]>,
    half: Option<[u32; 2]>,
}

/// Elite allowed, no variants (touch and half-range are refused).
const fn plain(normal: u32, elite: u32) -> Line {
    Line {
        normal,
        elite: Some(elite),
        touch: None,
        half: None,
    }
}

/// No elite, no variants.
const fn single(normal: u32) -> Line {
    Line {
        normal,
        elite: None,
        touch: None,
        half: None,
    }
}

/// Both variants; touch with half-range is refused.
const fn varied(normal: u32, elite: u32, touch: [u32; 2], half: [u32; 2]) -> Line {
    Line {
        normal,
        elite: Some(elite),
        touch: Some(touch),
        half: Some(half),
    }
}

/// The type line's table, `None` = the default arm.
const fn type_line(ty: SkillType) -> Option<Line> {
    Some(match ty {
        SkillType::BOUNTY => single(0x84f4),
        SkillType::SCROLL => single(0x3a3),
        SkillType::STANCE => plain(0x3bc, 0x3bd),
        SkillType::HEX => varied(0x3b4, 0x3b5, [0xfd7b, 0xfd79], [0xfd7a, 0x11929]),
        SkillType::SPELL => varied(0x3b2, 0x3b3, [0xfd78, 0xfd76], [0xfd77, 0x11928]),
        SkillType::SIGNET => varied(0x3a8, 0x3a9, [0xfd75, 0xfd74], [0x14383, 0x14382]),
        SkillType::CONDITION => plain(0x3ac, 0x3ad),
        SkillType::WELL => plain(0x7de0, 0x7de1),
        SkillType::SKILL => varied(0x3c0, 0x3c1, [0xfd7f, 0xfd7e], [0x1192b, 0x1192a]),
        SkillType::WARD => plain(0x7dde, 0x7ddf),
        SkillType::GLYPH => plain(0x3b8, 0x3b9),
        SkillType::TITLE => single(0xcc13),
        SkillType::SHOUT => plain(0x3b0, 0x3b1),
        SkillType::SKILL2 => plain(0x3ae, 0x3af),
        SkillType::PREPARATION => plain(0x39b, 0x39c),
        SkillType::PET_ATTACK => plain(0x3aa, 0x3ab),
        SkillType::TRAP => plain(0x3be, 0x3bf),
        SkillType::ENVIRONMENTAL_TRAP => single(0x7ddb),
        SkillType::ITEM_SPELL => plain(0x7ddc, 0x7ddd),
        SkillType::WEAPON_SPELL => plain(0x3ba, 0x3bb),
        SkillType::FORM => plain(0x97cf, 0x9b31),
        SkillType::CHANT => plain(0x8e1e, 0x8e1f),
        SkillType::ECHO_REFRAIN => plain(0x4812, 0x4813),
        SkillType::DISGUISE => single(0xca3d),
        _ => return None,
    })
}

/// The attack type line's table `(weapon class, combo, flags)`: an attack's
/// line by its weapon class and the combo state it provides.
const fn attack_line(compat: u32, combo: u8) -> Option<Line> {
    /// Weapon class values.
    const AXE: u32 = 0x01;
    const BOW: u32 = 0x02;
    const DAGGER: u32 = 0x08;
    const HAMMER: u32 = 0x10;
    const SCYTHE: u32 = 0x20;
    const SPEAR: u32 = 0x40;
    const RANGED: u32 = 0x46;
    const SWORD: u32 = 0x80;
    const MELEE: u32 = 0xb9;
    const ANY: u32 = 0xff;
    /// Combo states: none, lead, off-hand, dual.
    const NONE: u8 = 0;
    const LEAD: u8 = 1;
    const OFF_HAND: u8 = 2;
    const DUAL: u8 = 3;
    Some(match (compat, combo) {
        (AXE, NONE) => plain(0x391, 0x392),
        (BOW, NONE) => Line {
            normal: 0x393,
            elite: Some(0x394),
            touch: None,
            half: Some([0xfd73, 0x11925]),
        },
        (HAMMER, NONE) => plain(0x395, 0x396),
        (SCYTHE, NONE) => plain(0x8f16, 0x8f17),
        (SPEAR, NONE) => Line {
            normal: 0x8f18,
            elite: Some(0x8f19),
            touch: Some([0x11927, 0x11926]),
            half: None,
        },
        (RANGED, NONE) => plain(0x9f01, 0x9f02),
        (SWORD, NONE) => plain(0x399, 0x39a),
        (MELEE, NONE | LEAD | OFF_HAND | DUAL) => plain(0x397, 0x398),
        (ANY, NONE) => plain(0x38f, 0x390),
        (DAGGER, LEAD) => plain(0x39f, 0x3a0),
        (DAGGER, OFF_HAND) => plain(0x3a1, 0x3a2),
        (DAGGER, DUAL) => plain(0x39d, 0x39e),
        _ => return None,
    })
}

/// A [`Line`] for `flags`, or why it is refused.
fn pick(line: Line, flags: SkillFlags) -> Result<u32, &'static str> {
    let elite = flags.has(SkillFlags::ELITE);
    let touch = flags.has(SkillFlags::TOUCH);
    let half = flags.has(SkillFlags::HALF_RANGE);
    if elite && line.elite.is_none() {
        return Err("the type has no elite line");
    }
    if touch && line.touch.is_none() {
        return Err("the type has no touch line");
    }
    if half && line.half.is_none() {
        return Err("the type has no half-range line");
    }
    if touch && half {
        return Err("touch and half range together");
    }
    let by_elite = |[normal, elite_id]: [u32; 2]| if elite { elite_id } else { normal };
    Ok(match (line.touch, line.half, line.elite) {
        (Some(ids), _, _) if touch => by_elite(ids),
        (_, Some(ids), _) if half => by_elite(ids),
        (_, _, Some(elite_id)) if elite => elite_id,
        _ => line.normal,
    })
}

/// The type line's string id, [`TYPE_TEXT_NONE`] for none,
/// [`TYPE_TEXT_MISSING`] for a type with no string. `strip` drops elite, touch
/// and half-range first; the description passes `false`.
///
/// # Errors
///
/// [`DescribeError::TypeLine`] where the client stops.
pub fn skill_type_text_id(
    rec: &SkillRecord,
    strip: bool,
    ctx: DescribeContext,
) -> Result<u32, DescribeError> {
    /// The bits `strip` drops.
    const STRIPPED: u32 = SkillFlags::TOUCH | SkillFlags::ELITE | SkillFlags::HALF_RANGE;
    /// The bits dropped without the concise pref.
    const VERBOSE_ONLY: u32 = SkillFlags::TOUCH | SkillFlags::HALF_RANGE;
    /// The ritual title id that has its own line.
    const RITUAL_TITLE: u8 = 0x28;
    /// The professions with a ritual line of their own: 2 and 8.
    const RITUAL_PROFESSION_A: u8 = 2;
    const RITUAL_PROFESSION_B: u8 = 8;

    let ty = rec.skill_type;
    if ty == SkillType::PASSIVE
        || ty == SkillType::ENVIRONMENTAL
        || (ty == SkillType::DISGUISE && ctx.costume_mission)
    {
        return Ok(TYPE_TEXT_NONE);
    }
    let mut bits = rec.flags.0;
    if strip {
        bits &= !STRIPPED;
    }
    if !ctx.concise_pref {
        bits &= !VERBOSE_ONLY;
    }
    let flags = SkillFlags(bits);
    let line = if ty == SkillType::ATTACK {
        attack_line(rec.attack_compat, rec.combo)
    } else if ty == SkillType::RITUAL {
        if rec.title == RITUAL_TITLE {
            Some(plain(0x11f36, 0x11f37))
        } else if rec.profession == RITUAL_PROFESSION_A {
            Some(plain(0x3a4, 0x3a5))
        } else if rec.profession == RITUAL_PROFESSION_B {
            Some(plain(0x3a6, 0x3a7))
        } else {
            None
        }
    } else if ty == SkillType::ENCHANTMENT {
        // Touch is ignored here, half-range is refused, and 0x800000 picks the
        // alternative pair.
        return if flags.has(SkillFlags::HALF_RANGE) {
            Err(DescribeError::TypeLine {
                skill: rec.id,
                reason: "half range on an enchantment",
            })
        } else {
            let alt = flags.has(SkillFlags::ALT_ENCHANTMENT_LINE);
            Ok(match (flags.has(SkillFlags::ELITE), alt) {
                (false, false) => 0x3b6,
                (true, false) => 0x3b7,
                (false, true) => 0x16899,
                (true, true) => 0x16898,
            })
        };
    } else {
        type_line(ty)
    };
    match line {
        None => Ok(TYPE_TEXT_MISSING),
        Some(line) => pick(line, flags).map_err(|reason| DescribeError::TypeLine {
            skill: rec.id,
            reason,
        }),
    }
}
