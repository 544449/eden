//! Where Eden's profile (settings folder) and container (game-data folder)
//! are.
//!
//! # Two orders, not one
//!
//! - **Profile root:** (1) `--profile`; (2) the portable marker
//!   [`PORTABLE_MARKER`] beside the executable → `<Eden folder>/EdenData`;
//!   (3) the platform default. Nothing else:
//!   **`EDEN_DATA_DIR` never names a profile**, because it names the
//!   container directory itself.
//! - **Container:** (1) `--container`; (2) `EDEN_DATA_DIR`, verbatim;
//!   (3) `[paths] container` in the profile's `eden.toml`; (4)
//!   `<profile>/eden.container`. The answer reaches every container open
//!   through [`set_process_container`] (`eden_container::location`'s step 2,
//!   re-exported by `eden-store`, since this crate cannot name
//!   `eden-container`).
//!
//! # Paths from the command line
//!
//! An absolute `--profile`/`--container` is used as given. A relative one is
//! accepted **only under the portable marker**, and then against the Eden
//! folder (the executable's directory), **never the working directory**;
//! without the marker it is [`ProfileError::RelativeArgument`] (the command line
//! maps it to exit 2). On Windows a path that has a drive or a root but is not
//! absolute (`C:foo`, `\foo`) is the working directory of some drive in
//! disguise, and is refused in both modes.
//!
//! # The Eden folder
//!
//! The executable's directory, except under a `.app` bundle, where it is the
//! folder holding the outermost `.app`. Applied on
//! every platform, as `eden_container::location` applies its `.app` refusal
//! on every platform.
//!
//! # Refusals
//!
//! - `EDEN-5107`: a path with an `AppTranslocation` component, or inside a
//!   `.app` bundle, on **every** route ([`ProfileError::RefusedLocation`]).
//!   This mirrors `eden_container::location::refuse_if_hostile`, which this
//!   crate cannot name (no `eden-container` edge); the two must
//!   change together.
//! - `EDEN-4503`: a folder that refuses a create+delete probe file
//!   ([`probe_writable`]), never a permission read: Windows ignores the
//!   read-only attribute on a folder, so reading it would refuse folders that
//!   are writable.
//!
//! # Inputs
//!
//! The environment and the executable's directory are parameters; nothing
//! here reads `std::env` or `current_exe`. The only file-system reads are the
//! marker's existence, a container's superblock's existence
//! ([`holds_container`]) and the probe.

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

/// Hands the container order's answer to every container open in this
/// process, once (`eden_container::location::set_process_container`).
pub use eden_store::set_process_container;
/// The container's executable and the container's place,
/// for `eden-cli`'s game executable resolver.
pub use eden_store::{
    AssetSource, PROVISIONING_RECORD_ID, ProvisioningRecord, container_location, legacy_executable,
    stored_executable,
};

/// The game data every reader opens: Eden's container
/// (`root`, else the resolved one) first and `game_dat` behind it, either
/// alone (`eden_store::bootstrap_container_then_legacy`, as the pregame
/// reads).
///
/// # Errors
///
/// The chain's open error: no container and no `game_dat`, or neither opens.
pub fn game_source(
    root: Option<&Path>,
    game_dat: Option<&Path>,
) -> Result<std::sync::Arc<dyn AssetSource>, eden_store::StoreError> {
    eden_store::bootstrap_container_then_legacy(root, game_dat)
        .map(|p| std::sync::Arc::clone(p.source()))
}

/// The portable marker's file name, beside the executable.
pub const PORTABLE_MARKER: &str = "eden-portable.txt";
/// The portable profile root's folder name, inside the Eden folder.
pub const PORTABLE_DIR: &str = "EdenData";
/// The container's folder name, the default under the profile.
pub const CONTAINER_DIR: &str = "eden.container";
/// The variable that names the container directory itself.
pub const DATA_DIR_VAR: &str = "EDEN_DATA_DIR";
/// The command-line flag for the profile root.
pub const PROFILE_FLAG: &str = "--profile";
/// The command-line flag for the container.
pub const CONTAINER_FLAG: &str = "--container";
/// The settings key for the container, as named in errors.
const SETTINGS_CONTAINER_KEY: &str = "[paths] container";
/// The settings key for the archive, as named in errors.
const SETTINGS_GAME_DAT_KEY: &str = "[paths] gw_dat";

/// The folder's name under the Windows and macOS bases.
#[cfg(any(windows, target_os = "macos"))]
const DIR_NAME: &str = "Eden";
/// The folder's name under the XDG data base (lower case, as XDG names are).
#[cfg(all(unix, not(target_os = "macos")))]
const DIR_NAME: &str = "eden";

/// The file every Eden container holds (`eden_container`'s
/// `SUPERBLOCK_FILE`, mirrored as `refuse_if_hostile` is: this crate has no
/// `eden-container` edge; the two change together).
pub const SUPERBLOCK_FILE: &str = "SUPERBLOCK";

/// Whether `dir` holds an Eden container (its superblock file is there).
/// Existence only; nothing is opened (the data-source screen's "Eden's container" offer).
pub fn holds_container(dir: &Path) -> bool {
    dir.join(SUPERBLOCK_FILE).is_file()
}

/// The probe file's name prefix (`EDEN-4503`'s create+delete check).
const PROBE_PREFIX: &str = ".eden-write-probe-";

/// Why a profile or container path was not resolved or not usable.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    /// The platform default's base variable is unset or empty.
    #[error("{name} is not set; Eden's files are never kept in the working directory")]
    Environment {
        /// The variable.
        name: &'static str,
    },
    /// A relative `--profile`/`--container` without the portable marker.
    #[error("{flag} {}: a relative path needs the portable marker beside Eden", path.display())]
    RelativeArgument {
        /// The flag.
        flag: &'static str,
        /// The path as given.
        path: PathBuf,
    },
    /// A path with a drive or root but not absolute (`C:foo`, `\foo`): the
    /// working directory of some drive.
    #[error("{flag} {}: give a full path, with its drive", path.display())]
    DriveRelativeArgument {
        /// The flag, or `[paths] container`.
        flag: &'static str,
        /// The path as given.
        path: PathBuf,
    },
    /// An empty `--profile`/`--container` value.
    #[error("{flag}: the path is empty")]
    EmptyArgument {
        /// The flag.
        flag: &'static str,
    },
    /// `EDEN-5107`: translocated, or inside a `.app` bundle.
    #[error("{}: {reason}", path.display())]
    RefusedLocation {
        /// The path.
        path: PathBuf,
        /// Which mechanism applies.
        reason: &'static str,
    },
    /// `EDEN-4503`: the folder refused the create+delete probe.
    #[error("Eden cannot write to {}: {source}", path.display())]
    NotWritable {
        /// The folder.
        path: PathBuf,
        /// The failing operation's error.
        source: std::io::Error,
    },
}

impl ProfileError {
    /// The `EDEN-` code of this failure, when it has one.
    pub fn code(&self) -> Option<u16> {
        match self {
            Self::RefusedLocation { .. } => Some(5107),
            Self::NotWritable { .. } => Some(4503),
            _ => None,
        }
    }
}

/// Which step of the profile order chose the root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileOrigin {
    /// `--profile`.
    Flag,
    /// The portable marker: `<Eden folder>/EdenData`.
    PortableMarker,
    /// The platform default (install mode).
    PlatformDefault,
}

/// Which step of the container order chose the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerOrigin {
    /// `--container`.
    Flag,
    /// `EDEN_DATA_DIR`.
    DataDirVariable,
    /// `[paths] container` in `eden.toml`.
    Settings,
    /// `<profile>/eden.container`.
    ProfileDefault,
}

/// A resolved profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    root: PathBuf,
    origin: ProfileOrigin,
    /// The Eden folder when the portable marker is beside the executable.
    portable: Option<PathBuf>,
}

/// A resolved container path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerPath {
    /// The container directory.
    pub path: PathBuf,
    /// Which step chose it.
    pub origin: ContainerOrigin,
}

impl Profile {
    /// The profile root (the settings folder).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Which step chose the root.
    pub fn origin(&self) -> ProfileOrigin {
        self.origin
    }

    /// The Eden folder, when the portable marker is present (portable mode,
    /// whether or not `--profile` overrode the root).
    pub fn portable_folder(&self) -> Option<&Path> {
        self.portable.as_deref()
    }

    /// `name` in the profile root (`--profile` points a run at another
    /// root; no file has its own variable).
    pub fn file(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// The container, by the container order. `settings` is `[paths]
    /// container` as stored; a relative one is under the profile root, never the working directory.
    /// `env` is [`resolve_profile`]'s; its value need not be Unicode.
    ///
    /// # Errors
    ///
    /// The flag errors of [`resolve_profile`], and `EDEN-5107` on every
    /// route.
    pub fn container<V: Into<OsString>>(
        &self,
        flag: Option<&Path>,
        settings: Option<&Path>,
        env: impl Fn(&str) -> Option<V>,
    ) -> Result<ContainerPath, ProfileError> {
        let data_dir: Option<OsString> = env(DATA_DIR_VAR).map(Into::into);
        let (path, origin) = if let Some(flag) = flag {
            (
                argument(CONTAINER_FLAG, flag, self.portable.as_deref())?,
                ContainerOrigin::Flag,
            )
        } else if let Some(dir) = data_dir.filter(|v| !v.is_empty()) {
            (PathBuf::from(dir), ContainerOrigin::DataDirVariable)
        } else if let Some(path) = self.stored(SETTINGS_CONTAINER_KEY, settings)? {
            (path, ContainerOrigin::Settings)
        } else {
            (
                self.root.join(CONTAINER_DIR),
                ContainerOrigin::ProfileDefault,
            )
        };
        refuse_if_hostile(&path)?;
        Ok(ContainerPath { path, origin })
    }

    /// `[paths] game_dat` as stored, resolved as `[paths] container` is: a
    /// relative one under the profile root, never the working
    /// directory; an absolute one as given; an empty or absent one is
    /// `None`. `EDEN_GAME_DAT` ranks above it, which the caller applies:
    /// nothing here reads the environment.
    ///
    /// # Errors
    ///
    /// [`ProfileError::DriveRelativeArgument`] for `C:foo` or `\foo`.
    pub fn game_dat(&self, settings: Option<&Path>) -> Result<Option<PathBuf>, ProfileError> {
        self.stored(SETTINGS_GAME_DAT_KEY, settings)
    }

    /// A `[paths]` entry as stored: absent or empty → `None`; relative →
    /// under the profile root; drive-relative → refused, in both modes.
    fn stored(
        &self,
        key: &'static str,
        stored: Option<&Path>,
    ) -> Result<Option<PathBuf>, ProfileError> {
        let Some(stored) = stored.filter(|p| !p.as_os_str().is_empty()) else {
            return Ok(None);
        };
        if !stored.is_absolute() && anchored(stored) {
            return Err(ProfileError::DriveRelativeArgument {
                flag: key,
                path: stored.to_path_buf(),
            });
        }
        Ok(Some(self.root.join(stored)))
    }
}

/// The profile, by the profile order. `flag` is `--profile` as given;
/// `exe_dir` is the executable's directory; `env` looks up a variable
/// (`None` = unset).
///
/// # Errors
///
/// [`ProfileError::Environment`] when the platform default is reached and
/// its base variable is unset; the flag errors; `EDEN-5107`.
pub fn resolve_profile(
    flag: Option<&Path>,
    exe_dir: &Path,
    env: impl Fn(&str) -> Option<String>,
) -> Result<Profile, ProfileError> {
    let folder = eden_folder(exe_dir);
    let portable = folder.join(PORTABLE_MARKER).is_file().then_some(folder);
    let (root, origin) = if let Some(flag) = flag {
        (
            argument(PROFILE_FLAG, flag, portable.as_deref())?,
            ProfileOrigin::Flag,
        )
    } else if let Some(folder) = &portable {
        (folder.join(PORTABLE_DIR), ProfileOrigin::PortableMarker)
    } else {
        (platform_dir(&env)?, ProfileOrigin::PlatformDefault)
    };
    refuse_if_hostile(&root)?;
    Ok(Profile {
        root,
        origin,
        portable,
    })
}

/// The install profile's default root and the legacy folder.
///
/// # Errors
///
/// [`ProfileError::Environment`] naming the unset base variable.
pub fn legacy_dir(env: impl Fn(&str) -> Option<String>) -> Result<PathBuf, ProfileError> {
    platform_dir(&env)
}

/// `EDEN-4503`'s check: make `dir` (and its parents) if missing, then create
/// and delete a probe file in it. A permission bit is never read.
///
/// # Errors
///
/// [`ProfileError::NotWritable`] with the failing step's error.
pub fn probe_writable(dir: &Path) -> Result<(), ProfileError> {
    let fail = |source| ProfileError::NotWritable {
        path: dir.to_path_buf(),
        source,
    };
    std::fs::create_dir_all(dir).map_err(fail)?;
    probe_file(dir).map_err(fail)
}

/// The probe file created and deleted in `dir`.
fn probe_file(dir: &Path) -> std::io::Result<()> {
    let probe = dir.join(format!("{PROBE_PREFIX}{}", std::process::id()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    std::fs::remove_file(&probe)
}

/// The pre-flight's form of the probe: `None` when `dir` is not an
/// existing folder (nothing is created), else whether the probe file could
/// be created and deleted in it.
pub(super) fn probe_existing(dir: &Path) -> Option<bool> {
    dir.is_dir().then(|| probe_file(dir).is_ok())
}

/// A command-line path: absolute as given; relative only under the marker,
/// against the Eden folder.
fn argument(
    flag: &'static str,
    path: &Path,
    portable: Option<&Path>,
) -> Result<PathBuf, ProfileError> {
    if path.as_os_str().is_empty() {
        return Err(ProfileError::EmptyArgument { flag });
    }
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    if anchored(path) {
        return Err(ProfileError::DriveRelativeArgument {
            flag,
            path: path.to_path_buf(),
        });
    }
    match portable {
        Some(folder) => Ok(folder.join(path)),
        None => Err(ProfileError::RelativeArgument {
            flag,
            path: path.to_path_buf(),
        }),
    }
}

/// A path with a drive or a root: not absolute only on Windows (`C:foo`,
/// `\foo`), where it is relative to some drive's working directory.
fn anchored(path: &Path) -> bool {
    path.components()
        .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
}

/// The executable's directory, or the folder holding its outermost `.app`.
fn eden_folder(exe_dir: &Path) -> PathBuf {
    let mut folder = PathBuf::new();
    for component in exe_dir.components() {
        if ends_with_ascii(component.as_os_str(), ".app") {
            return folder;
        }
        folder.push(component);
    }
    folder
}

/// `EDEN-5107`, as `eden_container::location::refuse_if_hostile`.
pub(super) fn refuse_if_hostile(path: &Path) -> Result<(), ProfileError> {
    for component in path.components() {
        let os = component.as_os_str();
        if os == OsStr::new("AppTranslocation") {
            return Err(ProfileError::RefusedLocation {
                path: path.to_path_buf(),
                reason: "macOS is running Eden from a temporary location (App Translocation)",
            });
        }
        if ends_with_ascii(os, ".app") {
            return Err(ProfileError::RefusedLocation {
                path: path.to_path_buf(),
                reason: "a folder inside a .app bundle is replaced with the bundle",
            });
        }
    }
    Ok(())
}

/// Whether a path component ends with `suffix`, ASCII-case-insensitively.
fn ends_with_ascii(component: &OsStr, suffix: &str) -> bool {
    component.to_str().is_some_and(|s| {
        s.len() >= suffix.len()
            && s.get(s.len().saturating_sub(suffix.len())..)
                .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
    })
}

/// Windows' local (non-roaming) application data base.
#[cfg(windows)]
const LOCAL_APP_DATA: &str = "LOCALAPPDATA";
/// The user's home, the macOS base and the XDG fallback's.
#[cfg(unix)]
const HOME: &str = "HOME";
/// The XDG data base.
#[cfg(all(unix, not(target_os = "macos")))]
const XDG_DATA_HOME: &str = "XDG_DATA_HOME";

/// A base variable, empty counted as unset.
fn base(
    env: &impl Fn(&str) -> Option<String>,
    name: &'static str,
) -> Result<PathBuf, ProfileError> {
    env(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or(ProfileError::Environment { name })
}

#[cfg(windows)]
fn platform_dir(env: &impl Fn(&str) -> Option<String>) -> Result<PathBuf, ProfileError> {
    Ok(base(env, LOCAL_APP_DATA)?.join(DIR_NAME))
}

#[cfg(target_os = "macos")]
fn platform_dir(env: &impl Fn(&str) -> Option<String>) -> Result<PathBuf, ProfileError> {
    Ok(base(env, HOME)?
        .join("Library")
        .join("Application Support")
        .join(DIR_NAME))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_dir(env: &impl Fn(&str) -> Option<String>) -> Result<PathBuf, ProfileError> {
    if let Ok(xdg) = base(env, XDG_DATA_HOME) {
        return Ok(xdg.join(DIR_NAME));
    }
    Ok(base(env, HOME)?.join(".local").join("share").join(DIR_NAME))
}

#[cfg(test)]
mod game_source_retail;
#[cfg(test)]
mod tests;
