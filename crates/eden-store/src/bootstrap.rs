//! The provisioning chain `-image` runs on, assembled in one call.
//!
//! # Why this function exists at all
//!
//! It is not convenience. `eden-cli` has edges to
//! `eden-core`, `eden-client` and `eden-render` and nothing else, so **the
//! composition root cannot name an `AssetSource` implementation**, let alone
//! a `Container` to back one with. `eden-client` has no
//! `eden-container` or `eden-network` edge for the same reason, so it
//! cannot build one either.
//!
//! Exactly one crate is allowed to name both halves — this one — so the
//! assembly belongs here, behind a signature made of `std` types. `eden-client`
//! calls it with a `Path`; nothing about the container's physical layout or
//! the wire protocol enters its graph, and the crate-boundary check stays at
//! zero. **The boundary is what shaped this, not taste.**
//!
//! # The chain, and why it is in this order
//!
//! ```text
//!   CompositeSource
//!     ├─ LocalContainerSource        already held? serve it, no network
//!     └─ WriteThroughSource
//!          ├─ NetworkSource          the game's file service
//!          └─ LocalContainerStore    persist before returning
//! ```
//!
//! The local read comes first, and that single fact is what makes an
//! interrupted multi-gigabyte run **resumable**: a re-run asks the container
//! before it asks the wire, so every asset already committed is served from
//! disk and never re-downloaded. `LocalContainerSource::probe` answers the
//! same question from the in-memory index with no IO at all, which is what
//! lets a caller skip an asset without even reading it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eden_container::{Container, ContainerOptions};
use eden_core::AssetId;
use eden_network::transport::FileTransport;
use eden_network::transport::dial::LiveDial;
use eden_network::transport::tcp::TcpTransport;

use crate::behind::BehindArchive;
use crate::depend_source::DependConvertingSource;
use crate::error::StoreError;
use crate::legacy_source::LegacyArchiveSource;
use crate::local::{LocalContainerSource, LocalContainerStore};
use crate::net::{NetworkSource, ServerIds};
use crate::pool::IoPool;
use crate::provisioning_record::DataOrigin;
use crate::source::{AssetSource, AssetStore};
use crate::write_through::{CompositeSource, WriteThroughSource};

/// The assembled chain, plus the handle a caller needs to publish a snapshot.
///
/// The store is kept alive here rather than only inside the chain because
/// `LocalContainerStore` holds the container's single writer for its whole
/// life — dropping it mid-run would let a second writer be constructed.
#[derive(Debug)]
pub struct Provisioning {
    source: Arc<dyn AssetSource>,
    /// The chain's container arm.
    local: Arc<LocalContainerSource>,
    store: Arc<LocalContainerStore>,
    network: Arc<NetworkSource>,
    root: std::path::PathBuf,
}

impl Provisioning {
    /// The chain to fetch through.
    #[must_use]
    pub fn source(&self) -> &Arc<dyn AssetSource> {
        &self.source
    }

    /// The records of `ids` are damaged: the chain fetches each again and commits it over
    /// the old one ([`LocalContainerSource::distrust`]).
    pub fn distrust(&self, ids: &[AssetId]) {
        self.local.distrust(ids);
    }

    /// Commits `bytes` as `id`, over any record it has.
    ///
    /// # Errors
    ///
    /// [`StoreError::Container`] if the record cannot be committed.
    pub fn replace(&self, id: AssetId, bytes: Arc<[u8]>) -> Result<(), StoreError> {
        crate::pool::block_on(self.store.put(id, bytes))
    }

    /// Waits for the file service to announce its ids.
    ///
    /// The dependency table's id arrives here, which is where `-image`'s
    /// survey begins.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] if nothing announced itself in time.
    pub fn server_ids(&self, timeout: std::time::Duration) -> Result<ServerIds, StoreError> {
        self.network.server_ids(timeout)
    }

    /// Payload bytes taken off the wire, before decompression.
    #[must_use]
    pub fn wire_bytes(&self) -> u64 {
        self.network.wire_bytes()
    }

    /// The file service's throughput and stage split, commit included.
    #[must_use]
    pub fn throughput(&self) -> crate::net::Throughput {
        self.network.throughput()
    }

    /// The container's size on disk, summed over every file under its root.
    ///
    /// The third of the three numbers, and the only one that is a
    /// **measurement rather than an accumulation** — it includes the index,
    /// the journal and the superblock, not just payload, which is the honest
    /// answer to "how big is the artefact I would copy to another machine".
    ///
    /// Returns `None` if the directory cannot be walked. A size that cannot
    /// be measured is reported as unknown rather than as zero: zero would read
    /// as a finding.
    #[must_use]
    pub fn container_bytes(&self) -> Option<u64> {
        fn walk(dir: &Path) -> Option<u64> {
            let mut total = 0u64;
            for entry in std::fs::read_dir(dir).ok()? {
                let entry = entry.ok()?;
                let meta = entry.metadata().ok()?;
                if meta.is_dir() {
                    total = total.saturating_add(walk(&entry.path())?);
                } else {
                    total = total.saturating_add(meta.len());
                }
            }
            Some(total)
        }
        walk(&self.root)
    }

    /// Publishes a fresh index snapshot and drops the delta log.
    ///
    /// Worth calling periodically during a long run: every `put` is already
    /// durable on its own, so this does not make anything safer — it bounds
    /// how much log the *next* open has to replay.
    ///
    /// # Errors
    ///
    /// [`StoreError::Container`] if the snapshot cannot be written.
    pub fn checkpoint(&self) -> Result<(), StoreError> {
        self.store.checkpoint()
    }

    /// Records what the file service announced, under
    /// [`PROVISIONING_RECORD_ID`](crate::PROVISIONING_RECORD_ID), superseding
    /// any earlier record.
    ///
    /// **Every Bootstrap survey calls this**, not only the first: a service
    /// update announces a new table, and a resumed run must record the table
    /// it actually fetched. A reader then converts through that table
    /// ([`bootstrap_container_then_legacy`]). See
    /// [`crate::provisioning_record`] for why the container has to carry it.
    ///
    /// # Errors
    ///
    /// [`StoreError::Container`] if the record cannot be committed;
    /// [`StoreError::Unavailable`] after [`Self::close`].
    pub fn record_announcement(&self, ids: ServerIds) -> Result<(), StoreError> {
        let record = crate::ProvisioningRecord {
            depend_table: ids.depend_table_id,
            latest_exe: ids.latest_exe_id,
        };
        crate::pool::block_on(self.store.put(
            crate::PROVISIONING_RECORD_ID,
            Arc::from(&record.to_bytes()[..]),
        ))?;
        // This writer fills from the service's stream 0. The
        // prior origin is the container arm's (the service answers a reserved
        // id `NotFound` without a request).
        let id = crate::PROVISIONING_ORIGIN_ID;
        let prior = (self.source.probe(id) == crate::Presence::Present)
            .then(|| crate::pool::block_on(self.source.fetch(crate::FetchRequest::one_off(id))))
            .and_then(Result::ok)
            .and_then(|asset| DataOrigin::parse(&asset.bytes));
        put_origin(&self.store, prior, DataOrigin::ServiceStream0)
    }

    /// Records whether the full download is finished ([`crate::DownloadState`]).
    ///
    /// # Errors
    ///
    /// [`StoreError::Container`] if the record cannot be committed.
    pub fn record_download(&self, state: crate::DownloadState) -> Result<(), StoreError> {
        crate::pool::block_on(self.store.put(
            crate::PROVISIONING_DOWNLOAD_ID,
            Arc::from(&state.to_bytes()[..]),
        ))
    }

    /// Ends the run: records a graceful close in the container and releases
    /// the writer.
    ///
    /// **Consuming, and the only way this type should end.** Dropping it
    /// releases the writer's OS lock but leaves the superblock saying the run
    /// did not close cleanly, so every later open warns about a crash that did
    /// not happen, and the container's only crash signal stops meaning
    /// anything. `-image` calls this on every path after `bootstrap`,
    /// completed, cancelled or failed.
    ///
    /// The chain is dropped first, so no fetch can write after the close.
    ///
    /// # Errors
    ///
    /// [`StoreError::Container`] if the closing superblock cannot be written.
    /// The container is still consistent: every asset was already committed.
    pub fn close(self) -> Result<(), StoreError> {
        let Self { source, store, .. } = self;
        drop(source);
        store.close()
    }
}

/// Opens the container at `root` — creating it if it is not there — and joins
/// it to the game's file service.
///
/// `root` of `None` resolves the platform default.
///
/// **This opens a socket** — the only path in Eden that does, outside
/// `eden-network`'s own example.
///
/// **Must be called from inside the composition root's tokio runtime.**
/// The runtime belongs to `eden-cli`, so this borrows a
/// handle to it rather than building one:
/// [`TcpTransport::on_current_runtime`](eden_network::transport::tcp::TcpTransport::on_current_runtime).
/// The runtime outlives the download and is dropped by the process that owns
/// the exit path, which is what lets an interrupted run flush its checkpoint
/// before stopping.
///
/// # Errors
///
/// - [`StoreError::Network`] if there is no runtime to bind to. That is a
///   wiring fault — the composition root did not build one — and it is
///   reported before the container is opened so a misconfigured process
///   leaves nothing behind.
/// - [`StoreError::Container`] if the location is refused, the container
///   cannot be created, or its writer is already taken (`WriterLocked`), or
///   can never be taken because the container is on read-only storage
///   (`ReadOnly`: not a retry, a role; read it through
///   [`bootstrap_container_then_legacy`] or [`bootstrap_read_only`]).
///
/// No connection is attempted here; the first `fetch` opens one.
pub fn bootstrap(root: Option<&Path>) -> Result<Provisioning, StoreError> {
    let transport = TcpTransport::on_current_runtime().map_err(|error| StoreError::Network {
        origin: "bootstrap",
        error,
    })?;
    bootstrap_with_transport(root, Arc::new(transport))
}

/// [`bootstrap`] for a permitted live run: the file transport is lent
/// `permit` (`TcpTransport::with_live_dial`), so it may reach the file service.
/// [`bootstrap`]'s transport is loopback-only and refuses every
/// `File1..12` host before resolving it.
///
/// # Errors
///
/// As [`bootstrap`].
pub fn bootstrap_live(root: Option<&Path>, permit: &LiveDial) -> Result<Provisioning, StoreError> {
    bootstrap_live_storing(root, permit, None)
}

/// [`bootstrap_live`], each served file stored in the form
/// `form` makes ([`crate::StoredFormOf`]; `None`: as served).
///
/// # Errors
///
/// As [`bootstrap`].
pub fn bootstrap_live_storing(
    root: Option<&Path>,
    permit: &LiveDial,
    form: Option<Arc<dyn crate::StoredFormOf>>,
) -> Result<Provisioning, StoreError> {
    let transport = TcpTransport::on_current_runtime().map_err(|error| StoreError::Network {
        origin: "bootstrap",
        error,
    })?;
    bootstrap_with_transport_storing(root, Arc::new(transport.with_live_dial(permit)), form)
}

/// [`bootstrap`], with the transport supplied.
///
/// The seam every offline test uses, and the reason `eden-store` needs no
/// runtime of its own: a double bound to a loopback listener exercises the
/// whole chain with no network at all.
///
/// # Errors
///
/// As [`bootstrap`], minus the runtime.
pub fn bootstrap_with_transport(
    root: Option<&Path>,
    transport: Arc<dyn FileTransport>,
) -> Result<Provisioning, StoreError> {
    bootstrap_with_transport_storing(root, transport, None)
}

/// [`bootstrap_with_transport`], each served file stored
/// in the form `form` makes (`None`: as served).
///
/// # Errors
///
/// As [`bootstrap_with_transport`].
pub fn bootstrap_with_transport_storing(
    root: Option<&Path>,
    transport: Arc<dyn FileTransport>,
    form: Option<Arc<dyn crate::StoredFormOf>>,
) -> Result<Provisioning, StoreError> {
    let root = eden_container::resolve_container_path(root).map_err(container_err("resolve"))?;
    if !root.join("SUPERBLOCK").exists() {
        // Not `is_err()` on a speculative open: a container that exists but
        // will not open is a fault to report, not one to overwrite.
        Container::create(&root, ContainerOptions::default()).map_err(container_err("create"))?;
    }
    let container = Container::open(&root).map_err(container_err("open"))?;

    let pool = Arc::new(IoPool::default_for_reads());
    let local = Arc::new(LocalContainerSource::new(
        Arc::clone(&container),
        Arc::clone(&pool),
    ));
    // Each file is asked against the older copy this container
    // holds, when it holds one.
    let deltas = Arc::new(crate::ContainerDeltaBases::new(
        Arc::clone(&container),
        root.with_extension("versions"),
    ));
    let network = Arc::new(NetworkSource::with_delta_bases(transport, deltas));
    // The store's commit thread times its commits
    // into the network source's clock, so one throughput split carries both.
    let store = Arc::new(LocalContainerStore::with_commit_clock(
        &container,
        pool,
        network.commit_clock(),
    )?);
    let writer: Arc<dyn AssetStore> = Arc::<LocalContainerStore>::clone(&store);
    let upstream: Arc<dyn AssetSource> = Arc::<NetworkSource>::clone(&network);

    let source: Arc<dyn AssetSource> = Arc::new(CompositeSource::new(vec![
        Arc::<LocalContainerSource>::clone(&local),
        Arc::new(WriteThroughSource::new(upstream, writer).with_stored_form(form)),
    ]));

    Ok(Provisioning {
        source,
        local,
        store,
        network,
        root,
    })
}

/// The chain a **reader process** gets: the container, then the file service,
/// and no writer.
///
/// [`Provisioning`] takes `Container::open_writer` and holds it for its whole
/// life, and that writer is exclusive across processes on Windows. So while a
/// `-image` run holds a container, every other process calling [`bootstrap`]
/// on it fails at setup — before a single asset is asked for. That is the
/// on-demand scenario (download files when requested to load, with a bulk
/// download already running) failing at its first step, and this type is the
/// composition that does not.
///
/// # What it does not do, stated first
///
/// **It never writes.** A miss reaches the file service and the bytes are
/// returned to the caller and then forgotten, so the *same* miss downloads
/// again. That is not a shortcut taken here — the container's rule
/// is *"any number of reader processes, at most one writer process"*, and one
/// writer is enforced by the container. A second process cannot persist into
/// somebody else's container, and no arrangement inside `eden-store` changes
/// that.
///
/// # Why it is nonetheless the right shape, and not a degraded stand-in
///
/// The design's contract is a whole design, not a restriction: **one writer
/// provisions the container while any number of readers load out of it.**
/// A reader beside a live `-image` misses less and less as the writer lands
/// assets — provided it re-reads, which is what [`Self::refresh`] is for and
/// why this type would be dishonest without it. What this shape genuinely
/// costs is a reader with *no* writer anywhere: it then re-downloads every
/// miss, forever, and a session that wants to keep what it fetches must be
/// the writer.
///
/// # The container is optional, and that is a third shape
///
/// [`bootstrap_read_only`] refuses to open what is not there, for the reason
/// its own docs give. But *"there is no container on this machine"* and
/// *"there is a container and it is broken"* are different situations, and only
/// the second is a fault: a developer running the pregame on a fresh checkout
/// has no container and does not want one, and every asset that scene needs
/// can come off the wire. [`bootstrap_network_only`] is that chain — the file
/// service alone, no local half — and
/// [`bootstrap_read_only_or_network`] is the one that picks between them.
///
/// A network-only chain re-downloads every asset it is asked for twice, so it
/// is a **demo and test shape, not a way to run**. [`Self::is_network_only`]
/// exists so a caller can say which one it got rather than leaving a developer
/// to infer it from the download traffic.
#[derive(Debug)]
pub struct ReadOnlyProvisioning {
    source: Arc<dyn AssetSource>,
    container: Option<Arc<Container>>,
}

impl ReadOnlyProvisioning {
    /// The chain to fetch through.
    #[must_use]
    pub fn source(&self) -> &Arc<dyn AssetSource> {
        &self.source
    }

    /// Re-reads what the writer process has committed since.
    ///
    /// Returns whether the published generation advanced. Without this the
    /// local half of the chain is frozen at the instant it opened, and every
    /// asset the writer lands afterwards is downloaded again despite being on
    /// this machine's disk.
    ///
    /// **When to call it is the caller's policy**, and deliberately not
    /// decided here: it costs a 1 KiB superblock read when nothing changed and
    /// a full index parse when something did — far too much for a per-asset
    /// miss path, and there is no loader yet to measure a sensible period
    /// against. See [`Container::refresh`].
    ///
    /// # `Ok(false)` is two different answers, and a poller cannot tell them
    /// apart
    ///
    /// *"Nothing changed yet, ask again"* and *"nothing can ever change, stop
    /// asking"* both return `Ok(false)`, so **a poll loop written against this
    /// signature is correct and also infinite** on a network-only chain. Ask
    /// [`Self::is_network_only`] first; it sits on this same type precisely so
    /// the distinction is reachable without a second `refresh`.
    ///
    /// Left so on purpose: `Err` would make a correct no-op look like a fault.
    ///
    /// # Errors
    ///
    /// [`StoreError::Container`] if the superblock, index or log cannot be
    /// read.
    pub fn refresh(&self) -> Result<bool, StoreError> {
        match &self.container {
            Some(container) => container.refresh().map_err(container_err("refresh")),
            // A network-only chain has no local half, so nothing it serves can
            // advance. `Ok(false)` is the truth here and not a stub: the answer
            // to "did the published generation move" is no, forever.
            None => Ok(false),
        }
    }

    /// Whether this chain has **no container behind it**, so nothing it
    /// serves is kept.
    ///
    /// **This is "no container", not "from the network"** — a chain over a
    /// retail archive answers `true` too. Ask [`Self::source_name`] which one
    /// it is; a caller that tells a user "downloading" on the strength of this
    /// alone will be wrong for one of the two.
    #[must_use]
    pub fn is_network_only(&self) -> bool {
        self.container.is_none()
    }

    /// Whether the container behind this chain is on storage that takes no
    /// writes: the **read-only role** (`EDEN-4504`). Such
    /// a container reads as any other, and its writer is refused as
    /// [`eden_container::ContainerError::ReadOnly`], so a caller asks this
    /// rather than calling [`bootstrap`] to find out, and never retries.
    ///
    /// `false` with no container. Makes the container's create+delete probe
    /// once ([`Container::is_read_only`]).
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.container
            .as_ref()
            .is_some_and(|container| container.is_read_only())
    }

    /// The head source's own name: `composite`, `arenanet`, `gw-dat`, or
    /// `local-container-by-base-id`.
    ///
    /// **`composite` names two chains**: the container over the file service
    /// ([`bootstrap_read_only`]) and the container over a retail archive
    /// ([`bootstrap_container_then_legacy`]). The caller chose which one it
    /// opened.
    #[must_use]
    pub fn source_name(&self) -> &'static str {
        self.source.name()
    }
}

/// The executable the container holds, the
/// provisioning record's `latest_exe` and its bytes (`-image` keeps it
/// there). `None` when there is no container at `root` (resolved as every
/// open is), no record, a record naming no exe, or an exe id the container
/// does not hold.
///
/// # Errors
///
/// [`StoreError::Container`] when the container opens but cannot read the
/// record or the exe it names.
pub fn stored_executable(root: Option<&Path>) -> Result<Option<(u32, Vec<u8>)>, StoreError> {
    let Ok(path) = eden_container::location::resolve(root) else {
        return Ok(None);
    };
    if !path.exists() {
        return Ok(None);
    }
    let error = |error| StoreError::Container {
        origin: "stored executable",
        error,
    };
    let Ok(container) = Container::open(&path) else {
        return Ok(None);
    };
    let record = match container.read(crate::PROVISIONING_RECORD_ID) {
        Ok(bytes) => bytes,
        Err(eden_container::ContainerError::NotFound(_)) => return Ok(None),
        Err(e) => return Err(error(e)),
    };
    let Ok(record) = crate::ProvisioningRecord::parse(&record) else {
        return Ok(None);
    };
    if record.latest_exe == 0 {
        return Ok(None);
    }
    match container.read(AssetId::from_raw(u64::from(record.latest_exe))) {
        Ok(bytes) => Ok(Some((record.latest_exe, bytes))),
        Err(eden_container::ContainerError::NotFound(_)) => Ok(None),
        Err(e) => Err(error(e)),
    }
}

/// [`bootstrap`] without the writer, for a process that only loads.
///
/// **Must be called from inside the composition root's tokio runtime**, for
/// the reason [`bootstrap`] gives.
///
/// Unlike [`bootstrap`] this **does not create** a container that is not
/// there. Creating one is the writer's act, and a reader that made an empty
/// container would answer every probe `Absent` from a directory it had just
/// invented.
///
/// # Errors
///
/// - [`StoreError::Network`] if there is no runtime to bind to.
/// - [`StoreError::Container`] if the location is refused or there is no
///   container to open.
pub fn bootstrap_read_only(root: Option<&Path>) -> Result<ReadOnlyProvisioning, StoreError> {
    let transport = TcpTransport::on_current_runtime().map_err(|error| StoreError::Network {
        origin: "bootstrap",
        error,
    })?;
    bootstrap_read_only_with_transport(root, Arc::new(transport))
}

/// [`bootstrap_read_only`], with the transport supplied.
///
/// # Errors
///
/// As [`bootstrap_read_only`], minus the runtime.
pub fn bootstrap_read_only_with_transport(
    root: Option<&Path>,
    transport: Arc<dyn FileTransport>,
) -> Result<ReadOnlyProvisioning, StoreError> {
    let root = eden_container::resolve_container_path(root).map_err(container_err("resolve"))?;
    let container = Container::open(&root).map_err(container_err("open"))?;

    let pool = Arc::new(IoPool::default_for_reads());
    let raw: Arc<dyn AssetSource> =
        Arc::new(LocalContainerSource::new(Arc::clone(&container), pool));
    // Read by baseId through the table the provisioning record names, as
    // the pregame's chain does (`open_container_arm`): `-image` keeps a
    // baseId's converted file under its fileId, so a map asked for by its
    // baseId (10682 is 0x5cf5c's) is otherwise missed and fetched again.
    // A container with no readable record (one an older Eden or an archive
    // import made) is read raw, as before.
    let local: Arc<dyn AssetSource> = match recorded_depend_table(&container) {
        Ok(table) => Arc::new(DependConvertingSource::open(&container, table, raw)?),
        Err(_) => raw,
    };
    let network: Arc<dyn AssetSource> = Arc::new(NetworkSource::new(transport));

    // The same order and the same fall-through policy as `bootstrap`, minus
    // the write-back it has no writer for.
    let source: Arc<dyn AssetSource> = Arc::new(CompositeSource::new(vec![local, network]));

    Ok(ReadOnlyProvisioning {
        source,
        container: Some(container),
    })
}

/// The chain with **no container at all**: every asset comes from the file
/// service, on demand, and nothing is kept.
///
/// This is what lets `eden-cli` draw the pregame on a checkout that has never
/// built a container — a bare binary run without the whole container.
/// Chapter 1's scene is a few dozen files, so the download is
/// seconds rather than the `-image` run's hours.
///
/// **It is not a way to run the game.** Nothing is persisted, so a second
/// request for the same asset is a second download; a session that wants to
/// keep what it fetches must be the container's writer, which
/// [`ReadOnlyProvisioning`]'s docs explain and this does not change.
///
/// The file service asks for no credential, so this path needs no portal login
/// either.
///
/// # Errors
///
/// [`StoreError::Network`] if there is no runtime to bind to. There is nothing
/// else to fail: no path is resolved and no file is opened.
pub fn bootstrap_network_only() -> Result<ReadOnlyProvisioning, StoreError> {
    let transport = TcpTransport::on_current_runtime().map_err(|error| StoreError::Network {
        origin: "bootstrap",
        error,
    })?;
    Ok(bootstrap_network_only_with_transport(Arc::new(transport)))
}

/// [`bootstrap_network_only`], with the transport supplied.
///
/// Infallible: assembling this chain touches neither disk nor socket.
#[must_use]
pub fn bootstrap_network_only_with_transport(
    transport: Arc<dyn FileTransport>,
) -> ReadOnlyProvisioning {
    // Not wrapped in a `CompositeSource` of one. A composite over a single
    // source would report `name() == "composite"` and read, in a log, exactly
    // like the two-source chain it is not.
    let source: Arc<dyn AssetSource> = Arc::new(NetworkSource::new(transport));
    ReadOnlyProvisioning {
        source,
        container: None,
    }
}

/// A chain over a retail archive: no container, no network, nothing kept.
///
/// **This is the only chain that serves MAPS; models and skeletons expand from
/// stream 0.** The file service answers with MFT stream 0 and the runtime form
/// lives in the head stream; `LegacyArchiveSource` reads the head, which is the
/// same bytes [`ingest_legacy_archive`](eden_container::ingest_legacy_archive)
/// would store, without building a container first. `eden-client` expands a
/// model's or a skeleton's stream 0 itself, and has no expansion for a map's.
/// See `legacy_source`'s module docs.
///
/// Requires the game installed locally, which is the honest constraint rather
/// than a limitation of this function.
///
/// # Errors
///
/// [`StoreError::Legacy`] if the archive cannot be opened or its
/// header/MFT/directory will not parse — **including the retail client holding
/// it** with a share mode that excludes readers, which is what "the game is
/// running" looks like here.
pub fn bootstrap_legacy_archive(path: &Path) -> Result<ReadOnlyProvisioning, StoreError> {
    let source: Arc<dyn AssetSource> = Arc::new(LegacyArchiveSource::open(path)?);
    Ok(ReadOnlyProvisioning {
        source,
        container: None,
    })
}

/// Explore only, a developer switch: the container at `served` read **as it
/// holds each id, without the depend table's conversion** (so a base id answers
/// with the old revision an older `-image` stored under it), passed through
/// `wrap` (the caller's download-form conversion, which answers `NotFound` for
/// what it cannot read), then `game_dat` for every id that falls through. Read
/// only: nothing is written to either.
///
/// # Errors
///
/// [`StoreError`] if the container will not open or the archive will not
/// open or parse.
pub fn bootstrap_served_then_legacy(
    served: &Path,
    game_dat: &Path,
    wrap: impl FnOnce(Arc<dyn AssetSource>) -> Arc<dyn AssetSource>,
) -> Result<ReadOnlyProvisioning, StoreError> {
    let container = Container::open(served).map_err(container_err("open"))?;
    let pool = Arc::new(IoPool::default_for_reads());
    let raw: Arc<dyn AssetSource> = Arc::new(LocalContainerSource::new(container, pool));
    let legacy: Arc<dyn AssetSource> = Arc::new(LegacyArchiveSource::open(game_dat)?);
    Ok(ReadOnlyProvisioning {
        source: Arc::new(CompositeSource::new(vec![wrap(raw), legacy])),
        container: None,
    })
}

/// A chain the caller composed (a test's recording wrapper over the archive),
/// with no container and no network arm of its own.
#[must_use]
pub fn bootstrap_source(source: Arc<dyn AssetSource>) -> ReadOnlyProvisioning {
    ReadOnlyProvisioning {
        source,
        container: None,
    }
}

/// The chains served on demand, by resolved container root (or the archive
/// they stand behind, [`serve_behind_archive`]), each with its
/// registration's number.
static ON_DEMAND: std::sync::Mutex<Vec<OnDemandEntry>> = std::sync::Mutex::new(Vec::new());
/// One on-demand registration: resolved root, registration number, chain.
type OnDemandEntry = (PathBuf, u64, Arc<dyn AssetSource>);
/// The next registration's number.
static ON_DEMAND_NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn on_demand_registry() -> std::sync::MutexGuard<'static, Vec<OnDemandEntry>> {
    ON_DEMAND
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The chain served on demand for `resolved`, if a session serves it.
fn on_demand_for(resolved: &Path) -> Option<Arc<dyn AssetSource>> {
    on_demand_registry()
        .iter()
        .rev()
        .find(|(root, _, _)| root == resolved)
        .map(|(_, _, source)| Arc::clone(source))
}

/// While it lives, [`bootstrap_container_then_legacy`] with no archive reads
/// its container through [`serve_on_demand`]'s chain.
#[derive(Debug)]
#[must_use = "dropping it stops serving on demand"]
pub struct OnDemand {
    number: u64,
}

impl Drop for OnDemand {
    fn drop(&mut self) {
        on_demand_registry().retain(|(_, number, _)| *number != self.number);
    }
}

/// **Play while it downloads**, on demand. `source` is the session's writer
/// chain over the container at `root` (the container first, then the file
/// service through `write_through`, which keeps what it fetches:
/// [`bootstrap_live`]); `table` is the dependency table the service announced.
/// The table is read through `source` (and so kept), `source` wrapped in its
/// baseId -> fileId conversion ([`DependConvertingSource`]), and every
/// [`bootstrap_container_then_legacy`] for `root` with no archive gets that
/// chain until the returned guard drops: every reader (UI art, strings,
/// maps, models) then fetches a missing file when it first needs it.
///
/// # Errors
///
/// [`StoreError::Container`] if `root` will not resolve; the table's fetch
/// error; [`StoreError::DependTable`] if it will not parse.
pub fn serve_on_demand(
    root: Option<&Path>,
    table: AssetId,
    source: Arc<dyn AssetSource>,
) -> Result<OnDemand, StoreError> {
    let root = eden_container::resolve_container_path(root).map_err(container_err("resolve"))?;
    let asset = crate::pool::block_on(source.fetch(crate::FetchRequest::one_off(table)))?;
    let converted: Arc<dyn AssetSource> = Arc::new(DependConvertingSource::from_table(
        &asset.bytes,
        table,
        source,
    )?);
    let number = ON_DEMAND_NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    tracing::info!(
        number,
        table = table.raw(),
        "serving the container on demand"
    );
    tracing::debug!(number, root = %root.display(), "the on-demand container's root");
    on_demand_registry().push((root, number, converted));
    Ok(OnDemand { number })
}

/// While it lives, every [`bootstrap_container_then_legacy`] over the archive
/// at `archive` asks `source` for the files the archive's directory does not
/// name. The archive is not written.
pub fn serve_behind_archive(archive: &Path, source: Arc<dyn AssetSource>) -> OnDemand {
    let number = ON_DEMAND_NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    on_demand_registry().push((archive.to_path_buf(), number, source));
    OnDemand { number }
}

/// Eden's container first, a retail archive behind it, and **no network
/// arm**. The pregame and the viewer's card and
/// scene paths read the container when there is one.
///
/// **The two exceptions:** with no `game_dat`, a container
/// a session serves on demand ([`serve_on_demand`]) answers with that
/// session's chain, network arm and all; and a `game_dat` a session serves
/// ([`serve_behind_archive`]) has that session's source behind it.
///
/// ```text
///   CompositeSource
///     ├─ DependConvertingSource   baseId -> fileId through `depend_table`
///     │    └─ LocalContainerSource   the container at `root`, read-only
///     └─ LegacyArchiveSource      `game_dat`, head streams, by baseId as is
/// ```
///
/// **The container arm is read by baseId, the archive arm is not converted.**
/// `-image` stores each asset under the id it fetched, so a requested baseId
/// has to be converted to its fileId first; the archive already holds converted
/// content under every baseId. See [`DependConvertingSource`]'s module docs.
///
/// **The table is the one the container's provisioning record names**
/// ([`crate::provisioning_record`]). The id comes from the file server's
/// announcement and nothing else in the container marks which asset is the
/// table, so `-image` records it on every Bootstrap survey
/// ([`Provisioning::record_announcement`]), and the port writes it from
/// the archive's hard-link groups ([`crate::port_legacy_archive`]). A
/// container built before either has no record; the `record_depend_table`
/// example backfills one offline. No caller names the id, so none can
/// hard-code one.
///
/// **Either arm alone when the other is absent or skipped**, and never a
/// `CompositeSource` of one, for the reason
/// [`bootstrap_network_only_with_transport`] gives:
///
/// | container at `root` | `game_dat` | chain | [`ReadOnlyProvisioning::source_name`] |
/// |---|---|---|---|
/// | yes | `Some` | both, container first | `composite` |
/// | yes, no usable provisioning record | `Some` | the archive alone, one `warn` (`EDEN-5105`, `reason = "older-eden"`) | `gw-dat` |
/// | yes, an unsupported format version | `Some` | the archive alone, one `warn` (`EDEN-5105`, `reason = "unsupported-version"`) | `gw-dat` |
/// | yes, corrupt | `Some` | the archive alone, one `warn` (`EDEN-5105`, `reason = "corrupt"`) | `gw-dat` |
/// | no | `Some` | the archive alone | `gw-dat` |
/// | yes | `None` | the container alone | `local-container-by-base-id` |
/// | yes, no usable provisioning record | `None` | error: [`StoreError::ProvisioningRecord`] | — |
/// | yes, unsupported version or corrupt | `None` | error: its own typed error (below) | — |
/// | no | `None` | error: the container's own open failure | — |
///
/// *"A container at `root`"* is the `SUPERBLOCK` test
/// [`bootstrap_read_only_or_network`] and [`bootstrap_with_transport`] use, so
/// the three agree on what an absent container is. That docs' list of the
/// four inputs the test cannot tell from an empty directory applies here too.
///
/// **With an archive named, a container Eden cannot use is skipped for it**
/// (for this chain only; Eden runs with
/// either):
///
/// - **one an older Eden made**: no provisioning record, or one that will not
///   parse ([`StoreError::ProvisioningRecord`]). Intact, and cannot be read by
///   baseId.
/// - **one of an unsupported format version**: refused in full at open
///   (`FormatError::NoValidSuperblock` with a slot
///   rejected as `SlotRejection::UnsupportedVersion`, or
///   `FormatError::UnsupportedVersion` from the index or a segment).
/// - **a corrupt one**: it will not open (any other `FormatError`, an
///   `Offset`, or an `Io` failure such as a file the superblock names being
///   gone), its record will not *read* (a failing disk), or its recorded table
///   is missing or will not parse ([`StoreError::DependTable`]).
///
/// The archive, which needs no conversion, serves alone, with **one** `warn`
/// that names the reason and the remedy and no path. The container is never
/// read further, written, moved or deleted, and
/// [`ReadOnlyProvisioning::source_name`] says `gw-dat`, so the source that
/// drew is the one reported. **Still errors with an archive named:** a named
/// archive that will not open (it is opened first), a location `resolve`
/// refuses, and `ContainerError::GenerationChurn` (a writer checkpointing
/// faster than a read completes: the container is sound and opens once the
/// writer pauses). A container read that fails at **fetch** time is not
/// this: it is surfaced, not replaced (below).
///
/// # Why a container that holds stream 0 can come first
///
/// **It serves the pregame, and it does NOT serve maps.** A container built by
/// `-image` holds MFT stream 0, the download form. `eden-client`'s
/// `geometry::fetch_runtime_form` expands a model's `0x0BB8` and a skeleton
/// file's `0x0BB9`, so a stream-0 pregame draws what the archive's head
/// streams draw. A map's stream 0 is a packed form Eden does not expand, so
/// **a map read through this chain draws no terrain, props or foliage.** The
/// map viewer stays on [`bootstrap_legacy_archive`]. The decision that stream 0
/// cannot be drawn is asset semantics, and storage may not make it (the crate
/// boundaries), so this chain cannot route maps past the container on its own;
/// that is `MapLoader`'s decision to make if a map expansion ever lands.
///
/// **This is a read-path divergence, taken on purpose.** One
/// `AssetId` names stream 0 in the container and the head in the archive, and
/// the order decides which bytes a caller gets. The container is first
/// because it is Eden's own and ~6-7× cheaper to read. The consumers the order
/// touches are made form-agnostic by the expansion point above, and the one
/// that is not, maps, does not use this chain.
///
/// # Fall-through: `NotFound` only, in effect
///
/// [`CompositeSource`] falls through on [`StoreError::should_fall_through`],
/// which is `NotFound` and `Network`, and neither arm can produce `Network`.
/// So an id the container does not hold is read from the archive, and a
/// container read that **fails**, for example a record whose checksum no
/// longer matches, is surfaced rather than papered over with the archive's
/// head bytes. The pregame's ids are all present in a complete `-image`
/// container, so on that path the archive is a backstop and not a second
/// source.
///
/// # The rules this chain keeps
///
/// - **Provisioning** stays behind [`AssetSource`] in this crate.
///   Both arms and the composition are here; `eden-client` hands in two
///   paths and gets a chain back.
/// - **Plaintext only.** The container decodes its LZ4 records and
///   the legacy reader its Huffman extents, both inside `eden-container`. This
///   crate gains no `eden-compress` edge.
/// - **Integrity:** both arms are [`Verification::Independent`](crate::Verification::Independent)
///   over **different bytes**: the container's XXH3 checks over the record it
///   wrote, and the archive's CRC-32 over its own extent. A byte served by one
///   says nothing about the other, and [`Provenance`](crate::Provenance)
///   (`LocalContainer` against `LegacyArchive`) records which check ran.
///   Neither is a trust boundary.
/// - **One writer per payload**: no writer anywhere on this chain, so no producer can
///   overwrite another's payload. The container is opened read-only, so an
///   `-image` run may hold its writer at the same time, and [`ReadOnlyProvisioning::refresh`] picks up what it lands.
/// - **Ids**: every id a caller passes is a
///   **baseId**; the container arm resolves it to the **fileId** it stored
///   the asset under, and nothing else does.
///
/// **No socket, no runtime.** Unlike the `bootstrap_read_only*` family this
/// needs no tokio runtime, because it binds no transport.
///
/// # Errors
///
/// With `game_dat` named, a container that is there and is skipped (the list
/// above) is not an error. Otherwise:
///
/// - [`StoreError::Container`] if `root` will not resolve; with no `game_dat`,
///   if there is no container to open, or one that is there will not open or
///   its record will not read (`origin: "open"` / `"local-container"`; an
///   unsupported version is `FormatError::NoValidSuperblock` or
///   `FormatError::UnsupportedVersion` inside it); with or without `game_dat`,
///   on `ContainerError::GenerationChurn`.
/// - [`StoreError::ProvisioningRecord`] if, with no `game_dat`, a container is
///   opened and holds no provisioning record, or one that will not parse.
/// - [`StoreError::DependTable`] if, with no `game_dat`, the recorded table is
///   not in the container, cannot be read or cannot be parsed as a table.
///   Every container fault is raised here, never at the first fetch.
/// - [`StoreError::Legacy`] if `game_dat` is named and will not open or parse,
///   including the retail client holding it.
pub fn bootstrap_container_then_legacy(
    root: Option<&Path>,
    game_dat: Option<&Path>,
) -> Result<ReadOnlyProvisioning, StoreError> {
    let resolved =
        eden_container::resolve_container_path(root).map_err(container_err("resolve"))?;
    // A session serving this container on demand is the
    // chain, whatever the container holds yet; a named archive still wins.
    if game_dat.is_none()
        && let Some(source) = on_demand_for(&resolved)
    {
        tracing::info!(
            source = source.name(),
            "on-demand asset chain, the session's writer"
        );
        return Ok(ReadOnlyProvisioning {
            source,
            container: None,
        });
    }

    let (container, source): (Option<Arc<Container>>, Arc<dyn AssetSource>) = match game_dat {
        // With no archive the container is required, so its absence is
        // reported as the open failure it is rather than as an empty chain.
        None => {
            let (container, local) = open_container_arm(&resolved)?;
            (Some(container), local)
        }
        Some(path) => {
            let mut legacy: Arc<dyn AssetSource> = Arc::new(LegacyArchiveSource::open(path)?);
            if let Some(behind) = on_demand_for(path) {
                let archive = legacy;
                legacy = Arc::new(BehindArchive { archive, behind });
            }
            if resolved.join("SUPERBLOCK").exists() {
                match open_container_arm(&resolved) {
                    Ok((container, local)) => {
                        let both: Arc<dyn AssetSource> =
                            Arc::new(CompositeSource::new(vec![local, legacy]));
                        (Some(container), both)
                    }
                    Err(error) => match unusable_container(&error) {
                        Some(reason) => {
                            warn_container_skipped(reason, &error);
                            (None, legacy)
                        }
                        None => return Err(error),
                    },
                }
            } else {
                (None, legacy)
            }
        }
    };
    tracing::info!(
        source = source.name(),
        container = container.is_some(),
        archive = game_dat.is_some(),
        "local asset chain assembled, no network"
    );
    Ok(ReadOnlyProvisioning { source, container })
}

/// The dependency table `container`'s provisioning record names.
///
/// # Errors
///
/// [`StoreError::ProvisioningRecord`] if there is no record, it will not
/// read, or it will not parse.
pub(crate) fn recorded_depend_table(container: &Container) -> Result<AssetId, StoreError> {
    const ORIGIN: &str = "local-container";
    if !container.contains(crate::PROVISIONING_RECORD_ID) {
        return Err(StoreError::ProvisioningRecord {
            origin: ORIGIN,
            error: None,
        });
    }
    let bytes = container
        .read(crate::PROVISIONING_RECORD_ID)
        .map_err(|error| StoreError::Container {
            origin: ORIGIN,
            error,
        })?;
    crate::ProvisioningRecord::parse(&bytes)
        .map(crate::ProvisioningRecord::depend_table_id)
        .map_err(|error| StoreError::ProvisioningRecord {
            origin: ORIGIN,
            error: Some(error),
        })
}

/// The container arm of [`bootstrap_container_then_legacy`]: the container at
/// `resolved`, read by baseId through the table its provisioning record
/// names. Only this arm converts: The archive is already converted
/// (`DependConvertingSource`).
///
/// Every setup fault of the arm is raised here, so [`archive_unless_container`]
/// asks this same function and the two cannot disagree about which container
/// is skipped.
fn open_container_arm(
    resolved: &Path,
) -> Result<(Arc<Container>, Arc<dyn AssetSource>), StoreError> {
    let container = Container::open(resolved).map_err(container_err("open"))?;
    let table = recorded_depend_table(&container)?;
    let pool = Arc::new(IoPool::default_for_reads());
    let raw: Arc<dyn AssetSource> =
        Arc::new(LocalContainerSource::new(Arc::clone(&container), pool));
    let local: Arc<dyn AssetSource> =
        Arc::new(DependConvertingSource::open(&container, table, raw)?);
    Ok((container, local))
}

/// Why [`bootstrap_container_then_legacy`] reads a named archive alone over a
/// container that is there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Unusable {
    /// No provisioning record, or one that will not parse: an older Eden made
    /// it.
    OlderEden,
    /// A format version this build does not read.
    UnsupportedVersion,
    /// It will not open, its record will not read, or its recorded table is
    /// missing or will not parse.
    Corrupt,
}

/// Whether a container whose arm failed with `error` is skipped for a named
/// archive, and why. `None` keeps the error.
///
/// **Kept as errors:** [`ContainerError::GenerationChurn`](eden_container::ContainerError::GenerationChurn)
/// (a writer checkpointing faster than a read; the container is sound and
/// opens once it pauses), a refused location (raised by `resolve` before
/// this), and every variant the arm cannot produce.
fn unusable_container(error: &StoreError) -> Option<Unusable> {
    use eden_container::ContainerError;
    match error {
        StoreError::ProvisioningRecord { .. } => Some(Unusable::OlderEden),
        StoreError::Container {
            error: ContainerError::Format(format),
            ..
        } if is_another_version(format) => Some(Unusable::UnsupportedVersion),
        StoreError::Container {
            error: ContainerError::Format(_) | ContainerError::Offset(_) | ContainerError::Io { .. },
            ..
        }
        | StoreError::DependTable { .. } => Some(Unusable::Corrupt),
        _ => None,
    }
}

/// A container from another format version: refused in full at open, by
/// the superblock (a slot that passed its checksum and names
/// another version) or by the index or segment header.
const fn is_another_version(error: &eden_container::FormatError) -> bool {
    use eden_container::{FormatError, SlotRejection};
    matches!(
        error,
        FormatError::UnsupportedVersion { .. }
            | FormatError::NoValidSuperblock {
                slot0: SlotRejection::UnsupportedVersion,
                ..
            }
            | FormatError::NoValidSuperblock {
                slot1: SlotRejection::UnsupportedVersion,
                ..
            }
    )
}

/// The one warning a skipped container gets: the reason and the remedy.
///
/// No path: nothing above DEBUG names one. `StoreError`'s `Display` carries
/// none (`container error in open`); its `Debug`, which can (an `Io` variant's
/// file), goes to DEBUG.
fn warn_container_skipped(reason: Unusable, error: &StoreError) {
    match reason {
        Unusable::OlderEden => tracing::warn!(
            code = "EDEN-5105",
            reason = "older-eden",
            %error,
            "the container was made by an older Eden (no usable provisioning record); reading \
             Gw.dat alone. It is left as it is: backfill its record with the \
             record_depend_table example, or convert it again"
        ),
        Unusable::UnsupportedVersion => tracing::warn!(
            code = "EDEN-5105",
            reason = "unsupported-version",
            %error,
            "the container's format version is not one this Eden reads; reading Gw.dat alone. \
             It is left as it is: update Eden, choose another container, or convert Gw.dat \
             again into a new one"
        ),
        Unusable::Corrupt => tracing::warn!(
            code = "EDEN-5105",
            reason = "corrupt",
            %error,
            "the container is damaged (it will not open, its provisioning record will not \
             read, or its recorded dependency table is missing or will not parse); reading \
             Gw.dat alone. It is left as it is: convert Gw.dat again into a new container, or \
             remove this one"
        ),
    }
    tracing::debug!(?error, "the container skipped for Gw.dat, in full");
}

/// Writes a provisioning record naming `depend_table` into the container at
/// `root`, **offline**: the backfill for a container `-image` built before the
/// record existed ([`crate::provisioning_record`]).
///
/// An explicit admin path, run through the `record_depend_table` example. It
/// takes the container's writer, so it refuses while another process (a
/// running `-image`) holds it. It checks that `depend_table` is in the
/// container and parses as a dependency table before writing, so a wrong id
/// cannot be recorded, and it closes the writer cleanly.
///
/// `latest_exe` is recorded as given; it is informational, and `0` means not
/// known.
///
/// # Errors
///
/// - [`StoreError::Container`] if the container will not open or its writer
///   is held.
/// - [`StoreError::DependTable`] if `depend_table` is not in the container or
///   does not parse as a table.
pub fn backfill_provisioning_record(
    root: &Path,
    depend_table: u32,
    latest_exe: u32,
) -> Result<(), StoreError> {
    let container = Container::open(root).map_err(container_err("open"))?;
    record_checked_table(&container, depend_table, latest_exe, "backfill", None)
}

/// Records `writer` over `prior` as the container's origin
/// ([`DataOrigin::after`]).
fn put_origin(
    store: &LocalContainerStore,
    prior: Option<DataOrigin>,
    writer: DataOrigin,
) -> Result<(), StoreError> {
    let origin = DataOrigin::after(prior, writer);
    crate::pool::block_on(store.put(
        crate::PROVISIONING_ORIGIN_ID,
        Arc::from(&origin.to_bytes()[..]),
    ))
}

/// The origin `container` records; `None` when it records none or an
/// unreadable one (unknown, not refused).
fn origin_of(container: &Container) -> Option<DataOrigin> {
    let id = crate::PROVISIONING_ORIGIN_ID;
    container
        .contains(id)
        .then(|| container.read(id).ok())
        .flatten()
        .and_then(|bytes| DataOrigin::parse(&bytes))
}

/// The download state the container at `root` records
/// ([`crate::DownloadState`]): `None` when there is no container, it will not open, or it
/// records none (never downloaded, or downloaded before the record existed).
#[must_use]
pub fn recorded_download(root: &Path) -> Option<crate::DownloadState> {
    if !root.join("SUPERBLOCK").exists() {
        return None;
    }
    let container = Container::open(root).ok()?;
    let id = crate::PROVISIONING_DOWNLOAD_ID;
    container
        .contains(id)
        .then(|| container.read(id).ok())
        .flatten()
        .and_then(|bytes| crate::DownloadState::parse(&bytes))
}

/// The origin the container at `root` records (for the launcher and Options):
/// `None` when there is no container, it will not open, or it records none
/// (made before the record existed).
#[must_use]
pub fn recorded_origin(root: &Path) -> Option<DataOrigin> {
    if !root.join("SUPERBLOCK").exists() {
        return None;
    }
    Container::open(root).ok().and_then(|c| origin_of(&c))
}

/// The write [`backfill_provisioning_record`] and the port
/// ([`crate::port_legacy_archive`]) share: check that `depend_table` is in
/// `container` and parses as a table, then record it and `latest_exe` under
/// [`crate::PROVISIONING_RECORD_ID`] through the container's writer, closed
/// cleanly on both paths. `origin` names the caller in a
/// [`StoreError::DependTable`].
///
/// # Errors
///
/// As [`backfill_provisioning_record`], minus the open.
pub(crate) fn record_checked_table(
    container: &Arc<Container>,
    depend_table: u32,
    latest_exe: u32,
    origin: &'static str,
    writer: Option<DataOrigin>,
) -> Result<(), StoreError> {
    let table = AssetId::from_raw(u64::from(depend_table));
    let unusable = |error| StoreError::DependTable {
        origin,
        table: Some(table),
        error,
    };
    let bytes = container.read(table).map_err(|_| unusable(None))?;
    crate::depend::conversions(&bytes).map_err(|error| unusable(Some(error)))?;

    let store = LocalContainerStore::new(container, Arc::new(IoPool::default_for_reads()))?;
    let record = crate::ProvisioningRecord {
        depend_table,
        latest_exe,
    };
    let written = crate::pool::block_on(store.put(
        crate::PROVISIONING_RECORD_ID,
        Arc::from(&record.to_bytes()[..]),
    ))
    .and_then(|()| match writer {
        Some(writer) => put_origin(&store, origin_of(container), writer),
        None => Ok(()),
    });
    // Closed on both paths: a failed write must not leave the container
    // marked unclean on top of it.
    let closed = store.close();
    written?;
    closed
}

/// [`bootstrap_read_only`], falling back to [`bootstrap_network_only`] when
/// there is **no container at `root` to open**.
///
/// **The test for "no container" is the same one [`bootstrap_with_transport`]
/// uses to decide whether to create one** — `SUPERBLOCK` is absent — and it is
/// the same test deliberately: the two functions must agree about what an
/// absent container is, or one of them creates what the other fell back from.
///
/// A container that exists and will not open is still an error. That
/// distinction is the whole point: falling back on *any* failure would turn a
/// corrupt container into a silent decision to download several gigabytes.
///
/// **What the predicate does not discriminate, stated because the obvious
/// reading is too generous.** `Path::exists()` is `fs::metadata(..).is_ok()`,
/// so *absent* here means *no readable `SUPERBLOCK`*, and at least four inputs
/// look identical to an empty directory and fall back silently:
///
/// * **A `%LOCALAPPDATA%` pointing somewhere unexpected** — the misconfigured
///   location is precisely the one with no `SUPERBLOCK` in it, so the design
///   does not prevent this case.
/// * **A container whose creation was interrupted.** `Container::create` writes
///   the heap segment, then the index snapshot, then the index log, and
///   `SUPERBLOCK` **last**. Kill an `-image` run in its first second and what is
///   left is a half-built container that [`bootstrap_with_transport`] recovers
///   — `create` is idempotent over the tree — and that this function downgrades
///   to the wire. **The two agree on the predicate and diverge on the
///   consequence.**
/// * **A directory Eden cannot read.** A permission error is `false`, not an
///   error, so an unreadable container is indistinguishable from an absent one.
/// * **A `--container` path that resolves to a regular file.**
///
/// The fallback is still the right policy — `is_network_only()` and
/// `eden-cli`'s banner mean nothing is hidden from a developer at a terminal —
/// but it is a policy about an unreadable `SUPERBLOCK`, not a guard against
/// misconfiguration.
///
/// # Errors
///
/// As [`bootstrap_read_only`]. A path that cannot be resolved is still refused
/// — an unusable location is not the same as an empty one.
pub fn bootstrap_read_only_or_network(
    root: Option<&Path>,
) -> Result<ReadOnlyProvisioning, StoreError> {
    let transport = TcpTransport::on_current_runtime().map_err(|error| StoreError::Network {
        origin: "bootstrap",
        error,
    })?;
    bootstrap_read_only_or_network_with_transport(root, Arc::new(transport))
}

/// [`bootstrap_read_only_or_network`], with the transport supplied.
///
/// The seam the offline tests use — and the reason the runtime is acquired in
/// the caller above rather than inside whichever branch is taken: a function
/// that needed a runtime on one path and not the other would pass a test that
/// took the container branch and fail in the field on the other.
///
/// # Errors
///
/// As [`bootstrap_read_only_or_network`], minus the runtime.
pub fn bootstrap_read_only_or_network_with_transport(
    root: Option<&Path>,
    transport: Arc<dyn FileTransport>,
) -> Result<ReadOnlyProvisioning, StoreError> {
    let resolved =
        eden_container::resolve_container_path(root).map_err(container_err("resolve"))?;
    if resolved.join("SUPERBLOCK").exists() {
        return bootstrap_read_only_with_transport(Some(&resolved), transport);
    }
    Ok(bootstrap_network_only_with_transport(transport))
}

/// The archive to put behind Eden's container in
/// [`bootstrap_container_then_legacy`]: `None` when the container at `root` is
/// there, so it serves alone (a retail client holding
/// `game_dat` cannot fail the chain), else `game_dat` (Eden runs with either
/// where it can).
///
/// A container the chain skips for the archive counts as not there, so
/// `game_dat` stays behind it: one an older Eden made (no usable provisioning
/// record), one of an unsupported format version, or a corrupt one. Telling that is the chain's
/// own container arm, run and dropped: the container opened (a read of its index), its 16-byte record read, and its
/// recorded table read and parsed. It writes nothing and warns nothing; the
/// chain that follows warns once.
#[must_use]
pub fn archive_unless_container<'a>(
    root: Option<&Path>,
    game_dat: Option<&'a Path>,
) -> Option<&'a Path> {
    let Ok(resolved) = eden_container::resolve_container_path(root) else {
        return game_dat;
    };
    if !resolved.join("SUPERBLOCK").exists() {
        return game_dat;
    }
    match open_container_arm(&resolved) {
        Ok(_) => None,
        Err(error) => unusable_container(&error).and(game_dat),
    }
}

/// Names which container operation failed, so `origin` is not a lie.
fn container_err(origin: &'static str) -> impl Fn(eden_container::ContainerError) -> StoreError {
    move |error| StoreError::Container { origin, error }
}

#[cfg(test)]
mod tests;
