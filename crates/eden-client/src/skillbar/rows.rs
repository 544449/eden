//! The skill table as the bar reads it: [`SkillRows`] over the
//! [`SkillData`] table. Field for field; the only
//! narrowing is the adrenaline cost, which the bar reads as the low `u16`.

use super::{SkillId, SkillRow, SkillRows};
use crate::skill::{
    DescribeContext, DescriptionKey, DescriptionKind, SkillData, attributed_power_level,
};

/// The adrenaline cost's bits.
const ADRENALINE_LOW: u32 = 0xFFFF;

/// The body a bar slot's tip asks for: the rank from the slot agent's level in the skill's
/// attribute (`attribute_level`, asked only for an attribute skill), or for a title-scaled skill
/// from its title (`title_rank`, as [`attributed_power_level`]'s). `None` past the table. The hero
/// hint (flags 1/2) is not appended here.
pub fn slot_tip_description(
    data: &SkillData,
    skill: SkillId,
    attribute_level: impl FnOnce(u8) -> i32,
    title_rank: impl FnOnce(u8) -> u32,
    ctx: DescribeContext,
) -> Option<DescriptionKey> {
    let rec = data.get(skill)?;
    let kind = DescriptionKind::AtRank(attributed_power_level(rec, attribute_level, title_rank));
    Some(DescriptionKey { skill, kind, ctx })
}

impl SkillRows for SkillData {
    fn row(&self, skill: SkillId) -> Option<SkillRow> {
        let r = self.get(skill)?;
        Some(SkillRow {
            campaign: r.campaign,
            kind: r.skill_type.0,
            flags: r.flags.0,
            combo_req: r.combo_req,
            weapon_req: r.attack_compat,
            profession: r.profession,
            attribute: r.attribute,
            title: r.title,
            alias: r.pvp_alias,
            combo: r.combo,
            target: r.target,
            overcast: r.overcast,
            energy_index: r.energy_index,
            sacrifice: r.health_cost,
            adrenaline: u16::try_from(r.adrenaline & ADRENALINE_LOW).unwrap_or(u16::MAX),
            activation: r.activation,
            duration: r.param3.at_rank0,
            recharge: r.recharge,
            icon: r.icon_file_id,
            icon_hd: r.icon_file_id_hd,
            icon_tame: r.icon_file_id_tame,
            name: r.name_id,
            animations: r.animations,
            cast_effect: r.effects.first().copied().unwrap_or(0),
        })
    }

    fn icon_file(&self, skill: SkillId, hd_ui: bool, tame_content: bool) -> Option<u32> {
        self.icon_file_id(skill, hd_ui, tame_content)
    }
}
