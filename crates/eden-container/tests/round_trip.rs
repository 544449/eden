//! The container write path, end to end: create, write, commit, reopen, read.
//!
//! These run on every machine and need nothing but a temp directory.

use crate::common;

use common::{TempDir, pseudorandom};
use eden_container::container::{Container, ContainerOptions};
use eden_container::error::{ContainerError, FormatError};
use eden_container::format::log::index_snapshot_name;
use eden_container::format::superblock::SLOT_BYTES;
use eden_core::AssetId;

/// A small segment size, so segment rolling is reachable without writing a
/// gigabyte. Segment size is an explicitly free tuning parameter,
/// which is what makes this legitimate rather than a hack.
const SMALL_SEGMENT_LOG2: u32 = 16; // 64 KiB

fn options() -> ContainerOptions {
    ContainerOptions {
        segment_bytes_log2: 20, // 1 MiB
        session: 0xABCD,
    }
}

#[test]
fn a_fresh_container_opens_clean_and_empty() {
    let dir = TempDir::new("fresh");
    Container::create(dir.path(), options()).expect("create");
    let c = Container::open(dir.path()).expect("open");

    assert!(c.is_empty());
    assert_eq!(c.len(), 0);
    assert!(
        c.recovery().is_clean(),
        "a container that was never written to must not report recovery: {:?}",
        c.recovery()
    );
    assert_eq!(c.verify().expect("verify").records, 0);
}

#[test]
fn one_asset_round_trips_through_a_reopen() {
    let dir = TempDir::new("one");
    let payload = pseudorandom(1, 4096);
    let id = AssetId::from_raw(0x4d2);

    Container::create(dir.path(), options()).expect("create");
    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        w.put_and_commit(id, &payload).expect("put");
        w.close().expect("close");
    }

    let c = Container::open(dir.path()).expect("reopen");
    assert!(
        c.recovery().is_clean(),
        "a graceful close must leave nothing for recovery: {:?}",
        c.recovery()
    );
    assert_eq!(c.read(id).expect("read"), payload);
    assert!(c.contains(id));
    assert_eq!(c.len(), 1);

    let report = c.verify().expect("verify");
    assert_eq!(report.records, 1);
    assert_eq!(report.plain_bytes, 4096);
}

#[test]
fn a_second_reader_is_frozen_at_open_until_it_refreshes() {
    // Any number of reader processes, at most one writer process: a reader sees
    // later commits only after `refresh`.
    //
    // Two `Container`s over one root, which is what a second process has: no
    // shared state, no shared handles, separate index snapshots. The writer
    // stands in for a running `-image`; the reader stands in for a session
    // loading beside it.
    let dir = TempDir::new("refresh");
    let early = AssetId::from_raw(0x11);
    let late = AssetId::from_raw(0x22);
    let early_bytes = pseudorandom(11, 3000);
    let late_bytes = pseudorandom(22, 5000);

    Container::create(dir.path(), options()).expect("create");
    let writer_side = Container::open(dir.path()).expect("open writer side");
    let mut w = writer_side.open_writer().expect("writer");
    w.put_and_commit(early, &early_bytes).expect("put early");

    // The reader opens *after* the first commit and *before* the second, so
    // "frozen" and "never had it" are distinguishable below.
    let reader = Container::open(dir.path()).expect("open reader side");
    assert!(
        reader.contains(early),
        "committed before this reader opened"
    );
    assert_eq!(reader.read(early).expect("read early"), early_bytes);
    let generation_at_open = reader.generation();

    // A reader takes no writer and no lock, which is the property that lets it
    // exist beside a live one at all.
    //
    // `writer_outstanding` is a field of `Container`, so two `Container`s over
    // one root hold two independent flags: what refuses here is the OS lock in
    // `open_exclusive` (a share mode on Windows, `flock` on unix).
    assert!(
        reader.open_writer().is_err(),
        "the writer is held elsewhere, and a reader must not be able to take it"
    );

    w.put_and_commit(late, &late_bytes).expect("put late");

    // Frozen until refreshed.
    assert!(
        !reader.contains(late),
        "a reader's index is a snapshot: without a re-read it cannot see this"
    );
    assert_eq!(reader.generation(), generation_at_open);

    assert!(
        reader.refresh().expect("refresh"),
        "the generation advanced"
    );
    assert!(reader.contains(late), "and now the commit is visible");
    assert_eq!(reader.read(late).expect("read late"), late_bytes);
    assert_eq!(reader.read(early).expect("read early again"), early_bytes);
    assert!(reader.generation() > generation_at_open);

    // Nothing to adopt is not an error, and does not cost the index parse.
    assert!(
        !reader.refresh().expect("refresh again"),
        "a second refresh with no commit in between must report no change"
    );

    // A refresh must also survive the writer rewriting the index generation
    // out from under it -- the checkpoint case the design keeps the old files for.
    w.checkpoint().expect("checkpoint");
    assert!(reader.refresh().expect("refresh past a checkpoint"));
    assert_eq!(
        reader.read(late).expect("read after checkpoint"),
        late_bytes
    );

    w.close().expect("close");
    drop(reader);
    drop(writer_side);
}

#[test]
fn both_codecs_round_trip_and_the_container_picks_between_them() {
    // Choosing the codec is the container's decision and
    // nobody else's. There is no API to pass one in, so this asserts on the
    // *outcome* -- both shapes read back byte-exactly.
    let dir = TempDir::new("codecs");
    let compressible = vec![0x5Au8; 8192];
    let incompressible = pseudorandom(2, 8192);

    Container::create(dir.path(), options()).expect("create");
    let c = Container::open(dir.path()).expect("open");
    let mut w = c.open_writer().expect("writer");
    w.put(AssetId::from_raw(1), &compressible).expect("put");
    w.put(AssetId::from_raw(2), &incompressible).expect("put");
    w.commit(eden_container::format::superblock::OpKind::Ingest)
        .expect("commit");

    assert_eq!(c.read(AssetId::from_raw(1)).expect("read"), compressible);
    assert_eq!(c.read(AssetId::from_raw(2)).expect("read"), incompressible);

    let report = c.verify().expect("verify");
    assert_eq!(report.records, 2);
    assert!(
        report.stored_bytes < report.plain_bytes,
        "the compressible half must actually have compressed: stored {} plain {}",
        report.stored_bytes,
        report.plain_bytes
    );
}

#[test]
fn an_empty_payload_round_trips() {
    let dir = TempDir::new("empty-payload");
    Container::create(dir.path(), options()).expect("create");
    let c = Container::open(dir.path()).expect("open");
    let mut w = c.open_writer().expect("writer");
    w.put_and_commit(AssetId::from_raw(7), &[]).expect("put");
    assert_eq!(
        c.read(AssetId::from_raw(7)).expect("read"),
        Vec::<u8>::new()
    );
}

#[test]
fn many_assets_round_trip_and_the_index_stays_searchable() {
    let dir = TempDir::new("many");
    Container::create(dir.path(), options()).expect("create");

    // Deliberately not in ascending id order: the index is binary-searched, so
    // an insertion that failed to keep it sorted would not error -- it would
    // return the wrong asset.
    let ids: Vec<u64> = (0..200u64).map(|i| (i * 7919) % 1013).collect();
    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        for &id in &ids {
            w.put(AssetId::from_raw(id), &pseudorandom(id, 512))
                .expect("put");
        }
        w.close().expect("close");
    }

    let c = Container::open(dir.path()).expect("reopen");
    let mut seen = std::collections::HashSet::new();
    for &id in &ids {
        if !seen.insert(id) {
            continue; // the id sequence has one collision at 0; a rebind is fine
        }
        assert_eq!(
            c.read(AssetId::from_raw(id)).expect("read"),
            pseudorandom(id, 512),
            "asset {id} came back wrong"
        );
    }
    assert_eq!(
        usize::try_from(c.verify().expect("verify").records).expect("64-bit"),
        seen.len()
    );
}

#[test]
fn a_rebind_supersedes_the_previous_payload() {
    let dir = TempDir::new("rebind");
    let id = AssetId::from_raw(99);
    Container::create(dir.path(), options()).expect("create");
    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        w.put_and_commit(id, b"first").expect("put");
        w.put_and_commit(id, b"second").expect("put");
        w.close().expect("close");
    }
    let c = Container::open(dir.path()).expect("reopen");
    assert_eq!(c.read(id).expect("read"), b"second");
    assert_eq!(c.len(), 1, "a rebind is not a second entry");
}

#[test]
fn a_tombstoned_asset_stops_reading_back() {
    let dir = TempDir::new("tombstone");
    let id = AssetId::from_raw(5);
    Container::create(dir.path(), options()).expect("create");
    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        w.put_and_commit(id, b"gone soon").expect("put");
        w.tombstone(id).expect("tombstone");
        w.commit(eden_container::format::superblock::OpKind::Compact)
            .expect("commit");
        w.close().expect("close");
    }
    let c = Container::open(dir.path()).expect("reopen");
    assert!(matches!(c.read(id), Err(ContainerError::NotFound(_))));
    assert!(!c.contains(id));
    let report = c.verify().expect("verify");
    assert_eq!(report.records, 0);
    assert_eq!(report.tombstones, 1);
}

#[test]
fn reading_an_absent_id_is_not_found_rather_than_a_panic() {
    let dir = TempDir::new("absent");
    Container::create(dir.path(), options()).expect("create");
    let c = Container::open(dir.path()).expect("open");
    assert!(matches!(
        c.read(AssetId::from_raw(1)),
        Err(ContainerError::NotFound(_))
    ));
}

#[test]
fn only_one_writer_at_a_time() {
    // The design's "by type" half. The file lock is the other half and is exercised
    // only where the OS provides it; this is the one that holds everywhere.
    let dir = TempDir::new("one-writer");
    Container::create(dir.path(), options()).expect("create");
    let c = Container::open(dir.path()).expect("open");
    let first = c.open_writer().expect("first writer");
    assert!(matches!(
        c.open_writer(),
        Err(ContainerError::WriterLocked { .. })
    ));
    drop(first);
    // And the slot is released, so a writer can be taken again.
    let _second = c
        .open_writer()
        .expect("second writer after the first drops");
}

#[test]
fn uncommitted_writes_are_invisible_and_recovered_as_garbage() {
    // The cancellation contract, satisfied by the
    // commit protocol rather than by unwinding logic: an abandoned writer
    // leaves unreferenced bytes past the high-water mark, and recovery
    // truncates them.
    let dir = TempDir::new("uncommitted");
    Container::create(dir.path(), options()).expect("create");
    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        w.put_and_commit(AssetId::from_raw(1), b"committed")
            .expect("put");
        w.put(AssetId::from_raw(2), b"never committed")
            .expect("put");
        // No commit, no close: exactly what a dropped future or a SIGKILL
        // leaves behind, minus the kill.
    }

    let c = Container::open(dir.path()).expect("reopen");
    assert_eq!(c.read(AssetId::from_raw(1)).expect("read"), b"committed");
    assert!(matches!(
        c.read(AssetId::from_raw(2)),
        Err(ContainerError::NotFound(_))
    ));
    assert!(
        c.recovery().segment_orphan_bytes > 0,
        "recovery must name what it is about to discard, not discard it silently"
    );
    assert!(
        c.recovery().unclean_shutdown,
        "no graceful close happened, and the clean-shutdown bit must say so"
    );
    c.verify()
        .expect("verify still passes over the committed set");
}

#[test]
fn a_checkpoint_publishes_a_snapshot_and_the_container_reopens_from_it() {
    let dir = TempDir::new("checkpoint");
    Container::create(dir.path(), options()).expect("create");
    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        for id in 0..20u64 {
            w.put_and_commit(AssetId::from_raw(id), &pseudorandom(id, 128))
                .expect("put");
        }
        w.checkpoint().expect("checkpoint");
        w.put_and_commit(AssetId::from_raw(100), b"after the checkpoint")
            .expect("put");
        w.close().expect("close");
    }

    let c = Container::open(dir.path()).expect("reopen");
    for id in 0..20u64 {
        assert_eq!(
            c.read(AssetId::from_raw(id)).expect("read"),
            pseudorandom(id, 128),
            "asset {id} did not survive the checkpoint"
        );
    }
    assert_eq!(
        c.read(AssetId::from_raw(100)).expect("read"),
        b"after the checkpoint"
    );
    assert_eq!(c.verify().expect("verify").records, 21);
}

#[test]
fn segments_roll_and_assets_in_a_sealed_segment_still_read() {
    // Sealed segments are immutable forever -- the load-bearing
    // invariant. This is the cheapest test that the roll actually happened and
    // that the reader follows an entry into a segment it is no longer
    // appending to.
    let dir = TempDir::new("roll");
    Container::create(
        dir.path(),
        ContainerOptions {
            segment_bytes_log2: SMALL_SEGMENT_LOG2,
            session: 1,
        },
    )
    .expect("create");

    let c = Container::open(dir.path()).expect("open");
    let mut w = c.open_writer().expect("writer");
    for id in 0..32u64 {
        w.put(AssetId::from_raw(id), &pseudorandom(id, 4096))
            .expect("put");
    }
    w.close().expect("close");

    let heap = dir.join("heap");
    let segments = std::fs::read_dir(&heap)
        .expect("read heap")
        .filter_map(Result::ok)
        .count();
    assert!(
        segments > 1,
        "64 KiB segments and 128 KiB of payload must have rolled; found {segments}"
    );

    let c = Container::open(dir.path()).expect("reopen");
    for id in 0..32u64 {
        assert_eq!(
            c.read(AssetId::from_raw(id)).expect("read"),
            pseudorandom(id, 4096),
            "asset {id} in a sealed segment"
        );
    }
    c.verify().expect("verify across segments");
}

#[test]
fn a_corrupted_payload_byte_fails_the_record_checksum() {
    // The third check: XXH3-64 over the *stored* bytes, detecting a
    // bad disk or a sync client rewriting a segment. Not the content digest,
    // and not the wire CRC.
    let dir = TempDir::new("corrupt");
    let id = AssetId::from_raw(3);
    Container::create(dir.path(), options()).expect("create");
    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        w.put_and_commit(id, &pseudorandom(9, 2048)).expect("put");
        w.close().expect("close");
    }

    // Flip a byte deep inside the first record's payload, past the 4 KiB
    // segment header and the 48-byte record header.
    let seg = dir.join("heap").join("0000000001.seg");
    let mut bytes = std::fs::read(&seg).expect("read segment");
    let at = 4096 + 48 + 100;
    if let Some(b) = bytes.get_mut(at) {
        *b ^= 0xFF;
    }
    std::fs::write(&seg, &bytes).expect("write segment");

    let c = Container::open(dir.path()).expect("reopen");
    let err = c.read(id).unwrap_err();
    assert!(
        matches!(
            err,
            ContainerError::Format(FormatError::ChecksumMismatch { .. })
        ),
        "expected a stored-bytes checksum failure, got {err}"
    );
    assert!(
        c.verify().is_err(),
        "verify is the reference and must agree"
    );
}

#[test]
fn a_container_from_an_unknown_format_version_is_refused_in_full() {
    // Refused at open, in full, with a typed error --
    // never partially read, never best-effort. That refusal is what makes the
    // index entry's reserved bytes sound rather than a liability.
    let dir = TempDir::new("version");
    Container::create(dir.path(), options()).expect("create");

    let sb_path = dir.join("SUPERBLOCK");
    let mut file = std::fs::read(&sb_path).expect("read superblock");
    // Bump the version in slot 1 (where a new container's generation 1 sits)
    // and re-checksum, so the slot is *intact* and merely from another format.
    // Without the re-checksum this would fail as a torn write and the test
    // would pass for the wrong reason.
    let (_, bytes) = file.split_at_mut(SLOT_BYTES);
    {
        let (_, rest) = bytes.split_at_mut(8);
        let (version, _) = rest.split_at_mut(4);
        version.copy_from_slice(&99u32.to_le_bytes());
    }
    let sum = {
        let (covered, _) = bytes.split_at(0x1f8);
        eden_container::format::hash64(covered)
    };
    {
        let (_, tail) = bytes.split_at_mut(0x1f8);
        let (slot, _) = tail.split_at_mut(8);
        slot.copy_from_slice(&sum.to_le_bytes());
    }
    std::fs::write(&sb_path, &file).expect("write superblock");

    let err = Container::open(dir.path()).unwrap_err();
    assert!(
        matches!(
            err,
            ContainerError::Format(FormatError::NoValidSuperblock { .. })
        ),
        "expected both slots rejected (slot 0 was never written), got {err}"
    );
}

#[test]
fn a_torn_first_commit_leaves_the_created_generation_to_open() {
    let dir = TempDir::new("first-commit");
    Container::create(dir.path(), options()).expect("create");
    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        w.put_and_commit(AssetId::from_raw(7), &pseudorandom(7, 256))
            .expect("commit");
        // Dropped without `close`: the commit is the only superblock write.
    }
    let written = {
        let c = Container::open(dir.path()).expect("reopen");
        assert_eq!(c.generation(), 2);
        c.recovery().slot_chosen
    };

    // Tear the slot the first commit wrote; the created slot must survive.
    let sb_path = dir.join("SUPERBLOCK");
    let mut bytes = std::fs::read(&sb_path).expect("read superblock");
    let at = written.saturating_mul(SLOT_BYTES).saturating_add(0x20);
    let byte = bytes.get_mut(at).expect("slot byte");
    *byte ^= 0xFF;
    std::fs::write(&sb_path, &bytes).expect("write superblock");

    let c = Container::open(dir.path()).expect("the created generation must still open");
    assert_eq!(c.generation(), 1);
}

#[test]
fn a_container_created_with_its_first_slot_filled_still_opens_and_commits() {
    // Containers made by earlier builds hold generation 1 in slot 0.
    let dir = TempDir::new("old-layout");
    Container::create(dir.path(), options()).expect("create");
    let sb_path = dir.join("SUPERBLOCK");
    let bytes = std::fs::read(&sb_path).expect("read superblock");
    let (first, second) = bytes.split_at(SLOT_BYTES);
    let filled = if first.iter().all(|&b| b == 0) {
        second
    } else {
        first
    };
    let mut old = vec![0u8; bytes.len()];
    old.get_mut(..SLOT_BYTES)
        .expect("slot 0")
        .copy_from_slice(filled);
    std::fs::write(&sb_path, &old).expect("write superblock");

    let id = AssetId::from_raw(9);
    let payload = pseudorandom(9, 512);
    {
        let c = Container::open(dir.path()).expect("open");
        assert_eq!((c.generation(), c.recovery().slot_chosen), (1, 0));
        let mut w = c.open_writer().expect("writer");
        w.put_and_commit(id, &payload).expect("commit");
        w.close().expect("close");
    }
    let c = Container::open(dir.path()).expect("reopen");
    assert_eq!(c.read(id).expect("read"), payload);
}

#[test]
fn a_writer_starts_from_the_commits_another_handle_made_since_open() {
    let dir = TempDir::new("two-handles");
    Container::create(dir.path(), options()).expect("create");
    let late = Container::open(dir.path()).expect("open, then left behind");
    let (first, second) = (AssetId::from_raw(1), AssetId::from_raw(2));
    {
        let other = Container::open(dir.path()).expect("open the other handle");
        let mut w = other.open_writer().expect("writer");
        w.put_and_commit(first, &pseudorandom(1, 512))
            .expect("commit through the other handle");
        w.close().expect("close");
    }
    {
        let mut w = late.open_writer().expect("writer from the late handle");
        w.put_and_commit(second, &pseudorandom(2, 512))
            .expect("commit through the late handle");
        w.close().expect("close");
    }
    let c = Container::open(dir.path()).expect("reopen");
    assert_eq!(c.read(first).expect("first"), pseudorandom(1, 512));
    assert_eq!(c.read(second).expect("second"), pseudorandom(2, 512));
}

#[test]
fn creating_over_an_existing_container_is_refused_and_keeps_its_data() {
    let dir = TempDir::new("create-over");
    let id = AssetId::from_raw(3);
    let payload = pseudorandom(3, 1024);
    Container::create(dir.path(), options()).expect("create");
    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        w.put_and_commit(id, &payload).expect("put");
        w.close().expect("close");
    }

    let err = Container::create(dir.path(), options())
        .expect_err("a second create must not overwrite the container");
    assert!(matches!(err, ContainerError::Io { .. }), "{err:?}");
    let c = Container::open(dir.path()).expect("reopen");
    assert_eq!(c.read(id).expect("read"), payload);
    drop(c);

    // A lost superblock is the case a caller's existence check does not see.
    let segment = dir.path().join("heap").join("0000000001.seg");
    let before = std::fs::metadata(&segment).expect("segment").len();
    std::fs::remove_file(dir.join("SUPERBLOCK")).expect("remove the superblock");
    Container::create(dir.path(), options())
        .expect_err("create must not truncate a segment that holds data");
    assert_eq!(std::fs::metadata(&segment).expect("segment").len(), before);
}

#[test]
fn a_first_create_cut_short_is_created_again() {
    // What a crash inside the first `create` leaves: a header-only segment,
    // the empty index snapshot (here torn), the empty log, no superblock.
    let dir = TempDir::new("create-cut");
    Container::create(dir.path(), options()).expect("create");
    std::fs::remove_file(dir.join("SUPERBLOCK")).expect("remove the superblock");
    let snapshot = dir.path().join("index").join(index_snapshot_name(0));
    let len = std::fs::metadata(&snapshot).expect("snapshot").len();
    std::fs::File::options()
        .write(true)
        .open(&snapshot)
        .and_then(|f| f.set_len(len.div_euclid(2)))
        .expect("tear the snapshot");

    Container::create(dir.path(), options()).expect("a root holding no data is created again");
    let id = AssetId::from_raw(4);
    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        w.put_and_commit(id, b"after the second create")
            .expect("put");
        w.close().expect("close");
    }
    let c = Container::open(dir.path()).expect("reopen");
    assert_eq!(c.read(id).expect("read"), b"after the second create");
}

#[test]
fn a_lock_held_through_another_handle_is_writer_locked() {
    // Two handles on one root have two writer flags, so only `LOCK` stands
    // between them: what another process meets.
    let dir = TempDir::new("lock-held");
    Container::create(dir.path(), options()).expect("create");
    let holder = Container::open(dir.path()).expect("open");
    let _held = holder.open_writer().expect("first writer");
    let other = Container::open(dir.path()).expect("open the other handle");
    let err = other.open_writer().err();
    assert!(
        matches!(err, Some(ContainerError::WriterLocked { pid: None, .. })),
        "{err:?}"
    );
}

#[test]
fn a_superblock_naming_a_missing_generation_falls_back_to_the_other_slot() {
    let dir = TempDir::new("fallback-slot");
    let id = AssetId::from_raw(5);
    let payload = pseudorandom(5, 512);
    Container::create(dir.path(), options()).expect("create");
    let checkpointed = {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        w.put_and_commit(id, &payload).expect("put");
        let generation = c.generation();
        w.checkpoint().expect("checkpoint");
        // Dropped without `close`: the newer slot names the checkpoint's
        // generation and the older slot the one before it.
        generation
    };
    let index = dir.path().join("index");
    std::fs::remove_file(index.join(index_snapshot_name(checkpointed)))
        .expect("remove the checkpoint's snapshot");

    let c = Container::open(dir.path()).expect("the older slot must open");
    assert_eq!(c.generation(), checkpointed);
    assert_eq!(c.read(id).expect("read"), payload);
    drop(c);

    // The writer starts from the older slot, and its commit replaces the
    // slot that named the missing file.
    let next = AssetId::from_raw(6);
    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        w.put_and_commit(next, b"after the fallback").expect("put");
        w.close().expect("close");
    }
    let c = Container::open(dir.path()).expect("reopen");
    assert_eq!(c.read(id).expect("read"), payload);
    assert_eq!(c.read(next).expect("read"), b"after the fallback");
}
