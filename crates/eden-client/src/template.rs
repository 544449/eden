//! Skill and equipment templates:
//! one codec, two record types, one base64 layer and one bit layer
//! (the client's account template code).
//!
//! | Client | Here |
//! |---|---|
//! | base64 decoding | [`base64_decode`] |
//! | base64 encoding | [`base64_encode`] |
//! | Reading bits, the end-of-input flag | [`BitReader`] |
//! | Writing bits, the flush | [`BitWriter`] |
//! | version-1 skill template decoding | [`decode_skill_body`] |
//! | skill template encoding | [`encode_skill`] |
//! | skill template code decoding | [`decode_skill`] |
//! | version-1 equipment template decoding | [`decode_equip_body`] |
//! | equipment template encoding | [`encode_equip`] |
//! | the equipment template code decode | [`decode_equip`] |
//! | the two decoders' header gates | [`code_type`] |
//!
//! # The format
//!
//! - **Bit order**: LSB first.
//! - **The skill row's equip type must be 1** (not 0).
//! - **A code without the header decodes**: a first nibble whose `& 0xe` is
//!   not `0xe` goes straight to the body, that nibble consumed (the legacy,
//!   headerless codes); a skill code given to the equipment reader (and the
//!   reverse) fails, as does a non-zero version.
//! - Reading past the end returns the remaining bits zero-filled, then 0,
//!   and sets the flag; a 0-bit read never sets it. The base64 decoder
//!   flushes its last partial byte, so its padding bits are in range.
//!
//! # Binary parsing
//!
//! The input is a string another player controls. **Minimum valid input**:
//! a skill code's 8 header bits plus a body (two 4-bit professions, the
//! counts, eight 8-bit skills: 84 bits = 14 characters); anything shorter
//! reads past the end and fails on the end of input. **Maximum allocation**:
//! `ceil(6 · n / 8)` bytes for `n` alphabet characters, then fixed-size
//! records ([`SkillTemplate`]: 12 attributes, 8 skills; [`EquipTemplate`]: 7
//! items — `count` is 3 bits, so 7 is its exact bound).
//! **Truncation**: an out-of-alphabet character (or a unit past `0x7f`,
//! Eden's stand-in for `WideCharToMultiByte`'s replacement) ends the input
//! silently; the shortened body then fails on the end of input. **Unknown
//! version**: rejected before the body. There are no offsets.
//!
//! **Eden's divergences**: the skill bound is the exe's own skill row count
//! ([`TemplateTables::skill_count`]); a unit past `0x7f` truncates where the
//! client might map it to a letter.
//!
//! Source: GWCA's `skill_equip_type` name (the name only). GWCA names are labels only.

pub mod apply;

#[cfg(test)]
mod tests;

use crate::skill::{SkillData, SkillId};

/// The base64 alphabet (the client's).
pub const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// Bits per character.
const CHAR_BITS: u32 = 6;
/// Template type 0's header nibble (`Write(4, 0xe)`).
pub const HEADER_SKILL: u32 = 14;
/// Template type 1's header nibble (`Write(4, 0xf)`).
pub const HEADER_EQUIP: u32 = 15;
/// The bits both header nibbles must have to be a header (`& 0xe == 0xe`).
const HEADER_MASK: u32 = 0xe;
/// The only version either decoder takes.
pub const VERSION: u32 = 0;
/// The header's and the version's widths.
const NIBBLE: u32 = 4;

/// Professions are `0..11`, 0 none.
pub const PROFESSION_COUNT: u32 = 11;
/// The profession given for an attribute of no profession (the decoder refuses
/// it).
pub const PROFESSION_NONE_ATTRIBUTE: u8 = 11;
/// The attribute arrays' length.
pub const ATTRIBUTES: usize = 12;
/// The attribute count (`< 0x33`).
pub const ATTRIBUTE_COUNT: u32 = 0x33;
/// The highest rank a template carries.
pub const RANK_MAX: u32 = 12;
/// The bar: always eight skills on the wire.
pub const BAR: usize = 8;
/// The attribute flags' "primary only" value.
const ATTRIBUTE_PRIMARY_ONLY: u32 = 1;
/// The equip type a template may name.
const EQUIP_TYPE_TEMPLATABLE: u8 = 1;

/// The `PvP` item count.
pub const PVP_ITEM_COUNT: u32 = 343;
/// The `PvP` unlock count.
pub const PVP_UNLOCK_COUNT: u32 = 390;
/// The account equipment template's items: `count` is 3 bits.
pub const EQUIP_ITEMS: usize = 7;
/// An item's upgrades.
pub const EQUIP_MODS: usize = 3;
/// `slot < 9`.
pub const EQUIP_SLOT_LIMIT: u32 = 9;
/// `color < 14`.
pub const COLOR_LIMIT: u32 = 14;
/// The one colour index below [`COLOR_LIMIT`] a template refuses.
pub const COLOR_EXCLUDED: u32 = 1;
/// The equipment widths: `count` 3, `slot` 3, `modCount` 2, `color` 4.
const EQUIP_COUNT_BITS: u32 = 3;
const EQUIP_SLOT_BITS: u32 = 3;
const EQUIP_MOD_COUNT_BITS: u32 = 2;
const EQUIP_COLOR_BITS: u32 = 4;

/// The template type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TemplateType {
    /// 0: a skill bar and attributes.
    Skill,
    /// 1: `PvP` equipment.
    Equipment,
}

/// Why a code did not decode (template error 0: the client has one
/// failure for all of these).
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    /// The header names the other type, or a non-zero version.
    #[error("the code is not a template of this type")]
    WrongType,
    /// The body is invalid or cut short.
    #[error("the template code is invalid")]
    Invalid,
}

/// The client's tables a skill template is checked against.
pub trait TemplateTables {
    /// The skill row count: the skill bound.
    fn skill_count(&self) -> u32;
    /// `(profession, equip type)` of a skill below the bound.
    fn skill_columns(&self, skill: u32) -> Option<(u8, u8)>;
    /// The `PvP` alias, when the flags have
    /// [`crate::skill::SkillFlags::PVP_ALIASED`].
    fn skill_alias(&self, skill: u32) -> Option<u32>;
    /// The attribute's `(profession, flags)`.
    fn attribute(&self, attribute: u32) -> Option<(u8, u32)>;
}

impl TemplateTables for SkillData {
    fn skill_count(&self) -> u32 {
        u32::try_from(self.len()).unwrap_or(u32::MAX)
    }

    fn skill_columns(&self, skill: u32) -> Option<(u8, u8)> {
        self.get(SkillId(skill))
            .map(|r| (r.profession, r.equip_type))
    }

    fn skill_alias(&self, skill: u32) -> Option<u32> {
        let r = self.get(SkillId(skill))?;
        (r.flags.has(crate::skill::SkillFlags::PVP_ALIASED)).then_some(r.pvp_alias)
    }

    fn attribute(&self, attribute: u32) -> Option<(u8, u32)> {
        let a = u8::try_from(attribute).ok()?;
        Some((self.attribute_profession(a)?, self.attribute_flags(a)?))
    }
}

/// The account skill template.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SkillTemplate {
    /// The profession id, never 0 in a valid code.
    pub primary: u32,
    /// 0: none.
    pub secondary: u32,
    /// As read: a failed decode can hold up to 15.
    pub attribute_count: u32,
    /// Attribute ids.
    pub attributes: [u32; ATTRIBUTES],
    /// Their ranks.
    pub ranks: [u32; ATTRIBUTES],
    /// The bar, 0 empty.
    pub skills: [u32; BAR],
}

impl SkillTemplate {
    /// The attribute pairs a valid template carries.
    pub fn attribute_pairs(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        let n = usize::try_from(self.attribute_count).unwrap_or(0);
        self.attributes
            .iter()
            .copied()
            .zip(self.ranks.iter().copied())
            .take(n.min(ATTRIBUTES))
    }
}

/// One account equipment template item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct EquipItem {
    /// The equip-slot id.
    pub slot: u32,
    /// The `PvP` item index.
    pub item: u32,
    /// How many of `mods` count.
    pub mod_count: u32,
    /// Upgrade unlock ids.
    pub mods: [u32; EQUIP_MODS],
    /// The dye colour id.
    pub color: u32,
}

/// The account equipment template.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct EquipTemplate {
    /// 0..=7.
    pub count: u32,
    /// The first `count` hold the items.
    pub items: [EquipItem; EQUIP_ITEMS],
}

impl EquipTemplate {
    /// The items `count` names.
    pub fn used(&self) -> impl Iterator<Item = &EquipItem> {
        let n = usize::try_from(self.count).unwrap_or(0);
        self.items.iter().take(n)
    }
}

/// The bit input over a byte buffer: LSB first.
#[derive(Debug)]
pub struct BitReader<'a> {
    bytes: &'a [u8],
    bit: usize,
    beyond_eof: bool,
}

impl<'a> BitReader<'a> {
    /// A reader at the first bit.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            bit: 0,
            beyond_eof: false,
        }
    }

    /// `Read(n)`, `n <= 32` (the client asserts): past the end the bits are
    /// 0 and [`Self::beyond_eof`] is set.
    pub fn read(&mut self, n: u32) -> u32 {
        let mut v = 0u32;
        for k in 0..n.min(u32::BITS) {
            let byte = self.bytes.get(self.bit >> 3);
            match byte {
                Some(b) => {
                    let bit = u32::from((b >> (self.bit & 7)) & 1);
                    v |= bit << k;
                }
                None => self.beyond_eof = true,
            }
            self.bit = self.bit.saturating_add(1);
        }
        v
    }

    /// Whether a read went past the end of input.
    #[must_use]
    pub const fn beyond_eof(&self) -> bool {
        self.beyond_eof
    }

    /// `Eof`: every bit read.
    #[must_use]
    pub const fn eof(&self) -> bool {
        self.bit >= self.bytes.len().saturating_mul(8)
    }
}

/// The bit output: LSB first; [`Self::finish`] is the flush.
#[derive(Debug, Default)]
pub struct BitWriter {
    bytes: Vec<u8>,
    bits: u32,
}

impl BitWriter {
    /// `Write(n, v)`: the low `n` bits of `v` (the client asserts `v` fits).
    pub fn write(&mut self, n: u32, v: u32) {
        for k in 0..n.min(u32::BITS) {
            if self.bits.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if (v >> k) & 1 != 0
                && let Some(last) = self.bytes.last_mut()
            {
                *last |= 1 << (self.bits & 7);
            }
            self.bits = self.bits.wrapping_add(1);
        }
    }

    /// The bytes, the last one zero-padded.
    #[must_use]
    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

/// Base64 decoding: six bits per alphabet character; the first character
/// outside it (or a unit past `0x7f`) ends the input.
#[must_use]
pub fn base64_decode(code: &[u16]) -> Vec<u8> {
    let mut out = BitWriter::default();
    for &unit in code {
        let Some(index) = u8::try_from(unit)
            .ok()
            .and_then(|c| ALPHABET.iter().position(|&a| a == c))
        else {
            break;
        };
        out.write(CHAR_BITS, u32::try_from(index).unwrap_or(0));
    }
    out.finish()
}

/// Base64 encoding: six bits at a time until every bit is read; the last group
/// zero-filled, no padding.
#[must_use]
pub fn base64_encode(bytes: &[u8]) -> Vec<u16> {
    let mut input = BitReader::new(bytes);
    let mut out = Vec::new();
    while !input.eof() {
        let i = usize::try_from(input.read(CHAR_BITS)).unwrap_or(0);
        out.push(ALPHABET.get(i).map_or(0, |&c| u16::from(c)));
    }
    out
}

/// The index of `max(v, 1)`'s highest set bit, plus 1: the bits `v` needs.
const fn bit_count(v: u32) -> u32 {
    let v = if v < 1 { 1 } else { v };
    u32::BITS.saturating_sub(v.leading_zeros())
}

/// The three width codes: `bits = base + code · step` (the skill template encode).
const fn width(code: u32, step: u32, base: u32) -> u32 {
    code.saturating_mul(step).saturating_add(base)
}

/// A width code from the bits a field needs: 0 below `floor + 1` bits, else
/// `(bits − sub) >> shift`.
const fn width_code(bits: u32, floor: u32, sub: u32, shift: u32) -> u32 {
    if bits <= floor {
        0
    } else {
        bits.saturating_sub(sub) >> shift
    }
}

/// The version-1 skill template decode: the body after the header, with the client's
/// accumulating validity (read in).
pub fn decode_skill_body(
    input: &mut BitReader<'_>,
    tables: &impl TemplateTables,
) -> (SkillTemplate, bool) {
    let mut t = SkillTemplate::default();
    let prof_bits = width(input.read(2), 2, 4);
    t.primary = input.read(prof_bits);
    t.secondary = input.read(prof_bits);
    let mut ok = t.primary != 0 && t.primary < PROFESSION_COUNT && t.secondary < PROFESSION_COUNT;
    t.attribute_count = input.read(NIBBLE);
    let n_attributes = u32::try_from(ATTRIBUTES).unwrap_or(0);
    ok &= t.attribute_count < n_attributes;
    let attribute_bits = width(input.read(NIBBLE), 1, 4);
    let clamp = usize::try_from(t.attribute_count.min(n_attributes)).unwrap_or(0);
    for (attribute, rank) in t.attributes.iter_mut().zip(&mut t.ranks).take(clamp) {
        *attribute = input.read(attribute_bits);
        *rank = input.read(NIBBLE);
        let step = ok && *rank <= RANK_MAX && *attribute < ATTRIBUTE_COUNT;
        ok = false;
        if step {
            let (p, flags) = tables
                .attribute(*attribute)
                .unwrap_or((PROFESSION_NONE_ATTRIBUTE, 0));
            let p = u32::from(p);
            ok = p != u32::from(PROFESSION_NONE_ATTRIBUTE) && (p == t.primary || p == t.secondary);
            if flags == ATTRIBUTE_PRIMARY_ONLY {
                ok &= p == t.primary;
            }
        }
    }
    let skill_bits = width(input.read(NIBBLE), 1, 8);
    let bound = tables.skill_count();
    for skill in &mut t.skills {
        *skill = input.read(skill_bits);
        if *skill == 0 {
            continue;
        }
        ok &= *skill < bound;
        if *skill < bound {
            let (p, equip) = tables.skill_columns(*skill).unwrap_or((u8::MAX, 0));
            let p = u32::from(p);
            ok &= equip == EQUIP_TYPE_TEMPLATABLE && (p == 0 || p == t.primary || p == t.secondary);
        }
    }
    (t, ok && !input.beyond_eof())
}

/// The header gate both the code decodes share: `Ok(true)` to decode the
/// body, `Err` to fail. A first nibble that is no header decodes the body
/// at once (that nibble consumed).
fn header(input: &mut BitReader<'_>, want: u32) -> Result<(), TemplateError> {
    let t = input.read(NIBBLE);
    if t & HEADER_MASK != HEADER_MASK {
        return Ok(());
    }
    if t != want || input.read(NIBBLE) != VERSION {
        return Err(TemplateError::WrongType);
    }
    Ok(())
}

/// GWToolbox's `GetPreferredSkillOrder`
/// (`BuildsWindow.cpp` 105–126, `e5189c58c`): the first preferred bar whose
/// every slot's skill is somewhere on `bar`, which then takes its order
/// (`OnUIMessage` `kSendLoadSkillTemplate` rewrites the template's skills);
/// `None` when none matches. Assumed: a skill matches by its id (GWToolbox also
/// accepts the skill's `skill_id_pvp`; Eden's template ids are the `PvE` ones).
#[must_use]
pub fn preferred_order(bar: &[u32; BAR], preferred: &[[u32; BAR]]) -> Option<[u32; BAR]> {
    preferred
        .iter()
        .find(|p| p.iter().all(|s| bar.contains(s)))
        .copied()
}

/// The skill template code decode.
///
/// # Errors
///
/// [`TemplateError`]: the client's template error 0.
pub fn decode_skill(
    code: &[u16],
    tables: &impl TemplateTables,
) -> Result<SkillTemplate, TemplateError> {
    let bytes = base64_decode(code);
    let mut input = BitReader::new(&bytes);
    header(&mut input, HEADER_SKILL)?;
    match decode_skill_body(&mut input, tables) {
        (t, true) => Ok(t),
        (_, false) => Err(TemplateError::Invalid),
    }
}

/// The skill template encode then the flush: the record's bytes. Fields past
/// what the client asserts are written masked to their widths.
#[must_use]
pub fn encode_skill_bytes(t: &SkillTemplate) -> Vec<u8> {
    let mut out = BitWriter::default();
    out.write(NIBBLE, HEADER_SKILL);
    out.write(NIBBLE, VERSION);
    let prof_code = width_code(bit_count(t.primary.max(t.secondary)), 4, 3, 1);
    out.write(2, prof_code);
    let prof_bits = width(prof_code, 2, 4);
    out.write(prof_bits, t.primary);
    out.write(prof_bits, t.secondary);
    let count = usize::try_from(t.attribute_count)
        .unwrap_or(0)
        .min(ATTRIBUTES);
    out.write(NIBBLE, u32::try_from(count).unwrap_or(0));
    let n = bit_count(t.attributes.iter().take(count).copied().max().unwrap_or(1));
    let attribute_code = width_code(n, 4, 4, 0);
    out.write(NIBBLE, attribute_code);
    for (&a, &r) in t.attributes.iter().zip(&t.ranks).take(count) {
        out.write(width(attribute_code, 1, 4), a);
        out.write(NIBBLE, r);
    }
    let n = bit_count(t.skills.iter().copied().max().unwrap_or(1));
    let skill_code = width_code(n, 8, 8, 0);
    out.write(NIBBLE, skill_code);
    for &s in &t.skills {
        out.write(width(skill_code, 1, 8), s);
    }
    out.finish()
}

/// The skill template code get: the record as a code.
#[must_use]
pub fn encode_skill(t: &SkillTemplate) -> Vec<u16> {
    base64_encode(&encode_skill_bytes(t))
}

/// The version-1 equipment template decode.
pub fn decode_equip_body(input: &mut BitReader<'_>) -> (EquipTemplate, bool) {
    let mut t = EquipTemplate::default();
    let item_bits = input.read(NIBBLE);
    let mod_bits = input.read(NIBBLE);
    t.count = input.read(EQUIP_COUNT_BITS);
    let mut ok = true;
    let n = usize::try_from(t.count).unwrap_or(0);
    for item in t.items.iter_mut().take(n) {
        item.slot = input.read(EQUIP_SLOT_BITS);
        item.item = input.read(item_bits);
        item.mod_count = input.read(EQUIP_MOD_COUNT_BITS);
        item.color = input.read(EQUIP_COLOR_BITS);
        ok &= item.item < PVP_ITEM_COUNT
            && item.slot < EQUIP_SLOT_LIMIT
            && item.color < COLOR_LIMIT
            && item.color != COLOR_EXCLUDED;
        let mods = usize::try_from(item.mod_count).unwrap_or(0);
        for m in item.mods.iter_mut().take(mods) {
            *m = input.read(mod_bits);
            ok &= *m < PVP_UNLOCK_COUNT;
        }
    }
    (t, ok && !input.beyond_eof())
}

/// The equipment template code decode.
///
/// # Errors
///
/// [`TemplateError`]: the client's template error 0.
pub fn decode_equip(code: &[u16]) -> Result<EquipTemplate, TemplateError> {
    let bytes = base64_decode(code);
    let mut input = BitReader::new(&bytes);
    header(&mut input, HEADER_EQUIP)?;
    match decode_equip_body(&mut input) {
        (t, true) => Ok(t),
        (_, false) => Err(TemplateError::Invalid),
    }
}

/// The bits the `PvP` item count + 1 needs (`0x158`: 9).
pub const EQUIP_ITEM_BITS: u32 = bit_count(PVP_ITEM_COUNT + 1);
/// The bits the `PvP` unlock count + 1 needs (`0x187`: 9).
pub const EQUIP_MOD_BITS: u32 = bit_count(PVP_UNLOCK_COUNT + 1);

/// The equipment template encode then the flush. `color` goes before the mods.
#[must_use]
pub fn encode_equip_bytes(t: &EquipTemplate) -> Vec<u8> {
    let mut out = BitWriter::default();
    out.write(NIBBLE, HEADER_EQUIP);
    out.write(NIBBLE, VERSION);
    out.write(NIBBLE, EQUIP_ITEM_BITS);
    out.write(NIBBLE, EQUIP_MOD_BITS);
    let n = usize::try_from(t.count).unwrap_or(0).min(EQUIP_ITEMS);
    out.write(EQUIP_COUNT_BITS, u32::try_from(n).unwrap_or(0));
    for item in t.items.iter().take(n) {
        out.write(EQUIP_SLOT_BITS, item.slot);
        out.write(EQUIP_ITEM_BITS, item.item);
        let mods = usize::try_from(item.mod_count).unwrap_or(0).min(EQUIP_MODS);
        out.write(EQUIP_MOD_COUNT_BITS, u32::try_from(mods).unwrap_or(0));
        out.write(EQUIP_COLOR_BITS, item.color);
        for &m in item.mods.iter().take(mods) {
            out.write(EQUIP_MOD_BITS, m);
        }
    }
    out.finish()
}

/// The equipment template code get.
#[must_use]
pub fn encode_equip(t: &EquipTemplate) -> Vec<u16> {
    base64_encode(&encode_equip_bytes(t))
}

/// A code's type as the two decoders gate it: the header nibble's type with
/// version 0; `None` for no header or another version.
#[must_use]
pub fn code_type(code: &[u16]) -> Option<TemplateType> {
    let bytes = base64_decode(code);
    let mut input = BitReader::new(&bytes);
    let t = input.read(NIBBLE);
    let kind = match t {
        HEADER_SKILL => TemplateType::Skill,
        HEADER_EQUIP => TemplateType::Equipment,
        _ => return None,
    };
    (input.read(NIBBLE) == VERSION && !input.beyond_eof()).then_some(kind)
}

/// A code's type, from the whole code: the code decoded, its type when it
/// decodes, `None` when it does not. A code without the header is equipment
/// when its first nibble is 1, else a skill bar.
#[must_use]
pub fn type_from_code(code: &[u16], tables: &impl TemplateTables) -> Option<TemplateType> {
    let bytes = base64_decode(code);
    let mut input = BitReader::new(&bytes);
    let t = input.read(NIBBLE);
    let kind = if t & HEADER_MASK != HEADER_MASK {
        if t == 1 {
            TemplateType::Equipment
        } else {
            TemplateType::Skill
        }
    } else if input.read(NIBBLE) != VERSION {
        return None;
    } else if t == HEADER_EQUIP {
        TemplateType::Equipment
    } else {
        TemplateType::Skill
    };
    let ok = match kind {
        TemplateType::Skill => decode_skill_body(&mut input, tables).1,
        TemplateType::Equipment => decode_equip_body(&mut input).1,
    };
    ok.then_some(kind)
}
