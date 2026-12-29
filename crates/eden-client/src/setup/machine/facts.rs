//! What the machine is told about this start: the profile, the installs
//! found, the run marker.

use std::path::{Path, PathBuf};

use super::DataSource;

/// The welcome screen's choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupKind {
    /// The platform data directory.
    Install,
    /// `<exe dir>/EdenData/`, selected by the marker file.
    Portable,
}

/// The home screen's label of a source.
pub fn source_label(source: DataSource) -> &'static str {
    match source {
        DataSource::Container => "Eden's game data",
        DataSource::GameDat => "Gw.dat in place",
        DataSource::ContainerThenGameDat => "Eden's game data, then Gw.dat",
    }
}

/// `true` when `source` reads an archive.
pub fn needs_game_dat(source: DataSource) -> bool {
    !matches!(source, DataSource::Container)
}

/// The provisioning record's `origin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Filled by `-image` (stream 0).
    ServiceStream0,
    /// Ported from an archive (head streams).
    IngestHead,
    /// Both writers landed on it.
    Mixed,
    /// A record made before `origin` existed, or no record.
    Unknown,
}

impl Origin {
    /// The home screen's text.
    pub fn label(self) -> &'static str {
        match self {
            Self::ServiceStream0 => "downloaded from the file service",
            Self::IngestHead => "ported from Gw.dat",
            Self::Mixed => "ported and downloaded",
            Self::Unknown => "origin unknown",
        }
    }
}

/// The mode screen's modes ("Explorer"; the developer two behind [`Startup::developer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The live session.
    Live,
    /// The map explorer (`EDEN_MAP=list`'s path, `run_map_explorer`).
    Explorer,
    /// Developer: the offline demo.
    OfflineDemo,
    /// Developer: a replay.
    Replay,
}

/// The objective runs folder's name in the profile
/// (`eden-cli world_ui/hud/timers/history.rs`'s default).
pub const OBJECTIVE_RUNS_DIR: &str = "ObjectiveRuns";

/// The folders a screen can show in a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderKind {
    /// The profile root (the folders screen box 1).
    Settings,
    /// The container (the folders screen box 2).
    GameData,
    /// `<profile>/Accounts` (the account-folders screen).
    Accounts,
    /// `<profile>/logs` (the account-folders screen).
    Logs,
    /// `<profile>/captures` (the account-folders screen).
    Captures,
    /// `<profile>/ObjectiveRuns` (the account-folders screen): the Objective
    /// Timer's finished runs.
    ObjectiveRuns,
}

/// The create+delete probe's answer for a folder (`4503`, the role).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderState {
    /// Writable.
    Writable,
    /// `EDEN-4503`: refused.
    NotWritable,
    /// `EDEN-4504`: opens, refuses the write probe; the read-only role.
    ReadOnly,
}

/// A folder the user picked, with what the wiring measured about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickedFolder {
    /// The folder.
    pub path: PathBuf,
    /// Its probe.
    pub state: FolderState,
    /// Whether it lies inside the Eden folder (`5117` under the marker).
    pub inside_eden_folder: bool,
    /// Whether it already holds an Eden container (for the game-data box:
    /// The data-source screen offers "Eden's container" alone only then).
    pub holds_container: bool,
    /// Free space on its volume, when measured.
    pub free_bytes: Option<u64>,
}

/// A game executable found by the game-files screen's detection and its `BuildId`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundExe {
    /// The file.
    pub path: PathBuf,
    /// Its build, read through `eden-exedata` (never a remembered number).
    pub build: u32,
}

/// One install the game-files screen detected (registry `HKCU`→`HKLM`, known folders, Browse).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedInstall {
    /// The install folder.
    pub dir: PathBuf,
    /// Its archive, when present.
    pub game_dat: Option<PathBuf>,
    /// Its archive's size, when measured (the port screen's estimate).
    pub game_dat_bytes: Option<u64>,
    /// Its game executable, when present.
    pub exe: Option<FoundExe>,
}

/// What the run marker of the last start says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunMarker {
    /// The process ended without cleaning up (`5108`).
    Crashed {
        /// The last line of `eden-exit.log`, when the panic hook wrote one.
        last_exit: Option<String>,
    },
    /// The marker names the GPU probe or device creation (`5112`).
    GraphicsStep,
}

/// A profile's settings, as the machine needs them (the profile and settings readers produce it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileFacts {
    /// Install or portable.
    pub kind: SetupKind,
    /// The profile root (the settings folder).
    pub root: PathBuf,
    /// The container (the game-data folder).
    pub container: PathBuf,
    /// The container folder's probe.
    pub container_state: FolderState,
    /// Whether the container folder already holds an Eden container
    /// (without one, the data-source screen's "Eden's container" means a port first).
    pub container_present: bool,
    /// Whether the container lies inside the Eden folder.
    pub container_inside_eden_folder: bool,
    /// `[data] source`.
    pub source: DataSource,
    /// The provisioning record's origin.
    pub origin: Origin,
    /// The configured archive.
    pub game_dat: Option<PathBuf>,
    /// The selected game executable.
    pub game_exe: Option<FoundExe>,
    /// The account root.
    pub accounts: PathBuf,
    /// The log folder.
    pub logs: PathBuf,
    /// The captures folder.
    pub captures: PathBuf,
    /// The objective runs folder.
    pub objective_runs: PathBuf,
    /// "Skip launcher next time", with the mode it starts.
    pub skip_launcher: Option<Mode>,
    /// The size of `<profile>/cache/`.
    pub cache_bytes: u64,
    /// The container's size.
    pub container_bytes: u64,
    /// The container's full download started and did not finish, as the download records it
    /// (`eden_store::DownloadState`): the home screen offers to resume it.
    pub download_incomplete: bool,
}

impl ProfileFacts {
    /// A fresh profile under `root` with every default of the folders screen / the account-folders
    /// screen.
    pub fn defaults(kind: SetupKind, root: &Path) -> Self {
        Self {
            kind,
            root: root.to_path_buf(),
            container: root.join("eden.container"),
            container_state: FolderState::Writable,
            container_present: false,
            container_inside_eden_folder: true,
            source: DataSource::Container,
            origin: Origin::Unknown,
            game_dat: None,
            game_exe: None,
            accounts: root.join("Accounts"),
            logs: root.join("logs"),
            captures: root.join("captures"),
            objective_runs: root.join(OBJECTIVE_RUNS_DIR),
            skip_launcher: None,
            cache_bytes: 0,
            container_bytes: 0,
            download_incomplete: false,
        }
    }
}

/// The files of an earlier Eden, found by the existence check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EarlierEden {
    /// The legacy folder.
    pub folder: PathBuf,
    /// The files found, in the import table's order.
    pub files: Vec<EarlierFile>,
}

/// One row of the import screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EarlierFile {
    /// The name, as the import table names it.
    pub name: String,
    /// The default tick (`LegacyEntry::ticked_by_default`).
    pub ticked: bool,
}

/// Where the folders screen's defaults point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defaults {
    /// The install profile root (the platform data directory).
    pub install_root: PathBuf,
    /// `<exe dir>/EdenData`.
    pub portable_root: PathBuf,
    /// The container folders the wiring found holding an Eden container at
    /// start, so a default game-data folder knows whether it has one.
    pub present_containers: Vec<PathBuf>,
}

/// The facts of this start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Startup {
    /// `Eden <version> (<commit>)`.
    pub eden_version: String,
    /// `NEWEST_KNOWN_BUILD`, the ceiling.
    pub newest_known_build: u32,
    /// A developer switch that selects a mode directly (`EDEN_FLOW=live`,
    /// `EDEN_MAP=list`, `EDEN_UI_DEMO`, …), as the wiring found it.
    pub developer_switch: Option<String>,
    /// Shift held at start.
    pub shift_held: bool,
    /// Show the developer modes on the mode screen.
    pub developer: bool,
    /// The run marker of the last start.
    pub run_marker: Option<RunMarker>,
    /// The profile, or `None` when there are no valid settings.
    pub profile: Option<ProfileFacts>,
    /// The folders screen's defaults.
    pub defaults: Defaults,
    /// An earlier Eden's files (the import screen), when the profile has no `eden.toml`.
    pub earlier_eden: Option<EarlierEden>,
    /// The game-files screen's detection.
    pub detected: Vec<DetectedInstall>,
}

/// A failure to show on the problem screen: its code and its redacted message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The `EDEN-` code.
    pub code: u16,
    /// The message (redacted by its producer).
    pub message: String,
}

/// One pre-flight result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The `EDEN-` code.
    pub code: u16,
    /// Its reason.
    pub message: String,
    /// `true` for a failure, `false` for a warning.
    pub blocking: bool,
}
