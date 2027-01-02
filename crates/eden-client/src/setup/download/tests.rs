//! The download job over a scripted file service, and
//! the machine it drives. The script announces ids, serves a dependency
//! table and files, and keeps what it served (the container), so a resumed
//! run skips it. No test opens a socket or names a host .
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::unnecessary_wraps,
    reason = "fixture counters and ids; the scripted service's fetch is infallible by design"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use eden_core::AssetId;
use eden_store::{
    Asset, AssetSource, BoxFuture, Completion, FetchRequest, Presence, Provenance, ServerIds,
    StoreError, Verification,
};

use super::{DownloadJob, DownloadOutcome, DownloadUpdate, space_problem};
use crate::image::{FillChain, RepairCounts};
use crate::setup::machine::{
    Button, Defaults, Event, Machine, ProfileFacts, Request, ScreenId, SetupKind, Startup, code,
};
use crate::setup::test_dir::{TempDir, sys};

/// The announced dependency table and executable.
const TABLE: u32 = 50;
const EXE: u32 = 9_000;

/// A hang is the failure guarded against; reported as one.
const PATIENCE: Duration = Duration::from_secs(20);

/// The scripted service and the "container" it fills.
#[derive(Debug, Default)]
struct Service {
    files: Vec<u32>,
    announces: bool,
    /// What the container holds (survives between jobs: a resume).
    held: Mutex<BTreeSet<u64>>,
    /// Transfers served, per id.
    served: Mutex<BTreeMap<u64, u32>>,
    /// While `Some(n)`, a transfer after the `n`-th waits for [`Self::open`].
    gate: Mutex<Option<usize>>,
    waiting: Mutex<usize>,
    opened: Condvar,
    recorded: Mutex<u32>,
    closed: Mutex<u32>,
    /// The download states recorded, in order.
    states: Mutex<Vec<eden_store::DownloadState>>,
    /// File transfers still to fail, as a dropped connection fails them.
    fail_next: Mutex<u32>,
    /// A file the service does not have, and how often it was asked for.
    refused: Mutex<(u64, u32)>,
}

/// One session serves in the process: the tests that open one take turns.
static SERVING: Mutex<()> = Mutex::new(());

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Service {
    fn new(files: u32, announces: bool) -> Arc<Self> {
        Arc::new(Self {
            files: (1..=files).collect(),
            announces,
            ..Self::default()
        })
    }

    /// The table: a zero header, then `[id, id, 0]` per file (ascending
    /// second field, `eden_store::depend`).
    fn table(&self) -> Vec<u8> {
        let mut out = 0u32.to_le_bytes().to_vec();
        for &f in &self.files {
            for word in [f, f, 0] {
                out.extend_from_slice(&word.to_le_bytes());
            }
        }
        out
    }

    fn served_total(&self) -> usize {
        lock(&self.served).values().map(|n| *n as usize).sum()
    }

    fn open(&self) {
        *lock(&self.gate) = None;
        self.opened.notify_all();
    }

    fn serve(&self, id: AssetId) -> Result<Asset, StoreError> {
        let raw = id.raw();
        {
            let mut refused = lock(&self.refused);
            if raw != 0 && refused.0 == raw {
                refused.1 += 1;
                let origin = "scripted";
                return Err(StoreError::NotFound { id, origin });
            }
        }
        let bytes = if raw == u64::from(TABLE) {
            self.table()
        } else {
            {
                let mut failing = lock(&self.fail_next);
                if *failing > 0 {
                    *failing -= 1;
                    return Err(StoreError::Unavailable { origin: "scripted" });
                }
            }
            let mut gate = lock(&self.gate);
            while gate.is_some_and(|n| self.served_total() >= n) {
                *lock(&self.waiting) += 1;
                gate = self
                    .opened
                    .wait(gate)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            drop(gate);
            vec![0x5a; 32]
        };
        *lock(&self.served).entry(raw).or_default() += 1;
        lock(&self.held).insert(raw);
        Ok(Asset {
            id,
            bytes: Arc::from(bytes.into_boxed_slice()),
            provenance: Provenance::Fixture,
            verification: Verification::Unchecked,
        })
    }
}

/// The chain's source: the container first, then the service.
#[derive(Debug)]
struct Source(Arc<Service>);

impl AssetSource for Source {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        let service = Arc::clone(&self.0);
        Box::pin(async move { service.serve(req.id) })
    }

    fn probe(&self, id: AssetId) -> Presence {
        if lock(&self.0.held).contains(&id.raw()) {
            Presence::Present
        } else {
            Presence::Unknown
        }
    }

    fn fetch_many(&self, _ids: Vec<AssetId>, _out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

struct Chain {
    service: Arc<Service>,
    source: Arc<dyn AssetSource>,
}

impl FillChain for Chain {
    fn server_ids(&self, _timeout: Duration) -> Result<ServerIds, StoreError> {
        if self.service.announces {
            Ok(ServerIds {
                manifest_id: 0,
                latest_exe_id: EXE,
                depend_table_id: TABLE,
            })
        } else {
            Err(StoreError::Unavailable { origin: "scripted" })
        }
    }

    fn source(&self) -> &Arc<dyn AssetSource> {
        &self.source
    }

    fn record_announcement(&self, _ids: ServerIds) -> Result<(), StoreError> {
        *lock(&self.service.recorded) += 1;
        Ok(())
    }

    fn record_download(&self, state: eden_store::DownloadState) -> Result<(), StoreError> {
        lock(&self.service.states).push(state);
        Ok(())
    }

    fn distrust(&self, ids: &[AssetId]) {
        lock(&self.service.held).retain(|raw| !ids.contains(&AssetId::from_raw(*raw)));
    }

    fn replace(&self, id: AssetId, _bytes: Arc<[u8]>) -> Result<(), StoreError> {
        lock(&self.service.held).insert(id.raw());
        Ok(())
    }

    fn checkpoint(&self) -> Result<(), StoreError> {
        Ok(())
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

    fn close(self: Box<Self>) -> Result<(), StoreError> {
        *lock(&self.service.closed) += 1;
        Ok(())
    }
}

fn start(service: &Arc<Service>) -> DownloadJob {
    let service = Arc::clone(service);
    DownloadJob::start(Box::new(move || {
        let source: Arc<dyn AssetSource> = Arc::new(Source(Arc::clone(&service)));
        let chain: Box<dyn FillChain> = Box::new(Chain { service, source });
        Ok(chain)
    }))
}

/// Polls until the outcome, every update in order.
fn finish(job: &mut DownloadJob) -> Vec<DownloadUpdate> {
    let deadline = Instant::now() + PATIENCE;
    let mut all = Vec::new();
    while !job.is_finished() {
        assert!(Instant::now() < deadline, "the job hung: {all:?}");
        all.extend(job.poll());
        std::thread::sleep(Duration::from_millis(2));
    }
    all
}

fn outcome(updates: &[DownloadUpdate]) -> DownloadOutcome {
    match updates.last() {
        Some(DownloadUpdate::Finished(o)) => o.clone(),
        other => panic!("no outcome: {other:?}"),
    }
}

/// The home screen of a configured profile with no archive and no container.
fn home_without_data() -> Machine {
    let root = PathBuf::from(sys(r"C:\Users\u\AppData\Local\Eden"));
    let mut profile = ProfileFacts::defaults(SetupKind::Install, &root);
    profile.game_dat = None;
    profile.container_present = false;
    let (m, _) = Machine::start(Startup {
        eden_version: "Eden 0.0.0 (test)".to_owned(),
        newest_known_build: 12_345,
        developer_switch: None,
        shift_held: false,
        developer: false,
        run_marker: None,
        profile: Some(profile),
        defaults: Defaults {
            install_root: root.clone(),
            portable_root: PathBuf::from(sys(r"D:\Eden\EdenData")),
            present_containers: Vec::new(),
        },
        earlier_eden: None,
        detected: Vec::new(),
    });
    m
}

fn press(m: Machine, b: Button) -> (Machine, Vec<Request>) {
    m.step(Event::Press(b))
}

/// With no archive and no container the home screen offers the download; the job
/// surveys (no total, so no bar) and then counts against the dependency table's total
/// (the exe plus every id the table names), and the machine draws exactly that; the run
/// records the announcement, closes the chain and ends the download screen back on the
/// home screen.
///
/// Fails with a bar or a count before the table lands, a total that is not the
/// table's, or the home screen without the offer.
#[test]
fn data_download_surveys_then_counts_against_the_total() {
    let m = home_without_data();
    assert_eq!(m.screen().map(|s| s.id), Some(ScreenId::Home));
    let home = m.screen().expect("the home screen");
    assert!(
        home.is_enabled(Button::Download),
        "the home screen offers the download"
    );
    let (m, _) = press(m, Button::Download);
    assert_eq!(m.screen().map(|s| s.id), Some(ScreenId::DownloadData));
    let (mut m, out) = press(m, Button::Download);
    assert!(
        matches!(out.as_slice(), [Request::DownloadGameData { .. }]),
        "{out:?}"
    );

    let service = Service::new(6, true);
    let mut job = start(&service);
    let updates = finish(&mut job);
    let events: Vec<Event> = updates.iter().filter_map(DownloadUpdate::event).collect();
    let first_total = events
        .iter()
        .position(|e| matches!(e, Event::Progress { total, .. } if *total > 0))
        .expect("a total");
    assert!(
        events[..first_total].contains(&Event::Progress { done: 0, total: 0 }),
        "the survey comes first, with no total: {events:?}"
    );
    assert!(
        events.contains(&Event::Progress { done: 7, total: 7 }),
        "exe + 6 table ids: {events:?}"
    );
    assert_eq!(
        outcome(&updates),
        DownloadOutcome::Filled {
            assets: 7,
            already_held: 0,
            not_served: 0
        }
    );
    assert_eq!(*lock(&service.recorded), 1, "the announcement is recorded");
    assert_eq!(*lock(&service.closed), 1, "the chain is closed");

    // The machine, event by event: the survey is the bar at its start and no
    // count; then the bar and the count mid-way.
    let (next, _) = m.step(Event::Progress { done: 0, total: 0 });
    m = next;
    let s = m.screen().expect("the download screen");
    assert_eq!(s.progress, Some(0), "no denominator, the bar at its start");
    assert_eq!(s.lines.len(), 1, "the folder alone: {:?}", s.lines);
    let (next, _) = m.step(Event::Progress { done: 3, total: 7 });
    m = next;
    let s = m.screen().expect("the download screen");
    assert!(s.progress.is_some_and(|p| p > 0));
    assert!(
        s.lines.iter().any(|l| l.text == "3 B of 7 B (42 %)"),
        "{:?}",
        s.lines
    );
    assert!(s.is_enabled(Button::Cancel), "Pause");
    for event in events.into_iter().skip(first_total) {
        m = m.step(event).0;
    }
    assert_eq!(
        m.screen().map(|s| s.id),
        Some(ScreenId::Home),
        "back on the home screen"
    );
    let home = m.screen().expect("the home screen");
    assert!(
        !home
            .lines
            .iter()
            .any(|l| l.text.starts_with("No game data")),
        "the container is there now"
    );
}

/// Pause stops between assets and sends the machine nothing; the download screen then
/// offers Resume; a second job skips everything the first one kept and fetches each id
/// once.
///
/// Fails on a pause that keeps fetching to the end, or a resume that fetches
/// again what is held. 40 files, so the request window (16) cannot cover the
/// run before the pause.
#[test]
fn data_download_pauses_and_resumes_where_it_stopped() {
    let service = Service::new(40, true);
    *lock(&service.gate) = Some(3);
    let mut job = start(&service);
    let deadline = Instant::now() + PATIENCE;
    while *lock(&service.waiting) == 0 {
        assert!(Instant::now() < deadline, "never reached the gate");
        std::thread::sleep(Duration::from_millis(2));
    }
    job.pause();
    service.open();
    let updates = finish(&mut job);
    let DownloadOutcome::Paused { done } = outcome(&updates) else {
        panic!("paused: {updates:?}");
    };
    assert_eq!(
        *lock(&service.states),
        [eden_store::DownloadState::Incomplete],
        "a paused download records itself unfinished"
    );
    assert_eq!(updates.last().and_then(DownloadUpdate::event), None);
    let held = lock(&service.held).len();
    assert!(
        (3..41).contains(&done) && done as usize + 1 == held,
        "stopped mid-way: {done} done, {held} held (the table too)"
    );

    // The machine: Pause, then Resume emits the same request.
    let (m, _) = press(home_without_data(), Button::Download);
    let (m, _) = press(m, Button::Download);
    let (m, _) = m.step(Event::Progress { done: 5, total: 41 });
    let (m, out) = press(m, Button::Cancel);
    assert_eq!(out, [Request::CancelJob]);
    let s = m.screen().expect("the download screen");
    assert_eq!(s.heading, "Download game data", "paused");
    assert!(
        s.buttons
            .iter()
            .any(|b| b.button == Button::Download && b.label == "Resume" && b.enabled),
        "{:?}",
        s.buttons
    );
    let (_, out) = press(m, Button::Download);
    assert!(matches!(out.as_slice(), [Request::DownloadGameData { .. }]));

    let mut job = start(&service);
    let updates = finish(&mut job);
    let DownloadOutcome::Filled {
        assets,
        already_held,
        not_served,
    } = outcome(&updates)
    else {
        panic!("filled: {updates:?}");
    };
    assert_eq!(not_served, 0);
    assert_eq!(already_held, done, "what the first run kept is skipped");
    assert_eq!(assets + already_held, 41);
    assert_eq!(
        lock(&service.states).last(),
        Some(&eden_store::DownloadState::Complete),
        "the resume that reached the end records it"
    );
    let served = lock(&service.served);
    assert!(
        served
            .iter()
            .filter(|(id, _)| **id != u64::from(TABLE))
            .all(|(_, n)| *n == 1),
        "no id fetched twice: {served:?}"
    );
}

/// A service that never announces its ids fails the job with `5109` and
/// its reason; the machine shows the problem screen. Free space below the need is `5106`.
///
/// Fails on a silent failure, or a space check that passes a short volume.
#[test]
fn data_download_failures_are_coded() {
    let service = Service::new(3, false);
    let mut job = start(&service);
    let updates = finish(&mut job);
    let DownloadOutcome::Failed(problem) = outcome(&updates) else {
        panic!("failed: {updates:?}");
    };
    assert_eq!(problem.code, code::SESSION_ERROR);
    assert!(
        problem.message.contains("did not announce"),
        "{}",
        problem.message
    );
    assert_eq!(*lock(&service.closed), 1, "closed on the failed path too");
    let (m, _) = press(home_without_data(), Button::Download);
    let (m, _) = press(m, Button::Download);
    let (m, _) = m.step(Event::JobFailed(problem));
    assert_eq!(m.screen().map(|s| s.id), Some(ScreenId::Problem));

    let dir = TempDir::new("space-check");
    let short = space_problem(dir.path(), Some(1_000_000)).expect("short");
    assert_eq!(short.code, code::NO_SPACE);
    assert!(
        short.message.starts_with("Needs 4.1 GB, 1.0 MB free on "),
        "{}",
        short.message
    );
    assert_eq!(space_problem(dir.path(), Some(u64::MAX)), None);
    assert_eq!(
        space_problem(dir.path(), None),
        None,
        "unmeasured: not refused"
    );
}

/// The background download outlives a dropped connection: a failed run is opened and run
/// again (skipping what it holds) until everything is fetched; the waits double up to a
/// minute. With one run only the job ends `Failed`.
#[test]
fn the_background_download_runs_again_after_a_failure() {
    let service = Service::new(4, true);
    *lock(&service.fail_next) = 2;
    let opener = Arc::clone(&service);
    let mut job = DownloadJob::start_retrying(
        Box::new(move || {
            let source: Arc<dyn AssetSource> = Arc::new(Source(Arc::clone(&opener)));
            let chain: Box<dyn FillChain> = Box::new(Chain {
                service: Arc::clone(&opener),
                source,
            });
            Ok(chain)
        }),
        |_| Duration::ZERO,
    );
    let updates = finish(&mut job);
    assert!(
        matches!(outcome(&updates), DownloadOutcome::Filled { .. }),
        "{updates:?}"
    );
    assert_eq!(
        lock(&service.held).len(),
        6,
        "the table, the exe and four files"
    );
    let waits: Vec<u64> = (1..=6).map(|n| super::retry_delay(n).as_secs()).collect();
    assert_eq!(waits, [5, 10, 20, 40, 60, 60]);
}

/// A service-form map is stored bloated, once, at the write - `ServiceForm`
/// gives a stage-1 (download form) map's stage-2 form for the container and
/// leaves a file the client stores as served alone; the readers never bloat
/// (`scene::geometry`'s rule test). Catches a stage-1 map stored as served (an
/// on-demand session's map draws no terrain).
#[test]
fn a_service_form_map_is_stored_bloated() {
    use eden_assets::map::bloat::{BLOAT_STAGE, MAP_CONTAINER_TYPE, STRIP_STAGE};
    use eden_assets::map::{ChunkId, ChunkTag, MapChunks, write_container};
    use eden_store::StoredFormOf;
    let id = ChunkId {
        base: ChunkTag::Water,
        variant: 0,
        stage: STRIP_STAGE,
    };
    let served = write_container(MAP_CONTAINER_TYPE, &[(id, &[1_u8, 2, 3][..])]).expect("small");
    let service = Service::new(0, true);
    let upstream = Source(Arc::clone(&service));
    let form = super::ServiceForm::default();
    let stored = form
        .stored(AssetId::from_raw(7), &served, &upstream)
        .expect("bloats")
        .expect("a stored form, not the served bytes");
    let stages: Vec<u8> = MapChunks::parse(&stored)
        .expect("a container")
        .iter()
        .map(|c| c.id.stage)
        .collect();
    assert!(
        !stages.is_empty() && stages.iter().all(|&s| s == BLOAT_STAGE),
        "{stages:?}"
    );
    assert_eq!(
        form.stored(AssetId::from_raw(8), b"not a container", &upstream),
        Ok(None),
        "stored as served"
    );
}

/// A model is stored as served, even one whose bloat would refuse. Catches the
/// model bloat run at the write, its refusal discarding a file Eden keeps
/// unbloated. The fixture is a model with no geometry chunk (its bloat refuses,
/// `NoGeometry`).
#[test]
fn a_model_is_stored_as_served_even_when_its_bloat_would_refuse() {
    use eden_assets::map::{ChunkId, ChunkTag, write_container};
    use eden_store::StoredFormOf;
    let geometry = ChunkId {
        base: ChunkTag::Unknown(0x0BBA),
        variant: 0,
        stage: 0,
    };
    for model_type in [2_u8, 5] {
        let served = write_container(model_type, &[(geometry, &[0_u8; 4][..])]).expect("small");
        assert!(
            eden_assets::service_form::bloat_service_form(&served, &mut |_| None, None).is_err(),
            "the fixture's bloat refuses"
        );
        let upstream = Source(Service::new(0, true));
        assert_eq!(
            super::ServiceForm::default().stored(AssetId::from_raw(0x2064), &served, &upstream),
            Ok(None),
            "type {model_type}: stored as served"
        );
    }
}

/// Fill and play on one writer: an on-demand session over the scripted service
/// serves a reader while its background fill fetches everything the table names
/// through the same chain; the fill never closes it, and the session closes it
/// exactly once when it ends. Catches a second writer for the fill (two
/// `close`s, or one while the session still serves), or a fill that stops at
/// the session's reads.
#[test]
fn data_on_demand_session_fills_in_the_background_on_one_writer() {
    let _turn = lock(&SERVING);
    let root = TempDir::new("on-demand");
    let service = Service::new(6, true);
    let chain = {
        let service = Arc::clone(&service);
        let source: Arc<dyn AssetSource> = Arc::new(Source(Arc::clone(&service)));
        Box::new(Chain { service, source })
    };
    let mut session = super::OnDemandSession::serve(chain, Some(root.path())).expect("served");
    // A reader, through the one point every reader opens.
    let reader = eden_store::bootstrap_container_then_legacy(Some(root.path()), None)
        .expect("the session's chain");
    let got = eden_store::block_on(
        reader
            .source()
            .fetch(eden_store::FetchRequest::one_off(AssetId::from_raw(3))),
    )
    .expect("read on demand");
    assert_eq!(got.bytes.len(), 32);
    assert_eq!(super::served_whole(), Some(false));
    session.fill_in_background();
    let deadline = Instant::now() + PATIENCE;
    while lock(&service.held).len() < 8 {
        assert!(Instant::now() < deadline, "the fill never finished");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        *lock(&service.closed),
        0,
        "the fill does not close the session's writer"
    );
    // The in-game icon's feed follows the fill.
    while super::background_feed().is_some_and(|f| f.outstanding) {
        assert!(
            Instant::now() < deadline,
            "the fill never let its writer go"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        super::background_feed().is_some(),
        "the feed stays while the session lives"
    );
    // The readers' wait; the read above was
    // counted and nothing is running now.
    let wait = super::reader_wait().expect("the session serves");
    assert_eq!(wait.waiting, 0);
    assert_eq!(super::served_whole(), Some(true), "the fill had them all");
    drop(reader);
    drop(session);
    assert_eq!(super::served_whole(), None, "no session, no answer");
    assert_eq!(*lock(&service.closed), 1, "closed once, by the session");
    assert_eq!(super::background_feed(), None, "no downloader after it");
    assert_eq!(super::reader_wait(), None, "no readers after it");
    let held: Vec<u64> = lock(&service.held).iter().copied().collect();
    assert_eq!(
        held,
        vec![1, 2, 3, 4, 5, 6, u64::from(TABLE), u64::from(EXE)]
    );
    assert_eq!(
        lock(&service.served).get(&3),
        Some(&1),
        "file 3: read once, then held"
    );
}

/// The gaps of an archive, kept under `root`, over `service`; how often it was
/// dialled, and the gate each dialling waits for.
fn gaps_over(
    service: &Arc<Service>,
    root: &std::path::Path,
) -> (
    crate::setup::gaps::ArchiveGaps,
    Arc<Mutex<u32>>,
    std::sync::mpsc::Sender<()>,
) {
    let dialled = Arc::new(Mutex::new(0));
    let (gate, opens) = std::sync::mpsc::channel();
    let opens = Mutex::new(opens);
    let (service, count) = (Arc::clone(service), Arc::clone(&dialled));
    let open = move |root: &std::path::Path| {
        *lock(&count) += 1;
        let _ = lock(&opens).recv();
        let source: Arc<dyn AssetSource> = Arc::new(Source(Arc::clone(&service)));
        let service = Arc::clone(&service);
        super::OnDemandSession::serve(Box::new(Chain { service, source }), Some(root))
    };
    let gaps = crate::setup::gaps::ArchiveGaps::serve(
        std::path::Path::new("no such archive"),
        root.to_path_buf(),
        Box::new(open),
    );
    (gaps, dialled, gate)
}

/// An archive's missing files: nothing is dialled before the first; a reader
/// that only polls is never held up while the connection opens; every later
/// file uses the one connection; a file the service does not have is asked for
/// once; the session's end closes it once and leaves no source. **Fails if**
/// the connection is opened early, in the poll, or again.
#[test]
fn a_missing_file_dials_the_service_once_and_only_then() {
    const REFUSED: AssetId = AssetId::from_raw(77);
    let _turn = lock(&SERVING);
    let root = TempDir::new("gaps");
    let service = Service::new(6, true);
    lock(&service.refused).0 = REFUSED.raw();
    let (gaps, dialled, gate) = gaps_over(&service, root.path());
    let source = gaps.source();
    let ask = |id| FetchRequest::one_off(id);
    assert_eq!(source.probe(AssetId::from_raw(3)), Presence::Unknown);
    assert_eq!(*lock(&dialled), 0, "nothing is missing yet");
    let mut first = source.fetch(ask(AssetId::from_raw(3)));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(first.as_mut().poll(&mut cx).is_pending(), "still opening");
    gate.send(()).expect("the opening waits");
    assert_eq!(eden_store::block_on(first).expect("had").bytes.len(), 32);
    eden_store::block_on(source.fetch(ask(AssetId::from_raw(4)))).expect("had");
    for _ in 0..2 {
        let got = eden_store::block_on(source.fetch(ask(REFUSED)));
        assert!(matches!(got, Err(StoreError::NotFound { .. })), "{got:?}");
    }
    assert_eq!(lock(&service.refused).1, 1, "asked for once");
    assert_eq!(source.probe(REFUSED), Presence::Absent);
    assert_eq!(*lock(&dialled), 1);
    drop(gaps);
    assert_eq!(*lock(&service.closed), 1, "closed with the session");
    let after = eden_store::block_on(source.fetch(ask(AssetId::from_raw(5))));
    assert!(matches!(after, Err(StoreError::NotFound { .. })));
    assert_eq!(*lock(&dialled), 1);
}

/// Without the service a missing file is not found, as with the archive
/// alone, and the next one does not dial again at once. **Fails if** a failed
/// connection is an error of its own or is tried for every file.
#[test]
fn a_missing_file_without_the_service_is_not_found() {
    let _turn = lock(&SERVING);
    let root = TempDir::new("gaps-offline");
    let service = Service::new(6, false);
    let (gaps, dialled, gate) = gaps_over(&service, root.path());
    gate.send(()).expect("the opening waits");
    let source = gaps.source();
    for id in [3, 4] {
        let got = eden_store::block_on(source.fetch(FetchRequest::one_off(AssetId::from_raw(id))));
        assert!(matches!(got, Err(StoreError::NotFound { .. })), "{got:?}");
    }
    assert_eq!(*lock(&dialled), 1);
}

/// A stage-1 map holding one prop instance whose model must be read for its
/// collision (the same container the map-bloat fuzz seed carries).
const ONE_PROP_MAP: &str = concat!(
    "66666e61030c00001029000000efee435902000040c500000000000000000000404500000000",
    "000000000000000000000000000000000400001020000000923358391100010000000000c942",
    "004048430000a0c0000000800000040000ff040000110b000000309893290104010001000002",
    "0000107706000034118287110082600000283412c80701ff9c70000000800020000000004000",
    "010000030000080000140000300000700001500002e0000640000d80001d00003e0000840001",
    "180002a0000580000b8000180000320000680000d80001c00003f00008200010c00022800047",
    "00009200012c000268000540000ac0001600002d00005c0000bc000180000310000690000d60",
    "001b4000378000710000e60001d40003b80007e0001000002080004200008600011000022800",
    "04600009300012a00025c0004c80009b00013a00027c00050800000200010203040506000102",
    "0304050600010203040506000102030405060001020304050600010203040506000102030405",
    "0600010203040506000102030405060001020304050600010203040506000102030405060001",
    "0203040506000102030405060001020304050600010203040506000102030405060001020304",
    "0506000102030405060001020304050600010203040506000102030405060001020304050600",
    "0102030405060001020304050600010203040506000102030405060001020304050600010203",
    "0405060001020304050600010203040506000102030405060001020304050600010203040506",
    "0001020304050600010203040506000102030405060001020304050600010203040506000102",
    "0304050600010203040506000102030405060001020304050600010203040506000102030405",
    "0600010203040506000102030405060001020304050600010203040506000102030405060001",
    "0203040506000102030405060001020304050600010203040506000102030405060001020304",
    "0506000102030405060001020304050600010203040506000102030405060001020304050600",
    "0102030405060001020304050600010203040506000102030405060001020304050600010203",
    "0405060001020304050600010203040506000102030405060001020304050600010203040506",
    "0001020304050600010203040506000102030405060001020304050600010203040506000102",
    "0304050600010203040506000102030405060001020304050600010203040506000102030405",
    "0600010203040506000102030405060001020304050600010203040506000102030405060001",
    "0203040506000102030405060001020304050600010203040506000102030405060001020304",
    "0506000102030405060001020304050600010203040506000102030405060001020304050600",
    "0102030405060001020304050600010203040506000102030405060001020304050600010203",
    "0405060001020304050600010203040506000102030405060001020304050600010203040506",
    "0001020304050600010203040506000102030405060001020304050600010203040506000102",
    "0304050600010203040506000102030405060001020304050600010203040506000102030405",
    "0600010203040506000102030405060001020304050600010203040506000102030405060001",
    "0203040506000102030405060001020304050600010203040506000102030405060001020304",
    "0506000102030405060001020304050600010203040506000102030405060001020304050600",
    "0102030405060001020304050600010203040506000102030405060001020304050600010203",
    "0405060001020304050600010203040506000102030405060001040275000502670003000102",
    "030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728",
    "292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e",
    "4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f7071727374",
    "75767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a",
    "9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0",
    "c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6",
    "e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fa00010203040703000000000102a5a5a5a5a5",
    "a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5",
    "a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5",
    "a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5",
    "a5a5a5a5a5a5a5a5a5035a5b58595e5f5c5d52535051565754554aff080000101b0000004c70",
    "feee0c000000000701000000c0c40000c0440e0000000000ff",
);

/// `text`'s bytes, two hex digits each.
fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks(2)
        .map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).expect("hex"), 16).expect("a hex byte")
        })
        .collect()
}

/// A service that answers every fetch with `error`.
#[derive(Debug)]
struct Failing(fn(AssetId) -> StoreError);

impl AssetSource for Failing {
    fn name(&self) -> &'static str {
        "failing"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        let error = (self.0)(req.id);
        Box::pin(async move { Err(error) })
    }

    fn probe(&self, _id: AssetId) -> Presence {
        Presence::Unknown
    }

    fn fetch_many(&self, _ids: Vec<AssetId>, _out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// A map whose model fetch fails is not stored: a transient failure fetching a
/// prop model discards the map (a later fetch retries) instead of storing it
/// with that prop's collision missing for good; a model the service does not
/// have discards the map too, as the client stops that map's bloat. Catches a
/// failed or absent model stored as an empty collision.
#[test]
fn a_map_whose_model_fetch_fails_is_not_stored() {
    use eden_store::StoredFormOf;
    let served = hex(ONE_PROP_MAP);
    let lost = Failing(|_| StoreError::Unavailable { origin: "failing" });
    let form = super::ServiceForm::default();
    let stored = form.stored(AssetId::from_raw(7), &served, &lost);
    assert!(stored.is_err(), "stored with a model that failed to fetch");
    let absent = Failing(|id| StoreError::NotFound {
        id,
        origin: "failing",
    });
    let stored = form.stored(AssetId::from_raw(7), &served, &absent);
    assert!(
        stored.is_err(),
        "stored with a model that is not served: {stored:?}"
    );
}

/// A failed fetch of the announced dependency table or executable is not
/// kept: the next map asks again. A cached failure would last the session
/// (every later map would read its models by baseId, and the scatter would
/// lose the executable's tables).
#[test]
fn a_failed_table_fetch_is_asked_again() {
    let lost = Failing(|_| StoreError::Unavailable { origin: "failing" });
    let form = super::ServiceForm::default();
    form.announced(0x00AA, 0x00BB);
    assert_eq!(form.model_file(0x1234, &lost), 0x1234, "read as its baseId");
    assert!(form.conversions.get().is_none(), "the failure is not kept");
    let _ = form.foliage(&lost);
    assert!(form.foliage.get().is_none(), "the failure is not kept");
}

/// Unfinished is the download's own record; with none, a container the download alone
/// filled (from before the record) is offered once, and a ported one never.
/// Catches a finished record read as unfinished, or a port offered a download.
#[test]
fn unfinished_is_the_downloads_own_record() {
    use crate::setup::machine::Origin;
    use eden_store::DownloadState::{Complete, Incomplete};
    for origin in [
        Origin::ServiceStream0,
        Origin::IngestHead,
        Origin::Mixed,
        Origin::Unknown,
    ] {
        assert!(super::unfinished(Some(Incomplete), origin), "{origin:?}");
        assert!(!super::unfinished(Some(Complete), origin), "{origin:?}");
    }
    assert!(super::unfinished(None, Origin::ServiceStream0));
    assert!(!super::unfinished(None, Origin::IngestHead));
    assert!(!super::unfinished(None, Origin::Mixed));
    assert!(!super::unfinished(None, Origin::Unknown));
}

/// The download screen holds three things: what happens, where the game data goes, and
/// the progress; before the download, "Download game data", the same folder line and the
/// Download button. Catches any other line (the size, the file-service or Gw.dat
/// words) coming back.
#[test]
fn the_download_screen_shows_what_where_and_the_progress() {
    let folder = format!(
        "Game data folder: {}",
        sys(r"C:\Users\u\AppData\Local\Eden\eden.container")
    );
    let (m, _) = press(home_without_data(), Button::Download);
    let s = m.screen().expect("the download screen");
    assert_eq!(s.heading, "Download game data");
    let lines: Vec<&str> = s.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(lines, [folder.as_str()]);
    assert_eq!(s.progress, None);
    assert!(s.is_enabled(Button::Download));
    let (m, _) = press(m, Button::Download);
    let (m, _) = m.step(super::bytes_event(1_045_466_504));
    let s = m.screen().expect("the download screen");
    assert_eq!(s.heading, "Downloading game data");
    let lines: Vec<&str> = s.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(lines, [folder.as_str(), "1.0 GB of 4.1 GB (24 %)"]);
    assert!(s.progress.is_some_and(|p| p > 0));
    assert!(s.is_enabled(Button::Cancel), "Pause");
}

/// The progress is bytes: the container's size on disk against a full one's, measured on
/// the meter's own tick whatever the worker sent; the survey is the bar's start; a byte
/// count never reads as done before the outcome; the outcome comes last.
/// Catches a count of files, a progress that moves only with the worker's messages, or
/// 100 % before the end.
#[test]
fn the_byte_meter_counts_the_containers_bytes_on_its_tick() {
    use super::{ByteMeter, FULL_IMAGE_BYTES, METER_EVERY, bytes_event};
    use crate::image::{FillStatus, Phase};
    let dir = TempDir::new("meter");
    std::fs::create_dir_all(dir.path().join("pack")).expect("a sub-folder");
    std::fs::write(dir.path().join("index"), [0u8; 100]).expect("a file");
    std::fs::write(dir.path().join("pack").join("0"), [0u8; 23]).expect("a file");
    let status = |total| {
        DownloadUpdate::Status(FillStatus {
            phase: Phase::Downloading,
            done: 0,
            total,
            held: 0,
        })
    };
    let mut meter = ByteMeter::new(dir.path());
    let t0 = Instant::now();
    assert_eq!(
        meter.events(&[status(None)], t0),
        [Event::Progress { done: 0, total: 0 }],
        "the survey"
    );
    let bytes = Event::Progress {
        done: 123,
        total: FULL_IMAGE_BYTES,
    };
    assert_eq!(
        meter.events(&[status(Some(7))], t0),
        std::slice::from_ref(&bytes)
    );
    let soon = t0 + METER_EVERY / 2;
    assert_eq!(meter.events(&[], soon), [], "not before the tick");
    std::fs::write(dir.path().join("pack").join("1"), [0u8; 77]).expect("a file");
    let later = t0 + METER_EVERY;
    assert_eq!(
        meter.events(&[], later),
        [Event::Progress {
            done: 200,
            total: FULL_IMAGE_BYTES
        }],
        "on the tick, with no message from the worker"
    );
    let done = DownloadUpdate::Finished(DownloadOutcome::Filled {
        assets: 7,
        already_held: 0,
        not_served: 0,
    });
    assert_eq!(meter.events(&[done], later + METER_EVERY), [Event::JobDone]);
    assert_eq!(
        bytes_event(FULL_IMAGE_BYTES + 5),
        Event::Progress {
            done: FULL_IMAGE_BYTES - 1,
            total: FULL_IMAGE_BYTES
        },
        "short of the whole until the outcome"
    );
}

/// The speed is the container's growth over the last [`super::SPEED_OVER`]: none before a
/// second is measured, 0 once nothing arrives, and a new survey starts it over. The
/// download screen shows it after the count.
/// Catches an average over the whole run (a stall never reads 0), and a resumed
/// container's held bytes counted as downloaded.
#[test]
fn the_byte_meter_tells_the_recent_speed() {
    use super::{ByteMeter, SPEED_OVER};
    use crate::image::{FillStatus, Phase};
    let dir = TempDir::new("speed");
    let pack = dir.path().join("pack");
    let grow = |len: usize| std::fs::write(&pack, vec![0u8; len]).expect("a file");
    let status = |total| {
        DownloadUpdate::Status(FillStatus {
            phase: Phase::Downloading,
            done: 0,
            total,
            held: 0,
        })
    };
    let speeds = |events: Vec<Event>| -> Vec<u64> {
        events
            .into_iter()
            .filter_map(|e| match e {
                Event::Speed(speed) => Some(speed),
                _ => None,
            })
            .collect()
    };
    let second = Duration::from_secs(1);
    let mut meter = ByteMeter::new(dir.path());
    let t0 = Instant::now();
    grow(50_000);
    assert_eq!(speeds(meter.events(&[status(Some(7))], t0)), []);
    grow(51_000);
    assert_eq!(speeds(meter.events(&[], t0 + second / 2)), [], "too soon");
    grow(53_000);
    assert_eq!(speeds(meter.events(&[], t0 + second)), [3_000]);
    grow(54_000);
    assert_eq!(speeds(meter.events(&[], t0 + second * 2)), [2_000]);
    let stalled = t0 + second * 2 + SPEED_OVER;
    assert_eq!(speeds(meter.events(&[], stalled)), [0], "a stall");
    assert_eq!(speeds(meter.events(&[status(None)], stalled + second)), []);
    assert_eq!(
        speeds(meter.events(&[status(Some(7))], stalled + second * 2)),
        [],
        "a new survey"
    );

    let (m, _) = home_without_data().step(Event::Press(Button::Download));
    let (m, _) = m.step(Event::Press(Button::Download));
    let (m, _) = m.step(Event::Progress {
        done: 2_600_000_000,
        total: 4_100_000_000,
    });
    let count = |m: &Machine| m.screen().expect("shown").lines.pop().expect("a line").text;
    assert_eq!(count(&m), "2.6 GB of 4.1 GB (63 %)", "no speed yet");
    let (m, _) = m.step(Event::Speed(3_300_000));
    assert_eq!(count(&m), "2.6 GB of 4.1 GB (63 %), 3.3 MB/s");
    let (m, _) = m.step(Event::Press(Button::Cancel));
    let (m, _) = m.step(Event::Press(Button::Download));
    let (m, _) = m.step(Event::Progress { done: 1, total: 2 });
    assert_eq!(count(&m), "1 B of 2 B (50 %)", "Resume measures anew");
}

fn repair(service: &Arc<Service>, damaged: &[u64]) -> Vec<DownloadUpdate> {
    let service = Arc::clone(service);
    let open: super::OpenChain = Box::new(move || {
        let source: Arc<dyn AssetSource> = Arc::new(Source(Arc::clone(&service)));
        let chain: Box<dyn FillChain> = Box::new(Chain { service, source });
        Ok(chain)
    });
    let damaged = damaged.iter().map(|&raw| AssetId::from_raw(raw)).collect();
    let mut job = DownloadJob::start_repair(open, damaged);
    finish(&mut job)
}

/// The repair counts the missing files alone and asks for nothing the container holds; with
/// none missing it never marks the download unfinished; with no service its line says a
/// connection is needed, and names nothing internal.
/// Catches a count over every file, or a check of a complete container that leaves it
/// marked unfinished when it is cut off.
#[test]
fn a_repair_counts_and_fetches_the_missing_files_alone() {
    let service = Service::new(6, true);
    lock(&service.held).extend([u64::from(EXE), 1, 2, 4, 6]);
    let updates = repair(&service, &[]);
    let events: Vec<Event> = updates
        .iter()
        .filter_map(DownloadUpdate::repair_event)
        .collect();
    assert!(
        events.iter().all(|e| match e {
            Event::Progress { done, total } => done <= total && matches!(total, 0 | 2),
            _ => true,
        }),
        "{events:?}"
    );
    assert_eq!(
        events.last(),
        Some(&Event::RepairDone(RepairCounts {
            downloaded: 2,
            ..RepairCounts::default()
        }))
    );
    let served: Vec<u64> = lock(&service.served).keys().copied().collect();
    assert_eq!(served, [3, 5, u64::from(TABLE)]);

    lock(&service.states).clear();
    let updates = repair(&service, &[]);
    assert_eq!(
        updates.last().and_then(DownloadUpdate::repair_event),
        Some(Event::RepairDone(RepairCounts::default()))
    );
    assert_eq!(
        *lock(&service.states),
        [eden_store::DownloadState::Complete],
        "nothing was missing"
    );

    // Two damaged, none missing: both fetched again, counted, and never marked unfinished.
    lock(&service.states).clear();
    lock(&service.served).clear();
    let updates = repair(&service, &[2, 4]);
    let events: Vec<Event> = updates
        .iter()
        .filter_map(DownloadUpdate::repair_event)
        .collect();
    assert!(
        events.contains(&Event::Progress { done: 2, total: 2 }),
        "{events:?}"
    );
    assert_eq!(
        events.last(),
        Some(&Event::RepairDone(RepairCounts {
            repaired: 2,
            ..RepairCounts::default()
        }))
    );
    let served: Vec<u64> = lock(&service.served).keys().copied().collect();
    assert!(
        served.starts_with(&[2, 4]) && !served.contains(&3),
        "{served:?}"
    );
    assert_eq!(
        *lock(&service.states),
        [eden_store::DownloadState::Complete]
    );

    let DownloadOutcome::Failed(problem) = outcome(&repair(&Service::new(6, false), &[])) else {
        panic!("failed");
    };
    assert!(
        problem.message.contains("needs an internet connection")
            && !problem.message.contains("service"),
        "{}",
        problem.message
    );
}
