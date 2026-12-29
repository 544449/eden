use super::{
    CALL_TO_THE_TORMENT, DupingPrefs, DupingTracker, Kind, Seen, counters_line, kind_of, max_hp,
    since_text,
};
use crate::ui_strings::Language;

const SOUL: u32 = 5256;
const WATER: u32 = 5257;

fn seen(agent: u32, model: u32, hp: f32, casting: Option<u32>) -> Seen {
    Seen {
        agent,
        model,
        enemy: true,
        alive: true,
        hp,
        pips: 2,
        casting,
        distance_sq: 100.0,
    }
}

/// The tormentors' kinds and their max health fallback.
#[test]
fn tormentors_by_model() {
    assert_eq!(kind_of(5232), Some(Kind::Soul));
    assert_eq!(kind_of(5255), Some(Kind::Mind));
    assert_eq!(kind_of(1), None);
    assert_eq!(max_hp(SOUL, 0, true), 1080);
    assert_eq!(max_hp(SOUL, 500, false), 500);
    assert_eq!(max_hp(1, 0, false), 0);
}

/// Counted in range; kept under the kind's threshold; a Call to the Torment
/// counts a dupe once per 5 s; outside the Domain of Anguish everything
/// clears. Fails when the 5 s gap is dropped.
#[test]
fn tormentors_are_counted_kept_and_their_dupes_stamped() {
    let prefs = DupingPrefs::default();
    let mut t = DupingTracker::default();
    let frame = [
        seen(1, SOUL, 0.5, Some(CALL_TO_THE_TORMENT)),
        seen(2, SOUL, 0.9, None),
        seen(3, WATER, 0.4, None),
        Seen {
            distance_sq: 1e9,
            ..seen(4, WATER, 0.1, None)
        },
    ];
    t.update(1000, true, Some(&frame), &prefs);
    assert_eq!(t.counts(), [2, 1, 0]);
    assert_eq!(t.rows(Kind::Soul).len(), 1, "0.9 is over souls' 60 %");
    assert_eq!(t.rows(Kind::Soul)[0].count, 1);
    t.update(3000, true, Some(&frame), &prefs);
    assert_eq!(t.rows(Kind::Soul)[0].count, 1, "within 5 s");
    t.update(7000, true, Some(&frame), &prefs);
    assert_eq!(t.rows(Kind::Soul)[0].count, 2);
    assert_eq!(since_text(&t.rows(Kind::Soul)[0], 72_000), "1:05");
    assert!(!t.hidden(&prefs, true));
    t.update(8000, false, Some(&frame), &prefs);
    assert!(t.rows(Kind::Soul).is_empty() && t.hidden(&prefs, false));
}

/// The rows: above 35 % more pips first, else more health first; the
/// counters line names the shown counters.
#[test]
fn rows_order_and_the_counters_line() {
    let prefs = DupingPrefs {
        thresholds: [100; 3],
        ..DupingPrefs::default()
    };
    let mut t = DupingTracker::default();
    let mut a = seen(1, SOUL, 0.8, None);
    a.pips = 1;
    let mut b = seen(2, SOUL, 0.5, None);
    b.pips = 3;
    let c = seen(3, SOUL, 0.2, None);
    t.update(0, true, Some(&[a, b, c]), &prefs);
    let order: Vec<u32> = t.rows(Kind::Soul).iter().map(|d| d.agent).collect();
    assert_eq!(order[..2], [2, 1], "pips above 35 %");
    assert_eq!(
        counters_line(&prefs, [3, 0, 1], Language(0)).as_deref(),
        Some("3 Souls    0 Waters    1 Minds")
    );
    assert_eq!(
        counters_line(&prefs, [3, 0, 1], Language(3)).as_deref(),
        Some("Seelen: 3    Wasser: 0    Geist: 1")
    );
    let none = DupingPrefs {
        counters: [false; 3],
        ..prefs
    };
    assert_eq!(counters_line(&none, [1, 1, 1], Language(0)), None);
}
