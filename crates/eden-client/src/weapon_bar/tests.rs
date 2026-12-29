//! The weapon sets' tests and the model rules.

use super::*;

#[test]
fn one_request_in_flight() {
    let mut bar = WeaponBar::default();
    assert_eq!(bar.request(1), Some(1));
    assert_eq!(bar.request(2), None);
}

#[test]
fn a_refusal_snaps_the_highlight_back() {
    let mut bar = WeaponBar::default();
    assert_eq!(bar.request(2), Some(2));
    assert_eq!(bar.highlighted, 2);
    bar.rejected();
    assert_eq!((bar.highlighted, bar.pending), (0, None));
    assert_eq!(bar.request(2), Some(2), "a new press sends again");
}

#[test]
fn an_activation_commits_only_the_pending_set() {
    let mut bar = WeaponBar::default();
    let _ = bar.request(1);
    bar.activated(3);
    assert_eq!((bar.committed, bar.pending), (0, None));
    let _ = bar.request(1);
    bar.activated(1);
    assert_eq!((bar.committed, bar.highlighted), (1, 1));
}

#[test]
fn the_model_raises_only_on_a_change_and_refuses_set_4() {
    let mut sets = EquipSets::default();
    assert!(!sets.activate(0));
    assert!(sets.activate(2));
    assert!(!sets.activate(4));
    assert!(!sets.update(4, 1, 2));
    assert!(sets.update(1, 7, 0));
    assert_eq!(
        sets.pairs[1],
        SetPair {
            lead: Some(7),
            off: None
        }
    );
}

#[test]
fn the_cycle_skips_disabled_slots_and_wraps() {
    let bar = WeaponBar::seeded(3, [true, false, true, true]);
    assert_eq!(bar.cycle(true), 0);
    let bar = WeaponBar::seeded(0, [true, false, false, false]);
    assert_eq!(bar.cycle(true), 0, "lands on the current set");
}

/// A change on the weapon hands rewrites the ACTIVE set's pair to the hands as
/// they are, and only it; an emptied hand empties the pair's side.
#[test]
fn the_hands_rewrite_only_the_active_set() {
    let mut sets = EquipSets::default();
    assert!(sets.update(0, 10, 11));
    assert!(sets.update(2, 20, 0));
    assert!(sets.activate(2));
    sets.hands_changed(Some(30), None);
    assert_eq!(
        sets.pairs[2],
        SetPair {
            lead: Some(30),
            off: None
        }
    );
    assert_eq!(
        sets.pairs[0],
        SetPair {
            lead: Some(10),
            off: Some(11)
        }
    );
    sets.hands_changed(None, Some(31));
    assert_eq!(
        sets.pairs[2],
        SetPair {
            lead: None,
            off: Some(31)
        }
    );
}

/// A set gives its readers no off-hand under a two-handed lead (a staff, a
/// bow), and the stored pair keeps it: the next one-hander shows it again.
/// **Fails if** the off-hand is shown, or lost.
#[test]
fn a_two_handed_lead_hides_the_sets_off_hand() {
    const STAFF: u32 = 1;
    const SWORD: u32 = 2;
    const SHIELD: u32 = 3;
    let flags = |id| match id {
        STAFF => Some(crate::inventory::ITEM_FLAG_TWO_HANDED),
        SWORD | SHIELD => Some(0),
        _ => None,
    };
    let mut sets = EquipSets::default();
    let mut read = |lead, off| {
        assert!(sets.update(0, lead, off));
        let stored = sets.pairs[0];
        assert_eq!(stored.off, (off != 0).then_some(off), "stored as set");
        let shown = stored.in_hand(flags);
        (shown.lead, shown.off)
    };
    assert_eq!(read(STAFF, SHIELD), (Some(STAFF), None));
    assert_eq!(read(SWORD, SHIELD), (Some(SWORD), Some(SHIELD)));
    assert_eq!(read(STAFF, 0), (Some(STAFF), None));
    assert_eq!(read(0, SHIELD), (None, Some(SHIELD)));
    assert_eq!(read(9, SHIELD), (Some(9), Some(SHIELD)), "not known yet");
}
