//! `NetworkSource` against a fake file service, offline.
//!
//! Every host named here is `.invalid` or loopback; nothing reaches a real
//! server.

use super::{
    ConnectionLimits, MAX_CONNECTS_IN_FLIGHT, MAX_CONNECTS_PER_GROUP, MAX_STALLS, NetworkSource,
    STALL_WINDOW, active_from, max_window_from, max_window_now, set_max_window, shuffle_hosts,
};
use crate::asset::{Asset, FetchRequest, Presence, Verification};
use crate::error::StoreError;
use crate::pool::block_on;
use crate::source::AssetSource;
use eden_core::AssetId;
use eden_network::error::NetworkError;
use eden_network::file::{CONNECT_PAYLOAD, MAX_INTEGRITY_ATTEMPTS};
use eden_network::transport::{
    BoxFuture, ConnectionId, FileTransport, NetAddress, SocketNotify, SocketNotifySink,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// The flow-control epoch both ends start at.
const BATCH: u8 = 0xF1;
/// Server message types, by number rather than through `ServerKind`:
/// a test that built its frames from the same table the parser reads would
/// agree with the parser about a wrong number.
const KIND_BUILD_FILE_IDS: u8 = 2;
const KIND_FILE_NOT_FOUND: u8 = 4;
const KIND_FILE_INFO: u8 = 5;
const KIND_DATA: u8 = 6;

/// A retry floor short enough that a test which kills connections does not
/// wait out the client's 9999 ms.
const FAST_RETRY: Duration = Duration::from_millis(10);

/// Long enough for any of these tests on a loaded machine; a hang is the
/// failure being guarded against, and it is reported as one.
const PATIENCE: Duration = Duration::from_secs(20);

/// A real, decodable payload in the archive's Huffman+LZ representation:
/// 36 compressed bytes that expand to `b"ABCDDCBA"` eight times.
///
/// Copied from `eden-network`'s own session tests. It is synthetic, not retail
/// data; `.gitignore` forbids committing any.
const DECODABLE: &[u8] = &[
    0x0b, 0x45, 0x00, 0x00, 0x10, 0xda, 0x40, 0x83, 0x44, 0x08, 0x21, 0x84, 0x52, 0xc8, 0x00, 0x80,
    0x5d, 0x80, 0x74, 0x01, 0x05, 0x48, 0x17, 0x20, 0x80, 0x74, 0x01, 0xd2, 0x48, 0x17, 0x20, 0x5d,
    0x00, 0x00, 0x80, 0x05,
];
/// What [`DECODABLE`] expands to: 64 bytes.
const DECODED_LEN: u32 = 64;

pub(crate) fn decoded_plain() -> Vec<u8> {
    b"ABCDDCBA".repeat(8)
}

/// CRC-32 (IEEE), seeded, so the client's chaining over the file id is
/// expressible directly.
///
/// A third copy of the algorithm, deliberately: a test that computed its
/// expectation by calling the implementation would agree with whatever the
/// implementation did.
fn crc32(seed: u32, data: &[u8]) -> u32 {
    let mut crc = !seed;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = crc.wrapping_shr(1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn expected_crc(file_id: u32) -> u32 {
    crc32(crc32(0, &decoded_plain()), &file_id.to_le_bytes())
}

/// Frames one server message: `{batch, kind, u16 length}` plus body.
fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let length = u16::try_from(body.len().saturating_add(4)).expect("test message fits");
    let mut v = vec![BATCH, kind];
    v.extend_from_slice(&length.to_le_bytes());
    v.extend_from_slice(body);
    v
}

/// The handshake response: 0x20 total, so 0x1c of body.
fn build_file_ids() -> Vec<u8> {
    let mut body = vec![0u8; 0x1c];
    body.splice(0..4, 0x10u32.to_le_bytes());
    body.splice(8..12, 0x20u32.to_le_bytes());
    frame(KIND_BUILD_FILE_IDS, &body)
}

fn file_info(file_id: u32, output: u32, compressed: u32, crc: u32) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&file_id.to_le_bytes());
    body.extend_from_slice(&output.to_le_bytes());
    body.extend_from_slice(&compressed.to_le_bytes());
    body.extend_from_slice(&crc.to_le_bytes());
    frame(KIND_FILE_INFO, &body)
}

fn le_u16(bytes: &[u8], at: usize) -> u16 {
    let lo = bytes.get(at).copied().unwrap_or(0);
    let hi = bytes.get(at.saturating_add(1)).copied().unwrap_or(0);
    u16::from_le_bytes([lo, hi])
}

fn le_u32(bytes: &[u8], at: usize) -> u32 {
    let mut out = [0u8; 4];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = bytes.get(at.saturating_add(i)).copied().unwrap_or(0);
    }
    u32::from_le_bytes(out)
}

/// How the fake service answers one request for one id.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Answer {
    /// The real fixture, which decodes and checksums.
    Good,
    /// Bytes carrying a format nibble the decoder rejects.
    Undecodable,
    /// The service has no such file, and closes the connection saying so.
    Missing,
    /// The connection dies after the size declaration and before the
    /// payload.
    DropMidTransfer,
}

#[derive(Debug, Default)]
struct Log {
    connects: u32,
    requests: BTreeMap<u32, u32>,
    /// Which connection carried each request for an id, in order.
    carried_on: BTreeMap<u32, Vec<u64>>,
    /// The version each request for an id named, in order.
    versions: BTreeMap<u32, Vec<u32>>,
    /// Every window message's bytes, in order.
    windows: Vec<u32>,
    /// Every id answered, in the order the requests were served.
    order: Vec<u32>,
}

/// Concurrency the fake observed, as high-water marks.
#[derive(Debug, Default)]
struct Gauge {
    connecting: usize,
    max_connecting: usize,
    per_host: BTreeMap<String, usize>,
    max_per_host: usize,
    busy: usize,
    max_busy: usize,
}

/// One connection the fake holds open.
struct Open {
    sink: Arc<dyn SocketNotifySink>,
    /// With a simulated RTT: the connection's request queue, served by its
    /// own thread, one transfer at a time.
    work: Option<std::sync::mpsc::Sender<u32>>,
}

/// A file service that speaks the real wire protocol into the real
/// `FileSession`, over no socket at all, and holds any number of
/// connections.
///
/// Tests never touch the network. Every test in this
/// module runs against this and reaches nothing.
pub(crate) struct FakeService {
    me: Weak<Self>,
    /// Answers to give for an id, in order, before falling back.
    scripted: Mutex<BTreeMap<u32, Vec<Answer>>>,
    fallback: Answer,
    refuse: bool,
    /// Accepts the connection, then answers the handshake with a message
    /// type the protocol does not define.
    garble_handshake: Mutex<bool>,
    /// How long a connect takes, so attempts overlap and can be counted.
    connect_delay: Duration,
    /// Per-transfer latency. `None` answers inside `send`.
    rtt: Option<Duration>,
    open: Mutex<BTreeMap<u64, Open>>,
    next_conn: AtomicU64,
    log: Mutex<Log>,
    gauge: Mutex<Gauge>,
    /// While set, every connect waits: the in-flight count then shows what
    /// the driver launched, not what the scheduler happened to overlap.
    hold: Mutex<bool>,
    released: std::sync::Condvar,
    /// Frames held back until this many ids have been requested.
    ///
    /// **The only way to tell a pipelined batch from a serial one in a
    /// harness that answers inside `send`.** With `until = N` nothing is
    /// answered until `N` requests have arrived, so an implementation that
    /// waits for each answer before sending the next request never gets its
    /// first one.
    withhold: Mutex<Withhold>,
}

/// See [`FakeService::withhold`]. `until == 0` is off.
#[derive(Debug, Default)]
struct Withhold {
    until: usize,
    seen: usize,
    buffered: Vec<(u64, Vec<u8>)>,
}

// `SocketNotifySink` is not `Debug`, and `FileTransport` requires one.
impl std::fmt::Debug for FakeService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeService")
            .field("fallback", &self.fallback)
            .field("refuse", &self.refuse)
            .finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl FakeService {
    fn make(
        fallback: Answer,
        refuse: bool,
        connect_delay: Duration,
        rtt: Option<Duration>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            scripted: Mutex::new(BTreeMap::new()),
            fallback,
            refuse,
            garble_handshake: Mutex::new(false),
            connect_delay,
            rtt,
            open: Mutex::new(BTreeMap::new()),
            next_conn: AtomicU64::new(1),
            log: Mutex::new(Log::default()),
            gauge: Mutex::new(Gauge::default()),
            withhold: Mutex::new(Withhold::default()),
            hold: Mutex::new(false),
            released: std::sync::Condvar::new(),
        })
    }

    /// A service whose connects wait for [`FakeService::release`]; each
    /// transfer then takes `rtt`, if given.
    fn holding(rtt: Option<Duration>) -> Arc<Self> {
        let service = Self::make(Answer::Good, false, Duration::ZERO, rtt);
        *lock(&service.hold) = true;
        service
    }

    fn release(&self) {
        *lock(&self.hold) = false;
        self.released.notify_all();
    }

    fn connecting_now(&self) -> usize {
        lock(&self.gauge).connecting
    }

    pub(crate) fn serving(fallback: Answer) -> Arc<Self> {
        Self::make(fallback, false, Duration::ZERO, None)
    }

    /// A service that answers nothing until `until` requests have arrived,
    /// then answers all of them at once.
    fn withholding(fallback: Answer, until: usize) -> Arc<Self> {
        let service = Self::serving(fallback);
        lock(&service.withhold).until = until;
        service
    }

    fn refusing() -> Arc<Self> {
        Self::make(Answer::Good, true, Duration::ZERO, None)
    }

    /// A service that accepts every connection and never announces itself.
    fn garbling() -> Arc<Self> {
        let service = Self::serving(Answer::Good);
        *lock(&service.garble_handshake) = true;
        service
    }

    /// Connects take `connect_delay`; each transfer takes `rtt`, one at a
    /// time per connection.
    fn slow(fallback: Answer, connect_delay: Duration, rtt: Option<Duration>) -> Arc<Self> {
        Self::make(fallback, false, connect_delay, rtt)
    }

    /// Scripts the answers for `file_id`, in order, before the fallback.
    fn script(&self, file_id: u32, answers: &[Answer]) {
        lock(&self.scripted).insert(file_id, answers.to_vec());
    }

    pub(crate) fn connects(&self) -> u32 {
        lock(&self.log).connects
    }

    pub(crate) fn requests_for(&self, file_id: u32) -> u32 {
        lock(&self.log).requests.get(&file_id).copied().unwrap_or(0)
    }

    fn carried_on(&self, file_id: u32) -> Vec<u64> {
        lock(&self.log)
            .carried_on
            .get(&file_id)
            .cloned()
            .unwrap_or_default()
    }

    fn open_connections(&self) -> usize {
        lock(&self.open).len()
    }

    fn max_connecting(&self) -> usize {
        lock(&self.gauge).max_connecting
    }

    fn max_per_host(&self) -> usize {
        lock(&self.gauge).max_per_host
    }

    fn max_busy(&self) -> usize {
        lock(&self.gauge).max_busy
    }

    fn deliver(&self, conn: u64, frames: &[Vec<u8>]) {
        let sink = lock(&self.open).get(&conn).map(|o| Arc::clone(&o.sink));
        let Some(sink) = sink else {
            return;
        };
        for bytes in frames {
            sink.on_notify(ConnectionId::new(conn), SocketNotify::DataAvailable(bytes));
        }
    }

    fn close(&self, conn: u64) {
        let held = lock(&self.open).remove(&conn);
        let Some(open) = held else {
            return;
        };
        open.sink
            .on_notify(ConnectionId::new(conn), SocketNotify::Disconnected);
    }

    /// The frames answering one requested id, and whether the service then
    /// hangs up.
    fn answer(&self, conn: u64, file_id: u32) -> (Vec<Vec<u8>>, bool) {
        {
            let mut log = lock(&self.log);
            log.requests
                .entry(file_id)
                .and_modify(|n| *n = n.saturating_add(1))
                .or_insert(1);
            log.carried_on.entry(file_id).or_default().push(conn);
            log.order.push(file_id);
        }
        let answer = {
            let mut scripted = lock(&self.scripted);
            match scripted.get_mut(&file_id) {
                Some(queue) if !queue.is_empty() => queue.remove(0),
                _ => self.fallback,
            }
        };
        let compressed = u32::try_from(DECODABLE.len()).expect("the fixture fits");
        Self::frames_for(file_id, answer, compressed)
    }

    fn frames_for(file_id: u32, answer: Answer, compressed: u32) -> (Vec<Vec<u8>>, bool) {
        match answer {
            Answer::Good => (
                vec![
                    file_info(file_id, DECODED_LEN, compressed, expected_crc(file_id)),
                    frame(KIND_DATA, DECODABLE),
                ],
                false,
            ),
            Answer::Undecodable => {
                // Format nibble 2: neither the Huffman+LZ branch nor the
                // delta branch, so the decoder calls it corrupt data.
                let body = [0x00u8, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x00];
                (
                    vec![
                        file_info(file_id, 64, 8, 0xDEAD_BEEF),
                        frame(KIND_DATA, &body),
                    ],
                    false,
                )
            }
            Answer::Missing => (vec![frame(KIND_FILE_NOT_FOUND, &[])], true),
            Answer::DropMidTransfer => (
                vec![file_info(
                    file_id,
                    DECODED_LEN,
                    compressed,
                    expected_crc(file_id),
                )],
                true,
            ),
        }
    }

    /// Serves one connection's queue with the simulated RTT, one transfer at
    /// a time, as the service serialises transfers on a connection.
    fn serve(&self, conn: u64, rtt: Duration, queue: &std::sync::mpsc::Receiver<u32>) {
        while let Ok(file_id) = queue.recv() {
            {
                let mut g = lock(&self.gauge);
                g.busy = g.busy.saturating_add(1);
                g.max_busy = g.max_busy.max(g.busy);
            }
            std::thread::sleep(rtt);
            let (frames, ends) = self.answer(conn, file_id);
            self.deliver(conn, &frames);
            if ends {
                self.close(conn);
            }
            let mut g = lock(&self.gauge);
            g.busy = g.busy.saturating_sub(1);
        }
    }
}

impl FileTransport for FakeService {
    fn connect(
        &self,
        addr: NetAddress,
        notify: Arc<dyn SocketNotifySink>,
    ) -> BoxFuture<'_, Result<ConnectionId, NetworkError>> {
        Box::pin(async move {
            if self.refuse {
                return Err(NetworkError::ConnectFailed {
                    host: addr.host,
                    port: addr.port,
                    source: std::io::Error::from(std::io::ErrorKind::ConnectionRefused),
                });
            }
            {
                let mut g = lock(&self.gauge);
                g.connecting = g.connecting.saturating_add(1);
                g.max_connecting = g.max_connecting.max(g.connecting);
                let on_host = g.per_host.entry(addr.host.clone()).or_default();
                *on_host = on_host.saturating_add(1);
                let on_host = *on_host;
                g.max_per_host = g.max_per_host.max(on_host);
            }
            {
                let mut held = lock(&self.hold);
                while *held {
                    held = self
                        .released
                        .wait(held)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
            }
            if !self.connect_delay.is_zero() {
                std::thread::sleep(self.connect_delay);
            }
            {
                let mut g = lock(&self.gauge);
                g.connecting = g.connecting.saturating_sub(1);
                if let Some(on_host) = g.per_host.get_mut(&addr.host) {
                    *on_host = on_host.saturating_sub(1);
                }
            }
            {
                let mut log = lock(&self.log);
                log.connects = log.connects.saturating_add(1);
            }
            let raw = self.next_conn.fetch_add(1, Ordering::Relaxed);
            let work = self.rtt.map(|rtt| {
                let (tx, rx) = std::sync::mpsc::channel::<u32>();
                let me = self.me.clone();
                std::thread::spawn(move || {
                    if let Some(me) = me.upgrade() {
                        me.serve(raw, rtt, &rx);
                    }
                });
                tx
            });
            // Registered before it is announced, exactly as `TcpTransport`
            // does — the driver adopts the id from the announcement, so a
            // send must already work when it arrives.
            lock(&self.open).insert(
                raw,
                Open {
                    sink: Arc::clone(&notify),
                    work,
                },
            );
            let conn = ConnectionId::new(raw);
            notify.on_notify(conn, SocketNotify::Connected);
            Ok(conn)
        })
    }

    fn send(&self, conn: ConnectionId, bytes: &[u8]) -> Result<(), NetworkError> {
        let raw = conn.get();
        let work = match lock(&self.open).get(&raw) {
            Some(open) => open.work.clone(),
            None => return Err(NetworkError::NotConnected { id: raw }),
        };
        if bytes == CONNECT_PAYLOAD {
            if *lock(&self.garble_handshake) {
                // Type 0 is not a message the protocol defines.
                self.deliver(raw, &[frame(0, &[])]);
                return Ok(());
            }
            self.deliver(raw, &[build_file_ids()]);
            return Ok(());
        }
        // One `send` can carry an acknowledgement and a request together.
        let mut rest = bytes;
        let mut frames = Vec::new();
        let mut hang_up = false;
        while rest.len() >= 4 {
            let length = usize::from(le_u16(rest, 2)).max(4);
            let Some(message) = rest.get(..length) else {
                break;
            };
            if message.get(1) == Some(&0x10) && message.len() >= 12 {
                lock(&self.log).windows.push(le_u32(message, 8));
            }
            if message.get(1) == Some(&3) {
                for entry in message.get(4..).unwrap_or_default().as_chunks::<8>().0 {
                    let file_id = le_u32(entry, 0);
                    lock(&self.log)
                        .versions
                        .entry(file_id)
                        .or_default()
                        .push(le_u32(entry, 4));
                    if let Some(work) = &work {
                        // A worker gone means the connection closed; the
                        // driver hears that from the close.
                        let _sent = work.send(file_id);
                        continue;
                    }
                    let (mut more, ends) = self.answer(raw, file_id);
                    frames.append(&mut more);
                    hang_up |= ends;
                    if ends {
                        break;
                    }
                }
            }
            rest = rest.get(length..).unwrap_or_default();
        }
        // The withhold gate: count requests, release everything at `until`.
        {
            let mut held = lock(&self.withhold);
            if held.until != 0 {
                let asked: u32 = lock(&self.log).requests.values().sum();
                held.seen = usize::try_from(asked).unwrap_or(usize::MAX);
                held.buffered.extend(frames.drain(..).map(|f| (raw, f)));
                if held.seen < held.until {
                    return Ok(());
                }
                let release = std::mem::take(&mut held.buffered);
                drop(held);
                for (on, f) in release {
                    self.deliver(on, &[f]);
                }
                if hang_up {
                    self.close(raw);
                }
                return Ok(());
            }
        }
        self.deliver(raw, &frames);
        if hang_up {
            self.close(raw);
        }
        Ok(())
    }

    fn disconnect(&self, conn: ConnectionId) {
        lock(&self.open).remove(&conn.get());
    }

    fn set_nagling(&self, _conn: ConnectionId, _on: bool) {}
}

/// The client's limits with [`FAST_RETRY`] and `active` connections; the
/// stall bound gives up at once (no [`STALL_WINDOW`]) and connects are not
/// spaced (no [`CONNECT_GUARD`]).
fn limits(active: usize) -> ConnectionLimits {
    ConnectionLimits {
        server_retry: FAST_RETRY,
        stall_window: Duration::ZERO,
        connect_guard: Duration::ZERO,
        ..ConnectionLimits::CLIENT.with_active(active)
    }
}

/// Two hosts rather than twelve, so `NoServerAvailable` names a number a
/// test can assert on. The client's limits, with a short retry floor.
fn source(service: &Arc<FakeService>) -> NetworkSource {
    source_with(service, &["file1.invalid", "file2.invalid"], limits(1))
}

fn source_with(
    service: &Arc<FakeService>,
    hosts: &[&str],
    limits: ConnectionLimits,
) -> NetworkSource {
    let transport: Arc<dyn FileTransport> = Arc::<FakeService>::clone(service);
    NetworkSource::with_config(
        transport,
        hosts.iter().map(|h| (*h).to_owned()).collect(),
        6112,
        limits,
    )
}

/// `n` hosts, all `.invalid`.
fn invalid_hosts(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("file{i}.invalid")).collect()
}

fn fetch(src: &NetworkSource, raw: u64) -> Result<Asset, StoreError> {
    block_on(src.fetch(FetchRequest::one_off(AssetId::from_raw(raw))))
}

/// Fetches every id at once and waits at most [`PATIENCE`] for all of them.
fn fetch_all(src: &Arc<NetworkSource>, raw: &[u64]) -> Vec<Result<Asset, StoreError>> {
    let ids: Vec<AssetId> = raw.iter().copied().map(AssetId::from_raw).collect();
    let (tx, rx) = std::sync::mpsc::sync_channel(ids.len());
    let worker_src = Arc::clone(src);
    let wanted = ids.clone();
    let worker = std::thread::spawn(move || block_on(worker_src.fetch_many(wanted, tx)));
    let mut out = Vec::new();
    for _ in 0..ids.len() {
        match rx.recv_timeout(PATIENCE) {
            Ok(completion) => out.push(completion.result),
            Err(error) => panic!(
                "only {} of {} fetches answered ({error}): a hang",
                out.len(),
                ids.len()
            ),
        }
    }
    drop(worker.join());
    out
}

/// Polls `cond` until it holds or [`PATIENCE`] runs out.
fn eventually(what: &str, mut cond: impl FnMut() -> bool) {
    let started = Instant::now();
    while !cond() {
        assert!(started.elapsed() < PATIENCE, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Fails on: `fetch_many` awaiting each id before requesting the next, which
/// makes a batch of N cost N round trips and leaves the service's pipelining
/// unused.
#[test]
fn fetch_many_puts_every_id_in_flight_before_awaiting_any() {
    let service = FakeService::withholding(Answer::Good, 3);
    let src = Arc::new(source(&service));
    let seen = fetch_all(&src, &[0x5f0af, 0x5f0b0, 0x5f0b1]);
    assert_eq!(seen.len(), 3);
    for result in &seen {
        assert!(result.is_ok(), "did not serve: {:?}", result.as_ref().err());
    }
}

#[test]
fn an_id_the_service_refuses_is_absent_and_the_next_one_still_arrives() {
    // The service answers an unserved id by closing the connection, which
    // ends the session for good. If that ended the run, one bad id would
    // kill a multi-hour `-image` — which is what a survey over ids the
    // service may not have would meet.
    let service = FakeService::serving(Answer::Good);
    service.script(1, &[Answer::Missing]);
    let src = source(&service);

    let missing = fetch(&src, 1).expect_err("the service has no file 1");
    assert!(
        matches!(&missing, StoreError::NotFound { id, origin }
                 if *id == AssetId::from_raw(1) && *origin == "arenanet"),
        "got {missing:?}"
    );
    assert!(
        missing.should_fall_through(),
        "an absent asset is what a fallthrough chain exists for"
    );

    let asset = fetch(&src, 2).expect("the session was rebuilt");
    assert_eq!(&*asset.bytes, decoded_plain().as_slice());
    assert!(
        service.connects() >= 2,
        "a failed session is not reusable, so a second connection is the only way"
    );
}

/// An unserved id asked among others on one connection: the refusal names no id, so each
/// is asked again alone; the unserved one is absent and the rest arrive. Fails without
/// suspects: every fetch then fails at the stall bound.
#[test]
fn an_unnamed_refusal_among_several_asks_each_alone() {
    let service = FakeService::holding(None);
    service.script(10, &[Answer::Missing; 8]);
    let src = Arc::new(source(&service));
    let worker_src = Arc::clone(&src);
    let fetches =
        std::thread::spawn(move || fetch_all(&worker_src, &[10, 0x5f0af, 0x5f0b0, 0x5f0b1]));
    eventually("a connect waits", || service.connecting_now() > 0);
    std::thread::sleep(Duration::from_millis(50));
    service.release();
    let seen = fetches.join().expect("the fetches end");
    assert!(
        matches!(&seen[0], Err(StoreError::NotFound { id, .. }) if *id == AssetId::from_raw(10)),
        "{:?}",
        seen[0].as_ref().err()
    );
    for result in &seen[1..] {
        assert!(result.is_ok(), "{:?}", result.as_ref().err());
    }
}

/// A reader's request goes ahead of the ids already waiting. `fetch` queues on
/// the calling thread, so all four are queued before a connection opens.
/// Fails when queued at the back: the first id served is then the download's.
#[test]
fn an_urgent_request_is_asked_first() {
    let service = FakeService::holding(None);
    let src = source(&service);
    let mut asked: Vec<_> = [0x5f0af, 0x5f0b0, 0x5f0b1]
        .map(|id| src.fetch(FetchRequest::one_off(AssetId::from_raw(id))))
        .into();
    asked.push(src.fetch(FetchRequest::one_off(AssetId::from_raw(0x5f0b2)).urgently()));
    service.release();
    for answer in asked {
        assert!(block_on(answer).is_ok());
    }
    assert_eq!(lock(&service.log).order.first(), Some(&0x5f0b2));
}

#[test]
fn one_corrupt_payload_is_survivable() {
    let service = FakeService::serving(Answer::Good);
    service.script(7, &[Answer::Undecodable]);
    let src = source(&service);

    let asset = fetch(&src, 7).expect("the retry succeeds");
    assert_eq!(&*asset.bytes, decoded_plain().as_slice());
    assert_eq!(service.requests_for(7), 2);
}

/// A [`super::DeltaBases`] with one base for file 7, counting its calls.
#[derive(Debug, Default)]
struct OneBase {
    fetched: AtomicU64,
    failed: AtomicU64,
}

impl super::DeltaBases for OneBase {
    fn base_for(&self, file_id: u32) -> Option<(u32, Arc<[u8]>)> {
        (file_id == 7).then(|| (5, Arc::from(vec![0u8; 16])))
    }
    fn fetched(&self, _file_id: u32) {
        self.fetched.fetch_add(1, Ordering::Relaxed);
    }
    fn delta_failed(&self, _file_id: u32) {
        self.failed.fetch_add(1, Ordering::Relaxed);
    }
}

/// Delta wire: a file with a base is asked at that version; a delta that does
/// not apply forgets its base and the same id is asked at version 0, without
/// spending an integrity attempt; a file with no base is asked whole.
#[test]
fn a_failed_delta_falls_back_to_the_whole_file() {
    let service = FakeService::serving(Answer::Good);
    service.script(7, &[Answer::Undecodable]);
    let bases = Arc::new(OneBase::default());
    let as_bases: Arc<dyn super::DeltaBases> = Arc::<OneBase>::clone(&bases);
    let deltas = super::Deltas {
        bases: Some(as_bases),
        ..super::Deltas::default()
    };
    let transport: Arc<dyn FileTransport> = Arc::<FakeService>::clone(&service);
    let src = NetworkSource::start(
        transport,
        vec!["file1.invalid".to_owned()],
        6112,
        limits(1),
        deltas,
    );

    let asset = fetch(&src, 7).expect("the whole file after the failed delta");
    assert_eq!(&*asset.bytes, decoded_plain().as_slice());
    assert_eq!(lock(&service.log).versions.get(&7), Some(&vec![5, 0]));
    assert_eq!(service.connects(), 1, "the fallback reuses the session");
    assert_eq!(bases.failed.load(Ordering::Relaxed), 1);
    assert_eq!(bases.fetched.load(Ordering::Relaxed), 1);

    fetch(&src, 8).expect("a file with no base");
    assert_eq!(lock(&service.log).versions.get(&8), Some(&vec![0]));
}

/// After a connection closes, the next connect waits out the client's
/// spacing ([`CONNECT_GUARD`], here 300 ms) even with another host free; the
/// first connect does not wait. Fails when `ensure_connections` skips the guard
/// check: the second connect comes at once.
#[test]
fn a_reconnect_waits_out_the_connect_guard() {
    let guard = Duration::from_millis(300);
    let service = FakeService::serving(Answer::Good);
    service.script(9, &[Answer::DropMidTransfer]);
    let spaced = ConnectionLimits {
        connect_guard: guard,
        ..limits(1)
    };
    let src = source_with(&service, &["file1.invalid", "file2.invalid"], spaced);
    let started = std::time::Instant::now();
    fetch(&src, 8).expect("the first connect serves at once");
    assert!(started.elapsed() < guard, "{:?}", started.elapsed());
    let dropped = std::time::Instant::now();
    fetch(&src, 9).expect("served on the next connection");
    assert!(dropped.elapsed() >= guard, "{:?}", dropped.elapsed());
    assert_eq!(service.connects(), 2);
}

/// The service resets a burst of connections and then serves again: inside
/// the stall window the id is asked for again until it comes; with no
/// window the same burst ends the fetch at the stall bound. Fails when
/// `count_stall` skips the window check: the first fetch fails.
#[test]
fn a_burst_of_dead_connections_inside_the_stall_window_is_retried() {
    let burst = [Answer::DropMidTransfer; 5];
    let service = FakeService::serving(Answer::Good);
    service.script(9, &burst);
    let patient = ConnectionLimits {
        stall_window: Duration::from_mins(1),
        ..limits(1)
    };
    let src = source_with(&service, &["file1.invalid", "file2.invalid"], patient);
    let asset = fetch(&src, 9).expect("served after the burst");
    assert_eq!(&*asset.bytes, decoded_plain().as_slice());
    assert_eq!(service.requests_for(9), 6);

    let service = FakeService::serving(Answer::Good);
    service.script(9, &burst);
    let error = fetch(&source(&service), 9).expect_err("the bound with no window");
    assert!(
        matches!(
            error,
            StoreError::Network {
                error: NetworkError::ConnectionLost { .. },
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(ConnectionLimits::CLIENT.stall_window, STALL_WINDOW);
}

/// After the stall bound fails what was waiting, the count starts again: one
/// later dead link is retried rather than read as the bound reached. Fails if
/// the count survives the give-up: the second fetch fails at its first drop.
#[test]
fn the_stall_count_starts_again_after_it_gives_up() {
    let service = FakeService::serving(Answer::Good);
    service.script(9, &[Answer::DropMidTransfer; 5]);
    service.script(10, &[Answer::DropMidTransfer]);
    let src = source(&service);
    let error = fetch(&src, 9).expect_err("the bound with no window");
    assert!(
        matches!(
            error,
            StoreError::Network {
                error: NetworkError::ConnectionLost { .. },
                ..
            }
        ),
        "{error:?}"
    );
    let asset = fetch(&src, 10).expect("one dead link after the outage is retried");
    assert_eq!(&*asset.bytes, decoded_plain().as_slice());
}

#[test]
fn an_asset_id_wider_than_the_service_addresses_is_absent_without_a_request() {
    let service = FakeService::serving(Answer::Good);
    let src = source(&service);
    let error =
        fetch(&src, u64::from(u32::MAX).saturating_add(1)).expect_err("no 33-bit file id exists");
    assert!(matches!(error, StoreError::NotFound { .. }), "{error:?}");
    assert_eq!(service.connects(), 0, "nothing was asked of the service");
}

#[test]
fn probe_never_claims_to_know() {
    let service = FakeService::serving(Answer::Good);
    let src = source(&service);
    assert_eq!(src.probe(AssetId::from_raw(1)), Presence::Unknown);
    assert_eq!(service.connects(), 0, "probe may not touch the network");
}

#[test]
fn no_server_answering_is_a_network_failure_that_counts_its_attempts() {
    let service = FakeService::refusing();
    let src = source(&service);
    let error = fetch(&src, 1).expect_err("nothing accepted a connection");
    match error {
        StoreError::Network {
            origin,
            error: NetworkError::NoServerAvailable { attempts },
        } => {
            assert_eq!(origin, "arenanet");
            assert_eq!(attempts, 2, "both hosts were tried before giving up");
        }
        other => panic!("expected NoServerAvailable, got {other:?}"),
    }
}

/// A service that accepts and then fails its handshake delivers nothing:
/// each such connection counts as a stall, the host is backed off and
/// redialled, and the waiting fetch fails at the stall bound instead of
/// waiting forever.
#[test]
fn a_service_that_never_announces_fails_the_fetch_at_the_stall_bound() {
    let service = FakeService::garbling();
    let src = Arc::new(source(&service));
    let results = fetch_all(&src, &[1]);
    let error = results.into_iter().next().expect("one answer");
    assert!(
        matches!(
            error,
            Err(StoreError::Network {
                error: NetworkError::ConnectionLost { .. },
                ..
            })
        ),
        "{error:?}"
    );
    assert!(service.connects() > MAX_STALLS, "{}", service.connects());
}

#[test]
fn two_callers_wanting_one_asset_are_both_answered() {
    let service = FakeService::serving(Answer::Good);
    let src = Arc::new(source(&service));
    let other = Arc::clone(&src);
    let worker = std::thread::spawn(move || fetch(&other, 0x30));
    let here = fetch(&src, 0x30);

    assert!(here.is_ok(), "{here:?}");
    let there = worker.join().expect("the second caller finished");
    assert!(there.is_ok(), "{there:?}");
}

#[test]
fn the_stall_bound_and_the_integrity_bound_are_different_numbers() {
    // Two different failures with two different budgets. Conflating them
    // is how a run either gives up early or spins forever.
    assert_eq!(MAX_INTEGRITY_ATTEMPTS, 3);
    assert_eq!(MAX_STALLS, 3);
}

/// Fails on the dev switch read loosely: `0`, `9` or garbage opening sockets
/// nobody asked for.
#[test]
fn the_connections_switch_accepts_one_to_five_and_nothing_else() {
    assert_eq!(active_from(None), 1);
    assert_eq!(active_from(Some("3")), 3);
    assert_eq!(active_from(Some(" 5 ")), 5);
    assert_eq!(active_from(Some("0")), 1);
    assert_eq!(active_from(Some("9")), 1);
    assert_eq!(active_from(Some("many")), 1);
    assert_eq!(ConnectionLimits::CLIENT.with_active(9).active, 5);
    assert_eq!(ConnectionLimits::CLIENT.with_active(0).active, 1);
}

/// GWToolbox's Download Speed: the Options row is on until the host says
/// otherwise; `EDEN_FILE_MAX_WINDOW` `0` / `1` overrides it, anything else
/// follows it. On, each connection announces the 32 KiB window and the file
/// still arrives; off (the client's limits), no window message goes out.
#[test]
fn the_max_window_switch_is_on_by_default_and_announces_32_kib_when_on() {
    assert_eq!(ConnectionLimits::CLIENT.max_window, Some(false));
    assert_eq!(max_window_from(None), None);
    assert_eq!(max_window_from(Some("yes")), None);
    assert_eq!(max_window_from(Some(" 0 ")), Some(false));
    assert_eq!(max_window_from(Some(" 1 ")), Some(true));
    assert!(max_window_now(None), "the row is on by default");
    // No other test reads the row (they all fix the window).
    set_max_window(false);
    assert!(!max_window_now(None), "the row turned off");
    assert!(max_window_now(Some(true)), "the override wins");
    set_max_window(true);
    assert!(!max_window_now(Some(false)), "the override wins");

    let off = FakeService::serving(Answer::Good);
    fetch(&source(&off), 8).expect("served");
    assert_eq!(lock(&off.log).windows, Vec::<u32>::new());

    let on = FakeService::serving(Answer::Good);
    let held = ConnectionLimits {
        max_window: Some(true),
        ..limits(1)
    };
    let src = source_with(&on, &["file1.invalid", "file2.invalid"], held);
    let asset = fetch(&src, 8).expect("served");
    assert_eq!(&*asset.bytes, decoded_plain().as_slice());
    assert_eq!(lock(&on.log).windows, vec![0x8000]);
}

/// Fails on the hosts left in numeric order, so every Eden client starts on
/// `File1`.
#[test]
fn the_hosts_are_shuffled_and_none_is_lost() {
    let hosts = invalid_hosts(12);
    let a = shuffle_hosts(hosts.clone(), 1);
    let b = shuffle_hosts(hosts.clone(), 2);
    assert_ne!(a, hosts, "seed 1 leaves the order unchanged");
    assert_ne!(a, b, "two seeds, one order");
    let mut sorted = a.clone();
    sorted.sort();
    let mut expected = hosts;
    expected.sort();
    assert_eq!(sorted, expected, "a shuffle is a permutation");
    assert_eq!(shuffle_hosts(a.clone(), 7), shuffle_hosts(a, 7), "seeded");
}

/// Fails on the race without the in-flight cap: twelve hosts, twelve
/// simultaneous connects. And no selection: every racer kept.
#[test]
fn the_client_races_at_most_five_connects_and_keeps_one() {
    let service = FakeService::holding(None);
    let hosts = invalid_hosts(12);
    let refs: Vec<&str> = hosts.iter().map(String::as_str).collect();
    let src = source_with(&service, &refs, limits(1));

    let super::Pending::Waiting(completion) = src.enqueue(AssetId::from_raw(0x41)) else {
        panic!("refused");
    };
    eventually("the race launches", || {
        service.connecting_now() == MAX_CONNECTS_IN_FLIGHT
    });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        service.connecting_now(),
        MAX_CONNECTS_IN_FLIGHT,
        "the race fills the client's in-flight cap, and no more"
    );
    service.release();

    let asset = block_on(completion).expect("answered").expect("served");
    assert_eq!(&*asset.bytes, decoded_plain().as_slice());
    eventually("the losers of the race are closed", || {
        service.open_connections() == 1
    });
    assert_eq!(src.throughput().active_connections, 1);
    assert_eq!(service.max_connecting(), MAX_CONNECTS_IN_FLIGHT);
}

/// Fails on: More than the asked-for connections kept, or more than five
/// connects in flight.
#[test]
fn n_connections_open_up_to_the_limit_and_no_more() {
    let service = FakeService::holding(None);
    let hosts = invalid_hosts(12);
    let refs: Vec<&str> = hosts.iter().map(String::as_str).collect();
    // Nine asked for, clamped to the client's five.
    let src = source_with(&service, &refs, limits(9));

    let super::Pending::Waiting(completion) = src.enqueue(AssetId::from_raw(0x42)) else {
        panic!("refused");
    };
    eventually("five connects in flight", || service.connecting_now() == 5);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(service.connecting_now(), 5, "a sixth connect was launched");
    service.release();

    block_on(completion).expect("answered").expect("served");
    eventually("five connections are selected", || {
        src.throughput().active_connections == 5
    });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(service.open_connections(), 5);
    assert_eq!(service.max_connecting(), MAX_CONNECTS_IN_FLIGHT);
    assert_eq!(src.throughput().active_connections, 5);
}

/// Fails on no per-group cap: one host, five connects to it at once.
#[test]
fn at_most_two_connects_are_in_flight_per_group() {
    let service = FakeService::holding(Some(Duration::from_millis(400)));
    let src = source_with(&service, &["only.invalid"], limits(5));

    let pending: Vec<_> = (0x400..0x40a_u64)
        .map(|raw| src.enqueue(AssetId::from_raw(raw)))
        .collect();
    eventually("two connects in flight", || service.connecting_now() == 2);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        service.connecting_now(),
        MAX_CONNECTS_PER_GROUP,
        "a third connect to the one group"
    );
    service.release();

    eventually("five connections to the one host", || {
        src.throughput().active_connections == 5
    });
    assert_eq!(service.max_per_host(), MAX_CONNECTS_PER_GROUP);
    assert_eq!(service.open_connections(), 5);
    drop(src);
    drop(pending);
}

/// Fails on every id handed to the first connection to announce, so N
/// connections still move one file at a time.
#[test]
fn requests_spread_so_n_transfers_run_at_once() {
    for active in [1usize, 3] {
        let service = FakeService::slow(
            Answer::Good,
            Duration::ZERO,
            Some(Duration::from_millis(80)),
        );
        let hosts = invalid_hosts(5);
        let refs: Vec<&str> = hosts.iter().map(String::as_str).collect();
        let src = Arc::new(source_with(&service, &refs, limits(active)));
        let ids: Vec<u64> = (0x100..0x106).collect();
        let results = fetch_all(&src, &ids);
        assert!(results.iter().all(Result::is_ok), "{results:?}");
        assert_eq!(service.max_busy(), active, "with {active} connection(s)");
    }
}

/// Fails on a dead connection's id left assigned to it, so its caller waits
/// forever; or re-requested only on a new connection.
#[test]
fn a_killed_connections_file_completes_on_another() {
    let service = FakeService::serving(Answer::Good);
    service.script(9, &[Answer::DropMidTransfer]);
    let src = Arc::new(source_with(
        &service,
        &["file1.invalid", "file2.invalid"],
        limits(2),
    ));
    src.server_ids(PATIENCE).expect("announced");
    eventually("both connections are selected", || {
        src.throughput().active_connections == 2
    });

    let results = fetch_all(&src, &[9]);
    assert!(results.iter().all(Result::is_ok), "{results:?}");
    let carried = service.carried_on(9);
    assert_eq!(carried.len(), 2, "asked twice: {carried:?}");
    assert_ne!(
        carried[0], carried[1],
        "the retry went to another connection"
    );
    assert!(
        carried[1] <= 2,
        "the retry rode a connection that was already open ({carried:?})"
    );
}

/// Fails on the integrity bound counted per connection, so N connections give N
/// times the attempts.
#[test]
fn integrity_failures_retry_a_bounded_number_of_times_across_connections() {
    let service = FakeService::serving(Answer::Undecodable);
    let hosts = invalid_hosts(5);
    let refs: Vec<&str> = hosts.iter().map(String::as_str).collect();
    let src = Arc::new(source_with(&service, &refs, limits(3)));

    let results = fetch_all(&src, &[7]);
    match &results[..] {
        [Err(StoreError::Integrity { origin, .. })] => assert_eq!(*origin, "arenanet"),
        other => panic!("expected one Integrity failure, got {other:?}"),
    }
    assert_eq!(service.requests_for(7), MAX_INTEGRITY_ATTEMPTS);
    let carried = service.carried_on(7);
    assert!(
        carried.windows(2).all(|w| w[0] != w[1]),
        "each attempt on another connection: {carried:?}"
    );
}

/// Fails on: Shutdown leaving callers to a dropped reply (`PoolLost`) or a
/// connection open.
#[test]
fn dropping_the_source_cancels_every_transfer_and_closes_every_connection() {
    let service = FakeService::slow(Answer::Good, Duration::ZERO, Some(Duration::from_secs(5)));
    let hosts = invalid_hosts(5);
    let refs: Vec<&str> = hosts.iter().map(String::as_str).collect();
    let src = source_with(&service, &refs, limits(3));
    src.server_ids(PATIENCE).expect("announced");
    eventually("three connections are selected", || {
        src.throughput().active_connections == 3
    });

    let pending: Vec<_> = (0x200..0x206u64)
        .map(|raw| src.enqueue(AssetId::from_raw(raw)))
        .collect();
    eventually("transfers are in progress", || service.max_busy() == 3);
    let started = Instant::now();
    drop(src);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the drop waited on a transfer"
    );

    let mut unavailable = 0u32;
    for p in pending {
        let super::Pending::Waiting(completion) = p else {
            panic!("refused before the drop");
        };
        match block_on(completion).expect("answered, not dropped") {
            Err(StoreError::Unavailable { .. }) => unavailable = unavailable.saturating_add(1),
            Err(StoreError::Network {
                error: NetworkError::ConnectionLost { .. },
                ..
            }) => {}
            other => panic!("a cancelled fetch answered {other:?}"),
        }
    }
    assert_eq!(unavailable, 1, "the oldest waiter carries the cause");
    assert_eq!(service.open_connections(), 0, "a connection was left open");
}

/// Fails on a connect still on its thread at shutdown opening a socket nobody
/// closes.
#[test]
fn a_connect_that_lands_during_shutdown_is_closed() {
    let service = FakeService::holding(None);
    let hosts = invalid_hosts(12);
    let refs: Vec<&str> = hosts.iter().map(String::as_str).collect();
    let src = source_with(&service, &refs, limits(1));
    let pending = src.enqueue(AssetId::from_raw(0x61));
    eventually("the race is in flight", || {
        service.connecting_now() == MAX_CONNECTS_IN_FLIGHT
    });

    let releaser = {
        let service = Arc::clone(&service);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            service.release();
        })
    };
    drop(src);
    releaser.join().expect("released");
    drop(pending);
    assert_eq!(service.open_connections(), 0, "a racer was left open");
}

/// The throughput line names what a developer times: files, bytes, elapsed,
/// the rate and the stage split.
#[test]
fn the_throughput_line_reports_files_bytes_rate_and_stages() {
    let service = FakeService::serving(Answer::Good);
    let src = Arc::new(source(&service));
    let results = fetch_all(&src, &[0x51, 0x52, 0x53]);
    assert!(results.iter().all(Result::is_ok));
    let t = src.throughput();
    assert_eq!(t.files, 3);
    assert_eq!(t.plain_bytes, u64::from(DECODED_LEN).saturating_mul(3));
    assert_eq!(
        t.wire_bytes,
        u64::try_from(DECODABLE.len())
            .expect("small")
            .saturating_mul(3)
    );
    assert!(t.connections_opened >= 1);
    let line = t.to_string();
    for part in [
        "3 files",
        "MB wire",
        "MB/s",
        "network",
        "connecting",
        "decode",
        "consumer",
        "commit",
        "on the commit thread",
    ] {
        assert!(line.contains(part), "{part:?} missing from {line:?}");
    }
}

/// Fails on the split's commit not reading the shared clock.
#[test]
fn the_split_reads_commit_from_the_shared_clock() {
    let service = FakeService::serving(Answer::Good);
    let src = source(&service);
    let spent = Duration::from_millis(40);
    src.commit_clock().add(spent);
    assert_eq!(src.throughput().commit, spent);
}

/// **Entering the runtime in the composition root is not enough.**
///
/// `Runtime::enter` sets a thread-local. This driver runs on its own
/// thread, so a transport built with the plain [`TcpTransport::new`] finds
/// no reactor there and `TcpStream::connect` panics inside the connect
/// attempt — even though the calling thread is squarely inside a runtime.
///
/// What this asserts is the **containment**, which is the part that is a
/// design decision rather than a fact about tokio: the panic is confined
/// to the connect thread and surfaces as a `StoreError`, because
/// `ConnectReply`'s `Drop` answers whatever happens. Before that guard
/// existed this case hung forever with no error and no timeout, which on
/// an hour-long unattended run is the worst possible shape.
///
/// [`TcpTransport::new`]: eden_network::transport::tcp::TcpTransport::new
#[test]
fn an_entered_runtime_does_not_reach_the_driver_thread() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("a runtime in the composition root");
    let entered = runtime.enter();
    assert!(
        tokio::runtime::Handle::try_current().is_ok(),
        "this thread is inside the runtime, which is the whole point"
    );

    // Deliberately the *unbound* constructor: no remembered handle.
    let transport = eden_network::transport::tcp::TcpTransport::new();
    let src = NetworkSource::with_hosts(
        Arc::new(transport),
        vec!["127.0.0.1".to_owned()],
        // Nothing listens here, but the connect never gets far enough to
        // find that out: it panics reaching for a reactor first.
        1,
    );
    let error = fetch(&src, 1).expect_err("no reactor on the driver's thread");
    assert!(
        matches!(error, StoreError::Network { .. }),
        "a hang would be worse than any error; got {error:?}"
    );

    drop(src);
    drop(entered);
    drop(runtime);
}

/// The same path over a **real socket**, with a real `TcpTransport`
/// owning a real runtime.
///
/// Loopback only: this test starts its own listener and reaches nothing
/// else. It exists because the fake transport above cannot exercise the
/// three pieces most likely to be wrong in production and impossible to
/// see in a double: that a transport bound to the **composition root's**
/// runtime can be driven from the driver's own thread, where the entered
/// context does not reach; that its future survives being polled by
/// `eden-store`'s `park`/`unpark` executor, which has no reactor; and that
/// a payload arriving in arbitrarily segmented socket reads reassembles.
///
/// The first is not hypothetical. `Runtime::enter` is thread-local, so an
/// `eden-cli` that merely enters the runtime leaves this driver's thread
/// without one — the reason `TcpTransport` remembers a `Handle`.
#[test]
fn the_whole_path_works_over_a_real_socket() {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback listener");
    let port = listener.local_addr().expect("local addr").port();

    let service = std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().expect("the driver connects");
        let mut seen: Vec<u8> = Vec::new();
        let mut buf = [0u8; 4096];
        let mut handshaken = false;
        loop {
            let read = sock.read(&mut buf).unwrap_or(0);
            if read == 0 {
                return;
            }
            seen.extend_from_slice(buf.get(..read).unwrap_or_default());
            if !handshaken && seen.len() >= CONNECT_PAYLOAD.len() {
                handshaken = true;
                seen.drain(..CONNECT_PAYLOAD.len());
                sock.write_all(&build_file_ids()).expect("handshake reply");
            }
            // Scan for a file request and answer the first id in it.
            let mut at = 0usize;
            let mut answered = None;
            while seen.len().saturating_sub(at) >= 4 {
                let length = usize::from(le_u16(seen.get(at..).unwrap_or_default(), 2)).max(4);
                let Some(message) = seen.get(at..at.saturating_add(length)) else {
                    break;
                };
                if message.get(1) == Some(&3) {
                    answered = Some(le_u32(message, 4));
                }
                at = at.saturating_add(length);
            }
            seen.drain(..at.min(seen.len()));
            let Some(file_id) = answered else {
                continue;
            };
            let compressed = u32::try_from(DECODABLE.len()).expect("the fixture fits");
            sock.write_all(&file_info(
                file_id,
                DECODED_LEN,
                compressed,
                expected_crc(file_id),
            ))
            .expect("file info");
            // Deliberately split, and split *inside* the payload: a real
            // socket segments where it likes and the reassembler is what
            // makes that invisible.
            let data = frame(KIND_DATA, DECODABLE);
            let (head, tail) = data.split_at(9);
            sock.write_all(head).expect("first segment");
            sock.flush().expect("flush");
            std::thread::sleep(std::time::Duration::from_millis(20));
            sock.write_all(tail).expect("second segment");
            sock.flush().expect("flush");
        }
    });

    // Exactly `eden-cli`'s shape: the composition root builds the runtime,
    // enters it, and makes a **synchronous** call inside. `enter`, not
    // `block_on` -- this thread then blocks in `eden-store`'s park/unpark
    // executor, which a runtime worker must never do.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime in the composition root");
    let entered = runtime.enter();

    let transport = eden_network::transport::tcp::TcpTransport::on_current_runtime()
        .expect("a handle, because we are inside the runtime");
    let src = NetworkSource::with_hosts(Arc::new(transport), vec!["127.0.0.1".to_owned()], port);
    let asset = fetch(&src, 0x5f0af).expect("the loopback service serves it");
    assert_eq!(&*asset.bytes, decoded_plain().as_slice());
    assert_eq!(asset.verification, Verification::SelfAttested);

    // The shutdown ordering the runtime placement exists for: the work
    // finishes, and only then does the runtime go.
    drop(src);
    drop(service.join());
    drop(entered);
    drop(runtime);
}

/// The client's ping message number.
const KIND_PING: u8 = 8;

/// A driver with no thread, holding one announced link opened at `opened`,
/// so its clocks can be ticked by hand.
fn ticked_driver(opened: Instant) -> super::Driver {
    let (tx, _rx) = std::sync::mpsc::sync_channel(super::EVENT_QUEUE_DEPTH);
    let mut driver = super::Driver::new(
        FakeService::serving(Answer::Good),
        tx,
        Arc::default(),
        vec!["files.invalid".to_owned()],
        6112,
        ConnectionLimits::CLIENT,
        super::Deltas::default(),
    );
    let mut session = eden_network::file::FileSession::new();
    session.on_connected();
    session
        .on_data(&build_file_ids())
        .expect("the announcement parses");
    while session.next_action().is_some() {}
    driver.links.insert(
        1,
        super::Link {
            host: 0,
            conn: Some(ConnectionId::new(1)),
            phase: super::Phase::Active,
            session,
            assigned: Vec::new(),
            last_event: opened,
            pinged: None,
        },
    );
    driver
}

/// Every message the link's session queued since the last call, by message
/// number.
fn sent_kinds(driver: &mut super::Driver) -> Vec<u8> {
    let link = driver.links.get_mut(&1).expect("the link is still open");
    std::iter::from_fn(|| link.session.next_action())
        .filter_map(|action| match action {
            eden_network::file::Action::Send(bytes) => bytes.get(1).copied(),
            _ => None,
        })
        .collect()
}

#[test]
fn an_idle_link_is_pinged_at_the_keepalive_period_and_not_before() {
    let t0 = Instant::now();
    let mut driver = ticked_driver(t0);
    let just_before = super::KEEPALIVE.saturating_sub(Duration::from_millis(1));
    driver.on_tick(t0 + just_before);
    assert_eq!(sent_kinds(&mut driver), Vec::<u8>::new(), "pinged early");
    driver.on_tick(t0 + super::KEEPALIVE);
    assert_eq!(sent_kinds(&mut driver), vec![KIND_PING]);
    assert_eq!(super::KEEPALIVE, Duration::from_secs(300));
    // The service answers at once; the next ping is another full period on.
    if let Some(link) = driver.links.get_mut(&1) {
        link.last_event = t0 + super::KEEPALIVE;
    }
    driver.on_tick(t0 + super::KEEPALIVE + just_before);
    assert_eq!(sent_kinds(&mut driver), Vec::<u8>::new(), "pinged twice");
    driver.on_tick(t0 + super::KEEPALIVE * 2);
    assert_eq!(sent_kinds(&mut driver), vec![KIND_PING]);
}

#[test]
fn an_idle_link_the_service_stops_answering_ends_at_the_idle_deadline() {
    let t0 = Instant::now();
    let mut driver = ticked_driver(t0);
    driver.on_tick(t0 + super::KEEPALIVE);
    assert_eq!(sent_kinds(&mut driver), vec![KIND_PING]);
    // No answer to the ping: the ping itself is not something heard.
    let deadline = Duration::from_secs(360);
    driver.on_tick(t0 + deadline.saturating_sub(Duration::from_millis(1)));
    assert!(
        driver.links.contains_key(&1),
        "ended before the idle deadline"
    );
    driver.on_tick(t0 + deadline);
    assert!(
        driver.links.is_empty(),
        "a link silent past the idle deadline stays open"
    );
}

#[test]
fn an_answered_ping_keeps_an_idle_link_open() {
    let t0 = Instant::now();
    let mut driver = ticked_driver(t0);
    let mut now = t0;
    for _ in 0..4 {
        now += super::KEEPALIVE;
        driver.on_tick(now);
        assert_eq!(sent_kinds(&mut driver), vec![KIND_PING]);
        // The service answers the ping.
        if let Some(link) = driver.links.get_mut(&1) {
            link.last_event = now;
        }
    }
    assert!(driver.links.contains_key(&1));
}

#[test]
fn work_given_to_a_long_idle_link_starts_its_silence_clock() {
    // Last heard long ago, on the real clock: `dispatch` stamps the real time.
    let long_ago = Instant::now()
        .checked_sub(Duration::from_secs(200))
        .expect("the machine has been up for minutes");
    let mut driver = ticked_driver(long_ago);
    driver.waiting.insert(0x5f0af, Vec::new());
    driver.queue.push_back(0x5f0af);
    driver.dispatch();
    assert_eq!(driver.links.get(&1).map(|l| l.assigned.len()), Some(1));
    driver.on_tick(Instant::now());
    assert!(
        driver.links.contains_key(&1),
        "a link that just took work was ended for the silence before it"
    );
}

#[test]
fn a_busy_link_is_never_pinged() {
    let t0 = Instant::now();
    let mut driver = ticked_driver(t0);
    if let Some(link) = driver.links.get_mut(&1) {
        link.assigned.push(0x5f0af);
    }
    // Data keeps arriving inside the silence deadline, past two keepalive
    // periods.
    let step = super::SILENCE.saturating_sub(Duration::from_secs(1));
    let mut now = t0;
    while now <= t0 + super::KEEPALIVE * 2 {
        now += step;
        driver.on_tick(now);
        assert_eq!(
            sent_kinds(&mut driver),
            Vec::<u8>::new(),
            "pinged while busy"
        );
        if let Some(link) = driver.links.get_mut(&1) {
            link.last_event = now;
        }
    }
}
