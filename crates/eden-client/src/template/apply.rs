//! What a template does to a character, and what a character's build becomes as a
//! template.
//!
//! | What | Here |
//! |---|---|
//! | whether a template needs its secondary profession | [`requires_secondary`] |
//! | trimming a secondary nothing needs | [`remove_excess`] |
//! | a character's build as a skill template | [`skill_template_of`] |
//! | whether a skill template may apply | [`skills_can_apply`] |
//! | applying it: `65` when the template needs its secondary, then `16`, then `93` | [`skills_apply`] |
//! | whether an equipment template may apply | [`equipment_can_apply`] |
//! | applying it: `134` per item | [`equipment_apply`] |
//! | the text of a refused load | [`can_apply_message`] |
//! | a template sent to chat: `[%s;%s]` | [`chat_text`] |
//! | the summary's attribute line | [`attribute_line`] |
//! | saved equipment entries as a template | [`equip_template_of`] |
//! | the clean-up of a saved template's name | [`clean_name`] |
//!
//! **Eden's divergence**: the chapter gate of [`skills_can_apply`] (the
//! profession's chapter, `StoC 380`'s masks) is skipped when the host has no
//! masks ([`ChapterGate`] `None`: Eden does not keep them yet).

use super::{
    ATTRIBUTE_COUNT, BAR, EQUIP_ITEMS, EQUIP_MODS, EquipItem, EquipTemplate, PVP_ITEM_COUNT,
    SkillTemplate, TemplateTables,
};
use crate::pvp_catalogue::PvpCatalogue;

/// The error bits of the two can-apply tests.
pub mod error {
    /// An observer, or not in an outpost (the instance type is not 0).
    pub const NOT_HERE: u32 = 0x1;
    /// The secondary profession is not unlocked.
    pub const SECONDARY_LOCKED: u32 = 0x2;
    /// The secondary's chapter is not in the `PvE` mask.
    pub const CHAPTER_PVM: u32 = 0x4;
    /// The secondary's chapter is not in the `PvP` mask.
    pub const CHAPTER_PVP: u32 = 0x8;
    /// The primary profession differs.
    pub const PRIMARY: u32 = 0x10;
}

/// The strings of a refused load.
pub mod text {
    /// The primary differs: `%str1%` the template's primary, `%str2%` the
    /// character's, `%str3%` its name.
    pub const PRIMARY_MISMATCH: u32 = 0xb8fc;
    /// The secondary's chapter is missing from both masks: `%str1%` the
    /// profession, `%str2%` the chapter's product name.
    pub const CHAPTER_BOTH: u32 = 0xb8f9;
    /// … from the `PvE` mask only.
    pub const CHAPTER_PVM: u32 = 0xb8fa;
    /// … from the `PvP` mask only.
    pub const CHAPTER_PVP: u32 = 0xb8fb;
    /// The secondary is not unlocked: `%str1%` the profession.
    pub const SECONDARY_LOCKED: u32 = 0xb8f8;
}

/// Skill 3068: a template maps it to 411.
pub const SKILL_REMAPPED_FROM: u32 = 0xbfc;
/// What [`SKILL_REMAPPED_FROM`] becomes.
pub const SKILL_REMAPPED_TO: u32 = 0x19b;
/// The `PvP` item and unlock definitions' "any profession".
pub const PROFESSION_ANY: u8 = 11;
/// The armour slots of the equip mask: `mask & 0x1fc`.
pub const ARMOR_SLOTS: u32 = 0x1fc;
/// The last argument of `CtoS 134`.
pub const CREATE_FLAG: u8 = 0xff;
/// Saved equipment skips entries in slots 7 and 8.
const SPEC_SLOT_SKIPPED: [u32; 2] = [7, 8];
/// The longest name, in units, counting its end.
pub const NAME_MAX: usize = 0x104;
/// Characters dropped from a saved name; Eden adds `\` (a path separator).
pub const NAME_DROPPED: &[u16] = &[
    b'.' as u16,
    b'*' as u16,
    b':' as u16,
    b'/' as u16,
    b'<' as u16,
    b'>' as u16,
    b'|' as u16,
    b'"' as u16,
    b'?' as u16,
    b'\\' as u16,
];
/// The stored file's extension.
pub const FILE_EXTENSION: &str = "txt";
/// The template store path's sub-directories by template type.
///
pub const STORE_DIRS: [&str; 2] = ["Templates/Skills", "Templates/Equipment"];

/// Whether the template needs its secondary: one is set and an attribute or a
/// skill of it is in the template.
#[must_use]
pub fn requires_secondary(t: &SkillTemplate, tables: &impl TemplateTables) -> bool {
    if t.secondary == 0 {
        return false;
    }
    let attribute = t.attribute_pairs().any(|(a, _)| {
        a < ATTRIBUTE_COUNT
            && tables
                .attribute(a)
                .is_some_and(|(p, _)| u32::from(p) == t.secondary)
    });
    let bound = tables.skill_count();
    attribute
        || t.skills.iter().any(|&s| {
            s < bound
                && tables
                    .skill_columns(s)
                    .is_some_and(|(p, _)| u32::from(p) == t.secondary)
        })
}

/// Drops the secondary when nothing needs it.
pub fn remove_excess(t: &mut SkillTemplate, tables: &impl TemplateTables) {
    if !requires_secondary(t, tables) {
        t.secondary = 0;
    }
}

/// A skill as a template names it: its `PvP` alias when it has one, then
/// [`SKILL_REMAPPED_FROM`] → [`SKILL_REMAPPED_TO`].
#[must_use]
pub fn template_skill(skill: u32, tables: &impl TemplateTables) -> u32 {
    let bound = tables.skill_count();
    let s = match tables.skill_alias(skill) {
        Some(alias) if alias != bound => alias,
        _ => skill,
    };
    if s == SKILL_REMAPPED_FROM {
        SKILL_REMAPPED_TO
    } else {
        s
    }
}

/// A character's build as a skill template. `attributes` are its
/// `(attribute, rank)` pairs in order; ranks of 0 are left out, as are those
/// past [`super::ATTRIBUTES`].
#[must_use]
pub fn skill_template_of(
    primary: u8,
    secondary: u8,
    attributes: impl IntoIterator<Item = (u32, u32)>,
    bar: [u32; BAR],
    tables: &impl TemplateTables,
) -> SkillTemplate {
    let mut t = SkillTemplate {
        primary: u32::from(primary),
        secondary: u32::from(secondary),
        ..SkillTemplate::default()
    };
    let mut n = 0usize;
    for (a, rank) in attributes.into_iter().filter(|&(_, r)| r > 0) {
        let (Some(slot_a), Some(slot_r)) = (t.attributes.get_mut(n), t.ranks.get_mut(n)) else {
            break;
        };
        *slot_a = a;
        *slot_r = rank;
        n = n.saturating_add(1);
    }
    t.attribute_count = u32::try_from(n).unwrap_or(0);
    for (out, &s) in t.skills.iter_mut().zip(&bar) {
        *out = template_skill(s, tables);
    }
    remove_excess(&mut t, tables);
    t
}

/// The secondary's chapter against the account's masks (`StoC 380`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChapterGate {
    /// The template secondary's chapter.
    pub chapter: u32,
    /// The `PvP` chapter mask.
    pub pvp_mask: u32,
    /// The `PvE` chapter mask.
    pub pvm_mask: u32,
    /// The player is a `PvP` character.
    pub prebuilt: bool,
}

/// The character a skill template would apply to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillTarget {
    /// The player is observing.
    pub observer: bool,
    /// The map: 0 an outpost.
    pub map: u32,
    /// The agent's primary profession.
    pub primary: u8,
    /// The agent is the controlled one (not a hero).
    pub controlled: bool,
    /// The professions unlocked as the agent's secondary, one bit each.
    pub secondary_bits: u32,
    /// `None`: Eden keeps no chapter masks; the gate is skipped.
    pub chapter: Option<ChapterGate>,
}

/// Whether a skill template may apply: the error bits ([`error`]); 0 may apply.
#[must_use]
pub fn skills_can_apply(
    target: &SkillTarget,
    t: &SkillTemplate,
    tables: &impl TemplateTables,
) -> u32 {
    if target.observer {
        return error::NOT_HERE;
    }
    let mut err = 0;
    if target.map != 0 {
        err |= error::NOT_HERE;
    }
    if u32::from(target.primary) != t.primary {
        err |= error::PRIMARY;
    }
    if requires_secondary(t, tables) && target.controlled {
        if let Some(gate) = target.chapter {
            let bit = 1u32.checked_shl(gate.chapter).unwrap_or(0);
            let pvp_gone = gate.pvp_mask & bit == 0;
            let campaign_gone = gate.pvm_mask & bit == 0;
            let missing = if gate.prebuilt {
                pvp_gone
            } else {
                campaign_gone
            };
            if missing {
                if pvp_gone {
                    err |= error::CHAPTER_PVP;
                }
                if campaign_gone {
                    err |= error::CHAPTER_PVM;
                }
            }
        }
        let bit = 1u32.checked_shl(t.secondary).unwrap_or(0);
        if target.secondary_bits & bit == 0 {
            err |= error::SECONDARY_LOCKED;
        }
    }
    err
}

/// The orders that apply a skill template, sent in this order in one tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillApply {
    /// `CtoS 65`, when the template needs its secondary.
    pub secondary: Option<u8>,
    /// `CtoS 16`: `(attribute, rank)` × `attributeCount`.
    pub attributes: Vec<(u32, u32)>,
    /// `CtoS 93`: the eight skills.
    pub bar: [u32; BAR],
}

/// The orders for `t`, once [`skills_can_apply`] has passed.
#[must_use]
pub fn skills_apply(t: &SkillTemplate, tables: &impl TemplateTables) -> SkillApply {
    SkillApply {
        secondary: requires_secondary(t, tables)
            .then(|| u8::try_from(t.secondary).ok())
            .flatten(),
        attributes: t.attribute_pairs().collect(),
        bar: t.skills,
    }
}

/// The two `PvP` tables' profession columns.
pub trait PvpTables {
    /// The `PvP` item's profession.
    fn item_profession(&self, index: u32) -> Option<u8>;
    /// The `PvP` unlock's profession.
    fn unlock_profession(&self, index: u32) -> Option<u8>;
}

impl PvpTables for PvpCatalogue {
    fn item_profession(&self, index: u32) -> Option<u8> {
        u8::try_from(self.item(index)?.profession).ok()
    }

    fn unlock_profession(&self, index: u32) -> Option<u8> {
        u8::try_from(self.unlock(index)?.profession).ok()
    }
}

/// The character an equipment template would apply to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EquipTarget {
    /// The player is observing.
    pub observer: bool,
    /// The agent is the controlled character.
    pub controlled: bool,
    /// The player is a `PvP` character.
    pub prebuilt: bool,
    /// The map.
    pub map: u32,
    /// The agent's primary profession.
    pub primary: u8,
}

/// Whether an equipment template may apply: `(may apply, error bits, the
/// profession the armour names, 11 none)`. The controlled character must be a
/// `PvP` one: otherwise the answer is no with no bits. For it and for an observer
/// no item is looked at and the profession stays 0.
#[must_use]
pub fn equipment_can_apply(
    target: &EquipTarget,
    t: &EquipTemplate,
    pvp: &impl PvpTables,
) -> (bool, u32, u8) {
    if target.observer {
        return (false, error::NOT_HERE, 0);
    }
    if target.controlled && !target.prebuilt {
        return (false, 0, 0);
    }
    let mut profession = PROFESSION_ANY;
    let mut err = 0;
    if target.map != 0 {
        err |= error::NOT_HERE;
    }
    let mut check = |p: Option<u8>, err: &mut u32| {
        let p = p.unwrap_or(PROFESSION_ANY);
        if p != PROFESSION_ANY {
            profession = p;
            if p != target.primary {
                *err |= error::PRIMARY;
            }
        }
    };
    for item in t.used() {
        if 1u32.checked_shl(item.slot).unwrap_or(0) & ARMOR_SLOTS == 0 {
            continue;
        }
        if item.item != 0 {
            check(pvp.item_profession(item.item), &mut err);
        } else {
            let n = usize::try_from(item.mod_count).unwrap_or(0).min(EQUIP_MODS);
            for &m in item.mods.iter().take(n).rev() {
                check(pvp.unlock_profession(m), &mut err);
            }
        }
    }
    (err == 0, err, profession)
}

/// What sits in a slot now (the equipped item, the data).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Equipped {
    /// A `PvP` item (replaceable).
    pub pvp: bool,
    /// The item's `PvP` index; 0: none.
    pub pvp_index: u32,
}

/// `ItemData.flags`: a `PvP` item.
const PVP_ITEM_FLAG: u32 = 0x1000_0000;
/// The item code opcode that holds a `PvP` item's index.
const PVP_INDEX_OPCODE: u32 = 0x276;

impl Equipped {
    /// The item with `flags` (`ItemData`'s) and the code stream `codes`; an
    /// index past the table is 0.
    #[must_use]
    pub fn of(flags: u32, codes: &[u32]) -> Self {
        let pvp = flags & PVP_ITEM_FLAG != 0;
        let index = || crate::agent_model::wield::find_rvals(codes, PVP_INDEX_OPCODE, 0);
        Self {
            pvp,
            pvp_index: pvp.then(index).filter(|&i| i < PVP_ITEM_COUNT).unwrap_or(0),
        }
    }
}

/// One `CtoS 134 PvpItemCreate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PvpCreate {
    /// The `PvP` item index.
    pub item: u32,
    /// How many of `mods` go.
    pub mod_count: u32,
    /// The upgrade unlock ids.
    pub mods: [u32; EQUIP_MODS],
    /// The dye colour id.
    pub color: u32,
    /// The equip-slot id.
    pub slot: u32,
    /// [`CREATE_FLAG`].
    pub flag: u8,
}

/// The creates that apply an equipment template, one per item, in order. For the
/// controlled character a slot holding a non-`PvP` item is left alone, and
/// an item index 0 keeps the slot's own `PvP` item (with nothing there, or
/// an item without an index, the slot is skipped); for a hero every empty or
/// `PvP` slot gets the item.
pub fn equipment_apply(
    t: &EquipTemplate,
    controlled: bool,
    equipped: impl Fn(u32) -> Option<Equipped>,
) -> Vec<PvpCreate> {
    let mut out = Vec::new();
    for item in t.used() {
        let now = equipped(item.slot);
        if now.is_some_and(|e| !e.pvp) {
            continue;
        }
        let index = if controlled && item.item == 0 {
            match now.map_or(0, |e| e.pvp_index) {
                0 => continue,
                own => own,
            }
        } else {
            item.item
        };
        out.push(PvpCreate {
            item: index,
            mod_count: item.mod_count,
            mods: item.mods,
            color: item.color,
            slot: item.slot,
            flag: CREATE_FLAG,
        });
    }
    out
}

/// One PvP equipment entry (`StoC 348`): the same shape as an
/// [`EquipItem`].
pub type SpecEntry = EquipItem;

/// Saved equipment entries as a template. Entries in slots 7 and 8 are skipped
/// but still counted (the tail stays zero).
#[must_use]
pub fn equip_template_of(entries: &[SpecEntry]) -> EquipTemplate {
    let mut t = EquipTemplate {
        count: u32::try_from(entries.len().min(EQUIP_ITEMS)).unwrap_or(0),
        ..EquipTemplate::default()
    };
    let kept = entries
        .iter()
        .take(EQUIP_ITEMS)
        .filter(|e| !SPEC_SLOT_SKIPPED.contains(&e.slot));
    for (out, e) in t.items.iter_mut().zip(kept) {
        *out = *e;
    }
    t
}

/// Which [`text`] string a failed `CanApply` shows, with its arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyMessage {
    /// [`text::PRIMARY_MISMATCH`]: the template's primary, the character's.
    PrimaryMismatch {
        /// The template's primary.
        template: u8,
        /// The character's.
        character: u8,
    },
    /// A `text::CHAPTER_*` string: its id, the secondary, its chapter.
    Chapter {
        /// The string.
        id: u32,
        /// The template's secondary.
        secondary: u8,
        /// The secondary's chapter.
        chapter: u32,
    },
    /// [`text::SECONDARY_LOCKED`]: the template's secondary.
    SecondaryLocked {
        /// The template's secondary.
        secondary: u8,
    },
}

/// The message of a refused load: the first of primary, chapter, secondary that
/// `err` has; `None` for [`error::NOT_HERE`] alone (there is no text for it: the
/// load button is just disabled).
#[must_use]
pub fn can_apply_message(
    err: u32,
    template_primary: u8,
    template_secondary: u8,
    character_primary: u8,
    chapter: u32,
) -> Option<ApplyMessage> {
    if err & error::PRIMARY != 0 {
        return Some(ApplyMessage::PrimaryMismatch {
            template: template_primary,
            character: character_primary,
        });
    }
    if err & (error::CHAPTER_PVM | error::CHAPTER_PVP) != 0 {
        let id = match (err & error::CHAPTER_PVM != 0, err & error::CHAPTER_PVP != 0) {
            (true, true) => text::CHAPTER_BOTH,
            (true, false) => text::CHAPTER_PVM,
            _ => text::CHAPTER_PVP,
        };
        return Some(ApplyMessage::Chapter {
            id,
            secondary: template_secondary,
            chapter,
        });
    }
    (err & error::SECONDARY_LOCKED != 0).then_some(ApplyMessage::SecondaryLocked {
        secondary: template_secondary,
    })
}

/// [`can_apply_message`] composed as `encode(id, 10, …, 11, …, 12, …)`:
/// profession names by profession, the agent's coded name as `%str3%` when
/// given. `None` for a chapter message (Eden has no table of chapter product
/// names) or a grammar refusal.
#[must_use]
pub fn message_text(
    message: &ApplyMessage,
    name: Option<&crate::ui_strings::WireText>,
) -> Option<crate::ui_strings::WireText> {
    use eden_text::{TERM_FINAL, TERM_INTERMEDIATE, encode_u32};
    /// `%str1%`..`%str3%` segments.
    const SEGMENTS: [u16; 3] = [0x10A, 0x10B, 0x10C];
    let profession = |p: u8| crate::labels::profession_string_id(p);
    let (id, nested): (u32, Vec<u32>) = match *message {
        ApplyMessage::PrimaryMismatch {
            template,
            character,
        } => (
            text::PRIMARY_MISMATCH,
            vec![profession(template)?, profession(character)?],
        ),
        ApplyMessage::SecondaryLocked { secondary } => {
            (text::SECONDARY_LOCKED, vec![profession(secondary)?])
        }
        ApplyMessage::Chapter { .. } => return None,
    };
    let mut units = encode_u32(id);
    for (&segment, &inner) in SEGMENTS.iter().zip(&nested) {
        units.push(segment);
        units.extend(encode_u32(inner));
        units.push(TERM_INTERMEDIATE);
    }
    if let (ApplyMessage::PrimaryMismatch { .. }, Some(name)) = (message, name)
        && let Some(&segment) = SEGMENTS.get(nested.len())
    {
        let inner = name.units();
        let inner = match inner.split_last() {
            Some((&TERM_FINAL, rest)) => rest,
            _ => inner,
        };
        units.push(segment);
        units.extend_from_slice(inner);
        units.push(TERM_INTERMEDIATE);
    }
    units.push(TERM_FINAL);
    crate::chat::line::valid(&units).then(|| crate::ui_strings::WireText::from_wire(units))
}

/// `%str1% %num1%`: one attribute and its rank on the summary's line.
pub const ATTRIBUTE_RANK: u32 = 0xb8f4;
/// The separator between two attributes (string id 9).
pub const ATTRIBUTE_SEPARATOR: u32 = 9;

/// The attribute line of a template's summary: the pairs sorted by rank, largest
/// first (a bubble sort swapping on a strictly larger rank), then composed from
/// the last back to the first as `encode(`[`ATTRIBUTE_RANK`]`, 1, rank, 10, the
/// attribute's name)`, each joined to the line so far by `concat(line,
/// `[`ATTRIBUTE_SEPARATOR`]`)`: the lowest rank reads first. `None` with no
/// attribute (the line is hidden), when `name_id` has no name, or on a grammar
/// refusal.
#[must_use]
pub fn attribute_line(
    t: &SkillTemplate,
    name_id: impl Fn(u32) -> Option<u32>,
) -> Option<crate::ui_strings::WireText> {
    use eden_text::{CONCAT_CODED, TERM_FINAL, TERM_INTERMEDIATE, encode_u32};
    /// `%num1%`.
    const NUM1: u16 = 0x101;
    let mut pairs: Vec<(u32, u32)> = t.attribute_pairs().collect();
    for end in (1..pairs.len()).rev() {
        for i in 0..end {
            let next = i.saturating_add(1);
            if pairs.get(i).map(|p| p.1) < pairs.get(next).map(|p| p.1) {
                pairs.swap(i, next);
            }
        }
    }
    let mut units = Vec::new();
    for &(attribute, rank) in pairs.iter().rev() {
        if !units.is_empty() {
            units.push(CONCAT_CODED);
            units.extend(encode_u32(ATTRIBUTE_SEPARATOR));
            units.push(CONCAT_CODED);
        }
        units.extend(encode_u32(ATTRIBUTE_RANK));
        units.push(NUM1);
        units.extend(encode_u32(rank));
        units.push(eden_text::PARAM_SEGMENT_FIRST);
        units.extend(encode_u32(name_id(attribute)?));
        units.push(TERM_INTERMEDIATE);
    }
    if units.is_empty() {
        return None;
    }
    units.push(TERM_FINAL);
    crate::chat::line::valid(&units).then(|| crate::ui_strings::WireText::from_wire(units))
}

/// The line that sends a template to chat: `[<name>;<code>]`; the chat window
/// adds its channel's prefix.
#[must_use]
pub fn chat_text(name: &[u16], code: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(name.len().saturating_add(code.len()).saturating_add(3));
    out.push(u16::from(b'['));
    out.extend_from_slice(name);
    out.push(u16::from(b';'));
    out.extend_from_slice(code);
    out.push(u16::from(b']'));
    out
}

/// Windows device names a file may not take, whatever its extension
/// (Eden's file names: the templates' and the profiles').
const DEVICE_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Whether `stem` is a Windows device name ([`DEVICE_NAMES`], any case).
#[must_use]
pub fn is_device_name(stem: &str) -> bool {
    DEVICE_NAMES.iter().any(|r| stem.eq_ignore_ascii_case(r))
}

/// A template's name as it is saved: leading units up to a space dropped, then
/// leading dots; units below a space and [`NAME_DROPPED`] dropped; at most
/// [`NAME_MAX`] − 1 kept; trailing spaces trimmed. `None` when nothing is left.
#[must_use]
pub fn clean_name(name: &[u16]) -> Option<Vec<u16>> {
    let space = u16::from(b' ');
    let dot = u16::from(b'.');
    let start = name
        .iter()
        .position(|&u| !(1..=space).contains(&u))
        .unwrap_or(name.len());
    let rest = name.get(start..).unwrap_or_default();
    let rest = rest
        .iter()
        .position(|&u| u != dot)
        .and_then(|i| rest.get(i..))
        .unwrap_or_default();
    let mut out: Vec<u16> = rest
        .iter()
        .take_while(|&&u| u != 0)
        .copied()
        .filter(|&u| u >= space && !NAME_DROPPED.contains(&u))
        .take(NAME_MAX - 1)
        .collect();
    while out.last().is_some_and(|&u| u <= space) {
        out.pop();
    }
    (!out.is_empty()).then_some(out)
}
