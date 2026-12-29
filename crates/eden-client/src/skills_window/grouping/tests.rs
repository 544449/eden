//! The eight groupings against the client's (module docs' table).

#![allow(
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    reason = "test fixtures"
)]

use std::collections::BTreeSet;

use super::*;
use crate::skill::SkillId;
use crate::skills_window::CharacterSheet;

/// The energy table: index 2 costs 5.
const ENERGY: [u32; 4] = [0, 1, 5, 10];

fn record(id: u32) -> SkillRecord {
    SkillRecord {
        id: SkillId(id),
        attribute: ATTRIBUTE_NONE,
        title: TITLE_NONE,
        recharge: 0x7fff_ffff,
        ..SkillRecord::default()
    }
}

fn data(records: Vec<SkillRecord>) -> SkillData {
    let attrib = (0..u32::from(ATTRIBUTE_NONE)).map(|a| 0x4000 + a).collect();
    let titles = (0..u32::from(TITLE_NONE)).map(|t| 0x7000 + t).collect();
    SkillData::from_parts(records, ENERGY.to_vec(), attrib, titles)
}

/// Every record of `records` (index = id) but the 0th learned by agent 7, a
/// primary 1 / secondary 2.
fn sheet(records: &[SkillRecord]) -> CharacterSheet {
    CharacterSheet {
        agent: 7,
        primary: 1,
        secondary: 2,
        learned: records
            .iter()
            .skip(1)
            .map(|r| r.id)
            .collect::<BTreeSet<_>>(),
        ..CharacterSheet::default()
    }
}

fn groups(records: Vec<SkillRecord>, sort: u32) -> Vec<(u32, u32, GroupName, Vec<u32>)> {
    let s = sheet(&records);
    s.groups_by(&data(records), sort, DescribeContext::default())
        .into_iter()
        .map(|g| {
            assert_eq!(g.key.sort, sort);
            (
                g.key.code,
                g.sort_key,
                g.name,
                g.skills.iter().map(|s| s.0).collect(),
            )
        })
        .collect()
}

#[test]
fn attribute_kinds_sort_before_names() {
    let mut a = record(1);
    a.attribute = 4;
    let mut t = record(2);
    t.title = 0x10;
    let n = record(3);
    let got = groups(vec![record(0), a, t, n], sort::ATTRIBUTE);
    assert_eq!(
        got,
        [
            (4, 0, GroupName::Id(0x4004), vec![1]),
            (0x44, 1, GroupName::Id(0x7010), vec![2]),
            (0x33, 2, GroupName::Id(0x376), vec![3]),
        ]
    );
}

#[test]
fn chapter_core_is_0x378() {
    let core = record(1);
    let mut factions = record(2);
    factions.campaign = 2;
    let got = groups(vec![record(0), core, factions], sort::CHAPTER);
    assert_eq!(
        got,
        [
            (0, 0, GroupName::Id(0x378), vec![1]),
            (2, 2, GroupName::Id(0x9fdc), vec![2]),
        ]
    );
}

#[test]
fn cost_energy_then_adrenaline_then_none() {
    let mut e = record(1);
    e.energy_index = 2;
    let mut a = record(2);
    a.adrenaline = 0x1_0000 + 101;
    let free = record(3);
    let got = groups(vec![record(0), e, a, free], sort::COST);
    assert_eq!(
        got,
        [
            (0, 0, GroupName::Numbered { id: 0x37c, num: 0 }, vec![3]),
            (
                0x1_0005,
                0x1_0005,
                GroupName::Numbered { id: 0xe623, num: 5 },
                vec![2]
            ),
            (
                0x2_0005,
                0x2_0005,
                GroupName::Numbered { id: 0xe624, num: 5 },
                vec![1]
            ),
        ],
        "adrenaline reads the low 16 bits, ceil(101 / 25) = 5"
    );
}

#[test]
fn elite_first() {
    let mut e = record(1);
    e.flags = SkillFlags(SkillFlags::ELITE);
    let got = groups(vec![record(0), e, record(2)], sort::ELITE);
    assert_eq!(
        got,
        [
            (0, 0, GroupName::Id(0xe9dd), vec![1]),
            (1, 1, GroupName::Id(0xe9de), vec![2]),
        ]
    );
}

#[test]
fn profession_categories() {
    let mut rows = vec![record(0)];
    for (id, p) in (1..).zip([0u8, 1, 2, 5]) {
        let mut r = record(id);
        r.profession = p;
        rows.push(r);
    }
    let got = groups(rows.clone(), sort::PROFESSION);
    assert_eq!(
        got,
        [
            (0, 0, GroupName::Id(0xe1da), vec![1]),
            (1, 1, GroupName::Id(0xe1dc), vec![2]),
            (2, 2, GroupName::Id(0xe1de), vec![3]),
        ],
        "profession 5 is not listed while a secondary is set"
    );
    let mut s = sheet(&rows);
    s.agent = 0;
    s.secondary = 0;
    let none = s.groups_by(&data(rows), sort::PROFESSION, DescribeContext::default());
    let last = none.last().map(|g| (g.key.code, g.sort_key, g.name));
    assert_eq!(
        last,
        Some((
            5,
            4,
            GroupName::Nested {
                id: 0xe1dd,
                inner: 0x7fd
            }
        )),
        "no agent: category 4 named after the profession"
    );
}

#[test]
fn recharge_names() {
    let mut zero = record(1);
    zero.recharge = 0;
    let mut eight = record(2);
    eight.recharge = 8;
    let never = record(3);
    let got = groups(vec![record(0), zero, eight, never], sort::RECHARGE);
    let names: Vec<GroupName> = got.iter().map(|g| g.2).collect();
    assert_eq!(
        names,
        [
            GroupName::Numbered { id: 0xe625, num: 0 },
            GroupName::Numbered { id: 0xe627, num: 8 },
            GroupName::Numbered { id: 0xe626, num: 0 },
        ]
    );
}

#[test]
fn skill_type_codes_split_as_the_client() {
    let ty = |id, t: SkillType| {
        let mut r = record(id);
        r.skill_type = t;
        r
    };
    let mut ritual = ty(3, SkillType::RITUAL);
    ritual.profession = 0;
    let mut attack = ty(4, SkillType::ATTACK);
    attack.attack_compat = 2;
    attack.combo = 1;
    let mut flash = ty(5, SkillType::ENCHANTMENT);
    flash.flags = SkillFlags(SkillFlags::ALT_ENCHANTMENT_LINE);
    let rows = vec![
        record(0),
        ty(1, SkillType::SKILL),
        ty(2, SkillType::SKILL2),
        ritual,
        attack,
        flash,
    ];
    let codes: Vec<(u32, Vec<u32>)> = groups(rows, sort::SKILL_TYPE)
        .into_iter()
        .map(|g| {
            assert_eq!(g.1, 0, "key 0: by name");
            (g.0, g.3)
        })
        .collect();
    assert_eq!(
        codes,
        [
            (0x1002_0e0b, vec![4]),
            (0x4000_0a0b, vec![1, 2]),
            (0x4000_1600, vec![3]),
            (0x4001_060b, vec![5]),
        ],
        "type 16 joins type 10"
    );
}

#[test]
fn warmup_mixed_quarters() {
    let mut instant = record(1);
    instant.activation = 0.0;
    let mut quick = record(2);
    quick.activation = 0.75;
    let mut long = record(3);
    long.activation = 1.5;
    let got = groups(vec![record(0), instant, quick, long], sort::WARMUP);
    assert_eq!(
        got,
        [
            (0, 0, GroupName::Id(0xe628), vec![1]),
            (
                750,
                750,
                GroupName::Mixed {
                    id: 0xe629,
                    whole: 0,
                    quarter: 3
                },
                vec![2]
            ),
            (
                1500,
                1500,
                GroupName::Mixed {
                    id: 0xe629,
                    whole: 1,
                    quarter: 2
                },
                vec![3]
            ),
        ]
    );
}

/// The names and headings encode, the mixed number as two pieces.
#[test]
fn names_encode() {
    let mixed = GroupName::Mixed {
        id: 0xe629,
        whole: 1,
        quarter: 2,
    };
    let units = mixed.units().expect("valid");
    assert!(units.contains(&eden_text::CONCAT_CODED), "two pieces");
    assert!(units.contains(&0xBD), "the half glyph");
    let heading = GroupName::Numbered { id: 0xe627, num: 8 }.heading_units(0xe9b9, 3);
    assert!(heading.is_some());
    assert!(GroupName::Id(0x376).heading_units(0xe9b9, 1).is_some());
}
