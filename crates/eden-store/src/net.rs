//! The game's file service behind [`AssetSource`].
//!
//! This is the source that makes an Eden container buildable from nothing.
//! It carries no credential, because the service asks for none: the 21-byte
//! handshake has no token field.
//!
//! # What this module is, and what it deliberately is not
//!
//! [`FileSession`] is sans-IO: bytes in, [`Action`]s out, no socket and no
//! clock. [`FileTransport`] moves bytes and knows nothing above them.
//! **Neither of them is a driver**, and a driver is what [`AssetSource`]
//! needs — something that owns the connections, decides which of the twelve
//! hosts to use, keeps the clock the session refuses to keep, and turns a
//! stream of protocol events back into one answer per request.
//!
//! That driver is here rather than in `eden-network` because it makes
//! *policy* decisions — retry budgets, host rotation, what an unserved id
//! means — and policy belongs above the transport seam.
//!
//! # Connections: the client's race, and one named Eden divergence
//!
//! The client connects to the shuffled hosts with at most
//! [`MAX_CONNECTS_IN_FLIGHT`] attempts in flight, at most
//! [`MAX_CONNECTS_PER_GROUP`] per group, and a per-server retry floor
//! (`SERVER_RETRY_FLOOR`). The first server to announce its build ids is
//! selected: on its build-id announcement the client **disconnects every other
//! file connection**, and file requests are sent only on the one active
//! server. So the client downloads over **one** connection
//! ([`CLIENT_ACTIVE_SERVERS`]). Eden does the same by default.
//!
//! **The divergence:** [`ConnectionLimits::active`] above one keeps that many
//! announced connections and spreads the waiting ids over them, each
//! connection still with its own [`FileSession`] and the service serialising
//! transfers on each. It is a dev switch ([`CONNECTIONS_ENV`]) for a developer
//! to time against the client-exact default; it is not what retail does.
//!
//! # Nothing here parses a byte
//!
//! Every wire byte goes to [`FileSession::on_data`] untouched, so the parser
//! questions are answered by the layer that owns them
//! (`file/session.rs`, "The parser questions"). Restated for the properties
//! **this** module is responsible for:
//!
//! - **Minimum valid response.** One byte; the session buffers every prefix
//!   of a header until four have arrived. The minimum that produces an
//!   [`Asset`] is a file-info message followed by enough data messages to
//!   reach the declared compressed size.
//! - **Maximum allocation a hostile or corrupt response can induce.** Bounded
//!   in three places, none of them sized from an unchecked wire field: each
//!   session's fixed `0x8004`-byte reassembly arena, allocated once; one
//!   staging buffer and one decode buffer per session, each at most
//!   `MAX_DECLARED_BYTES` (63 MiB), reserved only after `wire` has
//!   range-checked the declared size; and this module's event queue, a
//!   [`sync_channel`] of
//!   [`EVENT_QUEUE_DEPTH`] messages each holding at most one 64 KiB socket
//!   read. A full queue **blocks the transport's reader**, which stops
//!   reading the socket, which is TCP backpressure — so a server that blasts
//!   bytes faster than they are consumed is throttled rather than buffered.
//!   Peak is therefore ~128 MiB of payload per open connection (at most
//!   [`MAX_ACTIVE_CONNECTIONS`] once selected) plus ~4 MiB of queue, per
//!   source, regardless of what the peers send.
//! - **Truncation.** A message split anywhere, including inside its 4-byte
//!   header, is reassembled. A transfer truncated by a close is discarded
//!   with the connection and the id is re-requested on another one.
//! - **CRC mismatch.** The session emits [`Action::TransferFailed`] carrying
//!   [`IntegrityError`] and **stays usable** — it is not a protocol
//!   violation. This driver re-requests, preferring a different file server,
//!   up to [`MAX_INTEGRITY_ATTEMPTS`] times, then
//!   answers [`StoreError::Integrity`] with `EDEN-2101` / `EDEN-2102`
//!   intact. **The check itself is not reimplemented here**: doing it twice
//!   in two places is how the two copies drift.
//! - **Mid-transfer disconnect.** The connection's ids go back on the
//!   driver's queue and are re-requested on whichever connection is open
//!   next. After [`MAX_STALLS`] consecutive dead connections with no
//!   completed transfer in between, lasting [`STALL_WINDOW`] from the first,
//!   every waiting request is answered
//!   `NetworkError::ConnectionLost` rather than retried forever.
//!
//! # A successful fetch is not an authenticated one
//!
//! The only integrity check the protocol offers is a CRC32 **the same peer**
//! supplied alongside the bytes. It detects corruption in transit and proves
//! nothing about authenticity; a hostile or MITM-ed server supplies both
//! halves and passes trivially. Every [`Asset`] from here is therefore
//! [`Verification::SelfAttested`], and its payload is still untrusted input.
//!
//! # An id the service will not serve
//!
//! Retail answers an unknown id by closing the connection, and so does the
//! service: the session reports `ProtocolError::FileNotFound` and moves to
//! `State::Failed`, which is **not reusable**. This driver translates that
//! one case into [`StoreError::NotFound`] for the id that was pending — it is
//! an absent asset, not a broken Eden — drops that connection, and
//! re-requests everything else it carried. Without that, one bad id would end
//! a multi-hour run.
//!
//! **Only when the session could name the id.** The type-4 message carries no
//! payload, so `ProtocolError::FileNotFound` names an id only when exactly one
//! request was outstanding on that connection; with several outstanding it
//! carries `None`, and nothing is answered `NotFound`. Every id that connection
//! carried is then asked again alone, one per idle connection, so the refusal
//! names its id and the others arrive; without that, one unserved id among a
//! background download's requests would drop every connection until the stall
//! bound failed them all. A refusal that still names nothing is counted as a
//! stall, which is what bounds it. See the `FileNotFound` arm of
//! [`FileSession`] for why no id can be inferred there.
//!
//! # Readers first
//!
//! A request marked `FetchRequest::urgent` (a reader is waiting on it) is
//! queued ahead of the waiting ids, so after a reconnect it goes out first.
//! Ids already on a connection keep their place: the service serialises
//! transfers per connection.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use eden_core::AssetId;
use eden_network::error::SERVER_RETRY_FLOOR;
use eden_network::file::{
    Action, CompletedTransfer, FILE_SERVER_PORT, FileSession, MAX_INTEGRITY_ATTEMPTS,
    file_server_hosts,
};
use eden_network::transport::{
    ConnectionId, FileTransport, NetAddress, SocketNotify, SocketNotifySink,
};
use eden_network::{IntegrityError, NetworkError, ProtocolError};

use crate::asset::{Asset, Completion, FetchRequest, Presence, Provenance, Verification};
use crate::error::StoreError;
use crate::pool::{Sender, block_on, oneshot};
use crate::source::{AssetSource, BoxFuture, ready};
use crate::write_through::CommitClock;

/// The name this source reports in errors and log lines.
const NAME: &str = "arenanet";

/// Messages the driver may hold at once.
///
/// The bound is the allocation bound: sixty-four messages of at most one
/// 64 KiB socket read is ~4 MiB, and a full queue blocks the transport's
/// reader rather than growing. See the module docs.
pub const EVENT_QUEUE_DEPTH: usize = 64;

/// How often the driver checks its own clocks.
const TICK: Duration = Duration::from_millis(250);

/// Give up on a connection that has said nothing for this long while work is
/// outstanding. Retail's own silence deadline mid-download is 30 s.
const SILENCE: Duration = Duration::from_secs(30);

/// Keepalive period on an idle connection. Retail's timer is 300000 ms.
const KEEPALIVE: Duration = Duration::from_mins(5);

/// Give up on an idle connection that has said nothing for this long, a
/// keepalive answer included. Retail's idle deadline is 360000 ms; the link
/// then ends as a dead one, and its host waits out the retry floor.
const IDLE_SILENCE: Duration = Duration::from_mins(6);

/// How long a dropping source waits for connect attempts still on their
/// threads, to close any that open. Eden's number: bounds `drop`.
const SHUTDOWN_CONNECT_GRACE: Duration = Duration::from_secs(1);

/// How often the driver logs its throughput line (target `eden_store::net`,
/// level `info`). Eden's number: a line every half minute on an hour-long
/// run.
const THROUGHPUT_INTERVAL: Duration = Duration::from_secs(30);

/// Consecutive dead connections with no completed transfer before the driver
/// stops trying and fails what is waiting.
///
/// Distinct from [`MAX_INTEGRITY_ATTEMPTS`], which counts *delivered but
/// unusable* payloads. This counts connections that delivered nothing.
pub const MAX_STALLS: u32 = 3;

/// How long the stalls must last, from the first, before [`MAX_STALLS`]
/// gives up. Eden's number: the client never gives up on the file servers (it
/// reconnects, paced only by [`CONNECT_GUARD`] and the retry floor). Eden stops sooner: a minute of
/// dead connections, at most one attempt per [`CONNECT_GUARD`], fails what
/// is waiting, and a re-run resumes.
pub const STALL_WINDOW: Duration = Duration::from_mins(1);

/// Connect attempts in flight at once: the client has at most five.
pub const MAX_CONNECTS_IN_FLIGHT: usize = 5;

/// Connect attempts in flight against one group.
///
/// At most 2 per group; a failed connect no longer counts. **What makes a group is not known**; it may
/// be a data centre. Eden's transport resolves a host name itself, so Eden counts per host name.
pub const MAX_CONNECTS_PER_GROUP: usize = 2;

/// The client's spacing between connect attempts in one group.
///
/// The client leaves 5000 ms after a connect starts, fails or closes before
/// it tries another server of the same group, and starts one connect per group
/// at a time. The client's group is a data centre; which data centre each `File` host is in
/// is not known, so Eden applies the guard across every host: never more
/// attempts than the client makes.
pub const CONNECT_GUARD: Duration = Duration::from_millis(5_000);

/// Servers the client transfers from at once.
///
/// On selecting the active server the client disconnects every other file
/// connection, and sends file requests on the active server only.
pub const CLIENT_ACTIVE_SERVERS: usize = 1;

/// The most connections the Eden divergence may keep: the client's own
/// connect cap, so Eden never holds more sockets than the client opens.
pub const MAX_ACTIVE_CONNECTIONS: usize = MAX_CONNECTS_IN_FLIGHT;

/// The dev switch for the divergence: `1..=5` active connections. Unset or
/// invalid is the client's one.
pub const CONNECTIONS_ENV: &str = "EDEN_FILE_CONNECTIONS";

/// The override for GWToolbox's Download Speed: `1` holds every connection's
/// transfer window at its largest, 32 KiB (`FileSession::with_max_window`),
/// `0` keeps the client's adapting window. Unset or anything else follows
/// the Options row ([`set_max_window`]).
pub const MAX_WINDOW_ENV: &str = "EDEN_FILE_MAX_WINDOW";

/// The Options row's Download Speed (`EdenDownloadSpeed`), on until the
/// host says otherwise.
static MAX_WINDOW_ROW: AtomicBool = AtomicBool::new(true);

/// Sets GWToolbox's Download Speed for every file connection opened from
/// here on (one already open keeps its window). [`MAX_WINDOW_ENV`], when
/// set, wins over it.
pub fn set_max_window(on: bool) {
    MAX_WINDOW_ROW.store(on, Ordering::Relaxed);
}

/// What the driver may open, and how many it keeps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ConnectionLimits {
    /// Announced connections kept for transfers. [`CLIENT_ACTIVE_SERVERS`]
    /// is the client; more is the named divergence.
    pub active: usize,
    /// [`MAX_CONNECTS_IN_FLIGHT`].
    pub connects_in_flight: usize,
    /// [`MAX_CONNECTS_PER_GROUP`].
    pub per_group: usize,
    /// No new attempt on a host inside this interval after it failed or
    /// died. `SERVER_RETRY_FLOOR` (9999 ms).
    pub server_retry: Duration,
    /// [`STALL_WINDOW`].
    pub stall_window: Duration,
    /// [`CONNECT_GUARD`].
    pub connect_guard: Duration,
    /// Each session's window held at 32 KiB (`Some(true)`) or the client's
    /// (`Some(false)`); `None` follows [`set_max_window`] at each connect.
    pub max_window: Option<bool>,
}

impl ConnectionLimits {
    /// The client's limits, one active server.
    pub const CLIENT: Self = Self {
        active: CLIENT_ACTIVE_SERVERS,
        connects_in_flight: MAX_CONNECTS_IN_FLIGHT,
        per_group: MAX_CONNECTS_PER_GROUP,
        server_retry: SERVER_RETRY_FLOOR,
        stall_window: STALL_WINDOW,
        connect_guard: CONNECT_GUARD,
        max_window: Some(false),
    };

    /// The same limits with `active` connections, clamped to
    /// `1..=MAX_ACTIVE_CONNECTIONS`.
    #[must_use]
    pub fn with_active(self, active: usize) -> Self {
        Self {
            active: active.clamp(1, MAX_ACTIVE_CONNECTIONS),
            ..self
        }
    }

    /// The client's limits with [`CONNECTIONS_ENV`] applied, the window
    /// from [`MAX_WINDOW_ENV`] or else the Options row.
    #[must_use]
    pub fn from_env() -> Self {
        let value = std::env::var(CONNECTIONS_ENV).ok();
        let max = std::env::var(MAX_WINDOW_ENV).ok();
        Self {
            max_window: max_window_from(max.as_deref()),
            ..Self::CLIENT.with_active(active_from(value.as_deref()))
        }
    }
}

/// A [`MAX_WINDOW_ENV`] value: `1` on, `0` off, else `None` (the row).
fn max_window_from(value: Option<&str>) -> Option<bool> {
    match value.map(str::trim) {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

/// Whether a connection opened now holds the 32 KiB window: `fixed`, else
/// the Options row.
fn max_window_now(fixed: Option<bool>) -> bool {
    fixed.unwrap_or_else(|| MAX_WINDOW_ROW.load(Ordering::Relaxed))
}

/// The active-connection count a [`CONNECTIONS_ENV`] value asks for.
///
/// Out of range or unparsable is the client's one, with a warning: a typo
/// must not silently open five sockets.
fn active_from(value: Option<&str>) -> usize {
    let Some(raw) = value else {
        return CLIENT_ACTIVE_SERVERS;
    };
    match raw.trim().parse::<usize>() {
        Ok(n) if (1..=MAX_ACTIVE_CONNECTIONS).contains(&n) => n,
        _ => {
            tracing::warn!(
                source = NAME,
                value = raw,
                "{CONNECTIONS_ENV} must be 1..={MAX_ACTIVE_CONNECTIONS}; using the client's 1"
            );
            CLIENT_ACTIVE_SERVERS
        }
    }
}

/// The host list in a seeded random order.
///
/// Retail tries the twelve names in a random order. Eden shuffles with
/// `SplitMix64` and Fisher–Yates, seeded from the clock: there is no order to
/// match, only the spreading.
#[must_use]
pub fn shuffle_hosts(mut hosts: Vec<String>, seed: u64) -> Vec<String> {
    let mut state = seed;
    let mut i = hosts.len();
    while i > 1 {
        let bound = u64::try_from(i).unwrap_or(u64::MAX);
        let pick = splitmix64(&mut state).checked_rem(bound).unwrap_or(0);
        let j = usize::try_from(pick).unwrap_or(0);
        i = i.saturating_sub(1);
        hosts.swap(i, j);
    }
    hosts
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ z.wrapping_shr(30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ z.wrapping_shr(27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ z.wrapping_shr(31)
}

/// The custom file servers (`eden.toml` `[servers] file`), set once by the
/// composition root before any source exists ([`set_custom_file_hosts`]).
static CUSTOM_FILE_HOSTS: std::sync::OnceLock<(Vec<String>, u16)> = std::sync::OnceLock::new();

/// Names the file servers every [`NetworkSource::new`] of this process
/// dials, in place of the retail hosts: `hosts` in order, all on `port`
/// (`None`: [`FILE_SERVER_PORT`]). The first call wins; `false` when one
/// was already made or `hosts` is empty (nothing is set: retail). The
/// caller has checked the hosts (`eden_client::servers`: only together
/// with a custom auth server).
pub fn set_custom_file_hosts(hosts: Vec<String>, port: Option<u16>) -> bool {
    let port = port.unwrap_or(FILE_SERVER_PORT);
    !hosts.is_empty() && CUSTOM_FILE_HOSTS.set((hosts, port)).is_ok()
}

/// The hosts and port a source dials: `custom` as given, else the twelve
/// retail hosts shuffled by `seed` on [`FILE_SERVER_PORT`].
fn hosts_for(custom: Option<&(Vec<String>, u16)>, seed: u64) -> (Vec<String>, u16) {
    custom.map_or_else(
        || (shuffle_hosts(file_server_hosts(), seed), FILE_SERVER_PORT),
        Clone::clone,
    )
}

/// A seed from the wall clock.
fn clock_seed() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() ^ u64::from(d.subsec_nanos()))
}

/// What the file service announces about itself, once per connection.
///
/// **`depend_table_id` is the dependency table** (`crate::depend`), not a "backup
/// exe".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ServerIds {
    /// The asset manifest's id. **Do not request it** — the service refuses it,
    /// which is expected behaviour rather than an error.
    pub manifest_id: u32,
    /// The executable the service considers current.
    pub latest_exe_id: u32,
    /// The dependency table: the file that says which files exist.
    pub depend_table_id: u32,
}

impl ServerIds {
    /// The announced executable as an asset to provision, or `None` when the
    /// announcement carried no exe id.
    ///
    /// **Why `-image` asks for it.** The dependency table never names the exe,
    /// so a survey built from the table alone leaves the one build-coupled file
    /// out of the container. The payload the chain stores is the decoded
    /// plaintext, which is the PE itself (kind `0x1006`).
    ///
    /// A pure mapping: it adds no network path. The only caller that turns it
    /// into a fetch is `-image`'s survey, over the chain [`crate::bootstrap()`]
    /// assembles.
    #[must_use]
    pub fn latest_exe(&self) -> Option<AssetId> {
        (self.latest_exe_id != 0).then(|| AssetId::from_raw(u64::from(self.latest_exe_id)))
    }
}

/// Where a run's time went, and what it moved, as the driver saw it.
///
/// The four times split the driver's wall clock since the first request and
/// do not overlap: **network** (a request outstanding on an announced
/// connection, less decode), **connecting** (a request outstanding and no
/// announced connection), **decode** (inside [`FileSession::on_data`], which
/// decompresses and checks the CRC), and **consumer** (nothing outstanding:
/// the caller had not asked for more).
///
/// **commit** is not part of that partition: it is the busy time of the
/// store's commit thread (`LocalContainerStore`), which shares this source's
/// [`CommitClock`] (zero when none does), and it runs
/// **alongside** the network rather than inside consumer. Commit close to
/// elapsed means the disk is the wall; consumer large means the caller (or
/// the commit queue's backpressure) held requests back.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Throughput {
    /// Transfers completed and handed to a caller.
    pub files: u64,
    /// Their bytes on the wire, before decompression.
    pub wire_bytes: u64,
    /// Their bytes after decompression.
    pub plain_bytes: u64,
    /// Since the first request.
    pub elapsed: Duration,
    /// See the type docs.
    pub network: Duration,
    /// See the type docs.
    pub connecting: Duration,
    /// See the type docs.
    pub decode: Duration,
    /// See the type docs.
    pub consumer: Duration,
    /// See the type docs.
    pub commit: Duration,
    /// Connections that reached the service.
    pub connections_opened: u64,
    /// Announced connections open now.
    pub active_connections: u64,
}

impl Throughput {
    /// Wire bytes per second over [`Self::elapsed`].
    #[must_use]
    pub fn wire_bytes_per_sec(&self) -> u64 {
        per_sec(self.wire_bytes, self.elapsed)
    }
}

/// `bytes / elapsed` in bytes per second, rounded to nearest.
fn per_sec(bytes: u64, elapsed: Duration) -> u64 {
    let ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
    bytes
        .saturating_mul(1000)
        .saturating_add(ms.checked_div(2).unwrap_or(0))
        .checked_div(ms)
        .unwrap_or(0)
}

/// `bytes` as megabytes (10^6) with two decimals.
fn megabytes(bytes: u64) -> String {
    let hundredths = bytes.checked_div(10_000).unwrap_or(0);
    format!(
        "{}.{:02}",
        hundredths.checked_div(100).unwrap_or(0),
        hundredths.checked_rem(100).unwrap_or(0)
    )
}

impl std::fmt::Display for Throughput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} files · {} MB wire · {} MB plain · {:.1} s · {} MB/s wire, {} MB/s plain · \
             network {:.1} s, connecting {:.1} s, decode {:.1} s, consumer {:.1} s · \
             commit {:.1} s on the commit thread · {} connections open, {} opened",
            self.files,
            megabytes(self.wire_bytes),
            megabytes(self.plain_bytes),
            self.elapsed.as_secs_f64(),
            megabytes(self.wire_bytes_per_sec()),
            megabytes(per_sec(self.plain_bytes, self.elapsed)),
            self.network.as_secs_f64(),
            self.connecting.as_secs_f64(),
            self.decode.as_secs_f64(),
            self.consumer.as_secs_f64(),
            self.commit.as_secs_f64(),
            self.active_connections,
            self.connections_opened,
        )
    }
}

/// State the driver publishes and the source reads.
#[derive(Debug, Default)]
struct Shared {
    ids: Mutex<Option<ServerIds>>,
    announced: Condvar,
    /// Wire bytes of completed transfers, before decompression.
    ///
    /// Completed only: a transfer cut off mid-payload is re-requested, and
    /// counting its discarded bytes would make the "how well does the wire
    /// compress" question unanswerable by inflating the numerator.
    wire_bytes: AtomicU64,
    plain_bytes: AtomicU64,
    files: AtomicU64,
    network_ns: AtomicU64,
    connecting_ns: AtomicU64,
    decode_ns: AtomicU64,
    consumer_ns: AtomicU64,
    /// Shared with the write-through that commits this source's files.
    commit: CommitClock,
    opened: AtomicU64,
    active: AtomicU64,
    started: Mutex<Option<Instant>>,
}

impl Shared {
    fn snapshot(&self) -> Throughput {
        let ns = |a: &AtomicU64| Duration::from_nanos(a.load(Ordering::Relaxed));
        Throughput {
            files: self.files.load(Ordering::Relaxed),
            wire_bytes: self.wire_bytes.load(Ordering::Relaxed),
            plain_bytes: self.plain_bytes.load(Ordering::Relaxed),
            elapsed: lock(&self.started).map_or(Duration::ZERO, |s| s.elapsed()),
            network: ns(&self.network_ns),
            connecting: ns(&self.connecting_ns),
            decode: ns(&self.decode_ns),
            consumer: ns(&self.consumer_ns),
            commit: self.commit.total(),
            connections_opened: self.opened.load(Ordering::Relaxed),
            active_connections: self.active.load(Ordering::Relaxed),
        }
    }
}

fn add(counter: &AtomicU64, span: Duration) {
    counter.fetch_add(
        u64::try_from(span.as_nanos()).unwrap_or(u64::MAX),
        Ordering::Relaxed,
    );
}

/// Locks, recovering from a poisoned mutex.
///
/// The guarded values are plain data and nothing else; a panic elsewhere
/// leaves no invariant broken, so refusing to serve afterwards would be
/// strictly worse than continuing.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One outstanding `fetch`.
#[derive(Debug)]
struct Job {
    id: AssetId,
    file_id: u32,
    /// `FetchRequest::urgent`: queued ahead of the waiting ids.
    urgent: bool,
    reply: Sender<Result<Asset, StoreError>>,
}

/// What the transport reported, owned.
///
/// The bytes are copied out of the transport's buffer because they cross a
/// thread boundary here: `SocketNotify` borrows a view of the reader's own
/// buffer and cannot outlive the callback.
#[derive(Debug)]
enum SocketEvent {
    Connected(ConnectionId),
    Disconnected(ConnectionId),
    Data(ConnectionId, Vec<u8>),
}

/// The driver's name for one connect attempt and the connection it becomes.
type LinkId = u64;

/// Everything the driver's single channel carries.
///
/// One channel rather than two, because the driver must wait on socket
/// traffic and on new requests at the same time and `std::sync::mpsc` has no
/// select. Polling two channels would put a tick's latency on every fetch,
/// which at the scale `-image` runs at is hours.
#[derive(Debug)]
enum Message {
    /// A caller wants an asset.
    Job(Box<Job>),
    /// The transport reported something about one link.
    Socket(LinkId, SocketEvent),
    /// A connect attempt finished, on its own thread.
    Connected(LinkId, Result<ConnectionId, NetworkError>),
    /// Open a connection even though no asset has been asked for, so the
    /// service's announcement can be read.
    Announce,
    /// The source is being dropped.
    Shutdown,
}

/// Forwards one link's transport events onto the driver's channel.
///
/// One sink per connect attempt, so an event names its link even before the
/// driver has learned the connection id — which it learns *from* the first
/// event.
#[derive(Debug)]
struct LinkSink {
    tx: SyncSender<Message>,
    link: LinkId,
}

impl SocketNotifySink for LinkSink {
    fn on_notify(&self, conn: ConnectionId, ev: SocketNotify<'_>) {
        let event = match ev {
            SocketNotify::Connected => SocketEvent::Connected(conn),
            SocketNotify::ConnectFailed | SocketNotify::Disconnected => {
                SocketEvent::Disconnected(conn)
            }
            SocketNotify::DataAvailable(b) => SocketEvent::Data(conn, b.to_vec()),
        };
        // Blocks when the queue is full, which is the backpressure the
        // allocation bound rests on. A closed channel means the driver has
        // already gone, and there is nothing left to report it to.
        drop(self.tx.send(Message::Socket(self.link, event)));
    }
}

/// Provisions assets from the file servers.
///
/// Compose it with [`crate::WriteThroughSource`] to land the bytes in a
/// container; on its own it downloads and keeps nothing.
///
/// # Concurrency
///
/// `fetch` is safe from any thread and from many at once. Requests are
/// serialised onto one driver thread, which holds the connections and hands
/// every completed file back through its caller's reply — so whatever writes
/// the bytes (one `WriteThroughSource`, one container writer) is unchanged
/// by how many connections there are. By default it transfers over one
/// connection, which is what the client does; see the module docs.
#[derive(Debug)]
pub struct NetworkSource {
    tx: SyncSender<Message>,
    shared: Arc<Shared>,
    driver: Option<JoinHandle<()>>,
}

impl NetworkSource {
    /// Puts one id in flight, without waiting for it.
    ///
    /// The send happens on the **calling** thread, not inside a future, for the
    /// reason `pool`'s module docs give: it blocks when the queue is full, and
    /// blocking inside a future occupies an executor.
    fn enqueue(&self, id: AssetId) -> Pending {
        self.enqueue_with(id, false)
    }

    /// [`Self::enqueue`], `urgent` as `FetchRequest::urgent`.
    fn enqueue_with(&self, id: AssetId, urgent: bool) -> Pending {
        // The file service addresses assets by a 32-bit id. An `AssetId` that
        // does not fit is not an id this service could ever serve, so it is
        // absent here rather than malformed -- and `NotFound` falls through,
        // which is what a composed chain wants.
        let Ok(file_id) = u32::try_from(id.raw()) else {
            return Pending::Refused(StoreError::NotFound { id, origin: NAME });
        };

        let (reply, completion) = oneshot();
        let job = Job {
            id,
            file_id,
            urgent,
            reply,
        };
        if self.tx.send(Message::Job(Box::new(job))).is_err() {
            return Pending::Refused(StoreError::Unavailable { origin: NAME });
        }
        Pending::Waiting(completion)
    }

    /// Starts a source over `transport`, using the twelve retail hosts in a
    /// shuffled order and the client's limits, with [`CONNECTIONS_ENV`]
    /// applied.
    ///
    /// The transport is injected rather than constructed: `eden-store` has no
    /// runtime and opens no socket, which is the crate graph working.
    /// Pass `eden_network::transport::tcp::TcpTransport::on_current_runtime()`
    /// — built inside the composition root's runtime, which owns it — or a
    /// double for a test.
    ///
    /// **The driver runs on its own thread, which is why the transport needs a
    /// runtime *handle* and not merely an entered context.** `Runtime::enter`
    /// is thread-local; nothing `eden-cli` does to its own thread reaches this
    /// one.
    ///
    /// When the composition root named custom file
    /// servers ([`set_custom_file_hosts`]), those hosts, in their order, on
    /// their port, in place of the retail twelve.
    #[must_use]
    pub fn new(transport: Arc<dyn FileTransport>) -> Self {
        let (hosts, port) = hosts_for(CUSTOM_FILE_HOSTS.get(), clock_seed());
        Self::with_config(transport, hosts, port, ConnectionLimits::from_env())
    }

    /// Starts a source against an explicit host list and port, in that order,
    /// with the client's limits.
    ///
    /// For a test double bound to a loopback listener.
    #[must_use]
    pub fn with_hosts(transport: Arc<dyn FileTransport>, hosts: Vec<String>, port: u16) -> Self {
        Self::with_config(transport, hosts, port, ConnectionLimits::CLIENT)
    }

    /// Starts a source with explicit limits.
    #[must_use]
    pub fn with_config(
        transport: Arc<dyn FileTransport>,
        hosts: Vec<String>,
        port: u16,
        limits: ConnectionLimits,
    ) -> Self {
        Self::start(transport, hosts, port, limits, Deltas::default())
    }

    /// [`Self::new`], asking each file at the version `deltas` names
    /// ([`DeltaBases`]).
    #[must_use]
    pub fn with_delta_bases(
        transport: Arc<dyn FileTransport>,
        deltas: Arc<dyn DeltaBases>,
    ) -> Self {
        let (hosts, port) = hosts_for(CUSTOM_FILE_HOSTS.get(), clock_seed());
        let deltas = Deltas {
            bases: Some(deltas),
            ..Deltas::default()
        };
        Self::start(transport, hosts, port, ConnectionLimits::from_env(), deltas)
    }

    fn start(
        transport: Arc<dyn FileTransport>,
        hosts: Vec<String>,
        port: u16,
        limits: ConnectionLimits,
        deltas: Deltas,
    ) -> Self {
        let (tx, rx) = sync_channel::<Message>(EVENT_QUEUE_DEPTH);
        let shared = Arc::new(Shared::default());
        let driver = Driver::new(
            transport,
            tx.clone(),
            Arc::clone(&shared),
            hosts,
            port,
            limits,
            deltas,
        );
        let handle = std::thread::Builder::new()
            .name("eden-arenanet".to_owned())
            .spawn(move || driver.run(&rx))
            .ok();
        if handle.is_none() {
            // An environment failure, not a data one. Every fetch then answers
            // `Unavailable` rather than hanging, because the receiver has been
            // dropped and nothing will ever drain the channel.
            tracing::warn!(
                source = NAME,
                "the file-service driver thread failed to start"
            );
        }
        Self {
            tx,
            shared,
            driver: handle,
        }
    }

    /// Waits for the service to announce its ids, connecting if needed.
    ///
    /// **This is the survey's first step**, and it is a blocking call because
    /// there is nothing to do until it returns: the dependency table's id
    /// arrives in the announcement, and the table is what says which files
    /// exist.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] if the driver has stopped, or if nothing
    /// announced itself within `timeout`. A timeout here is not a network
    /// error to retry at this level — the driver has already exhausted its own
    /// host rotation and stall budget underneath.
    pub fn server_ids(&self, timeout: Duration) -> Result<ServerIds, StoreError> {
        if let Some(ids) = *lock(&self.shared.ids) {
            return Ok(ids);
        }
        if self.tx.send(Message::Announce).is_err() {
            return Err(StoreError::Unavailable { origin: NAME });
        }
        let guard = lock(&self.shared.ids);
        let (guard, _) = self
            .shared
            .announced
            .wait_timeout_while(guard, timeout, |ids| ids.is_none())
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.ok_or(StoreError::Unavailable { origin: NAME })
    }

    /// Payload bytes taken off the wire by completed transfers, **before**
    /// decompression.
    ///
    /// One of the three numbers a run should report. The other two are the
    /// decompressed size, which the caller accumulates from each [`Asset`],
    /// and the container's size on disk. They measure three different things
    /// and a ratio between the wrong pair means nothing: the wire figure is
    /// The game's compression, the container figure is Eden's.
    #[must_use]
    pub fn wire_bytes(&self) -> u64 {
        self.shared.wire_bytes.load(Ordering::Relaxed)
    }

    /// The run so far: bytes, files, elapsed, rate and the stage split. The
    /// driver also logs it every `THROUGHPUT_INTERVAL` and when it stops.
    #[must_use]
    pub fn throughput(&self) -> Throughput {
        self.shared.snapshot()
    }

    /// The clock [`Throughput::commit`] reads. Hand it to the
    /// [`WriteThroughSource`](crate::WriteThroughSource) that commits this
    /// source's files (`WriteThroughSource::with_commit_clock`).
    #[must_use]
    pub fn commit_clock(&self) -> CommitClock {
        self.shared.commit.clone()
    }
}

impl Drop for NetworkSource {
    fn drop(&mut self) {
        // A **blocking** send, not `try_send`. The driver holds the only
        // receiver and drains continuously, so this returns as soon as there
        // is room, and it returns an error immediately if the driver has
        // already gone. `try_send` would silently drop the message on a full
        // queue and then `join` below would wait forever -- every link's sink
        // holds a sender clone, so dropping `self.tx` does not end it.
        drop(self.tx.send(Message::Shutdown));
        if let Some(handle) = self.driver.take()
            && handle.join().is_err()
        {
            tracing::warn!(source = NAME, "the file-service driver panicked");
        }
    }
}

impl AssetSource for NetworkSource {
    fn name(&self) -> &'static str {
        NAME
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        let id = req.id;
        let request = req.request.0;
        match self.enqueue_with(id, req.urgent) {
            Pending::Waiting(completion) => Box::pin(async move {
                match completion.await {
                    Ok(result) => result,
                    Err(_) => Err(StoreError::PoolLost { id, request }),
                }
            }),
            Pending::Refused(error) => ready(Err(error)),
        }
    }

    fn probe(&self, _id: AssetId) -> Presence {
        // The trait's rule: "a network source answers `Presence::Unknown`
        // always". Anything else would need a round trip, which `probe` may
        // not make.
        Presence::Unknown
    }

    /// **Every id is enqueued before the first `await`, and that is the whole
    /// point of this function.**
    ///
    /// Awaiting each `fetch` in turn would make a batch of N cost N round
    /// trips and leave the pipelining underneath it unused. The
    /// service answers many outstanding requests off one connection — retail
    /// flushes up to 16 ids per type-3 message and pairs answers to requests by
    /// the echoed id, never by order — and the
    /// driver already keys its waiters by file id, so nothing below here needed
    /// changing. What was missing was a caller that asked for more than one
    /// thing at a time.
    ///
    /// Completions are delivered in **submission order**, which the trait's
    /// *"arbitrary order"* permits. Ordering the delivery costs nothing on the
    /// wire: the requests are all in flight either way, and only the moment a
    /// consumer hears about a particular one moves.
    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            // Enqueued first, awaited second. Splitting the loop is the fix.
            let pending: Vec<(AssetId, FetchRequest, Pending)> = ids
                .into_iter()
                .map(|id| {
                    let req = FetchRequest::one_off(id);
                    (id, req, self.enqueue(id))
                })
                .collect();

            for (id, req, pending) in pending {
                let result = match pending {
                    Pending::Waiting(completion) => match completion.await {
                        Ok(result) => result,
                        Err(_) => Err(StoreError::PoolLost {
                            id,
                            request: req.request.0,
                        }),
                    },
                    Pending::Refused(error) => Err(error),
                };
                if out
                    .send(Completion {
                        id,
                        request: req.request,
                        result,
                    })
                    .is_err()
                {
                    return; // the receiver dropped: the batch is cancelled
                }
            }
        })
    }
}

/// A request handed to the driver, or the reason it was not.
///
/// The split exists so a caller can put **every** id in flight before awaiting
/// any of them. Merging the two steps is what made [`AssetSource::fetch_many`]
/// cost one round trip per id.
enum Pending {
    /// In flight. The driver answers through this.
    Waiting(crate::pool::Completion<Result<Asset, StoreError>>),
    /// Never sent, and the reason. Not a failure of the request: an id this
    /// service could not address, or a driver that is gone.
    Refused(StoreError),
}

/// One caller waiting on one file id.
#[derive(Debug)]
struct PendingReply {
    id: AssetId,
    reply: Sender<Result<Asset, StoreError>>,
}

/// Guarantees the driver hears the end of a connect attempt.
///
/// A plain `send` at the end of the thread is not enough: the thread can
/// unwind before reaching it, and this message is the driver's only exit from
/// a link's `Connecting` phase.
#[derive(Debug)]
struct ConnectReply {
    tx: SyncSender<Message>,
    link: LinkId,
    sent: bool,
}

impl ConnectReply {
    const fn new(tx: SyncSender<Message>, link: LinkId) -> Self {
        Self {
            tx,
            link,
            sent: false,
        }
    }

    fn answer(&mut self, result: Result<ConnectionId, NetworkError>) {
        self.sent = true;
        drop(self.tx.send(Message::Connected(self.link, result)));
    }
}

impl Drop for ConnectReply {
    fn drop(&mut self) {
        if self.sent {
            return;
        }
        // Unwound before answering. `NoServerAvailable { attempts: 0 }` is the
        // honest shape: zero servers were reached, because the attempt did not
        // survive to reach one.
        tracing::warn!(
            source = NAME,
            "a file-server connect attempt ended without answering"
        );
        drop(self.tx.send(Message::Connected(
            self.link,
            Err(NetworkError::NoServerAvailable { attempts: 0 }),
        )));
    }
}

/// Where one link is in its life.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    /// The connect attempt is on its own thread.
    Connecting,
    /// Connected; the blob is sent and the service has not announced yet.
    Handshaking,
    /// Announced and selected: requests go here.
    Active,
}

/// One connection, its session, and the ids it carries.
#[derive(Debug)]
struct Link {
    host: usize,
    conn: Option<ConnectionId>,
    phase: Phase,
    session: FileSession,
    /// Ids requested on this connection and not yet answered, in request
    /// order, so a dead link re-queues them in the order they were asked.
    assigned: Vec<u32>,
    /// When the service last said anything, the link opened, or an idle link
    /// took work: the silence clock.
    last_event: Instant,
    /// The last keepalive sent. The keepalive clock runs from the later of
    /// this and [`Self::last_event`].
    pinged: Option<Instant>,
}

/// How a link ends.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum End {
    /// Not needed: the selection kept another. No penalty.
    Surplus,
    /// The service refused an id and closed, telling the truth. No penalty.
    Absent,
    /// Died, went quiet, broke protocol or delivered corrupt data: the host
    /// waits out its retry floor, and a link that carried work is a stall.
    Dead,
    /// As `Dead`, and a stall even if it carried nothing (the unattributable
    /// not-found: the one livelock this bound exists for).
    Stalled,
}

/// The connections, the sessions, and the clocks none of them keeps.
#[derive(Debug)]
struct Driver {
    transport: Arc<dyn FileTransport>,
    tx: SyncSender<Message>,
    shared: Arc<Shared>,
    hosts: Vec<String>,
    port: u16,
    limits: ConnectionLimits,
    links: BTreeMap<LinkId, Link>,
    next_link: LinkId,
    /// Per host: no attempt before this.
    retry_at: Vec<Option<Instant>>,
    /// Per host: when it was last tried, as a sequence number, so the least
    /// recently tried host goes first (a failure wants a
    /// *different* server).
    tried: Vec<u64>,
    next_try: u64,
    /// Hosts whose connect failed since the last success.
    failed_round: BTreeSet<usize>,
    round_attempts: u32,
    /// `server_ids` asked for a connection.
    announce: bool,
    /// Waiting ids not yet on any link, oldest first.
    queue: VecDeque<u32>,
    /// File id to everyone waiting for it. Ordered, so "the oldest request"
    /// is a well-defined thing to hand a non-clonable error to.
    waiting: BTreeMap<u32, Vec<PendingReply>>,
    /// Integrity attempts spent per file id.
    attempts: BTreeMap<u32, u32>,
    /// Ids a link carried when the service refused one of them without saying which: each
    /// is asked again alone, so the refusal names its id and the rest arrive.
    suspects: BTreeSet<u32>,
    /// Consecutive dead links with no completed transfer between them.
    stalls: u32,
    /// When the first of [`Self::stalls`] died.
    stalled_since: Option<Instant>,
    /// The last connect started, failed or closed ([`CONNECT_GUARD`]).
    last_attempt: Option<Instant>,
    mark: Instant,
    last_tick: Instant,
    last_report: Instant,
    decode_pending: Duration,
    deltas: Deltas,
}

/// Where a delta request's base comes from. The base travels **down** with the request; the session
/// hands it to the decoder.
pub trait DeltaBases: Send + Sync + std::fmt::Debug {
    /// For `file_id`, about to be asked: the older file id of the same file
    /// that is held here, and its bytes. `None`: ask for the whole file.
    fn base_for(&self, file_id: u32) -> Option<(u32, Arc<[u8]>)>;
    /// `file_id` arrived and passed its checksum, whole or as a delta.
    fn fetched(&self, file_id: u32);
    /// A delta for `file_id` failed to decode or to checksum: forget its base.
    fn delta_failed(&self, file_id: u32);
}

/// The driver's delta state.
#[derive(Debug, Default)]
struct Deltas {
    bases: Option<Arc<dyn DeltaBases>>,
    /// Ids whose request on the wire is a delta.
    sent: BTreeSet<u32>,
    /// Ids whose delta failed this run: asked whole from now on.
    whole: BTreeSet<u32>,
}

impl Deltas {
    /// The base to ask `file_id` against, if any.
    fn base_for(&self, file_id: u32) -> Option<(u32, Arc<[u8]>)> {
        if self.whole.contains(&file_id) {
            return None;
        }
        self.bases.as_ref()?.base_for(file_id)
    }
}

impl Driver {
    /// A driver with no links, its clocks started now.
    fn new(
        transport: Arc<dyn FileTransport>,
        tx: SyncSender<Message>,
        shared: Arc<Shared>,
        hosts: Vec<String>,
        port: u16,
        limits: ConnectionLimits,
        deltas: Deltas,
    ) -> Self {
        let now = Instant::now();
        Self {
            transport,
            tx,
            shared,
            retry_at: vec![None; hosts.len()],
            tried: vec![0; hosts.len()],
            hosts,
            port,
            limits,
            links: BTreeMap::new(),
            next_link: 1,
            next_try: 1,
            failed_round: BTreeSet::new(),
            round_attempts: 0,
            announce: false,
            queue: VecDeque::new(),
            waiting: BTreeMap::new(),
            attempts: BTreeMap::new(),
            suspects: BTreeSet::new(),
            stalls: 0,
            stalled_since: None,
            last_attempt: None,
            mark: now,
            last_tick: now,
            last_report: now,
            decode_pending: Duration::ZERO,
            deltas,
        }
    }

    fn run(mut self, rx: &Receiver<Message>) {
        loop {
            let message = rx.recv_timeout(TICK);
            self.account();
            match message {
                Ok(Message::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(Message::Job(job)) => self.on_job(*job),
                Ok(Message::Socket(link, ev)) => self.on_socket(link, ev),
                Ok(Message::Connected(link, result)) => self.on_connect_result(link, result),
                Ok(Message::Announce) => self.announce = true,
                Err(RecvTimeoutError::Timeout) => {}
            }
            // Checked every round, not only on a quiet tick: with several
            // connections busy the channel is never quiet, and a silent link
            // would never be noticed.
            let now = Instant::now();
            if now.saturating_duration_since(self.last_tick) >= TICK {
                self.last_tick = now;
                self.on_tick(now);
            }
            self.settle();
            self.account();
        }
        let connecting: BTreeSet<LinkId> = self
            .links
            .iter()
            .filter(|(_, l)| l.phase == Phase::Connecting)
            .map(|(id, _)| *id)
            .collect();
        let ids: Vec<LinkId> = self.links.keys().copied().collect();
        for link in ids {
            self.end_link(link, End::Surplus);
        }
        // Anything still waiting is answered rather than dropped: a dropped
        // `Sender` reaches the caller as `PoolLost`, which would report an
        // orderly shutdown as Eden's own invariant breaking.
        self.fail_all(StoreError::Unavailable { origin: NAME }, 0);
        self.close_late_connects(rx, connecting);
        self.publish_active();
        if lock(&self.shared.started).is_some() {
            tracing::info!(
                source = NAME,
                "file service throughput (final): {}",
                self.shared.snapshot()
            );
        }
    }

    /// Closes connections that open after shutdown began.
    ///
    /// A connect still on its thread at shutdown registers its socket with
    /// the transport and announces it to a driver that has stopped listening,
    /// so nothing would ever close it. This waits up to
    /// [`SHUTDOWN_CONNECT_GRACE`] for those attempts to report and closes each
    /// one that opened.
    fn close_late_connects(&self, rx: &Receiver<Message>, mut connecting: BTreeSet<LinkId>) {
        let started = Instant::now();
        while !connecting.is_empty() {
            let left = SHUTDOWN_CONNECT_GRACE.saturating_sub(started.elapsed());
            match rx.recv_timeout(left) {
                Ok(Message::Socket(_, SocketEvent::Connected(conn))) => {
                    self.transport.disconnect(conn);
                }
                Ok(Message::Connected(link, _)) => {
                    connecting.remove(&link);
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }

    /// Adds the time since the last mark to the stage it was spent in.
    fn account(&mut self) {
        let now = Instant::now();
        let span = now
            .saturating_duration_since(self.mark)
            .saturating_sub(std::mem::take(&mut self.decode_pending));
        self.mark = now;
        if lock(&self.shared.started).is_none() {
            return;
        }
        let counter = if self.waiting.is_empty() {
            &self.shared.consumer_ns
        } else if self.count(Phase::Active) == 0 {
            &self.shared.connecting_ns
        } else {
            &self.shared.network_ns
        };
        add(counter, span);
    }

    /// Dispatches, pumps and connects until nothing more moves.
    fn settle(&mut self) {
        // Bounded: a pump only acts on bytes already received, so a round
        // that dispatched nothing new produces nothing new. Four rounds cover
        // complete → re-dispatch → send.
        for _ in 0..4 {
            self.dispatch();
            let moved = self.pump_all();
            self.ensure_connections();
            if !moved {
                break;
            }
        }
        self.publish_active();
    }

    fn publish_active(&self) {
        let active = u64::try_from(self.count(Phase::Active)).unwrap_or(u64::MAX);
        self.shared.active.store(active, Ordering::Relaxed);
    }

    fn count(&self, phase: Phase) -> usize {
        self.links.values().filter(|l| l.phase == phase).count()
    }

    fn on_job(&mut self, job: Job) {
        let Job {
            id,
            file_id,
            urgent,
            reply,
        } = job;
        lock(&self.shared.started).get_or_insert_with(Instant::now);
        let fresh = !self.waiting.contains_key(&file_id);
        self.waiting
            .entry(file_id)
            .or_default()
            .push(PendingReply { id, reply });
        if urgent {
            // A reader waits on it: ahead of the background download's ids (one still
            // queued moves up; one already on a link stays there).
            let queued = self.queue.iter().position(|q| *q == file_id);
            if fresh || queued.is_some() {
                if let Some(at) = queued {
                    self.queue.remove(at);
                }
                self.queue.push_front(file_id);
            }
        } else if fresh {
            self.queue.push_back(file_id);
        }
    }

    fn on_socket(&mut self, id: LinkId, event: SocketEvent) {
        match event {
            SocketEvent::Connected(conn) => self.on_connected(id, conn),
            SocketEvent::Data(conn, bytes) => {
                let Some(link) = self.links.get_mut(&id) else {
                    return; // ended on purpose; what it says now is stale
                };
                if link.conn != Some(conn) {
                    return;
                }
                link.last_event = Instant::now();
                let started = Instant::now();
                let result = link.session.on_data(&bytes);
                let spent = started.elapsed();
                self.decode_pending = self.decode_pending.saturating_add(spent);
                add(&self.shared.decode_ns, spent);
                if let Err(error) = result {
                    self.on_protocol_error(id, error);
                }
            }
            SocketEvent::Disconnected(conn) => {
                // A connect that never opened reports through its thread's
                // answer; only an open connection ends here.
                let open = self.links.get(&id).is_some_and(|l| l.conn == Some(conn));
                if open {
                    self.end_link(id, End::Dead);
                }
            }
        }
    }

    /// A connection opened. Adopted here rather than when the connect thread
    /// reports, because the transport registers the connection *before* it
    /// announces it -- so this is the first moment a send can succeed.
    fn on_connected(&mut self, id: LinkId, conn: ConnectionId) {
        if !self.links.contains_key(&id) {
            // A link already ended -- the selection closed its siblings while
            // this one was still connecting. Retail disconnects it too.
            self.transport.disconnect(conn);
            return;
        }
        self.failed_round.clear();
        self.round_attempts = 0;
        if self.count(Phase::Active) >= self.limits.active {
            self.links.remove(&id);
            self.transport.disconnect(conn);
            return;
        }
        let Some(link) = self.links.get_mut(&id) else {
            return;
        };
        link.conn = Some(conn);
        link.phase = Phase::Handshaking;
        link.last_event = Instant::now();
        link.session.on_connected();
        self.shared.opened.fetch_add(1, Ordering::Relaxed);
    }

    fn on_connect_result(&mut self, id: LinkId, result: Result<ConnectionId, NetworkError>) {
        let Err(error) = result else {
            // Nothing to do: `SocketEvent::Connected` already adopted it, and
            // it arrived first because the transport announces the connection
            // from inside `connect`.
            return;
        };
        let Some(link) = self.links.remove(&id) else {
            return;
        };
        tracing::debug!(source = NAME, %error, host = %self.hosts.get(link.host).map_or("", String::as_str), "file server did not answer");
        self.last_attempt = Some(Instant::now());
        self.block(link.host);
        self.failed_round.insert(link.host);
        self.round_attempts = self.round_attempts.saturating_add(1);
        let exhausted = self.failed_round.len() >= self.hosts.len() && self.links.is_empty();
        if exhausted {
            let attempts = self.round_attempts;
            self.failed_round.clear();
            self.round_attempts = 0;
            self.announce = false;
            tracing::warn!(
                source = NAME,
                attempts,
                "no file server accepted a connection"
            );
            self.fail_all(
                StoreError::Network {
                    origin: NAME,
                    error: NetworkError::NoServerAvailable { attempts },
                },
                0,
            );
        }
    }

    fn block(&mut self, host: usize) {
        if let Some(slot) = self.retry_at.get_mut(host) {
            *slot = Instant::now().checked_add(self.limits.server_retry);
        }
    }

    /// The silence and keepalive clocks, read at `now`.
    fn on_tick(&mut self, now: Instant) {
        let ids: Vec<LinkId> = self.links.keys().copied().collect();
        for id in ids {
            let Some(link) = self.links.get_mut(&id) else {
                continue;
            };
            if link.phase == Phase::Connecting {
                continue;
            }
            let quiet = now.saturating_duration_since(link.last_event);
            let busy = !link.assigned.is_empty() || link.phase == Phase::Handshaking;
            let deadline = if busy { SILENCE } else { IDLE_SILENCE };
            let since_sent = link.pinged.map_or(quiet, |p| {
                now.saturating_duration_since(p.max(link.last_event))
            });
            if quiet >= deadline {
                tracing::warn!(
                    source = NAME,
                    seconds = deadline.as_secs(),
                    busy,
                    "a file server went quiet"
                );
                self.end_link(id, End::Dead);
            } else if !busy && since_sent >= KEEPALIVE {
                link.pinged = Some(now);
                link.session.ping();
            }
        }
        if now.saturating_duration_since(self.last_report) >= THROUGHPUT_INTERVAL
            && lock(&self.shared.started).is_some()
        {
            self.last_report = now;
            tracing::info!(
                source = NAME,
                "file service throughput: {}",
                self.shared.snapshot()
            );
        }
    }

    /// Starts connect attempts within the client's limits.
    ///
    /// While fewer links are open or opening than [`ConnectionLimits::active`]
    /// asks for, the least loaded eligible host is tried. Beyond that, while
    /// nothing is selected yet, the race continues onto hosts with no
    /// connection at all, up to [`ConnectionLimits::connects_in_flight`] —
    /// retail connects to every looked-up server and keeps the first to
    /// announce.
    fn ensure_connections(&mut self) {
        let wanted = !self.waiting.is_empty() || self.announce;
        if !wanted {
            return;
        }
        if self.hosts.is_empty() {
            self.fail_all(
                StoreError::Network {
                    origin: NAME,
                    error: NetworkError::NoServerAvailable { attempts: 0 },
                },
                0,
            );
            return;
        }
        loop {
            let connecting = self.count(Phase::Connecting);
            let open = self
                .count(Phase::Handshaking)
                .saturating_add(self.count(Phase::Active));
            if connecting >= self.limits.connects_in_flight || open >= self.limits.active {
                return;
            }
            let guarded = self
                .last_attempt
                .is_some_and(|at| at.elapsed() < self.limits.connect_guard);
            if guarded {
                return;
            }
            let short = open.saturating_add(connecting) < self.limits.active;
            let Some(host) = self.pick_host(short) else {
                return;
            };
            self.launch(host);
        }
    }

    /// The host to try next, or `None`.
    ///
    /// Eligible: not failed this round, past its retry floor, and under the
    /// per-group cap of connects in flight. `short` takes the least loaded
    /// (connects plus open links), otherwise only an unused host qualifies.
    /// Ties go to the least recently tried.
    fn pick_host(&self, short: bool) -> Option<usize> {
        let now = Instant::now();
        let mut best: Option<(usize, u64, usize)> = None;
        for host in 0..self.hosts.len() {
            if self.failed_round.contains(&host)
                || self
                    .retry_at
                    .get(host)
                    .copied()
                    .flatten()
                    .is_some_and(|at| at > now)
            {
                continue;
            }
            let in_flight = self
                .links
                .values()
                .filter(|l| l.host == host && l.phase == Phase::Connecting)
                .count();
            if in_flight >= self.limits.per_group {
                continue;
            }
            let load = self.links.values().filter(|l| l.host == host).count();
            if !short && load > 0 {
                continue;
            }
            let tried = self.tried.get(host).copied().unwrap_or(0);
            if best.is_none_or(|(l, t, _)| (load, tried) < (l, t)) {
                best = Some((load, tried, host));
            }
        }
        best.map(|(_, _, host)| host)
    }

    /// Starts one connect attempt to `host`, on its own thread.
    ///
    /// **On its own thread, and that is the load-bearing part.** A connect
    /// takes a DNS lookup and a handshake; doing it on the driver thread would
    /// stop the driver draining its channel, and the transport's reader blocks
    /// on a full channel — so a blocking connect would make the allocation
    /// bound depend on the driver never being busy. It does not.
    fn launch(&mut self, host: usize) {
        let Some(name) = self.hosts.get(host).cloned() else {
            return;
        };
        let id = self.next_link;
        self.next_link = self.next_link.wrapping_add(1);
        self.last_attempt = Some(Instant::now());
        if let Some(slot) = self.tried.get_mut(host) {
            *slot = self.next_try;
        }
        self.next_try = self.next_try.wrapping_add(1);
        self.links.insert(
            id,
            Link {
                host,
                conn: None,
                phase: Phase::Connecting,
                session: FileSession::new().with_max_window(max_window_now(self.limits.max_window)),
                assigned: Vec::new(),
                last_event: Instant::now(),
                pinged: None,
            },
        );
        let transport = Arc::clone(&self.transport);
        let sink: Arc<dyn SocketNotifySink> = Arc::new(LinkSink {
            tx: self.tx.clone(),
            link: id,
        });
        let reply = self.tx.clone();
        let port = self.port;
        let spawned = std::thread::Builder::new()
            .name("eden-arenanet-connect".to_owned())
            .spawn(move || {
                // The guard answers **however this thread ends**, panic
                // included. Without it a transport that panics -- and a
                // `TcpTransport` with no runtime to reach does exactly that,
                // inside `TcpStream::connect` -- leaves the link connecting
                // forever, and every waiting fetch hangs with no error and no
                // timeout. A hang is the worst failure on a path meant to run
                // unattended for an hour.
                let mut guard = ConnectReply::new(reply, id);
                let addr = NetAddress::new(name, port);
                let result = block_on(transport.connect(addr, sink));
                guard.answer(result);
            });
        if spawned.is_err() {
            self.links.remove(&id);
            tracing::warn!(source = NAME, "could not start a connect attempt");
        }
    }

    /// Hands queued ids to the selected connections.
    ///
    /// Least loaded first, each link taking at most its share
    /// (`ceil(ids / active target)`), so with N connections N transfers run
    /// at once. With the client's one connection the share is everything,
    /// which is retail's pipelining unchanged.
    fn dispatch(&mut self) {
        let waiting = &self.waiting;
        self.queue.retain(|id| waiting.contains_key(id));
        if self.queue.is_empty() {
            return;
        }
        let active: Vec<LinkId> = self
            .links
            .iter()
            .filter(|(_, l)| l.phase == Phase::Active)
            .map(|(id, _)| *id)
            .collect();
        if active.is_empty() {
            return;
        }
        let carried: usize = self.links.values().map(|l| l.assigned.len()).sum();
        let total = carried.saturating_add(self.queue.len());
        let share = total.div_ceil(active.len().max(self.limits.active)).max(1);
        let mut batches: BTreeMap<LinkId, Vec<u32>> = BTreeMap::new();
        while let Some(&file_id) = self.queue.front() {
            // A suspect goes alone on an idle link, and a link carrying one takes nothing
            // else until it is answered.
            let alone = self.suspects.contains(&file_id);
            let Some((&link, load)) = active
                .iter()
                .filter_map(|id| self.links.get(id).map(|l| (id, l)))
                .filter(|(_, l)| {
                    !l.assigned.iter().any(|a| self.suspects.contains(a))
                        && (!alone || l.assigned.is_empty())
                })
                .map(|(id, l)| (id, l.assigned.len()))
                .min_by_key(|(_, load)| *load)
            else {
                break;
            };
            if load >= share {
                break;
            }
            self.queue.pop_front();
            if let Some(l) = self.links.get_mut(&link) {
                l.assigned.push(file_id);
            }
            batches.entry(link).or_default().push(file_id);
        }
        for (link, ids) in batches {
            let Some(l) = self.links.get_mut(&link) else {
                continue;
            };
            if l.assigned.len() == ids.len() {
                // Idle until now: the silence allowed with work outstanding
                // counts from here, not from whenever the service last spoke.
                l.last_event = Instant::now();
            }
            let requests = ids
                .into_iter()
                .map(|file_id| {
                    let delta = self.deltas.base_for(file_id);
                    if delta.is_some() {
                        self.deltas.sent.insert(file_id);
                    } else {
                        self.deltas.sent.remove(&file_id);
                    }
                    (file_id, delta)
                })
                .collect();
            l.session.request_versions(requests);
        }
    }

    /// Ends a link: closes it, re-queues what it carried, and applies `end`'s
    /// penalty.
    fn end_link(&mut self, id: LinkId, end: End) {
        let Some(link) = self.links.remove(&id) else {
            return;
        };
        if let Some(conn) = link.conn {
            self.transport.disconnect(conn);
            self.last_attempt = Some(Instant::now());
        }
        let carried = !link.assigned.is_empty();
        // Front of the queue, in the order they were asked: these were
        // waiting longest.
        for file_id in link.assigned.iter().rev() {
            self.queue.push_front(*file_id);
        }
        match end {
            End::Surplus | End::Absent => {}
            End::Dead | End::Stalled => {
                self.block(link.host);
                // A link that died before it was selected delivered nothing
                // either: with work waiting, that is a stall too, or a
                // server that accepts and never announces is retried forever.
                let unselected = link.phase != Phase::Active && !self.waiting.is_empty();
                if carried || end == End::Stalled || unselected {
                    self.count_stall(link.session.received_total());
                }
            }
        }
    }

    /// Records a connection that delivered nothing, and gives up at the bound.
    /// Giving up starts the count again, so the next outage gets its own.
    fn count_stall(&mut self, received: u64) {
        self.stalls = self.stalls.saturating_add(1);
        let since = *self.stalled_since.get_or_insert_with(Instant::now);
        if self.stalls > MAX_STALLS && since.elapsed() >= self.limits.stall_window {
            self.fail_all(
                StoreError::Network {
                    origin: NAME,
                    error: NetworkError::ConnectionLost { received },
                },
                received,
            );
            self.stalls = 0;
            self.stalled_since = None;
        }
    }

    fn on_protocol_error(&mut self, link: LinkId, error: ProtocolError) {
        // The one protocol error that is not a fault: the service closes the
        // connection for an id it will not serve. That is an absent asset.
        if let ProtocolError::FileNotFound { file_id } = error {
            tracing::debug!(source = NAME, file_id, "the file service has no such file");
            // `file_id` is `None` when the session could not know which id the
            // service refused: the type-4 message carries no payload, and Eden
            // had more than one request outstanding there. Retiring a waiter
            // needs an id, so there is nothing honest to retire -- naming one
            // would report `NotFound` for an asset that exists.
            let answered = file_id.is_some_and(|id| self.answer_absent(id));
            let carried: Vec<u32> = self.links.get(&link).map_or_default(|l| l.assigned.clone());
            if answered {
                // Not a stall: the connection did its job and told the truth.
                // Ending it without counting is what lets a survey that asks for
                // ids the service may not have run to the end.
                self.end_link(link, End::Absent);
            } else if file_id.is_none()
                && carried.len() > 1
                && carried.iter().any(|id| self.waiting.contains_key(id))
            {
                // Unattributable with several asked: each goes again alone, so the
                // refusal names its id and the others arrive. Not a stall: every round
                // asks fewer at once, so this cannot repeat forever.
                self.suspects.extend(carried);
                self.end_link(link, End::Absent);
            } else {
                // Nothing was answered: either nobody was waiting for the id,
                // or the absence was unattributable. The same ids go back out,
                // so the same answer could come back forever with nothing
                // counting the rounds. This is the one place that livelock is
                // reachable, so it counts.
                self.end_link(link, End::Stalled);
            }
            return;
        }

        tracing::warn!(source = NAME, %error, "the file service violated its own protocol");
        let carried = self
            .links
            .get_mut(&link)
            .map_or_default(|l| std::mem::take(&mut l.assigned));
        let received = self
            .links
            .get(&link)
            .map_or(0, |l| l.session.received_total());
        let mut cause = Some(StoreError::Protocol {
            origin: NAME,
            error,
        });
        for file_id in carried {
            let error = cause.take().unwrap_or(StoreError::Network {
                origin: NAME,
                error: NetworkError::ConnectionLost { received },
            });
            self.answer_owned(file_id, error, received);
        }
        self.end_link(link, End::Dead);
    }

    fn on_integrity_failure(&mut self, link: LinkId, error: IntegrityError) {
        // `IntegrityError` is `#[non_exhaustive]`. A future variant without a
        // file id cannot be attributed to a request, so it fails everything
        // waiting rather than being silently dropped -- the alternative is a
        // fetch that never answers.
        let file_id = match error {
            IntegrityError::DecompressionFailed { file_id, .. }
            | IntegrityError::ChecksumMismatch { file_id, .. } => file_id,
            ref other => {
                tracing::warn!(source = NAME, error = %other, "unattributable integrity failure");
                self.fail_all(
                    StoreError::Integrity {
                        origin: NAME,
                        error,
                    },
                    0,
                );
                return;
            }
        };
        if self.deltas.sent.remove(&file_id) {
            // Drop the base, ask the same id whole on the same (still usable)
            // session, and say so -- a delta that never succeeds would otherwise be
            // an invisible permanent slow path. Not an integrity attempt: the whole
            // file has not been tried yet.
            tracing::warn!(
                source = NAME,
                file_id,
                %error,
                "delta did not apply; asking for the whole file"
            );
            self.deltas.whole.insert(file_id);
            if let Some(bases) = &self.deltas.bases {
                bases.delta_failed(file_id);
            }
            if let Some(l) = self.links.get_mut(&link) {
                l.session.request_files(&[file_id]);
            }
            return;
        }
        let spent = self
            .attempts
            .entry(file_id)
            .and_modify(|n| *n = n.saturating_add(1))
            .or_insert(1);
        if *spent < MAX_INTEGRITY_ATTEMPTS {
            tracing::debug!(
                source = NAME,
                file_id,
                attempt = *spent,
                "re-requesting a file that did not survive its checksum"
            );
            // Each attempt goes against a different file server: the
            // link ends, its host waits out the floor, and the id goes back
            // on the queue for whichever connection is next. It counts a
            // stall, which is right: this connection produced no usable
            // payload.
            self.end_link(link, End::Dead);
            return;
        }
        self.attempts.remove(&file_id);
        self.answer_owned(
            file_id,
            StoreError::Integrity {
                origin: NAME,
                error,
            },
            0,
        );
    }

    fn complete(&mut self, link: LinkId, done: CompletedTransfer) {
        self.stalls = 0;
        self.stalled_since = None;
        self.attempts.remove(&done.file_id);
        self.forget(done.file_id);
        if let Some(bases) = &self.deltas.bases {
            bases.fetched(done.file_id);
        }
        let Some(waiters) = self.waiting.remove(&done.file_id) else {
            // The session refuses unsolicited file info, so an id nobody is
            // waiting for can only mean the request was already answered — by
            // a `FileNotFound` on another connection, say. Dropping the
            // payload is correct, and worth a line.
            tracing::debug!(
                source = NAME,
                link,
                file_id = done.file_id,
                "a payload arrived that nobody was waiting for"
            );
            return;
        };
        self.shared.wire_bytes.fetch_add(
            u64::try_from(done.compressed.len()).unwrap_or(0),
            Ordering::Relaxed,
        );
        self.shared.plain_bytes.fetch_add(
            u64::try_from(done.plain.len()).unwrap_or(0),
            Ordering::Relaxed,
        );
        self.shared.files.fetch_add(1, Ordering::Relaxed);
        let bytes: Arc<[u8]> = Arc::from(done.plain.into_boxed_slice());
        let fetched_at = SystemTime::now();
        for waiter in waiters {
            waiter.reply.send(Ok(Asset {
                id: waiter.id,
                bytes: Arc::clone(&bytes),
                provenance: Provenance::Network { fetched_at },
                // The CRC came from the peer that sent the bytes. Never
                // `Independent`, whatever the check proved about transit.
                verification: Verification::SelfAttested,
            }));
        }
    }

    /// Takes `file_id` off every link and the queue: it has been answered.
    fn forget(&mut self, file_id: u32) {
        for link in self.links.values_mut() {
            link.assigned.retain(|id| *id != file_id);
        }
        self.queue.retain(|id| *id != file_id);
        self.suspects.remove(&file_id);
        self.deltas.sent.remove(&file_id);
        self.deltas.whole.remove(&file_id);
    }

    /// Drains every link's actions. Returns whether any were taken.
    fn pump_all(&mut self) -> bool {
        let mut moved = false;
        let ids: Vec<LinkId> = self.links.keys().copied().collect();
        for id in ids {
            let actions: Vec<Action> = match self.links.get_mut(&id) {
                // Actions stay queued in the session until there is somewhere
                // to send them: the connect blob is emitted the moment
                // `on_connected` runs.
                Some(link) if link.conn.is_some() => {
                    std::iter::from_fn(|| link.session.next_action()).collect()
                }
                _ => continue,
            };
            moved |= !actions.is_empty();
            for action in actions {
                self.act(id, action);
            }
        }
        moved
    }

    /// One action from one link's session. The link may have ended already
    /// inside this batch; a completion is still delivered, a send is not.
    fn act(&mut self, id: LinkId, action: Action) {
        match action {
            Action::Send(bytes) => {
                let Some(conn) = self.links.get(&id).and_then(|l| l.conn) else {
                    return;
                };
                if let Err(error) = self.transport.send(conn, &bytes) {
                    tracing::debug!(source = NAME, %error, "could not queue a request");
                    self.end_link(id, End::Dead);
                }
            }
            Action::Disconnect => self.end_link(id, End::Dead),
            Action::ServerIds {
                manifest_id,
                latest_exe_id,
                depend_table_id,
            } => {
                // Recorded, not acted on. `manifestId` is not used, and the service
                // refuses it; what to do with `latestExeId` is the
                // executable reader's question, not provisioning's.
                tracing::debug!(
                    source = NAME,
                    manifest_id,
                    latest_exe_id,
                    depend_table_id,
                    "the file service announced its ids"
                );
                let announced = ServerIds {
                    manifest_id,
                    latest_exe_id,
                    depend_table_id,
                };
                *lock(&self.shared.ids) = Some(announced);
                self.shared.announced.notify_all();
                self.announce = false;
                self.select(id);
            }
            Action::TransferStarted { file_id, .. } => {
                if let Some(link) = self.links.get_mut(&id) {
                    link.last_event = Instant::now();
                }
                tracing::trace!(source = NAME, file_id, "transfer opened");
            }
            Action::TransferComplete(done) => self.complete(id, done),
            Action::TransferFailed(error) => self.on_integrity_failure(id, error),
            // `Action` is `#[non_exhaustive]`: a driver written against
            // today's set must still compile against tomorrow's.
            other => tracing::debug!(source = NAME, ?other, "unhandled file-service action"),
        }
    }

    /// the active server pick: an announced link becomes active while there is
    /// room; once the target is reached, every link not active is closed, as
    /// the client closes every other file connection.
    fn select(&mut self, id: LinkId) {
        let active = self.count(Phase::Active);
        if active >= self.limits.active {
            self.end_link(id, End::Surplus);
            return;
        }
        if let Some(link) = self.links.get_mut(&id) {
            link.phase = Phase::Active;
        }
        if active.saturating_add(1) >= self.limits.active {
            let others: Vec<LinkId> = self
                .links
                .iter()
                .filter(|(_, l)| l.phase == Phase::Handshaking)
                .map(|(id, _)| *id)
                .collect();
            for other in others {
                self.end_link(other, End::Surplus);
            }
        }
    }

    /// Answers every waiter on one id with "this service does not have it".
    ///
    /// Returns whether anyone was actually waiting: a `false` means the
    /// service reported a miss nobody asked for, which is a round the caller
    /// must count rather than repeat.
    fn answer_absent(&mut self, file_id: u32) -> bool {
        let Some(waiters) = self.waiting.remove(&file_id) else {
            return false;
        };
        self.forget(file_id);
        for waiter in waiters {
            waiter.reply.send(Err(StoreError::NotFound {
                id: waiter.id,
                origin: NAME,
            }));
        }
        true
    }

    /// Answers one id, giving the classified cause to the oldest waiter.
    ///
    /// [`StoreError`] is not `Clone` — it carries `eden-network`'s own error
    /// values, which are not either — so a second waiter on the same id gets
    /// the connection-level fact instead of a copy of the cause. In practice
    /// there is one waiter per id; this exists so the shape is defined rather
    /// than assumed.
    fn answer_owned(&mut self, file_id: u32, cause: StoreError, received: u64) {
        let Some(waiters) = self.waiting.remove(&file_id) else {
            return;
        };
        self.forget(file_id);
        let mut cause = Some(cause);
        for waiter in waiters {
            let error = cause.take().unwrap_or(StoreError::Network {
                origin: NAME,
                error: NetworkError::ConnectionLost { received },
            });
            waiter.reply.send(Err(error));
        }
    }

    /// Answers everything waiting, giving `cause` to the oldest request.
    fn fail_all(&mut self, cause: StoreError, received: u64) {
        let mut cause = Some(cause);
        for (_, waiters) in std::mem::take(&mut self.waiting) {
            for waiter in waiters {
                let error = cause.take().unwrap_or(StoreError::Network {
                    origin: NAME,
                    error: NetworkError::ConnectionLost { received },
                });
                waiter.reply.send(Err(error));
            }
        }
        self.queue.clear();
        for link in self.links.values_mut() {
            link.assigned.clear();
        }
        self.attempts.clear();
        self.suspects.clear();
        self.deltas.sent.clear();
        self.deltas.whole.clear();
    }
}

#[cfg(test)]
pub(crate) mod tests;
