//! Where the container lives.
//!
//! Eden-original; no reference-project provenance.
//!
//! > **The container's location is never derived from the executable's path,
//! > on any platform.**
//!
//! One sentence, and it kills App Translocation outright: a data directory
//! computed relative to `current_exe()` moves every launch, so the second
//! launch finds no container and re-ingests 4.2 GB while the first copy
//! becomes unreachable. It also removes writes-beside-the-binary, which fail
//! as read-only and have no Darwin route to the diagnostics
//! `ReadOnlyLocation`. **Nothing in this module reads `std::env::current_exe`,
//! and nothing reads the working directory** — asserted by a test over this
//! file's own source, so a later convenience cannot reintroduce it quietly.
//!
//! Resolution order:
//!
//! 1. An explicit path from the caller — `eden-cli --container <path>`, or the
//!    path an embedder passes. User intent wins over everything below.
//! 2. The process's container, when [`set_process_container`] was given a
//!    non-empty path: `eden-cli`'s `main` hands it the container
//!    order's answer (`--container`, `EDEN_DATA_DIR`, `[paths] container`,
//!    `<profile>/eden.container`), because every container open passes
//!    `None`. It replaces an `EDEN_DATA_DIR` export through `set_var`, which
//!    is `unsafe` and unsound once threads run.
//! 3. `EDEN_DATA_DIR`, if set and non-empty.
//! 4. The platform default:
//!
//! | Platform | Default |
//! |---|---|
//! | Windows | `%LOCALAPPDATA%\Eden\` — **not** `%APPDATA%`, which roams |
//! | Linux | `$XDG_DATA_HOME/eden/`, else `$HOME/.local/share/eden/` |
//! | macOS | `$HOME/Library/Application Support/Eden/` |
//!
//! **If step 4's environment variable is absent, that is an
//! [`ContainerError::Environment`] naming the variable. Never a guessed path
//! and never the working directory** — a container silently created in `.` is
//! how a user ends up with two.
//!
//! **Refusal and warning are not the same thing.** A path with an
//! `AppTranslocation` component, or inside a `.app` bundle, is **refused at
//! open and at create on every route including the explicit flag** — it is
//! never what anyone intended and the failure is silent data loss. A path
//! under `~/Documents` or `~/Desktop` produces a `warn!` naming the iCloud
//! eviction hazard and is *not* refused: Eden cannot cheaply tell whether sync
//! is on, and refusing a path the user typed is worse than warning about one.
//!
//! **No `dirs` or `directories` dependency**: this is three reads of
//! `std::env` and one `PathBuf` join: a dependency would not earn its place.
//!
//! # Why the environment is a parameter
//!
//! [`resolve_with`] takes the lookup as a closure and [`resolve`] supplies
//! `std::env`. `std::env::set_var` is `unsafe` in the 2024 edition and is
//! process-global besides, so testing the order through it would trade this
//! crate's *"zero `unsafe`"* property for a flaky test. The seam costs
//! one closure and makes every branch reachable. For the same reason
//! [`resolve_with`] does not read the process's container: it is a function
//! of its arguments alone, and the tests reach step 2 through a private seam
//! that takes it as one.
//!
//! # The process's container is set once
//!
//! [`set_process_container`] is backed by a `OnceLock`. **The first non-empty
//! path stands.** A later call with the same path is a no-op; one with a
//! different path is ignored, logged at `warn`, and returned as an `Err`
//! naming the path that stands, so a caller that runs before the tracing
//! subscriber can report it. It never panics. An empty path counts as unset,
//! as an empty `EDEN_DATA_DIR` does, and is not stored: a later non-empty
//! call still sets it.

use crate::error::ContainerError;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The environment variable that overrides the platform default.
pub const DATA_DIR_VAR: &str = "EDEN_DATA_DIR";

/// The container directory's name under the platform data directory.
pub const CONTAINER_DIR_NAME: &str = "eden.container";

/// The process's container ([`set_process_container`]): step 2.
static PROCESS_CONTAINER: OnceLock<PathBuf> = OnceLock::new();

/// Hands every later [`resolve`] in this process its container: step 2,
/// ahead of `EDEN_DATA_DIR`. Safe to call from any thread at any time.
///
/// An empty `path` counts as unset and is not stored. The first non-empty
/// path stands (module docs, "set once").
///
/// # Errors
///
/// The path that stands, when it differs from `path`; `path` is ignored. The
/// caller reports it.
pub fn set_process_container(path: &Path) -> Result<(), &'static Path> {
    set_in(&PROCESS_CONTAINER, path)
}

/// [`set_process_container`] over a given cell (the tests' seam).
fn set_in<'a>(cell: &'a OnceLock<PathBuf>, path: &Path) -> Result<(), &'a Path> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    let stands = cell.get_or_init(|| path.to_path_buf());
    if stands.as_path() == path {
        return Ok(());
    }
    // The paths are user-profile paths; DEBUG only.
    tracing::debug!(
        stands = %stands.display(),
        ignored = %path.display(),
        "process container: a second, different path"
    );
    // Not warned here: the caller that gets this `Err` reports it.
    Err(stands.as_path())
}

/// Resolves where the container is, reading the process's
/// container ([`set_process_container`]) and the real environment.
///
/// `explicit` is step 1. Passing `None` starts at step 2.
///
/// # Errors
///
/// - [`ContainerError::RefusedLocation`] for a translocated path or one inside
///   a `.app` bundle, on **every** route including `explicit`.
/// - [`ContainerError::Environment`] if the platform default's variable is
///   unset or empty.
pub fn resolve(explicit: Option<&Path>) -> Result<PathBuf, ContainerError> {
    resolve_in(
        explicit,
        PROCESS_CONTAINER.get().map(PathBuf::as_path),
        |name| std::env::var_os(name),
    )
}

/// [`resolve`], with the environment supplied by the caller, and **without**
/// the process's container (step 2 is skipped): the answer depends on the
/// arguments alone.
///
/// `env` returns `None` for a variable that is unset. A value need not be
/// Unicode: a path is not. An **empty** value is
/// treated as unset here, and the distinction is real: an empty
/// `EDEN_DATA_DIR` from a shell script that forgot to expand something would
/// otherwise resolve to the working directory, which is the single outcome the
/// rules exist to prevent.
///
/// # Errors
///
/// As [`resolve`].
pub fn resolve_with<V: Into<OsString>>(
    explicit: Option<&Path>,
    env: impl Fn(&str) -> Option<V>,
) -> Result<PathBuf, ContainerError> {
    resolve_in(explicit, None, env)
}

/// The whole order over its inputs: `process` is step 2 (an empty path
/// counts as unset, as an empty `EDEN_DATA_DIR` does).
fn resolve_in<V: Into<OsString>>(
    explicit: Option<&Path>,
    process: Option<&Path>,
    env: impl Fn(&str) -> Option<V>,
) -> Result<PathBuf, ContainerError> {
    let process = process.filter(|p| !p.as_os_str().is_empty());
    let path = if let Some(p) = explicit {
        p.to_path_buf()
    } else if let Some(p) = process {
        p.to_path_buf()
    } else {
        let lookup = |name: &str| {
            let value: Option<OsString> = env(name).map(Into::into);
            value.filter(|v| !v.is_empty())
        };
        match lookup(DATA_DIR_VAR) {
            Some(dir) => PathBuf::from(dir),
            None => platform_default(&lookup)?,
        }
    };
    refuse_if_hostile(&path)?;
    warn_if_synced(&path);
    Ok(path)
}

#[cfg(windows)]
fn platform_default(env: &impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, ContainerError> {
    // %LOCALAPPDATA%, deliberately not %APPDATA%: the latter roams, and
    // roaming a 4.2 GB asset container to a domain profile server is not a
    // failure anyone would attribute to Eden.
    let base = env("LOCALAPPDATA").ok_or(ContainerError::Environment {
        name: "LOCALAPPDATA",
        reason: "the working directory is never a container location",
    })?;
    Ok(PathBuf::from(base).join("Eden").join(CONTAINER_DIR_NAME))
}

#[cfg(target_os = "macos")]
fn platform_default(env: &impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, ContainerError> {
    // Outside the bundle, outside iCloud Desktop & Documents sync, outside
    // TCC's protected set, and unaffected by translocation -- the only common
    // location where none of the four mechanisms applies.
    let home = env("HOME").ok_or(ContainerError::Environment {
        name: "HOME",
        reason: "the working directory is never a container location",
    })?;
    Ok(PathBuf::from(home)
        .join("Library")
        .join("Application Support")
        .join("Eden")
        .join(CONTAINER_DIR_NAME))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_default(env: &impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, ContainerError> {
    if let Some(xdg) = env("XDG_DATA_HOME") {
        return Ok(PathBuf::from(xdg).join("eden").join(CONTAINER_DIR_NAME));
    }
    let home = env("HOME").ok_or(ContainerError::Environment {
        name: "HOME",
        reason: "XDG_DATA_HOME is also unset, and the working directory is never a \
                 container location",
    })?;
    Ok(PathBuf::from(home)
        .join(".local")
        .join("share")
        .join("eden")
        .join(CONTAINER_DIR_NAME))
}

/// Paths that are refused on every route, including an explicit flag.
///
/// Both are macOS mechanisms, and both are checked on **every** platform: a
/// Wine prefix, a copied home directory or a test fixture can carry either
/// component anywhere, and a check that only runs where the hazard was
/// discovered is a check that fails on the machine that finds it next.
///
/// # Errors
///
/// [`ContainerError::RefusedLocation`], naming which mechanism applies.
pub fn refuse_if_hostile(path: &Path) -> Result<(), ContainerError> {
    for component in path.components() {
        let os = component.as_os_str();
        if os == OsStr::new("AppTranslocation") {
            return Err(ContainerError::RefusedLocation {
                path: path.to_path_buf(),
                reason: "an App Translocation path is randomised per launch, so the container \
                         would be re-ingested every time and the previous copy orphaned",
            });
        }
        if component_ends_with_ascii(os, ".app") {
            return Err(ContainerError::RefusedLocation {
                path: path.to_path_buf(),
                reason: "a path inside a .app bundle is read-only in the general case and is \
                         discarded when the bundle is replaced",
            });
        }
    }
    Ok(())
}

/// Paths that get a warning and are **not** refused.
fn warn_if_synced(path: &Path) {
    const SYNCED: [&str; 5] = [
        "Documents",
        "Desktop",
        "OneDrive",
        "Dropbox",
        "iCloud Drive",
    ];
    for component in path.components() {
        let os = component.as_os_str();
        for name in SYNCED {
            // ASCII-case-insensitive,: this is a path-string match
            // against known directory names, and NTFS folds case while ext4
            // does not.
            if os.to_str().is_some_and(|s| s.eq_ignore_ascii_case(name)) {
                // The full path is a user-profile path and does
                // not survive above DEBUG. Nothing is lost by dropping it
                // here -- `directory` is already the discriminator, it is a
                // `&'static str` from the fixed list above, and *which sync
                // client* is the whole actionable content of this warning.
                tracing::debug!(
                    path = %path.display(),
                    directory = name,
                    "container location: the synced path"
                );
                tracing::warn!(
                    directory = name,
                    "container location is inside a directory a sync client may evict or \
                     rewrite; checksums detect a rewrite, but a dataless file is not \
                     corruption and cannot be detected by one"
                );
                return;
            }
        }
    }
}

/// Whether a path component ends with `suffix`, ASCII-case-insensitively.
///
/// Compared as bytes: the cut `suffix.len()` bytes from the end may fall
/// inside a multi-byte character of a non-ASCII component.
fn component_ends_with_ascii(component: &OsStr, suffix: &str) -> bool {
    component.to_str().is_some_and(|s| {
        let bytes = s.as_bytes();
        bytes.len() >= suffix.len() && {
            let (_, tail) = bytes.split_at(bytes.len().saturating_sub(suffix.len()));
            tail.eq_ignore_ascii_case(suffix.as_bytes())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{
        CONTAINER_DIR_NAME, DATA_DIR_VAR, component_ends_with_ascii, refuse_if_hostile, resolve_in,
        resolve_with, set_in,
    };
    use crate::error::ContainerError;
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    /// An environment with nothing set at all.
    fn empty(_: &str) -> Option<String> {
        None
    }

    /// `EDEN_DATA_DIR` and the platform bases all set.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "an env lookup, `Fn(&str) -> Option<String>`"
    )]
    fn data_dir_and_bases(name: &str) -> Option<String> {
        Some(match name {
            DATA_DIR_VAR => "/srv/from-env".to_owned(),
            "LOCALAPPDATA" => r"C:\Users\u\AppData\Local".to_owned(),
            _ => "/home/u".to_owned(),
        })
    }

    /// Only the platform bases set.
    fn bases_only(name: &str) -> Option<String> {
        (name != DATA_DIR_VAR)
            .then(|| data_dir_and_bases(name))
            .flatten()
    }

    /// Step 2 beats `EDEN_DATA_DIR` and the default; without it the variable
    /// answers, then the default.
    ///
    /// Fails when `resolve_in` checks `EDEN_DATA_DIR` before the process's
    /// container (the first assertion).
    #[test]
    fn the_process_container_beats_eden_data_dir_and_the_default() {
        let process = PathBuf::from("/srv/from-process");
        assert_eq!(
            resolve_in(None, Some(&process), data_dir_and_bases).expect("resolve"),
            process,
            "step 2 over step 3"
        );
        assert_eq!(
            resolve_in(None, Some(&process), bases_only).expect("resolve"),
            process,
            "step 2 over step 4"
        );
        assert_eq!(
            resolve_in(None, None, data_dir_and_bases).expect("resolve"),
            PathBuf::from("/srv/from-env"),
            "no process container: EDEN_DATA_DIR"
        );
        let default = resolve_in(None, None, bases_only).expect("resolve");
        assert!(
            default.ends_with(CONTAINER_DIR_NAME),
            "{}",
            default.display()
        );
    }

    /// Step 1 still beats the process's container.
    ///
    /// Fails when the process's container is checked before `explicit`.
    #[test]
    fn an_explicit_path_beats_the_process_container() {
        let explicit = PathBuf::from("/srv/explicit");
        assert_eq!(
            resolve_in(
                Some(&explicit),
                Some(Path::new("/srv/from-process")),
                data_dir_and_bases
            )
            .expect("resolve"),
            explicit
        );
    }

    /// An empty process container counts as unset, as an empty
    /// `EDEN_DATA_DIR` does: never the working directory.
    ///
    /// Fails without the emptiness filter in `resolve_in`: it resolves to "".
    #[test]
    fn an_empty_process_container_is_treated_as_unset() {
        assert_eq!(
            resolve_in(None, Some(Path::new("")), data_dir_and_bases).expect("resolve"),
            PathBuf::from("/srv/from-env")
        );
    }

    /// The setter: an empty path is not stored; the first non-empty path
    /// stands; the same path again is fine; a different one is ignored and
    /// returned as the path that stands, without a panic.
    ///
    /// Fails when the empty path is stored (the later set is refused), or a
    /// different path replaces the first (or returns `Ok`).
    #[test]
    fn the_process_container_is_set_once_and_a_second_path_is_refused() {
        let cell = OnceLock::new();
        assert_eq!(set_in(&cell, Path::new("")), Ok(()));
        assert_eq!(cell.get(), None, "an empty path is not stored");

        let first = PathBuf::from("/srv/first");
        assert_eq!(set_in(&cell, &first), Ok(()));
        assert_eq!(set_in(&cell, &first), Ok(()), "the same path again");
        assert_eq!(
            set_in(&cell, Path::new("/srv/second")),
            Err(first.as_path()),
            "a different path is refused, naming the one that stands"
        );
        assert_eq!(
            set_in(&cell, Path::new("")),
            Ok(()),
            "empty: unset, ignored"
        );
        assert_eq!(cell.get(), Some(&first), "the first path stands");
    }

    #[test]
    fn eden_data_dir_beats_the_platform_default_and_is_used_verbatim() {
        let env = |name: &str| {
            if name == DATA_DIR_VAR {
                Some("/srv/from-env".to_owned())
            } else {
                Some("/home/u".to_owned())
            }
        };
        assert_eq!(
            resolve_with(None, env).expect("resolve"),
            PathBuf::from("/srv/from-env"),
            "no container-name suffix is appended to an operator's own path"
        );
    }

    /// A data directory whose name is not Unicode is used as it is. Catches one
    /// read as unset: the user's container is ignored and a second one made in
    /// the default place.
    #[test]
    fn an_eden_data_dir_that_is_not_unicode_is_used() {
        #[cfg(windows)]
        let dir = <OsString as std::os::windows::ffi::OsStringExt>::from_wide(&[0x45, 0xD800]);
        #[cfg(unix)]
        let dir = <OsString as std::os::unix::ffi::OsStringExt>::from_vec(b"/srv/\xE9".to_vec());
        assert!(dir.to_str().is_none(), "not Unicode");
        let env = |name: &str| (name == DATA_DIR_VAR).then(|| dir.clone());
        let resolved = resolve_with(None, env).expect("resolve");
        assert_eq!(resolved.as_os_str(), dir);
    }

    #[test]
    fn an_empty_eden_data_dir_is_treated_as_unset() {
        // The failure this prevents: a shell script exporting an unexpanded
        // variable, so `EDEN_DATA_DIR=""` resolves to the working directory
        // and the user quietly acquires a second container.
        let env = |name: &str| {
            Some(match name {
                DATA_DIR_VAR => String::new(),
                "LOCALAPPDATA" => r"C:\Users\u\AppData\Local".to_owned(),
                _ => "/home/u".to_owned(),
            })
        };
        let resolved = resolve_with(None, env).expect("falls through to the platform default");
        assert!(resolved.is_absolute());
        assert!(resolved.ends_with(CONTAINER_DIR_NAME));
        assert_ne!(resolved, PathBuf::from("."));
    }

    #[test]
    fn a_missing_platform_variable_is_an_error_naming_it_not_a_guess() {
        let err = resolve_with(None, empty).unwrap_err();
        match err {
            ContainerError::Environment { name, .. } => {
                assert!(
                    matches!(name, "LOCALAPPDATA" | "HOME"),
                    "unexpected variable {name}"
                );
            }
            other => panic!("expected an Environment error, got {other}"),
        }
    }

    #[test]
    fn the_platform_default_is_under_the_documented_directory() {
        // Only the two platform-default variables are set: the override and
        // XDG are absent, so every platform lands on its documented fallback.
        let env = |name: &str| match name {
            "LOCALAPPDATA" => Some(r"C:\Users\u\AppData\Local".to_owned()),
            "HOME" => Some("/home/u".to_owned()),
            _ => None,
        };
        let p = resolve_with(None, env).expect("resolve");
        let text = p.to_string_lossy().replace('\\', "/");
        if cfg!(windows) {
            assert!(text.contains("AppData/Local"), "{text}");
            assert!(!text.contains("Roaming"), "%APPDATA% roams; {text}");
        } else if cfg!(target_os = "macos") {
            assert!(text.contains("Library/Application Support/Eden"), "{text}");
        } else {
            assert!(text.contains(".local/share/eden"), "{text}");
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn xdg_data_home_beats_the_home_fallback() {
        let env = |name: &str| match name {
            "XDG_DATA_HOME" => Some("/xdg".to_owned()),
            "HOME" => Some("/home/u".to_owned()),
            _ => None,
        };
        let p = resolve_with(None, env).expect("resolve");
        assert!(p.starts_with("/xdg"), "{}", p.display());
    }

    #[test]
    fn a_translocated_path_is_refused_even_when_explicit() {
        // Refused on every route including the explicit flag. This is the one
        // case where user intent does *not* win, because it is never what
        // anyone intended and the failure is silent data loss.
        let p = Path::new("/private/var/folders/xy/AppTranslocation/ABC/d/Eden.app");
        assert!(matches!(
            resolve_with(Some(p), empty),
            Err(ContainerError::RefusedLocation { .. })
        ));
    }

    #[test]
    fn a_path_inside_an_app_bundle_is_refused_case_insensitively() {
        assert!(
            refuse_if_hostile(Path::new(
                "/Applications/Eden.app/Contents/Resources/eden.container"
            ))
            .is_err()
        );
        // The volume decides case, so the check must not.
        assert!(refuse_if_hostile(Path::new("/Applications/Eden.APP/Contents/x")).is_err());
    }

    #[test]
    fn a_non_ascii_component_is_compared_without_panicking() {
        use std::ffi::OsStr;
        assert!(!component_ends_with_ascii(OsStr::new("田中"), ".dat"));
        assert!(component_ends_with_ascii(
            OsStr::new("ユーザー.dat"),
            ".dat"
        ));
        assert!(component_ends_with_ascii(OsStr::new("a.DAT"), ".dat"));
        assert!(refuse_if_hostile(Path::new("C:/Users/田中太郎/AppData/Local/Eden")).is_ok());
    }

    #[test]
    fn an_ordinary_path_is_not_refused() {
        assert!(refuse_if_hostile(Path::new("/home/u/.local/share/eden/eden.container")).is_ok());
        // A component merely *containing* ".app" is not a bundle.
        assert!(refuse_if_hostile(Path::new("/opt/myapplication/eden")).is_ok());
        assert!(refuse_if_hostile(Path::new("/opt/app.data/eden")).is_ok());
    }

    #[test]
    fn a_synced_directory_warns_and_is_not_refused() {
        let p = PathBuf::from("/home/u/Documents/eden.container");
        assert_eq!(
            resolve_with(Some(&p), empty).expect("warned, not refused"),
            p,
            "refusing a path the user typed is worse than warning about one"
        );
    }

    #[test]
    fn nothing_here_consults_the_executable_or_the_working_directory() {
        // The rule is structural: this module's own source contains no
        // `current_exe` and no `current_dir`. Asserting it here is what keeps
        // a later convenience from reintroducing App Translocation.
        //
        // Only the non-test half is scanned, and the needles are assembled
        // rather than written out, because this assertion otherwise matches
        // itself -- a self-referential check that always fails, which is a
        // green-metric failure wearing the opposite colour.
        let src = include_str!("location.rs");
        let (code, _) = src.split_once("#[cfg(test)]").unwrap_or((src, ""));
        let code = code
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !code.contains(&["current", "_exe"].concat()),
            "the container location is never derived from the executable's path"
        );
        assert!(
            !code.contains(&["current", "_dir"].concat()),
            "the container location is never the working directory"
        );
    }
}
