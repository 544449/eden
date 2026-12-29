#![allow(clippy::float_cmp, reason = "literal delays")]

use super::{
    BarSlot, CAUTERY_SIGNET, Facts, MIN_RECAST_DELAY, MYSTIC_HEALING, SlotFacts, UseSkill,
    UseSkillArg, parse_arg,
};
use crate::skill::SkillType;

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// A recharged spell (1 s activation, 0.75 s aftercast) in an explorable
/// area, nothing queued.
fn ready() -> Facts {
    Facts {
        explorable: true,
        observing: false,
        bar: Some(BarSlot::Known(SlotFacts {
            skill: 100,
            recharge_ms: 0,
            adrenaline: 0,
            adrenaline_cost: 0,
            kind: SkillType::SPELL,
            activation: 1.0,
            aftercast: 0.75,
            queued: false,
        })),
    }
}

fn with(f: impl FnOnce(&mut SlotFacts)) -> Facts {
    let mut facts = ready();
    if let Some(BarSlot::Known(s)) = facts.bar.as_mut() {
        f(s);
    }
    facts
}

/// `CmdUseSkill`'s argument: none or a bad / too large number is the
/// syntax line; `stop` / `off` in any case stop; `0..=8` are slots. Catches `9`
/// taken or `STOP` refused.
#[test]
fn the_argument_parses_as_gwtoolbox_reads_it() {
    assert_eq!(parse_arg(&args(&[])), None);
    assert_eq!(parse_arg(&args(&["stop"])), Some(UseSkillArg::Stop));
    assert_eq!(parse_arg(&args(&["OFF"])), Some(UseSkillArg::Stop));
    assert_eq!(parse_arg(&args(&["5", "x"])), Some(UseSkillArg::Slot(5)));
    assert_eq!(parse_arg(&args(&["0"])), Some(UseSkillArg::Slot(0)));
    assert_eq!(parse_arg(&args(&["8"])), Some(UseSkillArg::Slot(8)));
    assert_eq!(parse_arg(&args(&["9"])), None);
    assert_eq!(parse_arg(&args(&["five"])), None);
}

/// **NOTHING IS CAST WITHOUT THE TYPED COMMAND** (automatic
/// sends only on the player's command): a fresh loop over a ready skill
/// casts nothing, frame after frame. Catches a loop that starts by itself.
#[test]
fn nothing_is_cast_without_the_command() {
    let mut u = UseSkill::default();
    for frame in 0..600_u32 {
        assert_eq!(u.update(f64::from(frame) / 60.0, &ready()), None);
    }
    assert_eq!(u.slot(), 0);
}

/// `/useskill 3` casts bar index 2 at once, then not again until
/// `max(activation + aftercast, 0.25)` has passed and the skill is
/// recharged; `/useskill 3` again, `/useskill 0` and `/useskill stop` each
/// stop it and nothing is cast after. Catches a loop that keeps casting after
/// the stop, or recasts inside the delay.
#[test]
fn the_command_starts_the_loop_and_the_stops_stop_it() {
    let mut u = UseSkill::default();
    u.command(UseSkillArg::Slot(3));
    assert_eq!(u.update(10.0, &ready()), Some(2));
    assert_eq!(u.update(11.0, &ready()), None, "inside 1.75 s");
    let recharging = with(|s| s.recharge_ms = 4000);
    assert_eq!(u.update(12.0, &recharging), None, "recharging");
    assert_eq!(
        u.update(12.0, &ready()),
        Some(2),
        "recharged, past the delay"
    );
    for stop in [
        UseSkillArg::Slot(3),
        UseSkillArg::Slot(0),
        UseSkillArg::Stop,
    ] {
        let mut v = u;
        v.command(stop);
        assert_eq!(v.slot(), 0, "{stop:?}");
        for frame in 0..120_u32 {
            assert_eq!(
                v.update(20.0 + f64::from(frame), &ready()),
                None,
                "{stop:?}"
            );
        }
    }
    let mut w = u;
    w.command(UseSkillArg::Slot(5));
    assert_eq!(
        w.update(20.0, &ready()),
        Some(4),
        "another slot replaces it"
    );
}

/// `SkillToUse::Update`'s stops: leaving the explorable area (a map
/// change), observing, no skillbar, an empty slot, Mystic Healing and
/// Cautery Signet each set the slot to 0 for good. Catches a loop that resumes
/// on the next explorable map.
#[test]
fn a_map_change_and_the_banned_skills_stop_it_for_good() {
    let outpost = Facts {
        explorable: false,
        ..ready()
    };
    let observing = Facts {
        observing: true,
        ..ready()
    };
    let no_bar = Facts {
        bar: None,
        ..ready()
    };
    let cases = [
        outpost,
        observing,
        no_bar,
        with(|s| s.skill = 0),
        with(|s| s.skill = MYSTIC_HEALING),
        with(|s| s.skill = CAUTERY_SIGNET),
    ];
    for (i, facts) in cases.iter().enumerate() {
        let mut u = UseSkill::default();
        u.command(UseSkillArg::Slot(1));
        assert_eq!(u.update(1.0, facts), None, "case {i}");
        assert_eq!(u.slot(), 0, "case {i}");
        assert_eq!(u.update(5.0, &ready()), None, "case {i}: stays stopped");
    }
    // A skill whose row is missing waits; it does not stop.
    let mut u = UseSkill::default();
    u.command(UseSkillArg::Slot(1));
    let no_row = Facts {
        bar: Some(BarSlot::NoRow),
        ..ready()
    };
    assert_eq!(u.update(1.0, &no_row), None);
    assert_eq!(u.slot(), 1);
}

/// Readiness and the queue: an adrenal skill casts when the slot's
/// adrenaline equals its cost (not before, whatever its recharge); a
/// queued cast holds a spell but not a shout, stance or pet attack; the
/// delay floor is 0.25 s. Catches an adrenal skill cast on recharge alone, or a
/// shout held by the queue.
#[test]
fn adrenaline_the_queue_and_the_delay_floor() {
    let mut u = UseSkill::default();
    u.command(UseSkillArg::Slot(1));
    let short = with(|s| {
        s.adrenaline_cost = 150;
        s.adrenaline = 125;
    });
    assert_eq!(u.update(1.0, &short), None);
    let full = with(|s| {
        s.adrenaline_cost = 150;
        s.adrenaline = 150;
        s.recharge_ms = 500;
        s.activation = 0.0;
        s.aftercast = 0.0;
    });
    assert_eq!(u.update(1.0, &full), Some(0));
    assert_eq!(
        u.update(1.0 + f64::from(MIN_RECAST_DELAY) - 0.01, &full),
        None
    );
    assert_eq!(u.update(1.0 + f64::from(MIN_RECAST_DELAY), &full), Some(0));

    let mut q = UseSkill::default();
    q.command(UseSkillArg::Slot(2));
    assert_eq!(
        q.update(1.0, &with(|s| s.queued = true)),
        None,
        "a spell waits"
    );
    for kind in [SkillType::SHOUT, SkillType::STANCE, SkillType::PET_ATTACK] {
        let mut v = UseSkill::default();
        v.command(UseSkillArg::Slot(2));
        let facts = with(|s| {
            s.queued = true;
            s.kind = kind;
        });
        assert_eq!(v.update(1.0, &facts), Some(1), "{kind:?}");
    }
}
