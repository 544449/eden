//! The wiring's tests: Explorer and Live reach their run functions
//! (a stubbed runner), Live only from a press, the hand-over seen from
//! the wiring, the typed-path answers, and the settings writes (one key,
//! nothing else). No window, no network; every folder is a temp folder.
#![allow(clippy::arithmetic_side_effects, reason = "fixture offsets and counts")]

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use eden_client::setup::machine::{
    Button, Defaults, Event, Finding, Fix, FoundExe, Mode, ProfileFacts, Request, ScreenId,
    Setting, SetupKind, Startup,
};
use eden_client::setup::settings::{PathKey, SETTINGS_FILE, Settings};
use eden_link::net::LauncherPick;
use eden_platform::picker::PickKind;
use eden_platform::{GameStart, LauncherAction, LauncherHandler, LauncherInput, LauncherKey};

use super::super::args::EdenArgs;
use super::super::back::BackTwice;
use super::{CONTINUE_AFTER, Runners, Wiring, relaunch_args, write_setting};

/// A fresh temp folder, removed on drop.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("eden-wiring-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Records which runner was asked, with the archive it was handed; builds
/// no window (an `Err`, which the wiring shows on the problem screen). `dialog` is what the
/// OS dialog answers; `failure` what the session's ending record holds.
#[derive(Clone, Default)]
struct Stub {
    calls: Rc<RefCell<Vec<String>>>,
    dialog: Rc<RefCell<Option<PathBuf>>>,
    relaunched: Rc<RefCell<Vec<Vec<OsString>>>>,
    failure: Rc<RefCell<Option<String>>>,
    art_reads: Rc<RefCell<Vec<PathBuf>>>,
    /// What the pre-flight answers, and the profile roots it was asked for.
    findings: Rc<RefCell<Vec<Finding>>>,
    preflights: Rc<RefCell<Vec<PathBuf>>>,
    /// The containers a download was started into, and its script.
    downloads: Rc<RefCell<Vec<PathBuf>>>,
    repairs: Rc<RefCell<Vec<PathBuf>>>,
    script: Arc<Script>,
    /// The containers a fetch of the game program was started into (over [`Self::script`]).
    fetches: Rc<RefCell<Vec<PathBuf>>>,
}

impl Runners for Stub {
    fn preflight(&mut self, profile: &ProfileFacts) -> Vec<Finding> {
        self.preflights.borrow_mut().push(profile.root.clone());
        self.findings.borrow().clone()
    }

    fn start_login_reads(&mut self, game_dat: &Path, exe: &Path) {
        self.calls
            .borrow_mut()
            .push(format!("reads {} {}", game_dat.display(), exe.display()));
    }

    fn end_login_reads(&mut self) {
        let writers = self.downloads.borrow().len()
            + self.repairs.borrow().len()
            + self.fetches.borrow().len();
        self.calls
            .borrow_mut()
            .push(format!("reads end before writer {writers}"));
    }

    fn explorer(&mut self, game_dat: Option<PathBuf>) -> Result<GameStart, String> {
        self.calls
            .borrow_mut()
            .push(format!("explorer {game_dat:?}"));
        Err("stub explorer".to_owned())
    }

    fn live(
        &mut self,
        _pick: LauncherPick,
        game_dat: Option<PathBuf>,
    ) -> Result<GameStart, String> {
        self.calls.borrow_mut().push(format!("live {game_dat:?}"));
        Err("stub live".to_owned())
    }

    fn pick(&mut self, _kind: PickKind, _start: Option<&Path>) -> Option<PathBuf> {
        self.dialog.borrow_mut().take()
    }

    fn relaunch(&mut self, args: &[OsString]) -> Result<(), String> {
        self.relaunched.borrow_mut().push(args.to_vec());
        Ok(())
    }

    fn session_failure(&mut self, _mark: u64) -> Option<String> {
        self.failure.borrow().clone()
    }

    fn read_art(&mut self, exe: &Path) -> Option<eden_ui::canvas::launcher::LauncherArt> {
        self.art_reads.borrow_mut().push(exe.to_path_buf());
        Some(eden_ui::canvas::launcher::LauncherArt {
            logo: eden_ui::canvas::Image {
                w: 4,
                h: 4,
                rgba: vec![0xFF; 64],
            },
            folder: None,
            shadows: None,
        })
    }

    fn download(
        &mut self,
        container: &Path,
        _pick: LauncherPick,
    ) -> eden_client::setup::download::DownloadJob {
        self.downloads.borrow_mut().push(container.to_path_buf());
        eden_client::setup::download::DownloadJob::start(scripted_chain(container, &self.script))
    }

    fn repair(
        &mut self,
        container: &Path,
        _pick: LauncherPick,
        damaged: Vec<eden_core::AssetId>,
    ) -> eden_client::setup::download::DownloadJob {
        self.repairs.borrow_mut().push(container.to_path_buf());
        eden_client::setup::download::DownloadJob::start_repair(
            scripted_chain(container, &self.script),
            damaged,
        )
    }

    fn fetch_exe(
        &mut self,
        container: &Path,
        _pick: LauncherPick,
    ) -> eden_client::setup::download::ExeJob {
        self.fetches.borrow_mut().push(container.to_path_buf());
        eden_client::setup::download::ExeJob::start(scripted_chain(container, &self.script))
    }
}

/// The real container at `container` (its writer records the
/// announcement and the origin) under a scripted file service: no
/// socket ([`DeadTransport`]), no host.
fn scripted_chain(
    container: &Path,
    script: &Arc<Script>,
) -> eden_client::setup::download::OpenChain {
    use eden_client::setup::machine::{Problem, code};
    let container = container.to_path_buf();
    let script = Arc::clone(script);
    Box::new(move || {
        let real = eden_store::bootstrap_with_transport(Some(&container), Arc::new(DeadTransport))
            .map_err(|e| Problem {
                code: code::SESSION_ERROR,
                message: e.to_string(),
            })?;
        let real = Arc::new(real);
        let source: Arc<dyn eden_store::AssetSource> =
            Arc::new(eden_store::CompositeSource::new(vec![
                Arc::new(Held(Arc::clone(&real))),
                Arc::new(eden_store::WriteThroughSource::new(
                    script,
                    Arc::new(Held(Arc::clone(&real))),
                )),
            ]));
        let chain: Box<dyn eden_client::image::FillChain> = Box::new(Scripted { real, source });
        Ok(chain)
    })
}

/// The scripted service's dependency table and executable ids; it names
/// files `1..=FILES`.
const TABLE: u32 = 50;
const EXE: u32 = 9_000;
const FILES: u32 = 6;
/// A baseId the table converts to file 3.
const MOVED: u32 = 100;

/// The scripted file service: serves nothing until [`Self::gate`] lets it
/// (1: the table, 2: everything), so the test sees each phase on screen.
#[derive(Debug, Default)]
struct Script {
    gate: std::sync::atomic::AtomicU8,
    served: std::sync::Mutex<std::collections::BTreeSet<u64>>,
    /// Ids the service does not have.
    refused: std::sync::Mutex<std::collections::BTreeSet<u64>>,
}

/// The scripted dependency table: a zero header, then `[file, baseId, 0]` per file;
/// [`MOVED`] is a baseId whose file is now 3.
fn table_bytes() -> Vec<u8> {
    let mut out = 0u32.to_le_bytes().to_vec();
    for (file, base) in (1..=FILES).map(|f| (f, f)).chain([(3, MOVED)]) {
        for word in [file, base, 0] {
            out.extend_from_slice(&word.to_le_bytes());
        }
    }
    out
}

/// What the scripted service sends for a file.
fn file_bytes(id: u64) -> Vec<u8> {
    let mut out = b"file".to_vec();
    out.extend_from_slice(&id.to_le_bytes());
    out
}

impl Script {
    fn served(&self) -> std::collections::BTreeSet<u64> {
        self.served
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn serve(&self, id: eden_core::AssetId) -> Result<eden_store::Asset, eden_store::StoreError> {
        let raw = id.raw();
        let level = if raw == u64::from(TABLE) { 1 } else { 2 };
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while self.gate.load(std::sync::atomic::Ordering::Acquire) < level {
            if std::time::Instant::now() > until {
                return Err(eden_store::StoreError::Unavailable { origin: "scripted" });
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        if self.refused.lock().expect("lock").contains(&raw) {
            return Err(eden_store::StoreError::NotFound {
                id,
                origin: "scripted",
            });
        }
        let bytes = if level == 1 {
            table_bytes()
        } else {
            file_bytes(raw)
        };
        self.served
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(raw);
        Ok(eden_store::Asset {
            id,
            bytes: Arc::from(bytes.into_boxed_slice()),
            provenance: eden_store::Provenance::Fixture,
            verification: eden_store::Verification::Unchecked,
        })
    }
}

impl eden_store::AssetSource for Script {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn fetch(
        &self,
        req: eden_store::FetchRequest,
    ) -> eden_store::BoxFuture<'_, Result<eden_store::Asset, eden_store::StoreError>> {
        Box::pin(async move { self.serve(req.id) })
    }

    fn probe(&self, _id: eden_core::AssetId) -> eden_store::Presence {
        eden_store::Presence::Unknown
    }

    fn fetch_many(
        &self,
        _ids: Vec<eden_core::AssetId>,
        _out: std::sync::mpsc::SyncSender<eden_store::Completion>,
    ) -> eden_store::BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// The real container alone, as a source and as a store: what it lacks, or was told is
/// damaged, is not found (its own network arm is never asked).
#[derive(Debug)]
struct Held(Arc<eden_store::Provisioning>);

impl eden_store::AssetSource for Held {
    fn name(&self) -> &'static str {
        "held"
    }

    fn fetch(
        &self,
        req: eden_store::FetchRequest,
    ) -> eden_store::BoxFuture<'_, Result<eden_store::Asset, eden_store::StoreError>> {
        if self.probe(req.id) == eden_store::Presence::Present {
            return self.0.source().fetch(req);
        }
        let missing = eden_store::StoreError::NotFound {
            id: req.id,
            origin: "held",
        };
        Box::pin(std::future::ready(Err(missing)))
    }

    fn probe(&self, id: eden_core::AssetId) -> eden_store::Presence {
        self.0.source().probe(id)
    }

    fn fetch_many(
        &self,
        _ids: Vec<eden_core::AssetId>,
        _out: std::sync::mpsc::SyncSender<eden_store::Completion>,
    ) -> eden_store::BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

impl eden_store::AssetStore for Held {
    fn name(&self) -> &'static str {
        "held"
    }

    fn put(
        &self,
        id: eden_core::AssetId,
        bytes: Arc<[u8]>,
    ) -> eden_store::BoxFuture<'_, Result<(), eden_store::StoreError>> {
        Box::pin(std::future::ready(self.0.replace(id, bytes)))
    }
}

/// [`Script`] behind a real container and its writer.
struct Scripted {
    real: Arc<eden_store::Provisioning>,
    source: Arc<dyn eden_store::AssetSource>,
}

impl eden_client::image::FillChain for Scripted {
    fn server_ids(
        &self,
        _timeout: std::time::Duration,
    ) -> Result<eden_store::ServerIds, eden_store::StoreError> {
        Ok(eden_store::ServerIds {
            manifest_id: 0,
            latest_exe_id: EXE,
            depend_table_id: TABLE,
        })
    }

    fn source(&self) -> &Arc<dyn eden_store::AssetSource> {
        &self.source
    }

    fn record_announcement(
        &self,
        ids: eden_store::ServerIds,
    ) -> Result<(), eden_store::StoreError> {
        self.real.record_announcement(ids)
    }

    fn record_download(
        &self,
        state: eden_store::DownloadState,
    ) -> Result<(), eden_store::StoreError> {
        self.real.record_download(state)
    }

    fn distrust(&self, ids: &[eden_core::AssetId]) {
        self.real.distrust(ids);
    }

    fn replace(
        &self,
        id: eden_core::AssetId,
        bytes: Arc<[u8]>,
    ) -> Result<(), eden_store::StoreError> {
        self.real.replace(id, bytes)
    }

    fn checkpoint(&self) -> Result<(), eden_store::StoreError> {
        self.real.checkpoint()
    }

    fn wire_bytes(&self) -> u64 {
        0
    }

    fn throughput(&self) -> Option<eden_store::net::Throughput> {
        None
    }

    fn container_bytes(&self) -> Option<u64> {
        None
    }

    fn close(self: Box<Self>) -> Result<(), eden_store::StoreError> {
        let Self { real, source } = *self;
        drop(source);
        Arc::into_inner(real).expect("the last holder").close()
    }
}

/// A transport that opens nothing: the container's writer is built, no
/// socket is.
#[derive(Debug)]
struct DeadTransport;

impl eden_network::transport::FileTransport for DeadTransport {
    fn connect(
        &self,
        addr: eden_network::transport::NetAddress,
        _notify: Arc<dyn eden_network::transport::SocketNotifySink>,
    ) -> eden_network::transport::BoxFuture<
        '_,
        Result<eden_network::transport::ConnectionId, eden_network::error::NetworkError>,
    > {
        Box::pin(async move {
            Err(eden_network::error::NetworkError::ConnectFailed {
                host: addr.host,
                port: addr.port,
                source: std::io::Error::from(std::io::ErrorKind::ConnectionRefused),
            })
        })
    }

    fn send(
        &self,
        conn: eden_network::transport::ConnectionId,
        _bytes: &[u8],
    ) -> Result<(), eden_network::error::NetworkError> {
        Err(eden_network::error::NetworkError::NotConnected { id: conn.get() })
    }

    fn disconnect(&self, _conn: eden_network::transport::ConnectionId) {}

    fn set_nagling(&self, _conn: eden_network::transport::ConnectionId, _on: bool) {}
}

fn startup(root: &Path, profile: Option<ProfileFacts>) -> Startup {
    Startup {
        eden_version: "Eden test".to_owned(),
        newest_known_build: 39_167,
        developer_switch: None,
        shift_held: false,
        developer: false,
        run_marker: None,
        profile,
        defaults: Defaults {
            install_root: root.join("install"),
            portable_root: root.join("EdenData"),
            present_containers: Vec::new(),
        },
        earlier_eden: None,
        detected: Vec::new(),
    }
}

/// A set-up profile under `root`, its archive named.
fn set_up(root: &Path) -> ProfileFacts {
    let mut facts = ProfileFacts::defaults(SetupKind::Install, &root.join("install"));
    facts.game_dat = Some(root.join("gw").join("Gw.dat"));
    facts
}

fn wiring(root: &Path, profile: Option<ProfileFacts>) -> (Wiring<Stub>, Stub) {
    let stub = Stub::default();
    let w = Wiring::new(
        startup(root, profile),
        stub.clone(),
        root.to_path_buf(),
        None,
        EdenArgs::default(),
    );
    (w, stub)
}

fn shown(w: &Wiring<Stub>) -> Option<ScreenId> {
    w.machine()
        .and_then(eden_client::setup::machine::Machine::screen)
        .map(|s| s.id)
}

/// The home screen → Play → (the pre-flight, answered) the mode screen →
/// Explorer or Live reaches that mode's runner, with the profile's archive,
/// and only it.
///
/// Fails when `RunPreflight` is left unanswered, `StartSession(Explorer)` sets
/// `Pending::Live` (or Live's `Pending::Explorer`), or `take_game` calls no
/// runner.
#[test]
fn each_mode_reaches_its_runner() {
    for (mode, runner) in [(Mode::Explorer, "explorer"), (Mode::Live, "live")] {
        let t = Temp::new(runner);
        let facts = set_up(&t.0);
        let game_dat = facts.game_dat.clone();
        let (mut w, stub) = wiring(&t.0, Some(facts));
        assert_eq!(shown(&w), Some(ScreenId::Home), "{runner}");
        w.send(Event::Press(Button::Play));
        assert_eq!(
            shown(&w),
            Some(ScreenId::Mode),
            "{runner}: the pre-flight was answered"
        );
        let action = w.send(Event::Press(Button::Mode(mode)));
        assert_eq!(action, LauncherAction::OpenGame, "{runner}");
        assert_eq!(shown(&w), Some(ScreenId::Starting), "{runner}");
        assert!(w.take_game().is_err(), "the stub builds no window");
        assert_eq!(*stub.calls.borrow(), vec![format!("{runner} {game_dat:?}")]);
    }
}

/// A saved skip-launcher choice, Live or Explorer, starts at once (the window's first
/// action). Without one, the mode screen's Enter starts Live.
///
/// Fails when Enter is not mapped to the default button, or when the wiring's
/// `live_chosen` wall knows only the press.
#[test]
fn a_saved_skip_launcher_live_starts_at_once_and_enter_starts_live() {
    let t = Temp::new("skip-live");
    let (mut w, stub) = wiring(&t.0, Some(set_up(&t.0)));
    assert_ne!(w.opened(), LauncherAction::OpenGame);
    w.send(Event::Press(Button::Play));
    assert_eq!(shown(&w), Some(ScreenId::Mode));
    assert!(stub.calls.borrow().is_empty(), "no runner was asked");
    // The client acts on key-up: Enter down presses Live, up starts it.
    assert_eq!(
        w.input(LauncherInput::Key(LauncherKey::Enter)),
        LauncherAction::Redraw
    );
    assert!(stub.calls.borrow().is_empty(), "nothing on key-down");
    assert_eq!(
        w.input(LauncherInput::KeyReleased(LauncherKey::Enter)),
        LauncherAction::OpenGame
    );
    assert!(w.take_game().is_err());
    assert_eq!(stub.calls.borrow().len(), 1);
    assert!(stub.calls.borrow()[0].starts_with("live"));

    for (mode, runner) in [(Mode::Live, "live"), (Mode::Explorer, "explorer")] {
        let mut facts = set_up(&t.0);
        facts.skip_launcher = Some(mode);
        let (mut w, stub) = wiring(&t.0, Some(facts));
        assert_eq!(w.opened(), LauncherAction::OpenGame, "{mode:?}");
        assert!(w.take_game().is_err());
        assert_eq!(stub.calls.borrow().len(), 1);
        assert!(stub.calls.borrow()[0].starts_with(runner), "{mode:?}");
    }
}

/// The crash report continues by itself after its seconds, into the saved skip-launcher
/// start; a key or a press stops it, a move does not. The graphics report waits.
///
/// Fails when `input` leaves `continuing`.
#[test]
fn the_crash_report_continues_by_itself_unless_touched() {
    use eden_client::setup::machine::RunMarker;
    let t = Temp::new("crash-continue");
    let opened = |marker: RunMarker| {
        let mut facts = set_up(&t.0);
        facts.skip_launcher = Some(Mode::Live);
        let mut start = startup(&t.0, Some(facts));
        start.run_marker = Some(marker);
        let mut w = Wiring::new(
            start,
            Stub::default(),
            t.0.clone(),
            None,
            EdenArgs::default(),
        );
        w.opened();
        w
    };
    let label = |w: &Wiring<Stub>| {
        let screen = w.screen().expect("a screen");
        let row = screen
            .buttons
            .into_iter()
            .find(|b| b.button == Button::Fix(Fix::Continue));
        row.expect("Continue").label
    };
    let crashed = || RunMarker::Crashed { last_exit: None };
    let later = std::time::Instant::now() + CONTINUE_AFTER + CONTINUE_AFTER;

    let mut w = opened(crashed());
    assert_eq!(label(&w), "Continue (10)");
    w.input(LauncherInput::PointerMoved { x: 1.0, y: 1.0 });
    assert_eq!(w.continue_tick(later), LauncherAction::OpenGame);

    let mut w = opened(crashed());
    let action = w.input(LauncherInput::Key(LauncherKey::VolumeDown));
    assert_eq!(action, LauncherAction::Redraw);
    assert_eq!(label(&w), "Continue");
    assert_eq!(w.continue_tick(later), LauncherAction::Stay);
    assert_eq!(shown(&w), Some(ScreenId::Problem));

    let mut w = opened(RunMarker::GraphicsStep);
    assert_eq!(label(&w), "Continue");
    assert_eq!(w.continue_tick(later), LauncherAction::Stay);
}

/// The held start (Android): a saved skip-launcher Explorer waits on the
/// pre-flight screen for the start window; a volume key in it is the
/// pre-flight's Cancel (the home screen), else the window's end starts it.
#[test]
fn a_volume_key_in_the_held_start_shows_the_launcher() {
    let t = Temp::new("held-start");
    let held = |t: &Temp| {
        let mut facts = set_up(&t.0);
        facts.skip_launcher = Some(Mode::Explorer);
        let start = startup(&t.0, Some(facts));
        Wiring::start(
            start,
            Stub::default(),
            (t.0.clone(), None),
            EdenArgs::default(),
            true,
        )
    };
    let mut w = held(&t);
    assert_ne!(w.opened(), LauncherAction::OpenGame, "the auto-start waits");
    assert_eq!(shown(&w), Some(ScreenId::Preflight));
    w.input(LauncherInput::Key(LauncherKey::VolumeDown));
    assert_eq!(shown(&w), Some(ScreenId::Home));

    let mut w = held(&t);
    w.input(LauncherInput::Key(LauncherKey::Enter));
    assert_eq!(
        shown(&w),
        Some(ScreenId::Preflight),
        "another key changes nothing"
    );
    let later = std::time::Instant::now() + eden_platform::START_KEY_WINDOW;
    assert_eq!(w.release_preflight(later), LauncherAction::OpenGame);
}

/// `facts` with a saved start of `mode` and a game program.
fn saved(mut facts: ProfileFacts, mode: Mode) -> ProfileFacts {
    facts.skip_launcher = Some(mode);
    facts.game_exe = Some(FoundExe {
        path: facts.root.join("Gw.exe"),
        build: 1,
    });
    facts
}

/// A start with `facts` whose pre-flight waits when `hold`, and its calls.
fn started(root: &Path, facts: ProfileFacts, hold: bool) -> (Wiring<Stub>, Stub) {
    let stub = Stub::default();
    let w = Wiring::start(
        startup(root, Some(facts)),
        stub.clone(),
        (root.to_path_buf(), None),
        EdenArgs::default(),
        hold,
    );
    (w, stub)
}

/// The login screen's files are read during a saved Live start's wait, from
/// the archive and program it hands over, and Live itself starts only after
/// the wait. Nothing is read with the launcher shown, for the explorer, or
/// without an archive or a program.
///
/// Fails when the constructor starts no reads, or starts them for any saved
/// mode or for a start that does not wait.
#[test]
fn a_waiting_saved_live_start_reads_the_login_screens_files() {
    let t = Temp::new("login-reads");
    let live = saved(set_up(&t.0), Mode::Live);
    let reads = format!(
        "reads {} {}",
        live.game_dat.as_ref().expect("set up").display(),
        live.game_exe.as_ref().expect("saved").path.display()
    );
    let (mut w, stub) = started(&t.0, live.clone(), true);
    assert_eq!(
        *stub.calls.borrow(),
        std::slice::from_ref(&reads),
        "during the wait"
    );
    assert!(stub.preflights.borrow().is_empty(), "still waiting");
    let later = std::time::Instant::now() + 2 * eden_platform::START_KEY_WINDOW;
    assert_eq!(w.release_preflight(later), LauncherAction::OpenGame);
    let _ = w.take_game();
    let calls = stub.calls.borrow().clone();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls.first(), Some(&reads));
    assert!(
        calls.iter().skip(1).all(|c| c.starts_with("live ")),
        "{calls:?}"
    );

    let mut shown = live.clone();
    shown.skip_launcher = None;
    let mut no_archive = live.clone();
    no_archive.game_dat = None;
    let mut no_program = live.clone();
    no_program.game_exe = None;
    for (case, facts, hold) in [
        ("the launcher shown", shown, true),
        ("no wait", live, false),
        ("the explorer", saved(set_up(&t.0), Mode::Explorer), true),
        ("no archive", no_archive, true),
        ("no program", no_program, true),
    ] {
        let (_w, stub) = started(&t.0, facts, hold);
        assert!(stub.calls.borrow().is_empty(), "{case}: {:?}", stub.calls);
    }
}

/// A volume key opens the launcher while the reads may still run: they end
/// before anything writes the game data.
///
/// Fails when `carry_out` does not end them.
#[test]
fn the_login_reads_end_before_the_launcher_changes_the_game_data() {
    let t = Temp::new("login-reads-end");
    let facts = saved(set_up(&t.0), Mode::Live);
    let (container, game_dat) = (facts.container.clone(), t.0.join("no-such.dat"));
    for request in [
        Request::PortGameDat {
            game_dat: game_dat.clone(),
            container: container.clone(),
            delete_source: true,
        },
        Request::DownloadGameData {
            container: container.clone(),
        },
        Request::RepairGameData {
            container: container.clone(),
        },
        Request::ExtractExeFromGameDat { game_dat },
        Request::FetchExe,
    ] {
        let (mut w, stub) = started(&t.0, facts.clone(), true);
        // The jobs need not wait: the scripted service serves all.
        (stub.script.gate).store(2, std::sync::atomic::Ordering::Release);
        w.input(LauncherInput::Key(LauncherKey::VolumeDown));
        assert_eq!(shown(&w), Some(ScreenId::Home));
        assert_eq!(stub.calls.borrow().len(), 1, "only the reads so far");
        let what = format!("{request:?}");
        w.carry_out(request);
        assert_eq!(
            stub.calls.borrow().get(1).map(String::as_str),
            Some("reads end before writer 0"),
            "{what}"
        );
    }
}

/// Every start's clock runs from its press, or from the saved mode's own
/// start, to the game window's first frame, which ends it.
///
/// Fails when `send` or the constructor begins no clock, `game_presented` does
/// not end it, or `release_preflight` charges nothing.
#[test]
fn a_start_is_timed_from_its_press_or_the_saved_mode_to_the_first_frame() {
    let t = Temp::new("start-clock");
    let (mut w, _) = wiring(&t.0, Some(set_up(&t.0)));
    w.send(Event::Press(Button::Play));
    w.send(Event::Press(Button::Mode(Mode::Live)));
    let _ = w.take_game();
    let line = crate::start_clock::finish("test").expect("the press began it");
    assert!(line.starts_with("start (press) "), "{line}");
    assert!(line.contains("launcher's last frame "), "{line}");
    // The checks ran at Play, before this press.
    assert!(!line.contains("checks"), "{line}");

    let mut facts = set_up(&t.0);
    facts.skip_launcher = Some(Mode::Explorer);
    let held = |facts| {
        Wiring::start(
            startup(&t.0, Some(facts)),
            Stub::default(),
            (t.0.clone(), None),
            EdenArgs::default(),
            true,
        )
    };
    let later = std::time::Instant::now() + 2 * eden_platform::START_KEY_WINDOW;
    let mut w = held(facts.clone());
    assert_eq!(w.release_preflight(later), LauncherAction::OpenGame);
    let _ = w.take_game();
    let line = crate::start_clock::finish("test").expect("the saved mode began it");
    assert!(line.starts_with("start (saved mode) "), "{line}");
    for step in [
        "wait for a volume key ",
        "checks ",
        "launcher's last frame ",
    ] {
        assert!(line.contains(step), "{step}: {line}");
    }

    let mut w = held(facts);
    w.release_preflight(later);
    let _ = w.take_game();
    w.game_presented();
    assert_eq!(crate::start_clock::finish("test"), None, "ended");
}

/// The phone's Back: an open typed path closes alone; a screen behind which
/// another waits goes back to it; on the home, first and problem screens the
/// second press ends Eden; the start's check is cancelled; Starting ignores
/// it. The PC's Escape still does nothing on any of them.
#[test]
fn the_phone_s_back_closes_one_thing_and_ends_eden_on_the_first_screen() {
    let t = Temp::new("phone-back");
    let back = |w: &mut Wiring<Stub>| w.input(LauncherInput::Key(LauncherKey::Back));

    let (mut w, _) = wiring(&t.0, None);
    assert_eq!(back(&mut w), LauncherAction::Redraw, "the first run asks");
    assert_eq!(back(&mut w), LauncherAction::Exit, "the first run");
    w.send(Event::Press(Button::Install));
    w.send(Event::Press(Button::ChangeFolder(
        eden_client::setup::machine::FolderKind::Settings,
    )));
    assert!(w.typing.is_some());
    assert_eq!(back(&mut w), LauncherAction::Redraw);
    assert!(w.typing.is_none(), "the typed path alone");
    assert_eq!(shown(&w), Some(ScreenId::Folders));
    back(&mut w);
    assert_eq!(shown(&w), Some(ScreenId::Welcome));

    let (mut w, _) = wiring(&t.0, Some(set_up(&t.0)));
    w.send(Event::Press(Button::Settings));
    w.send(Event::Press(Button::Advanced));
    w.send(Event::Press(Button::Servers));
    for behind in [ScreenId::Advanced, ScreenId::Settings, ScreenId::Home] {
        assert_ne!(back(&mut w), LauncherAction::Exit);
        assert_eq!(shown(&w), Some(behind));
    }
    assert_eq!(
        w.input(LauncherInput::Key(LauncherKey::Escape)),
        LauncherAction::Stay,
        "the PC's Escape"
    );
    assert_eq!(back(&mut w), LauncherAction::Redraw, "the home screen asks");
    assert_eq!(back(&mut w), LauncherAction::Exit, "the home screen");
    w.send(Event::Press(Button::Play));
    w.send(Event::Press(Button::Mode(Mode::Explorer)));
    assert_eq!(shown(&w), Some(ScreenId::Starting));
    assert_eq!(back(&mut w), LauncherAction::Stay);
    w.game_failed("no window");
    assert_eq!(shown(&w), Some(ScreenId::Problem));
    assert_ne!(back(&mut w), LauncherAction::Exit, "its Back button");
    assert_eq!(shown(&w), Some(ScreenId::Home));

    let mut start = startup(&t.0, Some(set_up(&t.0)));
    start.run_marker = Some(eden_client::setup::machine::RunMarker::GraphicsStep);
    let stub = Stub::default();
    let mut w = Wiring::new(start, stub, t.0.clone(), None, EdenArgs::default());
    assert_eq!(shown(&w), Some(ScreenId::Problem));
    assert_eq!(back(&mut w), LauncherAction::Redraw, "the report asks");
    assert_eq!(back(&mut w), LauncherAction::Exit, "last time's report");

    let mut facts = set_up(&t.0);
    facts.skip_launcher = Some(Mode::Explorer);
    let mut w = Wiring::start(
        startup(&t.0, Some(facts)),
        Stub::default(),
        (t.0.clone(), None),
        EdenArgs::default(),
        true,
    );
    assert_eq!(shown(&w), Some(ScreenId::Preflight));
    assert_ne!(back(&mut w), LauncherAction::Exit);
    assert_eq!(shown(&w), Some(ScreenId::Home), "the held start stops");
}

/// The phone's first Back on the home screen shows its text for two seconds
/// and no more. A tap, another key or a Back that goes back a screen takes it
/// back; the release of the key and a move do not.
#[test]
fn the_phone_s_first_back_asks_and_anything_else_takes_it_back() {
    use std::time::Duration;
    let t = Temp::new("phone-back-twice");
    let (mut w, _) = wiring(&t.0, Some(set_up(&t.0)));
    let back = |w: &mut Wiring<Stub>| w.input(LauncherInput::Key(LauncherKey::Back));
    let line = |w: &Wiring<Stub>| w.toast.as_ref().map(|(line, ..)| line.clone());
    let asked = Some("Press Back again to exit".to_owned());

    let now = std::time::Instant::now();
    assert_eq!(w.back_exit(now), LauncherAction::Redraw);
    assert_eq!(line(&w), asked);
    assert_eq!(shown(&w), Some(ScreenId::Home), "nothing else");
    let gone = now + Duration::from_secs(2);
    assert_eq!(w.toast_tick(gone), LauncherAction::Redraw);
    assert_eq!(line(&w), None, "the text goes");
    assert_eq!(w.back_exit(gone), LauncherAction::Redraw, "too late: asks");

    let tap = LauncherInput::PointerPressed {
        x: 1.0,
        y: 1.0,
        shift: false,
        double: false,
    };
    for other in [
        tap,
        LauncherInput::Key(LauncherKey::Escape),
        LauncherInput::Text("a".to_owned()),
    ] {
        w.back = BackTwice::default();
        back(&mut w);
        assert_eq!(line(&w), asked);
        assert_eq!(w.input(other), LauncherAction::Redraw);
        assert_eq!(line(&w), None, "taken back");
        assert_eq!(back(&mut w), LauncherAction::Redraw, "a first one again");
    }
    w.input(LauncherInput::KeyReleased(LauncherKey::Back));
    w.input(LauncherInput::PointerMoved { x: 2.0, y: 2.0 });
    assert_eq!(back(&mut w), LauncherAction::Exit);

    w.back = BackTwice::default();
    w.send(Event::Press(Button::Settings));
    assert_ne!(
        back(&mut w),
        LauncherAction::Exit,
        "back to the home screen"
    );
    assert_eq!(shown(&w), Some(ScreenId::Home));
    assert_eq!(
        back(&mut w),
        LauncherAction::Redraw,
        "that was no first one"
    );
}

/// The hand-over seen from the wiring: a present before the game was asked
/// for closes nothing; after the game was asked for, the first present
/// closes the launcher. A game that failed shows the problem screen in the launcher.
///
/// Fails when `game_presented` answers `Close` whatever the screen.
#[test]
fn the_launcher_closes_only_after_the_game_presented() {
    let t = Temp::new("handover");
    let (mut w, _) = wiring(&t.0, Some(set_up(&t.0)));
    assert_ne!(
        w.game_presented(),
        LauncherAction::Close,
        "nothing was started"
    );
    w.send(Event::Press(Button::Play));
    w.send(Event::Press(Button::Mode(Mode::Explorer)));
    assert_eq!(w.game_presented(), LauncherAction::Close);

    let (mut w, _) = wiring(&t.0, Some(set_up(&t.0)));
    w.send(Event::Press(Button::Play));
    w.send(Event::Press(Button::Mode(Mode::Explorer)));
    let reason = w.take_game().expect_err("stub");
    w.game_failed(&reason);
    assert_eq!(
        shown(&w),
        Some(ScreenId::Problem),
        "the problem screen in the launcher window"
    );
}

/// The home screen offers no button that does nothing: Uninstall is not built, so it is not
/// shown, and a stray press of it asks for nothing.
///
/// Fails when the home screen shows the Uninstall button.
#[test]
fn the_home_screen_shows_no_button_that_does_nothing() {
    let t = Temp::new("inert");
    let (mut w, _) = wiring(&t.0, Some(set_up(&t.0)));
    let home = w.screen().expect("shown");
    assert!(
        home.find_button(Button::Uninstall).is_none(),
        "{:?}",
        home.buttons
    );
    let action = w.send(Event::Press(Button::Uninstall));
    assert_eq!(action, LauncherAction::Redraw);
    assert_eq!(shown(&w), Some(ScreenId::Home));
    assert!(w.inert.is_empty(), "{:?}", w.inert);
}

/// The first run through the folders screen and the game-files screen with typed paths: The folders
/// screen's OK
/// creates the
/// profile and writes `[paths] container`; the game-files screen's Browse takes a typed path,
/// refuses one with no archive (and stays), takes a folder holding one,
/// and the game-files screen's Next writes `[paths] game_dat`.
///
/// Fixture: a folder with an (empty) archive, and a typed path where there
/// is none. Fails when `detect_install` answers for a missing file, or when
/// `WriteSetting` writes under the process's profile instead of the machine's.
#[test]
fn the_first_run_writes_the_container_and_the_typed_game_dat() {
    let t = Temp::new("first-run");
    let game = t.0.join("Guild Wars");
    std::fs::create_dir_all(&game).expect("game folder");
    std::fs::write(game.join("Gw.dat"), b"").expect("a Gw.dat");
    let (mut w, _) = wiring(&t.0, None);
    assert_eq!(shown(&w), Some(ScreenId::Welcome));
    w.send(Event::Press(Button::Install));
    assert_eq!(shown(&w), Some(ScreenId::Folders));
    w.send(Event::Press(Button::Ok));
    assert_eq!(shown(&w), Some(ScreenId::GameFiles));
    let root = t.0.join("install");
    let settings = Settings::load(&root.join(SETTINGS_FILE))
        .expect("reads")
        .expect("written");
    assert_eq!(
        settings.path(PathKey::Container),
        Some(root.join("eden.container"))
    );

    w.send(Event::Press(Button::Browse));
    let missing = t.0.join("nowhere").display().to_string();
    w.input(LauncherInput::Text(missing));
    w.input(LauncherInput::Key(LauncherKey::Enter));
    let lines: Vec<String> = w
        .screen()
        .expect("shown")
        .lines
        .into_iter()
        .map(|l| l.text)
        .collect();
    assert!(
        lines.iter().any(|l| l.starts_with("No Gw.dat at")),
        "{lines:?}"
    );

    for _ in 0..200 {
        w.input(LauncherInput::Key(LauncherKey::Backspace));
    }
    w.input(LauncherInput::Text(game.display().to_string()));
    w.input(LauncherInput::Key(LauncherKey::Enter));
    w.send(Event::Press(Button::Next));
    assert_eq!(shown(&w), Some(ScreenId::DataSource));
    let settings = Settings::load(&root.join(SETTINGS_FILE))
        .expect("reads")
        .expect("written");
    assert_eq!(settings.path(PathKey::GameDat), Some(game.join("Gw.dat")));
}

/// The fixture file: a comment, `[prefs]`, a `[paths]` table with the
/// container and a key this Eden does not know.
const BEFORE: &str = "# Eden settings, hand-edited\n\
                      [prefs]\n\
                      ChatState = 2\n\
                      \n\
                      [paths]\n\
                      container = 'D:\\elsewhere\\eden.container' # kept\n\
                      unknown_key = \"kept\"\n";

/// Every line but `game_dat`'s.
fn without_game_dat(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| !l.trim_start().starts_with("gw_dat"))
        .collect()
}

/// The archive write persists `[paths] game_dat` **and nothing else**: every
/// other line of the file, comments and an unknown key included, is
/// unchanged; clearing it gives the file back.
///
/// Fails when the write starts from `Settings::new()` instead of the file, or
/// writes `PathKey::Container` for `GameDat`.
#[test]
fn the_game_dat_write_persists_game_dat_and_nothing_else() {
    let t = Temp::new("one-key");
    let file = t.0.join(SETTINGS_FILE);
    std::fs::write(&file, BEFORE).expect("fixture");
    let game_dat = PathBuf::from(r"D:\elsewhere\Guild Wars\Gw_copy.dat");
    write_setting(&t.0, false, &Setting::GameDat(Some(game_dat.clone()))).expect("written");
    let after = std::fs::read_to_string(&file).expect("reads");
    let settings = Settings::parse(&after).expect("parses");
    assert_eq!(settings.path(PathKey::GameDat), Some(game_dat));
    assert_eq!(without_game_dat(&after), BEFORE.lines().collect::<Vec<_>>());
    assert_eq!(after.lines().filter(|l| l.contains("gw_dat")).count(), 1);

    write_setting(&t.0, false, &Setting::GameDat(None)).expect("cleared");
    let cleared = std::fs::read_to_string(&file).expect("reads");
    assert_eq!(
        cleared.lines().collect::<Vec<_>>(),
        BEFORE.lines().collect::<Vec<_>>()
    );
}

/// A portable profile stores a path inside it relative to its root; a
/// path outside it stays absolute.
///
/// Fails when every path is stored as given.
#[test]
fn a_portable_profile_stores_its_own_paths_relative() {
    let t = Temp::new("portable");
    let inside = t.0.join("Guild Wars").join("Gw.dat");
    write_setting(&t.0, true, &Setting::GameDat(Some(inside))).expect("written");
    let settings = Settings::load(&t.0.join(SETTINGS_FILE))
        .expect("reads")
        .expect("written");
    assert_eq!(
        settings.path(PathKey::GameDat),
        Some(PathBuf::from("Guild Wars").join("Gw.dat"))
    );
    let outside = PathBuf::from(r"D:\elsewhere\Gw_copy.dat");
    write_setting(&t.0, true, &Setting::GameDat(Some(outside.clone()))).expect("written");
    let settings = Settings::load(&t.0.join(SETTINGS_FILE))
        .expect("reads")
        .expect("written");
    assert_eq!(settings.path(PathKey::GameDat), Some(outside));
}

/// A settings file that does not parse is never overwritten.
///
/// Fails when a load error is taken as a default (`unwrap_or_default`).
#[test]
fn a_malformed_settings_file_is_not_overwritten() {
    let t = Temp::new("malformed");
    let file = t.0.join(SETTINGS_FILE);
    std::fs::write(&file, "[paths\ngw_dat = ").expect("fixture");
    let result = write_setting(
        &t.0,
        false,
        &Setting::GameDat(Some(PathBuf::from(r"D:\x\Gw_copy.dat"))),
    );
    assert!(result.is_err());
    assert_eq!(
        std::fs::read_to_string(&file).expect("reads"),
        "[paths\ngw_dat = "
    );
}

/// The whole first run without the port: the welcome screen → the folders screen → the game-files
/// screen
/// (the OS dialog answers with the game folder) → the data-source screen ("Container, then
/// Gw.dat" preselected, no container there) → the account-folders screen → the mode screen →
/// Explorer, with
/// `[paths] game_dat` and `[data] source` saved.
///
/// Fixture: a folder with an (empty) archive, no game executable (so the acquire-exe screen shows and
/// is left with Later). Fails when `browse` ignores the dialog's answer, or when the
/// account-folders screen's OK (machine) drops `RunPreflight`.
#[test]
fn the_first_run_ends_on_the_mode_screen_with_the_paths_saved() {
    let t = Temp::new("first-run-2");
    let game = t.0.join("Guild Wars");
    std::fs::create_dir_all(&game).expect("game folder");
    std::fs::write(game.join("Gw.dat"), b"").expect("a Gw.dat");
    let (mut w, stub) = wiring(&t.0, None);
    w.send(Event::Press(Button::Install));
    w.send(Event::Press(Button::Ok));
    assert_eq!(shown(&w), Some(ScreenId::GameFiles));
    *stub.dialog.borrow_mut() = Some(game.clone());
    w.send(Event::Press(Button::Browse));
    assert!(
        w.screen().expect("shown").typed.is_none(),
        "the dialog answered; no typed path"
    );
    w.send(Event::Press(Button::Next));
    assert_eq!(shown(&w), Some(ScreenId::DataSource));
    w.send(Event::Press(Button::Next));
    // No game executable beside it (unless the runner's EDEN_GAME_EXE names one): the acquire-exe screen.
    if shown(&w) == Some(ScreenId::AcquireExe) {
        w.send(Event::Press(Button::Later));
    }
    assert_eq!(
        shown(&w),
        Some(ScreenId::AccountFolders),
        "the port screen / the download screen are not shown"
    );
    w.send(Event::Press(Button::Ok));
    assert_eq!(
        shown(&w),
        Some(ScreenId::Mode),
        "the first run ends on the mode screen"
    );
    assert_eq!(
        w.send(Event::Press(Button::Mode(Mode::Explorer))),
        LauncherAction::OpenGame
    );
    let root = t.0.join("install");
    let settings = Settings::load(&root.join(SETTINGS_FILE))
        .expect("reads")
        .expect("written");
    assert_eq!(settings.path(PathKey::GameDat), Some(game.join("Gw.dat")));
    assert_eq!(
        settings.data_source(),
        Some(eden_client::setup::settings::DataSource::ContainerThenGameDat)
    );
}

/// Restart's argument list: exactly Eden's own arguments, in
/// order, and nothing of the client's.
///
/// Fails when `--container` is dropped or the console flag is appended
/// unconditionally.
#[test]
fn restart_passes_eden_s_own_arguments_again() {
    let eden = EdenArgs {
        profile: Some(PathBuf::from(r"D:\Eden\EdenData\A")),
        container: Some(PathBuf::from(r"D:\Eden\EdenData\eden.container")),
        console: true,
    };
    let args: Vec<String> = relaunch_args(&eden)
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        [
            "--profile",
            r"D:\Eden\EdenData\A",
            "--container",
            r"D:\Eden\EdenData\eden.container",
            "--console"
        ]
    );
    assert_eq!(relaunch_args(&EdenArgs::default()), Vec::<OsString>::new());
}

/// The re-exec clears every `EDEN_*` variable (a bare start had none, and
/// this process writes none) and keeps the rest.
///
/// Fails when `EDEN_DATA_DIR` is kept.
#[test]
fn restart_clears_this_process_s_eden_exports() {
    let names = ["EDEN_DATA_DIR", "eden_borderless", "PATH", "RUST_LOG"].map(OsString::from);
    let command = super::super::relaunch_command(Path::new(r"C:\Eden\eden-cli.exe"), &[], names);
    let removed: Vec<String> = command
        .get_envs()
        .filter(|(_, value)| value.is_none())
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect();
    assert!(
        removed
            .iter()
            .any(|n| n.eq_ignore_ascii_case("EDEN_DATA_DIR")),
        "{removed:?}"
    );
    assert!(
        removed
            .iter()
            .any(|n| n.eq_ignore_ascii_case("eden_borderless")),
        "{removed:?}"
    );
    assert!(
        !removed.iter().any(|n| n == "PATH" || n == "RUST_LOG"),
        "{removed:?}"
    );
}

/// The problem screen in this process after a session: a game window that ended with
/// an ending recorded during the session reopens the launcher on the problem screen, whose
/// Restart re-execs; one that ended cleanly ends Eden.
///
/// Fails when `game_ended` ignores `session_failure`, or when Restart does not
/// call `relaunch`.
#[test]
fn a_failed_session_reopens_the_problem_screen_and_restart_relaunches() {
    let t = Temp::new("session-failed");
    let (mut w, stub) = wiring(&t.0, Some(set_up(&t.0)));
    w.send(Event::Press(Button::Play));
    w.send(Event::Press(Button::Mode(Mode::Explorer)));
    let _ = w.take_game();
    w.game_presented();
    assert_eq!(
        w.game_ended(None),
        LauncherAction::Exit,
        "a clean end ends Eden"
    );

    let (mut w, stub2) = wiring(&t.0, Some(set_up(&t.0)));
    w.send(Event::Press(Button::Play));
    w.send(Event::Press(Button::Mode(Mode::Explorer)));
    let _ = w.take_game();
    w.game_presented();
    *stub2.failure.borrow_mut() = Some("the device was lost".to_owned());
    assert_ne!(w.game_ended(None), LauncherAction::Exit);
    assert_eq!(shown(&w), Some(ScreenId::Problem));
    let action = w.send(Event::Press(Button::Fix(
        eden_client::setup::machine::Fix::Restart,
    )));
    assert_eq!(action, LauncherAction::Exit);
    assert_eq!(stub2.relaunched.borrow().len(), 1);
    assert!(stub.relaunched.borrow().is_empty());
}

/// A game window that ends before its first present is a failed start: the problem screen
/// with Back, not a session's problem screen.
///
/// Fails when `SessionFailed` is always sent.
#[test]
fn a_game_that_ends_before_presenting_is_a_failed_start() {
    let t = Temp::new("start-failed");
    let (mut w, _) = wiring(&t.0, Some(set_up(&t.0)));
    w.send(Event::Press(Button::Play));
    w.send(Event::Press(Button::Mode(Mode::Explorer)));
    let _ = w.take_game();
    assert_ne!(
        w.game_ended(Some("EDEN-5302: no window")),
        LauncherAction::Exit
    );
    assert_eq!(shown(&w), Some(ScreenId::Problem));
}

/// The import screen's answer is held until the folders screen's OK creates the profile, then
/// carried out: "Not now" records `[import] offered`.
///
/// Fixture: a legacy folder with an `eden-prefs.txt`, a profile root that
/// does not exist yet. Fails when the answer is carried out at once.
#[test]
fn the_import_answer_waits_for_the_profile_root() {
    let t = Temp::new("import-answer");
    let legacy = t.0.join("legacy");
    std::fs::create_dir_all(&legacy).expect("legacy");
    std::fs::write(legacy.join("eden-prefs.txt"), "ChatState 2\n").expect("prefs");
    let mut start = startup(&t.0, None);
    start.earlier_eden = Some(eden_client::setup::machine::EarlierEden {
        folder: legacy.clone(),
        files: vec![eden_client::setup::machine::EarlierFile {
            name: "eden-prefs.txt".to_owned(),
            ticked: true,
        }],
    });
    let mut w = Wiring::new(
        start,
        Stub::default(),
        t.0.clone(),
        Some(legacy),
        EdenArgs::default(),
    );
    w.send(Event::Press(Button::Portable));
    assert_eq!(shown(&w), Some(ScreenId::Import));
    w.send(Event::Press(Button::NotNow));
    let root = t.0.join("EdenData");
    assert!(
        !root.join(SETTINGS_FILE).exists(),
        "held: no profile root yet"
    );
    w.send(Event::Press(Button::Ok));
    let settings = Settings::load(&root.join(SETTINGS_FILE))
        .expect("reads")
        .expect("written");
    assert!(
        settings.import_offered(),
        "Not now was recorded after the root existed"
    );
    assert!(
        t.0.join("eden-portable.txt").is_file(),
        "the portable marker beside Eden"
    );
    let _ = w.runners();
}

/// No art without a game executable; the art is read once the profile names
/// one (the game-files screen), and again only when it changes (Settings → Game files).
///
/// Fails when `refresh_art` ignores the profile's game executable, or when art
/// is drawn without one.
#[test]
fn the_art_follows_the_profile_s_game_exe() {
    let t = Temp::new("art");
    let (mut w, stub) = wiring(&t.0, None);
    w.draw(1.0);
    assert!(
        w.art.is_none() && stub.art_reads.borrow().is_empty(),
        "no Gw.exe, no art"
    );

    let mut facts = set_up(&t.0);
    let exe = t.0.join("gw").join("Gw.exe");
    facts.game_exe = Some(eden_client::setup::machine::FoundExe {
        path: exe.clone(),
        build: 39_167,
    });
    let (mut w, stub) = wiring(&t.0, Some(facts));
    w.draw(1.0);
    w.draw(1.0);
    assert!(w.art.is_some());
    assert_eq!(
        *stub.art_reads.borrow(),
        vec![exe],
        "read once for one Gw.exe"
    );
}

/// Pre-flight wired: the pre-flight screen's `RunPreflight` asks the pre-flight over the machine's
/// profile and hands its findings to the machine. A blocking one stops on
/// The problem screen with its code; a warning shows on the mode screen with its code.
///
/// Fails when `PreflightDone(Vec::new())` is answered.
#[test]
fn the_preflight_s_findings_reach_the_machine() {
    let t = Temp::new("preflight");
    let (mut w, stub) = wiring(&t.0, Some(set_up(&t.0)));
    *stub.findings.borrow_mut() = vec![Finding {
        code: 4503,
        message: "Eden cannot write to a folder it needs.".to_owned(),
        blocking: true,
    }];
    w.send(Event::Press(Button::Play));
    assert_eq!(*stub.preflights.borrow(), vec![t.0.join("install")]);
    assert_eq!(shown(&w), Some(ScreenId::Problem));
    assert_eq!(w.screen().expect("shown").heading, "EDEN-4503");

    let (mut w, stub) = wiring(&t.0, Some(set_up(&t.0)));
    *stub.findings.borrow_mut() = vec![Finding {
        code: 5117,
        message: "This folder will not travel with Eden.".to_owned(),
        blocking: false,
    }];
    w.send(Event::Press(Button::Play));
    assert_eq!(shown(&w), Some(ScreenId::Mode));
    assert!(
        w.screen()
            .expect("shown")
            .lines
            .iter()
            .any(|l| l.code == Some(5117)),
        "the warning shows on the mode screen"
    );
}

/// Reset and Clear cache wired: Settings → Reset renames `eden.toml` to its `.bak`
/// and writes the regenerated file; Settings → Clear cache empties
/// `<profile>/cache/`. Neither is inert any more.
///
/// Fixture: a profile root holding an `eden.toml` with `[launcher] skip`
/// and a 3-byte cache file. Fails when both requests are left to the inert arm.
#[test]
fn reset_and_clear_cache_are_carried_out() {
    let t = Temp::new("reset-clear");
    let mut facts = set_up(&t.0);
    let root = facts.root.clone();
    std::fs::create_dir_all(root.join("cache")).expect("cache");
    std::fs::write(root.join("cache").join("tables.bin"), b"abc").expect("cache file");
    std::fs::write(
        root.join(SETTINGS_FILE),
        "[data]
source = \"container\"
[launcher]
skip = true
",
    )
    .expect("settings");
    facts.cache_bytes = 3;
    let (mut w, _) = wiring(&t.0, Some(facts));
    w.send(Event::Press(Button::Settings));
    assert_eq!(shown(&w), Some(ScreenId::Settings));
    // Reset and Clear cache are on Settings → Advanced.
    w.send(Event::Press(Button::Advanced));
    assert_eq!(shown(&w), Some(ScreenId::Advanced));

    // Advanced → the confirmation →
    // Reset.
    w.send(Event::Press(Button::ResetSettings));
    assert_eq!(shown(&w), Some(ScreenId::ConfirmReset));
    w.send(Event::Press(Button::ResetSettings));
    assert_eq!(shown(&w), Some(ScreenId::Advanced));
    let backups: Vec<_> = std::fs::read_dir(&root)
        .expect("root")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("eden.toml.bak-"))
        .collect();
    assert_eq!(backups.len(), 1, "{backups:?}");
    let settings = Settings::load(&root.join(SETTINGS_FILE))
        .expect("reads")
        .expect("regenerated");
    assert_eq!(
        settings.data_source(),
        Some(eden_client::setup::settings::DataSource::Container),
        "[data] carried over"
    );
    assert_ne!(
        settings.launcher_flag(eden_client::setup::settings::LauncherFlag::Skip),
        Some(true),
        "[launcher] reset"
    );

    w.send(Event::Press(Button::ClearCache));
    assert!(!root.join("cache").join("tables.bin").exists());
    assert!(w.inert.is_empty(), "{:?}", w.inert);
}

/// The first profile: the wiring's caller of
/// `ImportTarget::first_profile` (the install profile is the first). The import
/// screen's Import copies the legacy `system-guid.dat` into an install profile, and not
/// into a portable one, which regenerates it.
///
/// Fixture: a legacy folder holding a 24-byte `system-guid.dat`. Fails when
/// `first_profile` is true for every kind.
#[test]
fn only_the_install_profile_takes_the_legacy_system_guid() {
    for (button, root_name, copied) in [
        (Button::Install, "install", true),
        (Button::Portable, "EdenData", false),
    ] {
        let t = Temp::new("first-profile");
        let legacy = t.0.join("legacy");
        std::fs::create_dir_all(&legacy).expect("legacy");
        std::fs::write(legacy.join("system-guid.dat"), [7_u8; 24]).expect("guid");
        let mut start = startup(&t.0, None);
        start.earlier_eden = Some(eden_client::setup::machine::EarlierEden {
            folder: legacy.clone(),
            files: vec![eden_client::setup::machine::EarlierFile {
                name: "system-guid.dat".to_owned(),
                ticked: true,
            }],
        });
        let mut w = Wiring::new(
            start,
            Stub::default(),
            t.0.clone(),
            Some(legacy),
            EdenArgs::default(),
        );
        w.send(Event::Press(button));
        assert_eq!(shown(&w), Some(ScreenId::Import));
        w.send(Event::Press(Button::Import));
        w.send(Event::Press(Button::Ok));
        let record = t.0.join(root_name).join("system-guid.dat");
        assert_eq!(record.is_file(), copied, "{button:?}: {}", record.display());
    }
}

// ------------------------------------------------------- dialog input --

/// The centre of `target` in the last frame drawn at scale 1 (physical =
/// logical there).
fn centre(w: &Wiring<Stub>, target: eden_ui::canvas::launcher::Target) -> (f32, f32) {
    let r = w
        .hits
        .iter()
        .find(|h| h.target == target)
        .map(|h| h.rect)
        .expect("drawn");
    #[allow(
        clippy::cast_precision_loss,
        clippy::arithmetic_side_effects,
        reason = "small logical coordinates"
    )]
    ((r.l + r.r) as f32 / 2.0, (r.t + r.b) as f32 / 2.0)
}

/// As the client's input: down presses the control under the pointer, up acts
/// only over that same control; released elsewhere, or pressed elsewhere and
/// released over it, nothing acts.
///
/// Fails when the press acts (`press` fires).
#[test]
fn a_click_acts_on_release_over_the_same_control() {
    use eden_ui::canvas::launcher::Target;
    let t = Temp::new("release");
    let (mut w, _) = wiring(&t.0, Some(set_up(&t.0)));
    w.draw(1.0);
    let play = centre(&w, Target::Button(Button::Play));
    let input = |w: &mut Wiring<Stub>, i| w.input(i);

    // Down on Play, up off it: nothing.
    input(
        &mut w,
        LauncherInput::PointerPressed {
            x: play.0,
            y: play.1,
            shift: false,
            double: false,
        },
    );
    assert_eq!(shown(&w), Some(ScreenId::Home), "nothing on the press");
    input(&mut w, LauncherInput::PointerReleased { x: 1.0, y: 1.0 });
    assert_eq!(shown(&w), Some(ScreenId::Home), "released elsewhere");
    // Down elsewhere, up on Play: nothing.
    input(
        &mut w,
        LauncherInput::PointerPressed {
            x: 1.0,
            y: 1.0,
            shift: false,
            double: false,
        },
    );
    input(
        &mut w,
        LauncherInput::PointerReleased {
            x: play.0,
            y: play.1,
        },
    );
    assert_eq!(shown(&w), Some(ScreenId::Home), "pressed elsewhere");
    // Down and up on Play: it acts.
    input(
        &mut w,
        LauncherInput::PointerPressed {
            x: play.0,
            y: play.1,
            shift: false,
            double: false,
        },
    );
    input(
        &mut w,
        LauncherInput::PointerReleased {
            x: play.0,
            y: play.1,
        },
    );
    assert_eq!(
        shown(&w),
        Some(ScreenId::Mode),
        "Play → pre-flight → the mode screen"
    );
}

/// While the button is down on a push button it is drawn pressed, and not after
/// it comes up. A hovered text button is drawn differently (its underline).
///
/// Fails when `draw` passes `Interaction::default()`.
#[test]
fn the_pressed_and_hovered_controls_are_drawn() {
    use eden_ui::canvas::launcher::Target;
    let t = Temp::new("pressed-look");
    let (mut w, _) = wiring(&t.0, None);
    w.send(Event::Press(Button::Install));
    let before = w.draw(1.0).rgba.to_vec();
    let ok = centre(&w, Target::Button(Button::Ok));
    w.input(LauncherInput::PointerPressed {
        x: ok.0,
        y: ok.1,
        shift: false,
        double: false,
    });
    let pressed = w.draw(1.0).rgba.to_vec();
    assert_ne!(before, pressed, "drawn pressed while down");
    w.input(LauncherInput::PointerReleased { x: 1.0, y: 1.0 });
    let after = w.draw(1.0).rgba.to_vec();
    assert_eq!(before, after, "released off it: drawn up again");

    let (mut w, _) = wiring(&t.0, Some(set_up(&t.0)));
    let plain = w.draw(1.0).rgba.to_vec();
    let play = centre(&w, Target::Button(Button::Play));
    w.input(LauncherInput::PointerMoved {
        x: play.0,
        y: play.1,
    });
    let hovered = w.draw(1.0).rgba.to_vec();
    assert_ne!(plain, hovered, "the hovered text button underlines");
}

/// The typed-path prompt belongs to the screen whose Browse opened it; another
/// screen does not show it. A click while it is open closes it and is then a
/// click (acted on at release).
///
/// Fails when `typing` is kept across a screen change.
#[test]
fn the_typed_path_prompt_stays_on_its_screen() {
    use eden_ui::canvas::launcher::Target;
    let prompt = |w: &Wiring<Stub>| w.screen().expect("shown").typed.is_some();
    let t = Temp::new("prompt");
    let (mut w, _) = wiring(&t.0, None);
    w.send(Event::Press(Button::Install));
    w.send(Event::Press(Button::ChangeFolder(
        eden_client::setup::machine::FolderKind::Settings,
    )));
    assert!(
        prompt(&w),
        "no dialog: the prompt opens on the folders screen"
    );
    w.send(Event::Press(Button::Ok));
    assert_eq!(shown(&w), Some(ScreenId::GameFiles));
    assert!(
        !prompt(&w),
        "the game-files screen does not show the folders screen's prompt"
    );

    w.send(Event::Press(Button::Browse));
    assert!(prompt(&w), "the game-files screen's own Browse opens it");
    w.draw(1.0);
    let next = centre(&w, Target::Button(Button::Next));
    w.input(LauncherInput::PointerPressed {
        x: next.0,
        y: next.1,
        shift: false,
        double: false,
    });
    assert!(!prompt(&w), "a click closes the prompt");
    w.input(LauncherInput::PointerReleased {
        x: next.0,
        y: next.1,
    });
    assert_eq!(shown(&w), Some(ScreenId::DataSource), "and is then a click");
    assert!(!prompt(&w));
}

/// A click in the typed path puts the caret at the character edge under it and
/// keeps the prompt open; Shift+click selects from the caret to there.
///
/// Fails when `press` closes the prompt on any click, or when `text_click`
/// ignores the scroll origin (`at.l`).
#[test]
fn a_click_in_the_typed_path_places_the_caret() {
    use eden_client::setup::line_edit::LineEdit;
    use eden_ui::canvas::launcher::Target;
    use eden_ui::canvas::text::TextPainter;
    let t = Temp::new("click-caret");
    let (mut w, _) = wiring(&t.0, None);
    w.send(Event::Press(Button::Install));
    w.send(Event::Press(Button::ChangeFolder(
        eden_client::setup::machine::FolderKind::Settings,
    )));
    w.typing.as_mut().expect("the prompt").edit = LineEdit::new(r"C:\Games\Guild Wars");
    w.draw(1.0);
    let hit = w
        .hits
        .iter()
        .find(|h| h.target == Target::Typed)
        .copied()
        .expect("the prompt is drawn");
    let at = hit.text.expect("its text origin");
    let mut p = TextPainter::new();
    #[allow(
        clippy::cast_precision_loss,
        clippy::arithmetic_side_effects,
        reason = "small logical coordinates"
    )]
    let x_of = |p: &mut TextPainter, prefix: &str| (at.l + p.measure(0, prefix, None).0) as f32;
    #[allow(clippy::cast_precision_loss, reason = "small logical coordinates")]
    let y = u32::midpoint(hit.rect.t, hit.rect.b) as f32;
    let click = |w: &mut Wiring<Stub>, x: f32, shift: bool| {
        w.input(LauncherInput::PointerPressed {
            x,
            y,
            shift,
            double: false,
        });
        w.input(LauncherInput::PointerReleased { x, y });
    };
    click(&mut w, x_of(&mut p, r"C:\G"), false);
    let edit = &w.typing.as_ref().expect("still open").edit;
    assert_eq!((edit.caret(), edit.selection()), (4, None));
    click(&mut w, x_of(&mut p, "C"), true);
    let edit = &w.typing.as_ref().expect("still open").edit;
    assert_eq!((edit.caret(), edit.selection()), (1, Some((1, 4))));
}

/// The typed path's caret shows after a key, hides one
/// blink period later and shows again after two; the window wakes only for
/// the next change while a text is edited, and never with blinking off.
///
/// Fails when `input` does not restart the blink, or when `blink_wake` ignores
/// `editing`.
#[test]
fn the_caret_shows_after_a_key_and_blinks_at_the_period() {
    use std::time::{Duration, Instant};
    let t = Temp::new("caret-blink");
    let (mut w, _) = wiring(&t.0, None);
    w.send(Event::Press(Button::Install));
    w.send(Event::Press(Button::ChangeFolder(
        eden_client::setup::machine::FolderKind::Settings,
    )));
    let period = Duration::from_millis(500);
    w.blink = Some(period);
    w.blink_from = Instant::now().checked_sub(period).expect("a past instant");
    let before = Instant::now();
    assert!(w.caret_hidden_at(before), "hidden in the second half");
    w.input(LauncherInput::Text("x".to_owned()));
    let t0 = w.blink_from;
    assert!(t0 >= before, "a key restarts the blink");
    assert!(!w.caret_hidden_at(t0), "shown right after the key");
    w.draw(1.0);
    assert!(!w.caret_hidden);
    assert_eq!(w.blink_tick(t0 + period / 2), LauncherAction::Stay);
    assert!(w.caret_hidden_at(t0 + period));
    assert_eq!(w.blink_tick(t0 + period), LauncherAction::Redraw);
    assert!(!w.caret_hidden_at(t0 + period * 2));
    assert_eq!(w.blink_wake(t0 + period / 5), Some(period * 4 / 5));
    w.blink = None;
    assert!(!w.caret_hidden_at(t0 + period));
    assert_eq!(w.blink_wake(t0), None, "no blink, no wake");
    w.blink = Some(period);
    w.input(LauncherInput::Key(LauncherKey::Escape));
    assert!(w.typing.is_none());
    assert_eq!(w.blink_wake(t0), None, "nothing edited, no wake");
}

// ---------------------------------------------------------- port job --

/// A synthetic archive (the layout `eden-client`'s `setup::port` tests and
/// `eden-store/tests/container_then_legacy.rs` write): `count` stored files
/// and a dependency table hard-linked with `0x1001`.
fn write_game_dat(path: &Path, count: u32) {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = 0u32.wrapping_sub(crc & 1);
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }
    fn entry(out: &mut Vec<u8>, offset: u64, size: u32, flags: u8, crc: u32) {
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&[flags, 0]);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
    }
    fn put(file: &mut Vec<u8>, at: u64, bytes: &[u8]) {
        let at = usize::try_from(at).expect("small");
        if file.len() < at + bytes.len() {
            file.resize(at + bytes.len(), 0);
        }
        file[at..at + bytes.len()].copy_from_slice(bytes);
    }
    const MFT: u64 = 0x200;
    let mut table = 0u32.to_le_bytes().to_vec();
    for id in [1u32, 1, 0] {
        table.extend_from_slice(&id.to_le_bytes());
    }
    // Ids from 100 000: clear of the 0x1001 / 0x1006 kind ids.
    let mut files: Vec<(u32, Vec<u8>)> = (1..=count)
        .map(|n| (100_000 + n, format!("file {n}").into_bytes()))
        .collect();
    files.push((391_833, table));
    let entries = 4 + u32::try_from(files.len()).expect("small");
    let mft_size = entries * 24;
    let dir_at = MFT + u64::from(mft_size) + 0x40;
    let mut dir = Vec::new();
    for (i, (id, _)) in files.iter().enumerate() {
        dir.extend_from_slice(&id.to_le_bytes());
        dir.extend_from_slice(&(4 + u32::try_from(i).expect("small")).to_le_bytes());
    }
    dir.extend_from_slice(&0x1001u32.to_le_bytes());
    dir.extend_from_slice(&(4 + count).to_le_bytes());
    let base = (dir_at + dir.len() as u64 + 0x100) & !0xFF;
    let mut mft = b"Mft\x1a".to_vec();
    for word in [0x922Fu32, 0, entries, 0, 0] {
        mft.extend_from_slice(&word.to_le_bytes());
    }
    entry(&mut mft, 0, 32, 1, crc32(&[0u8; 32]));
    entry(
        &mut mft,
        dir_at,
        u32::try_from(dir.len()).expect("small"),
        1,
        crc32(&dir),
    );
    entry(&mut mft, MFT, mft_size, 1, 0);
    let mut file = vec![0u8; 0x200];
    for (i, (_, payload)) in files.iter().enumerate() {
        let at = base + 0x40 * i as u64;
        entry(
            &mut mft,
            at,
            u32::try_from(payload.len()).expect("small"),
            3,
            crc32(payload),
        );
        put(&mut file, at, payload);
    }
    let mut header = Vec::new();
    for word in [0x1a4e_4133u32, 0x20, 0x200] {
        header.extend_from_slice(&word.to_le_bytes());
    }
    let crc = crc32(&header);
    header.extend_from_slice(&crc.to_le_bytes());
    header.extend_from_slice(&MFT.to_le_bytes());
    header.extend_from_slice(&mft_size.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    put(&mut file, 0, &header);
    put(&mut file, MFT, &mft);
    put(&mut file, dir_at, &dir);
    std::fs::write(path, &file).expect("write synthetic Gw.dat");
}

/// The first run to the port screen with a synthetic archive of `count` files, the
/// install root's container folder counted as present (so "Eden's
/// container" is the source and Next reaches the port screen).
fn to_port(t: &Temp, count: u32) -> (Wiring<Stub>, PathBuf, PathBuf) {
    let game = t.0.join("Guild Wars");
    std::fs::create_dir_all(&game).expect("game folder");
    let game_dat = game.join("Gw.dat");
    write_game_dat(&game_dat, count);
    let stub = Stub::default();
    let mut start = startup(&t.0, None);
    let container = t.0.join("install").join("eden.container");
    start.defaults.present_containers = vec![container.clone()];
    let mut w = Wiring::new(start, stub.clone(), t.0.clone(), None, EdenArgs::default());
    w.send(Event::Press(Button::Install));
    w.send(Event::Press(Button::Ok));
    *stub.dialog.borrow_mut() = Some(game);
    w.send(Event::Press(Button::Browse));
    w.send(Event::Press(Button::Next));
    w.send(Event::Press(Button::Next));
    assert_eq!(shown(&w), Some(ScreenId::PortGameDat));
    (w, game_dat, container)
}

/// **Port runs off the window's thread, the screen counts and fills, and
/// the run ends on the next screen with the container written** — the
/// source kept, the box unticked.
///
/// Fails when `PortGameDat` is inert (the screen sits on Cancel forever), no
/// progress reaches the machine, or the window is asked to sleep while the port
/// runs.
#[test]
fn port_runs_counts_and_moves_on_with_the_container_written() {
    let t = Temp::new("port");
    let (mut w, game_dat, container) = to_port(&t, 2000);
    w.send(Event::Press(Button::Port));
    assert!(w.inert.is_empty(), "{:?}", w.inert);
    assert_eq!(
        w.background_wake(),
        Some(std::time::Duration::from_millis(100))
    );
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut seen = Vec::new();
    while shown(&w) == Some(ScreenId::PortGameDat) {
        assert!(std::time::Instant::now() < until, "the port never finished");
        w.background();
        if let Some(screen) = w.screen().filter(|s| s.id == ScreenId::PortGameDat) {
            seen.extend(screen.progress);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!seen.is_empty(), "the bar was drawn while it ran");
    assert!(seen.windows(2).all(|p| p[0] <= p[1]), "{seen:?}");
    assert!(
        matches!(
            shown(&w),
            Some(ScreenId::AcquireExe | ScreenId::AccountFolders)
        ),
        "{:?}",
        shown(&w)
    );
    assert_eq!(w.background_wake(), None, "asleep again");
    assert!(container.join("SUPERBLOCK").is_file());
    assert!(game_dat.is_file(), "the box was not ticked");
}

/// **Cancel stops the port and returns the port screen's buttons**; nothing it finished
/// later moves the screen, and a later Port runs to the end.
///
/// Fails when `CancelJob` is inert (the worker runs on and its `JobDone` is
/// delivered), or the screen is left on Cancel.
#[test]
fn cancel_stops_the_port_and_returns_the_screen() {
    let t = Temp::new("port-cancel");
    let (mut w, game_dat, _container) = to_port(&t, 20_000);
    w.send(Event::Press(Button::Port));
    w.send(Event::Press(Button::Cancel));
    assert!(w.inert.is_empty(), "{:?}", w.inert);
    assert_eq!(w.background_wake(), None, "no job left");
    let screen = w.screen().expect("shown");
    assert_eq!(screen.id, ScreenId::PortGameDat);
    assert!(screen.find_button(Button::Port).is_some());
    assert_eq!(screen.progress, None);
    assert_eq!(w.background(), LauncherAction::Stay);
    assert_eq!(shown(&w), Some(ScreenId::PortGameDat));
    assert!(game_dat.is_file());
}

/// Polls the window until `done`, or fails naming `what`.
fn wait_for(w: &mut Wiring<Stub>, what: &str, done: impl Fn(&Wiring<Stub>) -> bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !done(w) {
        assert!(std::time::Instant::now() < until, "never: {what}");
        w.background();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// **The home screen with no data offers the download;
/// the window's job surveys (no bar) and then counts against the table's
/// total; it fills, ends back on the home screen, and the container records its origin**
/// (`service-stream0`) - through the wiring's own runner seam, a real
/// container writer and a scripted service (no socket, no host).
///
/// Fails when `DownloadGameData` is inert (never the survey), the progress does
/// not reach the machine, the job's container is not the profile's, or the
/// origin is not written.
#[test]
fn download_surveys_counts_fills_and_records_the_origin() {
    use eden_client::setup::machine::Origin;
    let t = Temp::new("download");
    let mut facts = ProfileFacts::defaults(SetupKind::Install, &t.0.join("install"));
    facts.game_dat = None;
    facts.container_present = false;
    let container = facts.container.clone();
    let (mut w, stub) = wiring(&t.0, Some(facts));
    assert_eq!(shown(&w), Some(ScreenId::Home));
    assert!(
        w.screen().is_some_and(|s| s.is_enabled(Button::Download)),
        "the home screen offers the download"
    );
    w.send(Event::Press(Button::Download));
    assert_eq!(shown(&w), Some(ScreenId::DownloadData));
    w.send(Event::Press(Button::Download));
    assert!(w.inert.is_empty(), "{:?}", w.inert);
    assert_eq!(*stub.downloads.borrow(), vec![container.clone()]);

    wait_for(&mut w, "the survey", |w| {
        w.screen().is_some_and(|s| {
            s.heading == "Downloading game data" && s.progress == Some(0) && s.lines.len() == 1
        })
    });
    stub.script
        .gate
        .store(1, std::sync::atomic::Ordering::Release);
    // The container's bytes against a full one's, on the meter's tick.
    wait_for(&mut w, "the total", |w| {
        w.screen()
            .is_some_and(|s| s.lines.iter().any(|l| l.text.contains(" of 4.1 GB (")))
    });
    assert!(
        w.background_wake().is_some(),
        "the window wakes while the job runs"
    );
    stub.script
        .gate
        .store(2, std::sync::atomic::Ordering::Release);
    wait_for(&mut w, "the end", |w| {
        shown(w) != Some(ScreenId::DownloadData)
    });

    assert_eq!(shown(&w), Some(ScreenId::Home), "back on the home screen");
    let want: std::collections::BTreeSet<u64> = [u64::from(TABLE), u64::from(EXE)]
        .into_iter()
        .chain((1..=FILES).map(u64::from))
        .collect();
    assert_eq!(
        stub.script.served(),
        want,
        "the table, the exe and its ids, once"
    );
    assert_eq!(
        eden_client::setup::download::recorded_origin(&container),
        Origin::ServiceStream0
    );
    assert_eq!(w.background_wake(), None, "asleep again");
}

/// One stored byte of `id` flipped, and where its record lies.
fn damage(root: &Path, id: u64) -> (PathBuf, usize) {
    let entry = eden_container::Container::open(root)
        .expect("open")
        .index_entry(eden_core::AssetId::from_raw(id))
        .expect("held");
    let path = root.join("heap").join(format!("{:010}.seg", entry.segment));
    let mut bytes = std::fs::read(&path).expect("the segment");
    let at = usize::try_from(entry.offset.get()).expect("64-bit") + 48;
    *bytes.get_mut(at).expect("inside the record") ^= 0xFF;
    std::fs::write(&path, &bytes).expect("write");
    (path, at)
}

/// **Check / repair replaces what is damaged and downloads what is missing**: a real
/// container under the scripted service. It holds what a port adds beside the listed files:
/// a baseId whose file has moved on and the table's kind id. Damaged: a listed file, the
/// table, both of those, a file the service no longer has, and Eden's own record of the
/// table.
///
/// Fails when a damaged file is fetched but not committed over the old record, a moved
/// baseId is asked for by itself (its old revision), a refused file's record is touched,
/// or the result goes by itself.
#[test]
fn check_repair_replaces_damaged_files_and_downloads_missing_ones() {
    use eden_container::Container;
    use eden_core::AssetId;
    const TABLE_KIND: u64 = 0x1001;
    const GONE: u64 = 77;
    let t = Temp::new("check-repair");
    let mut facts = ProfileFacts::defaults(SetupKind::Install, &t.0.join("install"));
    facts.game_dat = None;
    facts.container_present = false;
    let root = facts.container.clone();
    let (mut w, stub) = wiring(&t.0, Some(facts));
    serve_all(&stub);
    // File 5 is missing after the download.
    stub.script.refused.lock().expect("lock").insert(5);
    w.send(Event::Press(Button::Download));
    w.send(Event::Press(Button::Download));
    wait_for(&mut w, "the download's end", |w| {
        shown(w) == Some(ScreenId::Home)
    });
    let moved = u64::from(MOVED);
    {
        let container = Container::open(&root).expect("open");
        let mut writer = container.open_writer().expect("writer");
        for (id, bytes) in [
            (moved, file_bytes(3)),
            (TABLE_KIND, table_bytes()),
            (GONE, file_bytes(GONE)),
        ] {
            writer
                .put_and_commit(AssetId::from_raw(id), &bytes)
                .expect("put");
        }
        writer.close().expect("close");
    }
    let record = eden_store::PROVISIONING_RECORD_ID.raw();
    for id in [2, u64::from(TABLE), moved, TABLE_KIND, record] {
        damage(&root, id);
    }
    let (gone_segment, gone_at) = damage(&root, GONE);
    let container = Container::open(&root).expect("open");
    let entry = |id| container.index_entry(AssetId::from_raw(id));
    let (stored, untouched, gone) = (container.len(), entry(1), entry(GONE));
    let gone_byte = std::fs::read(&gone_segment).expect("read")[gone_at];
    *stub.script.refused.lock().expect("lock") = [GONE].into();
    stub.script.served.lock().expect("lock").clear();

    w.send(Event::Press(Button::CheckRepair));
    assert_eq!(shown(&w), Some(ScreenId::CheckData));
    assert!(w.background_wake().is_some(), "the window wakes for it");
    wait_for(&mut w, "the result", |w| {
        w.screen()
            .is_some_and(|s| s.heading == "The game data was checked")
    });
    assert!(w.inert.is_empty(), "{:?}", w.inert);
    assert_eq!(*stub.repairs.borrow(), vec![root.clone()]);
    let lines: Vec<String> = w
        .screen()
        .expect("shown")
        .lines
        .into_iter()
        .map(|l| l.text)
        .collect();
    assert_eq!(
        lines,
        [
            format!("{stored} files checked: 6 are damaged.").as_str(),
            "5 damaged files were repaired.",
            "1 missing file was downloaded.",
            "1 damaged file could not be downloaded. Try again later.",
        ]
    );
    let asked: Vec<u64> = stub.script.served().into_iter().collect();
    assert_eq!(asked, [2, 5, u64::from(TABLE)], "nothing else asked for");

    container.refresh().expect("refresh");
    let read = |id| container.read(AssetId::from_raw(id));
    assert_eq!(read(2).expect("repaired"), file_bytes(2));
    assert_eq!(read(5).expect("downloaded"), file_bytes(5));
    assert_eq!(read(moved).expect("repaired"), file_bytes(3), "its file's");
    assert_eq!(read(TABLE_KIND).expect("repaired"), table_bytes());
    assert_eq!(read(u64::from(TABLE)).expect("repaired"), table_bytes());
    assert!(read(record).is_ok());
    let entry = |id| container.index_entry(AssetId::from_raw(id));
    assert!(read(GONE).is_err());
    assert_eq!(entry(GONE), gone, "its record stays");
    let now = std::fs::read(&gone_segment).expect("read")[gone_at];
    assert_eq!(now, gone_byte);
    assert_eq!(entry(1), untouched);
    assert_eq!(
        eden_store::recorded_download(&root),
        Some(eden_store::DownloadState::Complete)
    );

    for _ in 0..5 {
        w.background();
    }
    assert_eq!(shown(&w), Some(ScreenId::CheckData), "until OK");
    assert_eq!(w.background_wake(), None, "asleep again");
    w.send(Event::Press(Button::Back));
    assert_eq!(shown(&w), Some(ScreenId::Home));
}

/// A port started while a paused download still stops waits for its writer,
/// then runs to its end.
/// **Fails if** the two hold the container at once: the port is refused, or
/// waits unseen behind the download.
#[test]
fn a_port_waits_for_the_paused_download() {
    let t = Temp::new("download-port");
    let game = t.0.join("Guild Wars");
    std::fs::create_dir_all(&game).expect("game folder");
    write_game_dat(&game.join("Gw.dat"), 10);
    let (mut w, stub) = wiring(&t.0, None);
    for button in [
        Button::Install,
        Button::Ok,
        Button::Next,
        Button::Next,
        Button::Download,
        Button::Cancel,
        Button::Back,
        Button::Back,
    ] {
        w.send(Event::Press(button));
    }
    assert_eq!(shown(&w), Some(ScreenId::GameFiles));
    *stub.dialog.borrow_mut() = Some(game);
    for button in [Button::Browse, Button::Next, Button::Next] {
        w.send(Event::Press(button));
    }
    assert_eq!(shown(&w), Some(ScreenId::PortGameDat));
    assert!(w.download.is_some(), "still stopping");
    serve_all(&stub);
    w.send(Event::Press(Button::Port));
    assert!(w.download.is_none(), "joined first");
    wait_for(&mut w, "the port's end", |w| {
        shown(w) != Some(ScreenId::PortGameDat)
    });
    assert_ne!(shown(&w), Some(ScreenId::Problem));
}

/// The first run with no game files, on the Gw.exe screen with its fetch running (the
/// scripted service serves nothing yet) and then cancelled.
fn cancelled_fetch(t: &Temp) -> (Wiring<Stub>, Stub) {
    let (mut w, stub) = wiring(&t.0, None);
    for button in [
        Button::Install,
        Button::Ok,
        Button::Next,
        Button::Next,
        Button::Later,
    ] {
        w.send(Event::Press(button));
    }
    assert_eq!(shown(&w), Some(ScreenId::AcquireExe));
    w.send(Event::Press(Button::FetchExe));
    assert_eq!(stub.fetches.borrow().len(), 1);
    w.send(Event::Press(Button::Cancel));
    assert!(
        w.screen().is_some_and(|s| s.is_enabled(Button::FetchExe)),
        "offered again at once"
    );
    (w, stub)
}

/// Lets the scripted service serve everything.
fn serve_all(stub: &Stub) {
    stub.script
        .gate
        .store(2, std::sync::atomic::Ordering::Release);
}

/// **A cancelled fetch of the game program does not block the next one**: its worker still
/// holds the container's writer, so "Download it" takes it up again, and its outcome counts.
/// The scripted program is no program Eden can read, so the fetch that reached its end says
/// so (`5402`); a second worker would be refused the writer (`5109` here).
///
/// Fails when `FetchExe` always starts a worker.
#[test]
fn a_cancelled_exe_fetch_is_taken_up_by_the_next_one() {
    let t = Temp::new("exe-again");
    let (mut w, stub) = cancelled_fetch(&t);
    w.send(Event::Press(Button::FetchExe));
    assert_eq!(stub.fetches.borrow().len(), 1, "one worker");
    serve_all(&stub);
    wait_for(&mut w, "the fetch's end", |w| {
        shown(w) != Some(ScreenId::AcquireExe)
    });
    assert_eq!(w.screen().expect("shown").heading, "EDEN-5402");
    assert_eq!(w.background_wake(), None, "asleep again");
}

/// A cancelled fetch's outcome is dropped: the Gw.exe screen stays as it is, and no program
/// is stored in the profile.
///
/// Fails when `background` ignores `cancelled`.
#[test]
fn a_cancelled_exe_fetch_ends_without_a_word() {
    let t = Temp::new("exe-dropped");
    let (mut w, stub) = cancelled_fetch(&t);
    let exe = |w: &Wiring<Stub>| w.exe_job.is_none();
    assert!(!exe(&w), "kept until its worker ends");
    serve_all(&stub);
    wait_for(&mut w, "the worker's end", exe);
    let stored = t.0.join("install").join(format!("Gw-{EXE}.exe"));
    assert!(!stored.exists(), "nothing kept of it");
    assert_eq!(shown(&w), Some(ScreenId::AcquireExe));
    assert!(w.screen().is_some_and(|s| s.is_enabled(Button::FetchExe)));
}

/// A download into the same container waits for the cancelled fetch's worker, then runs to
/// its end; Pause while it waits drops it.
///
/// Fails when `DownloadGameData` is not held.
#[test]
fn a_download_waits_for_the_cancelled_exe_fetch() {
    let t = Temp::new("exe-download");
    let (mut w, stub) = cancelled_fetch(&t);
    w.send(Event::Press(Button::Back));
    assert_eq!(shown(&w), Some(ScreenId::DownloadData));
    let waits = |w: &Wiring<Stub>| w.exe_job.as_ref().is_some_and(|f| f.then.is_some());
    w.send(Event::Press(Button::Download));
    assert!(waits(&w));
    w.send(Event::Press(Button::Cancel));
    assert!(!waits(&w), "Pause drops it");
    w.send(Event::Press(Button::Download));
    w.background();
    assert!(waits(&w) && stub.downloads.borrow().is_empty(), "not yet");
    serve_all(&stub);
    wait_for(&mut w, "the download's end", |w| {
        shown(w) != Some(ScreenId::DownloadData)
    });
    assert_eq!(stub.downloads.borrow().len(), 1);
    assert_eq!(shown(&w), Some(ScreenId::AcquireExe), "filled, no problem");
    assert!(w.inert.is_empty(), "{:?}", w.inert);
}

/// A start failure's reason reads as a sentence on the problem screen; the
/// reasons are written as lower-case log lines.
/// **Fails if** the reason is shown as it was logged.
#[test]
fn a_start_failure_reads_as_a_sentence() {
    use super::sentence;

    assert_eq!(
        sentence("the game data will not open; see the log"),
        "The game data will not open; see the log."
    );
    assert_eq!(sentence("EDEN-5109 Lost."), "EDEN-5109 Lost.");
    assert_eq!(sentence("  "), "");
}
