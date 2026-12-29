//! The map-container sweep over a retail archive, for the map explorer
//! (the explorer shows maps the table lacks).
//!
//! The explorer's map list is read from the archive at run time (no
//! client assets in the repo): a retail archive, or, on a profile with
//! none, Eden's container ([`SweepArchive::open_container`]). **The
//! predicate is not here**: it is [`eden_assets::map::sweep`]. This module
//! is the walk — the archive through [`eden_store::LegacyArchiveSource`],
//! head streams, every directory id once — which `eden-assets` may not do.
//!
//! **Reads only.** Nothing is written to the archive or anywhere else; the
//! explorer keeps its own cache of the result.
//!
//! **CPU-bound and long** (about two minutes in a release build over a 4.4 GB archive):
//! call [`SweepArchive::sweep`] from a worker thread, never the frame. It checks
//! `cancelled` before every record.

use std::path::Path;

use eden_assets::map::sweep::{MAP_HEAD_LEN, is_map_container};
use eden_core::AssetId;
use eden_store::{
    AssetSource, ContainerCensus, FetchRequest, LegacyArchiveSource, StoreError, block_on,
};

pub use eden_assets::map::sweep::{MapSweep, SweptMap};

/// The cheap identity of an archive: what can be read without decompressing
/// a payload.
///
/// An archive is not identified by its byte size. The used-slot count is the
/// discriminator; the size and modification time ride along (the explorer's
/// cache key).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArchiveIdentity {
    /// The file's length in bytes.
    pub len: u64,
    /// MFT entries marked used.
    pub used_slots: u64,
    /// Seconds since the Unix epoch of the last modification, when the
    /// platform reports one.
    pub modified_secs: Option<u64>,
}

/// Why an archive cannot be swept.
#[derive(Debug, thiserror::Error)]
pub enum SweepError {
    /// The file's metadata will not read.
    #[error("the archive's size cannot be read: {0}")]
    Metadata(std::io::Error),
    /// The archive will not open or parse; a running game holding it locked
    /// (Windows error 32) is this.
    #[error("the archive will not open: {0}")]
    Open(StoreError),
}

/// A retail archive or Eden's container, opened for a sweep.
#[derive(Debug)]
pub struct SweepArchive {
    source: Swept,
    identity: ArchiveIdentity,
}

/// What a sweep walks.
#[derive(Debug)]
enum Swept {
    Legacy(LegacyArchiveSource),
    Container(ContainerCensus),
}

impl SweepArchive {
    /// Opens the archive at `path` and reads its identity. No payload is read.
    ///
    /// # Errors
    ///
    /// [`SweepError`].
    pub fn open(path: &Path) -> Result<Self, SweepError> {
        let meta = std::fs::metadata(path).map_err(SweepError::Metadata)?;
        let modified_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        let source = LegacyArchiveSource::open(path).map_err(SweepError::Open)?;
        let used_slots = source.used_slots().map_err(SweepError::Open)?;
        Ok(Self {
            source: Swept::Legacy(source),
            identity: ArchiveIdentity {
                len: meta.len(),
                used_slots,
                modified_secs,
            },
        })
    }

    /// Opens Eden's container at `root` (`None`: the process's container),
    /// for a profile with no archive. `None` when there is no container.
    ///
    /// Its identity is not a file's: `len` is the live record count,
    /// `used_slots` the index generation (it advances at every checkpoint),
    /// and there is no modification time. A cache of it is keyed apart from
    /// an archive's.
    ///
    /// # Errors
    ///
    /// [`SweepError::Open`]: a container is there but will not open.
    pub fn open_container(root: Option<&Path>) -> Result<Option<Self>, SweepError> {
        let Some(survey) = ContainerCensus::open(root).map_err(SweepError::Open)? else {
            return Ok(None);
        };
        let identity = ArchiveIdentity {
            len: u64::try_from(survey.len()).unwrap_or(u64::MAX),
            used_slots: survey.generation(),
            modified_secs: None,
        };
        Ok(Some(Self {
            source: Swept::Container(survey),
            identity,
        }))
    }

    /// Whether this is Eden's container rather than an archive.
    #[must_use]
    pub const fn is_container(&self) -> bool {
        matches!(self.source, Swept::Container(_))
    }

    /// The archive's identity, as read at open.
    #[must_use]
    pub const fn identity(&self) -> ArchiveIdentity {
        self.identity
    }

    /// Every map in the archive, ascending by file id; `None` once
    /// `cancelled` answers `true`.
    ///
    /// A record that will not read is skipped: the sweep is a list of what
    /// loads, and a record that does not read does not load.
    ///
    /// **Probe, then read**: each record's first
    /// [`MAP_HEAD_LEN`] bytes are decoded, and only a record they call a map
    /// is fetched whole for [`MapSweep::offer`]. The probe is the whole
    /// decode's prefix (`LegacyArchiveSource::read_head_prefix`), so a
    /// non-map is skipped as a full read would skip it and a map is offered the
    /// same bytes; a probe that fails is a fetch that would have failed. The
    /// walk is in on-disk order, which changes nothing: `offer` keys by digest
    /// and `finish` sorts by id.
    ///
    /// The container holds each file's head stream already decoded, so its
    /// walk reads each record whole and asks the same predicate.
    pub fn sweep(&self, cancelled: &dyn Fn() -> bool) -> Option<Vec<SweptMap>> {
        let source = match &self.source {
            Swept::Legacy(source) => source,
            Swept::Container(survey) => return sweep_container(survey, cancelled),
        };
        let mut sweep = MapSweep::new();
        let order = source
            .file_ids_by_offset()
            .unwrap_or_else(|_| source.file_ids().to_vec());
        for file_id in order {
            if cancelled() {
                return None;
            }
            let id = AssetId::from_raw(u64::from(file_id));
            let Ok(head) = source.read_head_prefix(id, MAP_HEAD_LEN) else {
                continue;
            };
            if !is_map_container(&head) {
                continue;
            }
            let Ok(asset) = block_on(source.fetch(FetchRequest::one_off(id))) else {
                continue;
            };
            sweep.offer(file_id, &asset.bytes);
        }
        tracing::info!(
            heads = sweep.heads(),
            maps = sweep.distinct(),
            "map sweep finished"
        );
        Some(sweep.finish())
    }
}

/// [`SweepArchive::sweep`] over Eden's container: every held file id, its
/// bytes read whole, the same predicate.
fn sweep_container(
    survey: &ContainerCensus,
    cancelled: &dyn Fn() -> bool,
) -> Option<Vec<SweptMap>> {
    let mut sweep = MapSweep::new();
    for file_id in survey.file_ids() {
        if cancelled() {
            return None;
        }
        let Ok(bytes) = survey.read(file_id) else {
            continue;
        };
        if is_map_container(&bytes) {
            sweep.offer(file_id, &bytes);
        }
    }
    tracing::info!(
        heads = sweep.heads(),
        maps = sweep.distinct(),
        "container map sweep finished"
    );
    Some(sweep.finish())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::{MapSweep, SweepArchive, SweptMap};
    use eden_core::AssetId;
    use eden_store::{AssetSource, FetchRequest, block_on};

    /// CRC-32, restated as the store's tests do.
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFF_u32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = 0_u32.wrapping_sub(crc & 1);
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    /// One record of the synthetic archive: its id, its on-disk bytes, its
    /// compression selector, and whether its MFT entry carries a wrong CRC.
    struct Record {
        file_id: u32,
        bytes: Vec<u8>,
        compression: u16,
        bad_crc: bool,
    }

    impl Record {
        fn stored(file_id: u32, bytes: &[u8]) -> Self {
            Self {
                file_id,
                bytes: bytes.to_vec(),
                compression: 0,
                bad_crc: false,
            }
        }

        /// `compression == 8`: `body` then the `{u16 8, i16 0x8001, u32
        /// declared}` trailer record.
        fn compressed(file_id: u32, body: &[u8], declared: u32) -> Self {
            let mut bytes = body.to_vec();
            bytes.extend_from_slice(&[0x08, 0x00, 0x01, 0x80]);
            bytes.extend_from_slice(&declared.to_le_bytes());
            Self {
                file_id,
                bytes,
                compression: 8,
                bad_crc: false,
            }
        }
    }

    /// Writes a synthetic archive to `path`: header, MFT at `0x200`,
    /// directory at `0x400`, payloads from `0x1000` on a `0x400` stride in
    /// `records`' order — so on-disk order is `records`' order, not id order.
    fn write_archive(path: &std::path::Path, records: &[Record]) {
        const MFT_OFFSET: u64 = 0x200;
        const DIR_OFFSET: u64 = 0x400;
        const USED_FIRST: u8 = 0b11;
        let system = 4_u32;
        let count = system
            .checked_add(u32::try_from(records.len()).expect("small"))
            .expect("small");
        let mft_size = count.checked_mul(24).expect("small");
        let entry = |out: &mut Vec<u8>, offset: u64, size: u32, compression: u16, crc: u32| {
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&compression.to_le_bytes());
            out.push(USED_FIRST);
            out.push(0); // stream 0, the head
            out.extend_from_slice(&0_u32.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
        };
        let mut directory = Vec::new();
        for (slot, record) in (system..).zip(records) {
            directory.extend_from_slice(&record.file_id.to_le_bytes());
            directory.extend_from_slice(&slot.to_le_bytes());
        }
        let mut mft = b"Mft\x1a".to_vec();
        mft.extend_from_slice(&0x922F_u32.to_le_bytes());
        mft.extend_from_slice(&0_u32.to_le_bytes());
        mft.extend_from_slice(&count.to_le_bytes());
        mft.extend_from_slice(&[0; 8]);
        entry(&mut mft, 0, 32, 0, crc32(&[0; 32]));
        let dir_len = u32::try_from(directory.len()).expect("small");
        entry(&mut mft, DIR_OFFSET, dir_len, 0, crc32(&directory));
        entry(&mut mft, MFT_OFFSET, mft_size, 0, 0);
        let mut file = vec![0_u8; 0x1000];
        for (at, record) in (0x1000_u64..).step_by(0x400).zip(records) {
            let crc = crc32(&record.bytes) ^ u32::from(record.bad_crc);
            let len = u32::try_from(record.bytes.len()).expect("small");
            entry(&mut mft, at, len, record.compression, crc);
            // Every fixture record is shorter than the stride.
            file.resize(usize::try_from(at).expect("small"), 0);
            file.extend_from_slice(&record.bytes);
        }
        let mut header = 0x1a4e_4133_u32.to_le_bytes().to_vec();
        header.extend_from_slice(&0x20_u32.to_le_bytes());
        header.extend_from_slice(&0x200_u32.to_le_bytes());
        let crc = crc32(&header);
        header.extend_from_slice(&crc.to_le_bytes());
        header.extend_from_slice(&MFT_OFFSET.to_le_bytes());
        header.extend_from_slice(&mft_size.to_le_bytes());
        header.extend_from_slice(&0_u32.to_le_bytes());
        for (offset, bytes) in [(0, &header), (MFT_OFFSET, &mft), (DIR_OFFSET, &directory)] {
            let start = usize::try_from(offset).expect("small");
            file.get_mut(start..)
                .and_then(|tail| tail.get_mut(..bytes.len()))
                .expect("the fixed regions fit the first 0x1000 bytes")
                .copy_from_slice(bytes);
        }
        std::fs::write(path, file).expect("write the synthetic archive");
    }

    /// **The probing sweep lists exactly what a full-read sweep lists**, on a
    /// synthetic archive written on disk in an order that is not id order,
    /// holding: a stored map under two ids (one pair row, the higher id read
    /// first), a compressed map the stored rule copies, a type-2 `ffna`, a
    /// three-byte file, a map refused by its declared length, a map whose
    /// extent fails its CRC, and a compressed record the Huffman branch decodes
    /// as garbage. The reference is a full-read loop, kept here: every id
    /// fetched whole and offered.
    ///
    /// **Fails if** the probe reads `MAP_HEAD_LEN - 1` bytes, so the type byte
    /// is never seen and no record is a map (`[]` against the two rows). Or:
    /// the probe's candidates offered the probe's five bytes rather than the
    /// whole payload — the digest then merges the two different maps into one
    /// row.
    #[test]
    fn the_probing_sweep_lists_what_the_full_read_sweep_lists() {
        let map_a = b"ffna\x03 map A, offered twice under two ids".to_vec();
        let map_b = b"ffna\x03 map B, a compressed extent copied whole".to_vec();
        let garbage: Vec<u8> = (0_u8..48).map(|b| b.wrapping_mul(29) & 0x0F).collect();
        let len = |v: &[u8]| u32::try_from(v.len()).expect("small");
        let records = [
            Record::stored(30, &map_a),
            Record::compressed(60, b"ffna\x03 too long", 0x3f0_0000),
            Record::stored(40, b"ffna\x02 not a map"),
            Record::compressed(20, &map_b, len(&map_b)),
            Record {
                bad_crc: true,
                ..Record::stored(70, b"ffna\x03 a map whose CRC fails")
            },
            Record::stored(50, b"ffn"),
            Record::compressed(80, &garbage, 4096),
            Record::stored(10, &map_a),
        ];
        let path =
            std::env::temp_dir().join(format!("eden-map-sweep-probe-{}.dat", std::process::id()));
        write_archive(&path, &records);
        let archive = SweepArchive::open(&path).expect("the synthetic archive opens");

        let super::Swept::Legacy(source) = &archive.source else {
            panic!("a Gw.dat opens as one");
        };
        let mut reference = MapSweep::new();
        for &file_id in source.file_ids() {
            let request = FetchRequest::one_off(AssetId::from_raw(u64::from(file_id)));
            if let Ok(asset) = block_on(source.fetch(request)) {
                reference.offer(file_id, &asset.bytes);
            }
        }
        let reference = reference.finish();
        let swept = archive.sweep(&|| false).expect("not cancelled");
        let _ = std::fs::remove_file(&path);

        assert_eq!(
            reference,
            [
                SweptMap {
                    file_id: 10,
                    alt_file_id: Some(30),
                    cells_x: 0,
                    cells_y: 0,
                },
                SweptMap {
                    file_id: 20,
                    alt_file_id: None,
                    cells_x: 0,
                    cells_y: 0,
                },
            ],
            "the fixture is not degenerate: two rows, one of them a pair"
        );
        assert_eq!(swept, reference);
        assert!(
            archive.sweep(&|| true).is_none(),
            "a cancelled sweep answers nothing"
        );
    }

    /// **A profile with no archive lists the container's maps**: a container
    /// holding a map under two ids, a second map, a type-2 `ffna`, a short
    /// file and an id past 32 bits sweeps to the same two rows the archive
    /// sweep gives for the same files; its identity is the live record count
    /// and the generation; a folder with no container is `None`.
    ///
    /// **Fails if** the container walk offers every record (the type-2 file
    /// becomes a row), skips the second id of a pair (no `alt_file_id`), or
    /// `open_container` creates a container where there is none.
    #[test]
    fn a_container_sweeps_to_the_same_rows_as_the_archive() {
        use eden_container::{Container, ContainerOptions};
        let dir = std::env::temp_dir().join(format!("eden-map-sweep-ctr-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        let root = dir.join("eden.container");
        std::fs::create_dir_all(&root).expect("root");
        assert!(
            SweepArchive::open_container(Some(&dir.join("absent")))
                .expect("no container is not an error")
                .is_none(),
            "no container there: none, and none made"
        );
        assert!(!dir.join("absent").exists());
        Container::create(&root, ContainerOptions::default()).expect("create");
        let container = Container::open(&root).expect("open");
        let mut writer = container.open_writer().expect("writer");
        let map_a = b"ffna\x03 map A, held under two ids".to_vec();
        let map_b = b"ffna\x03 map B".to_vec();
        for (id, bytes) in [
            (30_u64, map_a.as_slice()),
            (40, b"ffna\x02 not a map"),
            (20, map_b.as_slice()),
            (50, b"ffn"),
            (10, map_a.as_slice()),
            (1 << 40, map_b.as_slice()),
        ] {
            writer
                .put_and_commit(AssetId::from_raw(id), bytes)
                .expect("put");
        }
        drop(writer);
        drop(container);

        let swept = SweepArchive::open_container(Some(&root))
            .expect("opens")
            .expect("a container is there");
        assert!(swept.is_container());
        assert_eq!(swept.identity().len, 6, "six live records");
        assert_eq!(swept.identity().modified_secs, None);
        let rows = swept.sweep(&|| false).expect("not cancelled");
        assert!(swept.sweep(&|| true).is_none(), "cancelled: nothing");
        drop(swept);
        drop(std::fs::remove_dir_all(&dir));
        assert_eq!(
            rows,
            [
                SweptMap {
                    file_id: 10,
                    alt_file_id: Some(30),
                    cells_x: 0,
                    cells_y: 0,
                },
                SweptMap {
                    file_id: 20,
                    alt_file_id: None,
                    cells_x: 0,
                    cells_y: 0,
                },
            ]
        );
    }
}
