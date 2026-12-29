//! Asset identity: `AssetId` and `SourceKey`.
//!
//! Eden-original design; no reference-project provenance.

use std::fmt;

/// An opaque handle identifying one asset within one container lineage.
///
/// It is not a location, not a hash, and not a legacy file id: nothing may be
/// inferred from its numeric value, and it supports no arithmetic.
///
/// **Allocation is `eden-container`'s job, deferred to its own format.** The container
/// mints new ids from a monotonic counter in its header; nothing
/// yet allocates one. No code outside `eden-container`
/// should construct one from an arbitrary integer, but Rust's crate system has
/// no "friend" mechanism that can enforce that — any visibility [`from_raw`]
/// exposes to `eden-container` is reachable from anywhere. Rather than a
/// ceremony that only looks like enforcement, [`from_raw`] is unrestricted and
/// documented: it round-trips an id you already hold, it does not mint one.
///
/// # Display contract
///
/// `Display` renders `0x` followed by lowercase, unpadded hex, e.g. `0x4d2`.
/// This is a stability-critical interface: `AssetId` appears as a span field
/// on nearly every operation in the system, so golden-trace fixtures and
/// operators reading logs depend on the exact rendering. Changing it requires
/// regenerating every golden fixture.
///
/// `Debug` wraps `Display` in the type name (`AssetId(0x4d2)`) and is never
/// the form used in a span field.
///
/// [`from_raw`]: AssetId::from_raw
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AssetId(u64);

impl AssetId {
    /// Wraps a raw value as an `AssetId`.
    ///
    /// For round-tripping an id you were already given — deserializing one
    /// from an index, for example — not for minting a new one. See the type
    /// docs for why there is no separate, restricted minting API.
    #[must_use]
    pub const fn from_raw(value: u64) -> Self {
        Self(value)
    }

    /// The wrapped value, for storage or round-tripping. Carries no meaning
    /// on its own; see the type docs.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for AssetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:x}", self.0)
    }
}

impl fmt::Debug for AssetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AssetId({self})")
    }
}

/// A key naming where an asset's bytes originate outside Eden's own
/// container.
///
/// This is a *key*, not an id: several `SourceKey`s may resolve to the same
/// [`AssetId`] (aliasing), the mapping is many-to-one,
/// and nothing outside `eden-container` may treat a `SourceKey` as if it were
/// a persistent identity.
///
/// One variant exists because one external namespace exists. A second is
/// added only when a second origin does, not speculatively —
/// hence `#[non_exhaustive]`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SourceKey {
    /// A legacy archive entry, addressed by the game's file id and a stream
    /// number within that file's chain.
    ///
    /// `stream` has no default in the type: the constructor takes it
    /// explicitly so "which stream?" is a visible decision at every call
    /// site rather than a silently assumed `1`. Use
    /// [`SourceKey::archive_stream1`] for the common case.
    Archive {
        /// The game's file id, as recorded in the legacy id table.
        file_id: u32,
        /// Stream number within the file's chain (`c` in the legacy MFT
        /// entry).
        stream: u16,
    },
}

impl SourceKey {
    /// A [`SourceKey::Archive`] for stream 1, the stream known to hold model/icon
    /// data. Named explicitly rather than defaulted.
    #[must_use]
    pub const fn archive_stream1(file_id: u32) -> Self {
        Self::Archive { file_id, stream: 1 }
    }
}

impl fmt::Display for SourceKey {
    /// `gw:<file_id>/<stream>`, decimal. A game file id
    /// is decimal everywhere it is exchanged between humans and tools, unlike
    /// the opaque, hex-rendered [`AssetId`] — the split is deliberate and
    /// lets the two identity namespaces be told apart at a glance in a log
    /// line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Archive { file_id, stream } => write!(f, "gw:{file_id}/{stream}"),
        }
    }
}

impl fmt::Debug for SourceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SourceKey({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::{AssetId, SourceKey};

    #[test]
    fn asset_id_debug_wraps_display() {
        assert_eq!(format!("{:?}", AssetId::from_raw(0x4d2)), "AssetId(0x4d2)");
    }

    #[test]
    fn source_key_game_debug_wraps_display() {
        let key = SourceKey::Archive {
            file_id: 1,
            stream: 0,
        };
        assert_eq!(format!("{key:?}"), "SourceKey(gw:1/0)");
    }

    #[test]
    fn source_key_game_stream1_is_stream_one() {
        assert_eq!(
            SourceKey::archive_stream1(42),
            SourceKey::Archive {
                file_id: 42,
                stream: 1
            }
        );
    }
}
