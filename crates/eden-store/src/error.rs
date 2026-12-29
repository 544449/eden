//! Provisioning errors.
//!
//! # Category preservation is a hard rule, not a convenience
//!
//! `Integrity` must stay separable from `Network`
//! **even when the corrupt bytes arrived over the network**, because the
//! remedies differ: re-fetch one file versus re-examine the connection.
//!
//! Two specific ways a composing source could break that, both forbidden:
//!
//! - [`crate::WriteThroughSource`] must **not** wrap a checksum failure on
//!   downloaded bytes into a transport error because the download is "where it
//!   came from". The bytes arrived intact as a transport event and failed
//!   verification as an integrity event; those are different facts.
//! - A fallthrough chain must **not** replace the errors it fell through with a
//!   summary of the last one.
//!
//! This is orthogonal to log *level*. A remote checksum mismatch is logged at
//! DEBUG-plus-counter — it is remote-triggerable and would otherwise flood —
//! and it is still categorised `Integrity`. Conflating the two is how "the
//! download failed, check your internet" ends up in front of a user whose
//! internet is fine.
//!
//! # No bare `io::Error`
//!
//! There is no `Io` variant and no `#[from] std::io::Error`: one may not
//! cross a crate boundary, because twenty frames up the
//! path, the operation and the byte counts are gone. Storage failures arrive
//! already classified, as [`eden_container::ContainerError`].

use eden_core::AssetId;

/// Everything provisioning can fail with.
///
/// **The "which source produced this" field is `origin`, not `source`.**
/// The name `source` is reserved by `thiserror`: a field named `source` becomes
/// the error's `std::error::Error::source()`, which a `&'static str` cannot be.
/// [`StoreError::source_name`] is the accessor.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    /// No source holds this asset.
    #[error("asset {id} not found in {origin}")]
    NotFound {
        /// What was asked for.
        id: AssetId,
        /// Which source answered. `&'static str` because it is a `tracing`
        /// field value and a fallthrough discriminant, both of which want a
        /// static.
        origin: &'static str,
    },

    /// The container refused, or could not serve, the read or write.
    ///
    /// Carries `eden-container`'s own classification, already made at the
    /// frame that knew the path and the byte count.
    #[error("container error in {origin}")]
    Container {
        /// Which source produced it.
        origin: &'static str,
        /// The underlying failure.
        #[source]
        error: eden_container::ContainerError,
    },

    /// The retail archive refused, or could not serve, the read.
    ///
    /// Carries `eden-container`'s own legacy-reader classification. Separate
    /// from [`StoreError::Container`] because they are different artefacts
    /// with different remedies: a container failure is Eden's own storage,
    /// and this is a file the publisher wrote which Eden only reads. Collapsing
    /// them would send a user to check a container they may not have.
    #[error("legacy archive error in {origin}")]
    Legacy {
        /// Which source produced it.
        origin: &'static str,
        /// The underlying failure.
        #[source]
        error: eden_container::legacy::LegacyError,
    },

    /// The transport failed.
    ///
    /// This is the **only** reason `eden-store` names `eden-network` today,
    /// and it is a real one: a provisioning failure that originated on the
    /// wire must stay categorised as a network failure all the way to the
    /// user.
    #[error("network error in {origin}")]
    Network {
        /// Which source produced it.
        origin: &'static str,
        /// The underlying failure.
        #[source]
        error: eden_network::NetworkError,
    },

    /// The bytes are not what was asked for.
    ///
    /// `eden-store` performs the **provisioning-level**
    /// integrity check — *is this the asset that was asked for* — and this is
    /// what it returns when the answer is no. It is deliberately not a
    /// container error and deliberately not a network error, even when the
    /// bytes arrived over the wire.
    #[error("asset {expected} was asked for and {found} arrived, from {origin}")]
    WrongAsset {
        /// The asset requested.
        expected: AssetId,
        /// The asset that came back.
        found: AssetId,
        /// Which source produced it.
        origin: &'static str,
    },

    /// The bytes arrived intact and were still unusable: they did not decode,
    /// or they decoded to something the service's own checksum does not
    /// describe.
    ///
    /// **Separate from [`StoreError::Network`], and that separation is a hard
    /// rule**: the bytes arrived *as a transport
    /// event* and failed *as an integrity event*, and the two have different
    /// remedies — re-fetch one file versus re-examine the connection.
    /// Collapsing them is how "the download failed, check your internet"
    /// reaches a user whose internet is fine.
    ///
    /// A source returning this has **already exhausted its own retries**:
    /// `eden_network::file::MAX_INTEGRITY_ATTEMPTS` attempts, each preferring
    /// a different file server. It carries
    /// `EDEN-2101` / `EDEN-2102` unchanged.
    #[error("integrity failure in {origin}")]
    Integrity {
        /// Which source produced it.
        origin: &'static str,
        /// The underlying failure, keeping its `Integrity` classification.
        #[source]
        error: eden_network::IntegrityError,
    },

    /// The peer said something the protocol does not define.
    ///
    /// `Category::Protocol` is *"Eden is broken"* — the bucket for a failure
    /// with nothing for the user to do about it — and it is the right one even
    /// when the **peer** is at fault, which here it usually is. Kept apart from
    /// [`StoreError::Network`] for the same reason [`StoreError::Integrity`]
    /// is: a malformed message is not a flaky connection, and telling a user
    /// to check their internet would be wrong.
    ///
    /// **`ProtocolError::FileNotFound` never arrives here.** The file service
    /// answers an id it will not serve by closing the connection, and a source
    /// translates that one case into [`StoreError::NotFound`] — the outcome it
    /// actually is — rather than reporting Eden as broken.
    #[error("protocol failure in {origin}")]
    Protocol {
        /// Which source produced it.
        origin: &'static str,
        /// The underlying failure.
        #[source]
        error: eden_network::ProtocolError,
    },

    /// The source's own driver is not running, so it can serve nothing.
    ///
    /// Eden's invariant, not the disk's, the network's or the data's — the
    /// same class as [`StoreError::PoolLost`], and distinct from it because
    /// "this source has shut down" and "a worker died mid-request" want
    /// different words in a log.
    #[error("the {origin} source is not running")]
    Unavailable {
        /// Which source produced it.
        origin: &'static str,
    },

    /// A dependency table named to convert requested ids would not read or
    /// parse, or none was named where one is required.
    ///
    /// A setup fault, raised when a chain is assembled and never per fetch:
    /// a container read through a missing table would silently serve stale
    /// originals (13290's 2,300 B) under every converting id.
    #[error("dependency table {table:?} in {origin} is unusable")]
    DependTable {
        /// Which source needed it.
        origin: &'static str,
        /// The table id named, or `None` when none was.
        table: Option<AssetId>,
        /// Why, when the bytes were read and would not parse.
        #[source]
        error: Option<crate::depend::DependError>,
    },

    /// The container holds no provisioning record, or one that will not read,
    /// so which dependency table it was built against is not known.
    ///
    /// A setup fault, raised when a chain is assembled
    /// ([`crate::provisioning_record`]). `error` is `None` when there is no
    /// record at all: a container `-image` built before the record existed,
    /// which the `record_depend_table` example backfills.
    #[error("the container's provisioning record in {origin} is missing or unreadable")]
    ProvisioningRecord {
        /// Which source needed it.
        origin: &'static str,
        /// Why, when a record was found and would not parse.
        #[source]
        error: Option<crate::provisioning_record::RecordError>,
    },

    /// The bounded IO pool has shut down, or every worker has died, so the
    /// work was refused. A full queue never produces this: `IoPool::submit`
    /// blocks the caller instead, which is the pool's bound.
    ///
    /// The pool is **bounded**
    /// so that a burst of zone-load decodes cannot allocate unbounded buffers.
    #[error("the io pool is shut down")]
    PoolShutDown,

    /// A served file whose stored form the caller's
    /// [`crate::StoredFormOf`] would not make. The client discards such a
    /// file; nothing was stored. Does not fall through: another source would
    /// serve the same bytes.
    #[error("{id} from {origin} was discarded: {reason}")]
    Discarded {
        /// The file.
        id: AssetId,
        /// Which source served it.
        origin: &'static str,
        /// Why its stored form could not be made.
        reason: String,
    },

    /// The job carrying this fetch panicked before answering.
    ///
    /// Distinct from every other variant because it means Eden's own
    /// invariant broke, not that the disk, the network or the data did.
    #[error("the io pool dropped request {request} for {id} without answering")]
    PoolLost {
        /// The asset that was being fetched.
        id: AssetId,
        /// The request that was lost.
        request: u64,
    },
}

impl StoreError {
    /// The container's writer is held by another process (`EDEN-4502`), for
    /// a caller that may not name `eden-container`'s errors (the launcher's
    /// download).
    #[must_use]
    pub const fn writer_taken(&self) -> bool {
        matches!(
            self,
            Self::Container {
                error: eden_container::ContainerError::WriterLocked { .. },
                ..
            }
        )
    }

    /// Which source produced this, for a fallthrough decision or a log field.
    #[must_use]
    pub const fn source_name(&self) -> &'static str {
        match self {
            Self::NotFound { origin, .. }
            | Self::Container { origin, .. }
            | Self::Legacy { origin, .. }
            | Self::Network { origin, .. }
            | Self::WrongAsset { origin, .. }
            | Self::Integrity { origin, .. }
            | Self::Protocol { origin, .. }
            | Self::DependTable { origin, .. }
            | Self::ProvisioningRecord { origin, .. }
            | Self::Discarded { origin, .. }
            | Self::Unavailable { origin } => origin,
            Self::PoolShutDown | Self::PoolLost { .. } => "io-pool",
        }
    }

    /// Whether a fallthrough chain should try the next source.
    ///
    /// The fallthrough table, with its two "do **not** fall through"
    /// rows preserved:
    ///
    /// - **A storage failure does not fall through.** A failing or full disk
    ///   is not fixed by a download, and `DiskFull` needs to reach the user
    ///   with its numbers intact.
    /// - **A wrong asset does not fall through.** It means something upstream
    ///   is serving the wrong thing, and downloading over it hides that.
    ///
    /// Three later rows follow the same principle. **Integrity** does not fall
    /// through: the source that produced it already re-requested the file
    /// `MAX_INTEGRITY_ATTEMPTS` times against different servers, so another
    /// source has nothing to add, and swallowing it would lose `EDEN-2101` /
    /// `EDEN-2102`. **Protocol** and **Unavailable** do not fall through
    /// because both mean something is broken rather than merely absent, and
    /// both must reach the user with their cause intact.
    #[must_use]
    pub const fn should_fall_through(&self) -> bool {
        match self {
            Self::NotFound { .. } | Self::Network { .. } => true,
            Self::Container { .. }
            // A legacy-archive failure that is not `FileNotFound` means the
            // archive is unreadable or its extent is corrupt, which no other
            // source can answer better -- the same reasoning as `Container`.
            // `LegacyArchiveSource` maps `FileNotFound` to `NotFound` before it
            // gets here, so the absent case still falls through.
            | Self::Legacy { .. }
            | Self::WrongAsset { .. }
            | Self::Integrity { .. }
            | Self::Protocol { .. }
            | Self::DependTable { .. }
            | Self::ProvisioningRecord { .. }
            | Self::Discarded { .. }
            | Self::Unavailable { .. }
            | Self::PoolShutDown
            | Self::PoolLost { .. } => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StoreError;

    /// A retail-archive failure must not fall through to another source: an
    /// unreadable archive or a corrupt extent is not something the network can
    /// answer better, and falling through would turn "your archive is damaged"
    /// into "the download failed", sending the user to check an internet
    /// connection that is fine. The absent case is not this variant --
    /// `LegacyArchiveSource` maps `FileNotFound` to [`StoreError::NotFound`]
    /// before it gets here, so absence still falls through.
    #[test]
    fn a_legacy_archive_failure_does_not_fall_through_and_names_its_source() {
        let error = StoreError::Legacy {
            origin: "gw-dat",
            error: eden_container::legacy::LegacyError::FileNotFound(386_733),
        };
        assert!(!error.should_fall_through());
        assert_eq!(error.source_name(), "gw-dat");
    }
}
