//! The profile this process uses: resolved once by
//! `main`, before anything reads or writes one of Eden's own files, and read
//! by every caller that needs Eden's own data folder.
//!
//! - **The order** is `eden_client::setup::profile`'s: (1) `--profile`; (2)
//!   the portable marker beside the executable → `<Eden folder>/EdenData`;
//!   (3) the platform default. This module only supplies its inputs, the
//!   process environment and the executable's directory
//!   ([`resolve_process`]); it names no platform folder itself, which the
//!   structural test (`tests.rs`) holds for the whole of `eden-cli`.
//! - **Each file is in the profile root** ([`data_file`]); `--profile`
//!   points a run at another one. A few files a tool still points elsewhere
//!   (`EDEN_PREFS`) keep their variable ([`local_file`]), even when no
//!   profile resolved.
//! - **Resolved once, then read.** [`install`] sets a write-once cell; there
//!   is no setter after it. The callers are deep inside the UI (HUD stores,
//!   the dev menu, layouts) and other modules, so the value reaches them
//!   through this cell rather than through every constructor between `main`
//!   and them. A test build never installs one, so a unit test gets `None`
//!   and touches no user file unless it names its own path.
//! - **The container** follows the container order ([`export_container`]):
//!   the answer is handed to every container open in memory, through
//!   `setup::profile::set_process_container` (no `set_var`: it is unsound
//!   once threads run), so a portable profile's container is in its
//!   folder, not the platform one.
//! - **The archive** has one lookup ([`game_dat`]): `EDEN_GAME_DAT`, else `[paths]
//!   game_dat`, resolved as `[paths] container` is. It is not handed over once at
//!   start as the container is: the launcher saves the path on a live event loop,
//!   after threads exist, so the readers ask instead.
//! - **No profile** (the platform default's base variable unset): every file
//!   is `None`, reported once, and the caller loads and
//!   saves nothing.
//!
//! Eden-original; no reference-project provenance.

use std::path::{Path, PathBuf};
use std::sync::{Once, OnceLock};

use eden_client::setup::profile::{
    CONTAINER_FLAG, ContainerOrigin, ContainerPath, Profile, ProfileError, resolve_profile,
    set_process_container,
};
use eden_client::setup::settings::{DataSource, PathKey, SETTINGS_FILE, Settings};

/// The process's profile, or why there is none ([`install`]).
static PROFILE: OnceLock<Result<Profile, String>> = OnceLock::new();

/// Why the start-up resolution failed.
#[derive(Debug)]
pub enum StartError {
    /// `current_exe` failed: no Eden folder, so no marker can be looked for.
    Executable(std::io::Error),
    /// The profile order refused.
    Profile(ProfileError),
}

impl StartError {
    /// A command-line mistake (exit 2): a relative path without the
    /// marker, a drive-relative path, an empty one.
    pub fn is_usage(&self) -> bool {
        matches!(
            self,
            Self::Profile(
                ProfileError::RelativeArgument { .. }
                    | ProfileError::DriveRelativeArgument { .. }
                    | ProfileError::EmptyArgument { .. }
            )
        )
    }
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Executable(e) => write!(f, "the executable's folder is not known: {e}"),
            Self::Profile(e) => match e.code() {
                Some(code) => write!(f, "EDEN-{code}: {e}"),
                None => write!(f, "{e}"),
            },
        }
    }
}

/// The process environment, as `setup::profile` takes it (`None` = unset or
/// not Unicode).
pub fn process_env(name: &str) -> Option<String> {
    std::env::var_os(name).and_then(|v| v.into_string().ok())
}

/// The profile from the process's own inputs: `--profile` as given, the
/// executable's directory and the environment.
///
/// # Errors
///
/// [`StartError`].
pub fn resolve_process(flag: Option<&Path>) -> Result<Profile, StartError> {
    let dir = eden_folder().map_err(StartError::Executable)?;
    resolve_profile(flag, &dir, process_env).map_err(StartError::Profile)
}

/// The Eden folder (where the portable marker and `EdenData` go): the
/// executable's directory. On Android the executable is the system's app
/// process in a read-only folder, so it is the app's private files folder.
///
/// # Errors
///
/// `current_exe` failed, or its path has no folder.
pub fn eden_folder() -> std::io::Result<PathBuf> {
    #[cfg(target_os = "android")]
    if let Some(dir) = crate::run_env::android_private_dir() {
        return Ok(dir.to_path_buf());
    }
    let exe = std::env::current_exe()?;
    exe.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .ok_or_else(|| std::io::Error::other("the executable's path has no folder"))
}

/// Sets the process's profile, once (`main`, before any file is read). A
/// second call changes nothing and is reported.
pub fn install(profile: Result<Profile, String>) {
    if PROFILE.set(profile).is_err() {
        crate::report(&format_args!(
            "profile: installed twice; the first one stands"
        ));
    }
}

/// The installed profile; `None` before [`install`], in a test build, or
/// when none resolved.
pub fn get() -> Option<&'static Profile> {
    PROFILE.get().and_then(|p| p.as_ref().ok())
}

/// A file of Eden's own: `env_var`'s path when it is set and non-empty, else
/// [`data_file`]. `None` (reported once) when neither resolves: the caller
/// then loads nothing and saves nothing. For the few files a tool still
/// points elsewhere (`EDEN_PREFS`).
pub fn local_file(env_var: &str, name: &str) -> Option<PathBuf> {
    if let Some(path) = process_env(env_var).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(path));
    }
    data_file(name)
}

/// The texture-pack folder's name in the profile root.
const MODS_DIR: &str = "mods";

/// The folder `eden_client::mods::ModList` keeps the texture packs and
/// their list in.
pub fn mods_dir() -> Option<PathBuf> {
    data_file(MODS_DIR)
}

/// `name` in the profile root; `None` (reported once) without a profile.
pub fn data_file(name: &str) -> Option<PathBuf> {
    if let Some(profile) = get() {
        Some(profile.file(name))
    } else {
        report_missing(&format_args!("{name}"));
        None
    }
}

/// The game-data folder this process uses, and `[data] source` when the
/// settings name one ([`export_container`]).
static GAME_DATA: OnceLock<(ContainerPath, Option<DataSource>)> = OnceLock::new();

/// The container order (`--container`, `EDEN_DATA_DIR`, `[paths]
/// container` in the profile's `eden.toml`, `<profile>/eden.container`),
/// handed to every container open in memory through
/// `setup::profile::set_process_container`: `eden_container::location`'s
/// step 2, ahead of `EDEN_DATA_DIR`, which every caller reaches (they pass
/// no explicit path). The environment is not written. Call once, in `main`,
/// after [`install`] and before the first container open; a second call
/// with a different answer is reported and the first one stands. Without a
/// profile only an absolute `--container` is taken.
///
/// # Errors
///
/// The order's refusals ([`StartError::Profile`]): a relative flag without
/// the marker, a drive-relative path, `EDEN-5107`.
pub fn export_container(flag: Option<&Path>) -> Result<(), StartError> {
    let (container, source) = match get() {
        Some(profile) => {
            let settings = match Settings::load(&profile.root().join(SETTINGS_FILE)) {
                Ok(settings) => settings,
                Err(error) => {
                    crate::report(&format_args!("settings: {error}; its paths are not used"));
                    None
                }
            };
            let stored = settings.as_ref().and_then(|s| s.path(PathKey::Container));
            let container = profile
                .container(flag, stored.as_deref(), |name| std::env::var_os(name))
                .map_err(StartError::Profile)?;
            (container, settings.as_ref().and_then(Settings::data_source))
        }
        None => match flag {
            None => return Ok(()),
            Some(flag) if flag.is_absolute() => (
                ContainerPath {
                    path: flag.to_path_buf(),
                    origin: ContainerOrigin::Flag,
                },
                None,
            ),
            Some(flag) => {
                return Err(StartError::Profile(ProfileError::RelativeArgument {
                    flag: CONTAINER_FLAG,
                    path: flag.to_path_buf(),
                }));
            }
        },
    };
    if let Err(stands) = set_process_container(&container.path) {
        crate::report(&format_args!(
            "container: already handed over ({}); {} is not used",
            stands.display(),
            container.path.display()
        ));
    }
    let _ = GAME_DATA.set((container, source));
    Ok(())
}

/// The game-data folder and its `[data] source` text, once exported.
pub fn game_data() -> Option<(&'static Path, Option<&'static str>)> {
    GAME_DATA
        .get()
        .map(|(c, source)| (c.path.as_path(), source.map(DataSource::as_str)))
}

/// The archive this process reads: `EDEN_GAME_DAT` when it is set (as
/// `std::env::var_os` sees it, so an empty value still wins, as it did),
/// else the profile's `[paths] game_dat` ([`Profile::game_dat`]: a relative one
/// under the profile root), else `None`. **Every reader of the archive in
/// `eden-cli` asks this, never the variable** (a setting ranks
/// below the variable, so the developer route is unchanged). A test build
/// installs no profile, so a test sees the variable alone, as before.
///
/// When the launcher window started this session, the profile it set up is
/// handed over in memory ([`hand_over_game_dat`]) and ranks between the
/// variable and the file: on a
/// first run the launcher's profile may not be the one this process resolved
/// at start (the welcome screen's portable pick, the folders screen's settings folder).
///
/// **The settings file is read once per process** (`STORED_GAME_DAT`), the
/// first time neither the variable nor a hand-over answers and a profile is
/// installed. Callers sit on per-asset and per-frame paths (49 call sites),
/// and a load + TOML parse per call was disk I/O on every one. Once is
/// enough: nothing rewrites `eden.toml` while a session runs except the
/// launcher, and a session the launcher starts takes the hand-over, which
/// ranks above the file.
pub fn game_dat() -> Option<PathBuf> {
    let env = std::env::var_os(crate::run_env::GAME_DAT_ENV);
    let handed = HANDED_GAME_DAT.get().cloned();
    if env.is_some() || handed.is_some() {
        // No profile: the file is not consulted, so this cannot fail.
        return game_dat_from(env, handed, None).ok().flatten();
    }
    let profile = get()?;
    STORED_GAME_DAT
        .get_or_init(|| {
            game_dat_from(None, None, Some(profile)).unwrap_or_else(|error| {
                crate::report(&format_args!(
                    "settings: {error}; [paths] gw_dat is not used"
                ));
                None
            })
        })
        .clone()
}

/// The profile's `[paths] game_dat`, read once ([`game_dat`]).
static STORED_GAME_DAT: OnceLock<Option<PathBuf>> = OnceLock::new();

/// The launcher's archive, handed to the session it starts ([`game_dat`]).
static HANDED_GAME_DAT: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Hands the launcher's resolved archive (`None`: none set) to the session
/// it is about to start. Once; a second call changes nothing.
pub fn hand_over_game_dat(game_dat: Option<PathBuf>) {
    let _ = HANDED_GAME_DAT.set(game_dat);
}

/// [`game_dat`] over its inputs: `env` is `EDEN_GAME_DAT` as read, `handed`
/// the launcher's value when it started this session, `profile` the
/// installed one.
///
/// # Errors
///
/// The settings file does not load, or its `game_dat` is drive-relative.
#[allow(
    clippy::option_option,
    reason = "`handed` is three states: not handed, handed none, handed a path"
)]
pub fn game_dat_from(
    env: Option<std::ffi::OsString>,
    handed: Option<Option<PathBuf>>,
    profile: Option<&Profile>,
) -> Result<Option<PathBuf>, String> {
    if let Some(path) = env {
        return Ok(Some(PathBuf::from(path)));
    }
    if let Some(handed) = handed {
        return Ok(handed);
    }
    let Some(profile) = profile else {
        return Ok(None);
    };
    let settings =
        Settings::load(&profile.root().join(SETTINGS_FILE)).map_err(|e| e.to_string())?;
    let stored = settings.as_ref().and_then(|s| s.path(PathKey::GameDat));
    profile
        .game_dat(stored.as_deref())
        .map_err(|e| e.to_string())
}

/// A folder the game keeps files in: `[paths] <key>` of the profile's
/// `eden.toml` (a relative one under the profile root, as the launcher
/// stores it in portable mode), else `name` in the profile root. `None`
/// (reported once) without a profile.
pub fn setting_dir(key: PathKey, name: &str) -> Option<PathBuf> {
    let Some(profile) = get() else {
        report_missing(&format_args!("{name}"));
        return None;
    };
    Some(stored_path(key).unwrap_or_else(|| profile.root().join(name)))
}

/// `[paths] <key>` of the profile's `eden.toml`,
/// when set: a relative one under the profile root (the launcher stores it so
/// in portable mode, `launcher/wiring.rs` `stored_form`), an absolute one as
/// it is. `None` without a profile, a settings file or the key.
pub fn stored_path(key: PathKey) -> Option<PathBuf> {
    let profile = get()?;
    let stored = Settings::load(&profile.root().join(SETTINGS_FILE))
        .ok()
        .flatten()
        .and_then(|s| s.path(key))?;
    Some(profile.root().join(stored))
}

/// The OS file manager's program (`OpenLogFolder`).
#[cfg(windows)]
pub const FILE_MANAGER: &str = "explorer";
/// The OS file manager's program (`OpenLogFolder`).
#[cfg(target_os = "macos")]
pub const FILE_MANAGER: &str = "open";
/// The OS file manager's program (`OpenLogFolder`).
#[cfg(all(unix, not(target_os = "macos")))]
pub const FILE_MANAGER: &str = "xdg-open";

/// The logs folder's name in the profile.
pub const LOGS_DIR: &str = "logs";

/// `<profile>/logs`: the exit log, the run marker and the run logs. `None`
/// (reported once) without a profile. The
/// launcher's "Logs folder" (`[paths] logs`) when it is set.
pub fn logs_dir() -> Option<PathBuf> {
    stored_path(PathKey::Logs).or_else(|| data_file(LOGS_DIR))
}

/// The first file asked for without a profile says why; later ones do not
/// repeat it.
fn report_missing(what: &std::fmt::Arguments<'_>) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let why = match PROFILE.get() {
            Some(Err(why)) => why.as_str(),
            Some(Ok(_)) => "resolved",
            None => "not resolved in this process",
        };
        crate::report(&format_args!(
            "profile: {why}; Eden's own files are not kept ({what})"
        ));
    });
}
