//! `eden_container::ingest`, end to end, against a synthetic archive written
//! to a real file.
//!
//! Runs on every machine: nothing here needs the 4.2 GB retail archive.

use crate::common;

use common::TempDir;
use eden_container::container::{Container, ContainerOptions};
use eden_container::ingest::{CollisionPolicy, IngestOptions, ingest_legacy_archive};
use eden_core::AssetId;
use std::path::{Path, PathBuf};

/// CRC-32 — the archive stores one per payload, so
/// the builder must produce real ones or every read fails.
///
/// Restated here rather than imported: `legacy::checksum` is crate-internal,
/// and an integration test that reached into it would be checking the parser
/// against its own arithmetic.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

const MFT_OFFSET: u64 = 0x200;
const DIR_OFFSET: u64 = 0x400;
const PAYLOAD_BASE: u64 = 0x1000;
const PAYLOAD_STRIDE: u64 = 0x400;
const FLAG_ENTRY_USED: u8 = 1 << 0;
const FLAG_FIRST_STREAM: u8 = 1 << 1;

/// One file to place in the synthetic archive.
struct SynthFile {
    file_id: u32,
    /// Bytes as they sit on disk.
    payload: Vec<u8>,
    /// `0` stored, `8` compressed.
    compression: u16,
    /// Point the directory at an MFT slot that holds no entry.
    dangling: bool,
    /// The one stream the file has.
    stream: u8,
}

impl SynthFile {
    fn stored(file_id: u32, payload: &[u8]) -> Self {
        Self {
            file_id,
            payload: payload.to_vec(),
            compression: 0,
            dangling: false,
            stream: 0,
        }
    }

    /// A `compression == 8` extent in the retail shape: `body`, then the
    /// 8-byte trailer record `{u16 8, i16 0x8001, u32 plain}` declaring the
    /// body's own length.
    ///
    /// `eden_compress::decompress_into` treats `src.len() == dst.len()` as the
    /// stored case and copies — the format's stored rule — so this
    /// exercises the compressed *branch*, the trailer read and the decode call
    /// without needing an encoder the project does not have. **The trailer is
    /// not part of the body**: a fixture that appends a bare 4-byte length
    /// and expects it back in the payload pins a defect rather than the
    /// format.
    fn pseudo_compressed(file_id: u32, body: &[u8]) -> Self {
        let mut payload = body.to_vec();
        let len = u32::try_from(body.len()).unwrap_or(u32::MAX);
        payload.extend_from_slice(&[0x08, 0x00, 0x01, 0x80]);
        payload.extend_from_slice(&len.to_le_bytes());
        Self {
            file_id,
            payload,
            compression: 8,
            dangling: false,
            stream: 0,
        }
    }

    /// A `compression == 8` extent declaring a decoded length far above the
    /// container's ceiling.
    fn oversize_claim(file_id: u32) -> Self {
        let mut payload = vec![0u8; 64];
        payload.extend_from_slice(&[0x08, 0x00, 0x01, 0x80]);
        payload.extend_from_slice(&u32::MAX.to_le_bytes());
        Self {
            file_id,
            payload,
            compression: 8,
            dangling: false,
            stream: 0,
        }
    }

    /// A directory record naming an MFT slot the table does not have.
    fn dangling(file_id: u32) -> Self {
        Self {
            file_id,
            payload: Vec::new(),
            compression: 0,
            dangling: true,
            stream: 0,
        }
    }
}

// The MFT entry has eight fields; a struct for a test-local builder that is
// written once and read once would be more code, not less.
#[allow(clippy::too_many_arguments)]
fn push_entry(
    out: &mut Vec<u8>,
    offset: u64,
    size: u32,
    compression: u16,
    flags: u8,
    stream_index: u8,
    next_mft_index: u32,
    crc: u32,
) {
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&compression.to_le_bytes());
    out.push(flags);
    out.push(stream_index);
    out.extend_from_slice(&next_mft_index.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
}

#[allow(clippy::expect_used)] // see tests/common/mod.rs: not a `#[test]` item
fn write_at(file: &mut Vec<u8>, offset: u64, bytes: &[u8]) {
    let start = usize::try_from(offset).expect("64-bit");
    let end = start.saturating_add(bytes.len());
    if file.len() < end {
        file.resize(end, 0);
    }
    file.get_mut(start..end)
        .expect("just resized")
        .copy_from_slice(bytes);
}

/// Builds a synthetic archive holding `files`, and writes it to `path`.
///
/// Layout: header at 0, MFT at 0x200, directory at 0x400, payloads from
/// 0x1000 on a 0x400 stride. Slots 1..=3 are the system entries
/// `LegacyArchive::open` requires; user files start at slot 4.
#[allow(clippy::expect_used)] // see tests/common/mod.rs: not a `#[test]` item
fn write_synthetic_archive(path: &Path, files: &[SynthFile]) {
    let system_slots = 4u32; // 0 header record, 1 archive header, 2 dir, 3 mft
    let entry_count = system_slots.saturating_add(u32::try_from(files.len()).expect("small"));
    let mft_size = entry_count.saturating_mul(24);

    let mut directory = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let slot = system_slots.saturating_add(u32::try_from(i).expect("small"));
        directory.extend_from_slice(&f.file_id.to_le_bytes());
        // A dangling record points one slot past the end of the table.
        let named = if f.dangling { entry_count } else { slot };
        directory.extend_from_slice(&named.to_le_bytes());
    }

    let mut mft = Vec::new();
    mft.extend_from_slice(b"Mft\x1a");
    mft.extend_from_slice(&0x922Fu32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&entry_count.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());

    push_entry(&mut mft, 0, 32, 0, FLAG_ENTRY_USED, 0, 0, crc32(&[0u8; 32]));
    push_entry(
        &mut mft,
        DIR_OFFSET,
        u32::try_from(directory.len()).expect("small"),
        0,
        FLAG_ENTRY_USED,
        0,
        0,
        crc32(&directory),
    );
    push_entry(&mut mft, MFT_OFFSET, mft_size, 0, FLAG_ENTRY_USED, 0, 0, 0);

    let mut file = vec![0u8; usize::try_from(PAYLOAD_BASE).expect("64-bit")];
    for (i, f) in files.iter().enumerate() {
        let at = PAYLOAD_BASE
            .saturating_add(PAYLOAD_STRIDE.saturating_mul(u64::try_from(i).expect("small")));
        push_entry(
            &mut mft,
            at,
            u32::try_from(f.payload.len()).expect("small"),
            f.compression,
            FLAG_ENTRY_USED | FLAG_FIRST_STREAM,
            f.stream,
            0,
            crc32(&f.payload),
        );
        write_at(&mut file, at, &f.payload);
    }

    let mut header = Vec::with_capacity(32);
    header.extend_from_slice(&0x1a4e_4133u32.to_le_bytes());
    header.extend_from_slice(&0x20u32.to_le_bytes());
    header.extend_from_slice(&0x200u32.to_le_bytes());
    let crc = crc32(&header);
    header.extend_from_slice(&crc.to_le_bytes());
    header.extend_from_slice(&MFT_OFFSET.to_le_bytes());
    header.extend_from_slice(&mft_size.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());

    write_at(&mut file, 0, &header);
    write_at(&mut file, MFT_OFFSET, &mft);
    write_at(&mut file, DIR_OFFSET, &directory);
    std::fs::write(path, &file).expect("write synthetic archive");
}

fn container_options() -> ContainerOptions {
    ContainerOptions {
        segment_bytes_log2: 20, // 1 MiB — segment rolling stays reachable
        session: 0x1234,
    }
}

#[allow(clippy::expect_used)] // see tests/common/mod.rs: not a `#[test]` item
fn fresh_container(dir: &TempDir) -> PathBuf {
    let root = dir.path().join("eden.container");
    Container::create(&root, container_options()).expect("create container");
    root
}

#[test]
fn a_synthetic_archive_round_trips_into_the_container_under_its_file_ids() {
    let dir = TempDir::new("ingest-round-trip");
    let dat = dir.path().join("Gw.dat");
    let files = vec![
        SynthFile::stored(1234, b"stored payload one"),
        SynthFile::pseudo_compressed(5678, b"the compressed branch"),
    ];
    write_synthetic_archive(&dat, &files);
    let root = fresh_container(&dir);

    let container = Container::open(&root).expect("open");
    let report =
        ingest_legacy_archive(&container, &dat, IngestOptions::default()).expect("ingest runs");

    // Fails if a file id is dropped, if the head-stream selection is wrong, or
    // if the compressed branch's trailing length is misread.
    assert_eq!(report.directory_records, 2);
    assert_eq!(report.ingested, 2, "failures: {:?}", report.failure_samples);
    assert_eq!(report.failed, 0);
    assert_eq!(report.already_held, 0);

    // Fails if the id is transformed on the way in — the whole finding behind
    // this module is that `AssetId::raw() == the game's file id` and there is
    // no mapping to apply.
    let reopened = Container::open(&root).expect("reopen");
    assert_eq!(
        reopened.read(AssetId::from_raw(1234)).expect("read 1234"),
        b"stored payload one".to_vec()
    );
    // The body alone: the trailer record is not part of the payload.
    assert_eq!(
        reopened.read(AssetId::from_raw(5678)).expect("read 5678"),
        b"the compressed branch".to_vec()
    );
}

/// Every core packs, one writer appends: the records stand in the archive's
/// order, whatever the batch and whoever is ready first. **Fails if** they are
/// appended as they get ready, or one is lost between two batches.
#[test]
fn the_records_stand_in_the_archives_order_whatever_the_batch() {
    let dir = TempDir::new("ingest-order");
    let dat = dir.path().join("Gw.dat");
    // The first take longest to pack.
    let payload = |id: u32| -> Vec<u8> {
        let len = 1000_u32.saturating_sub(id.saturating_mul(60));
        (0..len).map(|i| ((i >> 3) ^ id).to_le_bytes()[0]).collect()
    };
    let ids: Vec<u32> = (1..=16).collect();
    let files: Vec<SynthFile> = ids
        .iter()
        .map(|&id| SynthFile::stored(id, &payload(id)))
        .collect();
    write_synthetic_archive(&dat, &files);

    for batch_bytes in [1, 1500, u64::MAX] {
        let root = dir.path().join(format!("batch-{batch_bytes}"));
        Container::create(&root, container_options()).expect("create container");
        let container = Container::open(&root).expect("open");
        let options = IngestOptions {
            batch_bytes,
            ..IngestOptions::default()
        };
        let report = ingest_legacy_archive(&container, &dat, options).expect("ingest runs");
        assert_eq!((report.ingested, report.failed), (16, 0), "{batch_bytes}");
        let bytes: usize = ids.iter().map(|&id| payload(id).len()).sum();
        assert_eq!(report.plain_bytes, bytes as u64, "{batch_bytes}");
        let at: Vec<_> = ids
            .iter()
            .map(|&id| {
                let id = AssetId::from_raw(u64::from(id));
                let entry = container.index_entry(id).expect("held");
                (entry.segment, entry.offset)
            })
            .collect();
        assert!(at.is_sorted(), "{batch_bytes}: {at:?}");
        for &id in &ids {
            let held = container.read(AssetId::from_raw(u64::from(id)));
            assert_eq!(held.expect("read"), payload(id), "{batch_bytes}: {id}");
        }
    }
}

/// The client's own file 2 has a stream 2 and no stream 0. **Fails if** it
/// counts as a file that would not read: the source is then never deleted,
/// although the player asked for it.
#[test]
fn a_file_with_only_a_stream_2_is_ported() {
    let dir = TempDir::new("ingest-stream-2");
    let dat = dir.path().join("Gw.dat");
    let mut file = SynthFile::stored(2, b"the client's own");
    file.stream = 2;
    write_synthetic_archive(&dat, &[file, SynthFile::stored(3, b"another")]);
    let container = Container::open(&fresh_container(&dir)).expect("open");
    let report =
        ingest_legacy_archive(&container, &dat, IngestOptions::default()).expect("ingest runs");
    assert_eq!(report.failed, 0, "{:?}", report.failure_samples);
    let held = container.read(AssetId::from_raw(2)).expect("read 2");
    assert_eq!(held, b"the client's own");
}

#[test]
fn a_second_run_over_an_unchanged_archive_writes_nothing() {
    let dir = TempDir::new("ingest-idempotent");
    let dat = dir.path().join("Gw.dat");
    write_synthetic_archive(
        &dat,
        &[
            SynthFile::stored(11, b"alpha"),
            SynthFile::stored(22, b"beta"),
        ],
    );
    let root = fresh_container(&dir);

    {
        let container = Container::open(&root).expect("open");
        let first =
            ingest_legacy_archive(&container, &dat, IngestOptions::default()).expect("first run");
        assert_eq!(first.ingested, 2);
    }

    let container = Container::open(&root).expect("reopen");
    let second =
        ingest_legacy_archive(&container, &dat, IngestOptions::default()).expect("second run");

    // Fails if the byte-identity skip is missing, if it compares the wrong
    // digest, or if `plain_len` short-circuits a *matching* payload away.
    // Without this property a 4.2 GB re-run after an interruption rewrites
    // everything it already holds.
    assert_eq!(second.ingested, 0, "failures: {:?}", second.failure_samples);
    assert_eq!(second.already_held, 2);
    assert_eq!(second.plain_bytes, 0);
    assert_eq!(container.len(), 2, "no duplicate bindings");
}

/// Importing the same archive again repairs a record whose stored bytes are
/// damaged, and writes no other. Catches a skip that asks the record's header
/// alone, which such damage leaves whole.
#[test]
fn a_second_run_repairs_a_damaged_record() {
    let dir = TempDir::new("ingest-repair");
    let dat = dir.path().join("Gw.dat");
    write_synthetic_archive(
        &dat,
        &[
            SynthFile::stored(11, b"alpha"),
            SynthFile::stored(22, b"beta"),
        ],
    );
    let root = fresh_container(&dir);
    let ids = [11, 22].map(AssetId::from_raw);
    let (segment, at) = {
        let container = Container::open(&root).expect("open");
        ingest_legacy_archive(&container, &dat, IngestOptions::default()).expect("first run");
        let entry = container.index_entry(ids[0]).expect("held");
        (entry.segment, entry.offset.get() + 48)
    };
    let path = root.join("heap").join(format!("{segment:010}.seg"));
    let mut bytes = std::fs::read(&path).expect("the segment");
    bytes[usize::try_from(at).expect("64-bit")] ^= 0xFF;
    std::fs::write(&path, &bytes).expect("damage it");

    let container = Container::open(&root).expect("reopen");
    container.read(ids[0]).expect_err("damaged");
    let second =
        ingest_legacy_archive(&container, &dat, IngestOptions::default()).expect("second run");
    assert_eq!((second.ingested, second.already_held), (1, 1));
    assert_eq!(container.read(ids[0]).expect("repaired"), b"alpha");
    assert_eq!(container.read(ids[1]).expect("untouched"), b"beta");
}

#[test]
fn supersede_replaces_a_differing_payload_and_only_absent_leaves_it() {
    let dir = TempDir::new("ingest-collision");
    let dat = dir.path().join("Gw.dat");
    write_synthetic_archive(&dat, &[SynthFile::stored(99, b"retail bytes")]);

    for (policy, expected) in [
        (CollisionPolicy::Supersede, b"retail bytes".as_slice()),
        (CollisionPolicy::OnlyAbsent, b"service bytes".as_slice()),
    ] {
        let root = dir.path().join(match policy {
            CollisionPolicy::OnlyAbsent => "only-absent.container",
            CollisionPolicy::Supersede => "supersede.container",
        });
        Container::create(&root, container_options()).expect("create");
        {
            let c = Container::open(&root).expect("open");
            let mut w = c.open_writer().expect("writer");
            w.put_and_commit(AssetId::from_raw(99), b"service bytes")
                .expect("seed the wrong variant");
            w.close().expect("close");
        }

        let container = Container::open(&root).expect("reopen");
        let options = IngestOptions {
            collision: policy,
            ..IngestOptions::default()
        };
        let report = ingest_legacy_archive(&container, &dat, options).expect("ingest");

        // Fails if the policy is ignored in either direction — the whole point
        // of the flag is that one of these two containers must end up with
        // retail's bytes and the other must not.
        assert_eq!(
            container.read(AssetId::from_raw(99)).expect("read"),
            expected
        );
        match policy {
            CollisionPolicy::OnlyAbsent => {
                assert_eq!(report.left_alone, 1);
                assert_eq!(report.ingested, 0);
            }
            CollisionPolicy::Supersede => {
                assert_eq!(report.ingested, 1);
                assert_eq!(report.left_alone, 0);
            }
        }
    }
}

#[test]
fn a_bad_record_is_counted_and_named_and_the_walk_continues() {
    let dir = TempDir::new("ingest-failures");
    let dat = dir.path().join("Gw.dat");
    write_synthetic_archive(
        &dat,
        &[
            SynthFile::stored(1, b"good one"),
            SynthFile::oversize_claim(2),
            SynthFile::dangling(3),
            SynthFile::stored(4, b"good two"),
        ],
    );
    let root = fresh_container(&dir);

    let container = Container::open(&root).expect("open");
    let report =
        ingest_legacy_archive(&container, &dat, IngestOptions::default()).expect("ingest runs");

    // Fails if a malformed record aborts the run, is silently dropped without a
    // count, or is miscategorised — each leaves a failed import unanswerable.
    assert_eq!(report.directory_records, 4);
    assert_eq!(report.ingested, 2);
    assert_eq!(report.failed, 2);
    assert_eq!(report.failed_oversize, 1);
    assert_eq!(report.failed_head_entry, 1);
    assert_eq!(report.failure_samples.len(), 2);
    assert!(
        report.failure_samples.iter().any(|(id, _)| *id == 2)
            && report.failure_samples.iter().any(|(id, _)| *id == 3),
        "both failing ids must be nameable: {:?}",
        report.failure_samples
    );

    // Fails if the walk stops at the first bad record.
    assert_eq!(
        container.read(AssetId::from_raw(4)).expect("read 4"),
        b"good two".to_vec()
    );
}

#[test]
fn an_unopenable_archive_fails_the_run_rather_than_reporting_zero() {
    let dir = TempDir::new("ingest-bad-archive");
    let dat = dir.path().join("Gw.dat");
    std::fs::write(&dat, b"not an archive at all").expect("write");
    let root = fresh_container(&dir);

    let container = Container::open(&root).expect("open");
    let err = ingest_legacy_archive(&container, &dat, IngestOptions::default())
        .expect_err("a garbage archive must not succeed");

    // Fails if a structural fault is swallowed into an all-zero report, which
    // would read as "the ingest ran and there was nothing to do".
    assert!(
        matches!(
            err,
            eden_container::ingest::IngestError::ParseArchive { .. }
        ),
        "{err:?}"
    );
}
