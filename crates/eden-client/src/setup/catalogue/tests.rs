//! The catalogue: every code once, each with its kind, and texts with no path
//! or placeholder in them.

use super::{CATALOGUE, Kind, entry};

/// Every catalogued code.
const ALL_CODES: [u16; 14] = [
    5101, 5102, 4501, 2501, 5401, 5402, 5403, 4503, 4504, 5107, 5110, 5115, 5116, 5117,
];

/// Every pre-flight code has exactly one row, and its kind: the rows
/// marked *(warning)* warn, and `5402`;
/// `4504` is a state; the rest stop the start.
///
/// Fails when `5115` is marked `Kind::Failure`.
#[test]
fn every_code_is_catalogued_once_with_its_kind() {
    for code in ALL_CODES {
        assert_eq!(
            CATALOGUE.iter().filter(|e| e.code == code).count(),
            1,
            "EDEN-{code}"
        );
    }
    assert_eq!(CATALOGUE.len(), ALL_CODES.len());
    let of = |kind| {
        let mut codes: Vec<u16> = CATALOGUE
            .iter()
            .filter(|e| e.kind == kind)
            .map(|e| e.code)
            .collect();
        codes.sort_unstable();
        codes
    };
    assert_eq!(of(Kind::Warning), vec![5110, 5115, 5116, 5117, 5402]);
    assert_eq!(of(Kind::State), vec![4504]);
    assert!(entry(4503).is_some_and(super::Entry::blocking));
    assert!(!entry(4504).is_some_and(super::Entry::blocking));
    assert!(entry(9999).is_none());
}

/// The catalogue's texts carry no path and no slot: a finding adds its
/// paths through the caller's redaction, never through these.
///
/// Fails on a `4503` reason with its slot, "Eden cannot write to <path>."
#[test]
fn the_texts_carry_no_path_or_slot() {
    for e in CATALOGUE {
        for text in std::iter::once(e.reason).chain(e.fixes.iter().copied()) {
            assert!(!text.is_empty(), "EDEN-{}", e.code);
            assert!(
                !text.contains(['\\', '<', '>', '{', '}', ':']),
                "EDEN-{}: {text}",
                e.code
            );
        }
        assert!(!e.fixes.is_empty(), "EDEN-{}", e.code);
    }
}
