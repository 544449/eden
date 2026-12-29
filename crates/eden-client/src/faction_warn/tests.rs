//! `FactionEarnedCheckAndWarn`'s rules.

use super::{DEFAULT_PERCENT, FactionState, FactionWarn, KURZICK_MAPS, LUXON_MAPS, Side, Warning};

/// The Deep (Luxon).
const DEEP: u32 = LUXON_MAPS[0];
/// Urgoz's Warren (Kurzick).
const URGOZ: u32 = KURZICK_MAPS[0];
/// A map of neither side.
const OTHER: u32 = 248;

fn state(map: u32, kurzick: u32, luxon: u32) -> FactionState {
    FactionState {
        outpost: true,
        map: Some(map),
        current: [kurzick, luxon],
        kurzick_total: 1,
        max: [10_000, 10_000],
    }
}

#[test]
fn at_the_percent_it_warns_once_per_outpost() {
    let mut w = FactionWarn::default();
    let s = state(DEEP, 0, 7_500);
    assert_eq!(
        w.check(true, DEFAULT_PERCENT, &s),
        Some(Warning::Earned {
            side: Side::Luxon,
            current: 7_500,
            max: 10_000
        })
    );
    // Checked: not again in the same outpost.
    assert_eq!(w.check(true, DEFAULT_PERCENT, &s), None);
    // Leaving the outpost forgets it.
    let mut away = s;
    away.outpost = false;
    assert_eq!(w.check(true, DEFAULT_PERCENT, &away), None);
    assert!(w.check(true, DEFAULT_PERCENT, &s).is_some());
}

#[test]
fn below_the_percent_only_a_larger_other_side_warns() {
    let mut w = FactionWarn::default();
    assert_eq!(
        w.check(true, DEFAULT_PERCENT, &state(URGOZ, 7_499, 0)),
        None
    );
    let mut w = FactionWarn::default();
    assert_eq!(
        w.check(true, DEFAULT_PERCENT, &state(URGOZ, 100, 5_000)),
        Some(Warning::Greater { other: Side::Luxon })
    );
    // 4999 is not enough.
    let mut w = FactionWarn::default();
    assert_eq!(
        w.check(true, DEFAULT_PERCENT, &state(URGOZ, 100, 4_999)),
        None
    );
}

#[test]
fn off_another_map_or_unknown_caps_warn_nothing() {
    let mut w = FactionWarn::default();
    assert_eq!(
        w.check(false, DEFAULT_PERCENT, &state(DEEP, 0, 9_000)),
        None
    );
    assert_eq!(
        w.check(true, DEFAULT_PERCENT, &state(OTHER, 9_000, 9_000)),
        None
    );
    // Unknown caps: not checked yet, so it retries when they arrive.
    let mut w = FactionWarn::default();
    let mut s = state(DEEP, 0, 9_000);
    s.max = [0, 0];
    assert_eq!(w.check(true, DEFAULT_PERCENT, &s), None);
    s.max = [10_000, 10_000];
    assert!(w.check(true, DEFAULT_PERCENT, &s).is_some());
}

#[test]
fn the_percent_is_clamped_to_100() {
    let mut w = FactionWarn::default();
    assert!(w.check(true, 250, &state(DEEP, 0, 10_000)).is_some());
}
