//! What a button press, a tick, a choice and a picked folder or install do.

use super::{
    Button, Check, CheckRun, Choice, DataSource, DetectedInstall, Field, Finding, Fix, FolderKind,
    FolderState, FoundExe, Job, JobKind, Line, Machine, Mode, OBJECTIVE_RUNS_DIR, Phase,
    PickedFolder, Problem, ProblemContext, ProfileFacts, RepairEnd, Request, ScreenId, ServersForm,
    Setting, SetupKind, Tone, code, needs_game_dat,
};

impl Machine {
    #[allow(
        clippy::too_many_lines,
        reason = "one dispatch over every screen button"
    )]
    pub(super) fn press(&mut self, id: ScreenId, button: Button, out: &mut Vec<Request>) {
        match (id, button) {
            (_, Button::Back) => self.back(id),
            (ScreenId::Settings, Button::Advanced) => self.go(ScreenId::Advanced),
            (ScreenId::Advanced, Button::Servers) => {
                self.servers = self.servers_saved.clone();
                self.servers_focus = Some(Field::Auth);
                self.go(ScreenId::Servers);
            }
            (ScreenId::Servers, Button::UseRetailServers) => self.servers = ServersForm::default(),
            (ScreenId::Servers, Button::BrowseKeyFile) => out.push(Request::BrowseKeyFile),
            (ScreenId::Servers, Button::Ok) => {
                out.push(Request::WriteSetting(Setting::Servers(
                    self.servers.to_settings(),
                )));
                self.servers_saved = self.servers.clone();
                self.back(id);
                self.note = Some(Line::plain(
                    "Servers saved. File servers apply from the next start of Eden.",
                ));
            }
            (ScreenId::Welcome, Button::Install | Button::Portable) => {
                let kind = if button == Button::Install {
                    SetupKind::Install
                } else {
                    SetupKind::Portable
                };
                let root = match kind {
                    SetupKind::Install => self.defaults.install_root.clone(),
                    SetupKind::Portable => self.defaults.portable_root.clone(),
                };
                // Back to the welcome screen and the same pick again keeps what the folders screen
                // / the account-folders screen
                // chose; another pick starts over.
                if !(self.kind_chosen && self.profile.kind == kind) {
                    self.profile = ProfileFacts::defaults(kind, &root);
                    self.profile.container_present = self.present(&self.profile.container);
                    self.container_picked = false;
                    self.folder_notes.clear();
                }
                self.kind_chosen = true;
                self.go(if self.has_earlier() {
                    ScreenId::Import
                } else {
                    ScreenId::Folders
                });
            }
            (ScreenId::Import, Button::Import) => {
                let files = self.earlier_eden.as_ref().map_or_default(|e| {
                    e.files
                        .iter()
                        .zip(&self.import_ticks)
                        .filter(|(_, ticked)| **ticked)
                        .map(|(f, _)| f.name.clone())
                        .collect()
                });
                out.push(Request::ImportEarlierEden { files });
                self.leave_import();
            }
            (ScreenId::Import, Button::NotNow) => {
                out.push(Request::RecordImportOffered);
                self.leave_import();
            }
            (ScreenId::Folders | ScreenId::AccountFolders, Button::ChangeFolder(which)) => {
                out.push(Request::BrowseFolder(which));
            }
            (ScreenId::Folders, Button::Ok) => {
                if self.editing {
                    self.done_editing();
                } else {
                    out.push(Request::CreateProfile {
                        kind: self.profile.kind,
                        root: self.profile.root.clone(),
                    });
                    out.push(Request::WriteSetting(Setting::PathsContainer(
                        self.profile.container.clone(),
                    )));
                    self.go(ScreenId::GameFiles);
                }
            }
            (ScreenId::GameFiles | ScreenId::AcquireExe, Button::Browse) => {
                out.push(Request::BrowseGameFiles);
            }
            (ScreenId::GameFiles, Button::Next) => {
                let install = self.selected_install().cloned();
                self.profile.game_dat = install.as_ref().and_then(|i| i.game_dat.clone());
                // No install, or one without the game program: the profile's own stays.
                if let Some(exe) = install.and_then(|i| i.exe) {
                    self.take_exe(exe, out);
                }
                out.push(Request::WriteSetting(Setting::GameDat(
                    self.profile.game_dat.clone(),
                )));
                if self.profile.game_dat.is_none() && needs_game_dat(self.profile.source) {
                    self.profile.source = DataSource::Container;
                }
                // With no container there, read the archive behind it by
                // default; the port stays a choice.
                if self.profile.game_dat.is_some()
                    && !self.profile.container_present
                    && self.profile.source == DataSource::Container
                {
                    self.profile.source = DataSource::ContainerThenGameDat;
                }
                self.go(ScreenId::DataSource);
            }
            (ScreenId::DataSource, Button::Next) => {
                out.push(Request::WriteSetting(Setting::DataSource(
                    self.profile.source,
                )));
                self.after_source();
            }
            (ScreenId::PortGameDat, Button::Port) => {
                if let Some(game_dat) = self.profile.game_dat.clone() {
                    out.push(Request::PortGameDat {
                        game_dat,
                        container: self.profile.container.clone(),
                        delete_source: self.delete_source,
                    });
                    self.start_job(JobKind::Port);
                }
            }
            (ScreenId::PortGameDat, Button::UseInPlace) => {
                self.profile.source = DataSource::GameDat;
                out.push(Request::WriteSetting(Setting::DataSource(
                    self.profile.source,
                )));
                self.after_data();
            }
            (ScreenId::DownloadData, Button::Download) => {
                self.download_paused = false;
                out.push(Request::DownloadGameData {
                    container: self.profile.container.clone(),
                });
                self.start_job(JobKind::Download);
            }
            (ScreenId::DownloadData, Button::Later) => self.after_data(),
            (ScreenId::AcquireExe, Button::FromGameDat) => {
                if let Some(game_dat) = self.profile.game_dat.clone() {
                    out.push(Request::ExtractExeFromGameDat { game_dat });
                    self.start_job(JobKind::Exe);
                }
            }
            (ScreenId::AcquireExe, Button::FetchExe) => {
                out.push(Request::FetchExe);
                self.start_job(JobKind::Exe);
            }
            (ScreenId::AcquireExe, Button::Later) => self.go(ScreenId::AccountFolders),
            (
                ScreenId::PortGameDat | ScreenId::DownloadData | ScreenId::AcquireExe,
                Button::Cancel,
            ) => {
                out.push(Request::CancelJob);
                // A paused download made the container.
                if id == ScreenId::DownloadData {
                    self.download_paused = true;
                    self.profile.container_present = true;
                    self.profile.download_incomplete = true;
                }
                self.job = None;
            }
            (ScreenId::CheckData, Button::Cancel) => {
                out.push(Request::CancelJob);
                if self.job.is_some_and(|job| job.kind == JobKind::Repair) {
                    self.repair_ended_early(|done, total| RepairEnd::Stopped { done, total });
                } else {
                    // The check answers with what it read so far.
                    self.check.stopping = true;
                }
            }
            (ScreenId::AccountFolders, Button::Ok) => {
                // The first run ends on the mode screen, through the
                // pre-flight, not on the home screen.
                self.configured = true;
                self.run_preflight(out);
            }
            (ScreenId::Home, Button::Play) => self.run_preflight(out),
            (ScreenId::Home, Button::Settings) => self.go(ScreenId::Settings),
            (ScreenId::Home, Button::Download) => {
                self.download_from_home = true;
                self.go(ScreenId::DownloadData);
            }
            (ScreenId::Home, Button::CheckRepair) => {
                self.check = CheckRun::default();
                self.go(ScreenId::CheckData);
                out.push(Request::CheckGameData {
                    container: self.profile.container.clone(),
                });
                self.start_job(JobKind::Check);
            }
            (ScreenId::Settings, Button::GameFiles) => {
                self.editing = true;
                self.go(ScreenId::GameFiles);
            }
            (ScreenId::Settings, Button::ChangeFolders) => {
                self.editing = true;
                self.folder_notes.clear();
                self.go(ScreenId::Folders);
            }
            // A reset loses
            // the user's choices, so it is confirmed first; Clear cache is
            // not (the cache regenerates).
            (ScreenId::Advanced, Button::ResetSettings) => self.go(ScreenId::ConfirmReset),
            (ScreenId::ConfirmReset, Button::ResetSettings) => {
                out.push(Request::ResetSettings);
                self.go(ScreenId::Advanced);
                self.note = Some(Line::plain("Eden's settings were reset to their defaults."));
            }
            (ScreenId::Advanced, Button::ClearCache) => {
                out.push(Request::ClearCache);
                self.profile.cache_bytes = 0;
                self.note = Some(Line::plain("The cache was cleared."));
            }
            (ScreenId::Settings, Button::ImportEarlier) => {
                self.editing = true;
                self.go(ScreenId::Import);
            }
            (ScreenId::Preflight, Button::Cancel) => {
                self.auto_mode = None;
                self.go(ScreenId::Home);
            }
            (ScreenId::Mode, Button::Mode(mode)) => self.start_mode(mode, out),
            (ScreenId::Problem, Button::Fix(fix)) => self.fix(fix, out),
            _ => {}
        }
    }

    pub(super) fn start_job(&mut self, kind: JobKind) {
        self.job = Some(Job {
            kind,
            progress: 0,
            done: 0,
            total: 0,
            speed: None,
        });
    }

    /// An edit reached from Settings is over.
    fn done_editing(&mut self) {
        self.editing = false;
        self.go(ScreenId::Settings);
    }

    pub(super) fn take_exe(&mut self, exe: FoundExe, out: &mut Vec<Request>) {
        out.push(Request::WriteSetting(Setting::GameExe(exe.path.clone())));
        self.profile.game_exe = Some(exe);
    }

    fn run_preflight(&mut self, out: &mut Vec<Request>) {
        self.auto_mode = None;
        self.warnings.clear();
        self.go(ScreenId::Preflight);
        out.push(Request::RunPreflight);
    }

    pub(super) fn leave_import(&mut self) {
        if self.editing {
            self.done_editing();
        } else {
            self.go(ScreenId::Folders);
        }
    }

    pub(super) fn toggle(&mut self, check: Check) {
        match check {
            Check::Import(i) => {
                if let Some(tick) = self.import_ticks.get_mut(i) {
                    *tick = !*tick;
                }
            }
            Check::DeleteSource => self.delete_source = !self.delete_source,
            Check::SkipLauncher => self.skip_tick = !self.skip_tick,
        }
    }

    pub(super) fn choose(&mut self, choice: Choice) {
        match choice {
            Choice::Install(i) => self.selected = Some(i),
            Choice::NoInstall => self.selected = None,
            Choice::Source(source) => self.profile.source = source,
        }
    }

    pub(super) fn set_note(&mut self, which: FolderKind, note: Option<Line>) {
        self.folder_notes.retain(|(kind, _)| *kind != which);
        if let Some(line) = note {
            self.folder_notes.push((which, line));
        }
    }

    pub(super) fn note_of(&self, which: FolderKind) -> Option<Line> {
        self.folder_notes
            .iter()
            .find(|(kind, _)| *kind == which)
            .map(|(_, line)| line.clone())
    }

    pub(super) fn picked(
        &mut self,
        which: FolderKind,
        folder: PickedFolder,
        out: &mut Vec<Request>,
    ) {
        let PickedFolder {
            path,
            state,
            inside_eden_folder,
            holds_container,
            free_bytes,
        } = folder;
        if state == FolderState::NotWritable {
            self.set_note(
                which,
                Some(Line::coded(
                    code::NOT_WRITABLE,
                    Tone::Error,
                    format!("Not writable, choose another: {}", path.display()),
                )),
            );
            return;
        }
        if which != FolderKind::GameData {
            self.set_note(which, None);
        }
        match which {
            FolderKind::Settings => {
                if self.editing {
                    out.push(Request::MoveSettingsFolder(path.clone()));
                } else {
                    // The defaults below the settings folder follow it until
                    // the user picks them (the folders screen, the account-folders screen).
                    if !self.container_picked {
                        self.profile.container = path.join("eden.container");
                        self.profile.container_present = self.present(&self.profile.container);
                    }
                    self.profile.accounts = path.join("Accounts");
                    self.profile.logs = path.join("logs");
                    self.profile.captures = path.join("captures");
                    self.profile.objective_runs = path.join(OBJECTIVE_RUNS_DIR);
                }
                self.profile.root = path;
            }
            FolderKind::GameData => {
                let note = if state == FolderState::ReadOnly {
                    Some(Line::coded(
                        code::READ_ONLY_GAME_DATA,
                        Tone::Warning,
                        "Read-only game data: Eden keeps nothing it downloads.",
                    ))
                } else if self.profile.kind == SetupKind::Portable && !inside_eden_folder {
                    Some(Line::coded(
                        code::OUTSIDE_EDEN_FOLDER,
                        Tone::Warning,
                        "This folder will not travel with Eden.",
                    ))
                } else {
                    None
                };
                self.set_note(which, note);
                if self.editing {
                    out.push(Request::WriteSetting(Setting::PathsContainer(path.clone())));
                }
                self.profile.container = path;
                self.profile.container_present = holds_container;
                self.profile.container_state = state;
                self.profile.container_inside_eden_folder = inside_eden_folder;
                self.container_picked = true;
                self.free_bytes = free_bytes;
            }
            FolderKind::Accounts => {
                out.push(Request::WriteSetting(Setting::Accounts(path.clone())));
                self.profile.accounts = path;
            }
            FolderKind::Logs => {
                out.push(Request::WriteSetting(Setting::Logs(path.clone())));
                self.profile.logs = path;
            }
            FolderKind::Captures => {
                out.push(Request::WriteSetting(Setting::Captures(path.clone())));
                self.profile.captures = path;
            }
            FolderKind::ObjectiveRuns => {
                out.push(Request::WriteSetting(Setting::ObjectiveRuns(path.clone())));
                self.profile.objective_runs = path;
            }
        }
    }

    pub(super) fn detected(
        &mut self,
        id: ScreenId,
        installs: Vec<DetectedInstall>,
        out: &mut Vec<Request>,
    ) {
        if id == ScreenId::AcquireExe {
            if let Some(exe) = installs.iter().find_map(|i| i.exe.clone()) {
                self.take_exe(exe, out);
                self.go(ScreenId::AccountFolders);
            }
            return;
        }
        self.selected = (!installs.is_empty()).then_some(0);
        self.detected = installs;
    }

    /// The data-source screen → the port screen / the download screen / the acquire-exe screen /
    /// the account-folders screen; back to Settings when reached from it.
    /// Only "Eden's container" alone goes through the port screen / the download screen;
    /// "Container, then Gw.dat" reads the archive behind the container and needs neither (with no
    /// container yet, the archive alone; nothing is ported). "Eden's container" with none there yet
    /// goes to the port screen also from Settings, which it returns to after.
    pub(super) fn after_source(&mut self) {
        // An earlier visit from the home screen may have ended without its download.
        self.download_from_home = false;
        let wants_container = self.profile.source == DataSource::Container;
        let port_first = wants_container && !self.profile.container_present;
        if self.editing && !port_first {
            self.done_editing();
            return;
        }
        if wants_container && self.game_data_writable() {
            if self.profile.game_dat.is_some() {
                self.delete_source = false;
                self.go(ScreenId::PortGameDat);
            } else {
                self.go(ScreenId::DownloadData);
            }
        } else {
            self.after_data();
        }
    }

    /// The port screen / the download screen → the acquire-exe screen / the account-folders screen;
    /// to Settings when Settings opened the game-files screen.
    pub(super) fn after_data(&mut self) {
        self.job = None;
        if std::mem::take(&mut self.download_from_home) {
            self.go(ScreenId::Home);
        } else if self.editing {
            self.done_editing();
        } else if self.profile.game_exe.is_none() {
            self.go(ScreenId::AcquireExe);
        } else {
            self.go(ScreenId::AccountFolders);
        }
    }

    pub(super) fn preflight_done(&mut self, findings: Vec<Finding>, out: &mut Vec<Request>) {
        if let Some(fail) = findings.iter().find(|f| f.blocking) {
            let problem = Problem {
                code: fail.code,
                message: fail.message.clone(),
            };
            self.auto_mode = None;
            self.show_problem(problem, ProblemContext::BeforeSession);
            return;
        }
        self.warnings = findings
            .into_iter()
            .map(|f| Line::coded(f.code, Tone::Warning, f.message))
            .collect();
        // A saved skip-launcher choice starts at once, Live too: the player ticked it, and
        // still logs in themselves.
        match self.auto_mode.take() {
            Some(mode) if self.mode_allowed(mode) => self.start_mode(mode, out),
            _ => self.go(ScreenId::Mode),
        }
    }

    pub(super) fn start_mode(&mut self, mode: Mode, out: &mut Vec<Request>) {
        if !self.mode_allowed(mode) {
            return;
        }
        let wanted = self.skip_tick.then_some(mode);
        if wanted != self.profile.skip_launcher {
            out.push(Request::WriteSetting(Setting::SkipLauncher(wanted)));
            self.profile.skip_launcher = wanted;
        }
        out.push(Request::WriteRunMarker);
        out.push(Request::StartSession(mode));
        self.go(ScreenId::Starting);
    }

    pub(super) fn fix(&mut self, fix: Fix, out: &mut Vec<Request>) {
        match fix {
            Fix::Continue => {
                // After a stop inside the graphics driver nothing starts by itself.
                let graphics = self
                    .problem
                    .take()
                    .is_some_and(|(p, _)| p.code == code::GRAPHICS_STEP);
                self.begin(self.shift_held || graphics, out);
            }
            Fix::SafeMode => {
                out.push(Request::ArmSafeMode);
                self.problem = None;
                self.begin(true, out);
            }
            Fix::OpenLogFolder => out.push(Request::OpenLogFolder),
            Fix::Retry => {
                self.problem = None;
                self.go(ScreenId::Home);
            }
            Fix::Restart => {
                out.push(Request::RestartEden);
                self.phase = Phase::Exited;
            }
            Fix::Exit => {
                out.push(Request::Exit);
                self.phase = Phase::Exited;
            }
        }
    }
}
