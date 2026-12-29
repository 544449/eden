//! Which older copy of each file this container holds, and the delta base the
//! file service is asked against for it.
//!
//! Eden-original; no reference-project provenance.
//!
//! The client asks a file at `version = <an older file id of the same file>`
//! it already holds. A file's identity
//! across revisions is its **baseId** (the dependency table pairs each baseId
//! with its current fileId, [`crate::depend::conversions`]), so the record is
//! `baseId -> the fileId held for it`. A baseId with no line holds itself
//! (the id it had before it first moved).
//!
//! # The sidecar, and why it can only degrade to today's behaviour
//!
//! One text line per change, `"<baseId> <fileId>\n"`, appended; the last line
//! for a baseId wins, and `<fileId> = 0` means "no usable base". It sits
//! beside the container (`<container>.versions`), not in it: both container
//! formats are frozen. A missing or unreadable file, or a line that
//! does not parse, yields no base, which is a whole-file request: exactly the
//! behaviour before this module. A wrong base cannot corrupt an asset either:
//! its delta fails the transfer CRC, the driver asks the whole file and this
//! record forgets the base ([`DeltaBases::delta_failed`]).

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use eden_container::Container;
use eden_core::AssetId;

use crate::net::DeltaBases;

/// `baseId -> held fileId`, persisted as an append-only text log.
#[derive(Debug)]
pub struct VersionRecord {
    path: PathBuf,
    held: BTreeMap<u32, u32>,
}

impl VersionRecord {
    /// Reads the log at `path`; missing or unreadable is empty.
    #[must_use]
    pub fn load(path: PathBuf) -> Self {
        let mut held = BTreeMap::new();
        if let Ok(text) = std::fs::read_to_string(&path) {
            for line in text.lines() {
                let mut words = line.split_ascii_whitespace();
                if let (Some(Ok(base)), Some(Ok(file)), None) = (
                    words.next().map(str::parse::<u32>),
                    words.next().map(str::parse::<u32>),
                    words.next(),
                ) {
                    held.insert(base, file);
                }
            }
        }
        Self { path, held }
    }

    /// The file id held for `base_id`: `Some(0)` if its base was forgotten,
    /// `None` if never recorded (the baseId then holds itself).
    #[must_use]
    pub fn held(&self, base_id: u32) -> Option<u32> {
        self.held.get(&base_id).copied()
    }

    /// Records that `file_id` (`0`: none usable) is held for `base_id`. A write
    /// failure is logged and the record stays in memory for this run.
    pub fn record(&mut self, base_id: u32, file_id: u32) {
        if self.held.insert(base_id, file_id) == Some(file_id) {
            return;
        }
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut f| f.write_all(format!("{base_id} {file_id}\n").as_bytes()));
        if let Err(error) = written {
            tracing::warn!(%error, "the version record could not be written");
        }
    }
}

/// [`DeltaBases`] over a container: the base for a fileId is the copy the
/// container holds of the same baseId, read from it.
#[derive(Debug)]
pub struct ContainerDeltaBases {
    container: Arc<Container>,
    record: Mutex<VersionRecord>,
    /// The recorded dependency table and its `fileId -> baseId` map, re-read
    /// when the recorded table changes.
    table: Mutex<Option<Converted>>,
}

/// A dependency table's id and its `fileId -> baseId` map.
type Converted = (AssetId, Arc<BTreeMap<u32, u32>>);

impl ContainerDeltaBases {
    /// Bases from `container`, the record at `record`.
    #[must_use]
    pub fn new(container: Arc<Container>, record: PathBuf) -> Self {
        Self {
            container,
            record: Mutex::new(VersionRecord::load(record)),
            table: Mutex::new(None),
        }
    }

    /// The baseId `file_id` is the current file of, per the container's
    /// recorded table. `None` without a table, or for an id that never moved.
    fn base_of(&self, file_id: u32) -> Option<u32> {
        let table = crate::bootstrap::recorded_depend_table(&self.container).ok()?;
        let mut cached = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        let map = match cached.as_ref() {
            Some((id, map)) if *id == table => Arc::clone(map),
            _ => {
                let bytes = self.container.read(table).ok()?;
                let map: Arc<BTreeMap<u32, u32>> = Arc::new(
                    crate::depend::conversions(&bytes)
                        .ok()?
                        .into_iter()
                        .map(|(base, file)| (file, base))
                        .collect(),
                );
                *cached = Some((table, Arc::clone(&map)));
                map
            }
        };
        map.get(&file_id).copied()
    }

    fn record(&self) -> std::sync::MutexGuard<'_, VersionRecord> {
        self.record.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl DeltaBases for ContainerDeltaBases {
    fn base_for(&self, file_id: u32) -> Option<(u32, Arc<[u8]>)> {
        let base = self.base_of(file_id)?;
        let held = match self.record().held(base) {
            Some(0) => return None,
            Some(held) => held,
            None => base,
        };
        if held == file_id {
            return None;
        }
        let bytes = self
            .container
            .read(AssetId::from_raw(u64::from(held)))
            .ok()?;
        if stored_bloated(&bytes) {
            return None;
        }
        Some((held, Arc::from(bytes)))
    }

    fn fetched(&self, file_id: u32) {
        if let Some(base) = self.base_of(file_id) {
            self.record().record(base, file_id);
        }
    }

    fn delta_failed(&self, file_id: u32) {
        if let Some(base) = self.base_of(file_id) {
            self.record().record(base, 0);
        }
    }
}

/// Texture magics stored bloated.
const BLOATED_TEXTURE_MAGICS: [&[u8; 4]; 2] = [b"ATEX", b"ATTX"];
/// A map's FFNA header: magic and container type 3, stored bloated.
const MAP_HEADER: &[u8; 5] = b"ffna\x03";

/// Whether `held` is a kind the container stores bloated rather than as
/// served: textures and maps. The service deltas against the
/// **served** old bytes, so such a copy is no base and the file is asked whole,
/// with no failed round trip first.
fn stored_bloated(held: &[u8]) -> bool {
    held.first_chunk::<4>()
        .is_some_and(|m| BLOATED_TEXTURE_MAGICS.contains(&m))
        || held.first_chunk::<5>() == Some(MAP_HEADER)
}

#[cfg(test)]
mod tests {
    use super::{VersionRecord, stored_bloated};

    /// Textures and maps are no base; a model (FFNA type 2) and other bytes are.
    #[test]
    fn bloated_kinds_are_no_delta_base() {
        assert!(stored_bloated(b"ATEXdata"));
        assert!(stored_bloated(b"ATTXdata"));
        assert!(stored_bloated(b"ffna\x03rest"));
        assert!(!stored_bloated(b"ffna\x02rest"));
        assert!(!stored_bloated(b"MZ\x90\x00"));
        assert!(!stored_bloated(b"AT"));
    }

    /// The log round-trips, the last line wins, and junk is no base.
    #[test]
    fn the_record_reloads_last_line_wins_and_skips_junk() {
        let path = std::env::temp_dir().join(format!(
            "eden-versions-{}-{}.versions",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let mut record = VersionRecord::load(path.clone());
        assert_eq!(record.held(216_174), None, "missing file: no record");
        record.record(216_174, 380_664);
        record.record(13_290, 375_811);
        record.record(13_290, 0);
        let mut text = std::fs::read_to_string(&path).expect("written");
        text.push_str("not a line\n7 8 9\n");
        std::fs::write(&path, text).expect("junk appended");

        let again = VersionRecord::load(path.clone());
        drop(std::fs::remove_file(&path));
        assert_eq!(again.held(216_174), Some(380_664));
        assert_eq!(again.held(13_290), Some(0), "forgotten");
        assert_eq!(again.held(7), None, "a bad line is no base");
    }
}
