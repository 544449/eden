//! The profile tables: one test per precedence row, the marker, the
//! refusals, the overrides, and the exe-relative arguments. Every folder is
//! a temp folder; the environment is a closure, never `std::env`.

use super::{
    CONTAINER_DIR, CONTAINER_FLAG, ContainerOrigin, DATA_DIR_VAR, PORTABLE_DIR, PORTABLE_MARKER,
    PROFILE_FLAG, ProfileError, ProfileOrigin, legacy_dir, probe_writable, resolve_profile,
};
use crate::setup::test_dir::TempDir;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The platform's base variable and a value for it.
#[cfg(windows)]
const BASE: (&str, &str) = ("LOCALAPPDATA", r"C:\Users\u\AppData\Local");
#[cfg(target_os = "macos")]
const BASE: (&str, &str) = ("HOME", "/Users/u");
#[cfg(all(unix, not(target_os = "macos")))]
const BASE: (&str, &str) = ("XDG_DATA_HOME", "/home/u/.local/share");

/// The platform default profile root for [`BASE`].
fn platform_root() -> PathBuf {
    #[cfg(windows)]
    return PathBuf::from(r"C:\Users\u\AppData\Local\Eden");
    #[cfg(target_os = "macos")]
    return PathBuf::from("/Users/u/Library/Application Support/Eden");
    #[cfg(all(unix, not(target_os = "macos")))]
    return PathBuf::from("/home/u/.local/share/eden");
}

/// An absolute path that exists nowhere, for flag and variable values.
fn abs(name: &str) -> PathBuf {
    #[cfg(windows)]
    return PathBuf::from(format!(r"D:\elsewhere\{name}"));
    #[cfg(not(windows))]
    return PathBuf::from(format!("/elsewhere/{name}"));
}

fn env(pairs: Vec<(&'static str, String)>) -> impl Fn(&str) -> Option<String> {
    move |name| {
        pairs
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.clone())
    }
}

fn base_only() -> impl Fn(&str) -> Option<String> {
    env(vec![(BASE.0, BASE.1.to_owned())])
}

fn base_and_data_dir(data_dir: &Path) -> impl Fn(&str) -> Option<String> {
    env(vec![
        (BASE.0, BASE.1.to_owned()),
        (DATA_DIR_VAR, data_dir.display().to_string()),
    ])
}

/// An Eden folder (the exe directory) with the portable marker in it.
fn portable_exe_dir(tag: &str) -> TempDir {
    let dir = TempDir::new(tag);
    std::fs::write(dir.path().join(PORTABLE_MARKER), b"").expect("marker");
    dir
}

// --- Profile order ----------------------------------------------------------

/// Row 1: `--profile` wins over the marker and the platform default.
#[test]
fn profile_row1_the_flag_wins_over_the_marker_and_the_default() {
    let exe = portable_exe_dir("p-row1");
    let flag = abs("Profile");
    let profile = resolve_profile(Some(&flag), exe.path(), base_only()).expect("resolves");
    assert_eq!(profile.root(), flag);
    assert_eq!(profile.origin(), ProfileOrigin::Flag);
    assert_eq!(
        profile.portable_folder(),
        Some(exe.path()),
        "still portable"
    );
}

/// Row 2: the marker wins over the platform default.
#[test]
fn profile_row2_the_marker_wins_over_the_default() {
    let exe = portable_exe_dir("p-row2");
    let profile = resolve_profile(None, exe.path(), base_only()).expect("resolves");
    assert_eq!(profile.root(), exe.path().join(PORTABLE_DIR));
    assert_eq!(profile.origin(), ProfileOrigin::PortableMarker);
}

/// Row 3: neither flag nor marker → the platform default.
#[test]
fn profile_row3_no_flag_no_marker_is_the_platform_default() {
    let exe = TempDir::new("p-row3");
    let profile = resolve_profile(None, exe.path(), base_only()).expect("resolves");
    assert_eq!(profile.root(), platform_root());
    assert_eq!(profile.origin(), ProfileOrigin::PlatformDefault);
    assert_eq!(profile.portable_folder(), None);
}

/// Marker present and `EDEN_DATA_DIR` set → the profile is `<exe dir>/EdenData`
/// and the container is `EDEN_DATA_DIR`.
#[test]
fn data_dir_names_the_container_never_the_portable_profile() {
    let exe = portable_exe_dir("p-datadir-marker");
    let data_dir = abs("shared.container");
    let profile =
        resolve_profile(None, exe.path(), base_and_data_dir(&data_dir)).expect("resolves");
    assert_eq!(profile.root(), exe.path().join(PORTABLE_DIR));
    let container = profile
        .container(None, None, base_and_data_dir(&data_dir))
        .expect("resolves");
    assert_eq!(container.path, data_dir);
    assert_eq!(container.origin, ContainerOrigin::DataDirVariable);
}

/// Without the marker too: `EDEN_DATA_DIR` set → still the platform default.
#[test]
fn data_dir_never_names_the_install_profile() {
    let exe = TempDir::new("p-datadir-install");
    let data_dir = abs("shared.container");
    let profile =
        resolve_profile(None, exe.path(), base_and_data_dir(&data_dir)).expect("resolves");
    assert_eq!(profile.root(), platform_root());
}

/// An unset or empty base is an error naming it, never the working
/// directory.
#[test]
fn a_missing_base_is_an_error_naming_it() {
    let exe = TempDir::new("p-nobase");
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let name = BASE.0;
    #[cfg(all(unix, not(target_os = "macos")))]
    let name = "HOME";
    for env in [env(vec![]), env(vec![(BASE.0, String::new())])] {
        let error = resolve_profile(None, exe.path(), env).expect_err("no base");
        assert!(
            matches!(error, ProfileError::Environment { name: n } if n == name),
            "{error:?}"
        );
    }
    let error = legacy_dir(env(vec![])).expect_err("no base");
    assert!(
        matches!(error, ProfileError::Environment { .. }),
        "{error:?}"
    );
}

/// The marker is a FILE named exactly `eden-portable.txt`: a folder of that
/// name, or a near-miss file name, is not a marker.
#[test]
fn only_the_marker_file_selects_portable() {
    let exe = TempDir::new("p-nomarker");
    std::fs::create_dir(exe.path().join(PORTABLE_MARKER)).expect("dir");
    std::fs::write(exe.path().join("eden-portable.txt.bak"), b"").expect("file");
    let profile = resolve_profile(None, exe.path(), base_only()).expect("resolves");
    assert_eq!(profile.root(), platform_root());
    assert_eq!(profile.portable_folder(), None);
}

/// macOS: the Eden folder is the one holding the `.app`, so the
/// marker beside the bundle selects `<that folder>/EdenData`, which is not
/// inside the bundle and so not refused.
#[test]
fn under_a_bundle_the_eden_folder_holds_the_app() {
    let top = portable_exe_dir("p-bundle");
    let exe_dir = top.path().join("Eden.app").join("Contents").join("MacOS");
    let profile = resolve_profile(None, &exe_dir, base_only()).expect("resolves");
    assert_eq!(profile.root(), top.path().join(PORTABLE_DIR));
    assert_eq!(profile.portable_folder(), Some(top.path()));
}

// --- Container order --------------------------------------------------------

/// Row 1: `--container` wins over `EDEN_DATA_DIR`, the settings and the
/// default.
#[test]
fn container_row1_the_flag_wins() {
    let exe = TempDir::new("c-row1");
    let data_dir = abs("env.container");
    let profile = resolve_profile(None, exe.path(), base_only()).expect("resolves");
    let flag = abs("flag.container");
    let stored = abs("stored.container");
    let container = profile
        .container(Some(&flag), Some(&stored), base_and_data_dir(&data_dir))
        .expect("resolves");
    assert_eq!(container.path, flag);
    assert_eq!(container.origin, ContainerOrigin::Flag);
}

/// Row 2: `EDEN_DATA_DIR` wins over the settings.
#[test]
fn container_row2_the_variable_wins_over_the_settings() {
    let exe = TempDir::new("c-row2");
    let data_dir = abs("env.container");
    let profile = resolve_profile(None, exe.path(), base_only()).expect("resolves");
    let stored = abs("stored.container");
    let container = profile
        .container(None, Some(&stored), base_and_data_dir(&data_dir))
        .expect("resolves");
    assert_eq!(container.path, data_dir);
    assert_eq!(container.origin, ContainerOrigin::DataDirVariable);
}

/// Row 2 for a folder whose name is not Unicode. Catches one read as unset:
/// Eden then makes a second container in the default place.
#[test]
fn container_row2_the_variable_need_not_be_unicode() {
    #[cfg(windows)]
    let data_dir = <OsString as std::os::windows::ffi::OsStringExt>::from_wide(&[0x45, 0xD800]);
    #[cfg(unix)]
    let data_dir = <OsString as std::os::unix::ffi::OsStringExt>::from_vec(b"/srv/\xE9".to_vec());
    assert!(data_dir.to_str().is_none(), "not Unicode");
    let exe = TempDir::new("c-row2-bytes");
    let profile = resolve_profile(None, exe.path(), base_only()).expect("resolves");
    let var = |name: &str| (name == DATA_DIR_VAR).then(|| data_dir.clone());
    let container = profile.container(None, None, var).expect("resolves");
    assert_eq!(container.path, PathBuf::from(&data_dir));
    assert_eq!(container.origin, ContainerOrigin::DataDirVariable);
}

/// Row 3: `[paths] container` wins over the default; a relative one is
/// under the profile root (the `"../eden.container"`), never the working
/// directory. An empty `EDEN_DATA_DIR` counts as unset.
#[test]
fn container_row3_the_settings_win_over_the_default() {
    let exe = portable_exe_dir("c-row3");
    let profile =
        resolve_profile(Some(Path::new("EdenData/A")), exe.path(), base_only()).expect("resolves");
    let stored = PathBuf::from("..").join(CONTAINER_DIR);
    let empty_var = env(vec![(DATA_DIR_VAR, String::new())]);
    let container = profile
        .container(None, Some(&stored), empty_var)
        .expect("resolves");
    let expected = exe
        .path()
        .join(PORTABLE_DIR)
        .join("A")
        .join("..")
        .join(CONTAINER_DIR);
    assert_eq!(container.path, expected);
    assert_eq!(container.origin, ContainerOrigin::Settings);
}

/// Row 4: nothing set → `<profile>/eden.container`.
#[test]
fn container_row4_the_default_is_under_the_profile() {
    let exe = TempDir::new("c-row4");
    let profile = resolve_profile(None, exe.path(), base_only()).expect("resolves");
    let container = profile
        .container(None, None, base_only())
        .expect("resolves");
    assert_eq!(container.path, platform_root().join(CONTAINER_DIR));
    assert_eq!(container.origin, ContainerOrigin::ProfileDefault);
}

// --- relative arguments -----------------------------------------------------

/// Under the marker a relative `--profile`/`--container` is the exe
/// directory's, not the working directory's: the exe directory is a temp
/// folder, which the test's working directory (the crate) is not.
#[test]
fn relative_arguments_under_the_marker_are_exe_relative() {
    let exe = portable_exe_dir("rel-marker");
    let cwd = std::env::current_dir().expect("cwd");
    assert_ne!(cwd, exe.path(), "the fixture needs the cwd elsewhere");
    let rel = PathBuf::from(PORTABLE_DIR).join("A");
    let profile = resolve_profile(Some(&rel), exe.path(), base_only()).expect("resolves");
    assert_eq!(profile.root(), exe.path().join(&rel));
    assert_ne!(profile.root(), cwd.join(&rel));
    let rel_container = PathBuf::from(PORTABLE_DIR).join(CONTAINER_DIR);
    let container = profile
        .container(Some(&rel_container), None, base_only())
        .expect("resolves");
    assert_eq!(container.path, exe.path().join(&rel_container));
}

/// Without the marker a relative argument is an error (exit 2).
#[test]
fn relative_arguments_without_the_marker_are_refused() {
    let exe = TempDir::new("rel-nomarker");
    let rel = Path::new("EdenData/A");
    let error = resolve_profile(Some(rel), exe.path(), base_only()).expect_err("relative");
    assert!(
        matches!(&error, ProfileError::RelativeArgument { flag, .. } if *flag == PROFILE_FLAG),
        "{error:?}"
    );
    let profile = resolve_profile(None, exe.path(), base_only()).expect("resolves");
    let error = profile
        .container(Some(rel), None, base_only())
        .expect_err("relative");
    assert!(
        matches!(&error, ProfileError::RelativeArgument { flag, .. } if *flag == CONTAINER_FLAG),
        "{error:?}"
    );
    let error = resolve_profile(Some(Path::new("")), exe.path(), base_only()).expect_err("empty");
    assert!(
        matches!(error, ProfileError::EmptyArgument { .. }),
        "{error:?}"
    );
}

/// Windows: `C:foo` and `\foo` are some drive's working directory, so they
/// are refused even under the marker, and in the settings file.
#[cfg(windows)]
#[test]
fn drive_relative_paths_are_refused_even_under_the_marker() {
    let exe = portable_exe_dir("rel-drive");
    for given in [r"C:EdenData\A", r"\EdenData\A"] {
        let error =
            resolve_profile(Some(Path::new(given)), exe.path(), base_only()).expect_err(given);
        assert!(
            matches!(error, ProfileError::DriveRelativeArgument { .. }),
            "{given}: {error:?}"
        );
    }
    let profile = resolve_profile(None, exe.path(), base_only()).expect("resolves");
    let error = profile
        .container(None, Some(Path::new(r"C:eden.container")), base_only())
        .expect_err("drive-relative setting");
    assert!(
        matches!(error, ProfileError::DriveRelativeArgument { .. }),
        "{error:?}"
    );
}

// --- Refusals ---------------------------------------------------------------

/// `EDEN-5107` on every route: the flag, the variable, the settings, and a
/// portable root under a translocated bundle.
#[test]
fn translocated_or_bundled_paths_are_5107_on_every_route() {
    let exe = TempDir::new("refuse");
    let translocated = abs("AppTranslocation").join("X").join("d");
    let bundled = abs("Eden.app").join("Contents");
    let error = resolve_profile(Some(&translocated), exe.path(), base_only()).expect_err("flag");
    assert_eq!(error.code(), Some(5107), "{error:?}");
    let profile = resolve_profile(None, exe.path(), base_only()).expect("resolves");
    for (flag, stored, var) in [
        (Some(bundled.as_path()), None, base_only()),
        (None, Some(bundled.as_path()), base_only()),
    ] {
        let error = profile.container(flag, stored, var).expect_err("refused");
        assert_eq!(error.code(), Some(5107), "{error:?}");
    }
    let error = profile
        .container(None, None, base_and_data_dir(&translocated))
        .expect_err("variable");
    assert_eq!(error.code(), Some(5107), "{error:?}");

    let top = TempDir::new("refuse-marker");
    let folder = top.path().join("AppTranslocation").join("X").join("d");
    std::fs::create_dir_all(&folder).expect("dirs");
    std::fs::write(folder.join(PORTABLE_MARKER), b"").expect("marker");
    let exe_dir = folder.join("Eden.app").join("Contents").join("MacOS");
    let error = resolve_profile(None, &exe_dir, base_only()).expect_err("translocated");
    assert_eq!(error.code(), Some(5107), "{error:?}");
}

/// `EDEN-4503`'s probe passes a writable folder, makes a missing one, and
/// leaves nothing behind.
#[test]
fn the_probe_accepts_a_writable_folder_and_leaves_it_empty() {
    let dir = TempDir::new("probe-ok");
    probe_writable(dir.path()).expect("writable");
    let missing = dir.path().join("new").join("profile");
    probe_writable(&missing).expect("made");
    assert!(missing.is_dir());
    assert_eq!(std::fs::read_dir(&missing).expect("read").count(), 0);
    assert_eq!(
        std::fs::read_dir(dir.path()).expect("read").count(),
        1,
        "only `new`"
    );
}

/// A folder that cannot be made (its parent is a file) is `EDEN-4503`.
#[test]
fn a_folder_that_cannot_be_written_is_4503() {
    let dir = TempDir::new("probe-fail");
    let file = dir.path().join("a-file");
    std::fs::write(&file, b"x").expect("file");
    let error = probe_writable(&file.join("profile")).expect_err("not writable");
    assert_eq!(error.code(), Some(4503), "{error:?}");
}

/// Windows ignores the read-only attribute on a folder, so the probe passes
/// it; reading the permission bit instead would refuse a writable folder.
#[cfg(windows)]
#[test]
fn the_probe_writes_rather_than_reading_permissions() {
    let dir = TempDir::new("probe-attr");
    let target = dir.path().join("attr");
    std::fs::create_dir(&target).expect("dir");
    let mut permissions = std::fs::metadata(&target).expect("meta").permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&target, permissions.clone()).expect("set");
    let result = probe_writable(&target);
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&target, permissions).expect("unset");
    result.expect("the attribute does not stop writes");
}

// --- Files ------------------------------------------------------------------
