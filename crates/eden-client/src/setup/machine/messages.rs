//! What the machine asks for ([`Request`], [`Setting`]) and what it is told
//! happened ([`Event`], with the buttons, check boxes and choices).

use std::path::PathBuf;

use super::super::line_edit::EditOp;
use super::super::settings::ServersSettings;
use super::{
    DataSource, DetectedInstall, Field, Finding, FolderKind, FoundExe, KeyBytes, Mode,
    PickedFolder, Problem, SetupKind,
};
use crate::image::RepairCounts;

/// One `eden.toml` key the machine asks to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Setting {
    /// `[paths] container`.
    PathsContainer(PathBuf),
    /// `[paths] game_exe`.
    GameExe(PathBuf),
    /// `[paths] game_dat`.
    GameDat(Option<PathBuf>),
    /// `[paths] accounts`.
    Accounts(PathBuf),
    /// `[paths] logs`.
    Logs(PathBuf),
    /// `[paths] captures`.
    Captures(PathBuf),
    /// `[paths] objective_runs`.
    ObjectiveRuns(PathBuf),
    /// `[data] source`.
    DataSource(DataSource),
    /// "Skip launcher next time", with its mode.
    SkipLauncher(Option<Mode>),
    /// `[servers]`, whole (the Servers screen's OK).
    Servers(ServersSettings),
}

/// What the machine asks the composition root to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// A developer switch picked a mode: no launcher window.
    BypassLauncher {
        /// The switch, as found.
        switch: String,
    },
    /// Open a folder picker; answered by [`Event::FolderPicked`].
    BrowseFolder(FolderKind),
    /// Open a file picker for the game executable / the archive; answered by [`Event::Detected`].
    BrowseGameFiles,
    /// Create the profile root (and, portable, the marker) (the folders screen OK, first run).
    CreateProfile {
        /// Install or portable.
        kind: SetupKind,
        /// The profile root.
        root: PathBuf,
    },
    /// Move the profile to a new settings folder.
    MoveSettingsFolder(PathBuf),
    /// Write one key of `eden.toml`.
    WriteSetting(Setting),
    /// Import the ticked files of an earlier Eden.
    ImportEarlierEden {
        /// The ticked file names.
        files: Vec<String>,
    },
    /// Record `[import] offered = true` ("Not now").
    RecordImportOffered,
    /// Port the archive into the container (the port screen; container writer).
    PortGameDat {
        /// The source.
        game_dat: PathBuf,
        /// The container.
        container: PathBuf,
        /// "Delete the source archive when done" (default off).
        delete_source: bool,
    },
    /// Fill the container from the file service (the download screen; container writer).
    DownloadGameData {
        /// The container.
        container: PathBuf,
    },
    /// Read back every file of the container (Check / repair; no connection, no writer);
    /// answered by [`Event::CheckDone`].
    CheckGameData {
        /// The container.
        container: PathBuf,
    },
    /// Download the files the container lacks and those the check found damaged (container
    /// writer); answered by [`Event::RepairDone`].
    RepairGameData {
        /// The container.
        container: PathBuf,
    },
    /// Take the game executable out of the archive into the container (the acquire-exe screen; container writer).
    ExtractExeFromGameDat {
        /// The archive.
        game_dat: PathBuf,
    },
    /// Fetch the game executable from the file service into the container (the acquire-exe screen; container
    /// writer).
    FetchExe,
    /// Open a file picker for the Servers screen's key file; answered by
    /// [`Event::KeyFilePicked`].
    BrowseKeyFile,
    /// Cancel the running job.
    CancelJob,
    /// Run the local pre-flight (the pre-flight screen); answered by [`Event::PreflightDone`].
    RunPreflight,
    /// Write the run marker (Play).
    WriteRunMarker,
    /// Open the game window and start this mode in this process.
    StartSession(Mode),
    /// Close the launcher window (after the game window's first present).
    CloseLauncher,
    /// Re-execute Eden with the same arguments.
    RestartEden,
    /// Arm safe mode for this start (`5108`/`5112`).
    ArmSafeMode,
    /// Open `<profile>/logs/`.
    OpenLogFolder,
    /// The uninstaller.
    Uninstall,
    /// Rename `eden.toml` to `.bak-<stamp>`, regenerate, keep `[paths]`/`[data]`.
    ResetSettings,
    /// Delete `<profile>/cache/`.
    ClearCache,
    /// End the process.
    Exit,
}

impl Request {
    /// `true` for a request that opens the container's writer. Under
    /// `EDEN-4504` none of these is ever emitted.
    pub fn is_container_writer(&self) -> bool {
        matches!(
            self,
            Self::PortGameDat { .. }
                | Self::DownloadGameData { .. }
                | Self::RepairGameData { .. }
                | Self::ExtractExeFromGameDat { .. }
                | Self::FetchExe
        )
    }
}

/// The problem screen's fixes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Go on to the screen this start would have shown.
    Continue,
    /// Arm safe mode, then continue.
    SafeMode,
    /// Open the log folder.
    OpenLogFolder,
    /// Back to the home screen (before the session).
    Retry,
    /// Restart Eden (after the session).
    Restart,
    /// End Eden, at one press: its button is named Exit.
    Exit,
}

/// A button a screen can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// The welcome screen.
    Install,
    /// The welcome screen.
    Portable,
    /// The import screen.
    Import,
    /// The import screen.
    NotNow,
    /// The folders screen / the account-folders screen: "Change..." beside that box.
    ChangeFolder(FolderKind),
    /// The folders screen / the account-folders screen.
    Ok,
    /// The game-files screen / the data-source screen.
    Next,
    /// Several.
    Back,
    /// The game-files screen / the acquire-exe screen: Browse...
    Browse,
    /// The port screen.
    Port,
    /// The port screen: "Use it in place".
    UseInPlace,
    /// The download screen.
    Download,
    /// The download screen / the acquire-exe screen: "Later".
    Later,
    /// The acquire-exe screen.
    FromGameDat,
    /// The acquire-exe screen.
    FetchExe,
    /// A running job, the pre-flight screen.
    Cancel,
    /// The home screen.
    Play,
    /// The home screen: "Settings and folders".
    Settings,
    /// The home screen.
    CheckRepair,
    /// The home screen.
    Uninstall,
    /// The mode screen.
    Mode(Mode),
    /// Settings: "Change folders...".
    ChangeFolders,
    /// Settings: "Game files...": the game-files screen and the data-source screen again,
    /// to change the archive, the game executable and the source on a returning run.
    GameFiles,
    /// Settings → Reset Eden settings.
    ResetSettings,
    /// Settings → Clear cache.
    ClearCache,
    /// Settings: "Import from an earlier Eden...".
    ImportEarlier,
    /// Advanced: "Servers...".
    Servers,
    /// Settings: "Advanced...": the
    /// maintenance and network rows' sub-page.
    Advanced,
    /// Servers: "Use retail servers" (clears every field).
    UseRetailServers,
    /// Servers: "Key file...".
    BrowseKeyFile,
    /// The problem screen.
    Fix(Fix),
}

/// A check box a screen can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// The import screen: the n-th file of the earlier Eden.
    Import(usize),
    /// The port screen: "Delete the source archive when done" (default off).
    DeleteSource,
    /// The mode screen: "Skip the launcher next time".
    SkipLauncher,
}

/// A radio choice a screen can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// The game-files screen: the n-th detected install.
    Install(usize),
    /// The game-files screen: none of the detected installs.
    NoInstall,
    /// The data-source screen: a source.
    Source(DataSource),
}

/// What the check of the stored files found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckedFiles {
    /// Files read.
    pub checked: u64,
    /// Files stored.
    pub total: u64,
    /// Those read that are damaged.
    pub damaged: u64,
    /// Stop ended it.
    pub stopped: bool,
}

/// What happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A button was pressed.
    Press(Button),
    /// A check box was toggled.
    Toggle(Check),
    /// A radio choice was picked.
    Choose(Choice),
    /// A folder picker returned (answers [`Request::BrowseFolder`]).
    FolderPicked {
        /// Which box.
        which: FolderKind,
        /// What was picked and measured.
        folder: PickedFolder,
    },
    /// Detection or Browse found these installs (answers [`Request::BrowseGameFiles`]).
    Detected(Vec<DetectedInstall>),
    /// The acquire-exe screen obtained a game executable.
    ExeReady(FoundExe),
    /// A job's progress.
    Progress {
        /// Units done.
        done: u64,
        /// Units in all.
        total: u64,
    },
    /// The running download's speed, in bytes per second.
    Speed(u64),
    /// The running job finished.
    JobDone,
    /// The port finished, but the source archive the delete box asked to
    /// remove is still there (records failed to read, a late Cancel, or the
    /// delete failed): the profile keeps naming it.
    PortDoneSourceKept,
    /// The check read every file, or was stopped (answers [`Request::CheckGameData`]).
    CheckDone(CheckedFiles),
    /// Every missing and damaged file was seen to (answers [`Request::RepairGameData`]).
    RepairDone(RepairCounts),
    /// The running job failed.
    JobFailed(Problem),
    /// The pre-flight finished (answers [`Request::RunPreflight`]).
    PreflightDone(Vec<Finding>),
    /// The game window presented its first frame.
    GameWindowPresented,
    /// Opening the game window or the device failed (`5111`, `5301`, …).
    StartFailed(Problem),
    /// The session ended in an error; the problem screen re-opens.
    SessionFailed(Problem),
    /// Servers: a field was clicked.
    Focus(Field),
    /// Servers: text typed or pasted into the focused field.
    Typed(String),
    /// Servers: Backspace in the focused field.
    Erase,
    /// Servers: an edit of the focused field (the key
    /// takes typing and Backspace only).
    Edit(EditOp),
    /// Servers: a key file was picked (answers [`Request::BrowseKeyFile`]).
    KeyFilePicked {
        /// The file.
        path: PathBuf,
        /// Its bytes; `None` when it did not read.
        bytes: Option<KeyBytes>,
    },
}
