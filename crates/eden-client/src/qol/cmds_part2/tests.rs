//! Chat commands part 2's rules.

use super::{MarkerArg, PREFS, PrefKind, PrefPlan, PrefWrite, custom_marker, plan, sanitise};

/// `SanitisePrefName`: case, spaces and punctuation drop out, so "Vertical
/// Sync", "vertical-sync" and "VERTICALSYNC" are one slug. Fails on a space or
/// a hyphen kept, or the case kept.
#[test]
fn a_pref_name_slugs_without_case_spaces_or_punctuation() {
    assert_eq!(sanitise("Vertical Sync"), "verticalsync");
    assert_eq!(sanitise("vertical-sync"), "verticalsync");
    assert_eq!(sanitise("VERTICALSYNC"), "verticalsync");
    assert_eq!(sanitise("Anti-Aliasing:"), "antialiasing");
}

/// The three handlers: a value or enum pref sets a number, and without
/// one prints its current value (the value pref then its syntax, the enum
/// its values); a bad word gives the value pref's syntax alone and the
/// enum's values alone; a flag takes `toggle` or `1` (anything else 0),
/// and ignores a word that is not a number. Every row has an Eden pref the
/// model owns. Fails on a flag set to 2, a syntax line for the enum, or a row
/// with no spec.
#[test]
fn the_pref_handlers_are_gwtoolbox_s() {
    use crate::options::PrefId;
    let set = |v| PrefPlan {
        write: Some(PrefWrite::To(v)),
        ..PrefPlan::default()
    };
    assert_eq!(plan(PrefKind::Value, Some("40")), set(40));
    assert_eq!(
        plan(PrefKind::Value, None),
        PrefPlan {
            current: true,
            syntax: true,
            ..PrefPlan::default()
        }
    );
    assert_eq!(
        plan(PrefKind::Value, Some("x")),
        PrefPlan {
            syntax: true,
            ..PrefPlan::default()
        }
    );
    assert_eq!(plan(PrefKind::Enum, Some("2")), set(2));
    assert_eq!(
        plan(PrefKind::Enum, None),
        PrefPlan {
            current: true,
            values: true,
            ..PrefPlan::default()
        }
    );
    assert_eq!(plan(PrefKind::Flag, Some("1")), set(1));
    assert_eq!(plan(PrefKind::Flag, Some("2")), set(0));
    assert_eq!(
        plan(PrefKind::Flag, Some("toggle")),
        PrefPlan {
            write: Some(PrefWrite::Toggle),
            ..PrefPlan::default()
        }
    );
    assert_eq!(plan(PrefKind::Flag, Some("x")), PrefPlan::default());
    assert_eq!(
        plan(PrefKind::Flag, None),
        PrefPlan {
            current: true,
            ..PrefPlan::default()
        }
    );
    for row in PREFS {
        assert!(crate::options::spec(row.id).is_some(), "{row:?}");
    }
    // The anti-aliasing enum's MSAA k is the model's row k + 1.
    assert_eq!(super::to_model(PrefId::AntiAlias, 0), 0);
    assert_eq!(super::to_model(PrefId::AntiAlias, 3), 4);
    assert_eq!(super::from_model(PrefId::AntiAlias, 4), 3);
    assert_eq!(super::enum_values(PrefId::AntiAlias), [0, 1, 2, 3, 4]);
}

/// `CmdCustomMarker`: `clear` alone clears; two numbers place; one number,
/// a word, or `clear` with more is the syntax. Fails if one number is accepted
/// or `clear x` clears.
#[test]
fn custom_marker_takes_clear_or_two_numbers() {
    let w = |l: &str| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(custom_marker(&w("clear")), Some(MarkerArg::Clear));
    assert_eq!(
        custom_marker(&w("1200.5 -340")),
        Some(MarkerArg::At([1200.5, -340.0]))
    );
    assert_eq!(custom_marker(&w("12")), None);
    assert_eq!(custom_marker(&w("a b")), None);
    assert_eq!(custom_marker(&w("clear 5")), None);
}

/// `nan` and `inf` are no coordinates: the syntax, not a marker at NaN.
/// Rust's float parse alone would take them.
#[test]
fn custom_marker_refuses_non_finite_numbers() {
    let w = |l: &str| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    for line in ["nan 1", "1 inf", "-infinity 0"] {
        assert_eq!(custom_marker(&w(line)), None, "{line}");
    }
}
