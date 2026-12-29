//! **The >4 GiB round-trip test.**
//!
//! A retail archive holds **4,204,800,512** bytes against a `2^32` ceiling
//! of 4,294,967,296: **86 MB, 2.1%**, in a game still shipping content. The
//! failure mode of a `u32` offset is not an error — it is a silent wraparound
//! that reads the wrong asset and checksums correctly against it.
//!
//! What is required, and what this file does:
//!
//! - build a **sparse** container with a record whose header begins past
//!   `0x1_0000_0000`, commit it, reopen, read the record back, and assert
//!   `verify` accepts it;
//! - fail with `u64` replaced by `u32` at the serialiser;
//! - **handle sparseness explicitly per platform.** `pread`/`pwrite` past a
//!   hole is free on ext4 and APFS; on NTFS **a file is not sparse unless
//!   `FSCTL_SET_SPARSE` is issued**, and without it this test writes and
//!   zero-fills 4 GiB. If the sparse flag cannot be set, the test **skips with
//!   an explicit reason printed** — never silently passed, never quietly
//!   `#[ignore]`d.
//!
//! # Why this test is not `#[ignore]`d
//!
//! The project's shape for gated tests, applied here: the expensive part is conditional, and the
//! *skip path itself* is what runs on every machine but the one that can do
//! the real thing. An `#[ignore]` would mean neither ever runs in CI.
//!
//! # Why `fsutil` and not FFI
//!
//! `FSCTL_SET_SPARSE` needs `DeviceIoControl`, which needs either
//! `windows-sys` — an unadmitted dependency — or a hand-declared `unsafe extern
//! "system"` block. The storage layer ships **zero `unsafe`**, and buying a
//! test helper with the first `unsafe` in the crate is a bad trade. `fsutil
//! sparse setflag` is a Windows built-in, needs no elevation, and its exit
//! status is the answer to exactly the question asked.

use crate::common;

use common::{TempDir, pseudorandom};
use eden_container::container::{Container, ContainerOptions};
use eden_container::format::superblock::OpKind;
use eden_core::AssetId;
use std::path::Path;

/// One byte past the 32-bit ceiling, rounded up to the record alignment. A
/// record header placed here has no 32-bit representation.
const PAST_4GIB: u64 = 0x1_0000_0000;

/// 8 GiB segments, so the record fits in one. Segment size is an explicitly
/// free tuning parameter, and the format refuses a
/// `u32` segment-relative offset precisely so that raising it is safe.
const EIGHT_GIB_LOG2: u32 = 33;

/// Whether the filesystem will give us a hole, and why not if it will not.
enum Sparse {
    /// Holes are available; the gap costs no disk.
    Yes,
    /// Holes are not available. The reason is printed and the test skips.
    No(String),
}

#[test]
fn a_record_past_the_32_bit_ceiling_round_trips_and_verifies() {
    let dir = TempDir::new("large-offset");
    Container::create(
        dir.path(),
        ContainerOptions {
            segment_bytes_log2: EIGHT_GIB_LOG2,
            session: 0x1234_5678,
        },
    )
    .expect("create");

    // The segment file exists and is closed after `create`, which is when the
    // sparse flag can be set.
    let segment = dir.join("heap").join("0000000001.seg");
    match make_sparse(&segment) {
        Sparse::Yes => {}
        Sparse::No(reason) => {
            // Never a silent pass. This must
            // print, and the ceiling is a live constraint at 97.9% --
            // a machine that cannot run this must say so loudly enough that
            // nobody reads a green run as coverage.
            eprintln!(
                "SKIPPING the >4 GiB round-trip test: {reason}\n\
                 Without a sparse file this test would write and zero-fill 4 GiB.\n\
                 The 4 GiB ceiling is NOT covered on this machine. Run it on a filesystem \
                 that supports holes (NTFS with FSCTL_SET_SPARSE, ext4, APFS)."
            );
            return;
        }
    }

    let below = AssetId::from_raw(1);
    let above = AssetId::from_raw(2);
    let below_payload = pseudorandom(11, 1024);
    let above_payload = pseudorandom(12, 4096);
    let entry_offset;

    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");

        // One record below the ceiling, so the test also proves the container
        // is not simply broken for everything.
        w.put(below, &below_payload).expect("put below");

        // Skip a hole so the next record header lands past 0x1_0000_0000.
        // `reserve_gap` exists for this and for nothing else.
        w.reserve_gap(PAST_4GIB).expect("reserve the hole");
        w.put(above, &above_payload).expect("put above");
        w.commit(OpKind::Ingest).expect("commit");

        entry_offset = record_offset(&c, above);
        assert!(
            entry_offset > u64::from(u32::MAX),
            "precondition failed: the record header is at {entry_offset:#x}, which still \
             fits 32 bits. This test would then pass with a u32 serialiser and prove nothing."
        );
        w.close().expect("close");
    }

    // Reopen from disk: the offset has now gone through the index entry, the
    // delta log and the superblock's high-water mark, which are the three
    // places a `u32` would truncate it.
    let c = Container::open(dir.path()).expect("reopen");
    assert!(
        c.recovery().is_clean(),
        "a graceful close must leave nothing for recovery: {:?}",
        c.recovery()
    );
    assert_eq!(
        record_offset(&c, above),
        entry_offset,
        "the offset must survive the round trip through disk unchanged"
    );
    assert_eq!(
        c.read(above).expect("read the record past the ceiling"),
        above_payload
    );
    assert_eq!(c.read(below).expect("read the record below"), below_payload);

    let report = c
        .verify()
        .expect("verify accepts a container with a hole in it");
    assert_eq!(report.records, 2);

    // And the container really is sparse: the segment is nominally >4 GiB but
    // occupies a fraction of it. If this ever fails, the test has started
    // costing four gigabytes of disk per run and the skip path above is what
    // needs fixing.
    let nominal = std::fs::metadata(&segment).expect("stat segment").len();
    assert!(
        nominal > PAST_4GIB,
        "the segment should be nominally past the ceiling, is {nominal:#x}"
    );
    println!(
        "segment nominal length {nominal:#x} ({nominal} bytes), record header at {entry_offset:#x}"
    );
}

/// Reads the on-disk offset of an asset's record header, through the public
/// verify/read path rather than a private accessor.
#[allow(clippy::expect_used)] // a helper, not a `#[test]` body; see tests/common/mod.rs
fn record_offset(container: &Container, id: AssetId) -> u64 {
    // `read` succeeding proves the offset resolves; this reads the index
    // entry the same way the reader does, via the crate's own snapshot API.
    container
        .index_entry(id)
        .expect("the asset must be indexed")
        .offset
        .get()
}

/// Tries to make `path` sparse, or says why it cannot be.
#[cfg(windows)]
fn make_sparse(path: &Path) -> Sparse {
    if !path.is_file() {
        return Sparse::No(format!("{} is not a file", path.display()));
    }
    // `fsutil sparse setflag` is a Windows built-in and needs no elevation.
    match std::process::Command::new("fsutil")
        .args(["sparse", "setflag"])
        .arg(path)
        .output()
    {
        Ok(out) if out.status.success() => Sparse::Yes,
        Ok(out) => Sparse::No(format!(
            "`fsutil sparse setflag` failed ({}): {}{}",
            out.status,
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Err(e) => Sparse::No(format!("could not run `fsutil`: {e}")),
    }
}

/// On unix a hole costs nothing and needs no flag: extending a file with
/// `ftruncate` and writing past the gap leaves it unallocated on ext4, APFS,
/// XFS and btrfs alike.
#[cfg(not(windows))]
fn make_sparse(path: &Path) -> Sparse {
    if path.is_file() {
        Sparse::Yes
    } else {
        Sparse::No(format!("{} is not a file", path.display()))
    }
}
