use super::{
    archive_unless_container, bootstrap_network_only_with_transport,
    bootstrap_read_only_or_network_with_transport, bootstrap_read_only_with_transport,
    bootstrap_with_transport,
};
use crate::asset::FetchRequest;
use crate::net::tests::{Answer, FakeService, decoded_plain};
use crate::pool::block_on;
use eden_core::AssetId;
use eden_network::error::NetworkError;
use eden_network::transport::{
    BoxFuture, ConnectionId, FileTransport, NetAddress, SocketNotifySink,
};
use std::sync::Arc;

/// A transport that opens nothing. Tests never touch
/// the network, and this chain must be assemblable without one.
#[derive(Debug)]
struct DeadTransport;

impl FileTransport for DeadTransport {
    fn connect(
        &self,
        addr: NetAddress,
        _notify: Arc<dyn SocketNotifySink>,
    ) -> BoxFuture<'_, Result<ConnectionId, NetworkError>> {
        Box::pin(async move {
            Err(NetworkError::ConnectFailed {
                host: addr.host,
                port: addr.port,
                source: std::io::Error::from(std::io::ErrorKind::ConnectionRefused),
            })
        })
    }

    fn send(&self, conn: ConnectionId, _bytes: &[u8]) -> Result<(), NetworkError> {
        Err(NetworkError::NotConnected { id: conn.get() })
    }

    fn disconnect(&self, _conn: ConnectionId) {}

    fn set_nagling(&self, _conn: ConnectionId, _on: bool) {}
}

fn scratch() -> std::path::PathBuf {
    // The clock alone is not unique: two tests running side by side can read
    // the same tick and then share one root, where a container create finds
    // the other's files (`Container::create` refuses existing ones).
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut p = std::env::temp_dir();
    p.push(format!(
        "eden-bootstrap-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    p
}

/// A test cannot mint a `LiveDial` (libtest refuses the live-dial flag), so the
/// permitted form is pinned by its signature: it takes the permit by
/// reference and nothing that could stand in for one.
#[test]
fn the_permitted_bootstrap_takes_the_owners_permit_and_nothing_else() {
    let live: fn(
        Option<&std::path::Path>,
        &eden_network::transport::dial::LiveDial,
    ) -> Result<super::Provisioning, crate::error::StoreError> = super::bootstrap_live;
    let _ = live;
}

/// The network-only chain has no container and names the file service as its
/// source. Fails on a `CompositeSource` of one, or a chain that reports a
/// container it does not have.
#[test]
fn the_network_only_chain_has_no_container_and_names_the_service() {
    let built = bootstrap_network_only_with_transport(Arc::new(DeadTransport));
    assert!(built.is_network_only());
    assert_eq!(built.source().name(), "arenanet");
    // Nothing local can advance, and the answer is `false` rather than an
    // error: there is no container whose generation could have moved.
    assert!(!built.refresh().expect("a chain with no container"));
}

/// Only an absent container falls back to the file service; one that exists and
/// will not open is an error, not a silent decision to download gigabytes. "No
/// container" is the missing `SUPERBLOCK`, the test
/// `bootstrap_with_transport` uses to decide whether to create one.
#[test]
fn only_an_absent_container_falls_back_to_the_wire() {
    let empty = scratch();
    std::fs::create_dir_all(&empty).expect("a scratch directory");
    let built =
        bootstrap_read_only_or_network_with_transport(Some(&empty), Arc::new(DeadTransport))
            .expect("an empty directory is not a fault");
    assert!(
        built.is_network_only(),
        "nothing to open, so serve the wire"
    );
    drop(built);
    drop(std::fs::remove_dir_all(&empty));

    // And the other half: a real container is opened, not bypassed.
    let real = scratch();
    let writer = bootstrap_with_transport(Some(&real), Arc::new(DeadTransport))
        .expect("a fresh container is created");
    drop(writer);
    let built = bootstrap_read_only_or_network_with_transport(Some(&real), Arc::new(DeadTransport))
        .expect("the container that is there opens");
    assert!(
        !built.is_network_only(),
        "a container that exists must be used, not downloaded past"
    );
    assert_eq!(built.source().name(), "composite");
    drop(built);
    drop(std::fs::remove_dir_all(&real));

    // A container that exists and will not open. Without this case, a fallback
    // on any `Container::open` error passes the two above.
    let broken = scratch();
    drop(bootstrap_with_transport(
        Some(&broken),
        Arc::new(DeadTransport),
    ));
    std::fs::write(broken.join("SUPERBLOCK"), b"not a superblock")
        .expect("the superblock is clobbered in place");
    let error =
        bootstrap_read_only_or_network_with_transport(Some(&broken), Arc::new(DeadTransport))
            .expect_err("a container that will not open is a fault, not a download");
    // `origin` is the discriminating half: it separates *refused to open*
    // from *refused to resolve*, and only the first is this test's subject.
    assert!(
        matches!(error, crate::StoreError::Container { origin: "open", .. }),
        "{error:?}"
    );
    drop(std::fs::remove_dir_all(&broken));
}

/// A container miss becomes a download, a write-back, and then a local hit,
/// over the chain `bootstrap` composes.
///
/// The double is a [`FileTransport`], so the real driver thread, `FileSession`
/// and wire framing are inside the path. `tests/provisioning.rs` covers
/// miss-then-fetch over a hand-built chain.
#[test]
fn an_asset_the_container_lacks_is_downloaded_written_back_and_then_served_locally() {
    let root = scratch();
    let service = FakeService::serving(Answer::Good);
    let transport: Arc<dyn FileTransport> = Arc::<FakeService>::clone(&service);
    let built = bootstrap_with_transport(Some(&root), transport).expect("a fresh container");
    let id = AssetId::from_raw(0x5f0af);
    let served = decoded_plain();

    // The premise: nothing is held, and the chain says so without
    // claiming to know the service cannot serve it.
    assert_eq!(
        built.source().probe(id),
        crate::asset::Presence::Unknown,
        "the container is empty, so this is the miss the fetch below starts from"
    );

    let first = block_on(built.source().fetch(FetchRequest::one_off(id)))
        .expect("a miss falls through to the file service");
    assert_eq!(&*first.bytes, served.as_slice());
    assert!(
        matches!(first.provenance, crate::asset::Provenance::Network { .. }),
        "the miss really did reach the wire; got {:?}",
        first.provenance
    );
    assert_eq!(
        first.verification,
        crate::asset::Verification::SelfAttested,
        "a peer-supplied CRC is not verification"
    );
    assert_eq!(service.requests_for(0x5f0af), 1);

    // The write-back happened before the asset was returned, so the local
    // half can already answer.
    assert_eq!(
        built.source().probe(id),
        crate::asset::Presence::Present,
        "`probe` is what a loader asks before deciding to fetch at all"
    );
    let second = block_on(built.source().fetch(FetchRequest::one_off(id)))
        .expect("the container now holds it");
    assert_eq!(&*second.bytes, served.as_slice(), "byte-exact round trip");
    assert!(
        matches!(
            second.provenance,
            crate::asset::Provenance::LocalContainer { .. }
        ),
        "the second read must not come from the network; got {:?}",
        second.provenance
    );
    assert_eq!(
        service.requests_for(0x5f0af),
        1,
        "the whole point of the write-back: the service was asked once"
    );

    // "Written back" means it survives the process, not just the run.
    drop(built);
    let reopened = eden_container::Container::open(&root).expect("reopen");
    assert_eq!(reopened.read(id).expect("read after reopen"), served);
    drop(reopened);
    drop(std::fs::remove_dir_all(&root));
}

/// A second process loads on demand while another holds the container's writer.
///
/// Each chain has its own fake service, so requests are counted per chain. In
/// order: the reader fetches, then fetches again because it persists nothing;
/// the writer lands the same asset; the reader still downloads, because its
/// index was read at open; after [`ReadOnlyProvisioning::refresh`] it reads
/// from disk.
#[test]
fn a_reader_loads_on_demand_beside_a_writer_and_picks_up_what_the_writer_lands() {
    let root = scratch();
    let id = AssetId::from_raw(0x5f0af);
    let served = decoded_plain();

    // The writer: stands in for the running `-image`.
    let writer_service = FakeService::serving(Answer::Good);
    let writer_transport: Arc<dyn FileTransport> = Arc::<FakeService>::clone(&writer_service);
    let writer = bootstrap_with_transport(Some(&root), writer_transport)
        .expect("the writer creates and holds the container");

    // The reader: stands in for a session loading beside it. This is the
    // call that could not be made before.
    let reader_service = FakeService::serving(Answer::Good);
    let reader_transport: Arc<dyn FileTransport> = Arc::<FakeService>::clone(&reader_service);
    let reader = bootstrap_read_only_with_transport(Some(&root), reader_transport)
        .expect("a reader must not need the writer");

    // (1) A miss reaches the file service and is served.
    let first = block_on(reader.source().fetch(FetchRequest::one_off(id)))
        .expect("the reader's miss falls through to the service");
    assert_eq!(&*first.bytes, served.as_slice());
    assert!(
        matches!(first.provenance, crate::asset::Provenance::Network { .. }),
        "got {:?}",
        first.provenance
    );
    assert_eq!(reader_service.requests_for(0x5f0af), 1);

    // (2) And it costs the same again, because a reader persists nothing.
    // This is the price of the shape, asserted rather than described.
    let repeat = block_on(reader.source().fetch(FetchRequest::one_off(id))).expect("served again");
    assert!(
        matches!(repeat.provenance, crate::asset::Provenance::Network { .. }),
        "a reader has no writer, so nothing was kept; got {:?}",
        repeat.provenance
    );
    assert_eq!(
        reader_service.requests_for(0x5f0af),
        2,
        "the same miss downloads again: what a reader process cannot fix"
    );

    // (3) The writer lands it, exactly as `-image` would.
    let landed = block_on(writer.source().fetch(FetchRequest::one_off(id)))
        .expect("the writer's chain persists");
    assert_eq!(&*landed.bytes, served.as_slice());
    assert_eq!(writer_service.requests_for(0x5f0af), 1);

    // (4) The reader still cannot see it: its index was read at open.
    let stale = block_on(reader.source().fetch(FetchRequest::one_off(id)))
        .expect("served from the wire again");
    assert!(
        matches!(stale.provenance, crate::asset::Provenance::Network { .. }),
        "a snapshot index cannot see another process's commit; got {:?}",
        stale.provenance
    );
    assert_eq!(reader_service.requests_for(0x5f0af), 3);

    // And now it can.
    assert!(reader.refresh().expect("refresh"), "the writer committed");
    let local = block_on(reader.source().fetch(FetchRequest::one_off(id)))
        .expect("from the container this time");
    assert_eq!(
        &*local.bytes,
        served.as_slice(),
        "byte-exact across processes"
    );
    assert!(
        matches!(
            local.provenance,
            crate::asset::Provenance::LocalContainer { .. }
        ),
        "got {:?}",
        local.provenance
    );
    assert_eq!(
        local.verification,
        crate::asset::Verification::Independent,
        "read back through the container's own digest, not the peer's CRC"
    );
    assert_eq!(
        reader_service.requests_for(0x5f0af),
        3,
        "the whole point of the refresh: the service was not asked a fourth time"
    );

    drop(reader);
    drop(writer);
    drop(std::fs::remove_dir_all(&root));
}

/// A download's announcement records `service-stream0`, a
/// port's write over it makes `mixed`, and a container no writer marked
/// reads as unknown.
///
/// Fails with the origin write dropped from `record_announcement` (first
/// assert: `None`) or a port that overwrites instead of merging.
#[test]
fn data_download_origin_is_stream0_then_mixed_after_a_port() {
    use super::{DataOrigin, origin_of, put_origin, recorded_origin};
    let root = scratch();
    let service = FakeService::serving(Answer::Good);
    let transport: Arc<dyn FileTransport> = Arc::<FakeService>::clone(&service);
    let built = bootstrap_with_transport(Some(&root), transport).expect("a fresh container");
    built.close().expect("close");
    assert_eq!(recorded_origin(&root), None, "no writer marked it");

    let transport: Arc<dyn FileTransport> = service;
    let built = bootstrap_with_transport(Some(&root), transport).expect("reopened");
    built
        .record_announcement(crate::ServerIds {
            manifest_id: 0,
            latest_exe_id: 7,
            depend_table_id: 9,
        })
        .expect("recorded");
    built.close().expect("close");
    assert_eq!(recorded_origin(&root), Some(DataOrigin::ServiceStream0));

    let container = eden_container::Container::open(&root).expect("open");
    let store = crate::local::LocalContainerStore::new(
        &container,
        Arc::new(crate::pool::IoPool::default_for_reads()),
    )
    .expect("the writer");
    put_origin(&store, origin_of(&container), DataOrigin::IngestHead).expect("ported");
    store.close().expect("close");
    drop(container);
    assert_eq!(recorded_origin(&root), Some(DataOrigin::Mixed));
    drop(std::fs::remove_dir_all(&root));
}

/// A completed run that closes leaves the container clean, with what it fetched
/// still there.
///
/// Fails on a `close` that drops the writer instead of calling
/// `ContainerWriter::close`: the superblock keeps `clean_shutdown = false`.
#[test]
fn a_completed_run_that_closes_reopens_clean() {
    let root = scratch();
    let service = FakeService::serving(Answer::Good);
    let transport: Arc<dyn FileTransport> = Arc::<FakeService>::clone(&service);
    let built = bootstrap_with_transport(Some(&root), transport).expect("a fresh container");
    let id = AssetId::from_raw(0x5f0af);
    block_on(built.source().fetch(FetchRequest::one_off(id))).expect("fetched and kept");
    built.checkpoint().expect("checkpoint");
    built.close().expect("close");

    let reopened = eden_container::Container::open(&root).expect("reopen");
    assert!(
        !reopened.recovery().unclean_shutdown,
        "a run that closed must not read back as a crash: {:?}",
        reopened.recovery()
    );
    assert_eq!(reopened.read(id).expect("kept"), decoded_plain());
    drop(reopened);
    drop(std::fs::remove_dir_all(&root));
}

/// An interrupted run that closes is clean too: `-image` closes on its
/// cancelled path, where a batch is abandoned mid-flight.
///
/// Fails if the close depends on the batch finishing, or if a fetch still in
/// flight can write after it.
#[test]
fn an_interrupted_run_that_closes_reopens_clean() {
    let root = scratch();
    let service = FakeService::serving(Answer::Good);
    let transport: Arc<dyn FileTransport> = Arc::<FakeService>::clone(&service);
    let built = bootstrap_with_transport(Some(&root), transport).expect("a fresh container");
    let ids: Vec<AssetId> = [0x5f0af, 0x5f0b0, 0x5f0b1]
        .into_iter()
        .map(AssetId::from_raw)
        .collect();
    // One asset is committed first, so the close follows real work -- the
    // stronger shape than a cancel with nothing written.
    block_on(
        built
            .source()
            .fetch(FetchRequest::one_off(AssetId::from_raw(0x5f0ae))),
    )
    .expect("fetched and kept");
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    // Then a batch cancelled before anything is read: its own cancellation.
    drop(receive);
    block_on(built.source().fetch_many(ids, send));
    built.close().expect("close");

    let reopened = eden_container::Container::open(&root).expect("reopen");
    assert!(
        !reopened.recovery().unclean_shutdown,
        "{:?}",
        reopened.recovery()
    );
    assert!(
        reopened.contains(AssetId::from_raw(0x5f0ae)),
        "the committed asset survives the close"
    );
    drop(reopened);
    drop(std::fs::remove_dir_all(&root));
}

/// A writer that is only dropped reads back unclean, so the two tests above
/// cannot pass against a container that never records the flag.
#[test]
fn a_run_that_is_only_dropped_reopens_unclean() {
    let root = scratch();
    let service = FakeService::serving(Answer::Good);
    let transport: Arc<dyn FileTransport> = Arc::<FakeService>::clone(&service);
    let built = bootstrap_with_transport(Some(&root), transport).expect("a fresh container");
    block_on(
        built
            .source()
            .fetch(FetchRequest::one_off(AssetId::from_raw(0x5f0af))),
    )
    .expect("fetched and kept");
    built.checkpoint().expect("checkpoint");
    drop(built);

    let reopened = eden_container::Container::open(&root).expect("reopen");
    assert!(
        reopened.recovery().unclean_shutdown,
        "a dropped writer must read back unclean"
    );
    drop(reopened);
    drop(std::fs::remove_dir_all(&root));
}

/// Every run records the table it was announced, and the latest run wins.
///
/// Fails on a record written once and never updated: a resumed image after a
/// service update would keep converting through the old table.
#[test]
fn each_run_records_its_announcement_and_the_latest_wins() {
    let root = scratch();
    let built =
        bootstrap_with_transport(Some(&root), Arc::new(DeadTransport)).expect("a fresh container");
    for (table, exe) in [(389_284, 389_285), (389_602, 389_603)] {
        built
            .record_announcement(crate::ServerIds {
                manifest_id: 0,
                latest_exe_id: exe,
                depend_table_id: table,
            })
            .expect("recorded");
    }
    built.close().expect("close");

    let reopened = eden_container::Container::open(&root).expect("reopen");
    let bytes = reopened
        .read(crate::PROVISIONING_RECORD_ID)
        .expect("the record is held");
    assert_eq!(
        crate::ProvisioningRecord::parse(&bytes),
        Ok(crate::ProvisioningRecord {
            depend_table: 389_602,
            latest_exe: 389_603,
        })
    );
    drop(reopened);
    drop(std::fs::remove_dir_all(&root));
}

/// A survey provisions the announced executable: the exe id arrives in the
/// announcement and the dependency table never names it.
///
/// Fails on a survey that takes only the table's ids, and on a chain that
/// fetches the exe but does not write it back.
#[test]
fn the_announced_executable_is_provisioned_into_the_container() {
    let root = scratch();
    let service = FakeService::serving(Answer::Good);
    let transport: Arc<dyn FileTransport> = Arc::<FakeService>::clone(&service);
    let built = bootstrap_with_transport(Some(&root), transport).expect("a fresh container");
    let ids = built
        .server_ids(std::time::Duration::from_secs(10))
        .expect("the fake service announces");
    let exe = ids.latest_exe().expect("the announcement names an exe");
    assert_eq!(exe, AssetId::from_raw(0x20), "the fake's `+0x0C` exe id");

    let fetched =
        block_on(built.source().fetch(FetchRequest::one_off(exe))).expect("the exe is served");
    assert_eq!(&*fetched.bytes, decoded_plain().as_slice());
    // The fake announces no table (`+0x08` is 0); a real survey records
    // only after its table parses, so give the record one.
    built
        .record_announcement(crate::ServerIds {
            depend_table_id: 0x30,
            ..ids
        })
        .expect("recorded");
    built.close().expect("close");

    let reopened = eden_container::Container::open(&root).expect("reopen");
    assert_eq!(reopened.read(exe).expect("held"), decoded_plain());
    let record = crate::ProvisioningRecord::parse(
        &reopened
            .read(crate::PROVISIONING_RECORD_ID)
            .expect("record"),
    )
    .expect("parses");
    assert_eq!(record.latest_exe, 0x20, "the record names the exe it holds");
    assert_eq!(service.requests_for(0x20), 1);
    drop(reopened);
    drop(std::fs::remove_dir_all(&root));

    // An announcement with no exe asks for nothing, least of all file 0.
    let none = crate::ServerIds {
        manifest_id: 1,
        latest_exe_id: 0,
        depend_table_id: 2,
    };
    assert_eq!(none.latest_exe(), None);
}

/// The reserved record id never reaches the file service. It is wider than any
/// file id, so `NetworkSource` refuses it with `NotFound` before connecting.
///
/// Fails on a narrowing `as u32` anywhere on the network path, which would
/// request file id 1.
#[test]
fn the_reserved_record_id_is_never_requested_from_the_service() {
    use crate::source::AssetSource;
    let service = FakeService::serving(Answer::Good);
    let transport: Arc<dyn FileTransport> = Arc::<FakeService>::clone(&service);
    let network = crate::NetworkSource::new(transport);
    let error = block_on(network.fetch(FetchRequest::one_off(crate::PROVISIONING_RECORD_ID)))
        .expect_err("not a file id");
    assert!(
        matches!(error, crate::StoreError::NotFound { .. }),
        "{error:?}"
    );
    assert_eq!(service.connects(), 0, "nothing was connected for it");
    assert_eq!(
        service.requests_for(1),
        0,
        "and its low 32 bits were not asked for"
    );
}

/// Either source: the archive only stands in for a missing container, or
/// one the chain skips.
#[test]
fn the_archive_goes_behind_a_missing_container_only() {
    let root = scratch();
    let archive = std::path::Path::new("Gw.dat");
    assert_eq!(
        archive_unless_container(Some(&root), Some(archive)),
        Some(archive),
        "no container: the archive serves"
    );
    std::fs::create_dir_all(&root).expect("root");
    std::fs::write(root.join("SUPERBLOCK"), b"").expect("superblock");
    // An empty `SUPERBLOCK` is a corrupt container, which the chain skips for
    // the archive, so the archive stays behind it. A usable container serving
    // alone is `tests/container_then_legacy.rs`'s `recorded` case.
    assert_eq!(
        archive_unless_container(Some(&root), Some(archive)),
        Some(archive),
        "a corrupt container: the archive stays behind it"
    );
    assert_eq!(archive_unless_container(Some(&root), None), None);
    drop(std::fs::remove_dir_all(&root));
}

/// A reader does not invent a container that is not there.
#[test]
fn a_read_only_chain_over_nothing_is_an_error_rather_than_an_empty_container() {
    let root = scratch();
    let service = FakeService::serving(Answer::Good);
    let transport: Arc<dyn FileTransport> = Arc::<FakeService>::clone(&service);
    let built = bootstrap_read_only_with_transport(Some(&root), transport);
    assert!(
        built.is_err(),
        "creating the container is the writer's act, not a reader's"
    );
    assert!(
        !root.join("SUPERBLOCK").exists(),
        "and nothing was left behind"
    );
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn a_second_bootstrap_over_the_same_container_is_refused() {
    // The writer is single by type, and the chain holds it for its life.
    let root = scratch();
    let first = bootstrap_with_transport(Some(&root), Arc::new(DeadTransport)).expect("first");
    let second = bootstrap_with_transport(Some(&root), Arc::new(DeadTransport));
    assert!(
        second.is_err(),
        "two writers over one container must not both exist"
    );
    drop(first);
    drop(std::fs::remove_dir_all(&root));
}

/// A scripted file service, by fileId: the dependency
/// table and one file, and the ids it was asked for.
#[derive(Debug, Default)]
struct Upstream {
    asked: std::sync::Mutex<Vec<u64>>,
}

/// The table's id, the file's baseId and the fileId it converts to.
const TABLE: u64 = 50;
const BASE: u32 = 100;
const FILE: u32 = 200;

impl crate::source::AssetSource for Upstream {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn fetch(
        &self,
        req: FetchRequest,
    ) -> crate::source::BoxFuture<'_, Result<crate::Asset, crate::StoreError>> {
        Box::pin(async move {
            let raw = req.id.raw();
            self.asked
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(raw);
            // The table: a zero header, then `[fileId, baseId, 0]`.
            let bytes: Vec<u8> = if raw == TABLE {
                [0, FILE, BASE, 0]
                    .iter()
                    .flat_map(|w| w.to_le_bytes())
                    .collect()
            } else if raw == u64::from(FILE) {
                b"the file".to_vec()
            } else {
                return Err(crate::StoreError::NotFound {
                    id: req.id,
                    origin: "scripted",
                });
            };
            Ok(crate::Asset {
                id: req.id,
                bytes: Arc::from(bytes.into_boxed_slice()),
                provenance: crate::Provenance::Fixture,
                verification: crate::Verification::Unchecked,
            })
        })
    }

    fn probe(&self, _id: AssetId) -> crate::Presence {
        crate::Presence::Unknown
    }

    fn fetch_many(
        &self,
        _ids: Vec<AssetId>,
        _out: std::sync::mpsc::SyncSender<crate::Completion>,
    ) -> crate::source::BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// On-demand mode over an empty container: with the session's chain served,
/// `bootstrap_container_then_legacy(root, None)` reads a baseId through the
/// table's conversion, the service is asked once and the container keeps the
/// file; with the guard gone the empty container is refused again.
///
/// Fails when an empty container is refused while served, the baseId is asked
/// for unconverted, or the file is not kept.
#[test]
fn data_on_demand_reads_by_base_id_fetches_once_and_keeps() {
    use super::{bootstrap_container_then_legacy, serve_on_demand};
    use crate::local::{LocalContainerSource, LocalContainerStore};
    use crate::pool::IoPool;
    use crate::write_through::{CompositeSource, WriteThroughSource};
    let root = scratch();
    eden_container::Container::create(&root, eden_container::ContainerOptions::default())
        .expect("an empty container");
    let container = eden_container::Container::open(&root).expect("open");
    assert!(
        bootstrap_container_then_legacy(Some(&root), None).is_err(),
        "empty: no provisioning record"
    );
    let pool = Arc::new(IoPool::default_for_reads());
    let local: Arc<dyn crate::source::AssetSource> = Arc::new(LocalContainerSource::new(
        Arc::clone(&container),
        Arc::clone(&pool),
    ));
    let store = Arc::new(LocalContainerStore::new(&container, pool).expect("the writer"));
    let upstream = Arc::new(Upstream::default());
    let writer: Arc<dyn crate::source::AssetStore> = Arc::<LocalContainerStore>::clone(&store);
    let source: Arc<dyn crate::source::AssetSource> = Arc::new(CompositeSource::new(vec![
        local,
        Arc::new(WriteThroughSource::new(
            Arc::<Upstream>::clone(&upstream),
            writer,
        )),
    ]));

    let guard =
        serve_on_demand(Some(&root), AssetId::from_raw(TABLE), source).expect("served on demand");
    let chain = bootstrap_container_then_legacy(Some(&root), None).expect("the session's chain");
    let base = AssetId::from_raw(u64::from(BASE));
    for _ in 0..2 {
        let got = block_on(chain.source().fetch(FetchRequest::one_off(base))).expect("fetched");
        assert_eq!(&*got.bytes, b"the file");
    }
    let asked = upstream
        .asked
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert_eq!(
        asked,
        vec![TABLE, u64::from(FILE)],
        "the file once, by fileId"
    );
    drop(chain);
    drop(guard);
    assert!(
        bootstrap_container_then_legacy(Some(&root), None).is_err(),
        "the guard gone, the plain container rules"
    );
    store.close().expect("close");
    drop(store);
    drop(container);
    let container = eden_container::Container::open(&root).expect("reopen");
    assert_eq!(
        container
            .read(AssetId::from_raw(u64::from(FILE)))
            .expect("kept"),
        b"the file".to_vec()
    );
    drop(container);
    drop(std::fs::remove_dir_all(&root));
}

/// The read-only chain reads a baseId through the recorded table, as the
/// pregame's chain does: `-image` keeps a baseId's converted file under its
/// fileId only.
///
/// Fails when the read-only chain's local arm is read without the conversion:
/// the baseId misses and the dead service answers.
#[test]
fn the_read_only_chain_reads_a_base_id_through_the_recorded_table() {
    use crate::local::LocalContainerStore;
    use crate::pool::IoPool;
    use crate::source::AssetStore;
    let root = scratch();
    eden_container::Container::create(&root, eden_container::ContainerOptions::default())
        .expect("an empty container");
    let container = eden_container::Container::open(&root).expect("open");
    let store = LocalContainerStore::new(&container, Arc::new(IoPool::default_for_reads()))
        .expect("the writer");
    let table: Vec<u8> = [0, FILE, BASE, 0]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let record = crate::ProvisioningRecord {
        depend_table: u32::try_from(TABLE).expect("a small id"),
        latest_exe: 0,
    }
    .to_bytes();
    for (id, bytes) in [
        (AssetId::from_raw(TABLE), table),
        (AssetId::from_raw(u64::from(FILE)), b"the file".to_vec()),
        (crate::PROVISIONING_RECORD_ID, record.to_vec()),
    ] {
        block_on(store.put(id, Arc::from(bytes.into_boxed_slice()))).expect("put");
    }
    store.close().expect("close");
    drop(store);
    drop(container);

    let chain = bootstrap_read_only_with_transport(Some(&root), Arc::new(DeadTransport))
        .expect("the read-only chain");
    let base = AssetId::from_raw(u64::from(BASE));
    let got = block_on(chain.source().fetch(FetchRequest::one_off(base))).expect("by baseId");
    assert_eq!(&*got.bytes, b"the file");
    drop(chain);
    drop(std::fs::remove_dir_all(&root));
}
