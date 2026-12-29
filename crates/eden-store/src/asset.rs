//! The vocabulary `AssetSource` deals in: an asset, where it came from, and
//! what was actually checked about it.
//!
//! # Why these are here and not in `eden-core`
//!
//! The *error taxonomy* lives in `eden-core`, and these
//! types belong beside it. `eden-core` currently has none of them — it holds
//! `AssetId`, `SourceKey`, the cursor and `Classify`, and its module docs say
//! explicitly that concrete error enums *"belong with the first crate that
//! actually returns them"* rather than being defined ahead of a consumer.
//!
//! `eden-store` is that first crate. These live here until a second consumer
//! exists, which is the same admission rule that applies to L0 and
//! the same one that keeps `ContainerOffset` out of
//! `eden-core`. **Recorded as a migration, not as a design position**: when
//! `eden-client` or `eden-portal` needs to name an `Asset`, these move down.

use eden_core::AssetId;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// Identifies one client run.
///
/// Stamped into every log line and into the container's durable journal, so a
/// log file and a container can be joined after the fact **even across a
/// crash** — the journal is written by a possibly-different process and read by
/// `eden-cli` afterwards, and a span id from a dead process means nothing.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SessionId(pub u64);

/// One logical unit of asset work: "load the assets for map 248", "apply this
/// patch". The unit progress is reported against.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct JobId(pub u64);

/// One `fetch`.
///
/// Allocated by the caller and propagated unchanged through every source in a
/// chain, through the network request, and into the container commit that
/// persists the result.
///
/// **An explicit id rather than a `tracing` span field**, because the fetch
/// crosses a runtime boundary — [`crate::pool::IoPool`] hands work to a
/// foreign thread and awaits a oneshot, and `tracing`'s span context is
/// task-and-thread-local. That capture is easy to forget and its absence is
/// invisible: the logs simply stop correlating. A `u64` cannot be forgotten,
/// because the code will not compile without it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct RequestId(pub u64);

impl RequestId {
    /// Allocates the next id.
    ///
    /// Unconditional, not gated on the log level: these are **API values, not
    /// log values**, and a `RequestId` that is only valid when tracing is on
    /// is exactly the class of bug the explicit id exists to prevent. A
    /// relaxed `fetch_add` is single-digit nanoseconds.
    #[must_use]
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// What one `fetch` is asking for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FetchRequest {
    /// The asset wanted.
    pub id: AssetId,
    /// Correlation id, propagated unchanged.
    pub request: RequestId,
    /// `None` for a one-off fetch not belonging to a batch.
    pub job: Option<JobId>,
    /// A reader is waiting on it now (a map load, a sign-in): the file service asks it ahead
    /// of the background download's waiting ids.
    pub urgent: bool,
}

impl FetchRequest {
    /// A one-off fetch with a freshly allocated [`RequestId`].
    #[must_use]
    pub fn one_off(id: AssetId) -> Self {
        Self {
            id,
            request: RequestId::next(),
            job: None,
            urgent: false,
        }
    }

    /// This request, asked ahead of the waiting ones ([`Self::urgent`]).
    #[must_use]
    pub const fn urgently(mut self) -> Self {
        self.urgent = true;
        self
    }
}

/// The strength of the integrity check that was actually performed.
///
/// A type rather than a boolean, because *"we checked the CRC"* means two very
/// different things depending on **who supplied the CRC**. Anything
/// user-facing that says "verified" must consult this:
/// [`Verification::SelfAttested`] is not verification in the sense a user would
/// understand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verification {
    /// Checked against a value supplied by **the same peer that supplied the
    /// bytes** — the file service's wire CRC32. Detects corruption in transit.
    /// **Proves nothing about authenticity**: a hostile or MITM-ed file server
    /// supplies both halves and passes trivially.
    SelfAttested,
    /// Checked against a value from an independent source: the local
    /// container's own record header, which Eden wrote and checksummed itself.
    Independent,
    /// Not checked. Reachable only from [`Provenance::Fixture`].
    Unchecked,
}

/// Where a byte range actually came from.
///
/// **Carried, not inferred**: repair, cache-poisoning diagnosis and "why is
/// this texture wrong" all need it, and reconstructing it after the fact is
/// impossible.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Provenance {
    /// Read from Eden's own container, at this generation.
    LocalContainer {
        /// The index generation the read was served from.
        generation: u64,
        /// The id actually read, when it is not the id asked for: the depend
        /// table's fileId for a requested baseId
        /// ([`crate::DependConvertingSource`]). `None` when they are the same.
        /// Carried because a stale read (13290's 2,300 B original) cannot be
        /// investigated without knowing which record answered.
        read_as: Option<AssetId>,
    },
    /// Provisioned from the network at this time.
    Network {
        /// When the bytes arrived.
        fetched_at: SystemTime,
    },
    /// Read from a retail archive this machine already had.
    ///
    /// Neither Eden's container nor the network. Kept distinct from
    /// [`Provenance::LocalContainer`] because the two differ in a way that
    /// matters: the container holds what Eden chose to store, and this holds
    /// what the publisher shipped -- including, for a model, the head stream that
    /// the file service does not serve at all.
    LegacyArchive,
    /// Served from an in-memory cache.
    MemoryCache,
    /// Test data. Must never appear in a release build's logs.
    Fixture,
}

/// One asset's decompressed payload, with what is known about it.
#[derive(Clone, Debug)]
pub struct Asset {
    /// The asset this is.
    pub id: AssetId,
    /// Decompressed payload. `Arc<[u8]>` so a cache and a decoder can share
    /// one allocation.
    pub bytes: Arc<[u8]>,
    /// Where it came from.
    pub provenance: Provenance,
    /// What the checksum comparison actually proved.
    pub verification: Verification,
}

/// Whether a source holds an asset.
///
/// **Three-valued on purpose.** A boolean would force a network source to lie
/// in one direction or the other, and a composing source needs to distinguish
/// "not here, try the next" from "cannot say, so you must actually try".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Presence {
    /// Definitely here; `fetch` will not go to the network.
    Present,
    /// Definitely not here.
    Absent,
    /// Cannot be answered without doing the work.
    Unknown,
}

/// One completion from a batch fetch.
#[derive(Debug)]
pub struct Completion {
    /// The asset it is for.
    pub id: AssetId,
    /// The request it answers.
    pub request: RequestId,
    /// The outcome.
    pub result: Result<Asset, crate::error::StoreError>,
}

#[cfg(test)]
mod tests {
    use super::{FetchRequest, Provenance, RequestId, Verification};
    use eden_core::AssetId;

    #[test]
    fn request_ids_are_unique_and_monotonic_within_a_process() {
        let a = RequestId::next();
        let b = RequestId::next();
        assert_ne!(a, b);
        assert!(b.0 > a.0);
    }

    #[test]
    fn a_one_off_request_carries_an_id_and_no_job() {
        let r = FetchRequest::one_off(AssetId::from_raw(7));
        assert_eq!(r.id, AssetId::from_raw(7));
        assert!(r.job.is_none());
        assert_ne!(
            r.request,
            FetchRequest::one_off(AssetId::from_raw(7)).request
        );
    }

    #[test]
    fn the_three_verification_strengths_stay_distinguishable() {
        // If these ever collapse, "verified" in a user-facing string stops
        // meaning anything: SelfAttested is a peer vouching for its own bytes.
        assert_ne!(Verification::SelfAttested, Verification::Independent);
        assert_ne!(Verification::Independent, Verification::Unchecked);
    }

    #[test]
    fn provenance_records_the_generation_it_was_read_from() {
        let p = Provenance::LocalContainer {
            generation: 42,
            read_as: None,
        };
        assert_eq!(
            p,
            Provenance::LocalContainer {
                generation: 42,
                read_as: None
            }
        );
        assert_ne!(
            p,
            Provenance::LocalContainer {
                generation: 43,
                read_as: None
            }
        );
    }
}
