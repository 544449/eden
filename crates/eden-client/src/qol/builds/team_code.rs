//! GWToolbox's team build code (`[TB;<code>]`), the
//! Hero Builds editor's "Send Teambuild code in chat" / "Copy Teambuild
//! code" (`TeamBuild::Send`, `TeamBuild::Copy`, `ChatCodeTooLong`;
//! `Utils/TeamBuildEncoder.cpp` `TeamBuildToEncoded` / `EncodedToTeamBuild`,
//! GWToolbox d67747b9b).
//!
//! | Here | GWToolbox (`TeamBuildEncoder.cpp`) |
//! |---|---|
//! | [`encode`] | `TeamBuildToEncoded` 500-523: magic (4 bits), the count of builds whose code decodes (4), each `WriteHero` 382-445 |
//! | a build | hero id (6), primary (4), secondary (4); the slot count (4), a mask of the ranked slots, each rank (4); a wide flag (1), eight skill indices (8 or 9; 0 = empty) |
//! | [`accessible_skills`] | `GetAccessibleSkills` 307-366: playable, not `PvP`; a title `PvE` skill (title below Codex) goes to the player's `PvE` bucket; others must be equippable (`kUnlockedSkills`) unless `PvE`; buckets by profession and attribute ("hot": the profession's first three) |
//! | the characters | `BytesToEncodedT` 131-145: 9 bits a character over [`RANGES_WESTERN`] or [`RANGES_ASIAN`] (Korea, China, Japan: magic `0xD`) |
//! | [`decode`] | `EncodedToTeamBuild` 525-560 and `ReadHero` 447-494 (the magic from the first character, `DetectMagic`) |
//! | [`team_line`], [`too_long`] | `TeamBuild::Copy` 608-615 (`[TB;code]`), `ChatCodeTooLong` 661-666 (`code + 5 >= 120`) |
//!
//! A decoded build's name stays empty (GWToolbox fills its elite skill's name,
//! `GetFallbackBuildName`); a profession past Dervish has no attribute slots
//! (GWToolbox indexes past its table). The investment sort
//! (`SortAttrsByInvestment`) is not ported: the encoder never passes a template
//! to `GetAccessibleSkills`. GWToolbox ships no example codes; the tests pin
//! the bit layout by hand from the source.
//!
//! Source: transcribed from GWToolbox++ `Utils/TeamBuildEncoder.cpp`
//! (the range tables, `kUnlockedSkills`, `kProfessionAttributes`); attribute
//! numbers from GWCA `Constants.h`. The `Skill` flag bits are GWCA's.

use crate::skill::{SkillData, SkillId};
use crate::template::{self, ATTRIBUTES, SkillTemplate};

use super::{Build, NO_HERO, TeamBuild};

/// `kMagicWestern`.
pub const MAGIC_WESTERN: u32 = 0xE;
/// `kMagicAsian` (Korea, China, Japan).
pub const MAGIC_ASIAN: u32 = 0xD;
/// Bits per character.
const CHAR_BITS: u32 = 9;
/// the client's chat line limit (`ChatCodeTooLong`'s 120).
const CHAT_MAX: usize = 120;
/// `"[TB;"` and `"]"`.
const LINE_OVERHEAD: usize = 5;

/// `{base, size}` code point ranges, filled in order.
type Ranges = [(u32, u32); 8];

/// `TEAMBUILD_BASE_RANGES` and the Western tail (`U+0391`, 33).
pub const RANGES_WESTERN: Ranges = [
    (0x0020, 27),
    (0x003D, 1),
    (0x003F, 28),
    (0x005C, 1),
    (0x005E, 33),
    (0x00A1, 223),
    (0x2010, 166),
    (0x0391, 33),
];
/// `TEAMBUILD_BASE_RANGES` and the Asian tail (`U+FF01`, 33).
pub const RANGES_ASIAN: Ranges = [
    (0x0020, 27),
    (0x003D, 1),
    (0x003F, 28),
    (0x005C, 1),
    (0x005E, 33),
    (0x00A1, 223),
    (0x2010, 166),
    (0xFF01, 33),
];

/// `kUnlockedSkills`: the account-unlocked skills the code indexes into
/// (70 words, bit `id % 32` of word `id / 32`).
const UNLOCKED: [u32; 70] = [
    0xFFEF_EFE6,
    0xEFFF_FFFF,
    0xFFFF_FF3E,
    0xFFFF_FFFF,
    0xFFFF_FFFF,
    0xFFFF_FFFD,
    0xFFFF_FFFF,
    0xFFFF_FFFF,
    0xFFFF_FFFF,
    0xFFFF_FFFF,
    0xFFFF_FFFF,
    0xFFFD_FFFF,
    0x9BFD_FFFF,
    0xFFFF_FFC0,
    0x3DFF_FFFF,
    0x0000_0000,
    0x0000_0000,
    0x1C00_0000,
    0x0000_0000,
    0x0000_0000,
    0x0000_0000,
    0x0000_0000,
    0x0000_0000,
    0x5800_0000,
    0x8FFF_FFBE,
    0xDFFF_FF7F,
    0xDC7F_FFFD,
    0x3BFF_F0EF,
    0xEBFE_FFFC,
    0xEFFD_EFFF,
    0xFEFF_E01F,
    0xFC00_003F,
    0xF33F_7FFF,
    0x7EF8_FC6B,
    0xEE00_0FED,
    0x0563_EF4B,
    0x0000_0000,
    0xBA6F_FD80,
    0xF1FF_FFFE,
    0x003F_FEBE,
    0x0000_0000,
    0xFFE0_0000,
    0xFFFD_DFFF,
    0xFFFF_C07F,
    0x0000_01FF,
    0xFE00_0000,
    0xDFAF_FFDF,
    0xFFFF_FF7F,
    0xFFFF_FFFF,
    0xFFFF_BFFF,
    0x0000_003F,
    0xFFFF_FFFE,
    0xFFF8_0001,
    0xFF80_007F,
    0xFFFB_FF7F,
    0x01FF_FFFF,
    0x0000_0000,
    0x0000_0000,
    0x0000_0000,
    0x0000_0000,
    0x0000_0000,
    0x0000_0000,
    0xFFFF_FFDC,
    0x0000_0007,
    0x0FFF_FFF0,
    0x0000_0000,
    0xFF80_0000,
    0x0000_007F,
    0xFFFF_FC00,
    0x7000_0007,
];

/// `kProfessionAttributes` (GWCA `Attribute` numbers), by profession 1-10;
/// `None` ends a row.
pub(crate) const PROFESSION_ATTRIBUTES: [[Option<u8>; 5]; 10] = [
    // Warrior: Strength, Tactics, Swordsmanship, Axe, Hammer.
    [Some(17), Some(21), Some(20), Some(18), Some(19)],
    // Ranger: Expertise, Marksmanship, Beast Mastery, Wilderness Survival.
    [Some(23), Some(25), Some(22), Some(24), None],
    // Monk: Healing, Divine Favor, Protection, Smiting.
    [Some(13), Some(16), Some(15), Some(14), None],
    // Necromancer: Curses, Death, Soul Reaping, Blood.
    [Some(7), Some(5), Some(6), Some(4), None],
    // Mesmer: Domination, Fast Casting, Illusion, Inspiration.
    [Some(2), Some(0), Some(1), Some(3), None],
    // Elementalist: Fire, Energy Storage, Earth, Water, Air.
    [Some(10), Some(12), Some(9), Some(11), Some(8)],
    // Assassin: Shadow Arts, Critical Strikes, Dagger, Deadly Arts.
    [Some(31), Some(35), Some(29), Some(30), None],
    // Ritualist: Restoration, Channeling, Communing, Spawning Power.
    [Some(33), Some(34), Some(32), Some(36), None],
    // Paragon: Command, Leadership, Motivation, Spear.
    [Some(38), Some(40), Some(39), Some(37), None],
    // Dervish: Earth Prayers, Scythe, Mysticism, Wind Prayers.
    [Some(43), Some(41), Some(44), Some(42), None],
];

/// GWCA `Skill::IsPvP` (`special & 0x400000`).
const FLAG_PVP: u32 = 0x0040_0000;
/// GWCA `Skill::IsPvE` (`special & 0x80000`).
const FLAG_PVE: u32 = 0x0008_0000;
/// GWCA `Skill::IsPlayable` is this bit clear.
const FLAG_UNPLAYABLE: u32 = 0x0200_0000;
/// GWCA `TitleID::Codex`.
pub(crate) const TITLE_CODEX: u8 = 47;

/// `IsSkillEquippable`.
#[must_use]
pub fn is_equippable(skill: u32) -> bool {
    usize::try_from(skill.div_euclid(32))
        .ok()
        .and_then(|i| UNLOCKED.get(i))
        .is_some_and(|w| w & (1 << (skill % 32)) != 0)
}

/// `GetProfAttributes`: the profession's attributes, in table order.
fn profession_attributes(profession: u32) -> Vec<u8> {
    usize::try_from(profession)
        .ok()
        .and_then(|p| p.checked_sub(1))
        .and_then(|p| PROFESSION_ATTRIBUTES.get(p))
        .map_or_default(|row| row.iter().map_while(|a| *a).collect())
}

/// `GetAccessibleSkills(primary, secondary, is_hero)`: the skills a code
/// indexes, in its order (index 0 is the code's 1).
#[must_use]
pub fn accessible_skills(
    data: &SkillData,
    primary: u32,
    secondary: u32,
    is_hero: bool,
) -> Vec<u32> {
    let pri = profession_attributes(primary);
    let sec = profession_attributes(secondary);
    // Primary hot, primary cold, secondary hot, secondary cold, primary
    // without a listed attribute, secondary without, PvE.
    let mut buckets: [Vec<u32>; 7] = Default::default();
    let bucket = |attrs: &[u8], attribute: u8, base: usize, none: usize| {
        attrs
            .iter()
            .position(|&a| a == attribute)
            .map_or(none, |i| base.saturating_add(usize::from(i >= 3)))
    };
    let count = u32::try_from(data.len()).unwrap_or(u32::MAX);
    for id in 1..count {
        let Some(s) = data.get(SkillId(id)) else {
            continue;
        };
        let flags = s.flags.0;
        if flags & FLAG_UNPLAYABLE != 0 || flags & FLAG_PVP != 0 {
            continue;
        }
        let pve = flags & FLAG_PVE != 0;
        if pve && s.title < TITLE_CODEX {
            if !is_hero && let Some(b) = buckets.get_mut(6) {
                b.push(id);
            }
            continue;
        }
        if !pve && !is_equippable(id) {
            continue;
        }
        let profession = u32::from(s.profession);
        let at = if profession == primary {
            bucket(&pri, s.attribute, 0, 4)
        } else if profession == secondary {
            bucket(&sec, s.attribute, 2, 5)
        } else {
            continue;
        };
        if let Some(b) = buckets.get_mut(at) {
            b.push(id);
        }
    }
    let order: &[usize] = if is_hero {
        &[0, 1, 2, 3, 4, 5]
    } else {
        &[0, 6, 2, 1, 3, 4, 5]
    };
    order
        .iter()
        .filter_map(|&b| buckets.get(b))
        .flatten()
        .copied()
        .collect()
}

/// `BuildAttrSlots`: the primary's attributes, then the secondary's.
fn attribute_slots(primary: u32, secondary: u32) -> Vec<u8> {
    let mut slots = profession_attributes(primary);
    slots.extend(profession_attributes(secondary));
    slots.truncate(10);
    slots
}

/// `BitWriter`: LSB first.
#[derive(Default)]
struct Bits {
    buf: Vec<u8>,
    pos: usize,
}

impl Bits {
    fn write(&mut self, value: u32, n: u32) {
        for i in 0..n {
            let byte = self.pos.div_euclid(8);
            if byte >= self.buf.len() {
                self.buf.push(0);
            }
            if (value >> i) & 1 == 1
                && let Some(b) = self.buf.get_mut(byte)
            {
                *b |= 1 << (self.pos % 8);
            }
            self.pos = self.pos.saturating_add(1);
        }
    }
}

/// `BitReader`: LSB first; reading past the end clears `ok`.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    ok: bool,
}

impl Reader<'_> {
    fn read(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for i in 0..n {
            let Some(byte) = self.data.get(self.pos.div_euclid(8)) else {
                self.ok = false;
                return 0;
            };
            if (byte >> (self.pos % 8)) & 1 == 1 {
                v |= 1 << i;
            }
            self.pos = self.pos.saturating_add(1);
        }
        v
    }
}

/// `WriteHero`.
fn write_build(out: &mut Bits, data: &SkillData, t: &SkillTemplate, hero: u32) {
    if t.primary == 0 {
        return;
    }
    out.write(hero, 6);
    out.write(t.primary, 4);
    out.write(t.secondary, 4);
    let slots = attribute_slots(t.primary, t.secondary);
    let mut mask = 0;
    let mut ranks = Vec::new();
    for (s, &slot) in slots.iter().enumerate() {
        let rank = t
            .attribute_pairs()
            .find(|&(a, _)| a == u32::from(slot))
            .map_or(0, |(_, r)| r);
        if rank > 0 {
            mask |= 1 << s;
            ranks.push(rank);
        }
    }
    let slot_count = u32::try_from(slots.len()).unwrap_or(0);
    out.write(slot_count, 4);
    out.write(mask, slot_count);
    for r in ranks {
        out.write(r, 4);
    }
    let accessible = accessible_skills(data, t.primary, t.secondary, hero != NO_HERO);
    let index = |skill: u32| {
        accessible
            .iter()
            .position(|&s| s == skill)
            .map_or(0, |i| u32::try_from(i).unwrap_or(0).saturating_add(1))
    };
    let widest = t
        .skills
        .iter()
        .filter(|&&s| s != 0)
        .map(|&s| index(s))
        .max();
    let wide = widest.unwrap_or(0) > 255;
    out.write(u32::from(wide), 1);
    let bits = if wide { 9 } else { 8 };
    for &s in &t.skills {
        out.write(if s == 0 { 0 } else { index(s) }, bits);
    }
}

/// `ValToWcharT`.
fn to_char(mut value: u32, ranges: &Ranges) -> char {
    for &(base, size) in ranges {
        if value < size {
            return base
                .checked_add(value)
                .and_then(char::from_u32)
                .unwrap_or('?');
        }
        value = value.saturating_sub(size);
    }
    '?'
}

/// `WcharToValT`.
fn from_char(c: char, ranges: &Ranges) -> Option<u32> {
    let cp = u32::from(c);
    let mut offset = 0u32;
    for &(base, size) in ranges {
        if (base..base.saturating_add(size)).contains(&cp) {
            return Some(offset.saturating_add(cp.saturating_sub(base)));
        }
        offset = offset.saturating_add(size);
    }
    None
}

const fn ranges(magic: u32) -> &'static Ranges {
    if magic == MAGIC_ASIAN {
        &RANGES_ASIAN
    } else {
        &RANGES_WESTERN
    }
}

/// The most builds a team code carries: its count field is 4 bits.
pub const MAX_TEAM_BUILDS: usize = 15;

/// `TeamBuildToEncoded` over decoded builds `(HeroID, template)`; `asian`:
/// the region is Korea, China or Japan (`GetEncodedMagic`).
#[must_use]
pub fn encode(builds: &[(u32, SkillTemplate)], data: &SkillData, asian: bool) -> String {
    let magic = if asian { MAGIC_ASIAN } else { MAGIC_WESTERN };
    let mut out = Bits::default();
    out.write(magic, 4);
    // The count is 4 bits: a team past it keeps its first builds (OURS; the
    // count would otherwise wrap and the code decode to another team).
    let builds = builds
        .get(..builds.len().min(MAX_TEAM_BUILDS))
        .unwrap_or_default();
    out.write(u32::try_from(builds.len()).unwrap_or(0), 4);
    for (hero, t) in builds {
        write_build(&mut out, data, t, *hero);
    }
    let table = ranges(magic);
    let total = out.buf.len().saturating_mul(8);
    let mut text = String::new();
    let mut bit = 0;
    while bit < total {
        let mut value = 0;
        for i in 0..CHAR_BITS {
            if bit >= total {
                break;
            }
            if out
                .buf
                .get(bit.div_euclid(8))
                .is_some_and(|b| (b >> (bit % 8)) & 1 == 1)
            {
                value |= 1 << i;
            }
            bit = bit.saturating_add(1);
        }
        text.push(to_char(value, table));
    }
    text
}

/// `DetectMagic`: the first character's low four bits name the table.
fn detect_magic(code: &str) -> u32 {
    let Some(c) = code.chars().next() else {
        return MAGIC_WESTERN;
    };
    [MAGIC_WESTERN, MAGIC_ASIAN]
        .into_iter()
        .find(|&m| from_char(c, ranges(m)).is_some_and(|v| v & 0xF == m))
        .unwrap_or(MAGIC_WESTERN)
}

/// `ReadHero`.
fn read_build(input: &mut Reader<'_>, data: &SkillData) -> Option<(u32, SkillTemplate)> {
    let hero = input.read(6);
    let mut t = SkillTemplate {
        primary: input.read(4),
        secondary: input.read(4),
        ..SkillTemplate::default()
    };
    if t.primary == 0 {
        return None;
    }
    let slots = attribute_slots(t.primary, t.secondary);
    if usize::try_from(input.read(4)).ok()? != slots.len() {
        return None;
    }
    let mask = input.read(u32::try_from(slots.len()).ok()?);
    let mut n = 0;
    for (s, &slot) in slots.iter().enumerate() {
        if mask & (1 << s) == 0 {
            continue;
        }
        let rank = input.read(4);
        if rank > 0 && n < ATTRIBUTES {
            if let (Some(a), Some(r)) = (t.attributes.get_mut(n), t.ranks.get_mut(n)) {
                *a = u32::from(slot);
                *r = rank;
            }
            n = n.saturating_add(1);
        }
    }
    t.attribute_count = u32::try_from(n).ok()?;
    let accessible = accessible_skills(data, t.primary, t.secondary, hero != NO_HERO);
    let bits = if input.read(1) == 1 { 9 } else { 8 };
    for s in &mut t.skills {
        let i = usize::try_from(input.read(bits)).ok()?;
        *s = i
            .checked_sub(1)
            .and_then(|i| accessible.get(i))
            .copied()
            .unwrap_or(0);
    }
    input.ok.then_some((hero, t))
}

/// `EncodedToTeamBuild`'s bit half: the builds `(HeroID, template)`, or
/// `None` for a character outside the table, a wrong magic, or a build
/// that does not read.
#[must_use]
pub fn decode(code: &str, data: &SkillData) -> Option<Vec<(u32, SkillTemplate)>> {
    let magic = detect_magic(code);
    let table = ranges(magic);
    let mut bytes: Vec<u8> = Vec::new();
    let mut bit = 0usize;
    for c in code.chars() {
        let value = from_char(c, table)?;
        for i in 0..CHAR_BITS {
            if bit.div_euclid(8) >= bytes.len() {
                bytes.push(0);
            }
            if (value >> i) & 1 == 1
                && let Some(b) = bytes.get_mut(bit.div_euclid(8))
            {
                *b |= 1 << (bit % 8);
            }
            bit = bit.saturating_add(1);
        }
    }
    if bytes.is_empty() {
        return None;
    }
    let mut input = Reader {
        data: &bytes,
        pos: 0,
        ok: true,
    };
    if input.read(4) != magic {
        return None;
    }
    let count = input.read(4);
    let mut out = Vec::new();
    for _ in 0..count {
        out.push(read_build(&mut input, data)?);
    }
    input.ok.then_some(out)
}

/// `GetEncoded` of `team`: every build whose code decodes, encoded;
/// `None` when the team has none.
#[must_use]
pub fn team_code(team: &TeamBuild, data: &SkillData, asian: bool) -> Option<String> {
    let builds: Vec<(u32, SkillTemplate)> = team
        .builds
        .iter()
        .filter(|b| !b.code.is_empty())
        .filter_map(|b| {
            let units: Vec<u16> = b.code.encode_utf16().collect();
            template::decode_skill(&units, data)
                .ok()
                .map(|t| (b.hero, t))
        })
        .collect();
    Some(encode(&builds, data, asian)).filter(|c| !c.is_empty())
}

/// `TeamBuild::Copy`'s / `Send`'s line: `[TB;code]`.
#[must_use]
pub fn team_line(code: &str) -> String {
    format!("[TB;{code}]")
}

/// `ChatCodeTooLong`: `[TB;code]` would reach the client's 120.
#[must_use]
pub fn too_long(code: &str) -> bool {
    let n = code.chars().count();
    n > 0 && n.saturating_add(LINE_OVERHEAD) >= CHAT_MAX
}

/// `EncodedToTeamBuild`: the team a code names (each build's skill code
/// re-encoded, hero slots when any build has a hero, `ui_id` the code).
#[must_use]
pub fn team_from_code(code: &str, data: &SkillData) -> Option<TeamBuild> {
    let builds: Vec<Build> = decode(code, data)?
        .into_iter()
        .map(|(hero, t)| Build {
            code: String::from_utf16_lossy(&template::encode_skill(&t)),
            hero,
            ..Build::default()
        })
        .collect();
    Some(TeamBuild {
        ui_id: code.to_owned(),
        hero_slots: builds.iter().any(|b| b.hero != NO_HERO),
        builds,
        ..TeamBuild::default()
    })
}

#[cfg(test)]
#[path = "team_code_tests.rs"]
mod tests;
