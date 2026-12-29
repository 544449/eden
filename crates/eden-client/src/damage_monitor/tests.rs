use super::*;

const ROW: f32 = 40.0;

/// A skill's second hit joins its row: the damage adds up and the count
/// shows; another skill takes a new row below. Fails when any row matches (not
/// by skill).
#[test]
fn hits_of_one_skill_share_a_row() {
    let mut m = DamageMonitor::default();
    m.hit(30, 7, 250.0, ROW);
    m.hit(12, 7, 250.0, ROW);
    m.hit(5, 9, 250.0, ROW);
    let rows = m.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].skill, rows[0].damage, rows[0].hits), (7, 42, 2));
    assert!(rows[0].count_shown());
    assert_eq!((rows[1].skill, rows[1].hits), (9, 1));
    assert!(!rows[1].count_shown());
    // A skill-less hit is not the monitor's.
    m.hit(5, 0, 250.0, ROW);
    assert_eq!(m.rows().len(), 2);
}

/// Full (6 rows of 40 in 250), a new skill takes the oldest row and its
/// count starts again. Fails when a row is pushed past the height.
#[test]
fn a_full_monitor_recycles_its_oldest_row() {
    let mut m = DamageMonitor::default();
    for skill in 1..=6 {
        m.hit(1, skill, 250.0, ROW);
        m.hit(1, skill, 250.0, ROW);
        m.tick(0.5, false, None);
    }
    assert_eq!(m.rows().len(), 6);
    m.hit(9, 100, 250.0, ROW);
    let rows = m.rows();
    assert_eq!(rows.len(), 6);
    assert_eq!((rows[0].skill, rows[0].damage, rows[0].hits), (100, 9, 1));
}

/// 4.75 s on, the row fades over 0.25 s, then frees: the next skill takes
/// it in place. Dead, it holds. Fails without the dead hold.
#[test]
fn rows_fade_after_their_life_and_free_their_place() {
    let mut m = DamageMonitor::default();
    m.hit(10, 3, 250.0, ROW);
    m.hit(10, 4, 250.0, ROW);
    m.tick(4.7, false, None);
    assert_eq!(m.rows()[0].alpha(), 1.0);
    m.tick(0.1, true, None);
    assert_eq!(m.rows()[0].alpha(), 1.0, "dead: no fade starts");
    m.tick(0.1, false, Some(0));
    assert_eq!(m.rows()[0].alpha(), 1.0, "held: no fade starts");
    assert!(m.rows()[0].fading.is_none());
    assert!(m.rows()[1].fading.is_some(), "the other row starts fading");
    m.tick(0.3, false, None);
    assert_eq!(m.rows()[1].skill, 0, "faded out: free");
    m.hit(2, 8, 250.0, ROW);
    assert_eq!(m.rows().len(), 2);
    assert_eq!(m.rows()[1].skill, 8);
    assert_eq!(m.rows()[1].alpha(), 1.0);
}

/// Only damage to a non-enemy raises it; heals do not.
#[test]
fn only_damage_to_a_non_enemy_raises_it() {
    assert!(raises(-20, false, false));
    assert!(raises(0, false, false));
    assert!(!raises(5, false, false));
    assert!(!raises(-20, true, false));
    assert!(!raises(-20, false, true));
    assert_eq!(row_height(16.0), 40.0);
}
