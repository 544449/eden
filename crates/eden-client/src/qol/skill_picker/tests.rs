#![allow(clippy::indexing_slicing, reason = "tests")]

use super::*;
use crate::skill::SkillId;

fn record(id: u32, flags: u32, profession: u8, attribute: u8, title: u8) -> SkillRecord {
    SkillRecord {
        id: SkillId(id),
        flags: SkillFlags(flags),
        profession,
        attribute,
        title,
        ..SkillRecord::default()
    }
}

/// **A player skill as GWToolbox's `IsPlayerSkill`**: unplayable, PvP
/// versions and disguises never; a skill outside the unlock table only when
/// PvE-only; then a profession, an attribute, a title or Resurrection
/// Signet. Fails if a test is dropped or the bit order of the table is wrong
/// (skill 3 is out of the table, 2 and 5 in).
#[test]
fn player_skills_follow_gwtoolbox() {
    assert!(!is_unlocked(3) && is_unlocked(2) && is_unlocked(5));
    let none = crate::skill::ATTRIBUTE_NONE;
    assert!(
        is_player_skill(&record(2, 0, 0, none, TITLE_NONE)),
        "Resurrection Signet"
    );
    assert!(
        is_player_skill(&record(5, 0, 1, none, TITLE_NONE)),
        "a profession"
    );
    assert!(!is_player_skill(&record(
        5,
        SkillFlags::UNPLAYABLE,
        1,
        0,
        0
    )));
    assert!(!is_player_skill(&record(
        5,
        SkillFlags::PVP_ALIASED,
        1,
        0,
        0
    )));
    assert!(!is_player_skill(&record(3, 0, 1, 0, 0)), "locked");
    assert!(
        is_player_skill(&record(3, SkillFlags::PVE_ONLY, 0, none, 3)),
        "a PvE title skill"
    );
    assert!(
        !is_player_skill(&record(5, 0, 0, none, TITLE_NONE)),
        "nothing to it"
    );
    let mut disguise = record(5, 0, 1, 0, 0);
    disguise.skill_type = SkillType::DISGUISE;
    assert!(!is_player_skill(&disguise));
}

/// **The playable list drops placeholders, monster skills and repeats**,
/// keeping the first of each English name. Fails if a repeat or a monster skill
/// stays.
#[test]
fn playable_keeps_one_skill_per_name() {
    let got = playable([
        (3, "Healing Breeze", "Heals."),
        (4, "...", ""),
        (5, "Healing Breeze", "Heals."),
        (6, "Bite", "Bites. (monster only)"),
        (7, "", ""),
        (8, "Frenzy", "Attacks faster."),
    ]);
    assert_eq!(got, vec![3, 8]);
}

/// **The grid filters, groups and orders as GWToolbox's**: profession groups
/// by attribute, title, then name; campaign groups in name order; filters of
/// one kind empty = all; the search is a lowercase substring; a toggle adds
/// last and removes. Fails if a group is unordered or a filter ignored.
#[test]
fn the_grid_groups_filters_and_toggles() {
    let c = |id, name: &str, profession, campaign, attribute| Choice {
        id,
        name: name.to_owned(),
        profession,
        campaign,
        elite: false,
        attribute,
        title: TITLE_NONE,
    };
    // Sorted by name, as `BuildOptions`.
    let choices = [
        c(1, "Axe Rake", 1, 1, 18),
        c(2, "Bull's Strike", 1, 0, 20),
        c(3, "Cleave", 1, 0, 18),
        c(4, "Healing Breeze", 3, 0, 13),
    ];
    let none = Filters::default();
    assert_eq!(
        grid(&choices, Organise::Profession, &none, ""),
        vec![(1, vec![0, 2, 1]), (3, vec![3])]
    );
    assert_eq!(
        grid(&choices, Organise::Campaign, &none, ""),
        vec![(0, vec![1, 2, 3]), (1, vec![0])]
    );
    let warrior_core = Filters {
        professions: vec![1],
        campaigns: vec![0],
    };
    assert_eq!(
        grid(&choices, Organise::Campaign, &warrior_core, ""),
        vec![(0, vec![1, 2])]
    );
    assert_eq!(
        grid(&choices, Organise::Profession, &none, "breeze"),
        vec![(3, vec![3])]
    );
    let mut picked = vec![4_u32, 2];
    toggle(&mut picked, 3);
    toggle(&mut picked, 4);
    assert_eq!(picked, vec![2, 3]);
}
