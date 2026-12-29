use super::{
    Cancel, ImageError, ImageReport, Phase, Progress, bootstrap_work, distinct, fetch_all,
    human_bytes, human_secs,
};
use eden_core::AssetId;
use eden_store::{
    Asset, AssetSource, BoxFuture, Completion, FetchRequest, Presence, Provenance, StoreError,
    Verification,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

/// A source that serves a fixed payload for every id, or fails one of
/// them, and can claim to already hold some.
#[derive(Debug)]
struct FakeSource {
    payload: usize,
    /// Answers `NotFound`: the service does not have it.
    fails: Option<AssetId>,
    /// Answers a failure that must stop the run.
    storage_fails: Option<AssetId>,
    held: Vec<AssetId>,
    fetches: AtomicUsize,
    /// This id answers only after this long; the rest at once.
    slow: Option<(AssetId, Duration)>,
    /// Time each completing poll spends on the polling thread, as a
    /// write-through's inline `store.put` does.
    poll_cost: Duration,
    /// `fetches` at the moment the slow id answered.
    fetched_when_head_answered: AtomicUsize,
}

/// Ready at a deadline, woken by a thread that sleeps until then.
struct Delay {
    at: Instant,
    armed: bool,
}

impl std::future::Future for Delay {
    type Output = ();

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<()> {
        if Instant::now() >= self.at {
            return std::task::Poll::Ready(());
        }
        if !self.armed {
            self.armed = true;
            let waker = cx.waker().clone();
            let at = self.at;
            std::thread::spawn(move || {
                std::thread::sleep(at.saturating_duration_since(Instant::now()));
                waker.wake();
            });
        }
        std::task::Poll::Pending
    }
}

impl AssetSource for FakeSource {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        self.fetches.fetch_add(1, Ordering::Relaxed);
        let id = req.id;
        let payload = self.payload;
        let fails = self.fails;
        let storage_fails = self.storage_fails;
        let deadline = self
            .slow
            .filter(|(slow, _)| *slow == id)
            .and_then(|(_, after)| Instant::now().checked_add(after));
        let poll_cost = self.poll_cost;
        let fetches = &self.fetches;
        let mark = &self.fetched_when_head_answered;
        Box::pin(async move {
            if let Some(at) = deadline {
                Delay { at, armed: false }.await;
                mark.store(fetches.load(Ordering::Relaxed), Ordering::Relaxed);
            }
            if !poll_cost.is_zero() {
                std::thread::sleep(poll_cost);
            }
            if fails == Some(id) {
                return Err(StoreError::NotFound { id, origin: "fake" });
            }
            if storage_fails == Some(id) {
                return Err(StoreError::Unavailable { origin: "fake" });
            }
            Ok(Asset {
                id,
                bytes: Arc::from(vec![0u8; payload].into_boxed_slice()),
                provenance: Provenance::Fixture,
                verification: Verification::Unchecked,
            })
        })
    }

    fn probe(&self, id: AssetId) -> Presence {
        if self.held.contains(&id) {
            Presence::Present
        } else {
            Presence::Unknown
        }
    }

    fn fetch_many(&self, _ids: Vec<AssetId>, _out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

fn source(payload: usize) -> FakeSource {
    FakeSource {
        payload,
        fails: None,
        storage_fails: None,
        held: Vec::new(),
        fetches: AtomicUsize::new(0),
        slow: None,
        poll_cost: Duration::ZERO,
        fetched_when_head_answered: AtomicUsize::new(0),
    }
}

fn ids(raw: &[u64]) -> Vec<AssetId> {
    raw.iter().copied().map(AssetId::from_raw).collect()
}

/// Fails on the window counting finished-but-unretired fetches, so a slow head
/// stops the refill at 16.
#[test]
fn a_slow_head_does_not_stop_the_refill() {
    let mut slow_head = source(8);
    slow_head.slow = Some((AssetId::from_raw(1), Duration::from_millis(150)));
    let work: Vec<u64> = (1..=40).collect();
    let mut progress = started(40);
    fetch_all(&slow_head, &ids(&work), &mut progress, &Cancel::new()).expect("served");
    assert_eq!(
        slow_head.fetched_when_head_answered.load(Ordering::Relaxed),
        40,
        "ids behind a slow head waited for it"
    );
    assert!(progress.timings().head_of_line < Duration::from_millis(50));
}

/// Fails on the head-of-line wait not counted, or counted for any park (a run
/// that is merely waiting on the network).
#[test]
fn the_head_of_line_wait_grows_when_the_head_is_slow_and_the_rest_fast() {
    const HEAD: Duration = Duration::from_millis(150);
    let work: Vec<u64> = (1..=100).collect();

    let mut slow_head = source(8);
    slow_head.slow = Some((AssetId::from_raw(1), HEAD));
    let mut progress = started(100);
    fetch_all(&slow_head, &ids(&work), &mut progress, &Cancel::new()).expect("served");
    let waited = progress.timings().head_of_line;
    assert!(
        waited >= HEAD.saturating_sub(Duration::from_millis(50)),
        "a 150 ms head held the window for only {waited:?}"
    );

    let mut progress = started(100);
    fetch_all(&source(8), &ids(&work), &mut progress, &Cancel::new()).expect("served");
    assert!(
        progress.timings().head_of_line < Duration::from_millis(50),
        "no slow head, yet {:?}",
        progress.timings().head_of_line
    );
}

/// Fails on the polls not timed.
#[test]
fn the_inline_commit_time_counts_what_the_polls_spend_on_this_thread() {
    let mut costly = source(8);
    costly.poll_cost = Duration::from_millis(10);
    let mut progress = started(5);
    fetch_all(
        &costly,
        &ids(&[1, 2, 3, 4, 5]),
        &mut progress,
        &Cancel::new(),
    )
    .expect("served");
    assert!(
        progress.timings().inline_commit >= Duration::from_millis(50),
        "{:?}",
        progress.timings().inline_commit
    );
}

fn started(total: u64) -> Progress {
    let mut p = Progress::silent();
    p.begin(total);
    p
}

#[test]
fn a_repeated_id_is_asked_for_once_and_the_order_is_kept() {
    // A duplicate would be downloaded twice and would inflate the
    // denominator the display counts against.
    assert_eq!(distinct(ids(&[7, 7, 8, 7, 3])), ids(&[7, 8, 3]));
}

/// Fails on a Bootstrap survey that leaves the announced exe out, which left
/// exe 390281 in no container.
#[test]
fn a_bootstrap_survey_asks_for_the_announced_exe_first_and_once() {
    let announced = eden_store::ServerIds {
        manifest_id: 390_280,
        latest_exe_id: 390_281,
        depend_table_id: 390_279,
    };
    assert_eq!(
        bootstrap_work(announced, ids(&[9, 390_281]), ids(&[8, 9])),
        ids(&[390_281, 9, 8])
    );
    let no_exe = eden_store::ServerIds {
        latest_exe_id: 0,
        ..announced
    };
    assert_eq!(bootstrap_work(no_exe, ids(&[9]), ids(&[8])), ids(&[9, 8]));
}

#[test]
fn an_empty_survey_is_a_completed_run_with_nothing_to_do() {
    let report = fetch_all(&source(1), &[], &mut started(0), &Cancel::new())
        .expect("no work is not a failure");
    assert_eq!(
        report,
        ImageReport {
            complete: true,
            ..ImageReport::default()
        }
    );
}

#[test]
fn a_re_run_resumes_rather_than_restarting() {
    // The resume rule, asserted: what the chain already holds is not
    // fetched again, and the run says how much that was.
    let src = FakeSource {
        held: ids(&[1, 2]),
        ..source(64)
    };
    let report = fetch_all(&src, &ids(&[1, 2, 3, 4]), &mut started(4), &Cancel::new())
        .expect("the held ones are skipped");
    assert_eq!(
        report,
        ImageReport {
            assets: 2,
            bytes: 128,
            already_held: 2,
            not_served: 0,
            complete: true,
        }
    );
    assert_eq!(
        src.fetches.load(Ordering::Relaxed),
        2,
        "a held asset is not even read, let alone downloaded"
    );
}

#[test]
fn a_cancelled_run_stops_early_and_reports_itself_incomplete() {
    // An interruption is not a failure: it returns `Ok`, and the flag is
    // what stops it being mistaken for a finished image.
    let src = source(16);
    let cancel = Cancel::new();
    cancel.stop();
    let report = fetch_all(&src, &ids(&[1, 2, 3]), &mut started(3), &cancel)
        .expect("a stop is not an error");
    assert!(!report.complete);
    assert_eq!(report.assets, 0);
    assert_eq!(
        src.fetches.load(Ordering::Relaxed),
        0,
        "the check happens before the fetch, not after"
    );
}

/// `source`, with `discarded` answering `StoreError::Discarded` (its
/// stored form could not be made at the write).
#[derive(Debug)]
struct Discarding {
    inner: FakeSource,
    discarded: AssetId,
}

impl AssetSource for Discarding {
    fn name(&self) -> &'static str {
        "discarding"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        if req.id == self.discarded {
            let id = req.id;
            return Box::pin(async move {
                Err(StoreError::Discarded {
                    id,
                    origin: "fake",
                    reason: "the bloat refused".to_owned(),
                })
            });
        }
        self.inner.fetch(req)
    }

    fn probe(&self, id: AssetId) -> Presence {
        self.inner.probe(id)
    }

    fn fetch_many(
        &self,
        ids: Vec<AssetId>,
        out: std::sync::mpsc::SyncSender<eden_store::Completion>,
    ) -> BoxFuture<'_, ()> {
        self.inner.fetch_many(ids, out)
    }
}

/// **A file discarded at the write is counted and the run goes on**, as the
/// client's download drops a file whose bloat fails. Fails on the run stopping
/// on `Discarded`.
#[test]
fn a_discarded_file_is_counted_and_the_run_continues() {
    let src = Discarding {
        inner: source(8),
        discarded: AssetId::from_raw(2),
    };
    let report = fetch_all(&src, &ids(&[1, 2, 3]), &mut started(3), &Cancel::new())
        .expect("a discarded file is not a failure");
    assert_eq!(report.not_served, 1);
    assert_eq!(report.assets, 2);
    assert!(report.complete);
}

#[test]
fn an_id_the_service_does_not_serve_is_counted_and_the_run_continues() {
    // The property `eden_store::depend` documents as the fail-safe for its
    // assumed superset. Before this, the docs promised "carries on" and the
    // code stopped on the first one -- so a single unserved id in a 171,249-id
    // survey would have thrown away hours of good work over a question about
    // which ids to ask for.
    let src = FakeSource {
        fails: Some(AssetId::from_raw(2)),
        ..source(8)
    };
    let report = fetch_all(&src, &ids(&[1, 2, 3]), &mut started(3), &Cancel::new())
        .expect("an unserved id is not a failure");
    assert_eq!(report.not_served, 1);
    assert_eq!(report.assets, 2, "the other two still landed");
    assert!(
        report.complete,
        "every id was asked about and answered, which is what complete means"
    );
}

#[test]
fn one_failed_asset_fails_the_whole_run_and_names_it() {
    // A *storage* failure, not a `NotFound`: the disk is not fixed by
    // carrying on, and this is the case with no degraded mode.
    let bad = AssetId::from_raw(2);
    let src = FakeSource {
        storage_fails: Some(bad),
        ..source(8)
    };

    match fetch_all(&src, &ids(&[1, 2, 3]), &mut started(3), &Cancel::new()) {
        Err(ImageError::Provisioning { id, .. }) => assert_eq!(id, bad),
        other => panic!("expected Provisioning for {bad}, got {other:?}"),
    }
}

#[test]
fn the_percentage_is_frozen_until_the_total_is_known() {
    // The rule taken from retail: before the dependency table lands there
    // is no denominator, and a bar bound to a placeholder reads 0% or 100%
    // and lies in both directions.
    let mut progress = Progress::silent();
    assert_eq!(progress.phase(), Phase::Connecting);
    progress.record(4096, false);
    let line = progress.line(Duration::from_secs(2), false);
    assert!(line.contains("--%"), "{line}");
    assert!(line.contains("1/? assets"), "the unknown total: {line}");
    assert!(!line.contains("left"), "no estimate on an unknown: {line}");
}

#[test]
fn the_total_arriving_ends_the_freeze_and_starts_the_percentage() {
    let mut progress = started(4);
    assert_eq!(progress.phase(), Phase::Downloading);
    progress.record(1024, false);
    let line = progress.line(Duration::from_secs(4), false);
    assert!(line.contains("25.0%"), "{line}");
    assert!(line.contains("1/4 assets"), "{line}");
    // 3 left at one asset per 4 s.
    assert!(line.contains("~0:12 left"), "{line}");
}

#[test]
fn a_resumed_run_does_not_promise_an_estimate_borrowed_from_its_skips() {
    // Measured defect: a real resume skipped 1,991 assets in milliseconds
    // and then advertised "~34:16 left" against a true ~2 hours, because
    // the rate basis included assets that cost nothing.
    let mut progress = started(1000);
    for _ in 0..99 {
        progress.record(0, true);
    }
    progress.record(1024, false);

    let line = progress.line(Duration::from_secs(10), false);
    assert!(line.contains("99 already held"), "{line}");
    // One real fetch in 10 s, 900 left: pessimistic, and it improves.
    assert!(line.contains("~2:30:00 left"), "{line}");
}

#[test]
fn an_estimate_needs_at_least_one_real_fetch_to_rest_on() {
    let mut progress = started(100);
    for _ in 0..10 {
        progress.record(0, true);
    }
    let line = progress.line(Duration::from_secs(5), false);
    assert!(
        !line.contains("left"),
        "nothing has been fetched, so there is no rate: {line}"
    );
}

#[test]
fn the_percentage_never_moves_backwards() {
    // Retail ratchets; a bar that jumps back on an hour-long run is what a
    // user remembers. Growing the denominator is the case that would do it.
    let mut progress = started(4);
    progress.record(0, false);
    progress.record(0, false);
    assert!(
        progress
            .line(Duration::from_secs(1), false)
            .contains("50.0%")
    );

    progress.total = Some(100);
    let line = progress.line(Duration::from_secs(1), false);
    assert!(
        line.contains("50.0%"),
        "the ratchet holds the old value rather than dropping to 2%: {line}"
    );
}

#[test]
fn completion_is_decided_by_equality_and_not_by_the_ratio() {
    // A rounding error must not be able to say "100%" with work left, nor
    // "99.9%" with none.
    let mut progress = started(3);
    for _ in 0..3 {
        progress.record(1, false);
    }
    let line = progress.line(Duration::from_secs(1), true);
    assert!(line.contains("100.0%"), "{line}");
    assert!(line.contains("3/3 assets"), "{line}");
    assert!(!line.contains("left"), "nothing left to estimate: {line}");
}

#[test]
fn the_rate_is_smoothed_across_the_window_rather_than_the_last_step() {
    // Retail sums an 8-slot ring rather than dividing the last interval,
    // and an unsmoothed rate on a long transfer jitters badly.
    let mut progress = started(8);
    let base = Instant::now();
    progress.ring.clear();
    progress.ring.push_back((0, base));
    progress.bytes = 8 * 1024 * 1024;
    progress
        .ring
        .push_back((progress.bytes, base + Duration::from_secs(2)));
    assert_eq!(
        progress.smoothed_rate(),
        4 * 1024 * 1024,
        "8 MiB over the 2 s window, not over the last record"
    );
}

#[test]
fn the_rate_window_never_divides_by_zero() {
    let mut progress = Progress::silent();
    progress.ring.clear();
    assert_eq!(progress.smoothed_rate(), 0, "an empty window");
    let now = Instant::now();
    progress.ring.push_back((10, now));
    progress.ring.push_back((99, now));
    assert_eq!(progress.smoothed_rate(), 0, "two samples, no elapsed time");
}

#[test]
fn the_rate_window_holds_eight_samples() {
    let mut progress = started(100);
    for _ in 0..40 {
        progress.sample();
    }
    assert_eq!(progress.ring.len(), super::RATE_SAMPLES);
}

#[test]
fn a_byte_counter_survives_four_gigabytes() {
    // A `u32` here wraps into a plausible smaller number, so a display
    // reads `0.3 GiB` after `4.3 GiB` and looks like a slow download
    // rather than a bug. This is the assertion that would have caught it.
    let mut progress = started(2);
    progress.record(4 * 1024 * 1024 * 1024, false);
    progress.record(300 * 1024 * 1024, false);
    assert_eq!(progress.bytes, 4_609_540_096, "4 GiB + 300 MiB, unwrapped");
    assert!(
        progress
            .line(Duration::from_secs(1), true)
            .contains("4.2 GiB"),
        "{}",
        progress.line(Duration::from_secs(1), true)
    );
}

#[test]
fn sizes_and_durations_read_the_way_a_person_would_say_them() {
    assert_eq!(human_bytes(0), "0 B");
    assert_eq!(human_bytes(999), "999 B");
    assert_eq!(human_bytes(1536), "1.5 KiB");
    assert_eq!(human_bytes(3 * 1024 * 1024 * 1024), "3.0 GiB");
    assert_eq!(human_secs(9), "0:09");
    assert_eq!(human_secs(3130), "52:10");
    assert_eq!(human_secs(15127), "4:12:07");
}
