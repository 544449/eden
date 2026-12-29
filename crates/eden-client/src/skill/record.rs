//! One skill table row, typed: the columns a consumer in the client reads.
//! Unread columns are not decoded.
//!
//! Field *names* follow GWCA `GameEntities/Skill.h` where it has one
//! (identifiers only); every offset and meaning below is the client's.

use super::SkillId;

/// Bytes per row: the skill table's row stride.
pub const RECORD_LEN: usize = 0xa4;

/// `+0x29`'s "no attribute" value.
pub const ATTRIBUTE_NONE: u8 = 0x33;

/// `+0x2A`'s "not title-scaled" value.
pub const TITLE_NONE: u8 = 0x30;

/// The skill type, `+0x0C`. Names are GWCA's, used as identifiers; the values
/// are the cases the type line switches on.
///
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SkillType(pub u32);

impl SkillType {
    /// 1.
    pub const BOUNTY: Self = Self(1);
    /// 2.
    pub const SCROLL: Self = Self(2);
    /// 3.
    pub const STANCE: Self = Self(3);
    /// 4.
    pub const HEX: Self = Self(4);
    /// 5.
    pub const SPELL: Self = Self(5);
    /// 6.
    pub const ENCHANTMENT: Self = Self(6);
    /// 7.
    pub const SIGNET: Self = Self(7);
    /// 8. A condition gets no attribute line.
    pub const CONDITION: Self = Self(8);
    /// 9.
    pub const WELL: Self = Self(9);
    /// 10.
    pub const SKILL: Self = Self(10);
    /// 11.
    pub const WARD: Self = Self(11);
    /// 12.
    pub const GLYPH: Self = Self(12);
    /// 13.
    pub const TITLE: Self = Self(13);
    /// 14: the type line comes from `+0x24` and `+0x30`.
    pub const ATTACK: Self = Self(14);
    /// 15.
    pub const SHOUT: Self = Self(15);
    /// 16 (GWCA "Skill2").
    pub const SKILL2: Self = Self(16);
    /// 17: no type line.
    pub const PASSIVE: Self = Self(17);
    /// 18: no type line.
    pub const ENVIRONMENTAL: Self = Self(18);
    /// 19.
    pub const PREPARATION: Self = Self(19);
    /// 20.
    pub const PET_ATTACK: Self = Self(20);
    /// 21.
    pub const TRAP: Self = Self(21);
    /// 22: the type line comes from `+0x28` / `+0x2A`.
    pub const RITUAL: Self = Self(22);
    /// 23.
    pub const ENVIRONMENTAL_TRAP: Self = Self(23);
    /// 24.
    pub const ITEM_SPELL: Self = Self(24);
    /// 25.
    pub const WEAPON_SPELL: Self = Self(25);
    /// 26.
    pub const FORM: Self = Self(26);
    /// 27.
    pub const CHANT: Self = Self(27);
    /// 28.
    pub const ECHO_REFRAIN: Self = Self(28);
    /// 29: no type line in a costume mission.
    pub const DISGUISE: Self = Self(29);
}

/// The flag word, `+0x10`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SkillFlags(pub u32);

impl SkillFlags {
    /// `1`: the tooltip shows the overcast stat only with it.
    pub const OVERCAST: u32 = 0x1;
    /// Touch.
    pub const TOUCH: u32 = 0x2;
    /// Elite; also the bar icon's gold frame.
    pub const ELITE: u32 = 0x4;
    /// Half range.
    pub const HALF_RANGE: u32 = 0x8;
    /// Use the `+0x2C` alias where a template is made or sent (the meaning is
    /// assumed).
    pub const PVP_ALIASED: u32 = 0x0040_0000;
    /// Selects the alternative enchantment type line (`0x16898`/`0x16899`).
    /// GWCA has no name for it.
    pub const ALT_ENCHANTMENT_LINE: u32 = 0x0080_0000;
    /// GWCA's `IsPvE` (`special & 0x80000`): a PvE-only skill.
    pub const PVE_ONLY: u32 = 0x0008_0000;
    /// GWCA's `IsPlayable` is false with it (`special & 0x2000000`).
    pub const UNPLAYABLE: u32 = 0x0200_0000;

    /// Whether every bit of `mask` is set.
    #[must_use]
    pub const fn has(self, mask: u32) -> bool {
        self.0 & mask == mask
    }
}

/// A description parameter: its value at rank 0 and at rank 15
/// (the skill param interpolates between them).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ParamPair {
    /// The low column.
    pub at_rank0: u32,
    /// The high column.
    pub at_rank15: u32,
}

/// One skill table row.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkillRecord {
    /// `+0x00`: the row's own id.
    pub id: SkillId,
    /// `+0x08`: the campaign; the skill is accessible when `(mask >> campaign) & 1`,
    /// 0 = core.
    pub campaign: u32,
    /// `+0x0C`.
    pub skill_type: SkillType,
    /// `+0x10`.
    pub flags: SkillFlags,
    /// `+0x14`: the stipulation requirement bits, `& 0x1F`.
    pub combo_req: u32,
    /// `+0x24`: the attack's weapon class flags.
    pub attack_compat: u32,
    /// `+0x28`: the profession id.
    pub profession: u8,
    /// `+0x29`: the attribute id, [`ATTRIBUTE_NONE`] for none.
    pub attribute: u8,
    /// `+0x2A`: the title id, [`TITLE_NONE`] unless title-scaled.
    pub title: u8,
    /// `+0x2C`: the `PvP` alias; the skill row count = none.
    pub pvp_alias: u32,
    /// `+0x30`: the combo state an attack provides.
    pub combo: u8,
    /// `+0x31`: the target type.
    pub target: u8,
    /// `+0x33`: GWCA's `skill_equip_type` (the name only); a template names a
    /// skill only when it is 1.
    pub equip_type: u8,
    /// `+0x34`: overcast (shown only with [`SkillFlags::OVERCAST`]).
    pub overcast: u8,
    /// `+0x35`: an index into the energy table, not the cost.
    pub energy_index: u8,
    /// `+0x36`: health sacrifice, percent.
    pub health_cost: u8,
    /// `+0x38`: adrenaline; the tooltip reads the low 16 bits.
    pub adrenaline: u32,
    /// `+0x3C`: activation, seconds.
    pub activation: f32,
    /// `+0x4C`: recharge, seconds; `0x7FFFFFFF` = none.
    pub recharge: u32,
    /// `+0x50`/`+0x54`: the skill's own cast-animation hashes, 0 = none;
    /// the cast warmup plays the first the model can animate instead of the band's
    /// release.
    pub animations: [u32; 2],
    /// `+0x5C`/`+0x60`: description `%str1%`.
    pub param1: ParamPair,
    /// `+0x64`/`+0x68`: description `%str2%`.
    pub param2: ParamPair,
    /// `+0x44`/`+0x48`: description `%str3%` (`0x20000` at rank 0 marks upkeep).
    pub param3: ParamPair,
    /// `+0x6C`, GWCA's `aoe_range` (a float, game
    /// units; GWToolbox `SkillRangeRingsModule::SpecsForSkill`'s AoE ring).
    pub aoe_range: f32,
    /// `+0x70`, GWCA's `const_effect` (a float;
    /// Shadowsong's spirit lifetime, GWToolbox `GetSpiritDuration`).
    pub const_effect: f32,
    /// `+0x74..+0x88`: effect ids, the effect row count = none.
    pub effects: [u32; EFFECT_COUNT],
    /// `+0x8C`: the icon.
    pub icon_file_id: u32,
    /// `+0x90`: the HD icon (pref `0x61`).
    pub icon_file_id_hd: u32,
    /// `+0x94`: the tame-content icon.
    pub icon_file_id_tame: u32,
    /// `+0x98`: name, string id.
    pub name_id: u32,
    /// `+0x9C`: concise description, string id.
    pub concise_id: u32,
    /// `+0xA0`: full description, string id.
    pub description_id: u32,
}

/// `+0x74..+0x88`: six effect columns.
pub const EFFECT_COUNT: usize = 6;

/// Column offsets.
mod at {
    pub(super) const ID: usize = 0x00;
    pub(super) const CAMPAIGN: usize = 0x08;
    pub(super) const TYPE: usize = 0x0C;
    pub(super) const FLAGS: usize = 0x10;
    pub(super) const COMBO_REQ: usize = 0x14;
    pub(super) const ATTACK_COMPAT: usize = 0x24;
    pub(super) const PROFESSION: usize = 0x28;
    pub(super) const ATTRIBUTE: usize = 0x29;
    pub(super) const TITLE: usize = 0x2A;
    pub(super) const PVP_ALIAS: usize = 0x2C;
    pub(super) const COMBO: usize = 0x30;
    pub(super) const TARGET: usize = 0x31;
    pub(super) const EQUIP_TYPE: usize = 0x33;
    pub(super) const OVERCAST: usize = 0x34;
    pub(super) const ENERGY_INDEX: usize = 0x35;
    pub(super) const HEALTH_COST: usize = 0x36;
    pub(super) const ADRENALINE: usize = 0x38;
    pub(super) const ACTIVATION: usize = 0x3C;
    pub(super) const PARAM3_LO: usize = 0x44;
    pub(super) const PARAM3_HI: usize = 0x48;
    pub(super) const RECHARGE: usize = 0x4C;
    pub(super) const ANIMATION: usize = 0x50;
    pub(super) const ANIMATION_ALT: usize = 0x54;
    pub(super) const PARAM1_LO: usize = 0x5C;
    pub(super) const PARAM1_HI: usize = 0x60;
    pub(super) const PARAM2_LO: usize = 0x64;
    pub(super) const PARAM2_HI: usize = 0x68;
    pub(super) const AOE_RANGE: usize = 0x6C;
    pub(super) const CONST_EFFECT: usize = 0x70;
    pub(super) const EFFECTS: usize = 0x74;
    pub(super) const ICON: usize = 0x8C;
    pub(super) const ICON_HD: usize = 0x90;
    pub(super) const ICON_TAME: usize = 0x94;
    pub(super) const NAME: usize = 0x98;
    pub(super) const CONCISE: usize = 0x9C;
    pub(super) const DESCRIPTION: usize = 0xA0;
}

impl SkillRecord {
    /// Decodes one [`RECORD_LEN`]-byte row.
    #[must_use]
    pub fn decode(row: &[u8; RECORD_LEN]) -> Self {
        let word = |o: usize| {
            row.get(o..)
                .and_then(|r| r.first_chunk::<4>())
                .map_or(0, |b| u32::from_le_bytes(*b))
        };
        let byte = |o: usize| row.get(o).copied().unwrap_or(0);
        let pair = |lo: usize, hi: usize| ParamPair {
            at_rank0: word(lo),
            at_rank15: word(hi),
        };
        let mut effects = [0; EFFECT_COUNT];
        for (slot, offset) in effects.iter_mut().zip((at::EFFECTS..).step_by(4)) {
            *slot = word(offset);
        }
        Self {
            id: SkillId(word(at::ID)),
            campaign: word(at::CAMPAIGN),
            skill_type: SkillType(word(at::TYPE)),
            flags: SkillFlags(word(at::FLAGS)),
            combo_req: word(at::COMBO_REQ),
            attack_compat: word(at::ATTACK_COMPAT),
            profession: byte(at::PROFESSION),
            attribute: byte(at::ATTRIBUTE),
            title: byte(at::TITLE),
            pvp_alias: word(at::PVP_ALIAS),
            combo: byte(at::COMBO),
            target: byte(at::TARGET),
            equip_type: byte(at::EQUIP_TYPE),
            overcast: byte(at::OVERCAST),
            energy_index: byte(at::ENERGY_INDEX),
            health_cost: byte(at::HEALTH_COST),
            adrenaline: word(at::ADRENALINE),
            activation: f32::from_bits(word(at::ACTIVATION)),
            recharge: word(at::RECHARGE),
            animations: [word(at::ANIMATION), word(at::ANIMATION_ALT)],
            param1: pair(at::PARAM1_LO, at::PARAM1_HI),
            param2: pair(at::PARAM2_LO, at::PARAM2_HI),
            param3: pair(at::PARAM3_LO, at::PARAM3_HI),
            aoe_range: f32::from_bits(word(at::AOE_RANGE)),
            const_effect: f32::from_bits(word(at::CONST_EFFECT)),
            effects,
            icon_file_id: word(at::ICON),
            icon_file_id_hd: word(at::ICON_HD),
            icon_file_id_tame: word(at::ICON_TAME),
            name_id: word(at::NAME),
            concise_id: word(at::CONCISE),
            description_id: word(at::DESCRIPTION),
        }
    }

    /// Title-scaled (a `PvE` skill) rather than attribute-scaled.
    #[must_use]
    pub const fn is_title_scaled(&self) -> bool {
        self.title != TITLE_NONE
    }
}
