//! `bootstrap_container_then_legacy`: Eden's container first, a retail
//! archive behind it, and no network arm.
//!
//! Runs on every machine: the archive is a synthetic one written here, and the
//! container a fresh one in a temp directory. Nothing opens a socket, and the
//! chain under test cannot, because it binds no transport.

use eden_container::{Container, ContainerError, ContainerOptions, FormatError, SlotRejection};
use eden_core::AssetId;
use eden_store::asset::Provenance;
use eden_store::{
    FetchRequest, PROVISIONING_RECORD_ID, ProvisioningRecord, StoreError, block_on,
    bootstrap_container_then_legacy,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

// --------------------------------------------------------------------------
// Scaffolding
// --------------------------------------------------------------------------

struct TempDir(PathBuf);

impl TempDir {
    #[allow(clippy::expect_used)] // a helper, not a `#[test]` body
    fn new(label: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let mut p = std::env::temp_dir();
        p.push(format!(
            "eden-store-ctl-{label}-{}-{}",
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

/// CRC-32. Restated rather than imported: the
/// legacy reader's own is crate-internal, and a test that borrowed it would
/// check the reader against its own arithmetic.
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

/// One stored, single-stream MFT entry.
fn push_entry(out: &mut Vec<u8>, offset: u64, size: u32, flags: u8, crc: u32) {
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // stored, not compressed
    out.push(flags);
    out.push(0); // stream index
    out.extend_from_slice(&0u32.to_le_bytes()); // no next entry
    out.extend_from_slice(&crc.to_le_bytes());
}

fn write_at(file: &mut Vec<u8>, offset: u64, bytes: &[u8]) {
    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    let end = start.saturating_add(bytes.len());
    if file.len() < end {
        file.resize(end, 0);
    }
    if let Some(slot) = file.get_mut(start..end) {
        slot.copy_from_slice(bytes);
    }
}

/// A synthetic archive holding `files` as stored single-stream records, the
/// layout `eden-container/tests/legacy_ingest.rs` writes: header at 0, MFT at
/// `0x200`, directory at `0x400`, payloads from `0x1000` on a `0x400` stride.
fn write_archive(path: &Path, files: &[(u32, &[u8])]) {
    write_archive_linked(path, files, &[]);
}

/// [`write_archive`], plus hard links: each `(alias, target)` is one more
/// directory record naming `target`'s MFT slot, as the client's hard link
/// leaves `0x1001` beside the dependency table.
#[allow(clippy::expect_used)] // a helper, not a `#[test]` body
fn write_archive_linked(path: &Path, files: &[(u32, &[u8])], links: &[(u32, u32)]) {
    const MFT_OFFSET: u64 = 0x200;
    const DIR_OFFSET: u64 = 0x400;
    const PAYLOAD_BASE: u64 = 0x1000;
    const PAYLOAD_STRIDE: u64 = 0x400;
    const USED: u8 = 1 << 0;
    const FIRST_STREAM: u8 = 1 << 1;
    let system_slots = 4u32;
    let entry_count = system_slots.saturating_add(u32::try_from(files.len()).expect("small"));
    let mft_size = entry_count.saturating_mul(24);

    let mut directory = Vec::new();
    for (i, (file_id, _)) in files.iter().enumerate() {
        directory.extend_from_slice(&file_id.to_le_bytes());
        let slot = system_slots.saturating_add(u32::try_from(i).expect("small"));
        directory.extend_from_slice(&slot.to_le_bytes());
    }
    for (alias, target) in links {
        let i = files
            .iter()
            .position(|(file_id, _)| file_id == target)
            .expect("a link names a file the archive holds");
        let slot = system_slots.saturating_add(u32::try_from(i).expect("small"));
        directory.extend_from_slice(&alias.to_le_bytes());
        directory.extend_from_slice(&slot.to_le_bytes());
    }

    let mut mft = Vec::new();
    mft.extend_from_slice(b"Mft\x1a");
    mft.extend_from_slice(&0x922Fu32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&entry_count.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    push_entry(&mut mft, 0, 32, USED, crc32(&[0u8; 32]));
    let dir_len = u32::try_from(directory.len()).expect("small");
    push_entry(&mut mft, DIR_OFFSET, dir_len, USED, crc32(&directory));
    push_entry(&mut mft, MFT_OFFSET, mft_size, USED, 0);

    let mut file = vec![0u8; 0x1000];
    for (i, (_, payload)) in files.iter().enumerate() {
        let at = PAYLOAD_BASE
            .saturating_add(PAYLOAD_STRIDE.saturating_mul(u64::try_from(i).expect("small")));
        let len = u32::try_from(payload.len()).expect("small");
        push_entry(&mut mft, at, len, USED | FIRST_STREAM, crc32(payload));
        write_at(&mut file, at, payload);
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

/// A container at `root` holding `files` and, as `-image` writes it, a
/// provisioning record naming [`TABLE`].
fn write_container(root: &Path, files: &[(u32, &[u8])]) {
    write_container_with(root, files, Some(TABLE));
}

/// [`write_container`], with the provisioning record naming `record`, or no
/// record at all (a container built before the record existed).
#[allow(clippy::expect_used)] // a helper, not a `#[test]` body
fn write_container_with(root: &Path, files: &[(u32, &[u8])], record: Option<u32>) {
    Container::create(root, ContainerOptions::default()).expect("create container");
    let container = Container::open(root).expect("open");
    let mut writer = container.open_writer().expect("writer");
    for (file_id, bytes) in files {
        writer
            .put_and_commit(AssetId::from_raw(u64::from(*file_id)), bytes)
            .expect("put");
    }
    if let Some(depend_table) = record {
        let record = ProvisioningRecord {
            depend_table,
            latest_exe: 389_603,
        };
        writer
            .put_and_commit(PROVISIONING_RECORD_ID, &record.to_bytes())
            .expect("record");
    }
    writer.close().expect("close");
}

/// An id both hold, with different bytes, as stream 0 and the head differ.
const SHARED: u32 = 386_733;
/// An id only the archive holds.
const ARCHIVE_ONLY: u32 = 14_000;

/// The dependency table's id **in these fixtures**, as a provisioning record
/// names it. Nothing in the code knows it.
const TABLE: u32 = 389_602;
/// A converting record `[375811, 13290]`: a caller asks for the baseId, and the
/// container holds the current asset under the fileId.
const BASE: u32 = 13_290;
const FILE: u32 = 375_811;

/// A dependency table: a zero header, then each record zero-terminated.
fn table_bytes(records: &[&[u32]]) -> Vec<u8> {
    let mut out = 0u32.to_le_bytes().to_vec();
    for record in records {
        for id in *record {
            out.extend_from_slice(&id.to_le_bytes());
        }
        out.extend_from_slice(&0u32.to_le_bytes());
    }
    out
}

/// The table every container here holds: `BASE -> FILE`, plus an identity
/// record for `SHARED`.
fn the_table() -> Vec<u8> {
    table_bytes(&[&[FILE, BASE], &[SHARED, SHARED]])
}

fn fetch(
    chain: &eden_store::ReadOnlyProvisioning,
    file_id: u32,
) -> Result<eden_store::Asset, StoreError> {
    block_on(
        chain
            .source()
            .fetch(FetchRequest::one_off(AssetId::from_raw(u64::from(file_id)))),
    )
}

// --------------------------------------------------------------------------
// Tests
// --------------------------------------------------------------------------

/// **Both present: the container answers what it holds, and the archive
/// answers only what it does not.**
///
/// Fails on the archive listed first (the shared id comes back as the archive's
/// bytes), on a chain that stops at the container's `NotFound`, or on a chain
/// that is secretly one source.
#[test]
fn the_container_answers_first_and_the_archive_answers_what_it_lacks() {
    let dir = TempDir::new("both");
    let root = dir.path().join("eden.container");
    let dat = dir.path().join("Gw.dat");
    let table = the_table();
    write_container(&root, &[(SHARED, &b"stream zero"[..]), (TABLE, &table)]);
    write_archive(
        &dat,
        &[(SHARED, b"head stream"), (ARCHIVE_ONLY, b"composite")],
    );

    let chain = bootstrap_container_then_legacy(Some(&root), Some(&dat)).expect("both open");
    assert_eq!(chain.source_name(), "composite");
    assert!(!chain.is_network_only(), "a container is behind it");

    let shared = fetch(&chain, SHARED).expect("the container holds it");
    assert_eq!(&*shared.bytes, b"stream zero");
    assert!(
        matches!(shared.provenance, Provenance::LocalContainer { .. }),
        "{:?}",
        shared.provenance
    );

    let fallback = fetch(&chain, ARCHIVE_ONLY).expect("the archive holds it");
    assert_eq!(&*fallback.bytes, b"composite");
    assert!(
        matches!(fallback.provenance, Provenance::LegacyArchive),
        "{:?}",
        fallback.provenance
    );

    let missing = fetch(&chain, 1).expect_err("neither holds it");
    assert!(matches!(missing, StoreError::NotFound { .. }), "{missing}");
}

/// **Either arm alone, named for what it is.**
///
/// Fails on a composite of one (it would log as `composite`), on a chain that
/// refuses a machine with no container, or on one that invents an empty
/// container where there was none.
#[test]
fn either_arm_alone_serves_and_says_which_it_is() {
    let dir = TempDir::new("alone");
    let empty = dir.path().join("no-container-here");
    std::fs::create_dir_all(&empty).expect("a scratch directory");
    let dat = dir.path().join("Gw.dat");
    write_archive(&dat, &[(ARCHIVE_ONLY, b"composite")]);

    // No container, so no table is needed or read.
    let archive = bootstrap_container_then_legacy(Some(&empty), Some(&dat)).expect("archive only");
    assert_eq!(archive.source_name(), "gw-dat");
    // `is_network_only` means "no container", NOT "from the network": its own
    // docs say a retail-archive chain answers `true` too, and this chain has
    // no network arm at all. `source_name` is what tells them apart.
    assert!(archive.is_network_only(), "no container behind it");
    assert_eq!(
        &*fetch(&archive, ARCHIVE_ONLY).expect("served").bytes,
        b"composite"
    );
    assert!(
        !empty.join("SUPERBLOCK").exists(),
        "a reader does not create a container"
    );

    let root = dir.path().join("eden.container");
    let table = the_table();
    write_container(&root, &[(SHARED, &b"stream zero"[..]), (TABLE, &table)]);
    let container = bootstrap_container_then_legacy(Some(&root), None).expect("container only");
    assert_eq!(container.source_name(), "local-container-by-base-id");
    assert!(!container.is_network_only());
    assert_eq!(
        &*fetch(&container, SHARED).expect("served").bytes,
        b"stream zero"
    );
}

/// **Nothing to read is an error, and so is a named archive that will not
/// open, and a container that will not open when it is the only source.**
/// None is quietly replaced by the other arm.
///
/// Fails on a chain that, with no archive named, serves something over a
/// container that exists and will not open; that drops back to the container
/// alone over an archive the user named; or that returns an empty chain for no
/// sources.
///
/// With an archive named, the broken container is skipped for it
/// instead (`a_corrupt_container_is_skipped_for_the_named_archive_with_one_warning`).
#[test]
fn a_broken_or_missing_source_is_an_error_not_a_substitution() {
    let dir = TempDir::new("errors");
    let empty = dir.path().join("empty");
    std::fs::create_dir_all(&empty).expect("a scratch directory");
    let error = bootstrap_container_then_legacy(Some(&empty), None)
        .expect_err("no container and no archive");
    assert!(
        matches!(error, StoreError::Container { origin: "open", .. }),
        "{error:?}"
    );

    let broken = dir.path().join("broken.container");
    write_container(&broken, &[(SHARED, b"stream zero")]);
    std::fs::write(broken.join("SUPERBLOCK"), b"not a superblock").expect("clobber");
    let error = bootstrap_container_then_legacy(Some(&broken), None)
        .expect_err("container only: a container that will not open is a fault");
    assert!(
        matches!(error, StoreError::Container { origin: "open", .. }),
        "{error:?}"
    );

    let root = dir.path().join("eden.container");
    let table = the_table();
    write_container(&root, &[(SHARED, &b"stream zero"[..]), (TABLE, &table)]);
    let nowhere = dir.path().join("no-such-Gw.dat");
    let error = bootstrap_container_then_legacy(Some(&root), Some(&nowhere))
        .expect_err("a named archive that will not open is a fault");
    assert!(matches!(error, StoreError::Legacy { .. }), "{error:?}");
}

/// **A container is read through the table its provisioning record names,
/// present and well formed, or the chain does not assemble.** Every fault at
/// bootstrap, none at the first fetch.
///
/// Fails on a chain that treats a missing record or table as the identity:
/// every converting baseId then reads its stale original (13290's 2,300 B).
///
/// Every case is asked with no archive, the
/// container-only source. With an archive named, a record-less container is
/// skipped for it (the next test), and so is one whose recorded table is
/// missing or will not parse (the corrupt-container test).
#[test]
fn a_container_without_a_usable_table_does_not_assemble() {
    let dir = TempDir::new("no-table");

    let root = dir.path().join("unrecorded.container");
    let table = the_table();
    write_container_with(
        &root,
        &[(SHARED, &b"stream zero"[..]), (TABLE, &table)],
        None,
    );
    let error =
        bootstrap_container_then_legacy(Some(&root), None).expect_err("no provisioning record");
    assert!(
        matches!(error, StoreError::ProvisioningRecord { error: None, .. }),
        "{error:?}"
    );

    let root = dir.path().join("bad-record.container");
    write_container_with(&root, &[(TABLE, &table)], None);
    {
        let container = Container::open(&root).expect("open");
        let mut writer = container.open_writer().expect("writer");
        writer
            .put_and_commit(PROVISIONING_RECORD_ID, b"EDNP but short")
            .expect("put");
        writer.close().expect("close");
    }
    let error =
        bootstrap_container_then_legacy(Some(&root), None).expect_err("the record does not parse");
    assert!(
        matches!(error, StoreError::ProvisioningRecord { error: Some(_), .. }),
        "{error:?}"
    );

    let root = dir.path().join("absent.container");
    write_container(&root, &[(SHARED, &b"stream zero"[..])]);
    let error = bootstrap_container_then_legacy(Some(&root), None)
        .expect_err("the named table is not held");
    assert!(
        matches!(
            error,
            StoreError::DependTable {
                table: Some(_),
                error: None,
                ..
            }
        ),
        "{error:?}"
    );

    let root = dir.path().join("garbage.container");
    write_container(&root, &[(TABLE, &b"not a table"[..])]);
    let error = bootstrap_container_then_legacy(Some(&root), None)
        .expect_err("the named table does not parse");
    assert!(
        matches!(error, StoreError::DependTable { error: Some(_), .. }),
        "{error:?}"
    );
}

/// **A container an older Eden made is skipped for a named archive, and left
/// exactly as it is; with no archive it is the typed error.**
///
/// Fails on a chain that propagates the record error with an archive named (the
/// `expect`), that reads the container as the identity (the shared id comes
/// back `stream zero`), that writes a record or rewrites the superblock to make
/// it readable, that skips with no archive named, or an
/// `archive_unless_container` that drops the archive over such a container
/// (agents would then fail the same way).
#[test]
fn a_container_an_older_eden_made_is_skipped_for_the_named_archive() {
    let dir = TempDir::new("older");
    let dat = dir.path().join("Gw.dat");
    write_archive(
        &dat,
        &[(SHARED, b"head stream"), (ARCHIVE_ONLY, b"composite")],
    );
    let table = the_table();

    let unrecorded = dir.path().join("unrecorded.container");
    write_container_with(
        &unrecorded,
        &[(SHARED, &b"stream zero"[..]), (TABLE, &table)],
        None,
    );
    let unparsed = dir.path().join("unparsed.container");
    write_container_with(
        &unparsed,
        &[(SHARED, &b"stream zero"[..]), (TABLE, &table)],
        None,
    );
    {
        let container = Container::open(&unparsed).expect("open");
        let mut writer = container.open_writer().expect("writer");
        writer
            .put_and_commit(PROVISIONING_RECORD_ID, b"EDNP but short")
            .expect("put");
        writer.close().expect("close");
    }

    for (name, root) in [("unrecorded", &unrecorded), ("unparsed", &unparsed)] {
        assert_skipped_for_the_archive(name, root, &dat, "older-eden");
        let error = bootstrap_container_then_legacy(Some(root), None)
            .expect_err("container only: no fallback");
        assert!(
            matches!(error, StoreError::ProvisioningRecord { .. }),
            "{name}: {error:?}"
        );
    }

    let recorded = dir.path().join("recorded.container");
    write_container(&recorded, &[(SHARED, &b"stream zero"[..]), (TABLE, &table)]);
    assert_eq!(
        eden_store::archive_unless_container(Some(&recorded), Some(&dat)),
        None,
        "a usable container still serves alone"
    );
}

/// Makes `dir` refuse new entries until dropped: unix `chmod 555`, Windows a
/// non-inherited deny ACE for Everyone on `(WD,AD)`. The files already inside
/// stay readable and writable, so a writer without the probe would be taken.
/// Restated from `eden-container/tests/read_only.rs`: two crates' tests
/// share no module.
struct WriteProtect(PathBuf);

impl WriteProtect {
    /// `None` when the fixture does not hold (a unix root user).
    #[allow(clippy::expect_used)] // a helper, not a `#[test]` body
    fn new(dir: &Path) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555))
                .expect("chmod 555");
        }
        #[cfg(windows)]
        {
            let out = std::process::Command::new("icacls")
                .arg(dir)
                .args(["/deny", "*S-1-1-0:(WD,AD)"])
                .output()
                .expect("icacls runs");
            assert!(out.status.success(), "icacls /deny: {out:?}");
        }
        let guard = Self(dir.to_path_buf());
        let canary = dir.join("fixture-canary");
        if std::fs::File::create(&canary).is_ok() {
            let _ = std::fs::remove_file(&canary);
            return None;
        }
        Some(guard)
    }
}

impl Drop for WriteProtect {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("icacls")
                .arg(&self.0)
                .args(["/remove:d", "*S-1-1-0"])
                .output();
        }
    }
}

/// **Through the store: a read-only container serves both chains, says
/// it is read-only, and its writer is refused as `ReadOnly`, which does not
/// fall through.**
///
/// Fails on a chain that takes the writer to open (it would fail here), on
/// `is_read_only` reading anything but the probe (the writable control first),
/// and on a writer path that reports `Io` or `WriterLocked`, or that succeeds:
/// under this fixture `LOCK`, the open segment, the log and the superblock are
/// all still writable, so without the probe the backfill would write its
/// record.
#[test]
fn a_read_only_container_serves_the_chain_and_refuses_its_writer_as_read_only() {
    let dir = TempDir::new("read-only");
    let dat = dir.path().join("Gw.dat");
    write_archive(&dat, &[(ARCHIVE_ONLY, b"composite")]);
    let root = dir.path().join("eden.container");
    let table = the_table();
    write_container(&root, &[(SHARED, &b"stream zero"[..]), (TABLE, &table)]);

    let writable = bootstrap_container_then_legacy(Some(&root), None).expect("opens");
    assert!(
        !writable.is_read_only(),
        "the control: a writable container"
    );
    drop(writable);

    let Some(_protect) = WriteProtect::new(&root) else {
        println!("SKIPPED -- NOT A PASS: this user can write a protected folder (root?)");
        return;
    };

    for game_dat in [None, Some(dat.as_path())] {
        let chain = bootstrap_container_then_legacy(Some(&root), game_dat).expect("readers read");
        assert!(chain.is_read_only(), "{:?}", chain.source_name());
        assert_eq!(
            &*fetch(&chain, SHARED).expect("served").bytes,
            b"stream zero"
        );
    }

    let error = eden_store::backfill_provisioning_record(&root, TABLE, 1)
        .expect_err("no writer on read-only storage");
    assert!(
        matches!(
            error,
            StoreError::Container {
                error: eden_container::ContainerError::ReadOnly { .. },
                ..
            }
        ),
        "{error:?}"
    );
    assert!(!error.should_fall_through());
    let record = Container::open(&root)
        .expect("open")
        .read(PROVISIONING_RECORD_ID)
        .expect("the record reads");
    assert_eq!(
        ProvisioningRecord::parse(&record)
            .expect("parses")
            .latest_exe,
        389_603,
        "the record is the one written before, not the refused one"
    );
}

/// **The container is read by baseId; the archive is not converted.** The
/// shape `[375811, 13290]`.
///
/// Fails on a chain that reads the container by the requested id (the stale
/// original comes back), converts on the archive arm too (the archive's 13290
/// is already converted content), rewrites the id before the read, drops
/// `read_as`, or follows a chain.
#[test]
fn a_base_id_reads_its_file_id_in_the_container_and_itself_in_the_archive() {
    let dir = TempDir::new("convert");
    let root = dir.path().join("eden.container");
    let dat = dir.path().join("Gw.dat");
    let table = the_table();
    write_container(
        &root,
        &[
            (BASE, &b"stale original"[..]),
            (FILE, &b"current"[..]),
            (7_777, &b"no record"[..]),
            (TABLE, &table),
        ],
    );
    write_archive(&dat, &[(BASE, b"archive, already converted")]);

    for game_dat in [None, Some(dat.as_path())] {
        let chain = bootstrap_container_then_legacy(Some(&root), game_dat).expect("assembles");

        let asset = fetch(&chain, BASE).expect("13290 reads as 375811");
        assert_eq!(&*asset.bytes, b"current");
        assert_eq!(
            asset.id,
            AssetId::from_raw(u64::from(BASE)),
            "the id asked for"
        );
        assert_eq!(
            asset.provenance,
            Provenance::LocalContainer {
                generation: match asset.provenance {
                    Provenance::LocalContainer { generation, .. } => generation,
                    _ => u64::MAX,
                },
                read_as: Some(AssetId::from_raw(u64::from(FILE))),
            }
        );

        let direct = fetch(&chain, FILE).expect("375811 reads as itself");
        assert_eq!(&*direct.bytes, b"current");
        assert!(matches!(
            direct.provenance,
            Provenance::LocalContainer { read_as: None, .. }
        ));

        // No record reads as itself.
        assert_eq!(&*fetch(&chain, 7_777).expect("itself").bytes, b"no record");
    }

    // The archive arm is never converted: without a container, 13290 is the
    // archive's own 13290.
    let empty = dir.path().join("no-container");
    std::fs::create_dir_all(&empty).expect("a scratch directory");
    let archive = bootstrap_container_then_legacy(Some(&empty), Some(&dat)).expect("archive");
    assert_eq!(
        &*fetch(&archive, BASE).expect("served").bytes,
        b"archive, already converted"
    );
}

/// **When the container lacks the fileId, the archive answers the baseId**,
/// and `probe` converts too, so a warm or presence check cannot see the stale
/// original.
///
/// Fails on a `NotFound` that names the fileId (a composite would then report
/// the wrong id), or on a `probe` that asks the container for the baseId.
#[test]
fn a_missing_file_id_falls_through_and_probe_converts() {
    let dir = TempDir::new("fallthrough");
    let root = dir.path().join("eden.container");
    let dat = dir.path().join("Gw.dat");
    let table = the_table();
    write_container(&root, &[(BASE, &b"stale original"[..]), (TABLE, &table)]);
    write_archive(&dat, &[(BASE, b"archive, already converted")]);

    let alone = bootstrap_container_then_legacy(Some(&root), None).expect("alone");
    let id = AssetId::from_raw(u64::from(BASE));
    assert_eq!(
        alone.source().probe(id),
        eden_store::asset::Presence::Absent,
        "the container holds 13290's original, not 375811"
    );
    let error = fetch(&alone, BASE).expect_err("375811 is not held");
    assert!(
        matches!(error, StoreError::NotFound { id: missing, .. } if missing == id),
        "{error:?}"
    );

    let both = bootstrap_container_then_legacy(Some(&root), Some(&dat)).expect("both");
    assert_eq!(
        &*fetch(&both, BASE).expect("the archive answers").bytes,
        b"archive, already converted"
    );
}

/// **A batch converts every id**: `fetch_many`, the path `with_prefetch` and
/// the composite's concurrent walk take, goes through the same conversion.
///
/// Fails on a `fetch_many` that reaches the container directly: 13290 would
/// come back as the stale original.
#[test]
fn a_batch_converts_every_id() {
    let dir = TempDir::new("batch");
    let root = dir.path().join("eden.container");
    let table = the_table();
    write_container(
        &root,
        &[
            (BASE, &b"stale original"[..]),
            (FILE, &b"current"[..]),
            (SHARED, &b"stream zero"[..]),
            (TABLE, &table),
        ],
    );
    let chain = bootstrap_container_then_legacy(Some(&root), None).expect("alone");
    let ids = vec![
        AssetId::from_raw(u64::from(BASE)),
        AssetId::from_raw(u64::from(SHARED)),
    ];
    let (send, receive) = std::sync::mpsc::sync_channel(ids.len());
    block_on(chain.source().fetch_many(ids, send));
    let mut got: Vec<(u64, Vec<u8>)> = receive
        .try_iter()
        .map(|c| (c.id.raw(), c.result.expect("served").bytes.to_vec()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (u64::from(BASE), b"current".to_vec()),
            (u64::from(SHARED), b"stream zero".to_vec()),
        ]
    );
}

/// **A container read that fails is surfaced, not replaced by the archive's
/// bytes.** Only `NotFound` falls through.
///
/// Fails on a chain that falls through on any error: the damaged record would
/// come back as the archive's head bytes, a different form under the same id,
/// with no error anywhere.
#[test]
fn a_damaged_container_record_does_not_fall_through_to_the_archive() {
    let dir = TempDir::new("damaged");
    let root = dir.path().join("eden.container");
    let dat = dir.path().join("Gw.dat");
    let big: Vec<u8> = (0..8192u32)
        .map(|i| u8::try_from(i % 251).unwrap_or(0))
        .collect();
    // The damaged record is written first, so the fixed offset below lands in
    // it and not in the table written after it.
    let table = the_table();
    write_container(&root, &[(SHARED, &big[..]), (TABLE, &table)]);
    write_archive(&dat, &[(SHARED, b"head stream")]);

    // The same corruption `tests/provisioning.rs` uses.
    let seg = root.join("heap").join("0000000001.seg");
    let mut raw = std::fs::read(&seg).expect("read segment");
    if let Some(b) = raw.get_mut(4096 + 48 + 10) {
        *b ^= 0xFF;
    }
    std::fs::write(&seg, &raw).expect("write segment");

    let chain = bootstrap_container_then_legacy(Some(&root), Some(&dat)).expect("both open");
    let error = fetch(&chain, SHARED).expect_err("the damaged record must not be served");
    assert!(
        matches!(error, StoreError::Container { .. }),
        "the container's own classification survives, got {error:?}"
    );
}

/// **The offline backfill writes a record the chain then reads, and refuses
/// every unsafe input.**
///
/// Fails on a backfill that records an id the container does not hold or that
/// is not a table, writes while another writer holds the container (a running
/// `-image`), or leaves the container marked unclean.
#[test]
fn the_backfill_records_a_checked_table_and_closes_cleanly() {
    let dir = TempDir::new("backfill");
    let root = dir.path().join("eden.container");
    let table = the_table();
    write_container_with(
        &root,
        &[
            (BASE, &b"stale original"[..]),
            (FILE, &b"current"[..]),
            (TABLE, &table),
        ],
        None,
    );

    let error =
        eden_store::backfill_provisioning_record(&root, BASE, 0).expect_err("13290 is not a table");
    assert!(
        matches!(error, StoreError::DependTable { error: Some(_), .. }),
        "{error:?}"
    );
    let error = eden_store::backfill_provisioning_record(&root, 999_999, 0).expect_err("not held");
    assert!(
        matches!(error, StoreError::DependTable { error: None, .. }),
        "{error:?}"
    );
    {
        let container = Container::open(&root).expect("open");
        let _held = container.open_writer().expect("another writer");
        let error = eden_store::backfill_provisioning_record(&root, TABLE, 0)
            .expect_err("the writer is held");
        assert!(matches!(error, StoreError::Container { .. }), "{error:?}");
    }

    eden_store::backfill_provisioning_record(&root, TABLE, 389_603).expect("backfilled");
    let reopened = Container::open(&root).expect("reopen");
    assert!(!reopened.recovery().unclean_shutdown, "closed cleanly");
    drop(reopened);
    let chain = bootstrap_container_then_legacy(Some(&root), None).expect("now assembles");
    assert_eq!(&*fetch(&chain, BASE).expect("converted").bytes, b"current");
}

/// **The download form is the file's stream 0, and `NotFound` where there is
/// none**: an id the archive does not name, or one too wide to be a file id.
///
/// The reserved record id is answered `NotFound` without a lookup, so a
/// composite never serves a legacy file for it.
///
/// Fails on another error for an absent file, which a caller would not take for
/// "try the next source", and on a narrowing `as u32` in the legacy reader,
/// which would read file id 1.
#[test]
fn the_download_form_is_stream_0_or_not_found() {
    let dir = TempDir::new("download");
    let dat = dir.path().join("Gw.dat");
    write_archive(&dat, &[(1, b"file one")]);
    let archive = eden_store::LegacyArchiveSource::open(&dat).expect("opens");
    let read = |id| archive.read_download_form(AssetId::from_raw(id));
    assert_eq!(&*read(1).expect("held").bytes, b"file one");
    for id in [2, PROVISIONING_RECORD_ID.raw()] {
        let error = read(id).expect_err("not held");
        assert!(matches!(error, StoreError::NotFound { .. }), "{error:?}");
    }
    let error = block_on(eden_store::AssetSource::fetch(
        &archive,
        FetchRequest::one_off(PROVISIONING_RECORD_ID),
    ))
    .expect_err("not a file id");
    assert!(matches!(error, StoreError::NotFound { .. }), "{error:?}");
}

// --------------------------------------------------------------------------
// With an archive named, a container Eden cannot use falls back
// --------------------------------------------------------------------------

/// Every file under `root` with its bytes: what "nothing was written, moved or
/// deleted" is measured against.
#[allow(clippy::expect_used)] // a helper, not a `#[test]` body
fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("read a directory") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let bytes = std::fs::read(&path).expect("read a file");
                out.insert(path, bytes);
            }
        }
    }
    out
}

/// Rewrites every written superblock slot of the container at `root` to
/// format `version` and re-checksums it, so the slot is **intact and merely
/// from another format** (without the re-checksum it would be rejected as a
/// checksum mismatch, which is the corrupt case, not this one). Returns how
/// many slots were rewritten.
#[allow(clippy::expect_used)] // a helper, not a `#[test]` body
fn set_format_version(root: &Path, version: u32) -> usize {
    const SLOT_BYTES: usize = 512;
    const CHECKSUM_AT: usize = 0x1f8;
    let path = root.join("SUPERBLOCK");
    let mut bytes = std::fs::read(&path).expect("read the superblock");
    let mut rewritten = 0usize;
    for slot in bytes.as_chunks_mut::<SLOT_BYTES>().0.iter_mut() {
        let (covered, tail) = slot.split_at_mut(CHECKSUM_AT);
        let (magic, rest) = covered.split_at_mut(8);
        if *magic != *b"EDENSBLK" {
            continue; // a slot never written: rejected as `BadMagic` either way
        }
        let (field, _) = rest.split_at_mut(4);
        field.copy_from_slice(&version.to_le_bytes());
        let checksum = eden_container::format::hash64(covered);
        let (stored, _) = tail.split_at_mut(8);
        stored.copy_from_slice(&checksum.to_le_bytes());
        rewritten = rewritten.saturating_add(1);
    }
    std::fs::write(&path, &bytes).expect("write the superblock");
    rewritten
}

/// One captured `tracing` event.
#[derive(Clone, Debug)]
struct Captured {
    level: tracing::Level,
    target: String,
    fields: Vec<(String, String)>,
}

impl Captured {
    fn field(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Collects every event emitted on the thread it is the default for. Spans
/// are accepted and discarded. Hand-rolled against `tracing`'s own trait, as
/// `eden-client`'s `labels.rs` does: `tracing` is already a dependency, and a
/// manifest row is not this test's to add.
#[derive(Clone, Debug, Default)]
struct Collector {
    events: Arc<Mutex<Vec<Captured>>>,
}

impl tracing::Subscriber for Collector {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let meta = event.metadata();
        if let Ok(mut events) = self.events.lock() {
            events.push(Captured {
                level: *meta.level(),
                target: meta.target().to_owned(),
                fields: fields.0,
            });
        }
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

/// An event's fields, `message` included, as text. A `&str` field is kept
/// as it is, not as its `Debug` (which would quote it).
#[derive(Debug, Default)]
struct Fields(Vec<(String, String)>);

impl tracing::field::Visit for Fields {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.0.push((field.name().to_owned(), value.to_owned()));
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.0.push((field.name().to_owned(), format!("{value:?}")));
    }
}

/// Registers, once per test binary, a dispatcher that takes no event and
/// answers every callsite `Interest::sometimes`, so each event asks its own
/// thread's default. Without it the first thread to reach the warning's
/// callsite with no subscriber (a parallel test here) caches `never` for the
/// process, and [`captured`] sees nothing (`eden-client` `labels.rs`,
/// `keep_interest_per_thread`).
fn keep_interest_per_thread() {
    #[derive(Debug)]
    struct Keeper;
    impl tracing::Subscriber for Keeper {
        fn register_callsite(
            &self,
            _: &'static tracing::Metadata<'static>,
        ) -> tracing::subscriber::Interest {
            tracing::subscriber::Interest::sometimes()
        }
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            false
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {}
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }
    static KEEPER: OnceLock<tracing::Dispatch> = OnceLock::new();
    KEEPER.get_or_init(|| tracing::Dispatch::new(Keeper));
}

/// Runs `f` with a capturing subscriber on this thread.
fn captured<T>(f: impl FnOnce() -> T) -> (T, Vec<Captured>) {
    keep_interest_per_thread();
    let collector = Collector::default();
    let events = Arc::clone(&collector.events);
    let value = tracing::subscriber::with_default(collector, f);
    let records = events.lock().map_or_default(|e| e.clone());
    (value, records)
}

/// The WARN events `bootstrap.rs` emitted. Filtered by target, so a
/// container's own recovery warning (`eden_container`) is not counted.
fn chain_warnings(records: &[Captured]) -> Vec<&Captured> {
    records
        .iter()
        .filter(|r| r.level == tracing::Level::WARN && r.target == "eden_store::bootstrap")
        .collect()
}

/// The checks every skipped container shares: the archive serves alone and
/// says so, one warning with `reason`, nothing under `root` changed, and
/// `archive_unless_container` keeps the archive behind it.
#[allow(clippy::expect_used, clippy::panic)] // a helper, not a `#[test]` body
fn assert_skipped_for_the_archive(name: &str, root: &Path, dat: &Path, reason: &str) -> Captured {
    let before = tree(root);
    let (chain, records) = captured(|| bootstrap_container_then_legacy(Some(root), Some(dat)));
    let chain = match chain {
        Ok(chain) => chain,
        Err(error) => panic!("{name}: the archive serves, got {error:?}"),
    };
    assert_eq!(chain.source_name(), "gw-dat", "{name}");
    assert!(chain.is_network_only(), "{name}: no container behind it");
    assert!(
        !chain.is_read_only(),
        "{name}: no container to be read-only"
    );
    let shared = fetch(&chain, SHARED).expect("the archive holds it");
    assert_eq!(
        &*shared.bytes, b"head stream",
        "{name}: the container is not read"
    );
    assert!(
        matches!(shared.provenance, Provenance::LegacyArchive),
        "{name}: {:?}",
        shared.provenance
    );
    drop(chain);

    let warnings = chain_warnings(&records);
    assert_eq!(warnings.len(), 1, "{name}: one warning, got {records:?}");
    let warning = warnings.first().map(|w| (*w).clone()).expect("one warning");
    assert_eq!(warning.field("reason"), Some(reason), "{name}: {warning:?}");

    assert_eq!(
        eden_store::archive_unless_container(Some(root), Some(dat)),
        Some(dat),
        "{name}: the archive stays behind a container the chain skips"
    );
    assert!(
        tree(root) == before,
        "{name}: nothing under the container is written, moved or deleted"
    );
    warning
}

/// **Corrupt: with an archive named, a container that will not
/// open, whose record will not read, or whose recorded table is missing or
/// will not parse falls back to the archive with one warning
/// (`EDEN-5105`, `reason = "corrupt"`) and is left exactly as it
/// is. With no archive named each is its own typed error.**
///
/// Five containers, each a good one (recorded, its table held) broken one
/// way, and each fixture is pinned by its container-only error first, so a
/// fixture that broke the wrong thing is seen as such:
///
/// | fixture | container-only error |
/// |---|---|
/// | `SUPERBLOCK` clobbered | `Container { "open", Format(NoValidSuperblock { Truncated, Truncated }) }` |
/// | the open segment deleted | `Container { "open", Io }` |
/// | the record's stored bytes flipped | `Container { "local-container", .. }` |
/// | the recorded table not held | `DependTable { table: Some, error: None }` |
/// | the recorded table not a table | `DependTable { error: Some }` |
///
/// Fails on a chain that still propagates any of these with an archive named,
/// that falls back with no archive named, that reads the container anyway (the
/// shared id would come back `stream zero`, or the chain would say
/// `composite`), that warns zero or two times or with another reason, that
/// repairs, rewrites or deletes anything under the container, or an
/// `archive_unless_container` that drops the archive over such a container
/// (agents would then fail on it).
#[test]
fn a_corrupt_container_is_skipped_for_the_named_archive_with_one_warning() {
    type Typed = fn(&StoreError) -> bool;
    let dir = TempDir::new("corrupt");
    let dat = dir.path().join("Gw.dat");
    write_archive(
        &dat,
        &[(SHARED, b"head stream"), (ARCHIVE_ONLY, b"composite")],
    );
    let table = the_table();
    let good = |name: &str| {
        let root = dir.path().join(name);
        write_container(&root, &[(SHARED, &b"stream zero"[..]), (TABLE, &table)]);
        root
    };

    let superblock = good("superblock.container");
    std::fs::write(superblock.join("SUPERBLOCK"), b"not a superblock").expect("clobber");

    let segment = good("segment.container");
    std::fs::remove_file(segment.join("heap").join("0000000001.seg")).expect("delete");

    // The record is the only record, so the first one in the segment: the
    // offset `tests/provisioning.rs` flips lands in its stored bytes.
    let record = dir.path().join("record.container");
    write_container_with(&record, &[], Some(TABLE));
    let seg = record.join("heap").join("0000000001.seg");
    let mut raw = std::fs::read(&seg).expect("read segment");
    if let Some(b) = raw.get_mut(4096 + 48 + 10) {
        *b ^= 0xFF;
    }
    std::fs::write(&seg, &raw).expect("write segment");

    let missing = dir.path().join("missing-table.container");
    write_container(&missing, &[(SHARED, &b"stream zero"[..])]);

    let garbage = dir.path().join("garbage-table.container");
    write_container(
        &garbage,
        &[(SHARED, &b"stream zero"[..]), (TABLE, &b"not a table"[..])],
    );

    let cases: [(&str, &Path, Typed); 5] = [
        ("superblock", &superblock, |e| {
            matches!(
                e,
                StoreError::Container {
                    origin: "open",
                    error: ContainerError::Format(FormatError::NoValidSuperblock {
                        slot0: SlotRejection::Truncated,
                        slot1: SlotRejection::Truncated,
                    }),
                }
            )
        }),
        ("segment", &segment, |e| {
            matches!(
                e,
                StoreError::Container {
                    origin: "open",
                    error: ContainerError::Io { .. },
                }
            )
        }),
        ("record", &record, |e| {
            matches!(
                e,
                StoreError::Container {
                    origin: "local-container",
                    ..
                }
            )
        }),
        ("missing table", &missing, |e| {
            matches!(
                e,
                StoreError::DependTable {
                    table: Some(_),
                    error: None,
                    ..
                }
            )
        }),
        ("garbage table", &garbage, |e| {
            matches!(e, StoreError::DependTable { error: Some(_), .. })
        }),
    ];

    for (name, root, typed) in cases {
        let Err(error) = bootstrap_container_then_legacy(Some(root), None) else {
            panic!("{name}: container only: no fallback");
        };
        assert!(typed(&error), "{name}: container only, got {error:?}");
        assert!(!error.should_fall_through(), "{name}: {error:?}");

        let warning = assert_skipped_for_the_archive(name, root, &dat, "corrupt");
        // The three skips share EDEN-5105, and `reason` tells them
        // apart, so the code alone would also pass the unsupported-version case.
        assert_eq!(
            warning.field("code"),
            Some("EDEN-5105"),
            "{name}: {warning:?}"
        );
        assert_eq!(
            warning.field("reason"),
            Some("corrupt"),
            "{name}: not unsupported-version, {warning:?}"
        );
    }
}

/// **Unsupported version: with an archive named, a container of a
/// format version this build does not read falls back to the archive with one
/// warning (`EDEN-5105`, `reason = "unsupported-version"`) and is left exactly
/// as it is. With no archive named it is the typed error.**
///
/// The fixture is a good container (recorded, table held) whose every
/// written superblock slot names version `FORMAT_VERSION + 1` and is
/// re-checksummed, so it is intact and from another format, not damaged.
///
/// Fails on a chain that propagates the version refusal with an archive named;
/// that classifies it as corrupt (the `reason`) or as an older Eden; that falls
/// back with no archive named; that "upgrades" or rewrites the superblock (the
/// tree); or that reads the container at all.
#[test]
fn an_unsupported_version_container_is_skipped_for_the_named_archive_with_one_warning() {
    let dir = TempDir::new("version");
    let dat = dir.path().join("Gw.dat");
    write_archive(
        &dat,
        &[(SHARED, b"head stream"), (ARCHIVE_ONLY, b"composite")],
    );
    let root = dir.path().join("newer.container");
    let table = the_table();
    write_container(&root, &[(SHARED, &b"stream zero"[..]), (TABLE, &table)]);
    let rewritten = set_format_version(
        &root,
        eden_container::format::FORMAT_VERSION.saturating_add(1),
    );
    assert!(rewritten >= 1, "the fixture holds: a slot was rewritten");

    let error = bootstrap_container_then_legacy(Some(&root), None)
        .expect_err("container only: no fallback");
    assert!(
        matches!(
            error,
            StoreError::Container {
                origin: "open",
                error: ContainerError::Format(FormatError::NoValidSuperblock { slot0, slot1 }),
            } if slot0 == SlotRejection::UnsupportedVersion
                || slot1 == SlotRejection::UnsupportedVersion
        ),
        "{error:?}"
    );

    let warning = assert_skipped_for_the_archive("version", &root, &dat, "unsupported-version");
    assert_eq!(warning.field("code"), Some("EDEN-5105"), "{warning:?}");
}

// --------------------------------------------------------------------------
// the port writes the provisioning record
// --------------------------------------------------------------------------

/// The dependency table and executable in the port fixture's archive,
/// hard-linked with `0x1001` and `0x1006`.
const PORT_TABLE: u32 = 391_833;
const PORT_EXE: u32 = 391_835;
/// Hard-linked with `0x1001` too, and smaller: the group's maximum is wanted.
const PORT_OLDER_ALIAS: u32 = 390_279;
/// A larger id that is a valid table and is linked with nothing: what a
/// "largest table-shaped id" or "largest id" heuristic would pick.
const PORT_DECOY: u32 = 400_000;
/// The kind ids, restated rather than imported (they are crate-private).
const DEPEND_TABLE_KIND: u32 = 0x1001;
const EXECUTABLE_KIND: u32 = 0x1006;

/// **The port records the table and the executable its archive hard-links
/// with `0x1001` and `0x1006`, and the container it makes then assembles on
/// its own**.
///
/// Fails on a port that writes no record (the read of the record fails), takes
/// the group's minimum or first id, ignores the group and takes the largest id
/// or the largest table-shaped one (the decoy), or swaps the two kinds; and on
/// a record the chain cannot assemble from, or a port that leaves the container
/// marked unclean.
#[test]
fn the_port_records_the_table_and_the_executable_its_archive_hard_links() {
    let dir = TempDir::new("port");
    let dat = dir.path().join("Gw.dat");
    let table = the_table();
    write_archive_linked(
        &dat,
        &[
            (SHARED, b"head stream"),
            (PORT_TABLE, &table),
            (PORT_EXE, b"MZ, not really a PE"),
            (PORT_DECOY, &table),
        ],
        &[
            (DEPEND_TABLE_KIND, PORT_TABLE),
            (PORT_OLDER_ALIAS, PORT_TABLE),
            (EXECUTABLE_KIND, PORT_EXE),
        ],
    );
    let root = dir.path().join("ported.container");
    Container::create(&root, ContainerOptions::default()).expect("create");
    let container = Container::open(&root).expect("open");

    let (report, record) =
        eden_store::port_legacy_archive(&container, &dat, eden_store::IngestOptions::default())
            .expect("the port runs");
    let expected = ProvisioningRecord {
        depend_table: PORT_TABLE,
        latest_exe: PORT_EXE,
    };
    assert_eq!(record, expected);
    assert_eq!(report.failed, 0, "{report:?}");
    drop(container);

    let reopened = Container::open(&root).expect("reopen");
    assert!(!reopened.recovery().unclean_shutdown, "closed cleanly");
    let held = reopened
        .read(PROVISIONING_RECORD_ID)
        .expect("the record is held");
    assert_eq!(ProvisioningRecord::parse(&held), Ok(expected));
    drop(reopened);

    let chain = bootstrap_container_then_legacy(Some(&root), None)
        .expect("a ported container assembles on its own");
    assert_eq!(chain.source_name(), "local-container-by-base-id");
    assert_eq!(
        &*fetch(&chain, SHARED).expect("ported").bytes,
        b"head stream",
        "the port holds the archive's head stream"
    );
    drop(chain);
    assert_eq!(
        eden_store::archive_unless_container(Some(&root), Some(&dat)),
        None,
        "a ported container serves alone"
    );
}

/// **An archive that names no dependency table is refused before the
/// container is touched.** Its `0x1001` is a file of its own, holding a valid
/// table, hard-linked with nothing.
///
/// Fails on a port that ingests first and then finds no table (the tree
/// changes), or that records `0x1001` itself or reads its bytes as the table
/// (it returns `Ok`).
#[test]
fn an_archive_that_names_no_dependency_table_is_refused_before_anything_is_written() {
    let dir = TempDir::new("port-no-table");
    let dat = dir.path().join("Gw.dat");
    let table = the_table();
    write_archive(
        &dat,
        &[
            (SHARED, b"head stream"),
            (DEPEND_TABLE_KIND, &table),
            (PORT_TABLE, &table),
        ],
    );
    let root = dir.path().join("unported.container");
    Container::create(&root, ContainerOptions::default()).expect("create");
    let container = Container::open(&root).expect("open");
    let before = tree(&root);

    let error =
        eden_store::port_legacy_archive(&container, &dat, eden_store::IngestOptions::default())
            .expect_err("no table is named");
    assert!(
        matches!(error, eden_store::PortError::NoDependTable),
        "{error:?}"
    );
    assert!(!container.contains(AssetId::from_raw(u64::from(SHARED))));
    drop(container);
    assert!(tree(&root) == before, "nothing is written");
}

/// The file service of [`a_file_the_archive_lacks_comes_from_the_source_behind_it`].
#[derive(Debug, Default)]
struct Behind(Mutex<Vec<u64>>);

impl eden_store::AssetSource for Behind {
    fn name(&self) -> &'static str {
        "behind"
    }

    fn fetch(
        &self,
        req: FetchRequest,
    ) -> eden_store::BoxFuture<'_, Result<eden_store::Asset, StoreError>> {
        if let Ok(mut asked) = self.0.lock() {
            asked.push(req.id.raw());
        }
        Box::pin(async move {
            Ok(eden_store::Asset {
                id: req.id,
                bytes: Arc::from(&b"served"[..]),
                provenance: Provenance::Fixture,
                verification: eden_store::Verification::Unchecked,
            })
        })
    }

    fn probe(&self, _id: AssetId) -> eden_store::Presence {
        eden_store::Presence::Unknown
    }

    fn fetch_many(
        &self,
        _ids: Vec<AssetId>,
        _out: std::sync::mpsc::SyncSender<eden_store::Completion>,
    ) -> eden_store::BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// While a source is served behind an archive, the files the archive does not
/// name come from it, one by one and in a batch; the archive's own do not, and
/// neither does a stream one of them lacks. The archive is not written, and
/// another archive has nothing behind it. **Fails if** the source is asked for
/// what the archive holds, or stays after its guard.
#[test]
fn a_file_the_archive_lacks_comes_from_the_source_behind_it() {
    let dir = TempDir::new("behind");
    let root = dir.path().join("container");
    let (dat, other) = (dir.path().join("Gw.dat"), dir.path().join("Other.dat"));
    write_archive(&dat, &[(7, b"archived")]);
    write_archive(&other, &[(7, b"archived")]);
    let before = std::fs::read(&dat).expect("the archive");
    let behind = Arc::new(Behind::default());
    let serving = eden_store::serve_behind_archive(&dat, Arc::<Behind>::clone(&behind));
    let open = |dat: &Path| {
        let chain = bootstrap_container_then_legacy(Some(&root), Some(dat)).expect("the chain");
        Arc::clone(chain.source())
    };
    let get = |source: &Arc<dyn eden_store::AssetSource>, id: u64| {
        block_on(source.fetch(FetchRequest::one_off(AssetId::from_raw(id))))
            .map(|asset| asset.bytes.to_vec())
    };
    let source = open(&dat);
    assert_eq!(get(&source, 7).expect("held"), b"archived");
    assert!(block_on(source.fetch_stream(AssetId::from_raw(7), 9)).is_err());
    assert_eq!(*behind.0.lock().expect("asked"), Vec::<u64>::new());
    assert_eq!(get(&source, 99).expect("served"), b"served");
    let (out, got) = std::sync::mpsc::sync_channel(2);
    block_on(source.fetch_many([7, 98].map(AssetId::from_raw).to_vec(), out));
    assert_eq!(got.iter().filter(|done| done.result.is_ok()).count(), 2);
    assert_eq!(*behind.0.lock().expect("asked"), [99, 98]);
    assert!(get(&open(&other), 99).is_err(), "another archive");
    drop(serving);
    assert!(get(&open(&dat), 99).is_err(), "no longer served");
    assert_eq!(std::fs::read(&dat).expect("the archive"), before);
}
