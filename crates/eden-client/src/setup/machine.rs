//! The launcher's state machine, the home screen–the problem screen + the import screen, as
//! `(state, event) → (state, requests)`.
//!
//! Pure: no I/O, no drawing, no clock. [`Machine::start`] takes the
//! facts of this start ([`Startup`]: the run marker, the profile or its
//! absence, the game executable builds found, `NEWEST_KNOWN_BUILD`, folder probes and
//! sizes) as plain data; [`Machine::step`] takes one [`Event`] and returns
//! the next machine and the [`Request`]s it emits. A request is only a value:
//! the composition root (`eden-cli`'s `launcher`) carries it out, and answers
//! with further events (a folder picked, a job's progress, the pre-flight's
//! findings, the game window's first present).
//!
//! [`Machine::screen`] is the view model `eden_ui::canvas` draws (its
//! `Screen`: an id, texts, folder boxes, choices, check boxes, a progress
//! fraction and the buttons with their enabled state). **A press, a tick or a
//! choice the current screen does not show enabled is ignored**, so what is
//! drawn and what is accepted cannot disagree; the `5116` and `4504` rules
//! below are carried by that one check.
//!
//! # The rules, and where each is decided
//!
//! | Rule | Here |
//! |---|---|
//! | developer switches skip the launcher | [`Machine::start`]: [`Request::BypassLauncher`], no window |
//! | a run marker opens the problem screen first | [`Machine::start`]: `5108`, or `5112` when it names the graphics step |
//! | no valid settings, or Shift, always shows the launcher | [`Machine::start`] |
//! | "skip launcher" goes to the pre-flight screen and starts if everything passes | [`Machine::start`], [`Event::PreflightDone`] |
//! | The welcome screen install / portable; the import screen import | `Welcome`, `Import` |
//! | The folders screen's **two** boxes, settings folder and game-data folder | `Folders` |
//! | `4503` refuses a folder; `4504` is a state; `5117` warns once | `Folders` notes |
//! | changing the game-data folder writes `[paths] container` and nothing else | [`Machine::step`] on [`Event::FolderPicked`] |
//! | The game-files screen shows each build and the ceiling; `5116` above it | `GameFiles` |
//! | The data-source screen records one of three sources as `[data] source` | `DataSource` |
//! | The port screen's delete box exists, **default off** | `PortGameDat` |
//! | `5116`: Live disabled, Explorer enabled | `Mode` |
//! | `4504`: Play enabled, **no container writer request, ever** | [`Request::is_container_writer`] buttons are disabled |
//! | The home screen → Settings: Reset Eden settings, Clear cache | `Settings` |
//! | the game window is made while the launcher shows, then it closes | `Starting` |
//! | "Container, then Gw.dat" is preselected | `GameFiles` Next, `DataSource` |
//! | "Eden's container" also with no container yet, when there is an archive to port and the folder is writable; the port screen ports into a new one. No archive and no container: not choosable, with its reason, and no Next | `container_choosable`, `view_data_source` |
//! | only the container alone goes through the port screen / the download screen, also from Settings when no container is there yet, back to Settings after | `after_source`, `after_data` |
//! | the first run ends on the mode screen: the account-folders screen's OK runs the pre-flight | `AccountFolders` |
//! | no archive and no container: the data-source screen's "Eden's container" downloads into a new one (writable folder), and the home screen offers "Download game data"; the download screen shows "Downloading game data", the game data folder and the bar (at its start until the total lands, then the bytes held of a full container's); Pause, then Resume | `container_choosable`, `view_home`, `view_download` |
//! | Check / repair data: every stored file read back (Stop leaves the data as it was), then the missing and the damaged ones downloaded, then a result that stays until OK | `CheckRepair`, `view_check` |
//! | Settings → "Game files..." → the game-files screen → the data-source screen → Settings | `Settings`, `after_source` |
//! | a saved skip-launcher choice, Live or Explorer, starts at once | `preflight_done` |
//!
//! The catalogue's findings (`setup::catalogue`, `setup::preflight`) arrive in
//! [`Event::PreflightDone`] with their own texts; the lines these screens draw themselves (the
//! game-files screen's and the mode screen's `5116`, the acquire-exe screen's `5402`, `4504`) are
//! written here.

use std::path::Path;

use super::line_edit::LineEdit;
use crate::image::RepairCounts;
mod facts;
mod jobs;
mod messages;
mod press;
mod screen;
mod servers;
mod views;
mod wording;

#[cfg(test)]
mod tests;

/// `[data] source` (the data-source screen): the type, so a [`Setting::DataSource`] is
/// what `Settings::set_data_source` takes.
pub use super::settings::DataSource;
pub use facts::*;
pub use messages::*;
pub use screen::*;
pub use servers::*;
pub use wording::human_bytes;
use wording::{
    checked_lines, download_count_line, grouped, port_count_line, progress_of, repair_count,
    repair_lines,
};

/// The progress line's full scale: its data is `0..=0x1000`.
pub const PROGRESS_FULL: u16 = 0x1000;

/// The codes these screens show.
pub mod code {
    /// The game executable was not found from any source.
    pub const NO_GAME_EXE: u16 = 5402;
    /// A folder failed the create+delete probe.
    pub const NOT_WRITABLE: u16 = 4503;
    /// The game data opens but is read-only (a state).
    pub const READ_ONLY_GAME_DATA: u16 = 4504;
    /// The run marker of the last start is still there.
    pub const UNEXPECTED_EXIT: u16 = 5108;
    /// The session, or a step before it, returned an error.
    pub const SESSION_ERROR: u16 = 5109;
    /// The run marker names the graphics step.
    pub const GRAPHICS_STEP: u16 = 5112;
    /// The game executable build is above `NEWEST_KNOWN_BUILD`.
    pub const ABOVE_CEILING: u16 = 5116;
    /// A portable profile's game-data folder lies outside the Eden folder.
    pub const OUTSIDE_EDEN_FOLDER: u16 = 5117;
    /// The archive would not open because another program holds
    /// it (sharing violation).
    pub const GAME_DAT_LOCKED: u16 = 4501;
    /// The container's writer is already taken.
    pub const WRITER_TAKEN: u16 = 4502;
    /// No archive at the path.
    pub const NO_GAME_DAT: u16 = 5102;
    /// Free space below what the download still needs
    /// (the insufficient disk at start).
    pub const NO_SPACE: u16 = 5106;
    /// The file is not a readable game archive (or names
    /// no dependency table, so the container could not use it).
    pub const NOT_AN_ARCHIVE: u16 = 2501;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Shown(ScreenId),
    /// A developer switch: no launcher window.
    Bypassed,
    /// The launcher window closed; the session runs.
    Closed,
    /// The process is ending.
    Exited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobKind {
    Port,
    Download,
    /// The stored files read back.
    Check,
    /// The missing and the damaged files downloaded.
    Repair,
    Exe,
}

/// Check / repair data, from its press to the result's OK.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CheckRun {
    /// Stop was pressed; the check has not answered yet.
    stopping: bool,
    /// The check's result.
    files: Option<CheckedFiles>,
    /// How the repair ended; none when it has not, or never began.
    repair: Option<RepairEnd>,
}

/// How the repair ended.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RepairEnd {
    Done(RepairCounts),
    /// Stop, after `done` of `total` files (0: not known yet).
    Stopped {
        done: u64,
        total: u64,
    },
    Failed {
        problem: Problem,
        done: u64,
        total: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Job {
    kind: JobKind,
    progress: u16,
    /// The last [`Event::Progress`]'s units, for the count line.
    done: u64,
    total: u64,
    /// The last [`Event::Speed`], for the count line.
    speed: Option<u64>,
}

/// Where the problem screen came from, which decides its fixes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProblemContext {
    /// The run marker of the last start.
    Marker,
    /// Before the session (pre-flight, a job, the game window).
    BeforeSession,
    /// The session ended in an error.
    AfterSession,
}

/// The launcher's state. See the module docs.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent machine latches")]
pub struct Machine {
    phase: Phase,
    eden_version: String,
    newest_known_build: u32,
    developer: bool,
    defaults: Defaults,
    earlier_eden: Option<EarlierEden>,
    import_ticks: Vec<bool>,
    detected: Vec<DetectedInstall>,
    selected: Option<usize>,
    /// The profile being set up (first run) or in use.
    profile: ProfileFacts,
    /// `false` until the account-folders screen's OK on a first run.
    configured: bool,
    /// The folders screen / the import screen reached from Settings.
    editing: bool,
    /// `true` once the game-data folder was picked by hand.
    container_picked: bool,
    folder_notes: Vec<(FolderKind, Line)>,
    free_bytes: Option<u64>,
    delete_source: bool,
    /// The download screen was opened from the home screen, and returns there.
    download_from_home: bool,
    /// The download screen's download was paused (Download reads Resume).
    download_paused: bool,
    skip_tick: bool,
    job: Option<Job>,
    check: CheckRun,
    problem: Option<(Problem, ProblemContext)>,
    warnings: Vec<Line>,
    note: Option<Line>,
    auto_mode: Option<Mode>,
    /// Shift was held at the start: no skip-launcher start, after the marker report either.
    shift_held: bool,
    /// The screens behind the one showing, for Back: every screen with a
    /// previous screen has Back.
    history: Vec<ScreenId>,
    /// The welcome screen's pick was made once: pressing the same kind again after Back
    /// keeps the folders already chosen.
    kind_chosen: bool,
    /// The Servers screen's fields, and the field that takes the typing.
    servers: ServersForm,
    servers_focus: Option<Field>,
    /// The caret and selection of the field last
    /// edited (not the key), while its text is unchanged from outside.
    servers_edit: Option<(Field, LineEdit)>,
    /// `[servers]` as last read or written: what the screen opens with.
    servers_saved: ServersForm,
}

impl Machine {
    /// The first state of this start, and the requests it emits.
    pub fn start(startup: Startup) -> (Self, Vec<Request>) {
        let Startup {
            eden_version,
            newest_known_build,
            developer_switch,
            shift_held,
            developer,
            run_marker,
            profile,
            defaults,
            earlier_eden,
            detected,
        } = startup;
        let configured = profile.is_some();
        // A profile saved without an archive keeps "None" on the game-files screen.
        let without_archive = profile.as_ref().is_some_and(|p| p.game_dat.is_none());
        let profile = profile
            .unwrap_or_else(|| ProfileFacts::defaults(SetupKind::Install, &defaults.install_root));
        let import_ticks = earlier_eden
            .as_ref()
            .map_or_default(|e| e.files.iter().map(|f| f.ticked).collect());
        let selected = (!detected.is_empty() && !without_archive).then_some(0);
        let skip_tick = profile.skip_launcher.is_some();
        let mut machine = Self {
            phase: Phase::Shown(ScreenId::Welcome),
            eden_version,
            newest_known_build,
            developer,
            defaults,
            earlier_eden,
            import_ticks,
            detected,
            selected,
            profile,
            configured,
            editing: false,
            container_picked: false,
            folder_notes: Vec::new(),
            free_bytes: None,
            delete_source: false,
            download_from_home: false,
            download_paused: false,
            skip_tick,
            job: None,
            check: CheckRun::default(),
            problem: None,
            warnings: Vec::new(),
            note: None,
            auto_mode: None,
            shift_held,
            history: Vec::new(),
            kind_chosen: false,
            servers: ServersForm::default(),
            servers_focus: None,
            servers_edit: None,
            servers_saved: ServersForm::default(),
        };
        let mut out = Vec::new();
        // A developer switch wins over the run marker, so that scripts behave
        // the same with one.
        if let Some(switch) = developer_switch {
            machine.phase = Phase::Bypassed;
            out.push(Request::BypassLauncher { switch });
            return (machine, out);
        }
        if let Some(marker) = run_marker {
            let problem = match marker {
                RunMarker::Crashed { last_exit } => Problem {
                    code: code::UNEXPECTED_EXIT,
                    message: match last_exit {
                        Some(line) => format!("Eden closed unexpectedly last time: {line}"),
                        None => "Eden closed unexpectedly last time.".to_owned(),
                    },
                },
                RunMarker::GraphicsStep => Problem {
                    code: code::GRAPHICS_STEP,
                    message: "The graphics driver stopped Eden while it was starting, last time."
                        .to_owned(),
                },
            };
            machine.show_problem(problem, ProblemContext::Marker);
            return (machine, out);
        }
        machine.begin(shift_held, &mut out);
        (machine, out)
    }

    /// Where a start goes once the problem screen's marker report is out of the way.
    fn begin(&mut self, shift_held: bool, out: &mut Vec<Request>) {
        if !self.configured {
            self.phase = Phase::Shown(ScreenId::Welcome);
        } else if let (Some(mode), false) = (self.profile.skip_launcher, shift_held) {
            self.auto_mode = Some(mode);
            self.phase = Phase::Shown(ScreenId::Preflight);
            out.push(Request::RunPreflight);
        } else {
            self.phase = Phase::Shown(ScreenId::Home);
        }
    }

    /// One event: the next machine and the requests it emits.
    pub fn step(mut self, event: Event) -> (Self, Vec<Request>) {
        let mut out = Vec::new();
        self.apply(event, &mut out);
        (self, out)
    }

    /// The screen showing, or `None` when no launcher window shows
    /// (bypassed, closed after the game window's present, or exiting).
    pub fn screen(&self) -> Option<Screen> {
        match self.phase {
            Phase::Shown(id) => Some(self.build(id)),
            Phase::Bypassed | Phase::Closed | Phase::Exited => None,
        }
    }

    /// This machine with `[servers]` as the settings have it
    /// ([`ServersForm::from_settings`]): what the Servers screen opens with.
    #[must_use]
    pub fn with_servers(mut self, form: ServersForm) -> Self {
        self.servers = form.clone();
        self.servers_saved = form;
        self
    }

    /// The profile as set up so far.
    pub fn profile(&self) -> &ProfileFacts {
        &self.profile
    }

    fn current(&self) -> Option<ScreenId> {
        match self.phase {
            Phase::Shown(id) => Some(id),
            _ => None,
        }
    }

    /// Shows `id`, keeping Back's history:
    /// The home screen and the passing screens (the pre-flight screen, the mode screen, the problem
    /// screen, Starting) clear it;
    /// a screen already in it is returned to (it and what follows are
    /// dropped, so finishing an edit from Settings lands on Settings with
    /// The home screen behind it); otherwise the screen being left is remembered, unless
    /// it is a passing one, which Back never returns to.
    fn go(&mut self, id: ScreenId) {
        if let Some(from) = self.current()
            && from != id
        {
            if id == ScreenId::Home || is_passing(id) {
                self.history.clear();
            } else if let Some(at) = self.history.iter().rposition(|h| *h == id) {
                self.history.truncate(at);
            } else if !is_passing(from) {
                self.history.push(from);
            }
        }
        self.phase = Phase::Shown(id);
        self.note = None;
    }

    /// Back: the screen behind this one, with every choice made on it kept
    /// (they live in the machine, not in the screen); from Settings or the mode screen
    /// with nothing behind, the home screen.
    fn back(&mut self, id: ScreenId) {
        if let Some(prev) = self.history.pop() {
            if matches!(prev, ScreenId::Settings | ScreenId::Home) {
                self.editing = false;
            }
            self.phase = Phase::Shown(prev);
            self.note = None;
        } else if matches!(id, ScreenId::Settings | ScreenId::Mode) {
            self.go(ScreenId::Home);
        }
    }

    /// Whether the screen showing has a previous screen (it shows Back).
    fn has_back(&self) -> bool {
        !self.history.is_empty()
    }

    fn show_problem(&mut self, problem: Problem, context: ProblemContext) {
        self.problem = Some((problem, context));
        self.job = None;
        self.go(ScreenId::Problem);
    }

    /// Whether `container` was found holding a container at start.
    fn present(&self, container: &Path) -> bool {
        self.defaults
            .present_containers
            .iter()
            .any(|c| c == container)
    }

    fn game_data_writable(&self) -> bool {
        self.profile.container_state == FolderState::Writable
    }

    fn selected_install(&self) -> Option<&DetectedInstall> {
        self.selected.and_then(|i| self.detected.get(i))
    }

    /// A game executable above the ceiling keeps its `ABOVE_CEILING` warning
    /// but does not disable Live; the live flow warns again and tries.
    #[allow(
        clippy::unused_self,
        reason = "the rule's seam: no state decides it today"
    )]
    const fn live_allowed(&self) -> bool {
        true
    }

    fn mode_allowed(&self, mode: Mode) -> bool {
        match mode {
            Mode::Live => self.live_allowed(),
            Mode::Explorer => true,
            Mode::OfflineDemo | Mode::Replay => self.developer,
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one arm per event, in the machine's order"
    )]
    fn apply(&mut self, event: Event, out: &mut Vec<Request>) {
        let Some(id) = self.current() else {
            if let (Phase::Closed, Event::SessionFailed(problem)) = (self.phase, event) {
                self.show_problem(problem, ProblemContext::AfterSession);
            }
            return;
        };
        let screen = self.build(id);
        match event {
            Event::Press(button) => {
                if screen.is_enabled(button) {
                    self.press(id, button, out);
                }
            }
            Event::Toggle(check) => {
                if screen.checks.iter().any(|c| c.check == check && c.enabled) {
                    self.toggle(check);
                }
            }
            Event::Choose(choice) => {
                if screen
                    .choices
                    .iter()
                    .any(|c| c.choice == choice && c.enabled)
                {
                    self.choose(choice);
                }
            }
            Event::FolderPicked { which, folder } => {
                if screen.folders.iter().any(|f| f.which == which) {
                    self.picked(which, folder, out);
                }
            }
            Event::Detected(installs) => {
                if matches!(id, ScreenId::GameFiles | ScreenId::AcquireExe) {
                    self.detected(id, installs, out);
                }
            }
            // The Gw.exe screen's own fetch, or the one a download brought (on whatever screen
            // the download ended) for a profile with none.
            Event::ExeReady(exe) => {
                if id == ScreenId::AcquireExe || self.profile.game_exe.is_none() {
                    self.take_exe(exe, out);
                }
                if id == ScreenId::AcquireExe {
                    self.job = None;
                    self.go(ScreenId::AccountFolders);
                }
            }
            Event::Progress { done, total } => {
                if let Some(job) = self.job.as_mut() {
                    job.progress = progress_of(done, total);
                    job.done = done;
                    job.total = total;
                }
            }
            Event::Speed(speed) => {
                if let Some(job) = self.job.as_mut() {
                    job.speed = Some(speed);
                }
            }
            Event::JobDone => self.job_done(id, true, out),
            Event::PortDoneSourceKept => self.job_done(id, false, out),
            Event::CheckDone(files) => self.check_done(files, out),
            Event::RepairDone(counts) => {
                if self.job.is_some_and(|job| job.kind == JobKind::Repair) {
                    self.job = None;
                    self.downloaded();
                    self.check.repair = Some(RepairEnd::Done(counts));
                }
            }
            Event::JobFailed(problem) => {
                if let Some(job) = self.job
                    && job.kind == JobKind::Repair
                {
                    // The check's result still shows.
                    self.repair_ended_early(|done, total| RepairEnd::Failed {
                        problem,
                        done,
                        total,
                    });
                } else if let Some(job) = self.job {
                    // What a download kept is there to resume, as after Pause.
                    if job.kind == JobKind::Download && job.done > 0 {
                        self.profile.container_present = true;
                        self.profile.download_incomplete = true;
                    }
                    self.show_problem(problem, ProblemContext::BeforeSession);
                }
            }
            Event::PreflightDone(findings) => {
                if id == ScreenId::Preflight {
                    self.preflight_done(findings, out);
                }
            }
            Event::GameWindowPresented => {
                if id == ScreenId::Starting {
                    out.push(Request::CloseLauncher);
                    self.phase = Phase::Closed;
                }
            }
            Event::StartFailed(problem) => {
                if id == ScreenId::Starting {
                    self.show_problem(problem, ProblemContext::BeforeSession);
                }
            }
            Event::SessionFailed(_) => {}
            Event::Focus(field) => {
                if screen.fields.iter().any(|f| f.field == field) {
                    self.servers_focus = Some(field);
                }
            }
            Event::Typed(text) => {
                if let (ScreenId::Servers, Some(field)) = (id, self.servers_focus) {
                    self.servers_type(field, &text);
                }
            }
            Event::Erase => {
                if let (ScreenId::Servers, Some(field)) = (id, self.servers_focus) {
                    self.servers_erase(field);
                }
            }
            Event::Edit(op) => {
                if let (ScreenId::Servers, Some(field)) = (id, self.servers_focus) {
                    self.servers_edit(field, &op);
                }
            }
            Event::KeyFilePicked { path, bytes } => {
                if id == ScreenId::Servers {
                    self.servers.key.clear();
                    self.servers.key_file = Some((path, bytes));
                    self.servers_focus = Some(Field::Key);
                }
            }
        }
    }
}

/// A screen Back never returns to: it passes on its own (the pre-flight screen,
/// Starting), reports (the problem screen) or starts (the mode screen, whose Back is the home
/// screen).
fn is_passing(id: ScreenId) -> bool {
    matches!(
        id,
        ScreenId::Preflight | ScreenId::Starting | ScreenId::Problem | ScreenId::Mode
    )
}
