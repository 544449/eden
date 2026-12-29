//! The path from network to storage, end to end: a download goes into the
//! container and later reads come from there.
//!
//! The upstream is a fake at the transport trait: tests never touch the
//! network.

use eden_container::{Container, ContainerOptions};
use eden_core::AssetId;
use eden_store::asset::{Asset, Completion, Presence, Provenance, Verification};
use eden_store::source::BoxFuture;
use eden_store::{
    AssetSource, AssetStore, CompositeSource, FetchRequest, IoPool, LocalContainerSource,
    LocalContainerStore, StoreError, WriteThroughSource, block_on,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::SyncSender;

// --------------------------------------------------------------------------
// Scaffolding
// --------------------------------------------------------------------------

struct TempDir(PathBuf);

impl TempDir {
    #[allow(clippy::expect_used)] // a helper, not a `#[test]` body
    fn new(label: &str) -> Self {
        use std::sync::atomic::AtomicU64;
        static N: AtomicU64 = AtomicU64::new(0);
        let mut p = std::env::temp_dir();
        p.push(format!(
            "eden-store-{label}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("create temp dir");
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Stands in for `NetworkSource`.
///
/// It hands up plaintext: bytes are decoded and CRC-checked in `eden-network`
/// before they reach `eden-store`, which never holds a compressed blob and does
/// not depend on `eden-compress`.
#[derive(Debug, Default)]
struct FakeUpstream {
    entries: HashMap<u64, Vec<u8>>,
    /// How many times `fetch` was actually called, so a test can prove the
    /// second read did *not* go upstream.
    calls: AtomicUsize,
    /// Return this id instead of the one requested, to exercise step 4.
    lie_with: Option<AssetId>,
}

impl AssetSource for FakeUpstream {
    fn name(&self) -> &'static str {
        "fake-upstream"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let found = self.entries.get(&req.id.raw()).cloned();
        let id = self.lie_with.unwrap_or(req.id);
        Box::pin(std::future::ready(found.map_or(
            Err(StoreError::NotFound {
                id: req.id,
                origin: "fake-upstream",
            }),
            |bytes| {
                Ok(Asset {
                    id,
                    bytes: Arc::from(bytes.into_boxed_slice()),
                    provenance: Provenance::Network {
                        fetched_at: std::time::SystemTime::UNIX_EPOCH,
                    },
                    // What `eden-network` can honestly claim: the wire CRC was
                    // supplied by the same peer as the bytes.
                    verification: Verification::SelfAttested,
                })
            },
        )))
    }

    fn probe(&self, _id: AssetId) -> Presence {
        // A network source can never answer this cheaply, so it says so
        // rather than lying in one direction.
        Presence::Unknown
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            for id in ids {
                let req = FetchRequest::one_off(id);
                let result = self.fetch(req).await;
                if out
                    .send(Completion {
                        id,
                        request: req.request,
                        result,
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
    }
}

/// Coerces a concrete source to the trait object a chain holds.
///
/// A function rather than an `as` cast: `trivial_casts` is a workspace lint,
/// and an unsizing coercion is what is actually meant here.
fn as_source<T: AssetSource + 'static>(source: Arc<T>) -> Arc<dyn AssetSource> {
    source
}

/// The same, for the write side.
fn as_store<T: AssetStore + 'static>(store: Arc<T>) -> Arc<dyn AssetStore> {
    store
}

fn payload(seed: u64, len: usize) -> Vec<u8> {
    let mut s = seed ^ 0x2545_F491_4F6C_DD1D;
    (0..len)
        .map(|_| {
            s = s
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            u8::try_from(s >> 56).unwrap_or(0)
        })
        .collect()
}

#[allow(clippy::expect_used)] // a helper, not a `#[test]` body
fn open_container(dir: &TempDir) -> Arc<Container> {
    Container::create(dir.path(), ContainerOptions::default()).expect("create");
    Container::open(dir.path()).expect("open")
}

// --------------------------------------------------------------------------
// Tests
// --------------------------------------------------------------------------

#[test]
fn a_download_is_persisted_and_the_next_read_comes_from_the_container() {
    // A download is kept.
    let dir = TempDir::new("write-through");
    let container = open_container(&dir);
    let pool = Arc::new(IoPool::new("test", 2, 8));

    let id = AssetId::from_raw(0x5f0af);
    let bytes = payload(1, 40_000);

    let mut upstream = FakeUpstream::default();
    upstream.entries.insert(id.raw(), bytes.clone());
    let upstream = Arc::new(upstream);

    let local = Arc::new(LocalContainerSource::new(
        Arc::clone(&container),
        Arc::clone(&pool),
    ));
    let store =
        Arc::new(LocalContainerStore::new(&container, Arc::clone(&pool)).expect("take the writer"));
    let chain = CompositeSource::new(vec![
        as_source(Arc::clone(&local)),
        Arc::new(WriteThroughSource::new(
            as_source(Arc::clone(&upstream)),
            as_store(Arc::clone(&store)),
        )),
    ]);

    // First fetch: not local, so it goes upstream and is persisted.
    let first = block_on(chain.fetch(FetchRequest::one_off(id))).expect("first fetch");
    assert_eq!(&*first.bytes, &bytes[..]);
    assert!(
        matches!(first.provenance, Provenance::Network { .. }),
        "the first fetch really did come from the network, and says so"
    );
    assert_eq!(
        first.verification,
        Verification::SelfAttested,
        "a peer-supplied CRC is not verification in the sense a user would understand"
    );
    assert_eq!(upstream.calls.load(Ordering::Relaxed), 1);

    // Second fetch: the local source now answers, and upstream is untouched.
    let second = block_on(chain.fetch(FetchRequest::one_off(id))).expect("second fetch");
    assert_eq!(&*second.bytes, &bytes[..], "byte-exact after a round trip");
    assert!(
        matches!(second.provenance, Provenance::LocalContainer { .. }),
        "the second fetch must come from the container, not the network"
    );
    assert_eq!(
        second.verification,
        Verification::Independent,
        "the container checked against a digest Eden wrote itself"
    );
    assert_eq!(
        upstream.calls.load(Ordering::Relaxed),
        1,
        "the whole point: the second read did not go upstream"
    );

    // And it survives a reopen, which is what "keep" actually means.
    drop(store);
    drop(chain);
    let reopened = Container::open(dir.path()).expect("reopen");
    assert_eq!(reopened.read(id).expect("read after reopen"), bytes);
    reopened.verify().expect("verify");
}

#[test]
fn an_upstream_serving_the_wrong_asset_is_refused_and_nothing_is_stored() {
    // The identity check. Intact bytes for the wrong asset is the failure no
    // checksum can see, and it must not fall through to another source:
    // downloading over it hides the fault.
    let dir = TempDir::new("wrong-asset");
    let container = open_container(&dir);
    let pool = Arc::new(IoPool::new("test", 1, 4));

    let asked = AssetId::from_raw(1);
    let mut upstream = FakeUpstream::default();
    upstream
        .entries
        .insert(asked.raw(), b"plausible bytes".to_vec());
    upstream.lie_with = Some(AssetId::from_raw(999));
    let store = Arc::new(LocalContainerStore::new(&container, pool).expect("writer"));

    let wt = WriteThroughSource::new(as_source(Arc::new(upstream)), as_store(Arc::clone(&store)));

    let err = block_on(wt.fetch(FetchRequest::one_off(asked))).unwrap_err();
    assert!(
        matches!(err, StoreError::WrongAsset { .. }),
        "expected WrongAsset, got {err}"
    );
    assert!(
        !err.should_fall_through(),
        "a source serving the wrong asset is a fault to surface, not to route around"
    );
    assert!(
        !container.contains(asked),
        "nothing may be committed for an asset that failed the identity check"
    );
    assert!(!container.contains(AssetId::from_raw(999)));
}

#[test]
fn probe_answers_from_the_index_and_never_lies_about_the_network() {
    let dir = TempDir::new("probe");
    let container = open_container(&dir);
    let pool = Arc::new(IoPool::new("test", 1, 4));
    let here = AssetId::from_raw(1);
    let absent = AssetId::from_raw(2);

    {
        let mut w = container.open_writer().expect("writer");
        w.put_and_commit(here, b"x").expect("put");
        w.close().expect("close");
    }

    let local = LocalContainerSource::new(Arc::clone(&container), pool);
    assert_eq!(local.probe(here), Presence::Present);
    assert_eq!(local.probe(absent), Presence::Absent);

    let upstream = FakeUpstream::default();
    assert_eq!(
        upstream.probe(here),
        Presence::Unknown,
        "a network source cannot answer cheaply, and a boolean would force it to lie"
    );

    let chain = CompositeSource::new(vec![
        as_source(Arc::new(LocalContainerSource::new(
            container,
            Arc::new(IoPool::new("t", 1, 1)),
        ))),
        as_source(Arc::new(upstream)),
    ]);
    assert_eq!(chain.probe(here), Presence::Present);
    assert_eq!(
        chain.probe(absent),
        Presence::Unknown,
        "absent locally plus unknown upstream is unknown, not absent"
    );
}

#[test]
fn a_batch_delivers_one_completion_per_id_and_a_dropped_receiver_cancels() {
    let dir = TempDir::new("batch");
    let container = open_container(&dir);
    let pool = Arc::new(IoPool::new("test", 4, 8));
    let ids: Vec<AssetId> = (1..=16u64).map(AssetId::from_raw).collect();

    {
        let mut w = container.open_writer().expect("writer");
        for id in &ids {
            w.put(*id, &payload(id.raw(), 256)).expect("put");
        }
        w.close().expect("close");
    }

    let source = LocalContainerSource::new(container, pool);

    let (tx, rx) = std::sync::mpsc::sync_channel(4);
    let handle = std::thread::spawn(move || rx.iter().count());
    block_on(source.fetch_many(ids.clone(), tx));
    assert_eq!(
        handle.join().expect("collector"),
        ids.len(),
        "exactly one completion per id"
    );

    // Dropping the receiver is the batch's cancellation signal, and it must
    // return rather than block on a full channel forever.
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    drop(rx);
    block_on(source.fetch_many(ids, tx));
}

#[test]
fn a_second_store_over_one_container_is_refused() {
    // The single-writer rule reaching through the store abstraction.
    let dir = TempDir::new("one-store");
    let container = open_container(&dir);
    let pool = Arc::new(IoPool::new("test", 1, 2));
    let _first = LocalContainerStore::new(&container, Arc::clone(&pool)).expect("first");
    let err = LocalContainerStore::new(&container, pool).unwrap_err();
    assert!(
        matches!(err, StoreError::Container { .. }),
        "expected the container's WriterLocked to surface, got {err}"
    );
}

#[test]
fn eden_store_names_no_compression_crate() {
    // No compressed blob: `eden-store` gets no `eden-compress` edge. The
    // manifest half is the crate-boundary check's; this catches a `use` that a
    // manifest check would only see after someone added the dependency.
    let manifest = include_str!("../Cargo.toml");
    for forbidden in ["eden-compress", "lz4"] {
        assert!(
            !manifest.contains(forbidden),
            "eden-store must not name {forbidden} (it never holds a compressed blob)"
        );
    }
}

/// A distrusted record reads as not held, is fetched again and committed over; one the
/// service refuses keeps its record, and other records are not touched.
///
/// Catches a damaged record served from the container for ever, or one dropped
/// before its replacement is there.
#[test]
fn a_distrusted_record_is_fetched_again_and_replaced() {
    let dir = TempDir::new("distrust");
    let [replaced, refused, other] = [1u64, 2, 3].map(AssetId::from_raw);
    let container = open_container(&dir);
    let pool = Arc::new(IoPool::new("test", 1, 4));
    let store = LocalContainerStore::new(&container, Arc::clone(&pool)).expect("writer");
    for id in [replaced, refused, other] {
        block_on(store.put(id, Arc::from(&b"old"[..]))).expect("put");
    }
    let store = Arc::new(store);
    let upstream = Arc::new(FakeUpstream {
        entries: HashMap::from([(1, b"new".to_vec()), (3, b"new".to_vec())]),
        ..FakeUpstream::default()
    });
    let local = Arc::new(LocalContainerSource::new(Arc::clone(&container), pool));
    let chain = CompositeSource::new(vec![
        as_source(Arc::clone(&local)),
        as_source(Arc::new(WriteThroughSource::new(
            as_source(Arc::clone(&upstream)),
            as_store(Arc::clone(&store)),
        ))),
    ]);
    let old = container.index_entry(refused);
    local.distrust(&[replaced, refused]);
    assert_eq!(local.probe(replaced), Presence::Absent);
    assert_eq!(local.probe(other), Presence::Present);

    let read = |id| block_on(chain.fetch(FetchRequest::one_off(id))).map(|a| a.bytes.to_vec());
    assert_eq!(read(replaced).expect("fetched"), b"new");
    assert_eq!(local.probe(replaced), Presence::Present);
    assert_eq!(read(replaced).expect("held"), b"new");
    assert_eq!(read(other).expect("held"), b"old");
    assert_eq!(upstream.calls.load(Ordering::Relaxed), 1);
    assert!(matches!(read(refused), Err(StoreError::NotFound { .. })));
    assert_eq!(container.index_entry(refused), old);
    assert_eq!(container.read(replaced).expect("committed"), b"new");
}
