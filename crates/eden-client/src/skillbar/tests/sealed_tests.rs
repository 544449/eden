//! The sealed missions' pool: the draw, and a fixed seed's pool.

use std::collections::BTreeMap;
use std::sync::Arc;

use eden_exedata::idiom::SealedClass;

use crate::skill::SkillData;
use crate::skillbar::SkillId;
use crate::skillbar::sealed::{SealedDeck, SealedLists, lists_from_exe};
use crate::skills_window::grouping::NO_ATTRIBUTE_CODE;
use crate::skills_window::{CharacterSheet, SealedPool};

/// Two invented classes drawn with one seed: the fixed skill, one of the
/// short list, then the rest without a skill twice, and the elites from
/// their own numbers. The expected pool was worked out apart from this code.
/// Fails if a number is spent in another order, a drawn skill stays in its
/// list, or the fixed skills are not counted in the amount.
#[test]
fn a_seed_draws_the_same_pool_for_everyone() {
    let class = |base: u32, first: Vec<Vec<u32>>| SealedClass {
        profession: 1,
        fixed: vec![base],
        first,
        skills: (base + 1..base + 7).collect(),
        amount: 4,
        elites: (base + 90..base + 93).collect(),
        elite_amount: 1,
    };
    let lists = SealedLists {
        classes: vec![class(100, vec![vec![150, 151]]), class(200, Vec::new())],
    };
    let deck = SealedDeck::draw(&lists, 0x1234).expect("a seed");
    let ids: Vec<u32> = deck.skills().map(|s| s.0).collect();
    assert_eq!(ids, [2, 100, 102, 103, 150, 190, 200, 201, 204, 205, 291]);
    assert!(deck.contains(SkillId(150)) && !deck.contains(SkillId(151)));
    assert!(deck.contains(SkillId(0)), "an empty slot");
    assert_eq!(SealedDeck::draw(&lists, 0), None, "no number sent");
}

/// A fixed seed's pool, listed for a monk with assassin as secondary, has the
/// game's count under every attribute.
#[test]
#[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
fn a_fixed_seeds_pool_lists_under_every_attribute() {
    const SEED: u32 = 0x03d6_912b;
    let Some(exes) = crate::retail_exes::executables() else {
        return;
    };
    let exe = exes.last().expect("one");
    let lists = lists_from_exe(&exe.path).expect("the lists");
    let data = SkillData::from_exe(&exe.path).expect("the skills");
    let deck = Arc::new(SealedDeck::draw(&lists, SEED).expect("a seed"));
    assert_eq!(deck.skills().count(), 219);
    let mut sheet = CharacterSheet::mock(&data, 11, 3, 7);
    sheet.sealed = Some(SealedPool { deck, all: false });
    let shown: BTreeMap<u32, usize> = sheet
        .groups(&data)
        .iter()
        .map(|g| (g.key.code, g.skills.len()))
        .collect();
    let game = BTreeMap::from([
        (13, 5),
        (14, 7),
        (15, 3),
        (16, 2),
        (29, 4),
        (30, 3),
        (31, 5),
        (35, 4),
        (NO_ATTRIBUTE_CODE, 5),
    ]);
    assert_eq!(shown, game, "build {}", exe.build);
}
