//! What the file service announced, kept in the container it provisioned.
//!
//! Eden-original; no reference-project provenance.
//!
//! # Why the container has to carry it
//!
//! A container `-image` builds is read **by baseId**, converted to fileId
//! through the dependency table the service announced
//! ([`crate::DependConvertingSource`]). The table's id comes from the
//! announcement, and nothing in the container marks which of its assets is the
//! table. So an offline reader has no source for the id unless the run that
//! fetched the table records it.
//! That is this record: written by `-image` on every Bootstrap survey, read by
//! [`crate::bootstrap_container_then_legacy`] when it opens the container.
//!
//! # Where it lives: an ordinary asset under a reserved id
//!
//! [`PROVISIONING_RECORD_ID`] is `0x1_0000_0001`, above every legacy file id
//! (`u32`). `>= 2^32` is reserved as Eden's own namespace,
//! so no game asset can take it, and neither other arm can ever be asked
//! for it by accident: [`crate::LegacyArchiveSource`] and
//! [`crate::NetworkSource`] both answer an id wider than `u32` with
//! `NotFound` without reading or requesting anything. No container format
//! change is needed. Nothing that enumerates the container treats it as game
//! content: `-image`'s survey works only from the table's own `u32` ids, and
//! ingest writes only legacy ids.
//!
//! # The format, and the parser questions
//!
//! Sixteen bytes: the magic `EDNP`, a `u32` version (1), the dependency
//! table's file id and the executable's file id, little-endian.
//!
//! - **Minimum valid input:** exactly 16 bytes.
//! - **Maximum allocation:** none; the record is read in place.
//! - **Truncation, unknown version, trailing bytes:** each is its own
//!   [`RecordError`]. A version this code does not know is refused rather
//!   than read as version 1.
//!
//! # The origin record
//!
//! Which writer filled the container: [`DataOrigin`], under its own reserved
//! id [`PROVISIONING_ORIGIN_ID`]. `-image` and the launcher's download write
//! `service-stream0`, the port writes `ingest-head`, and either one landing
//! on a container the other made writes `mixed`. **A second id, not a
//! version-2 record:** every Eden before this one refuses a record version
//! it does not know (`UnknownVersion`), so a v2 record would make an older
//! Eden refuse the whole container; it never asks for this id. Twelve bytes:
//! `EDNO`, a `u32` version (1), a `u32` code (1 stream 0, 2 head, 3 mixed).
//! Anything else (missing, short, long, another magic, version or code)
//! reads as unknown, `None`, and is not refused.
//!
//! # The download state
//!
//! Whether a full download is finished: [`DownloadState`], under
//! [`PROVISIONING_DOWNLOAD_ID`], the same twelve-byte shape (`EDND`). The download writes
//! `Incomplete` once its survey has the list and `Complete` when every listed file is
//! accounted for, so an interrupted one is known to be unfinished.

use eden_core::{AssetId, Cursor};

/// The reserved container id the record is stored under: the
/// one `from_raw` site for it; no other code names the literal.
pub const PROVISIONING_RECORD_ID: AssetId = AssetId::from_raw(0x1_0000_0001);

/// The origin record's reserved id (module docs, "The origin record").
pub const PROVISIONING_ORIGIN_ID: AssetId = AssetId::from_raw(0x1_0000_0002);

/// The record's magic.
const MAGIC: [u8; 4] = *b"EDNP";

/// The origin record's magic.
const ORIGIN_MAGIC: [u8; 4] = *b"EDNO";

/// Which writer filled a container.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DataOrigin {
    /// The file service's stream 0 (`-image`, the launcher's download).
    ServiceStream0,
    /// A port of the archive's head streams.
    IngestHead,
    /// Both.
    Mixed,
}

impl DataOrigin {
    /// What `writer` records over a container whose origin was `prior`.
    #[must_use]
    pub fn after(prior: Option<Self>, writer: Self) -> Self {
        match prior {
            None => writer,
            Some(prior) if prior == writer => writer,
            Some(_) => Self::Mixed,
        }
    }

    const fn code(self) -> u32 {
        match self {
            Self::ServiceStream0 => 1,
            Self::IngestHead => 2,
            Self::Mixed => 3,
        }
    }

    /// The record's twelve bytes.
    #[must_use]
    pub fn to_bytes(self) -> [u8; 12] {
        let mut out = [0u8; 12];
        let fields = [
            ORIGIN_MAGIC,
            VERSION.to_le_bytes(),
            self.code().to_le_bytes(),
        ];
        for (slot, field) in out.as_chunks_mut::<4>().0.iter_mut().zip(fields) {
            slot.copy_from_slice(&field);
        }
        out
    }

    /// A stored origin record; `None` (unknown) for anything malformed.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let mut cur = Cursor::new(bytes);
        if cur.array::<4>().ok()? != ORIGIN_MAGIC || cur.u32_le().ok()? != VERSION {
            return None;
        }
        let origin = match cur.u32_le().ok()? {
            1 => Self::ServiceStream0,
            2 => Self::IngestHead,
            3 => Self::Mixed,
            _ => return None,
        };
        cur.is_empty().then_some(origin)
    }
}

/// The download-state record's reserved id (module docs, "The download state").
pub const PROVISIONING_DOWNLOAD_ID: AssetId = AssetId::from_raw(0x1_0000_0003);

/// The download-state record's magic.
const DOWNLOAD_MAGIC: [u8; 4] = *b"EDND";

/// Whether a full download of the container is finished, as the download records it: written
/// `Incomplete` when a full survey has its list, `Complete` when every listed file is
/// accounted for (fetched, held, or not served).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DownloadState {
    /// Started and not finished: files on the list are still missing.
    Incomplete,
    /// Every listed file accounted for.
    Complete,
}

impl DownloadState {
    /// The record's twelve bytes: `EDND`, version 1, code (1 incomplete, 2 complete).
    #[must_use]
    pub fn to_bytes(self) -> [u8; 12] {
        let code: u32 = match self {
            Self::Incomplete => 1,
            Self::Complete => 2,
        };
        let mut out = [0u8; 12];
        let fields = [DOWNLOAD_MAGIC, VERSION.to_le_bytes(), code.to_le_bytes()];
        for (slot, field) in out.as_chunks_mut::<4>().0.iter_mut().zip(fields) {
            slot.copy_from_slice(&field);
        }
        out
    }

    /// A stored record; `None` (unknown) for anything malformed.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let mut cur = Cursor::new(bytes);
        if cur.array::<4>().ok()? != DOWNLOAD_MAGIC || cur.u32_le().ok()? != VERSION {
            return None;
        }
        let state = match cur.u32_le().ok()? {
            1 => Self::Incomplete,
            2 => Self::Complete,
            _ => return None,
        };
        cur.is_empty().then_some(state)
    }
}

/// The only version written and read.
const VERSION: u32 = 1;

/// Bytes of a version-1 record.
const RECORD_LEN: usize = 16;

/// The service's announcement, as a container records it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ProvisioningRecord {
    /// The dependency table's file id.
    pub depend_table: u32,
    /// The executable the service considered current.
    pub latest_exe: u32,
}

/// Why a stored record could not be read.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RecordError {
    /// Shorter than a version-1 record.
    #[error("the provisioning record is {len} bytes, shorter than {RECORD_LEN}")]
    Truncated {
        /// What was stored.
        len: usize,
    },
    /// Not this record at all.
    #[error("the provisioning record does not start with its magic")]
    BadMagic,
    /// A version this code does not read.
    #[error("the provisioning record is version {version}; only {VERSION} is read")]
    UnknownVersion {
        /// What was stored.
        version: u32,
    },
    /// Bytes after the last field.
    #[error("the provisioning record has {extra} bytes after its last field")]
    TrailingBytes {
        /// How many.
        extra: usize,
    },
    /// A zero table id, which no announcement carries.
    #[error("the provisioning record names dependency table 0")]
    NoTable,
}

impl ProvisioningRecord {
    /// The record's bytes.
    #[must_use]
    pub fn to_bytes(self) -> [u8; RECORD_LEN] {
        let mut out = [0u8; RECORD_LEN];
        let fields = [
            MAGIC,
            VERSION.to_le_bytes(),
            self.depend_table.to_le_bytes(),
            self.latest_exe.to_le_bytes(),
        ];
        for (slot, field) in out.as_chunks_mut::<4>().0.iter_mut().zip(fields) {
            slot.copy_from_slice(&field);
        }
        out
    }

    /// Reads a stored record.
    ///
    /// # Errors
    ///
    /// A [`RecordError`] naming what is wrong; see the module docs.
    pub fn parse(bytes: &[u8]) -> Result<Self, RecordError> {
        let truncated = |_| RecordError::Truncated { len: bytes.len() };
        let mut cur = Cursor::new(bytes);
        if cur.array::<4>().map_err(truncated)? != MAGIC {
            return Err(RecordError::BadMagic);
        }
        let version = cur.u32_le().map_err(truncated)?;
        if version != VERSION {
            return Err(RecordError::UnknownVersion { version });
        }
        let depend_table = cur.u32_le().map_err(truncated)?;
        let latest_exe = cur.u32_le().map_err(truncated)?;
        if !cur.is_empty() {
            return Err(RecordError::TrailingBytes {
                extra: cur.remaining(),
            });
        }
        if depend_table == 0 {
            return Err(RecordError::NoTable);
        }
        Ok(Self {
            depend_table,
            latest_exe,
        })
    }

    /// The table's id as the container keys it.
    #[must_use]
    pub fn depend_table_id(self) -> AssetId {
        AssetId::from_raw(u64::from(self.depend_table))
    }
}

#[cfg(test)]
mod download_state_tests {
    use super::DownloadState;

    /// The download state reads back what was written; anything malformed is
    /// unknown. Catches the two states swapped or a short record read.
    #[test]
    fn the_download_state_round_trips() {
        for state in [DownloadState::Incomplete, DownloadState::Complete] {
            assert_eq!(DownloadState::parse(&state.to_bytes()), Some(state));
        }
        let bytes = DownloadState::Complete.to_bytes();
        assert_eq!(DownloadState::parse(&bytes[..11]), None);
        let mut other = bytes;
        other[8] = 9;
        assert_eq!(DownloadState::parse(&other), None);
        assert_eq!(DownloadState::parse(b"EDNO\x01\0\0\0\x01\0\0\0"), None);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DataOrigin, PROVISIONING_ORIGIN_ID, PROVISIONING_RECORD_ID, ProvisioningRecord, RecordError,
    };

    const RECORD: ProvisioningRecord = ProvisioningRecord {
        depend_table: 389_602,
        latest_exe: 389_603,
    };

    /// Fails on a writer and reader that disagree about field order or width.
    #[test]
    fn a_record_round_trips() {
        assert_eq!(ProvisioningRecord::parse(&RECORD.to_bytes()), Ok(RECORD));
    }

    /// Every malformed shape is refused, and named.
    ///
    /// Fails on a parser that reads past the end, accepts another version as
    /// version 1, ignores trailing bytes, or accepts table 0.
    #[test]
    fn malformed_records_are_refused_by_name() {
        let good = RECORD.to_bytes();
        for len in 0..good.len() {
            assert_eq!(
                ProvisioningRecord::parse(good.get(..len).unwrap_or_default()),
                Err(RecordError::Truncated { len }),
                "{len} bytes"
            );
        }
        let mut bad = good;
        bad[0] = b'X';
        assert_eq!(ProvisioningRecord::parse(&bad), Err(RecordError::BadMagic));
        let mut bad = good;
        bad[4] = 2;
        assert_eq!(
            ProvisioningRecord::parse(&bad),
            Err(RecordError::UnknownVersion { version: 2 })
        );
        let mut long = good.to_vec();
        long.push(0);
        assert_eq!(
            ProvisioningRecord::parse(&long),
            Err(RecordError::TrailingBytes { extra: 1 })
        );
        let zero = ProvisioningRecord {
            depend_table: 0,
            latest_exe: 1,
        };
        assert_eq!(
            ProvisioningRecord::parse(&zero.to_bytes()),
            Err(RecordError::NoTable)
        );
    }

    /// The reserved id is outside every legacy file id.
    #[test]
    fn the_reserved_id_is_wider_than_any_file_id() {
        assert!(u32::try_from(PROVISIONING_RECORD_ID.raw()).is_err());
        assert!(u32::try_from(PROVISIONING_ORIGIN_ID.raw()).is_err());
    }

    /// The rule: a writer over its own kind keeps it, over the other kind
    /// (or mixed) makes mixed; each origin round-trips, and every malformed
    /// record reads as unknown rather than as a kind.
    ///
    /// Fails on a port over a downloaded container that stays
    /// `service-stream0`, or a parser that reads a short or foreign record as a
    /// kind.
    #[test]
    fn data_download_origin_merges_and_unknown_is_none() {
        use DataOrigin::{IngestHead, Mixed, ServiceStream0};
        for (prior, writer, after) in [
            (None, ServiceStream0, ServiceStream0),
            (None, IngestHead, IngestHead),
            (Some(ServiceStream0), ServiceStream0, ServiceStream0),
            (Some(IngestHead), ServiceStream0, Mixed),
            (Some(ServiceStream0), IngestHead, Mixed),
            (Some(Mixed), IngestHead, Mixed),
        ] {
            assert_eq!(
                DataOrigin::after(prior, writer),
                after,
                "{prior:?} + {writer:?}"
            );
        }
        for origin in [ServiceStream0, IngestHead, Mixed] {
            assert_eq!(DataOrigin::parse(&origin.to_bytes()), Some(origin));
        }
        let good = Mixed.to_bytes();
        for len in 0..good.len() {
            assert_eq!(DataOrigin::parse(good.get(..len).unwrap_or_default()), None);
        }
        let mut long = good.to_vec();
        long.push(0);
        assert_eq!(DataOrigin::parse(&long), None);
        let mut code = good;
        code[8] = 4;
        assert_eq!(DataOrigin::parse(&code), None);
        assert_eq!(
            DataOrigin::parse(&RECORD.to_bytes()),
            None,
            "the other record"
        );
    }
}
