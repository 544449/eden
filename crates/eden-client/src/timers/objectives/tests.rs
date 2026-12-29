use std::time::{Duration, Instant};

use super::{ObjectiveSet, Status, dungeon, duration, print_time};

fn at(t0: Instant, ms: u64) -> Instant {
    t0.checked_add(Duration::from_millis(ms)).expect("in range")
}

/// GWToolbox's table, by the first level only.
#[test]
fn a_dungeon_set_starts_on_its_first_level_only() {
    assert_eq!(dungeon(570), Some(&[570, 571, 676][..]));
    assert_eq!(dungeon(571), None, "a later level starts no set");
    assert_eq!(dungeon(266), None, "Urgoz's Warren is not a dungeon set");
    let t0 = Instant::now();
    let set = ObjectiveSet::dungeon(570, t0, at(t0, 1_500)).expect("a dungeon");
    assert_eq!(set.objectives[0].status, Status::Started);
    assert_eq!(set.objectives[0].start, Some(1_500));
}

/// `AddObjectiveAfterAll`, and the last level's `DungeonReward` ends the set.
#[test]
fn levels_split_on_entry_and_the_reward_ends_the_run() {
    let t0 = Instant::now();
    let mut set = ObjectiveSet::dungeon(570, t0, t0).expect("a dungeon");
    set.on_map(571, at(t0, 60_000));
    set.on_map(676, at(t0, 150_000));
    assert_eq!(set.objectives[0].done, Some(60_000));
    assert_eq!(set.objectives[1].done, Some(150_000));
    assert_eq!(set.objectives[2].status, Status::Started);
    assert_eq!(
        duration(&set.objectives[1], &set, at(t0, 200_000)),
        Some(90_000)
    );
    assert!(set.on_reward(at(t0, 240_000)));
    assert!(!set.active);
    assert_eq!(set.duration, Some(240_000));
    assert_eq!(set.objectives[2].status, Status::Completed);
    assert!(!set.on_reward(at(t0, 250_000)), "done once");
}

/// `StopObjectives` fails the running level and freezes the run.
#[test]
fn leaving_the_dungeon_fails_the_running_level() {
    let t0 = Instant::now();
    let mut set = ObjectiveSet::dungeon(628, t0, t0).expect("a dungeon");
    set.stop(at(t0, 30_000));
    assert!(set.failed);
    assert_eq!(set.objectives[0].status, Status::Failed);
    assert_eq!(set.elapsed(at(t0, 90_000)), 30_000);
}

/// `PrintTime`'s `%02lu:%02lu[.%1lu]` and `--:--`.
#[test]
fn objective_times_print_as_gwtoolbox_prints_them() {
    assert_eq!(print_time(Some(754_560), false), "12:34");
    assert_eq!(print_time(Some(754_560), true), "12:34.5");
    assert_eq!(print_time(None, true), "--:--");
}

/// `GetStartTimeStr`: `HH:MM` local on today,
/// `Mon dd, HH:MM` on another day; 2026-11-25 13:05 UTC is
/// unix `1_795_611_900`. **Fails if** the zone,
/// the day test or the month name is off.
#[test]
fn a_run_start_reads_as_gwtoolbox_prints_it() {
    use super::start_text;
    use crate::ui_strings::Language;
    const UNIX_TO_FILETIME: u64 = 116_444_736_000_000_000;
    let start = UNIX_TO_FILETIME + 1_795_611_900 * 10_000_000;
    let hour = 3_600 * 10_000_000;
    let en = Language::ENGLISH;
    let next = start + 24 * hour;
    assert_eq!(start_text(start, start + hour, 0, &[], en), "13:05");
    assert_eq!(
        start_text(start, start + hour, 3_600, &[], en),
        "14:05",
        "UTC+1"
    );
    assert_eq!(start_text(start, next, 0, &[], en), "Nov 25, 13:05");
    // The game's month name in the language's order.
    let mut months = vec![String::new(); 12];
    months[10] = "Ноя".to_owned();
    assert_eq!(
        start_text(start, next, 0, &months, Language(10)),
        "25 Ноя, 13:05"
    );
}
