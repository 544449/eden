//! The clock and experience tests.

use super::*;

#[test]
fn updates_are_deltas_and_flush_once() {
    let mut s = PlayerStats::default();
    let _ = s.init(&[1000; STATS]);
    assert!(s.update(0, 100));
    assert!(s.update(0, 50));
    assert_eq!(s.flush(), [0]);
    assert_eq!(s.get(0), 1150);
    assert!(!s.update(15, 1), "stat 15 is refused");
    assert!(s.update(1, i32::MIN), "wraps without a panic");
}

#[test]
fn the_first_init_raises_nothing() {
    let mut s = PlayerStats::default();
    assert_eq!(s.init(&[5; STATS]), []);
    let mut next = [5; STATS];
    next[STAT_LEVEL] = 6;
    assert_eq!(s.init(&next), [STAT_LEVEL]);
    assert_eq!(s.init(&next), []);
}

#[test]
fn a_level_up_grants_points() {
    assert_eq!(
        [1, 10, 11, 15, 16, 20, 255].map(level_up_points),
        [5, 5, 10, 10, 15, 15, 15]
    );
}

#[test]
fn the_bar_spans_the_level() {
    assert_eq!(level_start(22), LINEAR_START);
    assert_eq!(xp_bar(LINEAR_START), (15_000, 0));
    let (max, curr) = xp_bar(LINEAR_START - 1);
    assert_eq!(curr, max - 1);
    let _ = xp_bar(u32::MAX);
    assert_eq!(level_range(0), (0, 2000));
}

#[test]
fn locale_flags_and_twelve_hour_rendering() {
    // 1:30 UTC on 1601-01-01 plus whole days.
    let t = (90 + 1440 * 3) * 600_000_000;
    let tt = TimeFlags::from_format("h:mm tt");
    assert_eq!(
        clock_reading(t, tt),
        ClockReading {
            hour: "1".into(),
            minute: "30".into(),
            am_pm: Some(text::AM_PM[0]),
        }
    );
    let h24 = TimeFlags::from_format("HH:mm");
    assert_eq!(h24.0, TimeFlags::PAD | TimeFlags::H24);
    assert_eq!(clock_reading(t, h24).hour, "01");
    assert_eq!(clock_reading(t, TimeFlags::from_format("h:mm")).am_pm, None);
}

#[test]
fn mode_clamps_and_the_offset_signs() {
    assert_eq!(ClockMode::from_pref(7), ClockMode::Off);
    assert_eq!(server_offset(100, 300), -200);
}
