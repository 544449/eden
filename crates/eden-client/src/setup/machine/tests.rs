//! The tests. Each names its fixture's reason and what makes it fail.
#![allow(clippy::integer_division, reason = "expected progress fractions")]

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::discriminant;
use std::path::PathBuf;

use super::*;
use crate::setup::settings::ServersSettings;
use crate::setup::test_dir::sys;

/// `NEWEST_KNOWN_BUILD` for these fixtures: a neutral build id.
const CEILING: u32 = 12_345;

/// Both default game-data folders hold a container ("Eden's
/// container" alone is offered only then), so the port screen / the download screen routes stay
/// reachable for the tests that walk them; [`no_container`] is the other case.
fn defaults() -> Defaults {
    Defaults {
        install_root: PathBuf::from(sys(r"C:\Users\u\AppData\Local\Eden")),
        portable_root: PathBuf::from(sys(r"D:\Eden\EdenData")),
        present_containers: vec![
            PathBuf::from(sys(r"C:\Users\u\AppData\Local\Eden\eden.container")),
            PathBuf::from(sys(r"D:\Eden\EdenData\eden.container")),
        ],
    }
}

/// [`first_run`] where no default game-data folder holds a container.
fn no_container(detected: Vec<DetectedInstall>) -> Startup {
    let mut start = first_run(detected);
    start.defaults.present_containers.clear();
    start
}

fn exe(build: u32) -> FoundExe {
    FoundExe {
        path: PathBuf::from(sys(r"C:\Games\Guild Wars\Gw.exe")),
        build,
    }
}

fn install(build: Option<u32>, dat: bool) -> DetectedInstall {
    DetectedInstall {
        dir: PathBuf::from(sys(r"C:\Games\Guild Wars")),
        game_dat: dat.then(|| PathBuf::from(sys(r"C:\Games\Guild Wars\Gw_copy.dat"))),
        game_dat_bytes: dat.then_some(4_200_000_000),
        exe: build.map(exe),
    }
}

fn first_run(detected: Vec<DetectedInstall>) -> Startup {
    Startup {
        eden_version: "Eden 0.0.0 (a1b2c3d4e5)".to_owned(),
        newest_known_build: CEILING,
        developer_switch: None,
        shift_held: false,
        developer: false,
        run_marker: None,
        profile: None,
        defaults: defaults(),
        earlier_eden: None,
        detected,
    }
}

fn configured(build: Option<u32>) -> ProfileFacts {
    let mut p = ProfileFacts::defaults(SetupKind::Install, &defaults().install_root);
    p.game_exe = build.map(exe);
    p.game_dat = Some(PathBuf::from(sys(r"C:\Games\Guild Wars\Gw_copy.dat")));
    p.origin = Origin::IngestHead;
    p.cache_bytes = 12_300_000;
    p.container_bytes = 4_181_866_018;
    // A configured profile's ported container is there (with none,
    // "Eden's container" from Settings ports first).
    p.container_present = true;
    p
}

fn returning(profile: ProfileFacts) -> Startup {
    Startup {
        profile: Some(profile),
        ..first_run(vec![install(Some(CEILING), true)])
    }
}

fn screen(m: &Machine) -> Screen {
    m.screen().expect("a launcher screen shows")
}

fn id(m: &Machine) -> Option<ScreenId> {
    m.screen().map(|s| s.id)
}

fn press(m: Machine, b: Button) -> (Machine, Vec<Request>) {
    m.step(Event::Press(b))
}

fn picked(path: &str, state: FolderState, inside: bool) -> PickedFolder {
    PickedFolder {
        path: PathBuf::from(sys(path)),
        state,
        inside_eden_folder: inside,
        holds_container: true,
        free_bytes: Some(120_500_000_000),
    }
}

fn note(s: &Screen, which: FolderKind) -> Option<Line> {
    s.folders.iter().find(|f| f.which == which)?.note.clone()
}

/// Welcome → `kind` → the folders screen → OK → the game-files screen.
fn to_game_files(start: Startup, kind: Button) -> Machine {
    let (m, _) = Machine::start(start);
    let (m, _) = press(m, kind);
    let (m, _) = press(m, Button::Ok);
    assert_eq!(id(&m), Some(ScreenId::GameFiles));
    m
}

/// The port screen of a first run whose install has both files.
fn at_port() -> Machine {
    let m = to_game_files(
        first_run(vec![install(Some(CEILING), true)]),
        Button::Install,
    );
    let (m, _) = press(m, Button::Next);
    let (m, _) = press(m, Button::Next);
    assert_eq!(id(&m), Some(ScreenId::PortGameDat));
    m
}

/// Where Play leads a returning profile whose pre-flight found nothing.
fn at_mode(profile: ProfileFacts) -> Machine {
    let (m, _) = Machine::start(returning(profile));
    let (m, _) = press(m, Button::Play);
    let (m, _) = m.step(Event::PreflightDone(Vec::new()));
    m
}

// ------------------------------------------------------------ start --

/// A developer switch skips the launcher. Fixture: a run marker AND no
/// settings, the two facts that otherwise force a window. Fails when the switch
/// arm in `start` is dropped: the problem screen shows.
#[test]
fn developer_switch_skips_the_launcher() {
    let start = Startup {
        developer_switch: Some("EDEN_MAP=list".to_owned()),
        run_marker: Some(RunMarker::GraphicsStep),
        ..first_run(Vec::new())
    };
    let (m, out) = Machine::start(start);
    assert_eq!(
        out,
        [Request::BypassLauncher {
            switch: "EDEN_MAP=list".to_owned()
        }]
    );
    assert!(m.screen().is_none());
    let (m, out) = press(m, Button::Play);
    assert!(out.is_empty() && m.screen().is_none());
}

/// A run marker opens the problem screen first: `5108`, or `5112` for the
/// graphics step. Continue goes on with the skip-launcher start after a crash, and to the
/// home screen after the graphics step or with Shift held at the start.
#[test]
fn run_marker_opens_the_problem_screen_first() {
    let mut profile = configured(Some(CEILING));
    profile.skip_launcher = Some(Mode::Explorer);
    let start = Startup {
        run_marker: Some(RunMarker::Crashed {
            last_exit: Some("panic at agent_view.rs:12".to_owned()),
        }),
        ..returning(profile.clone())
    };
    let (m, out) = Machine::start(start);
    assert!(out.is_empty(), "expected none");
    let s = screen(&m);
    assert_eq!((s.id, s.heading.as_str()), (ScreenId::Problem, "EDEN-5108"));
    assert!(s.lines.iter().any(|l| l.text.contains("agent_view.rs:12")));
    assert!(s.footer.iter().any(|f| f.contains("Game build 12345")));
    let (m, out) = press(m, Button::Fix(Fix::Continue));
    assert_eq!(out, [Request::RunPreflight]);
    assert_eq!(id(&m), Some(ScreenId::Preflight));

    let (m, _) = Machine::start(Startup {
        run_marker: Some(RunMarker::Crashed { last_exit: None }),
        shift_held: true,
        ..returning(profile.clone())
    });
    let (m, out) = press(m, Button::Fix(Fix::Continue));
    assert!(out.is_empty(), "Shift shows the launcher: {out:?}");
    assert_eq!(id(&m), Some(ScreenId::Home));

    let start = Startup {
        run_marker: Some(RunMarker::GraphicsStep),
        ..returning(profile)
    };
    let (m, _) = Machine::start(start);
    assert_eq!(screen(&m).heading, "EDEN-5112");
    assert!(
        screen(&m).find_button(Button::Fix(Fix::SafeMode)).is_none(),
        "safe mode is not built, so not offered"
    );
    let (m, out) = press(m, Button::Fix(Fix::Continue));
    assert!(out.is_empty(), "no start by itself: {out:?}");
    assert_eq!(id(&m), Some(ScreenId::Home));
}

/// "Skip launcher" goes to the pre-flight screen and starts if everything passes; Shift shows
/// the launcher; no settings shows the welcome screen. Fails when `shift_held` is
/// ignored: the Shift case emits `RunPreflight`.
#[test]
fn skip_launcher_shift_and_no_settings() {
    let mut profile = configured(Some(CEILING));
    profile.skip_launcher = Some(Mode::Explorer);

    let (m, out) = Machine::start(returning(profile.clone()));
    assert_eq!(out, [Request::RunPreflight]);
    assert_eq!(id(&m), Some(ScreenId::Preflight));
    let (m, out) = m.step(Event::PreflightDone(Vec::new()));
    assert_eq!(
        out,
        [
            Request::WriteRunMarker,
            Request::StartSession(Mode::Explorer)
        ]
    );
    assert_eq!(id(&m), Some(ScreenId::Starting));

    let (m, out) = Machine::start(Startup {
        shift_held: true,
        ..returning(profile)
    });
    assert!(out.is_empty(), "expected none");
    assert_eq!(id(&m), Some(ScreenId::Home));

    let (m, out) = Machine::start(first_run(Vec::new()));
    assert!(out.is_empty(), "expected none");
    assert_eq!(id(&m), Some(ScreenId::Welcome));
}

// ------------------------------------------------------ first run --

/// Every first-run screen in order, with an archive and a game executable:
/// The welcome screen → the folders screen → the game-files screen → the data-source screen → the
/// port screen → the account-folders screen → the home screen, and the home screen names the port's
/// origin.
#[test]
fn first_run_walks_every_setup_screen() {
    let (m, _) = Machine::start(first_run(vec![install(Some(CEILING), true)]));
    let (m, out) = press(m, Button::Install);
    assert!(out.is_empty(), "expected none");
    assert_eq!(id(&m), Some(ScreenId::Folders));
    let (m, out) = press(m, Button::Ok);
    let root = defaults().install_root;
    assert_eq!(
        out,
        [
            Request::CreateProfile {
                kind: SetupKind::Install,
                root: root.clone()
            },
            Request::WriteSetting(Setting::PathsContainer(root.join("eden.container"))),
        ]
    );
    let (m, out) = press(m, Button::Next);
    assert!(out.contains(&Request::WriteSetting(Setting::GameExe(exe(CEILING).path))));
    assert_eq!(id(&m), Some(ScreenId::DataSource));
    let (m, out) = press(m, Button::Next);
    assert_eq!(
        out,
        [Request::WriteSetting(Setting::DataSource(
            DataSource::Container
        ))]
    );
    assert_eq!(id(&m), Some(ScreenId::PortGameDat));
    let (m, out) = press(m, Button::Port);
    assert!(matches!(out.as_slice(), [Request::PortGameDat { .. }]));
    let (m, _) = m.step(Event::Progress { done: 1, total: 4 });
    assert_eq!(screen(&m).progress, Some(PROGRESS_FULL / 4));
    let (m, _) = m.step(Event::JobDone);
    assert_eq!(id(&m), Some(ScreenId::AccountFolders));
    // And the objective runs folder.
    assert_eq!(screen(&m).folders.len(), 4);
    // The account-folders screen's OK goes on to the pre-flight (and the mode screen), not to the
    // home screen.
    let (m, out) = press(m, Button::Ok);
    assert_eq!(out, [Request::RunPreflight]);
    assert_eq!(id(&m), Some(ScreenId::Preflight));
    let (m, _) = press(m, Button::Cancel);
    let s = screen(&m);
    assert_eq!(s.id, ScreenId::Home);
    assert_eq!(s.footer.len(), 1, "Eden's version alone: {:?}", s.footer);
}

/// No archive → the download screen (download); no game executable → the acquire-exe screen.
#[test]
fn missing_game_files_route_to_download_and_acquire_exe() {
    let m = to_game_files(first_run(vec![install(None, false)]), Button::Install);
    let (m, _) = press(m, Button::Next);
    let (m, _) = press(m, Button::Next);
    assert_eq!(id(&m), Some(ScreenId::DownloadData));
    let (m, out) = press(m, Button::Download);
    assert!(matches!(out.as_slice(), [Request::DownloadGameData { .. }]));
    let (m, _) = m.step(Event::JobDone);
    assert_eq!(id(&m), Some(ScreenId::AcquireExe));
    let s = screen(&m);
    assert!(
        !s.is_enabled(Button::FromGameDat),
        "no Gw.dat to take it from"
    );
    assert!(s.is_enabled(Button::FetchExe));
    let (m, out) = press(m, Button::FetchExe);
    assert_eq!(out, [Request::FetchExe]);
    let (m, out) = m.step(Event::ExeReady(exe(CEILING)));
    assert_eq!(
        out,
        [Request::WriteSetting(Setting::GameExe(exe(CEILING).path))]
    );
    assert_eq!(id(&m), Some(ScreenId::AccountFolders));
}

fn none_row(m: &Machine) -> Option<ChoiceRow> {
    screen(m)
        .choices
        .into_iter()
        .find(|c| c.choice == Choice::NoInstall)
}

/// "None" under a detected install sets up without it: no archive and no game
/// executable is taken, and the data-source screen goes on to the download.
///
/// Fails when the choice leaves the install selected: its archive is written and
/// the port screen shows.
#[test]
fn none_under_a_detected_install_downloads_the_game_data() {
    let m = to_game_files(
        no_container(vec![install(Some(CEILING), true)]),
        Button::Install,
    );
    assert!(!none_row(&m).expect("the row").selected, "an install leads");
    let (m, _) = m.step(Event::Choose(Choice::NoInstall));
    let selected: Vec<Choice> = screen(&m)
        .choices
        .iter()
        .filter(|c| c.selected)
        .map(|c| c.choice)
        .collect();
    assert_eq!(selected, [Choice::NoInstall]);
    let (m, out) = press(m, Button::Next);
    assert_eq!(out, [Request::WriteSetting(Setting::GameDat(None))]);
    assert_eq!(m.profile().source, DataSource::Container);
    let (m, _) = press(m, Button::Next);
    assert_eq!(id(&m), Some(ScreenId::DownloadData));
    let (m, _) = press(m, Button::Download);
    let (m, _) = m.step(Event::JobDone);
    assert_eq!(id(&m), Some(ScreenId::AcquireExe));

    let m = to_game_files(no_container(Vec::new()), Button::Install);
    assert_eq!(none_row(&m), None, "nothing detected, nothing to decline");
}

/// A profile saved without an archive opens Settings → "Game files..." on "None",
/// so Next does not take the detected install.
///
/// Fails when the start always selects the first install.
#[test]
fn a_profile_without_an_archive_keeps_none_selected() {
    let mut profile = configured(Some(CEILING));
    profile.game_dat = None;
    let (m, _) = Machine::start(returning(profile));
    let (m, _) = press(m, Button::Settings);
    let (m, _) = press(m, Button::GameFiles);
    assert!(none_row(&m).expect("the row").selected);
    let (_, out) = press(m, Button::Next);
    assert_eq!(out, [Request::WriteSetting(Setting::GameDat(None))]);
}

fn earlier(name: &str, ticked: bool) -> EarlierFile {
    EarlierFile {
        name: name.to_owned(),
        ticked,
    }
}

/// The import screen: shown when an earlier Eden left files; the default ticks (the
/// chat history off) carried as given; Import sends only the ticked; Not now
/// records the offer. Fixture: `Chat\` among the files, the one default-off
/// row. Fails when every tick starts on: `Chat\` is imported.
#[test]
fn import_screen_defaults_and_not_now() {
    let start = Startup {
        earlier_eden: Some(EarlierEden {
            folder: PathBuf::from(sys(r"C:\Users\u\AppData\Local\Eden")),
            files: vec![
                earlier("eden-prefs.txt", true),
                earlier(r"Chat\", false),
                earlier("system-guid.dat", true),
            ],
        }),
        ..first_run(Vec::new())
    };
    let (m, _) = Machine::start(start.clone());
    let (m, _) = press(m, Button::Install);
    let s = screen(&m);
    assert_eq!(s.id, ScreenId::Import);
    let ticks: Vec<bool> = s.checks.iter().map(|c| c.ticked).collect();
    assert_eq!(ticks, [true, false, true]);
    let (m, _) = m.step(Event::Toggle(Check::Import(2)));
    let (m, out) = press(m, Button::Import);
    assert_eq!(
        out,
        [Request::ImportEarlierEden {
            files: vec!["eden-prefs.txt".to_owned()]
        }]
    );
    assert_eq!(id(&m), Some(ScreenId::Folders));

    let (m, _) = Machine::start(start);
    let (m, _) = press(m, Button::Portable);
    let (m, out) = press(m, Button::NotNow);
    assert_eq!(out, [Request::RecordImportOffered]);
    assert_eq!(id(&m), Some(ScreenId::Folders));
}

// --------------------------------------------------------- folders screen --

/// The folders screen has TWO boxes, settings and game data, each with its Change...
/// button. Portable defaults both under `<exe dir>/EdenData`; the game-data default
/// follows the settings folder until it is picked by hand.
#[test]
fn folders_screen_has_two_boxes_and_the_default_follows() {
    let (m, _) = Machine::start(first_run(Vec::new()));
    let (m, _) = press(m, Button::Portable);
    let s = screen(&m);
    let boxes: Vec<(FolderKind, String)> = s
        .folders
        .iter()
        .map(|f| (f.which, f.path.clone()))
        .collect();
    let root = defaults().portable_root;
    assert_eq!(
        boxes,
        [
            (FolderKind::Settings, root.display().to_string()),
            (
                FolderKind::GameData,
                root.join("eden.container").display().to_string()
            ),
        ]
    );
    assert!(s.is_enabled(Button::ChangeFolder(FolderKind::Settings)));
    assert!(s.is_enabled(Button::ChangeFolder(FolderKind::GameData)));

    let (m, out) = press(m, Button::ChangeFolder(FolderKind::Settings));
    assert_eq!(out, [Request::BrowseFolder(FolderKind::Settings)]);
    let (m, out) = m.step(Event::FolderPicked {
        which: FolderKind::Settings,
        folder: picked(r"E:\EdenData", FolderState::Writable, true),
    });
    assert!(
        out.is_empty(),
        "a first-run pick writes nothing yet: {out:?}"
    );
    assert_eq!(
        m.profile().container,
        PathBuf::from(sys(r"E:\EdenData")).join("eden.container")
    );
    // Every folder the account-folders screen shows follows too.
    let p = m.profile();
    let root = PathBuf::from(sys(r"E:\EdenData"));
    for folder in [&p.accounts, &p.logs, &p.captures, &p.objective_runs] {
        assert_eq!(folder.parent(), Some(root.as_path()), "{folder:?}");
    }

    let (m, _) = m.step(Event::FolderPicked {
        which: FolderKind::GameData,
        folder: picked(r"E:\Data", FolderState::Writable, true),
    });
    let (m, _) = m.step(Event::FolderPicked {
        which: FolderKind::Settings,
        folder: picked(r"F:\EdenData", FolderState::Writable, true),
    });
    assert_eq!(
        m.profile().container,
        PathBuf::from(sys(r"E:\Data")),
        "a picked folder stays"
    );
}

/// A change game-data folder event emits a request that writes `[paths] container` and nothing
/// else. Fixture: the folders screen reached from the home screen → Settings (the profile exists,
/// so the pick is a real write), portable with a folder OUTSIDE the Eden folder, so a `5117` note
/// also appears and could tempt a second request. Fails when a game-data pick emits
/// `MoveSettingsFolder`.
#[test]
fn change_game_data_folder_writes_paths_container_only() {
    let mut profile = configured(Some(CEILING));
    profile.kind = SetupKind::Portable;
    let (m, _) = Machine::start(returning(profile));
    let (m, _) = press(m, Button::Settings);
    let (m, _) = press(m, Button::ChangeFolders);
    assert_eq!(id(&m), Some(ScreenId::Folders));
    let (m, out) = m.step(Event::FolderPicked {
        which: FolderKind::GameData,
        folder: picked(r"C:\BigDisk\eden.container", FolderState::Writable, false),
    });
    assert_eq!(
        out,
        [Request::WriteSetting(Setting::PathsContainer(
            PathBuf::from(sys(r"C:\BigDisk\eden.container"))
        ))]
    );
    assert_eq!(
        note(&screen(&m), FolderKind::GameData).and_then(|l| l.code),
        Some(code::OUTSIDE_EDEN_FOLDER)
    );
    let (m, out) = press(m, Button::Ok);
    assert!(out.is_empty(), "expected none");
    assert_eq!(id(&m), Some(ScreenId::Settings));
}

/// `4503`: a folder failing the probe is refused: a note, no request, and
/// the path is not taken; OK goes on with the folder kept.
/// Fails when the `NotWritable` early return is skipped: the path is taken.
#[test]
fn not_writable_folder_is_refused() {
    let (m, _) = Machine::start(first_run(Vec::new()));
    let (m, _) = press(m, Button::Install);
    let (m, out) = m.step(Event::FolderPicked {
        which: FolderKind::GameData,
        folder: picked(r"Z:\locked", FolderState::NotWritable, false),
    });
    assert!(out.is_empty(), "expected none");
    let s = screen(&m);
    let line = note(&s, FolderKind::GameData).expect("a 4503 note");
    assert_eq!(
        (line.code, line.tone),
        (Some(code::NOT_WRITABLE), Tone::Error)
    );
    assert!(s.is_enabled(Button::Ok));
    assert_ne!(m.profile().container, PathBuf::from(sys(r"Z:\locked")));
    let (m, _) = press(m, Button::Ok);
    assert_ne!(id(&m), Some(ScreenId::Folders));
    assert_ne!(m.profile().container, PathBuf::from(sys(r"Z:\locked")));
}

/// `5117` only under portable and only outside the Eden folder.
/// Three fixtures against the two conditions.
#[test]
fn outside_eden_folder_warns_only_when_portable_and_outside() {
    for (kind, inside, expected) in [
        (Button::Portable, false, Some(code::OUTSIDE_EDEN_FOLDER)),
        (Button::Portable, true, None),
        (Button::Install, false, None),
    ] {
        let (m, _) = Machine::start(first_run(Vec::new()));
        let (m, _) = press(m, kind);
        let (m, _) = m.step(Event::FolderPicked {
            which: FolderKind::GameData,
            folder: picked(r"C:\Data", FolderState::Writable, inside),
        });
        assert_eq!(
            note(&screen(&m), FolderKind::GameData).and_then(|l| l.code),
            expected,
            "{kind:?} inside={inside}"
        );
    }
}

// ------------------------------------------------------------ 4504 --

/// Every event the walk below tries in every state.
fn all_events() -> Vec<Event> {
    use FolderKind::{Accounts, Captures, GameData, Logs, Settings};
    let mut events: Vec<Event> = [
        Button::Install,
        Button::Portable,
        Button::Import,
        Button::NotNow,
        Button::ChangeFolder(Settings),
        Button::ChangeFolder(GameData),
        Button::ChangeFolder(Accounts),
        Button::ChangeFolder(Logs),
        Button::ChangeFolder(Captures),
        Button::Ok,
        Button::Next,
        Button::Back,
        Button::Browse,
        Button::Port,
        Button::UseInPlace,
        Button::Download,
        Button::Later,
        Button::FromGameDat,
        Button::FetchExe,
        Button::Cancel,
        Button::Play,
        Button::Settings,
        Button::CheckRepair,
        Button::Uninstall,
        Button::Mode(Mode::Live),
        Button::Mode(Mode::Explorer),
        Button::Mode(Mode::OfflineDemo),
        Button::Mode(Mode::Replay),
        Button::ChangeFolders,
        Button::ResetSettings,
        Button::ClearCache,
        Button::ImportEarlier,
        Button::Advanced,
        Button::Fix(Fix::Continue),
        Button::Fix(Fix::SafeMode),
        Button::Fix(Fix::OpenLogFolder),
        Button::Fix(Fix::Retry),
        Button::Fix(Fix::Restart),
        Button::Fix(Fix::Exit),
    ]
    .into_iter()
    .map(Event::Press)
    .collect();
    events.extend([
        Event::Toggle(Check::DeleteSource),
        Event::Toggle(Check::SkipLauncher),
        Event::Choose(Choice::Install(0)),
        Event::Choose(Choice::NoInstall),
        Event::Choose(Choice::Source(DataSource::Container)),
        Event::Choose(Choice::Source(DataSource::GameDat)),
        Event::Choose(Choice::Source(DataSource::ContainerThenGameDat)),
        Event::Progress { done: 1, total: 2 },
        Event::Speed(1),
        Event::JobDone,
        Event::CheckDone(CheckedFiles {
            checked: 2,
            total: 2,
            damaged: 1,
            stopped: false,
        }),
        repaired(1, 1, 1, 1),
        Event::PreflightDone(Vec::new()),
        Event::GameWindowPresented,
        Event::Detected(vec![install(None, true)]),
        Event::FolderPicked {
            which: GameData,
            folder: picked(r"R:\dvd\eden.container", FolderState::ReadOnly, false),
        },
    ]);
    events
}

/// The states a walk has reached, bucketed by the fields that tell most of
/// them apart; within a bucket, equality decides.
#[derive(Default)]
struct Seen {
    buckets: HashMap<u64, Vec<Machine>>,
    len: usize,
}

impl Seen {
    /// Adds `m` unless it was reached before or `limit` states are held.
    fn add(&mut self, m: &Machine, limit: usize) -> bool {
        if self.len >= limit {
            return false;
        }
        let bucket = self.buckets.entry(fingerprint(m)).or_default();
        if bucket.contains(m) {
            return false;
        }
        bucket.push(m.clone());
        self.len = self.len.saturating_add(1);
        true
    }
}

/// A hash equal states share.
fn fingerprint(m: &Machine) -> u64 {
    let mut h = DefaultHasher::new();
    discriminant(&m.phase).hash(&mut h);
    if let Phase::Shown(screen) = &m.phase {
        discriminant(screen).hash(&mut h);
    }
    for screen in &m.history {
        discriminant(screen).hash(&mut h);
    }
    (m.selected, &m.import_ticks, m.free_bytes).hash(&mut h);
    (m.configured, m.editing, m.container_picked, m.delete_source).hash(&mut h);
    (m.download_from_home, m.download_paused, m.skip_tick).hash(&mut h);
    (m.warnings.len(), m.folder_notes.len(), m.note.is_some()).hash(&mut h);
    m.job
        .map(|j| (discriminant(&j.kind), j.progress, j.done))
        .hash(&mut h);
    (m.check.stopping, m.check.files.is_some()).hash(&mut h);
    m.check.repair.as_ref().map(discriminant).hash(&mut h);
    m.problem.as_ref().map(|(p, _)| p.code).hash(&mut h);
    m.servers_focus.as_ref().map(discriminant).hash(&mut h);
    let p = &m.profile;
    (&p.root, &p.container, &p.game_dat).hash(&mut h);
    (p.container_present, p.cache_bytes, p.container_bytes).hash(&mut h);
    (p.download_incomplete, p.game_exe.as_ref().map(|e| e.build)).hash(&mut h);
    discriminant(&p.kind).hash(&mut h);
    discriminant(&p.container_state).hash(&mut h);
    discriminant(&p.source).hash(&mut h);
    p.skip_launcher.as_ref().map(discriminant).hash(&mut h);
    h.finish()
}

/// Breadth-first over every event from `start`: every request emitted.
fn walk(start: Machine, limit: usize) -> Vec<Request> {
    walk_from(start, limit, |_| true)
}

/// [`walk`], keeping only the requests emitted from states `from` accepts.
fn walk_from(start: Machine, limit: usize, from: impl Fn(&Machine) -> bool) -> Vec<Request> {
    let events = all_events();
    let mut seen = Seen::default();
    seen.add(&start, limit);
    let mut queue = std::collections::VecDeque::from([start]);
    let mut requests = Vec::new();
    while let Some(m) = queue.pop_front() {
        for event in &events {
            let (next, out) = m.clone().step(event.clone());
            if from(&m) {
                requests.extend(out);
            }
            if seen.add(&next, limit) {
                queue.push_back(next);
            }
        }
    }
    requests
}

/// A first run whose game-data folder is read-only, the archive present and no
/// game executable: exactly the case that offers Port, Get it from the archive and
/// Download, three writers.
fn read_only_first_run() -> Machine {
    let (m, _) = Machine::start(first_run(vec![install(None, true)]));
    let (m, _) = press(m, Button::Install);
    let (m, out) = m.step(Event::FolderPicked {
        which: FolderKind::GameData,
        folder: picked(r"R:\dvd\eden.container", FolderState::ReadOnly, false),
    });
    assert!(out.is_empty(), "expected none");
    m
}

/// `4504` is a state: a note, OK enabled, Play enabled, and **no container
/// writer request ever**, over every reachable state. Positive control: the
/// same walk from a writable folder DOES emit writers, so the walk reaches
/// them. Fails when `game_data_writable` is dropped from `after_source`: the port
/// screen shows and Port emits `PortGameDat`.
#[test]
fn read_only_game_data_never_emits_a_writer() {
    let m = read_only_first_run();
    let s = screen(&m);
    let line = note(&s, FolderKind::GameData).expect("a 4504 note");
    assert_eq!(
        (line.code, line.tone),
        (Some(code::READ_ONLY_GAME_DATA), Tone::Warning)
    );
    assert!(s.is_enabled(Button::Ok));

    // Through the game-files screen/the data-source screen straight to the acquire-exe screen with
    // its writers disabled, then the account-folders screen, the home screen.
    let (m, _) = press(m, Button::Ok);
    let (m, _) = press(m, Button::Next);
    let (m, _) = press(m, Button::Next);
    assert_eq!(
        id(&m),
        Some(ScreenId::AcquireExe),
        "the port screen is skipped"
    );
    let s = screen(&m);
    assert!(!s.is_enabled(Button::FromGameDat) && !s.is_enabled(Button::FetchExe));
    let (m, _) = press(m, Button::Later);
    let (m, _) = press(m, Button::Ok);
    let (m, _) = press(m, Button::Cancel);
    let s = screen(&m);
    assert_eq!(s.id, ScreenId::Home);
    assert!(s.is_enabled(Button::Play));
    assert!(!s.is_enabled(Button::CheckRepair));
    assert!(
        s.lines
            .iter()
            .any(|l| l.code == Some(code::READ_ONLY_GAME_DATA))
    );
    let (_, out) = press(m, Button::Play);
    assert_eq!(out, [Request::RunPreflight]);

    // Back: the welcome screen can be reached again and another
    // kind picked, which starts a fresh profile whose folder is writable;
    // the rule holds for every state whose game data is still read-only.
    let read_only = |m: &Machine| m.profile().container_state == FolderState::ReadOnly;
    let writers: Vec<Request> = walk_from(read_only_first_run(), 3000, read_only)
        .into_iter()
        .filter(Request::is_container_writer)
        .collect();
    assert!(writers.is_empty(), "{writers:?}");

    let (m, _) = Machine::start(first_run(vec![install(None, true)]));
    let (m, _) = press(m, Button::Install);
    let control = walk(m, 3000);
    assert!(
        control
            .iter()
            .any(|r| matches!(r, Request::PortGameDat { .. }))
            && control.iter().any(|r| matches!(r, Request::FetchExe)),
        "the control walk reaches the writers"
    );
}

// ------------------------------------------------------ game-files screen --

/// The game-files screen names no build: no line at all for a supported install, and only
/// a build above the ceiling carries `5116` (its words name no number; the log does).
/// Fixture: the boundary, `N` and `N + 1`. Fails when the comparison is `>=`: `N` warns.
#[test]
fn game_files_screen_shows_builds_and_the_ceiling() {
    let m = to_game_files(
        first_run(vec![install(Some(CEILING), true)]),
        Button::Install,
    );
    let s = screen(&m);
    assert!(s.lines.is_empty(), "{:?}", s.lines);
    assert!(
        s.choices
            .iter()
            .any(|c| c.label.ends_with(" · Gw.exe · Gw.dat")),
        "{:?}",
        s.choices
    );

    let m = to_game_files(
        first_run(vec![install(Some(CEILING + 1), true)]),
        Button::Install,
    );
    let s = screen(&m);
    let line = s
        .lines
        .iter()
        .find(|l| l.code == Some(code::ABOVE_CEILING))
        .expect("a 5116 line");
    assert!(
        !line.text.contains("12346") && !line.text.contains("12345"),
        "{}",
        line.text
    );
    assert!(
        s.choices
            .iter()
            .any(|c| c.label.contains("Gw.exe (newer than Eden supports)"))
    );
}

/// The data-source screen records each of the three sources as `[data] source`, and the
/// two archive sources are refused without an archive. Fails when
/// `needs_game_dat` is dropped from the choice's `enabled`: the no-archive case
/// records `gw-dat`.
#[test]
fn data_source_screen_records_each_source() {
    for source in DataSource::ALL {
        let m = to_game_files(
            first_run(vec![install(Some(CEILING), true)]),
            Button::Install,
        );
        let (m, _) = press(m, Button::Next);
        assert_eq!(screen(&m).choices.len(), 3);
        let (m, _) = m.step(Event::Choose(Choice::Source(source)));
        let (_, out) = press(m, Button::Next);
        assert_eq!(
            out.first(),
            Some(&Request::WriteSetting(Setting::DataSource(source))),
            "{source:?}"
        );
    }
    let m = to_game_files(
        first_run(vec![install(Some(CEILING), false)]),
        Button::Install,
    );
    let (m, _) = press(m, Button::Next);
    let (m, _) = m.step(Event::Choose(Choice::Source(DataSource::GameDat)));
    let (_, out) = press(m, Button::Next);
    assert_eq!(
        out.first(),
        Some(&Request::WriteSetting(Setting::DataSource(
            DataSource::Container
        )))
    );
    assert_eq!(
        DataSource::ALL.map(DataSource::as_str),
        ["container", "gw-dat", "container-then-gw-dat"]
    );
}

// ------------------------------------------------------------ port screen --

/// The port screen's delete box exists and is OFF by default, and Port carries its
/// value. Fails when `after_source` sets `delete_source: true`.
#[test]
fn port_screen_delete_box_defaults_off() {
    let m = at_port();
    let s = screen(&m);
    assert_eq!(s.id, ScreenId::PortGameDat);
    let row = s
        .checks
        .iter()
        .find(|c| c.check == Check::DeleteSource)
        .expect("the delete box");
    assert!(!row.ticked);
    // The size only when the disk is short of it.
    assert!(s.lines.iter().all(|l| !l.text.starts_with("Needs about")));
    let (_, out) = press(m.clone(), Button::Port);
    assert_eq!(
        out,
        [Request::PortGameDat {
            game_dat: PathBuf::from(sys(r"C:\Games\Guild Wars\Gw_copy.dat")),
            container: defaults().install_root.join("eden.container"),
            delete_source: false,
        }]
    );
    let (m, _) = m.step(Event::Toggle(Check::DeleteSource));
    let (m, out) = press(m, Button::Port);
    assert!(matches!(
        out.as_slice(),
        [Request::PortGameDat {
            delete_source: true,
            ..
        }]
    ));
    let row = screen(&m)
        .checks
        .into_iter()
        .find(|c| c.check == Check::DeleteSource)
        .expect("the delete box");
    assert!(!row.enabled, "not toggleable while the port runs");
    // "Use it in place" is today's EDEN_GAME_DAT route.
    let m = at_port();
    let (_, out) = press(m, Button::UseInPlace);
    assert_eq!(
        out,
        [Request::WriteSetting(Setting::DataSource(
            DataSource::GameDat
        ))]
    );
}

/// **the port screen counts while it runs, Cancel returns its
/// buttons, and success marks the container present** — clearing the
/// profile's archive only when the delete box was ticked.
///
/// Catches: no count line or bar, a Cancel that leaves the Cancel-only screen,
/// a `JobDone` that leaves `container_present` false, an archive setting
/// cleared with the box unticked.
#[test]
fn port_screen_counts_cancels_and_marks_the_container() {
    let (m, _) = press(at_port(), Button::Port);
    assert!(
        screen(&m)
            .lines
            .iter()
            .any(|l| l.text == "Reading Gw.dat..."),
        "before the first count"
    );
    let (m, _) = m.step(Event::Progress {
        done: 1_000,
        total: 4_000,
    });
    let s = screen(&m);
    assert_eq!(s.progress, Some(PROGRESS_FULL / 4));
    assert!(
        s.lines.iter().any(|l| l.text == "Copied 25 %."),
        "{:?}",
        s.lines
    );
    // Cancel: the request, and Back / Use it in place / Port again.
    let (m, out) = press(m, Button::Cancel);
    assert_eq!(out, [Request::CancelJob]);
    let s = screen(&m);
    assert_eq!(s.progress, None);
    assert!(s.find_button(Button::Port).is_some());
    assert!(s.find_button(Button::Cancel).is_none());
    // A late outcome of the cancelled job changes nothing.
    let (m, out) = m.step(Event::JobDone);
    assert!(out.is_empty(), "expected none");
    assert_eq!(id(&m), Some(ScreenId::PortGameDat));

    // Success, box unticked: present, the archive kept.
    let (m, _) = press(at_port(), Button::Port);
    let (m, out) = m.step(Event::JobDone);
    assert!(m.profile().container_present);
    assert!(m.profile().game_dat.is_some());
    assert!(!out.contains(&Request::WriteSetting(Setting::GameDat(None))));
    // Ticked: the profile no longer names the deleted source.
    let (m, _) = at_port().step(Event::Toggle(Check::DeleteSource));
    let (m, _) = press(m, Button::Port);
    let (m, out) = m.step(Event::JobDone);
    assert!(m.profile().container_present);
    assert_eq!(m.profile().game_dat, None);
    assert!(out.contains(&Request::WriteSetting(Setting::GameDat(None))));
}

/// Ticked, but the port kept the source (records failed to read): the
/// profile still names the archive that is still there, and the outcome
/// maps to that event; a finished port does not clear it.
#[test]
fn a_port_that_kept_its_source_keeps_the_game_dat_setting() {
    use crate::setup::port::{PortOutcome, PortUpdate};
    let kept = PortUpdate::Finished(PortOutcome::Ported {
        records: 2,
        ingested: 1,
        already_held: 0,
        failed: 1,
        source_deleted: Some(Err("kept".to_owned())),
    });
    assert_eq!(kept.event(), Some(Event::PortDoneSourceKept));
    let m = at_port();
    let (m, _) = m.step(Event::Toggle(Check::DeleteSource));
    let (m, _) = press(m, Button::Port);
    let (m, out) = m.step(Event::PortDoneSourceKept);
    assert!(m.profile().container_present);
    assert!(m.profile().game_dat.is_some());
    assert!(!out.contains(&Request::WriteSetting(Setting::GameDat(None))));
}

// ------------------------------------------------------------ mode screen --

/// `5116`: the home screen and the mode screen name both builds; Live stays enabled and a Live
/// press starts the
/// session, Explorer too. Fixture: `N + 1`, with `N` as the control.
/// Fails when `live_allowed` returns `false`: the Live press emits nothing.
#[test]
fn above_ceiling_warns_and_still_offers_live() {
    let (m, _) = Machine::start(returning(configured(Some(CEILING + 1))));
    let s = screen(&m);
    assert!(s.lines.iter().any(|l| l.code == Some(code::ABOVE_CEILING)
        && l.text == "This game version is newer than Eden supports"));
    assert!(s.is_enabled(Button::Play));
    let (m, _) = press(m, Button::Play);
    let (m, _) = m.step(Event::PreflightDone(Vec::new()));
    let s = screen(&m);
    assert_eq!(s.id, ScreenId::Mode);
    assert!(s.is_enabled(Button::Mode(Mode::Live)));
    assert!(s.is_enabled(Button::Mode(Mode::Explorer)));
    let (_, out) = press(m, Button::Mode(Mode::Live));
    assert_eq!(
        out,
        [Request::WriteRunMarker, Request::StartSession(Mode::Live)]
    );
    let m = at_mode(configured(Some(CEILING + 1)));
    let (_, out) = press(m, Button::Mode(Mode::Explorer));
    assert_eq!(
        out,
        [
            Request::WriteRunMarker,
            Request::StartSession(Mode::Explorer)
        ]
    );

    // A saved Live above the ceiling starts too, as at the ceiling; the live flow warns.
    let mut profile = configured(Some(CEILING + 1));
    profile.skip_launcher = Some(Mode::Live);
    let (m, _) = Machine::start(returning(profile));
    let (_, out) = m.step(Event::PreflightDone(Vec::new()));
    assert!(out.contains(&Request::StartSession(Mode::Live)), "{out:?}");

    let m = at_mode(configured(Some(CEILING)));
    let (_, out) = press(m, Button::Mode(Mode::Live));
    assert_eq!(
        out,
        [Request::WriteRunMarker, Request::StartSession(Mode::Live)]
    );
}

/// The mode screen's skip box writes the setting with the mode; developer modes show only
/// with the developer flag.
#[test]
fn mode_screen_skip_box_and_developer_modes() {
    let m = at_mode(configured(Some(CEILING)));
    assert!(screen(&m).find_button(Button::Mode(Mode::Replay)).is_none());
    let (m, _) = m.step(Event::Toggle(Check::SkipLauncher));
    let (_, out) = press(m, Button::Mode(Mode::Explorer));
    assert_eq!(
        out,
        [
            Request::WriteSetting(Setting::SkipLauncher(Some(Mode::Explorer))),
            Request::WriteRunMarker,
            Request::StartSession(Mode::Explorer),
        ]
    );

    let (m, _) = Machine::start(Startup {
        developer: true,
        ..returning(configured(Some(CEILING)))
    });
    let (m, _) = press(m, Button::Play);
    let (m, _) = m.step(Event::PreflightDone(Vec::new()));
    let (_, out) = press(m, Button::Mode(Mode::Replay));
    assert_eq!(
        out,
        [Request::WriteRunMarker, Request::StartSession(Mode::Replay)]
    );
}

// ------------------------------- pre-flight screen, problem screen, hand-over --

/// A blocking pre-flight finding opens the problem screen with its code; a warning is shown
/// on the mode screen. Back returns to the home screen.
#[test]
fn preflight_failure_opens_the_problem_screen() {
    let (m, _) = Machine::start(returning(configured(Some(CEILING))));
    let (m, _) = press(m, Button::Play);
    let (m, _) = m.step(Event::PreflightDone(vec![
        Finding {
            code: 5110,
            message: "The game has been updated since Eden last ported its data.".to_owned(),
            blocking: false,
        },
        Finding {
            code: 5402,
            message: "Gw.exe was not found.".to_owned(),
            blocking: true,
        },
    ]));
    let s = screen(&m);
    assert_eq!((s.id, s.heading.as_str()), (ScreenId::Problem, "EDEN-5402"));
    let (m, _) = press(m, Button::Fix(Fix::Retry));
    assert_eq!(id(&m), Some(ScreenId::Home));

    let (m, _) = press(m, Button::Play);
    let (m, _) = m.step(Event::PreflightDone(vec![Finding {
        code: 5110,
        message: "updated".to_owned(),
        blocking: false,
    }]));
    assert!(screen(&m).lines.iter().any(|l| l.code == Some(5110)));
}

/// A pre-flight failure a new user can fix says how: the problem screen's
/// next line names the launcher path (Back, then Settings and folders, then
/// the button), not only what went wrong.
/// **Fails if** the screen shows the reason alone (Back is its only way on).
#[test]
fn a_fixable_preflight_failure_says_where_to_fix_it() {
    for (code, button) in [
        (5102, "Game files..."),
        (2501, "Game files..."),
        (5403, "Game files..."),
        (4503, "Change folders..."),
    ] {
        let (m, _) = Machine::start(returning(configured(Some(CEILING))));
        let (m, _) = press(m, Button::Play);
        let (m, _) = m.step(Event::PreflightDone(vec![Finding {
            code,
            message: "reason".to_owned(),
            blocking: true,
        }]));
        let s = screen(&m);
        assert!(
            s.lines
                .iter()
                .any(|l| l.text.contains("Settings and folders") && l.text.contains(button)),
            "EDEN-{code}: {:?}",
            s.lines
        );
    }
}

/// The client's order: the launcher shows "Starting.." while
/// the game window is made and closes on its first present; a session error
/// re-opens the problem screen with Restart and Exit. The button that ends
/// Eden says so, there and after a start that failed.
#[test]
fn hand_over_and_session_failure() {
    let m = at_mode(configured(Some(CEILING)));
    let (m, _) = press(m, Button::Mode(Mode::Explorer));
    assert_eq!(id(&m), Some(ScreenId::Starting));
    let (m, out) = m.step(Event::GameWindowPresented);
    assert_eq!(out, [Request::CloseLauncher]);
    assert!(m.screen().is_none());
    let (m, _) = m.step(Event::SessionFailed(Problem {
        code: code::SESSION_ERROR,
        message: "EDEN-1001 the connection was lost".to_owned(),
    }));
    let s = screen(&m);
    assert_eq!(s.heading, "EDEN-5109");
    assert!(s.is_enabled(Button::Fix(Fix::Restart)));
    let exit = |s: &Screen| {
        s.find_button(Button::Fix(Fix::Exit))
            .map(|b| b.label.clone())
    };
    assert_eq!(exit(&s).as_deref(), Some("Exit"));
    let (m, out) = press(m, Button::Fix(Fix::Restart));
    assert_eq!(out, [Request::RestartEden]);
    assert!(m.screen().is_none());

    let m = at_mode(configured(Some(CEILING)));
    let (m, _) = press(m, Button::Mode(Mode::Explorer));
    let (m, _) = m.step(Event::StartFailed(Problem {
        code: 5111,
        message: "No graphics device supports Vulkan 1.3.".to_owned(),
    }));
    assert_eq!(screen(&m).heading, "EDEN-5111");
    assert_eq!(exit(&screen(&m)).as_deref(), Some("Exit"));
    let (m, out) = press(m, Button::Fix(Fix::Exit));
    assert_eq!(out, [Request::Exit]);
    assert!(m.screen().is_none());
}

// ---------------------------------------------------- Settings actions --

/// Reset emits only `ResetSettings`, after its confirmation;
/// Back from the
/// confirmation resets nothing. Clear cache shows the size and emits only
/// `ClearCache`, with no confirmation, and is disabled at zero. Fails when
/// Reset also emits `ClearCache`, or when Settings' Reset emits `ResetSettings`
/// at once (no confirmation). Both live on Settings → Advanced, which Back
/// leaves for Settings.
#[test]
fn settings_reset_and_clear_cache() {
    let (m, _) = Machine::start(returning(configured(Some(CEILING))));
    let (m, _) = press(m, Button::Settings);
    assert!(screen(&m).find_button(Button::ClearCache).is_none());
    let (m, _) = press(m, Button::Advanced);
    let s = screen(&m);
    assert_eq!(s.id, ScreenId::Advanced);
    let row = s.find_button(Button::ClearCache).expect("Clear cache");
    assert_eq!(row.label, "Clear cache (12.3 MB)");
    let (m, out) = press(m, Button::ResetSettings);
    assert!(out.is_empty(), "confirmed first: {out:?}");
    let s = screen(&m);
    assert_eq!(s.id, ScreenId::ConfirmReset);
    assert_eq!(
        s.buttons.iter().find(|b| b.default).map(|b| b.button),
        Some(Button::Back),
        "Enter does not reset"
    );
    let (m, out) = press(m, Button::Back);
    assert!(out.is_empty(), "expected none");
    assert_eq!(id(&m), Some(ScreenId::Advanced));
    let (m, _) = press(m, Button::ResetSettings);
    let (m, out) = press(m, Button::ResetSettings);
    assert_eq!(out, [Request::ResetSettings]);
    assert_eq!(id(&m), Some(ScreenId::Advanced));
    let (m, out) = press(m, Button::ClearCache);
    assert_eq!(out, [Request::ClearCache]);
    assert!(!screen(&m).is_enabled(Button::ClearCache));
    let (m, out) = press(m, Button::ClearCache);
    assert!(out.is_empty(), "expected none");
    let (m, _) = press(m, Button::Back);
    assert_eq!(id(&m), Some(ScreenId::Settings));
}

/// A press the screen does not show is ignored (what is drawn is what is
/// accepted).
#[test]
fn a_press_the_screen_does_not_show_is_ignored() {
    let (m, _) = Machine::start(first_run(Vec::new()));
    let before = m.clone();
    for b in [
        Button::Play,
        Button::Port,
        Button::Mode(Mode::Live),
        Button::ResetSettings,
    ] {
        let (next, out) = press(m.clone(), b);
        assert!(out.is_empty(), "{b:?}");
        assert_eq!(next, before, "{b:?}");
    }
}

#[test]
fn helpers() {
    assert_eq!(human_bytes(999), "999 B");
    assert_eq!(human_bytes(12_300_000), "12.3 MB");
    assert_eq!(human_bytes(4_181_866_018), "4.1 GB");
    assert_eq!(progress_of(1, 0), 0);
    assert_eq!(progress_of(5, 4), PROGRESS_FULL);
    assert_eq!(progress_of(1, 2), PROGRESS_FULL / 2);
}

// ---------------------------------------------------- data source --

/// With no container in the game-data folder,
/// The data-source screen preselects "Container, then Gw.dat", and its Next goes past the port
/// screen / the download screen
/// (no port) to the account-folders screen, whose OK runs the pre-flight and lands on the mode
/// screen.
/// "Eden's container" is offered there too, not
/// preselected. With a container present it is preselected (fixture:
/// [`defaults`]).
///
/// Fails when `wants_container = source != GameDat` (the port screen shows), or when the
/// account-folders screen's OK goes to the home screen (no `RunPreflight`).
#[test]
fn the_first_run_without_a_container_reaches_the_mode_screen_without_the_port() {
    let m = to_game_files(
        no_container(vec![install(Some(CEILING), true)]),
        Button::Install,
    );
    let (m, _) = press(m, Button::Next);
    let s = screen(&m);
    let row = |source| {
        s.choices
            .iter()
            .find(|c| c.choice == Choice::Source(source))
            .cloned()
            .expect("a source row")
    };
    let container = row(DataSource::Container);
    assert!(container.enabled && !container.selected, "a port, offered");
    assert!(row(DataSource::ContainerThenGameDat).selected);
    assert!(row(DataSource::GameDat).enabled);
    let (m, out) = press(m, Button::Next);
    assert_eq!(
        out,
        [Request::WriteSetting(Setting::DataSource(
            DataSource::ContainerThenGameDat
        ))]
    );
    assert_eq!(id(&m), Some(ScreenId::AccountFolders));
    let (m, out) = press(m, Button::Ok);
    assert_eq!(out, [Request::RunPreflight]);
    let (m, _) = m.step(Event::PreflightDone(Vec::new()));
    assert_eq!(id(&m), Some(ScreenId::Mode));

    let m = to_game_files(
        first_run(vec![install(Some(CEILING), true)]),
        Button::Install,
    );
    let (m, _) = press(m, Button::Next);
    let s = screen(&m);
    let container = s
        .choices
        .iter()
        .find(|c| c.choice == Choice::Source(DataSource::Container))
        .expect("the container row");
    assert!(
        container.enabled && container.selected,
        "a container is there"
    );
}

/// A profile whose game program came with the download has no install to
/// select: the game-files screen's Next keeps the program it has.
/// **Fails if** Next forgets it, and Play then stops with `5402`.
#[test]
fn game_files_without_an_install_keep_the_game_program() {
    let mut profile = configured(Some(CEILING));
    profile.game_dat = None;
    let (m, _) = Machine::start(Startup {
        profile: Some(profile),
        ..first_run(Vec::new())
    });
    let (m, _) = press(m, Button::Settings);
    let (m, _) = press(m, Button::GameFiles);
    let (m, out) = press(m, Button::Next);
    assert_eq!(id(&m), Some(ScreenId::DataSource));
    assert_eq!(m.profile().game_exe, Some(exe(CEILING)));
    assert!(
        !out.iter()
            .any(|r| matches!(r, Request::WriteSetting(Setting::GameExe(_)))),
        "{out:?}"
    );
}

/// Settings → "Game files..." changes the archive and the game executable on a
/// returning run, then the source, and returns to Settings; Back on the game-files
/// screen returns without writing.
///
/// Fixture: another install detected on the game-files screen. Fails when the `(Settings,
/// GameFiles)` arm is dropped (the press does nothing), or when `after_source` ignores `editing`
/// (the data-source screen's Next goes to the port screen / the account-folders screen).
#[test]
fn settings_game_files_changes_game_dat_on_a_returning_run() {
    let (m, _) = Machine::start(returning(configured(Some(CEILING))));
    let (m, _) = press(m, Button::Settings);
    assert!(screen(&m).is_enabled(Button::GameFiles));
    let (m, out) = press(m, Button::GameFiles);
    assert_eq!(out, Vec::<Request>::new());
    assert_eq!(id(&m), Some(ScreenId::GameFiles));
    let (back, out) = press(m.clone(), Button::Back);
    assert_eq!(out, Vec::<Request>::new());
    assert_eq!(id(&back), Some(ScreenId::Settings));

    let other = DetectedInstall {
        dir: PathBuf::from(sys(r"D:\Copies\Game 2")),
        game_dat: Some(PathBuf::from(sys(r"D:\Copies\Game 2\Gw_copy.dat"))),
        game_dat_bytes: None,
        exe: Some(FoundExe {
            path: PathBuf::from(sys(r"D:\Copies\Game 2\Gw.exe")),
            build: CEILING,
        }),
    };
    let (m, _) = m.step(Event::Detected(vec![other.clone()]));
    let (m, out) = press(m, Button::Next);
    assert!(out.contains(&Request::WriteSetting(Setting::GameDat(
        other.game_dat.clone()
    ))));
    assert!(out.contains(&Request::WriteSetting(Setting::GameExe(
        other.exe.clone().expect("exe").path
    ))));
    assert_eq!(id(&m), Some(ScreenId::DataSource));
    let (m, out) = press(m, Button::Next);
    assert!(matches!(
        out.as_slice(),
        [Request::WriteSetting(Setting::DataSource(_))]
    ));
    assert_eq!(id(&m), Some(ScreenId::Settings));
    assert_eq!(m.profile().game_dat, other.game_dat);
}

/// A saved "skip launcher" starts its mode as soon as the pre-flight is clean, Live as the
/// Explorer.
///
/// Fails when `preflight_done` refuses Live: the mode screen, no session.
#[test]
fn a_saved_skip_launcher_starts_its_mode_at_once() {
    for mode in [Mode::Live, Mode::Explorer] {
        let mut profile = configured(Some(CEILING));
        profile.skip_launcher = Some(mode);
        let (m, out) = Machine::start(returning(profile));
        assert_eq!(out, [Request::RunPreflight]);
        let (m, out) = m.step(Event::PreflightDone(Vec::new()));
        assert!(out.contains(&Request::StartSession(mode)), "{mode:?}");
        assert_eq!(screen(&m).id, ScreenId::Starting, "{mode:?}");
    }
}

// ------------------------------------------------ Back --

fn has_back(m: &Machine) -> bool {
    screen(m).is_enabled(Button::Back)
}

/// Every screen with a previous screen has Back,
/// and Back keeps what was chosen. The first run with an earlier Eden and
/// two installs, walked forward, then back to the welcome screen and forward again: the
/// tick (the import screen), the game-data folder (the folders screen), the install (the game-files
/// screen) and the source
/// (the data-source screen) are all still as chosen.
///
/// Fails when `go` remembers nothing (the import screen shows no Back), or when the
/// welcome screen's pick always starts the profile over (the game-data folder is the
/// default again).
#[test]
fn back_walks_the_first_run_and_keeps_every_choice() {
    let mut second = install(Some(CEILING), true);
    second.dir = PathBuf::from(sys(r"D:\GW2"));
    // A synthetic install, never opened: its archive is the folder's.
    second.game_dat = Some(second.dir.join("Gw.dat"));
    let start = Startup {
        earlier_eden: Some(EarlierEden {
            folder: PathBuf::from(sys(r"C:\Users\u\AppData\Local\Eden")),
            files: vec![earlier("eden-prefs.txt", true)],
        }),
        ..no_container(vec![install(Some(CEILING), true), second])
    };
    let (m, _) = Machine::start(start);
    assert!(!has_back(&m), "the welcome screen is the first screen");
    let (m, _) = press(m, Button::Install);
    assert!(has_back(&m), "the import screen");
    let (m, _) = m.step(Event::Toggle(Check::Import(0)));
    let (m, _) = press(m, Button::NotNow);
    assert_eq!(id(&m), Some(ScreenId::Folders));
    assert!(has_back(&m), "the folders screen");
    let (m, _) = m.step(Event::FolderPicked {
        which: FolderKind::GameData,
        folder: picked(r"E:\Data", FolderState::Writable, true),
    });
    let (m, _) = press(m, Button::Ok);
    assert!(has_back(&m), "the game-files screen");
    let (m, _) = m.step(Event::Choose(Choice::Install(1)));
    let (m, _) = press(m, Button::Next);
    assert_eq!(id(&m), Some(ScreenId::DataSource));
    let (m, _) = m.step(Event::Choose(Choice::Source(DataSource::GameDat)));

    // Back to the welcome screen, one screen at a time.
    let (m, _) = press(m, Button::Back);
    assert_eq!(id(&m), Some(ScreenId::GameFiles));
    let chosen: Vec<bool> = screen(&m).choices.iter().map(|c| c.selected).collect();
    assert_eq!(
        chosen,
        [false, true, false],
        "the game-files screen's pick is kept"
    );
    let (m, _) = press(m, Button::Back);
    assert_eq!(id(&m), Some(ScreenId::Folders));
    let game_data = |m: &Machine| {
        screen(m)
            .folders
            .iter()
            .find(|f| f.which == FolderKind::GameData)
            .map(|f| f.path.clone())
    };
    assert_eq!(
        game_data(&m).as_deref(),
        Some(sys(r"E:\Data").as_str()),
        "the folders screen's pick is kept"
    );
    let (m, _) = press(m, Button::Back);
    assert_eq!(id(&m), Some(ScreenId::Import));
    assert!(
        !screen(&m).checks[0].ticked,
        "the import screen's tick is kept"
    );
    let (m, _) = press(m, Button::Back);
    assert_eq!(id(&m), Some(ScreenId::Welcome));
    assert!(!has_back(&m));

    // Forward again with the same pick: nothing was lost.
    let (m, _) = press(m, Button::Install);
    let (m, _) = press(m, Button::NotNow);
    assert_eq!(game_data(&m), Some(sys(r"E:\Data")));
    let (m, _) = press(m, Button::Ok);
    let (m, _) = press(m, Button::Next);
    assert_eq!(
        screen(&m)
            .choices
            .iter()
            .find(|c| c.selected)
            .map(|c| c.choice),
        Some(Choice::Source(DataSource::GameDat)),
        "the data-source screen's pick is kept"
    );
}

/// Back on the later first-run screens: the acquire-exe screen and the account-folders screen
/// return to where they
/// came from, the port screen to the data-source screen.
///
/// Fails when the acquire-exe screen and the account-folders screen draw no Back button.
#[test]
fn back_from_acquire_exe_port_and_account_folders() {
    // No game executable: the data-source screen → the acquire-exe screen (Back → the data-source screen),
    // Later → the account-folders screen (Back → the acquire-exe screen).
    let m = to_game_files(no_container(vec![install(None, true)]), Button::Install);
    let (m, _) = press(m, Button::Next);
    let (m, _) = press(m, Button::Next);
    assert_eq!(id(&m), Some(ScreenId::AcquireExe));
    assert!(has_back(&m));
    let (m, _) = press(m, Button::Back);
    assert_eq!(id(&m), Some(ScreenId::DataSource));
    let (m, _) = press(m, Button::Next);
    let (m, _) = press(m, Button::Later);
    assert_eq!(id(&m), Some(ScreenId::AccountFolders));
    assert!(has_back(&m));
    let (m, _) = press(m, Button::Back);
    assert_eq!(id(&m), Some(ScreenId::AcquireExe));

    // A container there: "Eden's container" → the port screen (Back → the data-source screen).
    let m = at_port();
    let (m, _) = press(m, Button::Back);
    assert_eq!(id(&m), Some(ScreenId::DataSource));
}

/// Back from the screens Settings opens returns to Settings, and from
/// Settings to the home screen; the mode screen's Back is the home screen, also on the first run
/// (the setup
/// screens are not behind it).
///
/// Fails when `go` keeps the history across the pre-flight screen (a passing screen does not
/// clear it): the first run's mode-screen Back shows the account-folders screen.
#[test]
fn back_from_settings_edits_and_the_mode_screen() {
    let (m, _) = Machine::start(returning(configured(Some(CEILING))));
    assert!(!has_back(&m), "the home screen");
    let (m, _) = press(m, Button::Settings);
    for (open, shows) in [
        (Button::GameFiles, ScreenId::GameFiles),
        (Button::ChangeFolders, ScreenId::Folders),
    ] {
        let (n, _) = press(m.clone(), open);
        assert_eq!(id(&n), Some(shows));
        let (n, _) = press(n, Button::Back);
        assert_eq!(id(&n), Some(ScreenId::Settings), "{shows:?}");
        let (n, _) = press(n, Button::Back);
        assert_eq!(id(&n), Some(ScreenId::Home));
    }
    // Settings → the game-files screen → the data-source screen → Next lands on Settings, with the
    // home screen behind it.
    let (n, _) = press(m, Button::GameFiles);
    let (n, _) = press(n, Button::Next);
    let (n, _) = press(n, Button::Next);
    assert_eq!(id(&n), Some(ScreenId::Settings));
    let (n, _) = press(n, Button::Back);
    assert_eq!(id(&n), Some(ScreenId::Home));

    // The first run's mode screen: Back is the home screen.
    let m = to_game_files(
        no_container(vec![install(Some(CEILING), true)]),
        Button::Install,
    );
    let (m, _) = press(m, Button::Next);
    let (m, _) = press(m, Button::Next);
    assert_eq!(id(&m), Some(ScreenId::AccountFolders));
    let (m, _) = press(m, Button::Ok);
    let (m, _) = m.step(Event::PreflightDone(Vec::new()));
    assert_eq!(id(&m), Some(ScreenId::Mode));
    let (m, _) = press(m, Button::Back);
    assert_eq!(id(&m), Some(ScreenId::Home));
}

/// The Servers screen round trip — fields typed on the
/// screen go through OK into `eden.toml`'s `[servers]`, and what is read back
/// resolves to the same custom servers (`Servers::resolve`); a combination
/// it refuses shows the refusal and no OK; the pasted key is never drawn;
/// "Use retail servers" empties the table. Hosts are `.invalid` / loopback.
#[test]
fn the_servers_screen_writes_what_resolves_and_refuses_the_rest() {
    use crate::servers::{Servers, ServersInput};
    use crate::setup::settings::Settings;
    use std::fmt::Write as _;

    // A synthetic key blob (version 1, g = 4, an odd modulus, B below it).
    let mut blob = [0xfb_u8; 136];
    blob[..8].copy_from_slice(&[1, 0, 0, 0, 4, 0, 0, 0]);
    blob[72..].fill(0x35);
    let key = blob.iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    });

    let (m, _) = Machine::start(returning(configured(Some(CEILING))));
    let (m, _) = press(m, Button::Settings);
    let (m, _) = press(m, Button::Advanced);
    let (mut m, _) = press(m, Button::Servers);
    assert_eq!(id(&m), Some(ScreenId::Servers));
    assert!(
        screen(&m).is_enabled(Button::Ok),
        "retail: nothing to refuse"
    );
    let typed = |m: Machine, field: Field, text: &str| {
        let (m, _) = m.step(Event::Focus(field));
        m.step(Event::Typed(text.to_owned())).0
    };
    m = typed(m, Field::Auth, "auth.invalid:6112");
    let s = screen(&m);
    assert!(!s.is_enabled(Button::Ok), "a custom host without a key");
    assert!(
        s.lines.iter().any(|l| l.tone == Tone::Error),
        "{:?}",
        s.lines
    );
    m = typed(m, Field::Portal, "127.0.0.1");
    m = typed(m, Field::File, "file1.invalid, file2.invalid");
    m = typed(m, Field::Key, &key);
    let s = screen(&m);
    assert!(s.is_enabled(Button::Ok), "{:?}", s.lines);
    let shown = s
        .fields
        .iter()
        .find(|f| f.field == Field::Key)
        .expect("the key field");
    assert!(
        shown.focused && !shown.text.contains(&key[..16]),
        "the key is not drawn"
    );

    let (m, out) = press(m, Button::Ok);
    assert_eq!(id(&m), Some(ScreenId::Advanced));
    let [Request::WriteSetting(Setting::Servers(written))] = out.as_slice() else {
        panic!("one [servers] write, got {} request(s)", out.len());
    };
    // Into eden.toml and back.
    let mut settings = Settings::new();
    settings.set_servers(written).expect("the table");
    let read = Settings::parse(&settings.to_text())
        .expect("it parses")
        .servers();
    assert_eq!(&read, written);
    let servers = Servers::resolve(&ServersInput {
        auth: read.auth,
        portal: read.portal,
        file: read.file,
        key: read.key,
        ..ServersInput::default()
    })
    .expect("what the screen accepted resolves");
    assert_eq!(
        servers.auth().map(|a| (a.host(), a.port())),
        Some(("auth.invalid", Some(6112)))
    );
    assert_eq!(servers.custom_key().map(|k| *k.blob()), Some(blob));
    assert_eq!(servers.file().len(), 2);

    // The screen opens again with what was saved; retail empties the table.
    let (m, _) = press(m, Button::Servers);
    let (m, _) = press(m, Button::UseRetailServers);
    let (_, out) = press(m, Button::Ok);
    let [Request::WriteSetting(Setting::Servers(retail))] = out.as_slice() else {
        panic!("one [servers] write");
    };
    settings.set_servers(retail).expect("the table");
    assert_eq!(settings.servers(), ServersSettings::default());
}

// ------------------------------------------------------ resume --

/// A download that stopped (the container's record) is offered again on the home screen as
/// "Resume download"; the download screen's button reads Resume and continues it; the end
/// clears the offer. The
/// home screen holds no button that does nothing (no Uninstall).
/// Catches a partial container treated as finished.
#[test]
fn home_offers_to_resume_an_unfinished_download() {
    let mut profile = configured(Some(CEILING));
    profile.game_dat = None;
    profile.download_incomplete = true;
    let (m, _) = Machine::start(returning(profile));
    let s = screen(&m);
    let lines: Vec<&str> = s.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(lines, ["The game data download is not finished."]);
    let resume = s.find_button(Button::Download).expect("the resume");
    assert_eq!(
        (resume.label.as_str(), resume.enabled),
        ("Resume download", true)
    );
    assert!(s.find_button(Button::CheckRepair).is_none(), "the same job");
    assert!(s.find_button(Button::Uninstall).is_none());
    assert!(s.is_enabled(Button::Play), "play while it is unfinished");
    let (m, _) = press(m, Button::Download);
    assert_eq!(id(&m), Some(ScreenId::DownloadData));
    assert!(
        screen(&m)
            .buttons
            .iter()
            .any(|b| b.button == Button::Download && b.label == "Resume")
    );
    let (m, out) = press(m, Button::Download);
    assert!(
        matches!(out.as_slice(), [Request::DownloadGameData { .. }]),
        "{out:?}"
    );
    let (m, _) = m.step(Event::JobDone);
    assert_eq!(id(&m), Some(ScreenId::Home));
    assert!(!m.profile().download_incomplete);
    let s = screen(&m);
    assert!(s.lines.is_empty(), "{:?}", s.lines);
    assert!(s.find_button(Button::Download).is_none());
}

// ------------------------------------------------ check / repair --

fn line_texts(m: &Machine) -> Vec<String> {
    screen(m).lines.into_iter().map(|l| l.text).collect()
}

/// A returning profile whose container is complete, with Check / repair just pressed.
fn checking() -> Machine {
    let mut profile = configured(Some(CEILING));
    profile.game_dat = None;
    let (m, _) = Machine::start(returning(profile));
    let (m, out) = press(m, Button::CheckRepair);
    assert!(
        matches!(out.as_slice(), [Request::CheckGameData { .. }]),
        "{out:?}"
    );
    assert!(!out.iter().any(Request::is_container_writer));
    assert_eq!(id(&m), Some(ScreenId::CheckData));
    m
}

fn repaired(repaired: u64, still_damaged: u64, downloaded: u64, not_served: u64) -> Event {
    Event::RepairDone(RepairCounts {
        repaired,
        still_damaged,
        downloaded,
        not_served,
    })
}

fn checked(checked: u64, damaged: u64) -> Event {
    Event::CheckDone(CheckedFiles {
        checked,
        total: 58_210,
        damaged,
        stopped: checked != 58_210,
    })
}

/// The check counts files under its own heading, the missing files follow, and the result
/// stays until OK, which ends on the home screen.
/// Catches a check that goes straight home, a download screen in its place, or a result
/// that a late job event takes away.
#[test]
fn check_repair_counts_repairs_and_ends_on_a_result() {
    let m = checking();
    assert_eq!(screen(&m).progress, Some(0), "a bar from the first moment");
    let (m, _) = m.step(Event::Progress {
        done: 12_345,
        total: 58_210,
    });
    let s = screen(&m);
    assert_eq!(s.heading, "Checking game data");
    assert_eq!(line_texts(&m), ["12,345 of 58,210 files checked"]);
    assert!(s.progress.is_some_and(|p| p > 0 && p < PROGRESS_FULL));
    let stop = s.find_button(Button::Cancel).expect("a stop button");
    assert_eq!((stop.label.as_str(), stop.enabled), ("Stop", true));

    let (m, out) = m.step(checked(58_210, 0));
    assert!(
        matches!(out.as_slice(), [Request::RepairGameData { .. }]),
        "{out:?}"
    );
    assert!(out.iter().all(Request::is_container_writer));
    assert_eq!(screen(&m).heading, "Looking for missing files");
    let (m, _) = m.step(Event::Progress { done: 3, total: 17 });
    assert_eq!(screen(&m).heading, "Repairing game data");
    assert_eq!(
        line_texts(&m),
        [
            "58,210 files checked: no damage.",
            "3 of 17 missing files downloaded"
        ]
    );
    let (m, _) = m.step(repaired(0, 0, 15, 2));
    let result = [
        "58,210 files checked: no damage.",
        "15 missing files were downloaded.",
        "2 missing files could not be downloaded. Try again later.",
    ];
    assert_eq!(line_texts(&m), result);
    let (m, _) = m.step(Event::JobDone);
    let (m, _) = m.step(Event::Progress { done: 1, total: 2 });
    assert_eq!(line_texts(&m), result, "it stays");
    let s = screen(&m);
    let [ok] = s.buttons.as_slice() else {
        panic!("one button: {:?}", s.buttons);
    };
    assert_eq!((ok.label.as_str(), ok.default), ("OK", true));
    let (m, out) = press(m, ok.button);
    assert_eq!(out, []);
    assert_eq!(id(&m), Some(ScreenId::Home));
    assert!(!m.profile().download_incomplete);

    // Nothing wrong at all.
    let (m, _) = checking().step(checked(58_210, 0));
    let (m, _) = m.step(repaired(0, 0, 0, 0));
    assert_eq!(
        line_texts(&m),
        ["58,210 files checked: no damage.", "No files are missing."]
    );
}

/// Damaged files are counted in the repair and in its result: how many were repaired, how
/// many could not be. They never leave the download marked unfinished; missing ones beside
/// them do.
/// Catches a result that reads as fine over damaged files, or a stopped repair of a
/// complete container that offers "Resume download" in place of Check / repair.
#[test]
fn damaged_files_are_counted_repaired_or_not() {
    let (m, _) = checking().step(checked(58_210, 3));
    assert_eq!(screen(&m).heading, "Repairing game data");
    for (total, count, unfinished) in [
        (3, "1 of 3 damaged files downloaded", false),
        (5, "1 of 5 damaged or missing files downloaded", true),
    ] {
        let (m, _) = m.clone().step(Event::Progress { done: 1, total });
        let checked = "58,210 files checked: 3 are damaged.";
        assert_eq!(line_texts(&m), [checked, count]);
        let (m, _) = press(m, Button::Cancel);
        assert_eq!(
            line_texts(&m),
            [
                checked,
                format!("{count}.").as_str(),
                "Check again to repair the damaged files."
            ]
        );
        assert_eq!(m.profile().download_incomplete, unfinished);
    }
    for (end, lines) in [
        (
            repaired(3, 0, 0, 0),
            &["3 damaged files were repaired.", "No files are missing."][..],
        ),
        (
            repaired(2, 1, 0, 0),
            &[
                "2 damaged files were repaired.",
                "No files are missing.",
                "1 damaged file could not be downloaded. Try again later.",
            ],
        ),
        (
            repaired(1, 2, 1, 1),
            &[
                "1 damaged file was repaired.",
                "1 missing file was downloaded.",
                "2 damaged and 1 missing files could not be downloaded. Try again later.",
            ],
        ),
    ] {
        let (m, _) = m.clone().step(end);
        assert_eq!(line_texts(&m)[1..], *lines);
        assert!(!m.profile().download_incomplete);
    }

    // A stopped check repairs nothing, and says so.
    let (m, _) = press(checking(), Button::Cancel);
    let (m, _) = m.step(checked(120, 1));
    assert_eq!(
        line_texts(&m),
        [
            "120 of 58,210 files checked: 1 is damaged.",
            "Check again to repair the damaged files."
        ]
    );
}

/// Stop in the check waits for its answer, shows it, starts no download, and leaves the data
/// as finished as it was. Stop while missing files are downloaded leaves them to resume;
/// before any is known, not.
/// Catches a stopped check that offers "Resume download" over a complete container, or a
/// stopped repair that hides what is missing.
#[test]
fn a_stopped_check_leaves_the_data_as_it_was() {
    let (m, _) = checking().step(Event::Progress {
        done: 100,
        total: 58_210,
    });
    let (m, out) = press(m, Button::Cancel);
    assert_eq!(out, [Request::CancelJob]);
    assert_eq!(line_texts(&m), ["Stopping..."]);
    assert!(!screen(&m).is_enabled(Button::Cancel));
    let (m, out) = m.step(checked(120, 0));
    assert!(out.is_empty(), "{out:?}");
    assert_eq!(screen(&m).heading, "The check was stopped");
    assert_eq!(
        line_texts(&m),
        ["120 of 58,210 files checked: no damage so far."]
    );
    assert!(!m.profile().download_incomplete);
    let (m, _) = press(m, Button::Back);
    assert!(screen(&m).is_enabled(Button::CheckRepair), "as before it");

    // The last file was read as Stop was pressed.
    let (m, _) = press(checking(), Button::Cancel);
    let (m, out) = m.step(checked(58_210, 0));
    assert!(out.is_empty(), "{out:?}");
    assert_eq!(
        line_texts(&m),
        [
            "58,210 files checked: no damage.",
            "Eden did not finish looking for missing files."
        ]
    );

    for (total, unfinished, text) in [
        (0, false, "Eden did not finish looking for missing files."),
        (17, true, "0 of 17 missing files downloaded."),
    ] {
        let (m, _) = checking().step(checked(58_210, 0));
        let (m, _) = m.step(Event::Progress { done: 0, total });
        let (m, out) = press(m, Button::Cancel);
        assert_eq!(out, [Request::CancelJob]);
        assert_eq!(line_texts(&m)[1], text);
        assert_eq!(m.profile().download_incomplete, unfinished);
        // Its last word comes too late to count.
        let (m, _) = m.step(repaired(0, 0, 17, 0));
        assert_eq!(line_texts(&m)[1], text);
    }
}

/// With no connection the check's result still shows, with the reason beside it, on the
/// result screen and not as a problem; a check that could not start is a problem.
/// Catches a failed repair that hides the check's result.
#[test]
fn a_repair_without_a_connection_keeps_the_checks_result() {
    let problem = || Problem {
        code: code::SESSION_ERROR,
        message: "Repairing needs an internet connection.".to_owned(),
    };
    let (m, _) = checking().step(checked(58_210, 2));
    let (m, _) = m.step(Event::JobFailed(problem()));
    assert_eq!(id(&m), Some(ScreenId::CheckData));
    assert_eq!(
        line_texts(&m),
        [
            "58,210 files checked: 2 are damaged.",
            "Repairing needs an internet connection."
        ]
    );
    assert!(!m.profile().download_incomplete);

    let (m, _) = checking().step(Event::JobFailed(problem()));
    assert_eq!(id(&m), Some(ScreenId::Problem));
}

/// A download that failed part way is offered as one to resume; one that
/// failed before it held anything is not. After it, the download opened from
/// Settings has Later and ends on Settings.
/// **Fails if** the home screen reads as if nothing was kept, or the visit
/// from the home screen is remembered past its end.
#[test]
fn a_download_failed_part_way_is_resumed_and_its_visit_is_over() {
    let failed = |done| {
        let mut profile = configured(Some(CEILING));
        profile.game_dat = None;
        profile.container_present = false;
        let (m, _) = Machine::start(Startup {
            profile: Some(profile),
            ..first_run(Vec::new())
        });
        let (m, _) = press(m, Button::Download);
        let (m, _) = press(m, Button::Download);
        let (m, _) = m.step(Event::Progress { done, total: 10 });
        let (m, _) = m.step(Event::JobFailed(Problem {
            code: code::SESSION_ERROR,
            message: "The connection was lost.".to_owned(),
        }));
        let (m, _) = press(m, Button::Fix(Fix::Retry));
        assert_eq!(id(&m), Some(ScreenId::Home));
        m
    };
    let offer = |m: &Machine| {
        screen(m)
            .find_button(Button::Download)
            .map(|b| b.label.clone())
    };
    assert_eq!(offer(&failed(4)).as_deref(), Some("Resume download"));
    let m = failed(0);
    assert_eq!(offer(&m).as_deref(), Some("Download game data"));

    let (m, _) = press(m, Button::Settings);
    let (m, _) = press(m, Button::GameFiles);
    let (m, _) = press(m, Button::Next);
    let (m, _) = press(m, Button::Next);
    assert_eq!(id(&m), Some(ScreenId::DownloadData));
    assert!(screen(&m).is_enabled(Button::Later));
    let (m, _) = press(m, Button::Download);
    let (m, _) = m.step(Event::JobDone);
    assert_eq!(id(&m), Some(ScreenId::Settings));
}

/// A game program a download brought is taken on any screen by a profile with none (Play's
/// check then finds it); one the user set is kept.
/// Catches the home screen's download leaving the profile without its game program.
#[test]
fn a_downloaded_game_program_is_taken_on_any_screen() {
    let mut profile = configured(None);
    profile.game_dat = None;
    let (m, _) = Machine::start(returning(profile));
    assert_eq!(id(&m), Some(ScreenId::Home));
    let (m, out) = m.step(Event::ExeReady(exe(CEILING)));
    assert_eq!(id(&m), Some(ScreenId::Home));
    assert_eq!(m.profile().game_exe, Some(exe(CEILING)));
    assert!(matches!(
        out.as_slice(),
        [Request::WriteSetting(Setting::GameExe(_))]
    ));
    let (m, out) = m.step(Event::ExeReady(FoundExe {
        path: PathBuf::from(sys(r"D:\other\Gw.exe")),
        build: 1,
    }));
    assert!(out.is_empty(), "the profile's own is kept");
    assert_eq!(m.profile().game_exe, Some(exe(CEILING)));
}

// ------------------------------------------------------ user text --

/// Every text a screen shows a user, but the paths it names.
fn shown_texts(s: &Screen) -> Vec<String> {
    let mut out = vec![s.heading.clone()];
    out.extend(s.lines.iter().map(|l| l.text.clone()));
    out.extend(s.buttons.iter().map(|b| b.label.clone()));
    out.extend(s.choices.iter().map(|c| c.label.clone()));
    out.extend(s.checks.iter().map(|c| c.label.clone()));
    out.extend(s.footer.iter().cloned());
    out.into_iter()
        .map(|t| t.replace("eden.container", "<folder>"))
        .collect()
}

/// No launcher screen but the problem screen names Eden's internals to a user: the
/// container, the file service, the dependency table, a game build or a code, on any
/// screen reached from a first run (with and without an install, the game data
/// read-only) or a returning profile (the game above the ceiling).
/// Catches an internal word put back on any screen.
#[test]
fn no_screen_names_eden_internals_to_a_user() {
    const WORDS: [&str; 6] = [
        "container",
        "file service",
        "dependency",
        "build",
        "EDEN-",
        "12345",
    ];
    let starts = [
        Machine::start(first_run(Vec::new())).0,
        Machine::start(no_container(Vec::new())).0,
        Machine::start(first_run(vec![install(Some(CEILING + 1), true)])).0,
        Machine::start(returning(configured(Some(CEILING + 1)))).0,
        read_only_first_run(),
    ];
    let events = all_events();
    let mut seen = Seen::default();
    for start in &starts {
        seen.add(start, 800);
    }
    let mut queue: std::collections::VecDeque<Machine> = starts.into_iter().collect();
    while let Some(m) = queue.pop_front() {
        if let Some(s) = m.screen()
            && s.id != ScreenId::Problem
        {
            for text in shown_texts(&s) {
                for word in WORDS {
                    assert!(!text.contains(word), "{:?}: {text:?} names {word:?}", s.id);
                }
            }
        }
        for event in &events {
            let next = m.clone().step(event.clone()).0;
            if seen.add(&next, 800) {
                queue.push_back(next);
            }
        }
    }
    assert!(seen.len > 50, "the walk reached {} states", seen.len);
}

/// Each first-run screen's lines for a user with no install: what to do, and nothing
/// else. Catches a line added back or a changed one.
#[test]
fn the_first_run_screens_lines_without_an_install() {
    let lines =
        |m: &Machine| -> Vec<String> { screen(m).lines.iter().map(|l| l.text.clone()).collect() };
    let (m, _) = Machine::start(no_container(Vec::new()));
    assert_eq!(lines(&m), ["How should Eden be set up on this computer?"]);
    let m = to_game_files(no_container(Vec::new()), Button::Install);
    assert_eq!(
        lines(&m),
        [
            "No game installation was found. Next goes on to download the game data; \
          Browse... is optional."
        ]
    );
    let (m, _) = press(m, Button::Next);
    assert_eq!(id(&m), Some(ScreenId::DataSource));
    assert_eq!(
        lines(&m),
        ["No Gw.dat was found: Next downloads the game data."]
    );
    let (m, _) = press(m, Button::Next);
    assert_eq!(id(&m), Some(ScreenId::DownloadData));
    assert_eq!(
        lines(&m),
        [format!(
            "Game data folder: {}",
            sys(r"C:\Users\u\AppData\Local\Eden\eden.container")
        )]
    );

    let (m, _) = Machine::start(returning(configured(Some(CEILING))));
    assert!(lines(&m).is_empty(), "home: {:?}", lines(&m));
    assert_eq!(screen(&m).footer, ["Eden 0.0.0 (a1b2c3d4e5)"]);
    let (p, _) = press(m.clone(), Button::Play);
    assert_eq!(id(&p), Some(ScreenId::Preflight));
    assert!(lines(&p).is_empty(), "pre-flight: {:?}", lines(&p));
    let (m, _) = press(m, Button::Settings);
    assert_eq!(
        lines(&m),
        [format!(
            "Game data: {} (Eden's game data) · 4.1 GB",
            sys(r"C:\Users\u\AppData\Local\Eden\eden.container")
        )]
    );
    let (m, _) = press(m, Button::Advanced);
    let (m, _) = press(m, Button::ResetSettings);
    assert_eq!(
        lines(&m),
        ["Eden's settings go back to their defaults. Folders and game data stay as they are."]
    );
}
