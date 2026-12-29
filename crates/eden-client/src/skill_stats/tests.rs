//! `PartyStatisticsWindow.cpp`'s counting.

#![allow(clippy::unwrap_used, reason = "test fixtures")]

use super::{COUNTED, SkillStats};
use crate::casting::notify;

const ME: u32 = 10;
const FIREBALL: u32 = 191;
const SHOUT: u32 = 350;

#[test]
fn each_counted_notify_counts_and_others_do_not() {
    let mut s = SkillStats::default();
    for id in COUNTED {
        assert!(s.notify(id, ME, FIREBALL, true), "{id:#x}");
    }
    assert!(!s.notify(notify::SKILL_FIZZLE, ME, FIREBALL, true));
    assert!(!s.notify(notify::SPELL_FIZZLE, ME, FIREBALL, true));
    assert!(!s.notify(notify::SKILL_USED, ME, 0, true), "no skill");
    assert!(
        !s.notify(notify::SKILL_USED, 99, FIREBALL, false),
        "not in the party"
    );
    assert_eq!(s.member(ME).unwrap().skills, [(FIREBALL, 5)]);
}

#[test]
fn a_cast_counts_at_warmup_and_execute_and_shares_follow() {
    let mut s = SkillStats::default();
    s.notify(notify::SPELL_WARMUP, ME, FIREBALL, true);
    s.notify(notify::SPELL_EXECUTE, ME, FIREBALL, true);
    s.notify(notify::SKILL_USED, ME, SHOUT, true);
    let m = s.member(ME).unwrap();
    assert_eq!(m.skills, [(FIREBALL, 2), (SHOUT, 1)]);
    assert_eq!(m.total, 3);
    assert!((SkillStats::share(2, 3) - 66.666_67).abs() < 0.001);
    assert!(SkillStats::share(0, 3).abs() < f32::EPSILON);
}

#[test]
fn leaving_an_outpost_clears_and_explorable_to_explorable_keeps() {
    let mut s = SkillStats::default();
    s.map_loaded(true);
    s.notify(notify::SKILL_USED, ME, SHOUT, true);
    s.map_loaded(true);
    assert!(s.member(ME).is_some());
    s.map_loaded(false);
    assert!(s.member(ME).is_some(), "arriving in an outpost keeps it");
    s.map_loaded(true);
    assert!(s.member(ME).is_none(), "leaving the outpost clears it");
}
