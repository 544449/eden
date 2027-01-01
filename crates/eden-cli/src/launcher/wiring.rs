//! The launcher's wiring. It runs `setup::machine`, draws its
//! `Screen` with `eden_ui::canvas`, turns a press into the machine's `Event`
//! and **carries out the `Request`s** the machine emits. It is the
//! `eden_platform::LauncherHandler` of the launcher window. What it
//! needs from the process (the game windows, the dialogs, the clipboard, the
//! re-exec) is [`Runners`], so the tests stub it.
//!
//! # What is carried out
//!
//! | Request | Here |
//! |---|---|
//! | `StartSession(Explorer)` | the map explorer's window ([`Runners::explorer`], `EDEN_MAP=list`'s path) |
//! | `StartSession(Live)` | the live session's window ([`Runners::live`]) with **the** `LauncherPick`: its one non-test construction is here, the live-dial check |
//! | `WriteSetting(..)` | one key of `<profile>/eden.toml`, edited in place ([`write_setting`]): every other key, table and comment is kept |
//! | `CreateProfile` | the folder, and the portable marker beside Eden for a portable pick; then the import screen's held answer |
//! | `ImportEarlierEden`, `RecordImportOffered` | `import::apply` / `import::decline`, **held until the profile root exists** |
//! | `BrowseFolder`, `BrowseGameFiles` | the OS dialog ([`Runners::pick`], `rfd`); with none, or cancelled, **a typed path** (paste or type, Enter) |
//! | `RunPreflight` | the local checks ([`Runners::preflight`], `setup::preflight::run`), answered with their findings |
//! | `ResetSettings`, `ClearCache` | `setup::reset::carry_out` on the machine's profile root; the outcome reported |
//! | `WriteRunMarker` | nothing more: the start took this run's marker |
//! | `RestartEden` | a re-exec with the same `--profile` / `--container` / `--console` ([`relaunch_args`]), then the exit |
//! | `OpenLogFolder` | the OS file manager on `<profile>/logs` ([`Runners::open_folder`]) |
//! | `PortGameDat` | `setup::port::PortJob` on a worker thread; the window polls it ([`LauncherHandler::background`], every 100 ms while it runs) and feeds the machine `Progress`, then `JobDone` or a coded `JobFailed`; the delete box removes the exact source only after an uncancelled port with no failed record |
//! | `CancelJob` | the running check stops before its next file and answers with what it read; the running port stops before its next record (the batch committed, the writer closed) and is joined; the running download is paused (between assets, the container closed cleanly) and polled until it stops; the running game-program fetch cannot be stopped: its outcome is dropped, and it is kept until its worker ends, as it holds the container's writer (a new `FetchExe` takes it up again; a port or a download into that container starts when it has ended) |
//! | `DownloadGameData` | free space first ([`Runners::free_bytes`], `EDEN-5106` on the problem screen when short; unmeasured: reported, started unchecked); then [`Runners::download`] with **the** `LauncherPick` (the one call site [`launcher_pick`]): `setup::download::DownloadJob` on a worker thread, polled as the port is (`JobDone`, a coded `JobFailed`), its `Progress` in bytes from `setup::download::ByteMeter` (the container measured every 500 ms, each a redraw); the real runner mints the permit at `eden-cli`'s one mint site. The home screen's Resume is this request (the download skips what the container holds). A filled download hands a profile with no game program the container's (`ExeReady`) |
//! | `CheckGameData` | `setup::check::CheckJob`: every stored file read back on threads of its own, polled as the port is (`Progress` in files, then `CheckDone`); no writer, no connection |
//! | `RepairGameData` | [`Runners::repair`]: as `DownloadGameData`, with the files the check found damaged and its `Progress` in missing and damaged files, answered `RepairDone`; its failures end up on the result screen |
//! | `FetchExe` | [`Runners::fetch_exe`]: `setup::download::ExeJob`, the announced game program alone over the same chain, stored as Eden's copy under the profile (`game_exe::store`), answered `ExeReady` or a coded `JobFailed` |
//! | `ExtractExeFromGameDat` | `game_exe::from_dat` into the profile folder, answered `ExeReady`, else `JobFailed` (`5402`) |
//! | `CloseLauncher`, `Exit` | the window's [`LauncherAction`] |
//!
//! **Input, as the client's dialog takes it**: a
//! control acts
//! when the primary button comes up over the control it went down on, and
//! Enter acts on key-up; while down, the control is drawn pressed. A hovered
//! text button underlines. The typed-path prompt belongs to the screen whose
//! Browse opened it: another screen drops it, and a click closes it. The
//! phone's Back closes the prompt, else does what `launcher::back` says.
//!
//! **The problem screen in this process:** a start that fails (`take_game`'s error, the game
//! window's) is `EDEN-5109` on the problem screen with the window still open; a session whose
//! game window ends after something was recorded in `eden-exit.log`
//! ([`Runners::session_failure`]) is `EDEN-5109` on the problem screen again, the launcher
//! window reopened, with
//! Restart and Exit. `5108`/`5112` come from the run marker at start.
//!
//! **Inert, visibly** (reported on stdout and in the run log as not built, the screen stays as
//! the machine left it). No shown button emits one: `Uninstall` and
//! `MoveSettingsFolder` have no button (Uninstall and moving
//! an existing settings folder are not built); `ArmSafeMode` (the problem screen does not offer
//! "Start in safe mode" until safe mode is built); `CancelJob` with no job; and
//! `StartSession` of the two developer modes (refused on the problem screen with `EDEN-5109`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use eden_client::setup::check::CheckJob;
use eden_client::setup::download::{
    ByteMeter, DownloadJob, DownloadOutcome, DownloadUpdate, ExeJob,
};
use eden_client::setup::import::{self, ImportTarget};
use eden_client::setup::line_edit::{EditOp, LineEdit, Motion};
use eden_client::setup::machine::{
    Button, DetectedInstall, Event, Finding, Fix, FolderKind, FolderState, FoundExe, KeyBytes,
    Line, Machine, Mode, PickedFolder, Problem, ProfileFacts, Request, RunMarker, ScreenId,
    ServersForm, Setting, SetupKind, Startup, Tone, TypedPath, code,
};
use eden_client::setup::port::{PortJob, PortOutcome, PortSpec, PortUpdate};
use eden_client::setup::profile::{
    CONTAINER_FLAG, PORTABLE_MARKER, PROFILE_FLAG, holds_container, probe_writable,
};
use eden_client::setup::settings::{LauncherFlag, PathKey, SETTINGS_FILE, Settings};
use eden_link::net::LauncherPick;
use eden_platform::picker::PickKind;
use eden_platform::{
    GameStart, LauncherAction, LauncherCaret, LauncherFrame, LauncherHandler, LauncherInput,
    LauncherKey,
};
use eden_ui::canvas::launcher::{
    Hit, Interaction, LauncherArt, Target, char_at, draw_screen_interactive, hit_at,
};
use eden_ui::canvas::text::TextPainter;
use eden_ui::canvas::{Canvas, LOGICAL_H, LOGICAL_W};
use std::time::{Duration, Instant};

use super::args::{CONSOLE_FLAG, EdenArgs};
use super::back::{AGAIN_WITHIN, BackDoes, BackTwice, again_text};

/// What the launcher needs from the process: the two game windows
/// and the OS side of its requests. Only the game windows have no default.
pub(crate) trait Runners {
    /// The map explorer's window (`EDEN_MAP=list`'s path, `run_map_explorer`).
    /// `game_dat`: the launcher's archive, handed to the session.
    ///
    /// # Errors
    ///
    /// Why it could not be built, for the problem screen.
    fn explorer(&mut self, game_dat: Option<PathBuf>) -> Result<GameStart, String>;

    /// The local pre-flight over `profile` (the pre-flight screen): the findings
    /// `Event::PreflightDone` carries. No default, so nothing skips it.
    fn preflight(&mut self, profile: &ProfileFacts) -> Vec<Finding>;

    /// The live session's window, under the launcher's pick.
    ///
    /// # Errors
    ///
    /// The live flow's refusal, for the problem screen.
    fn live(&mut self, pick: LauncherPick, game_dat: Option<PathBuf>) -> Result<GameStart, String>;

    /// Starts reading the login screen's files on workers, from the archive
    /// and the game program a saved Live start will use. Local files only.
    fn start_login_reads(&mut self, game_dat: &Path, exe: &Path);

    /// Returns when no worker of [`Self::start_login_reads`] holds a file;
    /// what they read is dropped.
    fn end_login_reads(&mut self);

    /// The OS dialog; `None` when cancelled or none is available.
    fn pick(&mut self, kind: PickKind, start: Option<&Path>) -> Option<PathBuf> {
        let _ = (kind, start);
        None
    }

    /// The clipboard's text, for the typed path.
    fn paste(&mut self) -> Option<String> {
        None
    }

    /// Puts `text` on the clipboard (Ctrl+C / Ctrl+X).
    fn copy(&mut self, text: String) {
        let _ = text;
    }

    /// Starts Eden again with `args` (Eden's own arguments only).
    ///
    /// # Errors
    ///
    /// The process would not start.
    fn relaunch(&mut self, args: &[OsString]) -> Result<(), String> {
        let _ = args;
        Err("restarting is not available here".to_owned())
    }

    /// Shows `dir` in the OS file manager.
    ///
    /// # Errors
    ///
    /// The file manager would not start.
    fn open_folder(&mut self, dir: &Path) -> Result<(), String> {
        let _ = dir;
        Err("no file manager here".to_owned())
    }

    /// The download screen's download into `container` under the
    /// launcher's pick (the real runner mints the permit and binds the
    /// transport to its own runtime). With none, the job fails at once.
    fn download(&mut self, container: &Path, pick: LauncherPick) -> DownloadJob {
        let _ = (container, pick);
        DownloadJob::start(Box::new(|| {
            Err(Problem {
                code: code::SESSION_ERROR,
                message: "Downloading is not available here.".to_owned(),
            })
        }))
    }

    /// Check / repair's download of the files `container` lacks and of the `damaged` ones it
    /// holds, its chain opened as [`Self::download`] opens it.
    fn repair(
        &mut self,
        container: &Path,
        pick: LauncherPick,
        damaged: Vec<eden_core::AssetId>,
    ) -> DownloadJob;

    /// The Gw.exe screen's "Download it": the announced game program alone, into
    /// `container`, as [`Self::download`] opens its chain. With none, the job fails at once.
    fn fetch_exe(&mut self, container: &Path, pick: LauncherPick) -> ExeJob {
        let _ = (container, pick);
        ExeJob::start(Box::new(|| {
            Err(Problem {
                code: code::SESSION_ERROR,
                message: "Downloading is not available here.".to_owned(),
            })
        }))
    }

    /// Free bytes on the volume holding `path`, when
    /// measured.
    fn free_bytes(&mut self, path: &Path) -> Option<u64> {
        let _ = path;
        None
    }

    /// The launcher's art from the game executable at `exe`, or `None` (no
    /// art: stripes and Eden's text).
    fn read_art(&mut self, exe: &Path) -> Option<LauncherArt> {
        let _ = exe;
        None
    }

    /// A mark of the session's ending record so far (`eden-exit.log`).
    fn session_mark(&mut self) -> u64 {
        0
    }

    /// The last ending recorded since `mark`, when one was: the session's
    /// failure for the problem screen.
    fn session_failure(&mut self, mark: u64) -> Option<String> {
        let _ = mark;
        None
    }
}

/// A start the machine asked for, built when the window asks
/// ([`LauncherHandler::take_game`]).
#[derive(Debug)]
enum Pending {
    Explorer,
    Live(LauncherPick),
}

/// What a typed path answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Browse {
    Folder(FolderKind),
    GameFiles,
}

/// The typed-path fallback for a picker.
#[derive(Debug)]
struct Typing {
    browse: Browse,
    /// The text, caret and selection.
    edit: LineEdit,
    error: Option<String>,
}

/// The edit a key asks for (a Win32 `EDIT`'s keys):
/// Copy and Cut put `selected` on the clipboard first (nothing selected:
/// nothing happens), Paste reads it. `None` for Enter and Escape.
fn edit_op<R: Runners>(key: LauncherKey, selected: &str, runners: &mut R) -> Option<EditOp> {
    let motion = |to| match to {
        LauncherCaret::Left => Motion::Left,
        LauncherCaret::Right => Motion::Right,
        LauncherCaret::WordLeft => Motion::WordLeft,
        LauncherCaret::WordRight => Motion::WordRight,
        LauncherCaret::Home => Motion::Home,
        LauncherCaret::End => Motion::End,
    };
    match key {
        LauncherKey::Backspace => Some(EditOp::Backspace),
        LauncherKey::Delete => Some(EditOp::Delete),
        LauncherKey::Paste => runners
            .paste()
            .map(|text| EditOp::Insert(text.trim().to_owned())),
        LauncherKey::Copy | LauncherKey::Cut if !selected.is_empty() => {
            runners.copy(selected.to_owned());
            (key == LauncherKey::Cut).then_some(EditOp::Cut)
        }
        LauncherKey::SelectAll => Some(EditOp::SelectAll),
        LauncherKey::Undo => Some(EditOp::Undo),
        LauncherKey::Caret { to, select } => Some(EditOp::Move(motion(to), select)),
        LauncherKey::Copy
        | LauncherKey::Cut
        | LauncherKey::Enter
        | LauncherKey::Escape
        | LauncherKey::Back
        | LauncherKey::VolumeUp
        | LauncherKey::VolumeDown => None,
    }
}

/// The `[launcher] mode` text of a mode (the `mode` key).
pub(crate) fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Live => "live",
        Mode::Explorer => "explorer",
        Mode::OfflineDemo => "offline-demo",
        Mode::Replay => "replay",
    }
}

/// [`mode_name`]'s inverse.
pub(crate) fn mode_named(name: &str) -> Option<Mode> {
    [Mode::Live, Mode::Explorer, Mode::OfflineDemo, Mode::Replay]
        .into_iter()
        .find(|m| mode_name(*m) == name)
}

/// Restart's argument list: Eden's own arguments as this
/// process was given them, and nothing else. The client's arguments are not
/// passed, as a bare start had none (any would have skipped the
/// launcher).
pub(crate) fn relaunch_args(eden: &EdenArgs) -> Vec<OsString> {
    let mut args = Vec::new();
    if let Some(profile) = &eden.profile {
        args.push(OsString::from(PROFILE_FLAG));
        args.push(profile.clone().into_os_string());
    }
    if let Some(container) = &eden.container {
        args.push(OsString::from(CONTAINER_FLAG));
        args.push(container.clone().into_os_string());
    }
    if eden.console {
        args.push(OsString::from(CONSOLE_FLAG));
    }
    args
}

/// How a path is stored in `eden.toml`: relative to the profile root when a
/// portable profile holds it, else as given.
fn stored_form(root: &Path, portable: bool, path: &Path) -> PathBuf {
    match path.strip_prefix(root) {
        Ok(rel) if portable && !rel.as_os_str().is_empty() => rel.to_path_buf(),
        _ => path.to_path_buf(),
    }
}

/// Writes one key of `<root>/eden.toml`, keeping everything else in the file
/// (`Settings` edits the document in place). A file that does not parse
/// is reported and never overwritten.
///
/// # Errors
///
/// The file does not read or parse, a path is not UTF-8, or the write fails.
pub(crate) fn write_setting(root: &Path, portable: bool, setting: &Setting) -> Result<(), String> {
    let file = root.join(SETTINGS_FILE);
    let mut settings = Settings::load(&file)
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let stored = |p: &Path| stored_form(root, portable, p);
    let path = |key: PathKey, p: &Path, s: &mut Settings| s.set_path(key, Some(&stored(p)));
    match setting {
        Setting::PathsContainer(p) => path(PathKey::Container, p, &mut settings),
        Setting::GameExe(p) => path(PathKey::GameExe, p, &mut settings),
        Setting::GameDat(Some(p)) => path(PathKey::GameDat, p, &mut settings),
        Setting::GameDat(None) => settings.set_path(PathKey::GameDat, None),
        Setting::Accounts(p) => path(PathKey::Accounts, p, &mut settings),
        Setting::Logs(p) => path(PathKey::Logs, p, &mut settings),
        Setting::Captures(p) => path(PathKey::Captures, p, &mut settings),
        Setting::ObjectiveRuns(p) => path(PathKey::ObjectiveRuns, p, &mut settings),
        Setting::DataSource(source) => {
            settings.set_data_source(*source);
            Ok(())
        }
        Setting::SkipLauncher(mode) => {
            settings.set_launcher_flag(LauncherFlag::Skip, mode.is_some());
            if let Some(mode) = mode {
                settings.set_launcher_mode(mode_name(*mode));
            }
            Ok(())
        }
        // The table whole; the key file's path as picked.
        Setting::Servers(servers) => settings.set_servers(servers),
    }
    .map_err(|e| e.to_string())?;
    settings.save(&file).map_err(|e| e.to_string())
}

/// A key file's bytes, at most `MAX_KEY_FILE_BYTES`; `None` when it does
/// not read or is larger.
fn read_key_file(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let cap = eden_client::servers::MAX_KEY_FILE_BYTES;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(u64::try_from(cap).ok()?.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= cap).then_some(bytes)
}

/// The install a picked or typed path names: an archive, a game executable (its
/// folder's archive), or a folder holding an archive; the game executable beside it
/// with its build when it reads. `None` when there is no archive there.
pub(crate) fn detect_install(typed: &Path) -> Option<DetectedInstall> {
    let is_exe = typed
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    let game_dat = if typed.is_dir() {
        typed.join("Gw.dat")
    } else if is_exe {
        typed.with_file_name("Gw.dat")
    } else {
        typed.to_path_buf()
    };
    if !game_dat.is_file() {
        return None;
    }
    let dir = game_dat.parent().unwrap_or(Path::new("")).to_path_buf();
    let exe = if is_exe {
        typed.to_path_buf()
    } else {
        crate::ui_demo::game_exe(&game_dat)
    };
    let exe = eden_client::session::ExeLinkInputs::from_exe(&exe)
        .ok()
        .map(|inputs| FoundExe {
            path: exe,
            build: inputs.build_id(),
        });
    Some(DetectedInstall {
        game_dat_bytes: std::fs::metadata(&game_dat).ok().map(|m| m.len()),
        dir,
        game_dat: Some(game_dat),
        exe,
    })
}

/// The two Settings actions carried out on the profile at `root`
/// (`setup::reset`), and what they did reported. Nothing is held in memory
/// here that a later write could save over the reset: [`write_setting`]
/// loads `eden.toml` afresh each time.
fn reset_or_clear(request: &Request, root: &Path) {
    use eden_client::setup::reset::{Outcome, carry_out};
    match carry_out(request, root, std::time::SystemTime::now()) {
        Some(Outcome::Reset(Ok(reset))) => match reset.backup {
            Some(backup) => crate::report(&format_args!(
                "launcher: Eden's settings were reset; the old file is {}",
                backup.display()
            )),
            None => crate::report(&format_args!(
                "launcher: no settings file to reset; nothing was written"
            )),
        },
        Some(Outcome::Reset(Err(error))) => {
            crate::report(&format_args!("launcher: settings not reset ({error})"));
        }
        Some(Outcome::Cleared(cleared)) => {
            crate::report(&format_args!(
                "launcher: the cache was cleared: {} files, {} bytes; {} left in place",
                cleared.files_removed,
                cleared.bytes_freed,
                cleared.skipped.len()
            ));
            for skipped in &cleared.skipped {
                crate::report(&format_args!(
                    "launcher: left in the cache: {} ({})",
                    skipped.path.display(),
                    skipped.error
                ));
            }
        }
        None => {}
    }
}

/// The stronger of two window actions: exiting beats closing, closing beats
/// opening the game, opening beats a redraw.
fn stronger(a: LauncherAction, b: LauncherAction) -> LauncherAction {
    let rank = |x: LauncherAction| match x {
        LauncherAction::Stay => 0,
        LauncherAction::Redraw => 1,
        LauncherAction::OpenGame => 2,
        LauncherAction::Close => 3,
        LauncherAction::Exit => 4,
    };
    if rank(b) > rank(a) { b } else { a }
}

/// What carrying out one request produced.
enum Done {
    Nothing,
    Answer(Event),
    Action(LauncherAction),
}

/// The fetch of the game program. Its worker holds the container's writer until it ends,
/// also after Cancel.
struct ExeFetch {
    job: ExeJob,
    container: PathBuf,
    /// Cancelled: the outcome is dropped.
    cancelled: bool,
    /// The port or download asked for after the Cancel, carried out when the worker has ended.
    then: Option<Request>,
}

/// The launcher's wiring (module docs).
pub(crate) struct Wiring<R> {
    machine: Option<Machine>,
    runners: R,
    /// Where the portable marker goes (the folder holding the executable).
    eden_folder: PathBuf,
    /// An earlier Eden's folder, for the import screen's import.
    legacy: Option<PathBuf>,
    /// Eden's own arguments, for Restart.
    eden_args: EdenArgs,
    /// The import screen's answer, held until the profile root exists.
    held: Vec<Request>,
    pending: Option<Pending>,
    /// The ending-record mark when the game window was built.
    session_mark: u64,
    typing: Option<Typing>,
    /// The art, and the game executable it was read from (none without one).
    art: Option<LauncherArt>,
    art_for: Option<PathBuf>,
    painter: TextPainter,
    frame: Option<Canvas>,
    hits: Vec<Hit>,
    /// Whether the event being carried out may start Live: a press of the mode screen's
    /// Live, or the end of the start's check with a saved skip-launcher Live.
    live_chosen: bool,
    /// The control the primary button (or Enter) went down on: drawn
    /// pressed, and acted on when it comes up over the same control.
    pressed: Option<Target>,
    /// The control under the pointer (a text button underlines).
    hovered: Option<Target>,
    /// The text the primary button went down in, while
    /// it is down (a drag selects).
    dragging: Option<Target>,
    /// The first requests' action ([`LauncherHandler::opened`]).
    first: LauncherAction,
    /// The requests not carried out, in order (reported; kept for tests).
    pub(crate) inert: Vec<String>,
    /// The running Port of the archive.
    port: Option<PortJob>,
    /// The download screen's download, running or pausing.
    download: Option<DownloadJob>,
    /// The download is Check / repair's: it counts missing and damaged files.
    repairing: bool,
    /// What the last check found damaged, for the repair after it.
    damaged: Vec<eden_core::AssetId>,
    /// The download's progress in bytes (the container's size on disk); none for a repair.
    meter: Option<ByteMeter>,
    /// The check of the stored files, running or stopping.
    check: Option<CheckJob>,
    /// The Gw.exe screen's fetch of the game program, running or cancelled.
    exe_job: Option<ExeFetch>,
    /// The shown screen's coded lines, last reported (the screen shows the words alone).
    coded: Vec<(u16, String)>,
    /// The caret's blink half-period
    /// (`eden_platform::caret_blink_time`), `None` for no blink.
    blink: Option<Duration>,
    /// When the blink last restarted (a key or a press): shown from then.
    blink_from: Instant,
    /// The blink half the last frame drew (hidden or shown).
    caret_hidden: bool,
    /// The line shown at the bottom, when it came and for how long: a dropped
    /// pack's, or the phone's first Back's.
    toast: Option<(String, Instant, Duration)>,
    /// The phone's two Backs that end Eden.
    back: BackTwice,
    /// The skip-launcher start's pre-flight, held from this instant until
    /// `eden_platform::START_KEY_WINDOW` ends (Android: a volume key in it is
    /// the pre-flight's Cancel, as Shift held at start shows the launcher).
    held_preflight: Option<Instant>,
    /// The crash report's Continue presses itself [`CONTINUE_AFTER`] from this instant; a
    /// key or a press stops it.
    continuing: Option<Instant>,
    /// The seconds the last frame drew on that Continue.
    continuing_drawn: u64,
}

impl<R> std::fmt::Debug for Wiring<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wiring")
            .field("machine", &self.machine)
            .field("pending", &self.pending)
            .field("typing", &self.typing)
            .field("held", &self.held)
            .field("inert", &self.inert)
            .finish_non_exhaustive()
    }
}

impl<R: Runners> Wiring<R> {
    /// The window's text painter in place of `epaint`'s defaults (the system
    /// dialog face, `sysfont`).
    pub(crate) fn with_painter(mut self, painter: TextPainter) -> Self {
        self.painter = painter;
        self
    }

    /// The machine started from `startup`, its first requests carried out.
    /// `legacy`: an earlier Eden's folder (the import screen). Android holds a
    /// skip-launcher start's pre-flight for the start window
    /// ([`Self::held_preflight`]).
    pub(crate) fn new(
        startup: Startup,
        runners: R,
        eden_folder: PathBuf,
        legacy: Option<PathBuf>,
        eden_args: EdenArgs,
    ) -> Self {
        let hold = cfg!(target_os = "android");
        Self::start(startup, runners, (eden_folder, legacy), eden_args, hold)
    }

    /// [`Self::new`], holding the start's pre-flight when `hold_preflight`.
    fn start(
        startup: Startup,
        runners: R,
        (eden_folder, legacy): (PathBuf, Option<PathBuf>),
        eden_args: EdenArgs,
        hold_preflight: bool,
    ) -> Self {
        let crashed = matches!(startup.run_marker, Some(RunMarker::Crashed { .. }));
        let (machine, requests) = Machine::start(startup);
        let mut wiring = Self {
            machine: Some(machine),
            runners,
            eden_folder,
            legacy,
            eden_args,
            held: Vec::new(),
            pending: None,
            session_mark: 0,
            typing: None,
            art: None,
            art_for: None,
            painter: TextPainter::new(),
            frame: None,
            hits: Vec::new(),
            live_chosen: false,
            pressed: None,
            hovered: None,
            dragging: None,
            first: LauncherAction::Stay,
            inert: Vec::new(),
            port: None,
            download: None,
            repairing: false,
            damaged: Vec::new(),
            meter: None,
            check: None,
            exe_job: None,
            coded: Vec::new(),
            blink: eden_platform::caret_blink_time(),
            blink_from: Instant::now(),
            caret_hidden: false,
            toast: None,
            back: BackTwice::default(),
            held_preflight: None,
            continuing: crashed.then(Instant::now),
            continuing_drawn: 0,
        };
        // `[servers]` as the settings have it, for the
        // Servers screen.
        if let Some((root, _)) = wiring.root()
            && let Ok(Some(settings)) = Settings::load(&root.join(SETTINGS_FILE))
        {
            let servers = settings.servers();
            let bytes = servers
                .key_file
                .as_ref()
                .and_then(|path| read_key_file(&root.join(path)));
            let form = ServersForm::from_settings(&servers, bytes);
            wiring.machine = wiring.machine.take().map(|m| m.with_servers(form));
        }
        let mut requests = requests;
        // A start of the saved mode: no press begins its clock.
        if requests.contains(&Request::RunPreflight) {
            crate::start_clock::begin("saved mode");
        }
        if hold_preflight && requests.contains(&Request::RunPreflight) {
            requests.retain(|r| *r != Request::RunPreflight);
            wiring.held_preflight = Some(Instant::now());
            // The wait is used: Live's first screen is read meanwhile.
            if let Some(profile) = wiring.machine.as_ref().map(Machine::profile)
                && profile.skip_launcher == Some(Mode::Live)
                && let (Some(game_dat), Some(exe)) = (&profile.game_dat, &profile.game_exe)
            {
                wiring.runners.start_login_reads(game_dat, &exe.path);
            }
        }
        wiring.first = wiring.carry_out_all(requests);
        wiring
    }

    /// The held pre-flight once the start window has ended (the screen still
    /// the pre-flight): carried out now.
    fn release_preflight(&mut self, now: Instant) -> LauncherAction {
        let Some(at) = self.held_preflight else {
            return LauncherAction::Stay;
        };
        if now.saturating_duration_since(at) < eden_platform::START_KEY_WINDOW {
            return LauncherAction::Stay;
        }
        self.held_preflight = None;
        crate::start_clock::lap("wait for a volume key");
        let still = self
            .machine
            .as_ref()
            .and_then(Machine::screen)
            .is_some_and(|s| s.id == ScreenId::Preflight);
        if still {
            self.carry_out_all(vec![Request::RunPreflight])
        } else {
            LauncherAction::Stay
        }
    }

    /// A press or a key ends what waits for none: the crash report's countdown, and (but for
    /// Back itself) the phone's first Back with its text. Whether one ended.
    fn touched(&mut self, input: &LauncherInput) -> bool {
        if !matches!(
            input,
            LauncherInput::PointerPressed { .. } | LauncherInput::Text(_) | LauncherInput::Key(_)
        ) {
            return false;
        }
        if self.continuing.take().is_some() {
            return true;
        }
        let back = !matches!(input, LauncherInput::Key(LauncherKey::Back)) && self.back.take_back();
        if back {
            self.toast = None;
        }
        back
    }

    /// The seconds left on the crash report's Continue at `now`, rounded up.
    fn continue_left(&self, now: Instant) -> Option<u64> {
        let left = CONTINUE_AFTER.saturating_sub(now.saturating_duration_since(self.continuing?));
        Some(left.as_millis().div_ceil(1000).try_into().unwrap_or(0))
    }

    /// The crash report's Continue: pressed at the end of its time, redrawn at each second.
    fn continue_tick(&mut self, now: Instant) -> LauncherAction {
        match self.continue_left(now) {
            Some(0) => {
                self.continuing = None;
                self.send(Event::Press(Button::Fix(Fix::Continue)))
            }
            Some(left) if left != self.continuing_drawn => LauncherAction::Redraw,
            _ => LauncherAction::Stay,
        }
    }

    /// The machine, for tests.
    #[cfg(test)]
    pub(crate) fn machine(&self) -> Option<&Machine> {
        self.machine.as_ref()
    }

    /// The process side, for tests.
    #[cfg(test)]
    pub(crate) fn runners(&self) -> &R {
        &self.runners
    }

    /// One event into the machine, and its requests carried out.
    pub(crate) fn send(&mut self, event: Event) -> LauncherAction {
        let Some(machine) = self.machine.take() else {
            return LauncherAction::Exit;
        };
        self.live_chosen = match &event {
            Event::Press(Button::Mode(Mode::Live)) => true,
            Event::PreflightDone(_) => machine.profile().skip_launcher == Some(Mode::Live),
            _ => false,
        };
        if matches!(event, Event::Press(_)) {
            crate::start_clock::begin("press");
        }
        let before = machine.screen().map(|s| s.id);
        let (machine, requests) = machine.step(event);
        // The typed-path prompt and a press belong to the screen they were
        // opened on; another screen drops them.
        if machine.screen().map(|s| s.id) != before {
            self.typing = None;
            self.pressed = None;
        }
        self.report_codes(machine.screen().as_ref());
        self.machine = Some(machine);
        self.carry_out_all(requests)
    }

    /// The check's progress and outcome into the machine.
    fn poll_check(&mut self) -> LauncherAction {
        let Some(job) = self.check.as_mut() else {
            return LauncherAction::Stay;
        };
        let events = job.poll();
        if job.is_finished() {
            self.damaged = job.take_damaged();
            self.check = None;
        }
        let mut action = LauncherAction::Stay;
        for event in events {
            if let Event::CheckDone(files) = &event {
                crate::report(&format_args!(
                    "launcher: {} of {} stored files checked, {} damaged",
                    files.checked, files.total, files.damaged
                ));
            }
            action = stronger(action, self.send(event));
        }
        action
    }

    /// The container's game program, when the profile has none.
    fn container_exe_missing(&self) -> Option<FoundExe> {
        let profile = self.machine.as_ref()?.profile();
        if profile.game_exe.is_some() {
            return None;
        }
        super::container_exe(&profile.container, &profile.root)
    }

    /// A coded line newly on the screen goes to the log with its code.
    fn report_codes(&mut self, screen: Option<&eden_client::setup::machine::Screen>) {
        let coded: Vec<(u16, String)> = screen
            .into_iter()
            .flat_map(|s| &s.lines)
            .filter_map(|l| Some((l.code?, l.text.clone())))
            .collect();
        for (code, text) in coded.iter().filter(|c| !self.coded.contains(c)) {
            crate::report(&format_args!("launcher: EDEN-{code}: {text}"));
        }
        self.coded = coded;
    }

    /// Carries out `requests`, feeding their answers back in order.
    fn carry_out_all(&mut self, requests: Vec<Request>) -> LauncherAction {
        let mut action = LauncherAction::Redraw;
        let mut answers = std::collections::VecDeque::new();
        for request in requests {
            match self.carry_out(request) {
                Done::Nothing => {}
                Done::Answer(event) => answers.push_back(event),
                Done::Action(a) => action = stronger(action, a),
            }
        }
        while let Some(event) = answers.pop_front() {
            action = stronger(action, self.send(event));
        }
        action
    }

    fn inert(&mut self, request: &Request) {
        let what = format!("{request:?}");
        crate::report(&format_args!(
            "launcher: {what} is not built; nothing was done"
        ));
        self.inert.push(what);
    }

    /// The machine's profile root and whether it is portable.
    fn root(&self) -> Option<(PathBuf, bool)> {
        self.machine.as_ref().map(|m| {
            (
                m.profile().root.clone(),
                m.profile().kind == SetupKind::Portable,
            )
        })
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one arm per request, as the module docs' table"
    )]
    fn carry_out(&mut self, request: Request) -> Done {
        // A saved start that was stopped may still read the game data.
        if request.is_container_writer() {
            self.runners.end_login_reads();
        }
        match request {
            Request::BrowseFolder(which) => self.browse(Browse::Folder(which)),
            Request::BrowseGameFiles => self.browse(Browse::GameFiles),
            // The key file, read here (capped) so the
            // screen can check it; its bytes go nowhere else.
            Request::BrowseKeyFile => match self.runners.pick(PickKind::AnyFile, None) {
                Some(path) => {
                    let bytes = read_key_file(&path).map(KeyBytes);
                    Done::Answer(Event::KeyFilePicked { path, bytes })
                }
                None => Done::Nothing,
            },
            Request::CreateProfile { kind, root } => {
                if let Err(error) = self.create_profile(kind, &root) {
                    crate::report(&format_args!(
                        "launcher: the profile {}: {error}",
                        root.display()
                    ));
                }
                for held in std::mem::take(&mut self.held) {
                    self.import(&held);
                }
                Done::Nothing
            }
            Request::ImportEarlierEden { .. } | Request::RecordImportOffered => {
                if self.root().is_some_and(|(root, _)| root.is_dir()) {
                    self.import(&request);
                } else {
                    // An answer given again after Back replaces the first.
                    self.held.clear();
                    self.held.push(request);
                }
                Done::Nothing
            }
            Request::WriteSetting(setting) => {
                let Some((root, portable)) = self.root() else {
                    return Done::Nothing;
                };
                if let Err(error) = write_setting(&root, portable, &setting) {
                    crate::report(&format_args!("launcher: settings not written ({error})"));
                }
                Done::Nothing
            }
            Request::RunPreflight => {
                let findings = self
                    .machine
                    .as_ref()
                    .map_or_default(|m| self.runners.preflight(m.profile()));
                crate::start_clock::lap("checks");
                Done::Answer(Event::PreflightDone(findings))
            }
            Request::ResetSettings | Request::ClearCache => {
                if let Some((root, _)) = self.root() {
                    reset_or_clear(&request, &root);
                }
                Done::Nothing
            }
            Request::WriteRunMarker => Done::Nothing,
            Request::StartSession(mode) => match mode {
                Mode::Explorer => {
                    self.pending = Some(Pending::Explorer);
                    Done::Action(LauncherAction::OpenGame)
                }
                Mode::Live if !self.live_chosen => {
                    // Live needs a person's choice: the mode screen's press, or their saved
                    // skip-launcher Live. The machine asks for it on nothing else; this is
                    // the second wall, so nothing else can mint the pick.
                    self.inert(&Request::StartSession(Mode::Live));
                    Done::Answer(Event::StartFailed(Problem {
                        code: code::SESSION_ERROR,
                        message: "Live starts only from a press of Live or a saved choice of it."
                            .to_owned(),
                    }))
                }
                Mode::Live => {
                    let pick = launcher_pick();
                    self.pending = Some(Pending::Live(pick));
                    Done::Action(LauncherAction::OpenGame)
                }
                Mode::OfflineDemo | Mode::Replay => {
                    let request = Request::StartSession(mode);
                    self.inert(&request);
                    Done::Answer(Event::StartFailed(Problem {
                        code: code::SESSION_ERROR,
                        message: format!("{mode:?} cannot be started from the launcher yet."),
                    }))
                }
            },
            Request::CloseLauncher => Done::Action(LauncherAction::Close),
            Request::Exit => Done::Action(LauncherAction::Exit),
            Request::RestartEden => {
                // The marker goes first, so the new process does not find
                // this one's still held (`5115`).
                super::crash::orderly_exit();
                let args = relaunch_args(&self.eden_args);
                if let Err(error) = self.runners.relaunch(&args) {
                    crate::report(&format_args!("launcher: Eden did not restart: {error}"));
                }
                Done::Action(LauncherAction::Exit)
            }
            Request::PortGameDat { ref container, .. }
            | Request::DownloadGameData { ref container }
            | Request::RepairGameData { ref container }
                if self.fetching_into(container) =>
            {
                crate::report(&format_args!(
                    "launcher: waiting for the cancelled game program fetch to end"
                ));
                if let Some(fetch) = &mut self.exe_job {
                    fetch.then = Some(request);
                }
                Done::Nothing
            }
            Request::PortGameDat {
                game_dat,
                container,
                delete_source,
            } => {
                // A cancelled port or a paused download still stopping is
                // joined first: one writer at a time.
                self.port = None;
                self.download = None;
                crate::report(&format_args!(
                    "launcher: porting Gw.dat into Eden's container (delete the source when \
                     done: {delete_source})"
                ));
                self.port = Some(PortJob::start(PortSpec {
                    game_dat,
                    container,
                    delete_source,
                }));
                Done::Nothing
            }
            Request::CheckGameData { container } => {
                crate::report(&format_args!("launcher: checking the stored game data"));
                self.check = Some(CheckJob::start(container));
                Done::Nothing
            }
            Request::DownloadGameData { ref container }
            | Request::RepairGameData { ref container } => {
                let repair = matches!(request, Request::RepairGameData { .. });
                // A paused download still stopping is joined first: one
                // writer at a time.
                self.download = None;
                let free = self.runners.free_bytes(container);
                if free.is_none() {
                    // Not measured here (off Windows, or the call failed) - the
                    // download starts, said so, never a silent pass.
                    crate::report(&format_args!(
                        "launcher: the free space for {} could not be measured; downloading \
                         without the check",
                        container.display()
                    ));
                }
                if let Some(problem) = eden_client::setup::download::space_problem(container, free)
                {
                    return Done::Answer(Event::JobFailed(problem));
                }
                let what = if repair {
                    "missing and damaged files"
                } else {
                    "the game data"
                };
                crate::report(&format_args!(
                    "launcher: downloading {what} into Eden's container"
                ));
                // The machine asks for this only after a press of Download or
                // Check / repair in this window.
                let pick = launcher_pick();
                self.repairing = repair;
                self.meter = (!repair).then(|| ByteMeter::new(container));
                self.download = Some(if repair {
                    self.runners
                        .repair(container, pick, std::mem::take(&mut self.damaged))
                } else {
                    self.runners.download(container, pick)
                });
                Done::Nothing
            }
            Request::CancelJob if self.check.is_some() => {
                if let Some(job) = &self.check {
                    job.cancel();
                }
                crate::report(&format_args!("launcher: the check was stopped"));
                Done::Nothing
            }
            Request::CancelJob if self.download.is_some() => {
                if let Some(job) = &self.download {
                    job.pause();
                }
                crate::report(&format_args!("launcher: the download was paused"));
                Done::Nothing
            }
            Request::CancelJob
                if self
                    .exe_job
                    .as_ref()
                    .is_some_and(|f| !f.cancelled || f.then.is_some()) =>
            {
                if let Some(fetch) = &mut self.exe_job {
                    fetch.cancelled = true;
                    fetch.then = None;
                }
                crate::report(&format_args!("launcher: the job was cancelled"));
                Done::Nothing
            }
            Request::FetchExe => {
                let Some(container) = self.machine.as_ref().map(|m| m.profile().container.clone())
                else {
                    return Done::Nothing;
                };
                crate::report(&format_args!("launcher: fetching the game program"));
                if self.fetching_into(&container)
                    && let Some(fetch) = &mut self.exe_job
                {
                    fetch.cancelled = false;
                    fetch.then = None;
                    return Done::Nothing;
                }
                // A paused download still stopping is joined first: one writer at a time.
                self.download = None;
                let pick = launcher_pick();
                self.exe_job = Some(ExeFetch {
                    job: self.runners.fetch_exe(&container, pick),
                    container,
                    cancelled: false,
                    then: None,
                });
                Done::Nothing
            }
            Request::ExtractExeFromGameDat { game_dat } => {
                let Some((root, _)) = self.root() else {
                    return Done::Nothing;
                };
                Done::Answer(
                    match crate::game_exe::from_dat(&game_dat, &root)
                        .and_then(|path| super::found_exe(&path))
                    {
                        Some(exe) => Event::ExeReady(exe),
                        None => Event::JobFailed(Problem {
                            code: code::NO_GAME_EXE,
                            message: "Gw.dat holds no game program Eden can read.".to_owned(),
                        }),
                    },
                )
            }
            Request::CancelJob if self.port.is_some() => {
                if let Some(job) = self.port.take() {
                    job.cancel();
                    drop(job);
                }
                crate::report(&format_args!("launcher: the port was cancelled"));
                Done::Nothing
            }
            Request::OpenLogFolder => {
                if let Some(logs) = self.machine.as_ref().map(|m| m.profile().logs.clone()) {
                    let _made = std::fs::create_dir_all(&logs);
                    if let Err(error) = self.runners.open_folder(&logs) {
                        crate::report(&format_args!("launcher: the log folder: {error}"));
                    }
                }
                Done::Nothing
            }
            other => {
                self.inert(&other);
                Done::Nothing
            }
        }
    }

    /// Whether a fetch of the game program, cancelled or not, still holds `container`'s writer.
    fn fetching_into(&self, container: &Path) -> bool {
        self.exe_job
            .as_ref()
            .is_some_and(|f| f.container == container)
    }

    fn create_profile(&self, kind: SetupKind, root: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(root)?;
        if kind == SetupKind::Portable {
            let marker = self.eden_folder.join(PORTABLE_MARKER);
            if !marker.exists() {
                std::fs::write(&marker, b"")?;
            }
        }
        Ok(())
    }

    /// The import screen's answer: the ticked rows copied into the profile, or "Not
    /// now" recorded; `[import]` written to its `eden.toml` either way.
    fn import(&mut self, request: &Request) {
        let (Some(legacy), Some(machine)) = (self.legacy.clone(), self.machine.as_ref()) else {
            return;
        };
        let profile = machine.profile();
        let file = profile.root.join(SETTINGS_FILE);
        let mut settings = match Settings::load(&file) {
            Ok(settings) => settings.unwrap_or_default(),
            Err(error) => {
                crate::report(&format_args!("launcher: import not done ({error})"));
                return;
            }
        };
        let target = ImportTarget {
            profile_root: profile.root.clone(),
            account_root: profile.accounts.clone(),
            // The install profile is the first; a portable one regenerates its
            // Guid.
            first_profile: profile.kind == SetupKind::Install,
            container_configured: settings.path(PathKey::Container).is_some(),
        };
        match request {
            Request::ImportEarlierEden { files } => {
                let mut plan = import::plan(&legacy, &target);
                for row in &mut plan.rows {
                    row.ticked = files.iter().any(|name| name == row.entry.name);
                }
                match import::apply(&plan, &mut settings) {
                    Ok(done) => crate::report(&format_args!(
                        "launcher: imported {} from {}",
                        done.names.join(", "),
                        legacy.display()
                    )),
                    Err(error) => crate::report(&format_args!("launcher: import stopped: {error}")),
                }
            }
            _ => import::decline(&mut settings),
        }
        if let Err(error) = settings.save(&file) {
            crate::report(&format_args!("launcher: settings not written ({error})"));
        }
    }

    /// The path a folder box shows now.
    fn folder_text(&self, which: FolderKind) -> String {
        self.machine
            .as_ref()
            .and_then(Machine::screen)
            .and_then(|s| s.folders.into_iter().find(|f| f.which == which))
            .map_or_default(|f| f.path)
    }

    /// A Browse: the OS dialog's answer, or the typed path when there is
    /// none (cancelled, or no dialog).
    fn browse(&mut self, browse: Browse) -> Done {
        let text = match browse {
            Browse::Folder(which) => self.folder_text(which),
            Browse::GameFiles => self
                .machine
                .as_ref()
                .and_then(|m| m.profile().game_dat.as_ref())
                .map_or_default(|p| p.display().to_string()),
        };
        let kind = match browse {
            Browse::Folder(_) => PickKind::Folder,
            Browse::GameFiles => PickKind::GameFile,
        };
        let start = PathBuf::from(&text);
        let start = if kind == PickKind::GameFile {
            start.parent().map(Path::to_path_buf)
        } else {
            Some(start)
        };
        if let Some(path) = self.runners.pick(kind, start.as_deref()) {
            match self.answer(browse, &path) {
                Ok(event) => return Done::Answer(event),
                Err(error) => {
                    self.typing = Some(Typing {
                        browse,
                        edit: LineEdit::new(&path.display().to_string()),
                        error: Some(error),
                    });
                    return Done::Nothing;
                }
            }
        }
        self.typing = Some(Typing {
            browse,
            edit: LineEdit::new(&text),
            error: None,
        });
        Done::Nothing
    }

    /// The event a picked or typed `path` answers, or why it answers none.
    fn answer(&self, browse: Browse, path: &Path) -> Result<Event, String> {
        if path.as_os_str().is_empty() || !path.is_absolute() {
            return Err("Type a full path, for example C:\\Games\\Gw.".to_owned());
        }
        match browse {
            Browse::GameFiles => detect_install(path)
                .map(|install| Event::Detected(vec![install]))
                .ok_or_else(|| format!("No Gw.dat at {}.", path.display())),
            Browse::Folder(which) => {
                let state = match probe_writable(path) {
                    Ok(()) => FolderState::Writable,
                    Err(_) => FolderState::NotWritable,
                };
                Ok(Event::FolderPicked {
                    which,
                    folder: PickedFolder {
                        inside_eden_folder: path.starts_with(&self.eden_folder),
                        holds_container: holds_container(path),
                        path: path.to_path_buf(),
                        state,
                        free_bytes: None,
                    },
                })
            }
        }
    }

    /// `key` in the screen's focused field.
    fn edit_field(&mut self, key: LauncherKey) -> LauncherAction {
        let screen = self.machine.as_ref().and_then(Machine::screen);
        let selected = screen
            .and_then(|s| s.fields.into_iter().find(|f| f.focused))
            .and_then(|f| f.edit)
            .map_or_else(String::new, |e| e.selected().to_owned());
        match edit_op(key, &selected, &mut self.runners) {
            Some(op) => self.send(Event::Edit(op)),
            None => LauncherAction::Stay,
        }
    }

    /// Enter on a typed path: its answer, or the reason there is none.
    fn typed(&mut self) -> LauncherAction {
        let Some(typing) = self.typing.take() else {
            return LauncherAction::Stay;
        };
        let path = PathBuf::from(typing.edit.text().trim().trim_matches('"'));
        match self.answer(typing.browse, &path) {
            Ok(event) => self.send(event),
            Err(error) => {
                self.typing = Some(Typing {
                    error: Some(error),
                    ..typing
                });
                LauncherAction::Redraw
            }
        }
    }

    /// The art follows the profile's game executable: read once when it
    /// changes (the game-files screen picks one, Settings → Game files), none without one.
    fn refresh_art(&mut self) {
        let exe = self
            .machine
            .as_ref()
            .and_then(|m| m.profile().game_exe.as_ref())
            .map(|e| e.path.clone());
        if exe == self.art_for {
            return;
        }
        self.art = exe.as_deref().and_then(|path| self.runners.read_art(path));
        self.art_for = exe;
    }

    /// The machine's screen, with the typed path above its lines. The
    /// edits scroll on from where they were last drawn.
    fn screen(&self) -> Option<eden_client::setup::machine::Screen> {
        let mut screen = self.machine.as_ref()?.screen()?;
        let scroll = |target| {
            self.hits
                .iter()
                .find(|h| h.target == target)
                .and_then(|h| h.text)
                .map_or(0, |at| at.scroll)
        };
        for row in &mut screen.fields {
            if let Some(edit) = row.edit.as_mut() {
                edit.set_scroll(scroll(Target::Field(row.field)));
            }
        }
        if let Some(left) = self.continue_left(Instant::now())
            && let Some(row) = screen
                .buttons
                .iter_mut()
                .find(|b| b.button == Button::Fix(Fix::Continue))
        {
            row.label = format!("Continue ({left})");
        }
        if let Some(typing) = &self.typing {
            // The prompt is one line, put first, so a screen's rows and buttons
            // still fit (the canvas gives its rows and folder boxes the room
            // first); its error under it.
            let mut edit = typing.edit.clone();
            edit.set_scroll(scroll(Target::Typed));
            screen.typed = Some(TypedPath {
                edit,
                hint: "(type or paste a path; Enter uses it, Esc cancels)".to_owned(),
            });
            if let Some(error) = &typing.error {
                screen.lines.insert(
                    0,
                    Line {
                        text: error.clone(),
                        tone: Tone::Error,
                        code: None,
                    },
                );
            }
        }
        Some(screen)
    }

    /// Enter down with no typed path: the screen's default button, when
    /// enabled, is pressed (the mode screen's Live after a saved Live); it acts when Enter
    /// comes up ([`Self::release_key`]), as
    /// the client's does (key-down presses the focused or default button,
    /// key-up acts on the pressed one).
    fn arm_default(&mut self) -> LauncherAction {
        let button = self
            .machine
            .as_ref()
            .and_then(Machine::screen)
            .and_then(|s| s.buttons.into_iter().find(|b| b.default && b.enabled))
            .map(|b| b.button);
        match button {
            Some(button) => {
                self.pressed = Some(Target::Button(button));
                LauncherAction::Redraw
            }
            None => LauncherAction::Stay,
        }
    }

    /// Enter up: the pressed control acts.
    fn release_key(&mut self) -> LauncherAction {
        match self.pressed.take() {
            Some(target) => self.fire(target),
            None => LauncherAction::Stay,
        }
    }

    /// The control at physical `(x, y)` in the last frame drawn.
    fn target_at(&self, x: f32, y: f32) -> Option<Target> {
        let frame = self.frame.as_ref()?;
        let lx = logical(x, frame.width(), LOGICAL_W)?;
        let ly = logical(y, frame.height(), LOGICAL_H)?;
        hit_at(&self.hits, lx, ly)
    }

    /// The control's event.
    fn fire(&mut self, target: Target) -> LauncherAction {
        match target {
            Target::Button(button) => self.send(Event::Press(button)),
            Target::Check(check) => self.send(Event::Toggle(check)),
            Target::Choice(choice) => self.send(Event::Choose(choice)),
            Target::Field(field) => self.send(Event::Focus(field)),
            Target::Typed => LauncherAction::Stay,
        }
    }

    /// The primary button down (`extend`: Shift, or a
    /// drag) or `double`-clicked at physical `x` in the text of `target`:
    /// the caret goes to the nearer character edge, extending the
    /// selection; a double-click selects the word there.
    fn text_click(&mut self, target: Target, x: f32, extend: bool, double: bool) -> LauncherAction {
        let Some(at) = self
            .hits
            .iter()
            .find(|h| h.target == target)
            .and_then(|h| h.text)
        else {
            return LauncherAction::Stay;
        };
        let Some(lx) = self
            .frame
            .as_ref()
            .and_then(|f| logical(x, f.width(), LOGICAL_W))
        else {
            return LauncherAction::Stay;
        };
        let text = match target {
            Target::Typed => self.typing.as_ref().map(|t| t.edit.text().to_owned()),
            Target::Field(field) => self
                .machine
                .as_ref()
                .and_then(Machine::screen)
                .and_then(|s| s.fields.into_iter().find(|f| f.field == field))
                .map(|f| f.text),
            _ => None,
        }
        .unwrap_or_default();
        let n = char_at(
            &mut self.painter,
            &text,
            lx.saturating_add(at.scroll).saturating_sub(at.l),
        );
        let op = if double {
            EditOp::SelectWord(n)
        } else {
            EditOp::Click { at: n, extend }
        };
        match target {
            Target::Typed => {
                if let Some(typing) = self.typing.as_mut() {
                    typing.edit.apply(&op);
                }
                LauncherAction::Redraw
            }
            _ => stronger(LauncherAction::Redraw, self.send(Event::Edit(op))),
        }
    }

    /// The primary button down at `(x, y)`: the control under it is drawn
    /// pressed; nothing acts yet. A typed-path prompt open on this screen
    /// closes, as Esc closes it. Down in a text (the prompt's, a field's, which
    /// takes the focus), the caret goes there ([`Self::text_click`]) and a drag
    /// selects.
    fn press(&mut self, x: f32, y: f32, shift: bool, double: bool) -> LauncherAction {
        if let Some(target @ (Target::Typed | Target::Field(_))) = self.target_at(x, y) {
            let focus = match target {
                Target::Field(field) => self.send(Event::Focus(field)),
                _ => LauncherAction::Stay,
            };
            self.dragging = Some(target);
            return stronger(focus, self.text_click(target, x, shift, double));
        }
        let had_prompt = self.typing.take().is_some();
        self.pressed = self.target_at(x, y);
        if self.pressed.is_some() || had_prompt {
            LauncherAction::Redraw
        } else {
            LauncherAction::Stay
        }
    }

    /// The primary button up at `(x, y)`: the control acts when it is the
    /// one pressed; released anywhere else, nothing acts. The client keeps the
    /// pressed look while the pointer is dragged off before release; so does
    /// Eden.
    fn release(&mut self, x: f32, y: f32) -> LauncherAction {
        if self.dragging.take().is_some() {
            return LauncherAction::Redraw;
        }
        let Some(pressed) = self.pressed.take() else {
            return LauncherAction::Stay;
        };
        if self.target_at(x, y) == Some(pressed) {
            stronger(LauncherAction::Redraw, self.fire(pressed))
        } else {
            LauncherAction::Redraw
        }
    }

    /// The pointer moved: the hovered control (a text button's underline).
    fn hover(&mut self, x: f32, y: f32) -> LauncherAction {
        if let Some(target) = self.dragging {
            return self.text_click(target, x, true, false);
        }
        let hovered = self.target_at(x, y);
        if hovered == self.hovered {
            LauncherAction::Stay
        } else {
            self.hovered = hovered;
            LauncherAction::Redraw
        }
    }

    /// Whether a text takes the keys (the typed path, or
    /// the Servers screen's focused field): only then does the caret blink.
    fn editing(&self) -> bool {
        self.typing.is_some()
            || self
                .machine
                .as_ref()
                .and_then(Machine::screen)
                .is_some_and(|s| s.fields.iter().any(|f| f.focused))
    }

    /// The blink's half at `now`: shown for one period from the last key or
    /// press, then hidden for one, and so on; never hidden without a blink.
    fn caret_hidden_at(&self, now: Instant) -> bool {
        self.blink.is_some_and(|period| {
            let periods = now
                .saturating_duration_since(self.blink_from)
                .as_millis()
                .checked_div(period.as_millis().max(1))
                .unwrap_or(0);
            periods.checked_rem(2) == Some(1)
        })
    }

    /// How long from `now` until the blink next changes half, while a text
    /// is edited.
    fn blink_wake(&self, now: Instant) -> Option<Duration> {
        let period = self.blink.filter(|_| self.editing())?.as_millis().max(1);
        let elapsed = now.saturating_duration_since(self.blink_from).as_millis();
        let left = period.saturating_sub(elapsed.checked_rem(period).unwrap_or(0));
        Some(Duration::from_millis(
            u64::try_from(left).unwrap_or(u64::MAX),
        ))
    }

    /// The toast's line in a strip at the bottom,
    /// in a system message's colour, for its time (assumed: the strip, no
    /// fade).
    fn draw_toast(&mut self, canvas: &mut Canvas, now: Instant) {
        use eden_ui::canvas::{Argb, Rect, text_flags};
        let Some((line, at, hold)) = self.toast.as_ref() else {
            return;
        };
        if now.saturating_duration_since(*at) >= *hold {
            return;
        }
        let strip = Rect::new(
            0,
            LOGICAL_H.saturating_sub(28),
            LOGICAL_W,
            LOGICAL_H.saturating_sub(4),
        );
        canvas.fill(Argb(TOAST_BACKING), strip);
        self.painter.draw(
            canvas,
            Argb(eden_client::chat::CommType::Global.message_colour()),
            strip,
            text_flags::CENTRE | text_flags::VCENTRE,
            line,
        );
    }

    /// A redraw (and the toast gone) once it is old.
    fn toast_tick(&mut self, now: Instant) -> LauncherAction {
        match &self.toast {
            Some((_, at, hold)) if now.saturating_duration_since(*at) >= *hold => {
                self.toast = None;
                LauncherAction::Redraw
            }
            _ => LauncherAction::Stay,
        }
    }

    /// How soon the shown toast is old.
    fn toast_wake(&self, now: Instant) -> Option<Duration> {
        self.toast
            .as_ref()
            .map(|(_, at, hold)| hold.saturating_sub(now.saturating_duration_since(*at)))
    }

    /// The phone's Back at `now` on a screen with nothing behind it: the
    /// first press shows its text, the second in time ends Eden. The text is
    /// English, as all of the launcher's.
    fn back_exit(&mut self, now: Instant) -> LauncherAction {
        if self.back.press(now) {
            return LauncherAction::Exit;
        }
        let line = again_text(eden_client::ui_strings::Language::ENGLISH);
        self.toast = Some((line, now, AGAIN_WITHIN));
        LauncherAction::Redraw
    }

    /// A redraw when the blink changed half since the last frame.
    fn blink_tick(&self, now: Instant) -> LauncherAction {
        if self.editing() && self.caret_hidden_at(now) != self.caret_hidden {
            LauncherAction::Redraw
        } else {
            LauncherAction::Stay
        }
    }
}

/// A physical coordinate in a frame `size` device pixels wide, in the
/// `span`-wide logical space; `None` outside it.
fn logical(at: f32, size: u32, span: u32) -> Option<u32> {
    if size == 0 || !at.is_finite() || at < 0.0 {
        return None;
    }
    let scaled = (f64::from(at) * f64::from(span) / f64::from(size)).floor();
    if scaled >= f64::from(span) {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "non-negative, finite, below `span` (checked)"
    )]
    let v = scaled as u32;
    Some(v)
}

/// The canvas DPI for a window scale factor (96 = 100 %), within 1×–10×.
fn dpi_of(scale: f64) -> u32 {
    let dpi = (scale * 96.0).round();
    if dpi.is_finite() && (96.0..=960.0).contains(&dpi) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "in 96..=960 (checked)"
        )]
        let dpi = dpi as u32;
        dpi
    } else {
        96
    }
}

impl<R: Runners> LauncherHandler for Wiring<R> {
    fn opened(&mut self) -> LauncherAction {
        if self.continuing.is_some() {
            self.continuing = Some(Instant::now());
        }
        std::mem::replace(&mut self.first, LauncherAction::Stay)
    }

    fn draw(&mut self, scale: f64) -> LauncherFrame<'_> {
        self.refresh_art();
        if let Some(screen) = self.screen() {
            self.caret_hidden = self.caret_hidden_at(Instant::now());
            self.continuing_drawn = self.continue_left(Instant::now()).unwrap_or(0);
            let ui = Interaction {
                pressed: self.pressed,
                hovered: self.hovered,
                caret_hidden: self.caret_hidden,
            };
            let (mut canvas, hits) = draw_screen_interactive(
                &screen,
                self.art.as_ref(),
                &mut self.painter,
                dpi_of(scale),
                ui,
            );
            self.draw_toast(&mut canvas, Instant::now());
            self.frame = Some(canvas);
            self.hits = hits;
        }
        match &self.frame {
            Some(c) => LauncherFrame {
                width: c.width(),
                height: c.height(),
                rgba: c.rgba(),
            },
            None => LauncherFrame {
                width: 0,
                height: 0,
                rgba: &[],
            },
        }
    }

    fn input(&mut self, input: LauncherInput) -> LauncherAction {
        if self.touched(&input) {
            return stronger(LauncherAction::Redraw, self.input(input));
        }
        // A volume key in the held start's window: the pre-flight's Cancel
        // (the launcher shows, as Shift held at start).
        if let (LauncherInput::Key(key), Some(at)) = (&input, self.held_preflight)
            && eden_platform::start_key_shows_launcher(*key, at.elapsed())
        {
            self.held_preflight = None;
            return self.send(Event::Press(Button::Cancel));
        }
        // A texture pack dropped on the
        // launcher is installed as a drop on the game window installs it.
        // And its line shows at the bottom (the
        // game's chat line; the launcher's text is English).
        if let LauncherInput::FileDropped(path) = input {
            let refused = crate::options::lists::install_dropped(std::slice::from_ref(&path));
            let line = crate::options::lists::drop_line(
                eden_client::ui_strings::Language::ENGLISH,
                &path,
                &refused,
            );
            self.toast = Some((line, Instant::now(), TOAST_SECS));
            return LauncherAction::Redraw;
        }
        // A key or a press shows the caret and restarts
        // the blink (the next frame draws it shown).
        if !matches!(
            input,
            LauncherInput::PointerMoved { .. }
                | LauncherInput::PointerReleased { .. }
                | LauncherInput::KeyReleased(_)
        ) {
            self.blink_from = Instant::now();
        }
        if let Some(typing) = self.typing.as_mut() {
            match input {
                LauncherInput::Text(text) => {
                    typing.edit.insert(&text);
                    return LauncherAction::Redraw;
                }
                LauncherInput::Key(LauncherKey::Escape | LauncherKey::Back) => {
                    self.typing = None;
                    return LauncherAction::Redraw;
                }
                LauncherInput::Key(LauncherKey::Enter) => return self.typed(),
                LauncherInput::Key(key) => {
                    let selected = typing.edit.selected().to_owned();
                    if let Some(op) = edit_op(key, &selected, &mut self.runners) {
                        typing.edit.apply(&op);
                    }
                    return LauncherAction::Redraw;
                }
                LauncherInput::KeyReleased(_)
                | LauncherInput::FileDropped(_)
                | LauncherInput::PointerMoved { .. }
                | LauncherInput::PointerPressed { .. }
                | LauncherInput::PointerReleased { .. } => {}
            }
        }
        if let LauncherInput::Key(LauncherKey::Back) = input {
            let screen = self.machine.as_ref().and_then(Machine::screen);
            return match super::back::back_does(screen.as_ref()) {
                BackDoes::Press(button) => {
                    self.held_preflight = None;
                    self.send(Event::Press(button))
                }
                BackDoes::Exit => self.back_exit(Instant::now()),
                BackDoes::Nothing => LauncherAction::Stay,
            };
        }
        // The Servers screen's focused field takes the
        // typing (the machine ignores it on any other screen).
        if self
            .machine
            .as_ref()
            .and_then(Machine::screen)
            .is_some_and(|s| !s.fields.is_empty())
        {
            match input {
                LauncherInput::Text(text) => return self.send(Event::Typed(text)),
                LauncherInput::Key(key)
                    if !matches!(key, LauncherKey::Enter | LauncherKey::Escape) =>
                {
                    return self.edit_field(key);
                }
                _ => {}
            }
        }
        match input {
            LauncherInput::PointerMoved { x, y } => self.hover(x, y),
            LauncherInput::PointerPressed {
                x,
                y,
                shift,
                double,
            } => self.press(x, y, shift, double),
            LauncherInput::PointerReleased { x, y } => self.release(x, y),
            LauncherInput::Key(LauncherKey::Enter) => self.arm_default(),
            LauncherInput::KeyReleased(LauncherKey::Enter) => self.release_key(),
            _ => LauncherAction::Stay,
        }
    }

    #[cfg(target_os = "android")]
    fn gpu_presenter(
        &mut self,
        window: std::sync::Arc<eden_platform::WindowTarget>,
        extent: [u32; 2],
    ) -> Option<Result<Box<dyn eden_platform::FramePresenter>, String>> {
        Some(
            super::gpu_present::GpuLauncher::new(window, extent)
                .map(|p| -> Box<dyn eden_platform::FramePresenter> { Box::new(p) }),
        )
    }

    fn text_input(&self) -> bool {
        self.editing()
    }

    fn take_game(&mut self) -> Result<GameStart, String> {
        let game_dat = self
            .machine
            .as_ref()
            .and_then(|m| m.profile().game_dat.clone());
        self.session_mark = self.runners.session_mark();
        crate::start_clock::lap("launcher's last frame");
        match self.pending.take() {
            Some(Pending::Explorer) => self.runners.explorer(game_dat),
            Some(Pending::Live(pick)) => self.runners.live(pick, game_dat),
            None => Err("no game was asked for".to_owned()),
        }
    }

    fn game_failed(&mut self, reason: &str) -> LauncherAction {
        crate::report(&format_args!("launcher: the game did not start: {reason}"));
        self.send(Event::StartFailed(Problem {
            code: code::SESSION_ERROR,
            message: sentence(reason),
        }))
    }

    fn game_presented(&mut self) -> LauncherAction {
        if let Some(line) = crate::start_clock::finish("first frame") {
            crate::report(&format_args!("{line}"));
        }
        self.send(Event::GameWindowPresented)
    }

    fn away(&mut self, away: bool) {
        super::crash::away(away);
    }

    /// The session's end: the problem screen when it failed (the platform's error, or an
    /// ending recorded in `eden-exit.log` during it), else Eden ends.
    fn game_ended(&mut self, failure: Option<&str>) -> LauncherAction {
        let mark = self.session_mark;
        let failure = failure
            .map(str::to_owned)
            .or_else(|| self.runners.session_failure(mark));
        let Some(message) = failure else {
            return LauncherAction::Exit;
        };
        let problem = Problem {
            code: code::SESSION_ERROR,
            message,
        };
        // A window that ended before its first present is a failed start.
        let starting = self
            .machine
            .as_ref()
            .and_then(Machine::screen)
            .is_some_and(|s| s.id == eden_client::setup::machine::ScreenId::Starting);
        self.send(if starting {
            Event::StartFailed(problem)
        } else {
            Event::SessionFailed(problem)
        });
        if self.machine.as_ref().and_then(Machine::screen).is_some() {
            LauncherAction::Redraw
        } else {
            LauncherAction::Exit
        }
    }

    #[cfg(target_os = "macos")]
    fn macos_loop_ended(&mut self) {
        crate::exit_log::record(&format_args!("exit (macOS event loop ended)"));
        super::crash::orderly_exit();
    }

    fn close_requested(&mut self) -> LauncherAction {
        LauncherAction::Exit
    }

    /// The port's progress and outcome into the machine;
    /// the download's.
    fn background(&mut self) -> LauncherAction {
        let blink = stronger(
            self.blink_tick(Instant::now()),
            self.toast_tick(Instant::now()),
        );
        let blink = stronger(blink, self.continue_tick(Instant::now()));
        let mut blink = stronger(blink, self.release_preflight(Instant::now()));
        let fetched = self.exe_job.as_mut().and_then(|f| f.job.poll());
        if let Some(fetched) = fetched
            && let Some(ExeFetch {
                cancelled, then, ..
            }) = self.exe_job.take()
        {
            if cancelled {
                return match then {
                    Some(request) => stronger(blink, self.carry_out_all(vec![request])),
                    None => blink,
                };
            }
            let root = self.root().map(|(root, _)| root);
            let event = match fetched {
                Ok((id, bytes)) => root
                    .and_then(|root| crate::game_exe::store(id, &bytes, &root))
                    .and_then(|path| super::found_exe(&path))
                    .map_or_else(
                        || {
                            Event::JobFailed(Problem {
                                code: code::NO_GAME_EXE,
                                message: "The game program could not be saved.".to_owned(),
                            })
                        },
                        Event::ExeReady,
                    ),
                Err(problem) => Event::JobFailed(problem),
            };
            return stronger(blink, self.send(event));
        }
        blink = stronger(blink, self.poll_check());
        if let Some(job) = self.download.as_mut() {
            let updates = job.poll();
            if job.is_finished() {
                self.download = None;
            }
            let filled = updates.iter().any(|u| {
                matches!(
                    u,
                    DownloadUpdate::Finished(
                        DownloadOutcome::Filled { .. } | DownloadOutcome::Repaired(_)
                    )
                )
            });
            for update in &updates {
                if let DownloadUpdate::Finished(outcome) = update {
                    report_download(outcome);
                }
            }
            // The progress in bytes on the meter's own tick, so the screen moves steadily
            // whatever the files' sizes.
            let events = match self.meter.as_mut() {
                Some(meter) => meter.events(&updates, Instant::now()),
                None if self.repairing => updates
                    .iter()
                    .filter_map(DownloadUpdate::repair_event)
                    .collect(),
                None => updates.iter().filter_map(DownloadUpdate::event).collect(),
            };
            if self.download.is_none() {
                self.meter = None;
            }
            let mut action = blink;
            for event in events {
                action = stronger(action, self.send(event));
            }
            // The game program came first in the download: a profile without one takes the
            // container's (the Gw.exe screen it would show next takes it and goes on).
            if filled && let Some(exe) = self.container_exe_missing() {
                action = stronger(action, self.send(Event::ExeReady(exe)));
            }
            return action;
        }
        let Some(job) = self.port.as_mut() else {
            return blink;
        };
        let updates = job.poll();
        if job.is_finished() {
            self.port = None;
        }
        let mut action = blink;
        for update in updates {
            if let PortUpdate::Finished(outcome) = &update {
                report_port(outcome);
            }
            if let Some(event) = update.event() {
                action = stronger(action, self.send(event));
            }
        }
        action
    }

    /// The port's poll, and the blink's next change while
    /// a text is edited; whichever comes first.
    fn background_wake(&self) -> Option<std::time::Duration> {
        let held = self
            .held_preflight
            .map(|at| eden_platform::START_KEY_WINDOW.saturating_sub(at.elapsed()))
            .or(self.continuing.map(|_| CONTINUE_POLL));
        let port = (self.port.is_some()
            || self.download.is_some()
            || self.check.is_some()
            || self.exe_job.is_some())
        .then(|| std::time::Duration::from_millis(PORT_POLL_MS));
        let port = match (port, held) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let blink = match (
            self.blink_wake(Instant::now()),
            self.toast_wake(Instant::now()),
        ) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        match (port, blink) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}

/// How long the crash report waits before it continues by itself.
const CONTINUE_AFTER: Duration = Duration::from_secs(10);
/// How often its seconds are looked at.
const CONTINUE_POLL: Duration = Duration::from_millis(200);
/// How long a dropped pack's line shows.
const TOAST_SECS: Duration = Duration::from_secs(3);
/// The strip behind its line, ARGB (assumed).
const TOAST_BACKING: u32 = 0xC000_0000;

/// How often the window polls a running port.
const PORT_POLL_MS: u64 = 100;

/// The launcher's pick, for a press of Live or Download in this
/// window or a saved skip-launcher Live. The tree's one non-test `LauncherPick::from_launcher_window` call
/// (the live-dial check).
fn launcher_pick() -> LauncherPick {
    LauncherPick::from_launcher_window()
}

/// A stopped download, on stdout and in the run log.
fn report_download(outcome: &DownloadOutcome) {
    match outcome {
        DownloadOutcome::Filled {
            assets,
            already_held,
            not_served,
        } => crate::report(&format_args!(
            "launcher: game data downloaded: {assets} files, {already_held} already held, \
             {not_served} not served"
        )),
        DownloadOutcome::Repaired(counts) => crate::report(&format_args!(
            "launcher: game data repaired: {} damaged files replaced, {} not, {} missing \
             downloaded, {} not served",
            counts.repaired, counts.still_damaged, counts.downloaded, counts.not_served
        )),
        DownloadOutcome::Paused { done } => crate::report(&format_args!(
            "launcher: the download paused after {done} files"
        )),
        DownloadOutcome::Failed(problem) => crate::report(&format_args!(
            "launcher: the download failed: EDEN-{} {}",
            problem.code, problem.message
        )),
    }
}

/// A finished port, on stdout and in the run log.
fn report_port(outcome: &PortOutcome) {
    match outcome {
        PortOutcome::Ported {
            records,
            ingested,
            already_held,
            failed,
            source_deleted,
        } => {
            crate::report(&format_args!(
                "launcher: Gw.dat ported: {records} files, {ingested} written, {already_held} \
                 already held, {failed} failed"
            ));
            match source_deleted {
                Some(Ok(())) => {
                    crate::report(&format_args!("launcher: the source Gw.dat was deleted"));
                }
                Some(Err(why)) => crate::report(&format_args!(
                    "launcher: the source Gw.dat was not deleted ({why})"
                )),
                None => {}
            }
        }
        PortOutcome::Cancelled { done, total } => crate::report(&format_args!(
            "launcher: the port stopped after {done} of {total} files"
        )),
        PortOutcome::Failed(problem) => crate::report(&format_args!(
            "launcher: the port failed: EDEN-{} {}",
            problem.code, problem.message
        )),
    }
}

/// `reason` as the problem screen shows it: a capital first letter and a
/// closing full stop (the reasons are written as log lines).
fn sentence(reason: &str) -> String {
    let reason = reason.trim();
    let mut chars = reason.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out: String = first.to_uppercase().chain(chars).collect();
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests;
