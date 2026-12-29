//! The adapter over the `SkillData` table.

use super::super::{SkillId, SkillRows, slot_tip_description};
use crate::skill::{
    ATTRIBUTE_NONE, DescribeContext, DescriptionKind, ParamPair, SkillData, SkillFlags,
    SkillRecord, SkillType, TITLE_NONE,
};

fn data() -> SkillData {
    let rec = SkillRecord {
        id: SkillId(1),
        campaign: 2,
        skill_type: SkillType(0x0E),
        flags: SkillFlags(4),
        combo_req: 2,
        attack_compat: 8,
        target: 5,
        energy_index: 1,
        health_cost: 10,
        adrenaline: 0x0003_0064,
        activation: 0.75,
        recharge: 20,
        // Unequal ranks, so a duration read from rank 15 is seen.
        param3: ParamPair {
            at_rank0: 0x2_0000,
            at_rank15: 0x3_0000,
        },
        icon_file_id: 11,
        icon_file_id_hd: 33,
        icon_file_id_tame: 22,
        name_id: 777,
        ..SkillRecord::default()
    };
    SkillData::from_parts(
        vec![SkillRecord::default(), rec],
        vec![0, 5],
        Vec::new(),
        Vec::new(),
    )
}

#[test]
fn the_row_is_the_records_columns_field_for_field() {
    let d = data();
    let r = d.row(SkillId(1)).expect("row");
    assert_eq!(
        (r.campaign, r.kind, r.flags, r.combo_req, r.weapon_req),
        (2, 0x0E, 4, 2, 8)
    );
    assert_eq!(
        (r.target, r.sacrifice, r.energy_index, r.recharge),
        (5, 10, 1, 20)
    );
    assert_eq!(
        r.adrenaline, 100,
        "the bar reads the low u16 of the adrenaline word"
    );
    assert_eq!(r.duration, 0x2_0000, "description parameter 3 at rank 0");
    assert_eq!((r.icon, r.icon_hd, r.icon_tame, r.name), (11, 33, 22, 777));
    assert!(d.row(SkillId(9)).is_none(), "past the table");
}

/// The tip's body: an attribute skill at the agent's level in its attribute
/// (negative → 0), a skill with no attribute at rank 0, a title-scaled one at
/// its title's rank; nothing past the table.
#[test]
fn the_slot_tip_describes_at_the_agents_attribute_rank() {
    /// An attribute index the test records name.
    const ATTRIBUTE: u8 = 3;
    /// A title index they name.
    const TITLE: u8 = 0;
    let rec = |id: u32, attribute: u8, title: u8| SkillRecord {
        id: SkillId(id),
        attribute,
        title,
        ..SkillRecord::default()
    };
    let d = SkillData::from_parts(
        vec![
            SkillRecord::default(),
            rec(1, ATTRIBUTE, TITLE_NONE),
            rec(2, ATTRIBUTE_NONE, TITLE_NONE),
            rec(3, ATTRIBUTE_NONE, TITLE),
        ],
        vec![0],
        Vec::new(),
        Vec::new(),
    );
    let ctx = DescribeContext::default();
    let kind = |skill: u32, level: i32| {
        slot_tip_description(
            &d,
            SkillId(skill),
            |a| {
                assert_eq!(a, ATTRIBUTE, "asked for the skill's own attribute");
                level
            },
            |t| {
                assert_eq!(t, TITLE, "asked for the skill's own title");
                6
            },
            ctx,
        )
        .map(|k| k.kind)
    };
    assert_eq!(kind(1, 9), Some(DescriptionKind::AtRank(9)));
    assert_eq!(
        kind(1, -2),
        Some(DescriptionKind::AtRank(0)),
        "negative → 0"
    );
    assert_eq!(kind(2, 9), Some(DescriptionKind::AtRank(0)), "no attribute");
    assert_eq!(kind(3, 9), Some(DescriptionKind::AtRank(6)), "title-scaled");
    assert_eq!(kind(9, 9), None, "past the table");
    let key = slot_tip_description(&d, SkillId(1), |_| 1, |_| 0, ctx).expect("key");
    assert_eq!((key.skill, key.ctx), (SkillId(1), ctx));
}

#[test]
fn the_icon_is_the_tables_own_choice() {
    let d = data();
    assert_eq!(d.icon_file(SkillId(1), false, false), Some(11));
    assert_eq!(d.icon_file(SkillId(1), false, true), Some(22));
    assert_eq!(d.icon_file(SkillId(1), true, true), Some(33));
}
