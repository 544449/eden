//! GWToolbox's `/exportskills` (`ChatCommands.cpp`
//! `CmdExportSkills` 852 → `SkillListingWindow::ExportToJSON` 250–265 and
//! `WriteJsonFile` 267–326, `Skill::ToJson` 547–642, `GetSkillType`
//! 644–726, `Description` / `Concise` 728–770, `GWWDescription` /
//! `GWWConcise` 202–248, the name tables 26–172; `SkillListingWindow.h`
//! `skilllist_export` 10–109) from Eden's skill
//! table: `skills.json`, schema 2, without the Skill List window.
//!
//! **The columns** are read from each row as the exe holds it
//! (`crate::skill::SkillData::raw_row`, GWCA `Skill`'s layout), so every
//! numeric key is filled. **The texts** (`name`, `description_raw`,
//! `concise_raw`) are decoded by the string service in the game's
//! language, as GWToolbox's `AsyncDecodeStr`; the description and concise are
//! asked with GWToolbox's three parameters ([`text_wire`]).
//!
//! **What Eden fills differently**:
//! - `is_unused` is always `false`: GWCA's `unused_skill_ids` list is not
//!   Eden's;
//! - the texts are Eden's decode's plain text (markup dropped);
//!   GWToolbox's `AsyncDecodeStr` output keeps what the game's decoding
//!   gives (assumed the same words);
//! - the floats are written in Rust's shortest form (glaze's is the
//!   shortest too: assumed the same digits).
//!
//! Source: behaviour transcribed from GWToolbox++ `SkillListingWindow.cpp`
//! / `.h` and GWCA `Skill.h`, `Constants.h`.

use std::fmt::Write as _;

use crate::skill::RECORD_LEN;

/// The file's name (`Resources::GetPath(L"skills.json")`).
pub const FILE_NAME: &str = "skills.json";
/// `meta.schema_version`.
pub const SCHEMA_VERSION: i64 = 2;
/// `meta.generator` (**OURS**: GWToolbox writes
/// `GWToolboxpp/SkillListingWindow`).
pub const GENERATOR: &str = "Eden/exportskills";
/// `kExportDecodeTimeout`: the longest the export waits for its texts.
pub const DECODE_TIMEOUT_SECS: f32 = 8.0;

/// GWCA `Range::Touch`.
const RANGE_TOUCH: f32 = 144.0;
/// GWCA `Range::Spellcast`.
const RANGE_SPELLCAST: f32 = 1248.0;

/// A field of a raw row.
fn word(row: &[u8; RECORD_LEN], at: usize) -> u32 {
    row.get(at..)
        .and_then(|r| r.first_chunk::<4>())
        .map_or(0, |b| u32::from_le_bytes(*b))
}

fn byte(row: &[u8; RECORD_LEN], at: usize) -> u32 {
    row.get(at).copied().map_or(0, u32::from)
}

fn half(row: &[u8; RECORD_LEN], at: usize) -> u32 {
    row.get(at..)
        .and_then(|r| r.first_chunk::<2>())
        .map_or(0, |b| u32::from(u16::from_le_bytes(*b)))
}

fn float(row: &[u8; RECORD_LEN], at: usize) -> f32 {
    f32::from_bits(word(row, at))
}

/// GWCA `Skill`'s offsets.
mod at {
    pub(super) const ID: usize = 0x00;
    pub(super) const CAMPAIGN: usize = 0x08;
    pub(super) const TYPE: usize = 0x0C;
    pub(super) const SPECIAL: usize = 0x10;
    pub(super) const COMBO_REQ: usize = 0x14;
    pub(super) const EFFECT1: usize = 0x18;
    pub(super) const CONDITION: usize = 0x1C;
    pub(super) const EFFECT2: usize = 0x20;
    pub(super) const WEAPON_REQ: usize = 0x24;
    pub(super) const PROFESSION: usize = 0x28;
    pub(super) const ATTRIBUTE: usize = 0x29;
    pub(super) const TITLE: usize = 0x2A;
    pub(super) const PVP_ID: usize = 0x2C;
    pub(super) const COMBO: usize = 0x30;
    pub(super) const TARGET: usize = 0x31;
    pub(super) const EQUIP_TYPE: usize = 0x33;
    pub(super) const OVERCAST: usize = 0x34;
    pub(super) const ENERGY: usize = 0x35;
    pub(super) const HEALTH: usize = 0x36;
    pub(super) const ADRENALINE: usize = 0x38;
    pub(super) const ACTIVATION: usize = 0x3C;
    pub(super) const AFTERCAST: usize = 0x40;
    pub(super) const DURATION0: usize = 0x44;
    pub(super) const DURATION15: usize = 0x48;
    pub(super) const RECHARGE: usize = 0x4C;
    pub(super) const ARGUMENTS: usize = 0x58;
    pub(super) const SCALE0: usize = 0x5C;
    pub(super) const SCALE15: usize = 0x60;
    pub(super) const BONUS0: usize = 0x64;
    pub(super) const BONUS15: usize = 0x68;
    pub(super) const AOE: usize = 0x6C;
    pub(super) const CONST_EFFECT: usize = 0x70;
    pub(super) const ANIMATIONS: usize = 0x74;
    pub(super) const ICON: usize = 0x8C;
    pub(super) const ICON_2: usize = 0x90;
    pub(super) const ICON_HI: usize = 0x94;
    pub(super) const NAME: usize = 0x98;
    pub(super) const CONCISE: usize = 0x9C;
    pub(super) const DESCRIPTION: usize = 0xA0;
}

/// A row's string ids: `(name, description, concise)`.
#[must_use]
pub fn text_ids(row: &[u8; RECORD_LEN]) -> (u32, u32, u32) {
    (
        word(row, at::NAME),
        word(row, at::DESCRIPTION),
        word(row, at::CONCISE),
    )
}

/// `Description` / `Concise`'s coded string for text `id` of `row`:
/// `UInt32ToEncStr(id)` then `%str1..3%` each string 4 (`\x104`) with
/// `%num1%` the scale, bonus scale and duration (their rank-0 value when
/// both ends agree, else 991 / 992 / 993), each `0x100 +` it as one
/// `wchar_t` (wrapping, as `%c` does); terminated. `None` for id 0
/// (GWToolbox asks nothing).
#[must_use]
pub fn text_wire(row: &[u8; RECORD_LEN], id: u32) -> Option<Vec<u16>> {
    if id == 0 {
        return None;
    }
    let pick = |lo: usize, hi: usize, marker: u32| {
        let (a, b) = (word(row, lo), word(row, hi));
        let v = if a == b { a } else { marker };
        #[allow(
            clippy::cast_possible_truncation,
            reason = "`%c` of a wchar_t: 16 bits"
        )]
        let unit = 0x100_u32.wrapping_add(v) as u16;
        unit
    };
    let mut out = eden_text::encode_u32(id);
    for (slot, unit) in [
        (0x10A, pick(at::SCALE0, at::SCALE15, 991)),
        (0x10B, pick(at::BONUS0, at::BONUS15, 992)),
        (0x10C, pick(at::DURATION0, at::DURATION15, 993)),
    ] {
        out.extend([slot, 0x104, 0x101, unit, 0x1]);
    }
    out.push(eden_text::TERM_FINAL);
    Some(out)
}

/// [`text_wire`] as the string service's wire text.
#[must_use]
pub fn text_wire_text(row: &[u8; RECORD_LEN], id: u32) -> Option<crate::ui_strings::WireText> {
    text_wire(row, id).map(crate::ui_strings::WireText::from_wire)
}

/// `ProfessionToString`.
#[must_use]
pub const fn profession_name(p: u32) -> &'static str {
    match p {
        0 => "None",
        1 => "Warrior",
        2 => "Ranger",
        3 => "Monk",
        4 => "Necromancer",
        5 => "Mesmer",
        6 => "Elementalist",
        7 => "Assassin",
        8 => "Ritualist",
        9 => "Paragon",
        10 => "Dervish",
        _ => "Unknown",
    }
}

/// `AttributeToString` (GWCA `Attribute`'s values).
#[must_use]
pub const fn attribute_name(a: u32) -> &'static str {
    match a {
        0 => "FastCasting",
        1 => "IllusionMagic",
        2 => "DominationMagic",
        3 => "InspirationMagic",
        4 => "BloodMagic",
        5 => "DeathMagic",
        6 => "SoulReaping",
        7 => "Curses",
        8 => "AirMagic",
        9 => "EarthMagic",
        10 => "FireMagic",
        11 => "WaterMagic",
        12 => "EnergyStorage",
        13 => "HealingPrayers",
        14 => "SmitingPrayers",
        15 => "ProtectionPrayers",
        16 => "DivineFavor",
        17 => "Strength",
        18 => "AxeMastery",
        19 => "HammerMastery",
        20 => "Swordsmanship",
        21 => "Tactics",
        22 => "BeastMastery",
        23 => "Expertise",
        24 => "WildernessSurvival",
        25 => "Marksmanship",
        29 => "DaggerMastery",
        30 => "DeadlyArts",
        31 => "ShadowArts",
        32 => "Communing",
        33 => "RestorationMagic",
        34 => "ChannelingMagic",
        35 => "CriticalStrikes",
        36 => "SpawningPower",
        37 => "SpearMastery",
        38 => "Command",
        39 => "Motivation",
        40 => "Leadership",
        41 => "ScytheMastery",
        42 => "WindPrayers",
        43 => "EarthPrayers",
        44 => "Mysticism",
        0xFF => "None",
        _ => "Unknown",
    }
}

/// `CampaignToString`.
#[must_use]
pub const fn campaign_name(c: u32) -> &'static str {
    match c {
        0 => "Core",
        1 => "Prophecies",
        2 => "Factions",
        3 => "Nightfall",
        4 => "EyeOfTheNorth",
        5 => "BonusMissionPack",
        _ => "Unknown",
    }
}

/// `SkillTypeToString` (GWCA `SkillType`'s values).
#[must_use]
pub const fn type_name(t: u32) -> &'static str {
    match t {
        1 => "Bounty",
        2 => "Scroll",
        3 => "Stance",
        4 => "Hex",
        5 => "Spell",
        6 => "Enchantment",
        7 => "Signet",
        8 => "Condition",
        9 => "Well",
        10 => "Skill",
        11 => "Ward",
        12 => "Glyph",
        13 => "Title",
        14 => "Attack",
        15 => "Shout",
        16 => "Skill2",
        17 => "Passive",
        18 => "Environmental",
        19 => "Preparation",
        20 => "PetAttack",
        21 => "Trap",
        22 => "Ritual",
        23 => "EnvironmentalTrap",
        24 => "ItemSpell",
        25 => "WeaponSpell",
        26 => "Form",
        27 => "Chant",
        28 => "EchoRefrain",
        29 => "Disguise",
        _ => "Unknown",
    }
}

/// `SkillTargetToString`.
#[must_use]
pub const fn target_name(t: u32) -> &'static str {
    match t {
        0 => "No_Target",
        1 => "Animal",
        3 => "Ally",
        4 => "Other_Ally",
        5 => "Foe",
        6 => "Party_Member",
        14 => "Animated_Undead_Ally",
        16 => "Initial_Location",
        _ => "Unknown",
    }
}

/// `GetSkillType`: the label the GWW-style texts start with.
#[must_use]
pub fn type_label(row: &[u8; RECORD_LEN]) -> String {
    let special = word(row, at::SPECIAL);
    let elite = if special & 0x4 != 0 { "Elite " } else { "" };
    let kind = match word(row, at::TYPE) {
        3 => "Stance",
        4 => "Hex Spell",
        5 => "Spell",
        6 if special & 0x80_0000 != 0 => "Flash Enchantment Spell",
        6 => "Enchantment Spell",
        7 => "Signet",
        9 => "Well Spell",
        10 => "Touch Skill",
        11 => "Ward Spell",
        12 => "Glyph",
        14 => match word(row, at::WEAPON_REQ) {
            1 => "Axe Attack",
            2 => "Bow Attack",
            8 => match byte(row, at::COMBO) {
                1 => "Lead Attack",
                2 => "Off-Hand Attack",
                3 => "Dual Attack",
                _ => "Dagger Attack",
            },
            16 => "Hammer Attack",
            32 => "Scythe Attack",
            64 => "Spear Attack",
            70 => "Ranged Attack",
            128 => "Sword Attack",
            _ => "Melee Attack",
        },
        15 => "Shout",
        19 => "Preparation",
        20 => "Pet Attack",
        21 => "Trap",
        22 => match byte(row, at::PROFESSION) {
            8 => "Binding Ritual",
            2 => "Nature Ritual",
            _ => "Ebon Vanguard Ritual",
        },
        24 => "Item Spell",
        25 => "Weapon Spell",
        26 => "Form",
        27 => "Chant",
        28 => "Echo",
        _ => "Skill",
    };
    format!("{elite}{kind}")
}

/// `GWWDescription` / `GWWConcise`: `raw` with `991` / `992` / `993` each
/// replaced by its `a..b` range (the search going on past each
/// replacement), then `"<type label>. "` before it; empty for an empty
/// `raw`.
#[must_use]
pub fn filled(row: &[u8; RECORD_LEN], raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let mut s = raw.to_owned();
    for (marker, lo, hi) in [
        ("991", at::SCALE0, at::SCALE15),
        ("992", at::BONUS0, at::BONUS15),
        ("993", at::DURATION0, at::DURATION15),
    ] {
        let range = format!(
            "{}..{}",
            word(row, lo).cast_signed(),
            word(row, hi).cast_signed()
        );
        let mut pos = 0;
        while let Some(found) = s.get(pos..).and_then(|rest| rest.find(marker)) {
            let start = pos.saturating_add(found);
            s.replace_range(start..start.saturating_add(marker.len()), &range);
            pos = start.saturating_add(range.len());
        }
    }
    format!("{}. {s}", type_label(row))
}

/// GWCA `GetCastingRange` (`CastingRange`).
#[must_use]
pub fn casting_range(row: &[u8; RECORD_LEN]) -> f32 {
    let special = word(row, at::SPECIAL);
    if byte(row, at::TARGET) == 0 {
        0.0
    } else if special & 0x2 != 0 {
        RANGE_TOUCH
    } else if special & 0x8 != 0 {
        RANGE_SPELLCAST / 2.0
    } else {
        RANGE_SPELLCAST
    }
}

/// GWCA `GetEnergyCost`.
#[must_use]
pub const fn energy_cost(raw: u32) -> u32 {
    match raw {
        11 => 15,
        12 => 25,
        other => other,
    }
}

/// One skill's decoded texts (empty while not decoded).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Texts {
    /// `Name`.
    pub name: String,
    /// `Description`.
    pub description: String,
    /// `Concise`.
    pub concise: String,
    /// `IsDecoded`.
    pub complete: bool,
}

/// A JSON string literal.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len().saturating_add(2));
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A JSON object of `pairs`, in order.
fn object(pairs: &[(&str, String)]) -> String {
    let body: Vec<String> = pairs
        .iter()
        .map(|(k, v)| format!("{}:{v}", quote(k)))
        .collect();
    format!("{{{}}}", body.join(","))
}

/// `Skill::ToJson` of `row` with its `texts`, as `SkillJson`'s keys in its
/// order.
#[must_use]
pub fn skill_json(row: &[u8; RECORD_LEN], texts: &Texts) -> String {
    let n = |v: u32| v.to_string();
    let f = |v: f32| v.to_string();
    let b = |v: bool| v.to_string();
    let special = word(row, at::SPECIAL);
    let flag = |bit: u32| special & bit != 0;
    let arguments = word(row, at::ARGUMENTS);
    let animation = |i: usize| word(row, at::ANIMATIONS.saturating_add(i.saturating_mul(4)));
    let duration0 = word(row, at::DURATION0);
    let skill_id = word(row, at::ID);
    let flags = object(&[
        ("is_elite", b(flag(0x4))),
        ("is_pvp", b(flag(0x40_0000))),
        ("is_pve", b(flag(0x8_0000))),
        ("is_touch_range", b(flag(0x2))),
        ("is_half_range", b(flag(0x8))),
        ("is_resurrection", b(!flag(0x800))),
        ("exploits_corpse", b(flag(0x4_0000))),
        ("causes_health_degen", b(flag(0x200))),
        ("has_exhaustion", b(flag(0x1))),
        ("is_stacking", b(flag(0x1_0000))),
        ("is_non_stacking", b(flag(0x2_0000))),
        ("is_maintained", b(duration0 == 0x2_0000)),
        ("is_flash_enchant", b(flag(0x80_0000))),
        ("is_playable", b(!flag(0x200_0000))),
        ("is_unused", b(false)),
    ]);
    let (name_id, description_id, concise_id) = text_ids(row);
    object(&[
        ("id", n(skill_id)),
        ("pvp_id", n(word(row, at::PVP_ID))),
        ("name_id", n(name_id)),
        ("description_id", n(description_id)),
        ("concise_id", n(concise_id)),
        ("name", quote(&texts.name)),
        ("description_raw", quote(&texts.description)),
        ("concise_raw", quote(&texts.concise)),
        (
            "description_filled",
            quote(&filled(row, &texts.description)),
        ),
        ("concise_filled", quote(&filled(row, &texts.concise))),
        ("type_label", quote(&type_label(row))),
        ("decode_complete", b(texts.complete)),
        (
            "profession",
            quote(profession_name(byte(row, at::PROFESSION))),
        ),
        ("profession_id", n(byte(row, at::PROFESSION))),
        ("attribute", quote(attribute_name(byte(row, at::ATTRIBUTE)))),
        ("attribute_id", n(byte(row, at::ATTRIBUTE))),
        ("campaign", quote(campaign_name(word(row, at::CAMPAIGN)))),
        ("campaign_id", n(word(row, at::CAMPAIGN))),
        ("type", quote(type_name(word(row, at::TYPE)))),
        ("type_id", n(word(row, at::TYPE))),
        ("target", quote(target_name(byte(row, at::TARGET)))),
        ("target_id", n(byte(row, at::TARGET))),
        ("title_id", n(half(row, at::TITLE))),
        ("skill_equip_type", n(byte(row, at::EQUIP_TYPE))),
        ("energy_cost", n(energy_cost(byte(row, at::ENERGY)))),
        ("energy_cost_raw", n(byte(row, at::ENERGY))),
        ("adrenaline_cost", n(word(row, at::ADRENALINE))),
        ("health_sacrifice", n(byte(row, at::HEALTH))),
        ("overcast", n(byte(row, at::OVERCAST))),
        ("activation", f(float(row, at::ACTIVATION))),
        ("aftercast", f(float(row, at::AFTERCAST))),
        ("recharge_ms", n(word(row, at::RECHARGE))),
        ("scale0", n(word(row, at::SCALE0))),
        ("scale15", n(word(row, at::SCALE15))),
        ("bonus_scale0", n(word(row, at::BONUS0))),
        ("bonus_scale15", n(word(row, at::BONUS15))),
        ("duration0", n(duration0)),
        ("duration15", n(word(row, at::DURATION15))),
        ("skill_arguments", n(arguments)),
        ("uses_duration", b(arguments & 0x1 != 0)),
        ("uses_scale", b(arguments & 0x2 != 0)),
        ("uses_bonus_scale", b(arguments & 0x4 != 0)),
        ("aoe_range", f(float(row, at::AOE))),
        ("casting_range", f(casting_range(row))),
        ("const_effect", f(float(row, at::CONST_EFFECT))),
        ("combo", n(byte(row, at::COMBO))),
        ("combo_req", n(word(row, at::COMBO_REQ))),
        ("weapon_req", n(word(row, at::WEAPON_REQ))),
        ("caster_overhead_animation_id", n(animation(0))),
        ("caster_body_animation_id", n(animation(1))),
        ("target_body_animation_id", n(animation(2))),
        ("target_overhead_animation_id", n(animation(3))),
        ("projectile_animation_1_id", n(animation(4))),
        ("projectile_animation_2_id", n(animation(5))),
        ("icon_file_id", n(word(row, at::ICON))),
        ("icon_file_id_2", n(word(row, at::ICON_2))),
        ("icon_file_id_hi_res", n(word(row, at::ICON_HI))),
        ("effect1", n(word(row, at::EFFECT1))),
        ("effect2", n(word(row, at::EFFECT2))),
        ("condition", n(word(row, at::CONDITION))),
        ("special", n(special)),
        ("flags", flags),
    ])
}

/// `WriteJsonFile`'s document: `meta` then `skills` (each
/// [`skill_json`]), compact.
#[must_use]
pub fn export_json(
    skills: &[String],
    total_slots: usize,
    incomplete: usize,
    now_unix: i64,
) -> String {
    let meta = object(&[
        ("schema_version", SCHEMA_VERSION.to_string()),
        ("generator", quote(GENERATOR)),
        ("timestamp_unix", now_unix.to_string()),
        ("total_skill_slots", total_slots.to_string()),
        ("exported_count", skills.len().to_string()),
        ("incomplete_decode_count", incomplete.to_string()),
    ]);
    format!("{{\"meta\":{meta},\"skills\":[{}]}}", skills.join(","))
}

/// The chat line once written (`WriteJsonFile`'s `WriteChat`, without the
/// file link markup Eden's chat does not take): `path`, and the incomplete
/// count when any; in `language` (**OURS**: GWToolbox's is English).
#[must_use]
pub fn done_line(
    path: &str,
    incomplete: usize,
    exported: usize,
    language: crate::ui_strings::Language,
) -> String {
    use crate::eden_text::{EdenText, resolve_words};
    let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    let text = if incomplete > 0 {
        EdenText::SkillsExportedIncomplete
    } else {
        EdenText::SkillsExported
    };
    resolve_words(text, [n(incomplete), n(exported), 0], [path, ""], language)
}

#[cfg(test)]
mod tests;
