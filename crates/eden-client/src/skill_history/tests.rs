//! `SkillMonitorWidget.cpp`'s history rules and placement.

#![allow(clippy::float_cmp, reason = "exact fixture values")]

use super::*;
use crate::options::OptionsPrefs;

const A: u32 = 7;
const FIREBALL: SkillId = SkillId(185);
const HEAL: SkillId = SkillId(282);

/// The table's cast time (`GetSkillConstantData(skill)->activation`).
fn table(_: SkillId) -> f32 {
    2.0
}

fn warmup(skill: SkillId, duration: f32) -> SkillUsage {
    SkillUsage::Warmup {
        agent: A,
        skill,
        duration,
    }
}

fn statuses(h: &SkillHistory) -> Vec<(SkillId, Status)> {
    h.rows(A).iter().map(|a| (a.skill, a.status)).collect()
}

/// A warmup is casting until its execute completes it; an interrupt with
/// `GenericValue 35` first is interrupted, without it cancelled; a stop
/// with no casting entry adds one.
///
/// Fails when the `interrupted` mark is dropped: the second stop is cancelled.
#[test]
fn each_use_takes_its_outcome() {
    let mut h = SkillHistory::default();
    h.apply(warmup(FIREBALL, 3.0), 1.0, table);
    assert_eq!(statuses(&h), [(FIREBALL, Status::Casting)]);
    h.apply(
        SkillUsage::Executed {
            agent: A,
            skill: FIREBALL,
        },
        4.0,
        table,
    );
    assert_eq!(statuses(&h), [(FIREBALL, Status::Completed)]);
    h.apply(warmup(HEAL, 1.0), 5.0, table);
    h.interrupted(A);
    h.apply(
        SkillUsage::Interrupted {
            agent: A,
            skill: HEAL,
        },
        5.5,
        table,
    );
    h.apply(warmup(HEAL, 1.0), 6.0, table);
    h.apply(
        SkillUsage::Interrupted {
            agent: A,
            skill: HEAL,
        },
        6.5,
        table,
    );
    h.apply(
        SkillUsage::Used {
            agent: A,
            skill: FIREBALL,
        },
        7.0,
        table,
    );
    assert_eq!(
        statuses(&h),
        [
            (FIREBALL, Status::Completed),
            (HEAL, Status::Interrupted),
            (HEAL, Status::Cancelled),
            (FIREBALL, Status::Completed),
        ]
    );
    let last = h.rows(A)[3];
    assert_eq!(
        (last.started, last.cast_time),
        (7.0, 2.0),
        "the table's cast time"
    );
}

/// `Update`: the newest `history_length` kept, then those older than the
/// timeout dropped (0: none).
#[test]
fn the_history_keeps_its_length_and_times_out() {
    let mut h = SkillHistory::default();
    for (skill, t) in [(1, 1.0), (2, 2.0), (3, 3.0)] {
        h.apply(
            SkillUsage::Used {
                agent: A,
                skill: SkillId(skill),
            },
            t,
            table,
        );
    }
    h.update(3.0, 2, 0);
    assert_eq!(
        h.rows(A).iter().map(|a| a.skill.0).collect::<Vec<_>>(),
        [2, 3]
    );
    h.update(8.5, 5, 6000);
    assert_eq!(h.rows(A).iter().map(|a| a.skill.0).collect::<Vec<_>>(), [3]);
}

/// `Draw`'s column: left of the party window, right of it with a negative
/// offset or off-screen, and over the bars from either side.
#[test]
fn the_column_follows_the_offset_and_the_overlay() {
    let bars = [100.0, 300.0];
    let at = |overlay, offset, bars| window_x(overlay, offset, bars, 50.0, 1000.0);
    assert_eq!(at(false, 10, bars), (40.0, false));
    assert_eq!(at(false, -1, bars), (301.0, false));
    assert_eq!(at(false, 80, bars), (380.0, true), "off-screen: right");
    assert_eq!(at(true, 10, bars), (110.0, false));
    assert_eq!(at(true, -1, bars), (249.0, false));
    // At the screen's right edge.
    let edge = [790.0, 990.0];
    assert_eq!(at(false, -1, edge), (739.0, true), "off-screen: left");
    assert_eq!(
        at(false, -10, [740.0, 940.0]),
        (950.0, false),
        "it just fits"
    );
    assert_eq!(at(false, -10, [741.0, 941.0]), (681.0, true));
    assert_eq!(at(true, -1, edge), (939.0, false), "over the bars it stays");
    // Room on neither side: the wider one, on the screen.
    assert_eq!(at(false, -1, [30.0, 960.0]), (950.0, false));
    assert_eq!(at(false, 5, [30.0, 960.0]), (950.0, true));
    assert_eq!(at(false, -1, [40.0, 980.0]), (0.0, true));
    assert_eq!(
        slot_x(false, 0.0, 100.0, 20.0, 0),
        80.0,
        "the oldest at the right"
    );
    assert_eq!(slot_x(true, 0.0, 100.0, 20.0, 1), 20.0);
}

/// The defaults are GWToolbox's (offset `-1` through the bias), and the
/// cast bar fills by elapsed time for a cast at or over the threshold.
#[test]
fn the_defaults_and_the_cast_bar_are_gwtoolbox_s() {
    let prefs = MonitorPrefs::from_prefs(&OptionsPrefs::default());
    assert!(!prefs.shown);
    assert_eq!(prefs.offset, -1);
    assert_eq!(
        (prefs.threshold_ms, prefs.length, prefs.timeout_ms),
        (1000, 5, 5000)
    );
    assert_eq!(prefs.colour(Status::Completed), [219, 157, 14, 255]);
    assert_eq!(prefs.background, [0, 0, 0, 76]);
    let casting = |cast_time| Activation {
        skill: FIREBALL,
        status: Status::Casting,
        started: 1.0,
        cast_time,
    };
    assert_eq!(cast_fraction(&casting(2.0), 2.0, &prefs), Some(0.5));
    assert_eq!(cast_fraction(&casting(2.0), 9.0, &prefs), Some(1.0));
    assert_eq!(
        cast_fraction(&casting(0.75), 1.5, &prefs),
        None,
        "under the threshold"
    );
    let done = Activation {
        status: Status::Completed,
        ..casting(2.0)
    };
    assert_eq!(cast_fraction(&done, 2.0, &prefs), None);
}

/// The ids are given out again: no row, no cast time and no interrupt mark
/// of the last instance reaches the next one's agents.
#[test]
fn a_new_instance_has_no_history() {
    let mut h = SkillHistory::default();
    h.apply(
        SkillUsage::Warmup {
            agent: 5,
            skill: FIREBALL,
            duration: 9.0,
        },
        1.0,
        |_| 2.0,
    );
    h.interrupted(5);
    h.clear();
    assert_eq!(h.rows(5), []);
    let (agent, skill) = (5, FIREBALL);
    h.apply(SkillUsage::Interrupted { agent, skill }, 2.0, |_| 2.0);
    let rows = h.rows(5);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].status, rows[0].cast_time),
        (Status::Cancelled, 2.0)
    );
}
