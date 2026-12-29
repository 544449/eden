#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use super::*;
use crate::options::{EdenPref, HEADER, save};
use crate::qol::lists::Kind;

/// A distinctive number a `No` pref is set to.
const MARKER_VALUE: u32 = 0x00C0_FFEE;

/// Every `SPECS` row of the client's own options has a mark listed.
#[test]
fn every_client_option_has_a_mark() {
    for s in SPECS {
        if matches!(s.id, PrefId::Flag(_) | PrefId::Value(_) | PrefId::Enum(_)) {
            assert!(
                CLIENT_MARKS.iter().any(|&(id, _)| id == s.id),
                "{} has no mark",
                s.key
            );
        }
    }
}

/// A list with a typed text column is never shared freely.
#[test]
fn a_list_with_typed_text_is_at_least_shown() {
    for id in ListId::ALL {
        let typed = id.spec().columns.iter().any(|c| {
            matches!(
                c.kind,
                Kind::Text { .. } | Kind::Pattern { .. } | Kind::Secret { .. }
            )
        });
        if typed {
            assert_ne!(list_mark(id), Mark::Yes, "{id:?}");
        }
        if id.private() {
            assert_eq!(list_mark(id), Mark::No, "{id:?}");
        }
    }
}

/// The machine's rows and the account rows are never shared.
#[test]
fn machine_and_account_rows_are_no() {
    for id in [
        PrefId::Eden(EdenPref::FrameCap),
        PrefId::Eden(EdenPref::DownloadSpeed),
        PrefId::Eden(EdenPref::LiveSplitPort),
        PrefId::Value(value::SCREEN_BORDERLESS),
        PrefId::Enum(enum_pref::INTERFACE_SIZE),
        PrefId::Value(value::MOBILE_UI_SCALE),
        PrefId::Enum(enum_pref::FRAME_LIMITER),
        PrefId::AntiAlias,
        PrefId::Flag(flag::EMAIL_ADDRESS),
        PrefId::Flag(flag::SAVE_PASSWORD),
    ] {
        assert_eq!(pref_mark(id), Mark::No, "{id:?}");
    }
    assert_eq!(
        pref_mark(PrefId::Eden(EdenPref::PartyBroadcast)),
        Mark::Guarded
    );
    assert_eq!(pref_mark(PrefId::Eden(EdenPref::HideNames)), Mark::Guarded);
}

/// Every `No` pref and list filled with a marker, an unknown line and a
/// character line in the prefs text, everything ticked: no marker, no
/// unknown key and no character key in the file; a shared option is.
#[test]
fn an_export_never_carries_a_no_store() {
    let char_key = SPECS
        .iter()
        .find(|s| save::is_char_pref(s.id))
        .map(|s| s.key)
        .expect("a character pref");
    let text = format!(
        "{HEADER}\nSecretUnknownKey MARKER-UNKNOWN\nEmail marker@example.invalid\n\
         @0123456789abcdef {char_key} 4242424\n"
    );
    let (mut prefs, _) = OptionsPrefs::decode(&text);
    let mut no_keys = Vec::new();
    for s in SPECS {
        if pref_mark(s.id) == Mark::No && prefs.set(s.id, MARKER_VALUE) {
            no_keys.push(s.key);
        }
    }
    let shared = SPECS
        .iter()
        .find(|s| pref_mark(s.id) == Mark::Yes && matches!(s.id, PrefId::Eden(_)))
        .expect("a shared option");
    prefs.set(shared.id, shared.default ^ 1);
    let mut lists = Lists::default();
    for id in ListId::ALL {
        let marker = format!("MARKER-LIST-{id:?}");
        let cells = id.spec().columns.iter().map(|_| marker.clone()).collect();
        lists.set(id, vec![cells]);
    }
    let files: Vec<(ShareFile, String)> = ShareFile::ALL
        .into_iter()
        .map(|f| (f, format!("text of {}", f.name())))
        .collect();
    let src = Sources {
        prefs: &prefs,
        lists: &lists,
        files: &files,
    };
    let out = export(&src, &Selection::everything());
    assert!(out.starts_with("version = 1"), "{out}");
    assert!(out.contains(shared.key), "a shared option is written");
    for key in no_keys {
        assert!(!out.contains(&format!("{key} =")), "{key} written");
    }
    assert!(
        !out.contains(&MARKER_VALUE.to_string()),
        "a No value written"
    );
    for id in ListId::ALL
        .into_iter()
        .filter(|&id| list_mark(id) == Mark::No)
    {
        assert!(
            !out.contains(&format!("MARKER-LIST-{id:?}\"")),
            "{id:?} written"
        );
    }
    for bad in [
        "MARKER-UNKNOWN",
        "SecretUnknownKey",
        "marker@example",
        "0123456789abcdef",
    ] {
        assert!(!out.contains(bad), "{bad} written");
    }
}

/// Unticked parts and lists stay out; aliases and hotkeys start unticked.
#[test]
fn the_picker_starts_with_aliases_and_hotkeys_off() {
    let sel = Selection::opening();
    assert!(sel.lists_off.contains(&ListId::CommandAliases));
    assert!(sel.files_off.contains(&ShareFile::Hotkeys));
    let mut lists = Lists::default();
    lists.set(ListId::CommandAliases, vec![vec!["MARKER-ALIAS".into()]]);
    let files = [(ShareFile::Hotkeys, "MARKER-HOTKEY".to_owned())];
    let prefs = OptionsPrefs::new();
    let src = Sources {
        prefs: &prefs,
        lists: &lists,
        files: &files,
    };
    let out = export(&src, &sel);
    assert!(
        !out.contains("MARKER-ALIAS") && !out.contains("MARKER-HOTKEY"),
        "{out}"
    );
    let none = Selection::default();
    assert_eq!(export(&src, &none).trim(), "version = 1");
}

/// A file of one hostile thing each changes nothing: a `No` key, a
/// character line, an unknown key and table are refused; an over-long row,
/// a newer version, a bad value refuse the file.
#[test]
fn a_hostile_file_changes_nothing() {
    let live = OptionsPrefs::new();
    let no_key = SPECS
        .iter()
        .find(|s| pref_mark(s.id) == Mark::No)
        .map(|s| s.key)
        .expect("a No option");
    let refused = [
        format!("version = 1\n[options]\n{no_key} = \"1\"\n"),
        "version = 1\n[options]\n\"@0123456789abcdef\" = \"7\"\n".to_owned(),
        "version = 1\n[options]\nEmail = \"x@example.invalid\"\n".to_owned(),
        "version = 1\n[secrets]\nkey = \"x\"\n".to_owned(),
        "version = 1\n[lists]\nTwitchToken = [[\"x\"]]\n".to_owned(),
        "version = 1\n[files]\n\"eden.toml\" = \"x\"\n".to_owned(),
    ];
    for text in &refused {
        let plan = parse_import(text, &live).expect(text);
        assert!(
            plan.prefs.is_empty() && plan.lists.is_empty() && plan.files.is_empty(),
            "{text}"
        );
        assert!(plan.refused > 0, "{text}");
    }
    let long = "x".repeat(crate::qol::lists::MAX_CELL + 1);
    let alias_key = ListId::CommandAliases.spec().key;
    for text in [
        format!("version = 1\n[lists]\n{alias_key} = [[\"{long}\"]]\n"),
        "version = 2\n".to_owned(),
        "[options]\n".to_owned(),
        "version = 1\n[options]\nVolMaster = 5\n".to_owned(),
        "not toml [".to_owned(),
    ] {
        assert!(parse_import(&text, &live).is_err(), "{text}");
    }
    let huge = format!("version = 1\n# {}\n", "x".repeat(MAX_IMPORT_BYTES));
    assert_eq!(parse_import(&huge, &live), Err(ImportError::TooLarge));
}

/// An exported file reads back as the same changes; a guarded change left
/// unticked is not applied, ticked it is.
#[test]
fn a_guarded_change_applies_only_when_ticked() {
    let mut prefs = OptionsPrefs::new();
    let guarded = PrefId::Eden(EdenPref::PartyBroadcast);
    // Its default is on: the change is the other value.
    let off = SPECS
        .iter()
        .find(|s| s.id == guarded)
        .expect("the guarded option")
        .default
        ^ 1;
    let shared = SPECS
        .iter()
        .find(|s| pref_mark(s.id) == Mark::Yes && matches!(s.id, PrefId::Eden(_)))
        .expect("a shared option");
    prefs.set(guarded, off);
    prefs.set(shared.id, shared.default ^ 1);
    let lists = Lists::default();
    let src = Sources {
        prefs: &prefs,
        lists: &lists,
        files: &[],
    };
    let text = export(&src, &Selection::everything());
    let live = OptionsPrefs::new();
    let plan = parse_import(&text, &live).expect("its own export");
    let mut choice = plan.opening_choice();
    let chosen = plan.chosen(&choice);
    assert!(chosen.prefs.contains(&(shared.id, shared.default ^ 1)));
    assert!(
        !chosen.prefs.iter().any(|&(id, _)| id == guarded),
        "unticked"
    );
    choice.guarded_on.insert(guarded);
    assert!(plan.chosen(&choice).prefs.contains(&(guarded, off)));
}

/// A profile name is a plain file name in the profiles folder: path
/// separators and dots are dropped, a device name or nothing is refused.
#[test]
fn a_profile_name_never_leaves_its_folder() {
    assert_eq!(
        profile_file_name("Raid Night").as_deref(),
        Some("Raid Night.toml")
    );
    assert_eq!(
        profile_file_name("../../eden").as_deref(),
        Some("eden.toml")
    );
    assert_eq!(profile_file_name("a/b\\c:d").as_deref(), Some("abcd.toml"));
    assert_eq!(profile_file_name("con"), None);
    assert_eq!(profile_file_name("  ..."), None);
}
