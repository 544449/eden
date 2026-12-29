//! GWToolbox's skill and profession pickers' rules (`Utils/SkillPlayability`,
//! `Utils/SkillPicker`, `Utils/ProfessionPicker` at `048730134`): which
//! skills a player can pick, how the grid is filtered, grouped and ordered,
//! and a pick's toggle. No UI.
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `kUnlockedSkills`, `IsUnlockedSkill` | [`UNLOCKED_SKILLS`], [`is_unlocked`] |
//! | `IsPlayerSkill` (the record's half) | [`is_player_skill`] |
//! | `Update` (English name and description: placeholders, "(monster only)", one per name) | [`playable`] |
//! | `Option`, `Matches`, `GroupKey`, `ByAttributeTitleThenName`, `DrawGrid`'s groups | [`Choice`], [`matches()`], [`grid`] |
//! | the grid's click (`erase` / `push_back`) | [`toggle`] |
//!
//! Source: rules transcribed from GWToolbox++ `Utils/SkillPlayability.cpp`,
//! `Utils/SkillPicker.cpp`, `Utils/ProfessionPicker.cpp`.

use std::collections::{BTreeMap, HashSet};

use crate::skill::{SkillFlags, SkillRecord, SkillType, TITLE_NONE};

/// `kUnlockedSkills`: one bit per skill id (bit `id % 32` of word `id / 32`),
/// the skills an account can unlock (GWToolbox's table).
pub const UNLOCKED_SKILLS: [u32; 70] = [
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

/// `AttributeByte::Mysticism`, the last attribute.
pub const LAST_ATTRIBUTE: u8 = 44;
/// `SkillID::Resurrection_Signet`, the one skill of no profession, attribute
/// or title a player has.
pub const RESURRECTION_SIGNET: u32 = 2;
/// The English names GWToolbox drops as placeholders.
pub const PLACEHOLDER_NAMES: [&str; 2] = ["...", "REMOVE"];
/// The English description's mark of a monster skill.
pub const MONSTER_ONLY: &str = "(monster only)";

/// `IsUnlockedSkill`.
#[must_use]
pub fn is_unlocked(id: u32) -> bool {
    let (word, bit) = (id >> 5, id & 31);
    usize::try_from(word)
        .ok()
        .and_then(|i| UNLOCKED_SKILLS.get(i))
        .is_some_and(|w| w & (1 << bit) != 0)
}

/// `IsPlayerSkill`: playable and not a PvP version, not a disguise, unlocked
/// unless PvE-only, and of a title, an attribute or a profession (or
/// Resurrection Signet).
#[must_use]
pub fn is_player_skill(r: &SkillRecord) -> bool {
    if r.flags.has(SkillFlags::UNPLAYABLE)
        || r.flags.has(SkillFlags::PVP_ALIASED)
        || r.skill_type == SkillType::DISGUISE
    {
        return false;
    }
    if !r.flags.has(SkillFlags::PVE_ONLY) && !is_unlocked(r.id.0) {
        return false;
    }
    r.title < TITLE_NONE
        || r.attribute <= LAST_ATTRIBUTE
        || r.profession != 0
        || r.id.0 == RESURRECTION_SIGNET
}

/// `Update`'s second pass over the player skills in id order with their
/// English name and description: a skill of no name, a placeholder name or
/// a monster-only description is dropped, then all but the first of each
/// name.
#[must_use]
pub fn playable<'a>(candidates: impl IntoIterator<Item = (u32, &'a str, &'a str)>) -> Vec<u32> {
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter(|(_, name, description)| {
            !name.is_empty()
                && !PLACEHOLDER_NAMES.contains(name)
                && !description.contains(MONSTER_ONLY)
        })
        .filter(|(_, name, _)| seen.insert(*name))
        .map(|(id, ..)| id)
        .collect()
}

/// One skill in the grid (`Option`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The skill id.
    pub id: u32,
    /// Its name in the interface's language.
    pub name: String,
    /// The profession (0: none).
    pub profession: u8,
    /// The campaign.
    pub campaign: u32,
    /// Elite.
    pub elite: bool,
    /// The attribute.
    pub attribute: u8,
    /// The title.
    pub title: u8,
}

impl Choice {
    /// A record's choice, named `name`.
    #[must_use]
    pub fn of(r: &SkillRecord, name: String) -> Self {
        Self {
            id: r.id.0,
            name,
            profession: r.profession,
            campaign: r.campaign,
            elite: r.flags.has(SkillFlags::ELITE),
            attribute: r.attribute,
            title: r.title,
        }
    }
}

/// How the grid is grouped (`Organise`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Organise {
    /// By profession, each group by attribute, title, then name.
    #[default]
    Profession,
    /// By campaign, each under its name.
    Campaign,
}

/// The filter menu's picks (`PickerState`): none of a kind = every one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    /// Professions (0 = none).
    pub professions: Vec<u8>,
    /// Campaigns.
    pub campaigns: Vec<u32>,
}

/// `Matches`: in the filters and its name (lowercase) holds `needle`
/// (lowercase; empty: any).
#[must_use]
pub fn matches(c: &Choice, f: &Filters, needle: &str) -> bool {
    (f.professions.is_empty() || f.professions.contains(&c.profession))
        && (f.campaigns.is_empty() || f.campaigns.contains(&c.campaign))
        && (needle.is_empty() || c.name.to_lowercase().contains(needle))
}

/// `DrawGrid`'s groups: the matching choices (indices into `choices`, which
/// are sorted by name) by profession or campaign, keys ascending; a
/// profession group by attribute, title, then name.
#[must_use]
pub fn grid(
    choices: &[Choice],
    organise: Organise,
    f: &Filters,
    needle: &str,
) -> Vec<(u32, Vec<usize>)> {
    let mut groups: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (i, c) in choices.iter().enumerate() {
        if matches(c, f, needle) {
            let key = match organise {
                Organise::Profession => u32::from(c.profession),
                Organise::Campaign => c.campaign,
            };
            groups.entry(key).or_default().push(i);
        }
    }
    if organise == Organise::Profession {
        let key = |i: usize| {
            choices
                .get(i)
                .map(|c| (c.attribute, c.title, c.name.as_str()))
        };
        for members in groups.values_mut() {
            members.sort_by(|&a, &b| key(a).cmp(&key(b)));
        }
    }
    groups.into_iter().collect()
}

/// A grid click: `id` taken out of `selected`, or added last.
pub fn toggle<T: PartialEq>(selected: &mut Vec<T>, id: T) {
    if let Some(at) = selected.iter().position(|s| *s == id) {
        selected.remove(at);
    } else {
        selected.push(id);
    }
}

#[cfg(test)]
mod tests;
