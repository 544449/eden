//! The mission objectives' tests.

use super::*;

#[test]
fn goals_ignore_duplicates_and_stay_sorted() {
    let mut g = Goals::default();
    assert!(g.add(5, 0, vec![0x61]));
    assert!(!g.add(5, 0, vec![0x62]));
    assert_eq!(g.all()[0].text, vec![0x61]);
    g.add(9, 0, vec![]);
    g.add(2, 0, vec![]);
    assert_eq!(g.all().iter().map(|x| x.id).collect::<Vec<_>>(), [2, 5, 9]);
    assert!(!g.complete(99));
    assert!(g.complete(5));
    assert!(g.all()[1].done());
}

#[test]
fn a_blurb_shows_21_s_and_a_new_one_restarts() {
    let mut b = Blurbs::default();
    b.add(vec![1], 0, 0);
    assert!((b.opacity(20_900) - 1.0).abs() < f32::EPSILON);
    assert!(b.opacity(22_000).abs() < f32::EPSILON);
    b.add(vec![2], 0, 20_000);
    assert!((b.opacity(40_900) - 1.0).abs() < f32::EPSILON);
    assert_eq!(b.entries().len(), 2);
    b.add(vec![3], BLURB_REPLACE, 41_000);
    assert_eq!(b.entries().len(), 1);
}

#[test]
fn the_game_clock() {
    let mut c = MissionClock::start(vec![], 0, 5000, 0, 100_000);
    assert_eq!(c.seconds(100_000), Some(5));
    assert_eq!(c.seconds(101_000), Some(6));
    let down = MissionClock::start(vec![], 0, 5000, 3000, 100_000);
    assert_eq!(down.get(100_000), 0);
    // A running refresh only pulls back.
    let mut r = MissionClock::start(vec![], 0, 10_000, 0, 100_000);
    assert!(r.refresh(8000, 100_000));
    assert_eq!(r.get(100_000), 8000);
    assert!(!r.refresh(12_000, 100_000));
    assert_eq!(r.get(100_000), 8000);
    c.stop(7000);
    assert_eq!(c.seconds(999_999), Some(7));
}

#[test]
fn a_score_clock_resumes_from_its_freeze() {
    let mut t = ScoreTable::default();
    t.create(
        ScoreCreate {
            pos: 3,
            flags: score_flag::CLOCK,
            limit_ms: 0,
            label: (vec![], 0),
            value: (vec![], 0),
            icon: (0x12, 0),
        },
        1000,
    );
    t.clock_stop(3, 4000);
    t.clock_start(3, 10_000);
    assert_eq!(t.boxes()[&3].clock_ms(11_000), Some(5000));
}

#[test]
fn progress_rate_then_value_clamped() {
    let mut p = ProgressBars::default();
    let bar = ProgressBar {
        text: [vec![], vec![]],
        orientation: 0,
        rate: 0.5,
        value: 0.25,
        colors: [0; 2],
    };
    assert!(p.create(1, bar.clone()));
    assert!(!p.create(32, bar));
    p.advance(1.0);
    assert!((p.bars()[&1].value - 0.75).abs() < 1e-6);
    p.advance(1.0);
    assert!((p.bars()[&1].value - 1.0).abs() < f32::EPSILON);
}

/// A wire rate or value that is not finite leaves no NaN bar: an infinite
/// rate on a `dt == 0` frame keeps the value, a NaN value becomes 0. Before,
/// both bars stayed NaN until the next update.
#[test]
fn a_non_finite_progress_bar_does_not_stay_nan() {
    let mut p = ProgressBars::default();
    let bar = |rate: f32, value: f32| ProgressBar {
        text: [vec![], vec![]],
        orientation: 0,
        rate,
        value,
        colors: [0; 2],
    };
    assert!(p.create(1, bar(f32::INFINITY, 0.25)));
    assert!(p.create(2, bar(0.5, f32::NAN)));
    let value = |p: &ProgressBars, id: u8| p.bars()[&id].value;
    p.advance(0.0);
    assert!(
        (value(&p, 1) - 0.25).abs() < f32::EPSILON,
        "{}",
        value(&p, 1)
    );
    assert!(value(&p, 2).abs() < f32::EPSILON, "{}", value(&p, 2));
    p.advance(1.0);
    assert!(
        (value(&p, 2) - 0.5).abs() < f32::EPSILON,
        "{}",
        value(&p, 2)
    );
}

#[test]
fn elapsed_short_and_the_countdown() {
    assert_eq!(elapsed_short(65), "01:05");
    assert_eq!(elapsed_short(3661), "01:01:01");
    let c = PartyClock::new(vec![], 0, 3, 0);
    assert_eq!(c.seconds(0), Some(3));
    assert_eq!(c.seconds(5000), Some(0));
    assert_eq!(round_seconds(29_500), 30);
}

/// `443` counts down through a change from one waiting state to another; only
/// the end of the wait takes the clock away. Fails when every `473` makes a new
/// clock.
#[test]
fn only_a_start_or_an_end_of_the_wait_changes_the_clock() {
    let mut p = PartyWait::default();
    assert!(!p.redirect(vec![], 2, 1, 0), "no text, no clock");
    assert_eq!(p.clock(), None);
    p.countdown(vec![0x61], 1, 3, 0);
    assert!(!p.redirect(vec![0x62], 1, 1, 1000), "still waiting");
    let clock = p.clock().expect("the countdown");
    assert_eq!((clock.seconds(1000), clock.can_cancel()), (Some(2), true));
    assert!(p.redirect(vec![], 0, 0, 1500));
    assert_eq!(p.clock(), None);
    // A guild battle's wait: a text, no time.
    assert!(p.redirect(vec![0x63], 1, 1, 2000));
    let clock = p.clock().expect("the wait");
    assert_eq!((clock.seconds(2000), clock.can_cancel()), (None, true));
    p.countdown(vec![0x61], 0, 3, 2000);
    assert!(!p.clock().expect("the countdown").can_cancel(), "no flag");
}
