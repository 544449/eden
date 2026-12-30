//! One view per screen.

use super::{
    Button, Check, CheckRow, Choice, ChoiceRow, DataSource, Field, FieldBox, Fix, FolderBox,
    FolderKind, FolderState, FoundExe, JobKind, Line, Machine, Mode, ProblemContext, RepairEnd,
    Screen, ScreenId, ServersForm, Tone, checked_lines, code, download_count_line, grouped,
    human_bytes, port_count_line, repair_count, repair_lines, source_label,
};

impl Machine {
    pub(super) fn build(&self, id: ScreenId) -> Screen {
        let mut s = match id {
            ScreenId::Welcome => Self::view_welcome(),
            ScreenId::Import => self.view_import(),
            ScreenId::Folders => self.view_folders(),
            ScreenId::GameFiles => self.view_game_files(),
            ScreenId::DataSource => self.view_data_source(),
            ScreenId::PortGameDat => self.view_port(),
            ScreenId::DownloadData => self.view_download(),
            ScreenId::CheckData => self.view_check(),
            ScreenId::AcquireExe => self.view_acquire_exe(),
            ScreenId::AccountFolders => self.view_account_folders(),
            ScreenId::Home => self.view_home(),
            ScreenId::Settings => self.view_settings(),
            ScreenId::Advanced => self.view_advanced(),
            ScreenId::Preflight => self.view_preflight(),
            ScreenId::Mode => self.view_mode(),
            ScreenId::Problem => self.view_problem(),
            ScreenId::Starting => self.view_starting(),
            ScreenId::ConfirmReset => self.view_confirm_reset(),
            ScreenId::Servers => self.view_servers(),
        };
        if let Some(note) = &self.note {
            s.lines.push(note.clone());
        }
        s
    }

    /// The one game-version line a user sees: only when the game is newer than Eden supports
    /// (the build numbers are in the log).
    pub(super) fn ceiling_line(&self, exe: Option<&FoundExe>) -> Option<Line> {
        exe.filter(|e| e.build > self.newest_known_build)?;
        Some(Line::coded(
            code::ABOVE_CEILING,
            Tone::Warning,
            "This game version is newer than Eden supports. \
             Live will still try; the server may refuse it.",
        ))
    }

    pub(super) fn read_only_line(&self) -> Option<Line> {
        (self.profile.container_state == FolderState::ReadOnly).then(|| {
            Line::coded(
                code::READ_ONLY_GAME_DATA,
                Tone::Warning,
                "Read-only game data: Eden plays from it and keeps nothing it downloads.",
            )
        })
    }

    pub(super) fn version_footer(&self) -> Vec<String> {
        let build = self.profile.game_exe.as_ref().map_or_else(
            || "no Gw.exe".to_owned(),
            |e| format!("Game build {}", e.build),
        );
        vec![
            format!("{} · {build}", self.eden_version),
            format!("Profile: {}", self.profile.root.display()),
            self.game_data_footer(),
        ]
    }

    /// [`Self::game_data_text`] short enough for the footer's one line:
    /// the source order is left to Settings' full line.
    /// Read-only leads the line, so a long path or origin is what the
    /// canvas cuts, not the state.
    pub(super) fn game_data_footer(&self) -> String {
        let p = &self.profile;
        let what = if p.container_state == FolderState::ReadOnly {
            "Read-only game data"
        } else {
            "Game data"
        };
        format!("{what}: {} ({})", p.container.display(), p.origin.label())
    }

    pub(super) fn game_data_text(&self) -> String {
        let p = &self.profile;
        let mut text = format!(
            "Game data: {} ({})",
            p.container.display(),
            source_label(p.source)
        );
        if p.container_state == FolderState::ReadOnly {
            text.push_str(" · Read-only");
        }
        text
    }

    #[allow(clippy::unused_self, reason = "a screen view, as its siblings")]
    fn back_if_any(&self, s: &mut Screen) {
        if self.has_back() {
            s.back_button();
        }
    }

    /// An earlier Eden left files that can be imported.
    pub(super) fn has_earlier(&self) -> bool {
        self.earlier_eden
            .as_ref()
            .is_some_and(|e| !e.files.is_empty())
    }

    pub(super) fn view_welcome() -> Screen {
        let mut s = Screen::new(ScreenId::Welcome, "Welcome to Eden");
        s.lines
            .push(Line::plain("How should Eden be set up on this computer?"));
        s.button(Button::Install, "Install Eden", true);
        s.button(Button::Portable, "Portable (run from this folder)", true);
        s
    }

    pub(super) fn view_import(&self) -> Screen {
        let mut s = Screen::new(ScreenId::Import, "Files from an earlier Eden were found");
        if let Some(earlier) = &self.earlier_eden {
            s.lines
                .push(Line::plain(format!("In {}", earlier.folder.display())));
            for (i, (file, ticked)) in earlier.files.iter().zip(&self.import_ticks).enumerate() {
                s.checks.push(CheckRow {
                    check: Check::Import(i),
                    label: file.name.clone(),
                    ticked: *ticked,
                    enabled: true,
                });
            }
        }
        self.back_if_any(&mut s);
        s.default_button(Button::Import, "Import", true);
        s.button(Button::NotNow, "Not now", true);
        s
    }

    pub(super) fn view_folders(&self) -> Screen {
        let mut s = Screen::new(ScreenId::Folders, "Choose folders");
        s.folders.push(FolderBox {
            which: FolderKind::Settings,
            label: "Settings folder".to_owned(),
            path: self.profile.root.display().to_string(),
            note: self.note_of(FolderKind::Settings),
        });
        s.folders.push(FolderBox {
            which: FolderKind::GameData,
            label: "Game data folder".to_owned(),
            path: self.profile.container.display().to_string(),
            note: self.note_of(FolderKind::GameData),
        });
        // Moving an existing settings folder is not built: from Settings it is not offered.
        if !self.editing {
            s.button(
                Button::ChangeFolder(FolderKind::Settings),
                "Change...",
                true,
            );
        }
        s.button(
            Button::ChangeFolder(FolderKind::GameData),
            "Change...",
            true,
        );
        self.back_if_any(&mut s);
        // A refused pick (`4503`) is not taken, so OK goes
        // on with the folder kept.
        s.default_button(Button::Ok, "OK", true);
        s
    }

    pub(super) fn view_game_files(&self) -> Screen {
        let mut s = Screen::new(ScreenId::GameFiles, "Game files");
        // The version only when the selected install is too new for Eden.
        s.lines
            .extend(self.ceiling_line(self.selected_install().and_then(|i| i.exe.as_ref())));
        if self.detected.is_empty() {
            s.lines.push(Line::plain(
                "No game installation was found. Next goes on to download the game data; \
                 Browse... is optional.",
            ));
        }
        for (i, install) in self.detected.iter().enumerate() {
            let exe = match &install.exe {
                Some(exe) if exe.build > self.newest_known_build => {
                    "Gw.exe (newer than Eden supports)"
                }
                Some(_) => "Gw.exe",
                None => "no Gw.exe",
            };
            let dat = if install.game_dat.is_some() {
                "Gw.dat"
            } else {
                "no Gw.dat"
            };
            s.choices.push(ChoiceRow {
                choice: Choice::Install(i),
                label: format!("{} · {exe} · {dat}", install.dir.display()),
                selected: self.selected == Some(i),
                enabled: true,
            });
        }
        if !self.detected.is_empty() {
            s.choices.push(ChoiceRow {
                choice: Choice::NoInstall,
                label: "None: download the game data".to_owned(),
                selected: self.selected.is_none(),
                enabled: true,
            });
        }
        self.back_if_any(&mut s);
        s.button(Button::Browse, "Browse...", true);
        s.default_button(Button::Next, "Next", true);
        s
    }

    pub(super) fn view_data_source(&self) -> Screen {
        let mut s = Screen::new(ScreenId::DataSource, "Game data source");
        if let Some(line) = self.read_only_line() {
            s.lines.push(line);
        }
        let has_dat = self.profile.game_dat.is_some();
        let container_ok = self.container_choosable();
        if !container_ok {
            // A row that cannot be chosen says why. Two wrapped lines at most,
            // or the canvas drops it.
            s.lines.push(Line::plain(format!(
                "{} is read-only: Eden cannot save game data there.",
                self.profile.container.display()
            )));
        }
        if container_ok && !has_dat && !self.profile.container_present {
            s.lines.push(Line::plain(
                "No Gw.dat was found: Next downloads the game data.",
            ));
        }
        for source in DataSource::ALL {
            let label = match source {
                DataSource::Container => "Eden's game data (recommended)",
                DataSource::GameDat => "Use Gw.dat in place",
                DataSource::ContainerThenGameDat => "Eden's game data, then Gw.dat",
            };
            s.choices.push(ChoiceRow {
                choice: Choice::Source(source),
                label: label.to_owned(),
                selected: self.profile.source == source,
                enabled: self.source_choosable(source),
            });
        }
        s.back_button();
        // The selected row not choosable (no archive and no
        // container: none is) → no Next.
        s.default_button(
            Button::Next,
            "Next",
            self.source_choosable(self.profile.source),
        );
        s
    }

    /// "Eden's container" when one is there, or when there is an archive to
    /// port into a new one in a writable folder (the port screen creates it).
    pub(super) fn container_choosable(&self) -> bool {
        // With no archive, the download screen downloads into a new one.
        self.profile.container_present || self.game_data_writable()
    }

    pub(super) fn source_choosable(&self, source: DataSource) -> bool {
        match source {
            DataSource::Container => self.container_choosable(),
            DataSource::GameDat | DataSource::ContainerThenGameDat => {
                self.profile.game_dat.is_some()
            }
        }
    }

    pub(super) fn view_port(&self) -> Screen {
        let mut s = Screen::new(ScreenId::PortGameDat, "Copy Gw.dat into Eden's game data");
        let running = self.job.is_some();
        let p = &self.profile;
        if let Some(dat) = &p.game_dat {
            s.lines
                .push(Line::plain(format!("From: {}", dat.display())));
        }
        s.lines
            .push(Line::plain(format!("Into: {}", p.container.display())));
        // The size only when the disk is short of it.
        let need = self.selected_install().and_then(|i| i.game_dat_bytes);
        if let (Some(need), Some(free)) = (need, self.free_bytes)
            && free < need
        {
            s.lines.push(Line::warning(format!(
                "Needs about {}; only {} free.",
                human_bytes(need),
                human_bytes(free)
            )));
        }
        s.checks.push(CheckRow {
            check: Check::DeleteSource,
            label: "Delete the source Gw.dat when done".to_owned(),
            ticked: self.delete_source,
            enabled: !running,
        });
        if let Some(job) = self.job {
            // The count beside the line.
            s.lines
                .push(Line::plain(port_count_line(job.done, job.total)));
            s.progress = Some(job.progress);
            s.button(Button::Cancel, "Cancel", true);
        } else {
            s.back_button();
            s.button(Button::UseInPlace, "Use it in place", true);
            s.default_button(Button::Port, "Copy", true);
        }
        s
    }

    /// Three things: what happens, where the game data goes, and the progress (bytes, from
    /// `download::ByteMeter`); before the download, the same heading's "Download" form and
    /// its button.
    pub(super) fn view_download(&self) -> Screen {
        let heading = if self.job.is_some() {
            "Downloading game data"
        } else {
            "Download game data"
        };
        let mut s = Screen::new(ScreenId::DownloadData, heading);
        s.lines.push(Line::plain(format!(
            "Game data folder: {}",
            self.profile.container.display()
        )));
        if let Some(job) = self.job {
            // Before the total, the bar at its start and no count.
            if job.total > 0 {
                s.lines.push(Line::plain(download_count_line(
                    job.done, job.total, job.speed,
                )));
            }
            s.progress = Some(job.progress);
            s.button(Button::Cancel, "Pause", true);
        } else {
            s.back_button();
            if !self.download_from_home {
                s.button(Button::Later, "Later", true);
            }
            let label = if self.download_paused || self.profile.download_incomplete {
                "Resume"
            } else {
                "Download"
            };
            s.default_button(Button::Download, label, true);
        }
        s
    }

    /// The check with its count, then the repair with its own, then the result until OK.
    pub(super) fn view_check(&self) -> Screen {
        let heading = match self.job {
            Some(job) if job.kind == JobKind::Repair && (job.total > 0 || self.damaged() > 0) => {
                "Repairing game data"
            }
            Some(job) if job.kind == JobKind::Repair => "Looking for missing files",
            Some(_) => "Checking game data",
            None if self.stopped_check() => "The check was stopped",
            None => "The game data was checked",
        };
        let mut s = Screen::new(ScreenId::CheckData, heading);
        if let Some(files) = self.check.files {
            s.lines.extend(checked_lines(files));
        }
        if let Some(job) = self.job {
            let done = grouped(job.done);
            let total = grouped(job.total);
            if self.check.stopping {
                s.lines.push(Line::plain("Stopping..."));
            } else if job.total == 0 {
                s.lines.push(Line::plain("Getting the list of files..."));
            } else if job.kind == JobKind::Repair {
                s.lines.push(Line::plain(repair_count(
                    self.damaged(),
                    job.done,
                    job.total,
                )));
            } else {
                s.lines
                    .push(Line::plain(format!("{done} of {total} files checked")));
            }
            s.progress = Some(job.progress);
            s.button(Button::Cancel, "Stop", !self.check.stopping);
        } else {
            let end = self.check.repair.as_ref();
            s.lines.extend(repair_lines(end, self.damaged()));
            s.default_button(Button::Back, "OK", true);
        }
        s
    }

    pub(super) fn stopped_check(&self) -> bool {
        self.check.files.is_some_and(|files| files.stopped)
            || matches!(self.check.repair, Some(RepairEnd::Stopped { .. }))
    }

    pub(super) fn view_acquire_exe(&self) -> Screen {
        let mut s = Screen::new(ScreenId::AcquireExe, "Gw.exe is needed");
        s.lines.push(Line::coded(
            code::NO_GAME_EXE,
            Tone::Normal,
            "Eden needs Gw.exe, the game program, and did not find it.",
        ));
        let writable = self.game_data_writable();
        if let Some(line) = self.read_only_line() {
            s.lines.push(line);
        }
        if let Some(job) = self.job {
            s.progress = Some(job.progress);
            s.button(Button::Cancel, "Cancel", true);
        } else {
            s.button(Button::Browse, "Browse...", true);
            s.button(
                Button::FromGameDat,
                "Get it from Gw.dat",
                writable && self.profile.game_dat.is_some(),
            );
            s.button(Button::FetchExe, "Download it", writable);
            self.back_if_any(&mut s);
            s.button(Button::Later, "Later", true);
        }
        s
    }

    pub(super) fn view_account_folders(&self) -> Screen {
        let mut s = Screen::new(ScreenId::AccountFolders, "Account data and logs");
        let p = &self.profile;
        #[rustfmt::skip]
        let boxes = [
            (FolderKind::Accounts, "Account data folder", &p.accounts),
            (FolderKind::Logs, "Log folder", &p.logs),
            (FolderKind::Captures, "Captures folder", &p.captures),
            (FolderKind::ObjectiveRuns, "Objective runs folder", &p.objective_runs),
        ];
        for (which, label, path) in boxes {
            s.folders.push(FolderBox {
                which,
                label: label.to_owned(),
                path: path.display().to_string(),
                note: self.note_of(which),
            });
            s.button(Button::ChangeFolder(which), "Change...", true);
        }
        self.back_if_any(&mut s);
        s.default_button(Button::Ok, "OK", true);
        s
    }

    pub(super) fn view_home(&self) -> Screen {
        let mut s = Screen::new(ScreenId::Home, "Eden is set up at this location:");
        // The home screen's short forms.
        if self
            .profile
            .game_exe
            .as_ref()
            .is_some_and(|e| e.build > self.newest_known_build)
        {
            s.lines.push(Line::coded(
                code::ABOVE_CEILING,
                Tone::Warning,
                "This game version is newer than Eden supports",
            ));
        }
        if self.profile.container_state == FolderState::ReadOnly {
            s.lines.push(Line::coded(
                code::READ_ONLY_GAME_DATA,
                Tone::Warning,
                "Read-only game data",
            ));
        }
        // No game data at all → the download is offered.
        let no_data = !self.profile.container_present && self.profile.game_dat.is_none();
        // A download that stopped (the container's own record) is offered again.
        let resume = self.profile.container_present && self.profile.download_incomplete;
        if no_data {
            s.lines.push(Line::plain("No game data yet."));
        } else if resume {
            s.lines
                .push(Line::plain("The game data download is not finished."));
        }
        s.folders.push(FolderBox {
            which: FolderKind::Settings,
            label: String::new(),
            path: self.profile.root.display().to_string(),
            note: None,
        });
        if no_data || resume {
            let label = if resume {
                "Resume download"
            } else {
                "Download game data"
            };
            s.default_button(Button::Download, label, self.game_data_writable());
            s.button(Button::Play, "Play", true);
        } else {
            s.default_button(Button::Play, "Play", true);
        }
        s.button(Button::Settings, "Settings and folders", true);
        // Check / repair: only with a container there, and not beside the resume, which
        // brings the missing files.
        if self.profile.container_present && !resume {
            s.button(
                Button::CheckRepair,
                "Check / repair data",
                self.game_data_writable(),
            );
        }
        // Eden's version alone (where Eden is set up is the screen's own box).
        s.footer = vec![self.eden_version.clone()];
        s
    }

    pub(super) fn view_settings(&self) -> Screen {
        let mut s = Screen::new(ScreenId::Settings, "Settings and folders");
        s.lines.push(Line::plain(format!(
            "{} · {}",
            self.game_data_text(),
            human_bytes(self.profile.container_bytes)
        )));
        // The game data rows; the rest behind "Advanced...".
        s.button(Button::GameFiles, "Game files...", true);
        s.button(Button::ChangeFolders, "Change folders...", true);
        s.button(
            Button::ImportEarlier,
            "Import from an earlier Eden...",
            self.has_earlier(),
        );
        s.button(Button::Advanced, "Advanced...", true);
        s.back_button();
        s
    }

    /// Settings → Advanced: the
    /// maintenance rows (Clear cache, Reset) and the network row (Servers);
    /// Back returns to Settings.
    pub(super) fn view_advanced(&self) -> Screen {
        let mut s = Screen::new(ScreenId::Advanced, "Advanced settings");
        s.button(
            Button::ClearCache,
            format!("Clear cache ({})", human_bytes(self.profile.cache_bytes)),
            self.profile.cache_bytes > 0,
        );
        s.button(Button::ResetSettings, "Reset Eden settings", true);
        s.button(Button::Servers, "Servers...", true);
        s.back_button();
        s
    }

    /// Settings → Advanced → Servers: the four fields, what
    /// `Servers::resolve` says of them (its refusal as the screen's line,
    /// and then no OK), "Key file...", "Use retail servers".
    pub(super) fn view_servers(&self) -> Screen {
        let mut s = Screen::new(ScreenId::Servers, "Servers");
        let checked = self.servers.check();
        s.lines.push(match &checked {
            Err(refusal) => Line {
                text: refusal.to_string(),
                tone: Tone::Error,
                code: None,
            },
            Ok(servers) if servers.is_retail() => {
                Line::plain("Retail servers. Fill these in only for a custom server.")
            }
            Ok(servers) if servers.portal_certificate_note().is_some() => {
                Line::warning("Custom servers. Portal over https: its certificate is NOT verified.")
            }
            Ok(_) => Line::plain("Custom servers: click a field to type; Ctrl+V pastes."),
        });
        for field in Field::ALL {
            s.fields.push(FieldBox {
                field,
                label: field.label().to_owned(),
                text: self.servers.shown(field),
                focused: self.servers_focus == Some(field),
                edit: (self.servers_focus == Some(field) && field != Field::Key)
                    .then(|| self.servers_line(field)),
            });
        }
        s.back_button();
        s.button(
            Button::UseRetailServers,
            "Use retail servers",
            self.servers != ServersForm::default(),
        );
        s.button(Button::BrowseKeyFile, "Key file...", true);
        s.default_button(Button::Ok, "OK", checked.is_ok());
        s
    }

    #[allow(clippy::unused_self, reason = "a screen view, as its siblings")]
    pub(super) fn view_preflight(&self) -> Screen {
        let mut s = Screen::new(ScreenId::Preflight, "Checking...");
        s.progress = Some(0);
        s.button(Button::Cancel, "Cancel", true);
        s
    }

    pub(super) fn view_mode(&self) -> Screen {
        let mut s = Screen::new(ScreenId::Mode, "How do you want to start?");
        if let Some(line) = self.ceiling_line(self.profile.game_exe.as_ref()) {
            s.lines.push(line);
        }
        s.lines.extend(
            self.warnings
                .iter()
                .filter(|w| w.code != Some(code::ABOVE_CEILING))
                .cloned(),
        );
        s.default_button(Button::Mode(Mode::Live), "Live", self.live_allowed());
        s.button(Button::Mode(Mode::Explorer), "Explorer", true);
        if self.developer {
            s.button(
                Button::Mode(Mode::OfflineDemo),
                "Offline demo (developer)",
                true,
            );
            s.button(Button::Mode(Mode::Replay), "Replay (developer)", true);
        }
        s.checks.push(CheckRow {
            check: Check::SkipLauncher,
            label: "Skip the launcher next time (hold Shift to see it)".to_owned(),
            ticked: self.skip_tick,
            enabled: true,
        });
        s.back_button();
        s
    }

    pub(super) fn view_problem(&self) -> Screen {
        let Some((problem, context)) = &self.problem else {
            return Screen::new(ScreenId::Problem, "");
        };
        let mut s = Screen::new(ScreenId::Problem, format!("EDEN-{}", problem.code));
        s.lines.push(Line::coded(
            problem.code,
            Tone::Error,
            problem.message.clone(),
        ));
        match context {
            ProblemContext::Marker => {
                // "Start in safe mode" waits for safe mode: a button that does nothing is
                // not shown.
                s.button(Button::Fix(Fix::OpenLogFolder), "Open the log folder", true);
                s.default_button(Button::Fix(Fix::Continue), "Continue", true);
            }
            ProblemContext::BeforeSession => {
                if let Some(step) = super::super::catalogue::next_step(problem.code) {
                    s.lines.push(Line::plain(step));
                }
                s.button(Button::Fix(Fix::OpenLogFolder), "Open the log folder", true);
                s.button(Button::Fix(Fix::Exit), "Exit", true);
                s.default_button(Button::Fix(Fix::Retry), "Back", true);
            }
            ProblemContext::AfterSession => {
                s.button(Button::Fix(Fix::Exit), "Exit", true);
                s.default_button(Button::Fix(Fix::Restart), "Restart Eden", true);
            }
        }
        s.footer = self.version_footer();
        s
    }

    #[allow(clippy::unused_self, reason = "a screen view, as its siblings")]
    pub(super) fn view_starting(&self) -> Screen {
        let mut s = Screen::new(ScreenId::Starting, "Starting...");
        s.progress = Some(0);
        s
    }

    /// The reset's confirmation: one line and Back / Reset (the smallest
    /// screen).
    #[allow(
        clippy::unused_self,
        reason = "one view per screen, called as the others"
    )]
    pub(super) fn view_confirm_reset(&self) -> Screen {
        let mut s = Screen::new(ScreenId::ConfirmReset, "Reset Eden settings?");
        s.lines.push(Line::plain(
            "Eden's settings go back to their defaults. Folders and game data stay as they are.",
        ));
        s.default_button(Button::Back, "Back", true);
        s.button(Button::ResetSettings, "Reset", true);
        s
    }
}
