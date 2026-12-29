use super::*;

/// The name greater-than is the string compare: case-sensitive UTF-16
/// code units, so `'B'` (0x42) sorts before `'a'` (0x61); the sort is stable
/// and returns the arrival indices. Fails when `sorted` returns the arrival
/// order.
#[test]
fn rows_sort_by_the_clients_compare() {
    let names = ["charlie", "Bravo", "alpha", "Bravo"];
    assert_eq!(sorted(&names), [1, 3, 2, 0]);
    assert!(name_greater("alpha", "Bravo"));
    assert!(!name_greater("Bravo", "Bravo"));
    // A prefix sorts first.
    assert!(name_greater("Eden10", "Eden1"));
    assert_eq!(sorted::<&str>(&[]), Vec::<usize>::new());
}

/// Updating OK: it needs a selection and no pick in flight. Fails when `issued`
/// is ignored.
#[test]
fn ok_is_enabled_by_a_selection_until_the_pick_goes_out() {
    assert!(ok_enabled(true, false));
    assert!(!ok_enabled(false, false));
    assert!(!ok_enabled(true, true));
}
