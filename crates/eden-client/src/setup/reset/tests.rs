//! The reset tests and the request dispatch. Every file is
//! in a temp folder.

use super::{Outcome, backup_name, carry_out, reset_settings};
use crate::setup::machine::Request;
use crate::setup::profile::{PORTABLE_DIR, PORTABLE_MARKER};
use crate::setup::settings::{
    DataSource, LauncherFlag, Loaded, PREFS_FILE, PathKey, SETTINGS_FILE, Settings, SettingsError,
    load_or_migrate,
};
use crate::setup::test_dir::{TempDir, snapshot};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// 2026-11-04 15:30:45 UTC (day 20 761 since 1970-01-01).
const NOW: u64 = 1_793_806_245;

const SETTINGS: &str = "\
# my settings
[paths]
container = \"eden.container\" # relative: a portable profile
accounts = \"Accounts\"
future_path = \"/x\"

[data]
source = \"container-then-gw-dat\"

[launcher]
mode = \"live\"
skip = true

[prefs]
Volume = 7

[import]
offered = true
";

fn write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(path, bytes).expect("write");
}

/// A portable Eden folder: the marker beside `EdenData/`, which holds
/// `eden.toml`, the container, an account folder, `system-guid.dat`, the
/// logs, an old `eden-prefs.txt` and a cache file. Returns the profile root.
fn portable_profile(eden: &Path) -> PathBuf {
    write(&eden.join(PORTABLE_MARKER), b"portable\n");
    let profile = eden.join(PORTABLE_DIR);
    write(&profile.join(SETTINGS_FILE), SETTINGS.as_bytes());
    write(
        &profile.join("eden.container").join("data.000"),
        &[1, 2, 3, 4],
    );
    write(&profile.join("eden.container").join("LOCK"), b"");
    write(
        &profile
            .join("Accounts")
            .join("0123456789abcdef")
            .join("keybinds.txt"),
        b"F1 = map\n",
    );
    write(&profile.join("system-guid.dat"), &[0x5A; 16]);
    write(
        &profile.join("logs").join("eden-20261104-120000-42.log"),
        b"Eden 0.1\n",
    );
    write(&profile.join("logs").join("eden-exit.log"), b"exit 0\n");
    write(
        &profile.join(PREFS_FILE),
        format!("{}\nVolume 3\n", crate::options::HEADER).as_bytes(),
    );
    write(&profile.join("cache").join("maps.list"), b"map list");
    profile
}

/// The reset keeps the old file as `eden.toml.bak-<UTC stamp>`, byte
/// for byte; the new `eden.toml` holds `[paths]` and `[data]` (unknown keys
/// in them included) and nothing else; every other file of the Eden folder
/// (the marker, the container, the account root, `system-guid.dat`, the
/// logs, `eden-prefs.txt`, the cache) is byte-identical; and the next
/// start reads the new file, defaults and the same folders, without
/// re-migrating `eden-prefs.txt`.
///
/// Fixture: `eden-prefs.txt` holds `Volume 3` where the old `eden.toml`
/// holds `Volume = 7`, so a reset that leaves no `eden.toml` behind is
/// caught by the migration it would trigger.
///
/// Fails when the old file is deleted instead of renamed (no backup), when it
/// is renamed without regenerating (the next start migrates `Volume 3`), or
/// with `Settings::new` for `reset_keeping_locations` (`[paths] container` is
/// gone).
#[test]
fn reset_keeps_folders_and_the_marker_and_touches_nothing_else() {
    let eden = TempDir::new("reset-portable");
    let profile = portable_profile(eden.path());
    let before = snapshot(eden.path());

    let reset = reset_settings(&profile, NOW).expect("reset");

    let bak = profile.join("eden.toml.bak-20261104-153045");
    assert_eq!(reset.backup.as_deref(), Some(bak.as_path()));
    let mut after = snapshot(eden.path());
    let mut before = before;
    let rel = |p: &Path| p.strip_prefix(eden.path()).expect("under").to_path_buf();
    assert_eq!(
        after.remove(&rel(&bak)),
        Some(Some(SETTINGS.as_bytes().to_vec())),
        "the backup is the old file, byte for byte"
    );
    let new_text = after
        .remove(&rel(&profile.join(SETTINGS_FILE)))
        .flatten()
        .expect("eden.toml exists after the reset");
    before.remove(&rel(&profile.join(SETTINGS_FILE)));
    assert_eq!(after, before, "a file other than eden.toml changed");

    let new_text = String::from_utf8(new_text).expect("utf-8");
    assert_eq!(new_text, reset.settings.to_text());
    assert!(new_text.contains("future_path = \"/x\""), "{new_text}");
    let fresh = Settings::parse(&new_text).expect("parses");
    assert_eq!(
        fresh.path(PathKey::Container),
        Some(PathBuf::from("eden.container"))
    );
    assert_eq!(
        fresh.path(PathKey::Accounts),
        Some(PathBuf::from("Accounts"))
    );
    assert_eq!(fresh.data_source(), Some(DataSource::ContainerThenGameDat));
    assert_eq!(fresh.launcher_mode(), None);
    assert_eq!(fresh.launcher_flag(LauncherFlag::Skip), None);
    assert_eq!(fresh.pref("Volume"), None);
    assert!(!fresh.import_offered());

    let (next, loaded) = load_or_migrate(&profile).expect("next start");
    assert_eq!(
        loaded,
        Loaded::Existing,
        "the next start re-migrated eden-prefs.txt"
    );
    assert_eq!(next.pref("Volume"), None);
    assert_eq!(
        next.path(PathKey::Container),
        Some(PathBuf::from("eden.container"))
    );
}

/// A backup of the same name (a second reset in the same second) is never
/// overwritten: the reset is refused and both files are unchanged.
///
/// Fails with `File::create` for `create_new` in `write_new`: the earlier
/// backup is overwritten with the current file.
#[test]
fn an_existing_backup_is_never_overwritten() {
    let root = TempDir::new("reset-twice");
    let profile = root.path();
    write(&profile.join(SETTINGS_FILE), SETTINGS.as_bytes());
    let bak = profile.join(backup_name(NOW));
    write(&bak, b"[prefs]\nthe = \"first backup\"\n");
    let before = snapshot(profile);

    let error = reset_settings(profile, NOW).expect_err("refused");
    assert!(
        matches!(&error, SettingsError::Io { source, .. }
            if source.kind() == std::io::ErrorKind::AlreadyExists),
        "{error:?}"
    );
    assert_eq!(snapshot(profile), before);
}

/// A file that does not parse is not reset: its folder choices cannot be
/// carried, and such a file is never overwritten. Nothing is written.
///
/// Fails when a parse error backs up and writes `Settings::new`: `eden.toml`
/// changes and a `.bak` appears.
#[test]
fn a_malformed_file_is_not_reset() {
    let root = TempDir::new("reset-malformed");
    let profile = root.path();
    write(&profile.join(SETTINGS_FILE), b"[paths\ncontainer = \"x\"\n");
    let before = snapshot(profile);

    let error = reset_settings(profile, NOW).expect_err("refused");
    assert!(
        matches!(error, SettingsError::Malformed { .. }),
        "{error:?}"
    );
    assert_eq!(snapshot(profile), before);
}

/// The backup's stamp is UTC `YYYYMMDD-HHMMSS`, zero-padded, at the epoch,
/// at a known instant, and on a leap day.
///
/// Fails when `civil`'s March shift is dropped (months from January), or when
/// day and month are swapped in `backup_name`'s format: the 2026-11-04 row.
#[test]
fn the_backup_name_is_a_utc_stamp() {
    assert_eq!(backup_name(0), "eden.toml.bak-19700101-000000");
    assert_eq!(backup_name(NOW), "eden.toml.bak-20261104-153045");
    // 2024-02-29 23:59:59 UTC = day 19 782.
    assert_eq!(
        backup_name(19_782 * 86_400 + 86_399),
        "eden.toml.bak-20240229-235959"
    );
}

/// The dispatch: `ClearCache` empties `<profile>/cache/` and nothing beside
/// it; `ResetSettings` on a profile with no `eden.toml` writes nothing;
/// every other request is not a Settings action.
///
/// Fixture: files beside `cache/` and a sibling named `cache.keep`, so a
/// clear aimed one level up, or by a name prefix, is caught.
///
/// Fails when `profile_root` is cleared instead of `cache_dir(profile_root)` (a
/// path one level up): `system-guid.dat` is gone.
#[test]
fn the_requests_reach_the_cache_and_the_reset_and_nothing_else() {
    let root = TempDir::new("reset-dispatch");
    let profile = root.path();
    write(&profile.join("system-guid.dat"), &[7; 16]);
    write(&profile.join("cache.keep").join("x"), b"keep");
    write(&profile.join("cache").join("pipeline.bin"), &[0; 64]);
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(NOW);

    let cleared = match carry_out(&Request::ClearCache, profile, now) {
        Some(Outcome::Cleared(cleared)) => cleared,
        other => panic!("not a clear: {other:?}"),
    };
    assert_eq!(cleared.files_removed, 1);
    let after = snapshot(profile);
    assert_eq!(
        after.get(Path::new("system-guid.dat")),
        Some(&Some(vec![7; 16]))
    );
    assert_eq!(
        after.get(&Path::new("cache.keep").join("x")),
        Some(&Some(b"keep".to_vec()))
    );
    assert_eq!(
        after.get(Path::new("cache")),
        Some(&None),
        "the folder stays"
    );
    assert!(!profile.join("cache").join("pipeline.bin").exists());

    let before = snapshot(profile);
    let reset = match carry_out(&Request::ResetSettings, profile, now) {
        Some(Outcome::Reset(Ok(reset))) => reset,
        other => panic!("reset failed: {other:?}"),
    };
    assert_eq!(reset.backup, None);
    assert_eq!(snapshot(profile), before, "a reset with no eden.toml wrote");

    assert!(carry_out(&Request::Exit, profile, now).is_none());
    assert!(carry_out(&Request::OpenLogFolder, profile, now).is_none());
}
