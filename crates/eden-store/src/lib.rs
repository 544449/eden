//! Asset provisioning policy: resolve an identity to bytes.
//!
//! From the container when present; from the game's file service, with
//! write-back, when not.
//!
//! This is the **only** crate permitted to name both `eden-container` and
//! `eden-network`. Keeping that pairing here is what lets `eden-client` depend
//! on provisioning without the physical container layout or the wire protocol
//! being in scope at all. The pairing exists to own the five-step
//! download-to-container path.
//!
//! # Three rules this crate is shaped by
//!
//! - **Provisioning** lives behind [`AssetSource`] *here*.
//!   `eden-network → eden-container` is a forbidden edge;
//!   [`WriteThroughSource`] is what joins them.
//! - **No compressed blob:** `eden-store` **never holds a compressed blob** and gets
//!   no `eden-compress` edge. Decompression happens in `eden-network` on
//!   receipt; what arrives here is plaintext. There is no `lz4` and no
//!   Huffman decoder anywhere in this crate, and the crate-boundary check
//!   enforces the manifest half of that.
//! - **Integrity** — three integrity checks, three layers, three byte
//!   sequences. This crate performs the **provisioning-level** one — *is this
//!   the asset that was asked for* — and **may not cite either of the other
//!   two as discharging it**. None of the three is a trust boundary against a
//!   hostile service: the bootstrap path has no authenticated source at all.
//!
//! # No `tokio`
//!
//! `eden-store` has no async runtime dependency. [`AssetSource`] is async
//! by design, and async here is *"purely a
//! completion-notification mechanism"*. Blocking IO goes through
//! [`IoPool`] — a bounded `std::thread` pool, separate from any runtime's
//! blocking pool so a burst of zone-load decodes cannot starve the network.
//! `tokio/fs` is a forbidden feature workspace-wide.
//!
//! # Composition
//!
//! ```no_run
//! use std::sync::Arc;
//! use eden_container::Container;
//! use eden_store::{
//!     AssetSource, CompositeSource, FetchRequest, IoPool, LocalContainerSource,
//!     LocalContainerStore, WriteThroughSource, block_on,
//! };
//! # use eden_core::AssetId;
//! # fn demo(upstream: Arc<dyn AssetSource>) -> Result<(), Box<dyn std::error::Error>> {
//! let root = eden_container::resolve_container_path(None)?;
//! let container = Container::open(&root)?;
//! let pool = Arc::new(IoPool::default_for_reads());
//!
//! let local = Arc::new(LocalContainerSource::new(Arc::clone(&container), Arc::clone(&pool)));
//! let store = Arc::new(LocalContainerStore::new(&container, pool)?);
//!
//! let source = CompositeSource::new(vec![
//!     local,
//!     Arc::new(WriteThroughSource::new(upstream, store)),
//! ]);
//!
//! let asset = block_on(source.fetch(FetchRequest::one_off(AssetId::from_raw(1))))?;
//! # let _ = asset;
//! # Ok(())
//! # }
//! ```

pub mod asset;
mod behind;
pub mod bootstrap;
pub mod census;
pub mod check;
pub mod depend;
pub mod depend_source;
pub mod error;
pub mod ingest;
pub mod legacy_source;
pub mod local;
pub mod local_record;
pub mod net;
pub mod pool;
pub mod prefetch;
pub mod provisioning_record;
pub mod source;
pub mod version_record;
pub mod write_through;

pub use asset::{
    Asset, Completion, FetchRequest, JobId, Presence, Provenance, RequestId, SessionId,
    Verification,
};
pub use bootstrap::{
    OnDemand, Provisioning, ReadOnlyProvisioning, archive_unless_container,
    backfill_provisioning_record, bootstrap, bootstrap_container_then_legacy,
    bootstrap_legacy_archive, bootstrap_live, bootstrap_live_storing, bootstrap_network_only,
    bootstrap_network_only_with_transport, bootstrap_read_only, bootstrap_read_only_or_network,
    bootstrap_read_only_with_transport, bootstrap_served_then_legacy, bootstrap_source,
    bootstrap_with_transport, bootstrap_with_transport_storing, recorded_download, recorded_origin,
    serve_behind_archive, serve_on_demand, stored_executable,
};
pub use census::ContainerCensus;
pub use check::check_container;
pub use depend::{DependError, MAX_TABLE_BYTES};
pub use depend_source::DependConvertingSource;
pub use eden_container::CheckReport;
pub use eden_container::ingest::{
    CollisionPolicy, IngestError, IngestOptions, IngestReport, IngestWatch, NoWatch,
};
// The launcher's art is
// decompressed by `eden_client::setup::art`, which reaches the codec only
// through this re-export (no `eden-client -> eden-compress` edge).
pub use eden_container::unpack::{MAX_UNPACKED, UnpackError, unpack_cmp};
// `eden-cli`'s `main` hands the container order's answer to every
// container open through `eden_client::setup::profile`, which reaches it only
// through this re-export (no `eden-client -> eden-container` edge).
pub use eden_container::location::{resolve as container_location, set_process_container};
pub use error::StoreError;
pub use ingest::{
    PortError, PortFailure, ingest_legacy_archive, kind_file, legacy_executable,
    port_game_dat_into, port_legacy_archive, port_legacy_archive_watched,
};
pub use legacy_source::LegacyArchiveSource;
pub use local::{LocalContainerSource, LocalContainerStore};
pub use local_record::{FileRecord, GameDatRecord, LocalRecord};
pub use net::{
    DeltaBases, MAX_STALLS, NetworkSource, ServerIds, set_custom_file_hosts, set_max_window,
};
pub use pool::{IoPool, block_on};
pub use prefetch::{PrefetchSource, with_prefetch};
pub use provisioning_record::{
    DataOrigin, DownloadState, PROVISIONING_DOWNLOAD_ID, PROVISIONING_ORIGIN_ID,
    PROVISIONING_RECORD_ID, ProvisioningRecord, RecordError,
};
pub use source::{AssetSource, AssetStore, BoxFuture};
pub use version_record::{ContainerDeltaBases, VersionRecord};
pub use write_through::{CompositeSource, StoredFormOf, WriteThroughSource};
