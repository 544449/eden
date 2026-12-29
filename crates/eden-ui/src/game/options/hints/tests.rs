#![allow(clippy::expect_used, clippy::indexing_slicing)]

use eden_client::eden_text::{EdenText, template};
use eden_client::options::{EdenPref, OptionsPrefs};
use eden_client::ui_strings::{Language, StringKey};

use super::{LINE_BREAK, hint, row_keys};
use crate::game::options::pages::Row;
use crate::game::options::registry::SETTINGS;

/// The twelve language id slots Eden has tables for (`eden_text`).
const LANGUAGES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 17];

/// The Eden text a key names, if it is one.
fn eden(key: StringKey) -> Option<EdenText> {
    match key {
        StringKey::Eden { text, .. } => Some(text),
        _ => None,
    }
}

/// Every Eden row on an Options page (a check box, a drop list, a slider,
/// a button) has a hint: its text, a line break and its default line, all
/// Eden texts, non-empty in every language (`eden_text` keeps each table
/// whole), and the hint differs from the row's own label. A coverage test
/// like the label census. Fails when a pref's arm in `hint` returns `None`
/// (`Shadows`) or `row_keys` drops the default line.
#[test]
fn every_eden_row_has_a_hint_in_every_language() {
    let prefs = OptionsPrefs::new();
    let mut rows = 0;
    for s in SETTINGS {
        // A host's line is not an option: no hint.
        let Some(row) = s.row().filter(|r| !matches!(r, Row::Status(_))) else {
            continue;
        };
        rows += 1;
        let keys = row_keys(&row, &prefs).unwrap_or_else(|| panic!("{:?}: no hint", s.target));
        assert!(!keys.is_empty(), "{:?}", s.target);
        let first = eden(keys[0]).expect("an Eden text first");
        assert_ne!(first, s.label, "{:?}: the hint repeats the label", s.target);
        // A list's hint names no single default.
        // The bond list's hint is its boxes' (a mask).
        // A window's group row has no one default.
        if !matches!(
            row,
            Row::Button { .. }
                | Row::Titles
                | Row::Bonds
                | Row::Modules
                | Row::List { .. }
                | Row::SettingCommands { .. }
                | Row::ToolboxWindow { .. }
        ) {
            assert_eq!(
                keys.get(1),
                Some(&StringKey::Id(LINE_BREAK)),
                "{:?}",
                s.target
            );
            assert!(keys.len() >= 3, "{:?}: no default line", s.target);
        }
        for key in keys {
            let Some(text) = eden(key) else {
                continue;
            };
            for slot in LANGUAGES {
                let shown = template(text, Language(slot));
                assert!(!shown.trim().is_empty(), "{text:?} in slot {slot}");
            }
        }
    }
    assert!(rows > 150, "{rows} rows");
}

/// A pref with no row has no hint, and every pref with a row has one (`hint`
/// and the registry agree; since `hint` ends in a default
/// arm, this test, not the build, catches a shown row left without a hint). Fails when `hint` gives
/// `PconsEnabled` (no row) a text.
#[test]
fn only_a_pref_without_a_row_has_no_hint() {
    for &pref in EdenPref::ALL {
        let row = SETTINGS
            .iter()
            .find(|s| s.pref() == Some(pref))
            .and_then(super::super::registry::Setting::row);
        assert_eq!(hint(pref).is_some(), row.is_some(), "{pref:?}");
    }
}

/// The default line reads the pref's real default: a box that starts on
/// says on, an inverted row says the box's state, a slider its value.
/// On a phone it is the phone's.
/// Fails when `default_keys` ignores `inverted` or takes the spec's default on
/// every device.
#[test]
fn the_default_line_is_the_real_default() {
    use super::default_keys;
    use eden_client::options::{HwTier, PrefId, spec};
    let mut phone = OptionsPrefs::new();
    phone.set_tier(Some(HwTier::Mobile));
    let occlusion = |prefs| default_keys(prefs, EdenPref::AmbientOcclusion, false, None);
    let off = StringKey::Eden {
        text: EdenText::HintDefaultOff,
        num: None,
    };
    assert_eq!(occlusion(&phone), [off]);
    let prefs = OptionsPrefs::new();
    assert_ne!(occlusion(&prefs), [off]);
    for &pref in EdenPref::ALL {
        let Some(s) = spec(PrefId::Eden(pref)) else {
            continue;
        };
        if !matches!(s.domain, eden_client::options::Domain::Bool) {
            continue;
        }
        let on = default_keys(&prefs, pref, false, None);
        let flipped = default_keys(&prefs, pref, true, None);
        let want = if s.default == 0 {
            EdenText::HintDefaultOff
        } else {
            EdenText::HintDefaultOn
        };
        assert_eq!(on.first().copied().and_then(eden), Some(want), "{pref:?}");
        assert_ne!(on, flipped, "{pref:?}");
    }
}

/// A toolbox window's box names its default (the title bar on, "Auto Size"
/// off); no layout row's hint ends in an empty line. Fails when the default is
/// asked of `spec`, which has no toolbox window rows.
#[test]
fn a_toolbox_windows_boxes_name_their_defaults() {
    use crate::game::options::toolbox_window_rows;
    use eden_client::options::{PrefId, toolbox_window as f};
    let prefs = OptionsPrefs::new();
    let mut named = Vec::new();
    for row in toolbox_window_rows(3) {
        let keys = row_keys(&row, &prefs).expect("a hint");
        let last = keys.last().copied();
        assert_ne!(last, Some(StringKey::Id(LINE_BREAK)), "{row:?}");
        if let Row::Check {
            pref: PrefId::ToolboxWindow(_, field),
            ..
        } = row
        {
            named.push((field, last.and_then(eden)));
        }
    }
    let of = |field| named.iter().find(|n| n.0 == field).and_then(|n| n.1);
    assert_eq!(of(f::TITLEBAR), Some(EdenText::HintDefaultOn));
    assert_eq!(of(f::CLOSE), Some(EdenText::HintDefaultOn));
    assert_eq!(of(f::AUTO_SIZE), Some(EdenText::HintDefaultOff));
    assert_eq!(of(f::LOCK_MOVE), Some(EdenText::HintDefaultOff));
}
