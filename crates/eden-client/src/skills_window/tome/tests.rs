use super::*;
use crate::skillbar::data::SkillRow;

struct Rows;

impl SkillRows for Rows {
    fn row(&self, skill: SkillId) -> Option<SkillRow> {
        // Skill n: profession n / 10, elite when odd, chapter n % 5.
        Some(SkillRow {
            profession: u8::try_from(skill.0.div_euclid(10)).ok()?,
            flags: if skill.0 % 2 == 1 { flag::ELITE } else { 0 },
            campaign: skill.0 % 5,
            ..SkillRow::default()
        })
    }

    fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
        None
    }
}

fn ids(r: &[TomeRow]) -> Vec<u32> {
    r.iter().map(|r| r.skill.0).collect()
}

/// The tome's list: the account's unlocked skills of the tome's profession and
/// elite-ness in an available chapter, a learned one flagged known; GWToolbox's
/// switch leaves the known rows out. Fails when the elite test is dropped.
#[test]
fn the_tome_lists_its_professions_unlocked_skills() {
    let unlocked: BTreeSet<SkillId> = [30, 31, 32, 34, 35, 40, 42].map(SkillId).into();
    let learned: BTreeSet<SkillId> = [32].map(SkillId).into();
    let plain = TomeBegin::from_wire(9, 3, 0).expect("a tome");
    let r = tome_rows(&plain, &Rows, &unlocked, &learned, None, false);
    assert_eq!(ids(&r), [30, 32, 34]);
    assert_eq!(r[1].flags, KNOWN);
    let elite = TomeBegin::from_wire(9, 3, 1).expect("an elite tome");
    assert_eq!(
        ids(&tome_rows(&elite, &Rows, &unlocked, &learned, None, false)),
        [31, 35]
    );
    // Chapters 0 and 4 only.
    let mask = 0b1_0001;
    assert_eq!(
        ids(&tome_rows(
            &plain,
            &Rows,
            &unlocked,
            &learned,
            Some(mask),
            false
        )),
        [30, 34]
    );
    assert_eq!(
        ids(&tome_rows(&plain, &Rows, &unlocked, &learned, None, true)),
        [30, 34]
    );
    assert_eq!(TomeBegin::from_wire(0, 3, 0), None);
    assert_eq!(TomeBegin::from_wire(9, 11, 0), None);
    assert_eq!(
        (list_title(&plain), list_title(&elite)),
        (text::LIST, text::LIST_ELITE)
    );
}

/// Learn follows the selection; the window goes when neither profession is
/// the tome's. Fails when the `0x2` flag is not read.
#[test]
fn learn_needs_a_learnable_selection() {
    let row = |flags| TomeRow {
        skill: SkillId(1),
        flags,
    };
    assert!(!learn_enabled(None));
    assert!(learn_enabled(Some(&row(0))));
    assert!(!learn_enabled(Some(&row(KNOWN))), "a known row");
    let tome = TomeBegin::from_wire(9, 3, 0).expect("a tome");
    assert!(!closes_on_professions(&tome, 3, 1));
    assert!(!closes_on_professions(&tome, 1, 3));
    assert!(closes_on_professions(&tome, 1, 2));
}

/// GWToolbox's tome prompt: a profession tome the character cannot use is held for
/// the prompt; OK sends the secondary change (or uses it when that
/// profession is locked) and the tome is used once the secondary arrives;
/// 3 s without it gives up. Fails when the timeout is not counted.
#[test]
fn a_tome_for_another_profession_asks_first() {
    assert_eq!(tome_profession(21_791), Some(1));
    assert_eq!(tome_profession(21_805), Some(9));
    assert_eq!(tome_profession(5), None);
    assert!(
        PendingTome::intercept(7, 21_790, 3, 0).is_none(),
        "a monk's own tome"
    );
    assert!(
        PendingTome::intercept(7, 21_790, 1, 3).is_none(),
        "the secondary's"
    );
    let mut p = PendingTome::intercept(7, 21_790, 1, 2).expect("held");
    assert_eq!(p.stage(), TomeUseStage::Prompt);
    assert_eq!(p.advance(1.0, 2), TomeUseStep::Wait, "nothing before OK");
    assert_eq!(p.confirm(true), TomeUseStep::SetSecondary(3));
    assert_eq!(p.advance(1.0, 2), TomeUseStep::Wait);
    assert_eq!(p.advance(0.5, 3), TomeUseStep::Use(7));
    let mut q = PendingTome::intercept(7, 21_790, 1, 2).expect("held");
    assert_eq!(
        q.confirm(false),
        TomeUseStep::Use(7),
        "locked: used as it is"
    );
    let mut r = PendingTome::intercept(7, 21_790, 1, 2).expect("held");
    let _ = r.confirm(true);
    assert_eq!(r.advance(2.0, 2), TomeUseStep::Wait);
    assert_eq!(r.advance(1.5, 2), TomeUseStep::Cancel);
}
