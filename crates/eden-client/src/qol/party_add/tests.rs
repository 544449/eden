//! `/addhero`'s and `/addhenchman`'s matching.

use super::*;

/// `FindProfessionMatch` takes the first profession containing the search; the name pick the
/// earliest position, then the shorter name. **Fails if** the order of professions, the
/// position rule or the tie rule changes.
#[test]
fn the_search_matches_as_gwtoolbox_matches() {
    assert_eq!(find_profession("mo", &[]), Some(3), "monk");
    assert_eq!(
        find_profession("e", &[]),
        Some(2),
        "ranger before necromancer"
    );
    assert_eq!(find_profession("derv", &[]), Some(10));
    assert_eq!(find_profession("xyz", &[]), None);
    // The game's own names match too (a German client's "Elementarmagier").
    let mut de = vec![String::new(); 11];
    de[6] = "Elementarmagier".to_owned();
    assert_eq!(find_profession("magier", &de), Some(6));
    assert_eq!(
        find_profession("mo", &de),
        Some(3),
        "the English names still match"
    );
    let names = vec![
        (1, "Master of Whispers".to_owned()),
        (2, "Olias".to_owned()),
        (3, "Livia".to_owned()),
        (4, "Gwen".to_owned()),
    ];
    assert_eq!(
        best_match("li", &names),
        Some(3),
        "position 0 beats Olias' 1"
    );
    assert_eq!(best_match("whisp", &names), Some(1));
    assert_eq!(best_match("zz", &names), None);
    let tie = vec![(7, "Ab Long".to_owned()), (8, "Ab".to_owned())];
    assert_eq!(best_match("ab", &tie), Some(8), "the shorter on a tie");
    assert!(can_add_to_party(true, true, (3, 8)));
    assert!(!can_add_to_party(true, false, (3, 8)), "not the leader");
    assert!(!can_add_to_party(true, true, (8, 8)), "full");
    assert!(!can_add_to_party(false, true, (3, 8)), "explorable");
}
