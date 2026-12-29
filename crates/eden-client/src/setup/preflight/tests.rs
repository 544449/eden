//! The pre-flight: each condition produces exactly its
//! code, a missing folder is not created, `5116` names both builds and fires
//! only above the ceiling, `5117` only for a portable profile and only
//! outside the Eden folder, and no message carries a path the caller did not
//! redact. Every file is in a temp folder; no network.

use std::path::{Path, PathBuf};

use super::{Inputs, ceiling, exe, folders, game_dat, hostile, outside_eden_folder, run};
use crate::setup::machine::{DataSource, Finding, ProfileFacts, SetupKind};
use crate::setup::profile::SUPERBLOCK_FILE;
use crate::setup::test_dir::TempDir;

/// The redaction the tests pass: every path is `<P>`.
fn hidden(_: &Path) -> String {
    "<P>".to_owned()
}

fn codes(findings: &[Finding]) -> Vec<u16> {
    findings.iter().map(|f| f.code).collect()
}

/// A profile under `root` whose folders all exist and are writable.
fn made(root: &Path) -> ProfileFacts {
    let p = ProfileFacts::defaults(SetupKind::Install, root);
    for dir in [&p.root, &p.accounts, &p.logs, &p.captures, &p.container] {
        std::fs::create_dir_all(dir).expect("folder");
    }
    p
}

/// Makes `dir` refuse new entries until dropped (the fixture of
/// `eden-container/tests/read_only.rs`): unix `chmod 555`, Windows a deny
/// ACE for Everyone on "write data / add file" and "append data / add
/// subdirectory".
struct WriteProtect(PathBuf);

impl WriteProtect {
    /// `None` when the fixture does not hold here (a unix root user).
    fn new(dir: &Path) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555))
                .expect("chmod 555");
        }
        #[cfg(windows)]
        {
            let status = std::process::Command::new("icacls")
                .arg(dir)
                .args(["/deny", "*S-1-1-0:(WD,AD)"])
                .output()
                .expect("icacls runs");
            assert!(status.status.success(), "icacls /deny: {status:?}");
        }
        let guard = Self(dir.to_path_buf());
        let canary = dir.join("fixture-canary");
        if std::fs::File::create(&canary).is_ok() {
            let _ = std::fs::remove_file(&canary);
            return None;
        }
        Some(guard)
    }
}

impl Drop for WriteProtect {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("icacls")
                .arg(&self.0)
                .args(["/remove:d", "*S-1-1-0"])
                .output();
        }
    }
}

/// Writable folders give nothing; a missing folder gives nothing **and is
/// not created** (the checks only read, and probe what exists).
///
/// Fails when `folders` probes with `probe_writable` (which makes the folder):
/// the captures folder exists afterwards.
#[test]
fn writable_and_missing_folders_give_nothing_and_nothing_is_made() {
    let t = TempDir::new("pf-folders");
    let p = made(t.path());
    assert_eq!(folders(&p, &hidden), Vec::<Finding>::new());
    std::fs::remove_dir(&p.captures).expect("captures removed");
    assert_eq!(folders(&p, &hidden), Vec::<Finding>::new());
    assert!(!p.captures.exists(), "the pre-flight made a folder");
    let left: Vec<_> = std::fs::read_dir(&p.root)
        .expect("root")
        .map(|e| e.expect("entry").file_name())
        .filter(|n| n.to_string_lossy().starts_with(".eden-write-probe"))
        .collect();
    assert!(left.is_empty(), "a probe file was left: {left:?}");
}

/// An existing folder that refuses the probe is `4503`, blocking, naming
/// the folder's role; its path only through the caller's redaction.
///
/// Fails when the failure test is `probe_existing(dir) == Some(true)`: no
/// finding.
#[test]
fn a_folder_that_refuses_the_probe_is_4503() {
    let t = TempDir::new("pf-4503");
    let p = made(t.path());
    let Some(_guard) = WriteProtect::new(&p.accounts) else {
        eprintln!("skipped: the write-protect fixture does not hold here");
        return;
    };
    let found = folders(&p, &hidden);
    assert_eq!(codes(&found), vec![4503]);
    assert!(found[0].blocking);
    assert!(
        found[0].message.contains("Account data folder: <P>"),
        "{}",
        found[0].message
    );
}

/// A container folder that holds a container and refuses the probe is
/// `4504`, a state (not blocking); without a container it is `4503`.
///
/// Fails when `holds_container` is ignored: `4503` for the container.
#[test]
fn a_read_only_container_is_4504_a_state() {
    let t = TempDir::new("pf-4504");
    let p = made(t.path());
    std::fs::write(p.container.join(SUPERBLOCK_FILE), b"").expect("superblock");
    {
        let Some(_guard) = WriteProtect::new(&p.container) else {
            eprintln!("skipped: the write-protect fixture does not hold here");
            return;
        };
        let found = folders(&p, &hidden);
        assert_eq!(codes(&found), vec![4504]);
        assert!(!found[0].blocking);
    }
    std::fs::remove_file(p.container.join(SUPERBLOCK_FILE)).expect("superblock removed");
    let Some(_guard) = WriteProtect::new(&p.container) else {
        return;
    };
    let found = folders(&p, &hidden);
    assert_eq!(codes(&found), vec![4503]);
    assert!(found[0].blocking);
}

/// `5107` for a profile root (or container) inside a `.app` bundle, one
/// finding per path; a plain folder gives none.
///
/// Fails when `hostile` checks the container only: no finding for the root.
#[test]
fn a_path_inside_an_app_bundle_is_5107() {
    let t = TempDir::new("pf-5107");
    let mut p = ProfileFacts::defaults(SetupKind::Install, t.path());
    assert_eq!(hostile(&p, &hidden), Vec::<Finding>::new());
    p.root = t.path().join("Eden.app").join("EdenData");
    let found = hostile(&p, &hidden);
    assert_eq!(codes(&found), vec![5107]);
    assert!(found[0].blocking);
}

/// The archive is checked only when the source reads it. Unset, or set to
/// a path with no file, is `5102`.
///
/// Fails when the `needs_game_dat` guard is dropped: the container-only profile
/// gets `5102`.
#[test]
fn a_missing_game_dat_is_5102_only_when_the_source_reads_it() {
    let t = TempDir::new("pf-5102");
    let mut p = ProfileFacts::defaults(SetupKind::Install, t.path());
    p.source = DataSource::Container;
    assert!(game_dat(&p, &hidden).is_none());
    for source in [DataSource::GameDat, DataSource::ContainerThenGameDat] {
        p.source = source;
        p.game_dat = None;
        let f = game_dat(&p, &hidden).expect("unset");
        assert_eq!((f.code, f.blocking), (5102, true));
        p.game_dat = Some(t.path().join("Gw.dat"));
        let f = game_dat(&p, &hidden).expect("no file");
        assert_eq!(f.code, 5102);
        assert!(f.message.ends_with("Eden looked in: <P>"), "{}", f.message);
    }
}

/// A file that is not a game archive is `2501`.
///
/// Fixture: 4 KiB of `0xAB`. Fails when the archive's open error is ignored:
/// `None`.
#[test]
fn a_file_that_is_not_an_archive_is_2501() {
    let t = TempDir::new("pf-2501");
    let dat = t.path().join("Gw.dat");
    std::fs::write(&dat, vec![0xAB; 4096]).expect("fixture");
    let mut p = ProfileFacts::defaults(SetupKind::Install, t.path());
    p.source = DataSource::GameDat;
    p.game_dat = Some(dat);
    let f = game_dat(&p, &hidden).expect("refused");
    assert_eq!((f.code, f.blocking), (2501, true));
}

/// An archive another program holds without read sharing (as retail holds
/// its own) is `4501`, not `2501`.
///
/// Fails when `is_locked` answers `false`: `2501`.
#[cfg(windows)]
#[test]
fn a_game_dat_held_without_sharing_is_4501() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let t = TempDir::new("pf-4501");
    let dat = t.path().join("Gw.dat");
    std::fs::write(&dat, vec![0xAB; 4096]).expect("fixture");
    let _held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&dat)
        .expect("held");
    let mut p = ProfileFacts::defaults(SetupKind::Install, t.path());
    p.source = DataSource::GameDat;
    p.game_dat = Some(dat);
    let f = game_dat(&p, &hidden).expect("locked");
    assert_eq!((f.code, f.blocking), (4501, true));
}

/// No game executable candidate, or one with no file, is `5402`; a file that is
/// not a PE is `5403`; a PE with no `BuildId` is `5401` (a table, not
/// the file).
///
/// Fixtures: 4 KiB of `0xAB`; `PeBuilder::with_code([0xC3])` (a valid
/// PE32 holding one `ret`). Fails when every `from_exe` error is `5403`: the PE
/// fixture gives `5403`.
#[test]
fn game_exe_missing_unreadable_or_tableless() {
    let t = TempDir::new("pf-exe");
    let code = |r: Result<u32, Finding>| r.expect_err("a finding").code;
    let missing = exe(None, &hidden).expect_err("no candidate");
    assert_eq!((missing.code, missing.blocking), (5402, false), "a warning");
    let path = t.path().join("Gw.exe");
    assert_eq!(code(exe(Some(&path), &hidden)), 5402);
    std::fs::write(&path, vec![0xAB; 4096]).expect("garbage");
    assert_eq!(code(exe(Some(&path), &hidden)), 5403);
    let pe = eden_exedata::synthetic::PeBuilder::with_code(vec![0xC3]).build();
    std::fs::write(&path, pe).expect("pe");
    let f = exe(Some(&path), &hidden).expect_err("no BuildId");
    assert_eq!((f.code, f.blocking), (5401, true));
}

/// `5116` for build `N+1` and not for `N`, a warning, and
/// its text names both builds.
///
/// Fails with `>=` for `>`: a finding for `N`.
#[test]
fn a_build_above_the_ceiling_is_5116_naming_both() {
    const N: u32 = 12_345;
    assert!(ceiling(N, N).is_none());
    assert!(ceiling(N - 1, N).is_none());
    let f = ceiling(N + 1, N).expect("above");
    assert_eq!((f.code, f.blocking), (5116, false));
    assert!(
        f.message.contains("12346") && f.message.contains("12345"),
        "{}",
        f.message
    );
}

/// `5117` only under the portable marker and only outside the Eden folder.
///
/// Fails when the `Portable` test is dropped: the install profile warns.
#[test]
fn outside_the_eden_folder_is_5117_only_for_portable() {
    let mut p = ProfileFacts::defaults(SetupKind::Portable, Path::new("eden"));
    p.container_inside_eden_folder = true;
    assert!(outside_eden_folder(&p).is_none());
    p.container_inside_eden_folder = false;
    let f = outside_eden_folder(&p).expect("outside");
    assert_eq!((f.code, f.blocking), (5117, false));
    p.kind = SetupKind::Install;
    assert!(outside_eden_folder(&p).is_none());
}

/// The whole run: `5115` when another Eden holds the profile (a warning);
/// every path-bearing finding (`5107`, `5102`, `5402`) shows its path only
/// as the caller's redaction gives it, so a user name in the path never
/// reaches the text.
///
/// Fails when `5402`'s detail formats `path.display`: the user's folder name
/// appears.
#[test]
fn the_run_carries_5115_and_no_unredacted_path() {
    let t = TempDir::new("pf-run");
    let user = t.path().join("Users").join("alice-pf");
    let mut p = ProfileFacts::defaults(SetupKind::Install, &user.join("Eden.app").join("p"));
    p.source = DataSource::GameDat;
    p.game_dat = Some(user.join("Guild Wars").join("Gw.dat"));
    let exe_path = user.join("Guild Wars").join("Gw.exe");
    let inputs = Inputs {
        profile: &p,
        exe: Some(&exe_path),
        newest_known_build: 12_345,
        profile_in_use: true,
        show: &hidden,
    };
    let found = run(&inputs);
    let mut got = codes(&found);
    got.sort_unstable();
    assert_eq!(got, vec![5102, 5107, 5107, 5115, 5402]);
    assert!(found.iter().any(|f| f.code == 5115 && !f.blocking));
    for f in &found {
        assert!(!f.message.contains("alice-pf"), "{}", f.message);
    }
}
