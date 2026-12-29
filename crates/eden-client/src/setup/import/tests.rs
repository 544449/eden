//! The table, each row's default, "Not now", the first
//! profile's `system-guid.dat`. Temp folders only: the legacy folder here is
//! never the real `%LOCALAPPDATA%\Eden`.

use super::{
    Action, IMPORTED_DIR, ImportTarget, LEGACY_FILES, Outcome, apply, decline, plan, should_offer,
};
use crate::setup::settings::{PathKey, PrefValue, SETTINGS_FILE, Settings};
use crate::setup::test_dir::{TempDir, snapshot};
use std::path::{Path, PathBuf};

/// A legacy folder holding every entry of the table, each with its own bytes.
fn full_legacy(tag: &str) -> TempDir {
    let dir = TempDir::new(tag);
    let p = dir.path();
    let write = |rel: &str, bytes: &[u8]| {
        let path = p.join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        std::fs::write(path, bytes).expect("write");
    };
    write(
        "eden-prefs.txt",
        b"eden-prefs 1\nChatState 2\nHiddenWindows 3,4\n",
    );
    write("eden-dev.txt", b"dev");
    write("eden-ui-pregame-layout.txt", b"pregame");
    write("eden-keybinds.txt", b"keys");
    write("Templates/Skills/a.txt", b"skill");
    write("Templates/Equipment/b.txt", b"equip");
    write("eden-ui-layout.txt", b"layout");
    write("party-sort.txt", b"sort");
    write("Chat/2026-11-01.log", b"chat");
    write("system-guid.dat", b"guid-1234");
    write("pipeline-cache.bin", b"cache");
    write("eden.container/SUPERBLOCK", b"sb");
    dir
}

fn target(profile: &Path, first_profile: bool) -> ImportTarget {
    ImportTarget {
        profile_root: profile.to_path_buf(),
        account_root: profile.join("Accounts"),
        first_profile,
        container_configured: false,
    }
}

/// Every default row does what the table says, and no source changes.
#[test]
fn every_default_row_does_what_the_table_says() {
    let legacy = full_legacy("imp-all-legacy");
    let profile = TempDir::new("imp-all-profile");
    let before = snapshot(legacy.path());
    let plan = plan(legacy.path(), &target(profile.path(), true));
    assert_eq!(plan.rows.len(), LEGACY_FILES.len(), "every entry found");
    for row in &plan.rows {
        let expected = if row.entry.action == Action::Leave {
            Outcome::Leave
        } else {
            Outcome::Import
        };
        assert_eq!(row.outcome, expected, "{}", row.entry.name);
        assert_eq!(
            row.ticked,
            row.entry.action != Action::Leave,
            "{}",
            row.entry.name
        );
    }
    let mut settings = Settings::new();
    let imported = apply(&plan, &mut settings).expect("imports");

    let p = profile.path();
    let seeds = p.join("Accounts").join(IMPORTED_DIR);
    let read =
        |path: PathBuf| std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(settings.pref("ChatState"), Some(PrefValue::Int(2)));
    assert_eq!(
        settings.pref("HiddenWindows"),
        Some(PrefValue::Text("3,4".to_owned()))
    );
    assert_eq!(read(p.join("eden-dev.txt")), b"dev");
    assert_eq!(read(p.join("eden-ui-pregame-layout.txt")), b"pregame");
    assert_eq!(read(seeds.join("eden-keybinds.txt")), b"keys");
    assert_eq!(read(seeds.join("Templates/Skills/a.txt")), b"skill");
    assert_eq!(read(seeds.join("Templates/Equipment/b.txt")), b"equip");
    assert_eq!(read(seeds.join("eden-ui-layout.txt")), b"layout");
    assert_eq!(read(seeds.join("party-sort.txt")), b"sort");
    assert_eq!(read(p.join("system-guid.dat")), b"guid-1234");
    assert_eq!(read(p.join("cache").join("pipeline-cache.bin")), b"cache");
    assert!(
        !p.join("Chat").exists() && !seeds.join("Chat").exists(),
        "Chat is left"
    );
    assert!(
        !p.join("eden.container").exists(),
        "the container is not copied"
    );
    assert_eq!(
        settings.path(PathKey::Container),
        Some(legacy.path().join("eden.container"))
    );
    assert!(settings.import_offered());
    assert_eq!(imported.names.len(), LEGACY_FILES.len() - 1);
    assert_eq!(settings.imported().len(), LEGACY_FILES.len() - 1);
    assert_eq!(snapshot(legacy.path()), before, "sources never change");
}

/// "Not now": nothing is written to the legacy folder (byte-compare), and
/// the profile gets only `eden.toml` with `[import] offered = true`.
#[test]
fn not_now_writes_nothing() {
    let legacy = full_legacy("imp-decline-legacy");
    let profile = TempDir::new("imp-decline-profile");
    let before = snapshot(legacy.path());
    let plan = plan(legacy.path(), &target(profile.path(), true));
    assert!(!plan.rows.is_empty(), "expected some");
    let mut settings = Settings::new();
    decline(&mut settings);
    settings
        .save(&profile.path().join(SETTINGS_FILE))
        .expect("save");

    assert_eq!(snapshot(legacy.path()), before, "legacy folder untouched");
    let names: Vec<_> = snapshot(profile.path()).into_keys().collect();
    assert_eq!(names, [PathBuf::from(SETTINGS_FILE)]);
    let saved = Settings::load(&profile.path().join(SETTINGS_FILE))
        .expect("load")
        .expect("present");
    assert!(saved.import_offered());
    assert!(saved.imported().is_empty(), "expected none");
    assert_eq!(saved.pref("ChatState"), None);
    assert_eq!(saved.path(PathKey::Container), None);
}

/// `system-guid.dat` goes to the first profile only; a later one
/// regenerates (nothing copied).
#[test]
fn the_system_guid_goes_to_the_first_profile_only() {
    let legacy = full_legacy("imp-guid-legacy");
    let first = TempDir::new("imp-guid-first");
    let second = TempDir::new("imp-guid-second");
    for (profile, is_first) in [(&first, true), (&second, false)] {
        let plan = plan(legacy.path(), &target(profile.path(), is_first));
        let row = plan
            .rows
            .iter()
            .find(|r| r.entry.action == Action::FirstProfileOnly)
            .expect("guid row");
        let expected = if is_first {
            Outcome::Import
        } else {
            Outcome::Regenerate
        };
        assert_eq!(row.outcome, expected);
        apply(&plan, &mut Settings::new()).expect("imports");
    }
    assert_eq!(
        std::fs::read(first.path().join("system-guid.dat")).expect("copied"),
        b"guid-1234"
    );
    assert!(
        !second.path().join("system-guid.dat").exists(),
        "regenerated, not copied"
    );
}

/// A target that exists is "already present, kept": not overwritten. A
/// configured container is kept too. An unticked row is skipped.
#[test]
fn present_targets_are_kept_and_unticked_rows_skipped() {
    let legacy = full_legacy("imp-kept-legacy");
    let profile = TempDir::new("imp-kept-profile");
    std::fs::write(profile.path().join("eden-dev.txt"), b"mine").expect("write");
    let mut t = target(profile.path(), true);
    t.container_configured = true;
    let mut plan = plan(legacy.path(), &t);
    let outcome = |plan: &super::Plan, name: &str| {
        plan.rows
            .iter()
            .find(|r| r.entry.name == name)
            .map(|r| r.outcome.clone())
    };
    assert_eq!(
        outcome(&plan, "eden-dev.txt"),
        Some(Outcome::AlreadyPresent)
    );
    assert_eq!(
        outcome(&plan, "eden.container"),
        Some(Outcome::AlreadyPresent)
    );
    for row in &mut plan.rows {
        if row.entry.name == "eden-keybinds.txt" {
            row.ticked = false;
        }
    }
    let mut settings = Settings::new();
    let stored = PathBuf::from("../shared.container");
    settings
        .set_path(PathKey::Container, Some(&stored))
        .expect("utf-8");
    let imported = apply(&plan, &mut settings).expect("imports");
    assert_eq!(
        std::fs::read(profile.path().join("eden-dev.txt")).expect("read"),
        b"mine"
    );
    assert_eq!(settings.path(PathKey::Container), Some(stored));
    assert!(
        !profile
            .path()
            .join("Accounts")
            .join(IMPORTED_DIR)
            .join("eden-keybinds.txt")
            .exists()
    );
    assert!(!imported.names.contains(&"eden-keybinds.txt"));
    assert!(!imported.names.contains(&"eden-dev.txt"));
}

/// A default install: the profile IS the legacy folder, so profile-scope
/// files are already present and the import converts and sorts.
#[test]
fn a_default_install_converts_and_sorts_in_place() {
    let legacy = full_legacy("imp-inplace");
    let plan = plan(legacy.path(), &target(legacy.path(), true));
    let outcome = |name: &str| {
        plan.rows
            .iter()
            .find(|r| r.entry.name == name)
            .map(|r| r.outcome.clone())
    };
    assert_eq!(outcome("eden-dev.txt"), Some(Outcome::AlreadyPresent));
    assert_eq!(outcome("system-guid.dat"), Some(Outcome::AlreadyPresent));
    assert_eq!(outcome("eden-prefs.txt"), Some(Outcome::Import));
    assert_eq!(outcome("eden-keybinds.txt"), Some(Outcome::Import));
    let mut settings = Settings::new();
    apply(&plan, &mut settings).expect("imports");
    assert_eq!(settings.pref("ChatState"), Some(PrefValue::Int(2)));
    assert_eq!(
        std::fs::read(
            legacy
                .path()
                .join("Accounts")
                .join(IMPORTED_DIR)
                .join("eden-keybinds.txt")
        )
        .expect("seeded"),
        b"keys"
    );
}

/// The import screen shows only when the profile has no `eden.toml` and the legacy folder
/// holds an entry of the right kind (a folder named like a file is not one).
#[test]
fn the_dialog_shows_only_without_eden_toml_and_with_an_entry() {
    let legacy = TempDir::new("imp-offer-legacy");
    let profile = TempDir::new("imp-offer-profile");
    assert!(!should_offer(legacy.path(), profile.path()), "empty legacy");
    std::fs::create_dir(legacy.path().join("eden-prefs.txt")).expect("dir");
    assert!(!should_offer(legacy.path(), profile.path()), "wrong kind");
    std::fs::write(legacy.path().join("party-sort.txt"), b"x").expect("write");
    assert!(should_offer(legacy.path(), profile.path()));
    std::fs::write(profile.path().join(SETTINGS_FILE), b"").expect("write");
    assert!(
        !should_offer(legacy.path(), profile.path()),
        "eden.toml exists"
    );
}
