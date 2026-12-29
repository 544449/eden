//! [`Container::check`]: every record read, every damaged one named, nothing written.

use crate::common;

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use common::{TempDir, pseudorandom};
use eden_container::container::{Container, ContainerOptions};
use eden_core::AssetId;

/// Records in the test container, over a few 64 KiB segments.
const RECORDS: u64 = 100;

#[expect(clippy::expect_used, reason = "a test helper, not a `#[test]` body")]
fn filled(dir: &TempDir) {
    let options = ContainerOptions {
        segment_bytes_log2: 16,
        session: 1,
    };
    Container::create(dir.path(), options).expect("create");
    let container = Container::open(dir.path()).expect("open");
    let mut writer = container.open_writer().expect("writer");
    for id in 0..RECORDS {
        let bytes = pseudorandom(id, 4096);
        writer.put(AssetId::from_raw(id), &bytes).expect("put");
    }
    writer.close().expect("close");
}

/// Flips one stored byte of record `id`.
#[expect(clippy::expect_used, reason = "a test helper, not a `#[test]` body")]
fn damage(dir: &TempDir, id: u64) {
    let container = Container::open(dir.path()).expect("open");
    let entry = container
        .index_entry(AssetId::from_raw(id))
        .expect("an entry");
    let path = dir.join("heap").join(format!("{:010}.seg", entry.segment));
    let mut bytes = std::fs::read(&path).expect("the segment");
    let at = usize::try_from(entry.offset.get().saturating_add(48 + 100)).expect("64-bit");
    *bytes.get_mut(at).expect("inside the record") ^= 0xFF;
    std::fs::write(&path, &bytes).expect("write");
}

/// Two damaged records in different segments are both named, on one thread and
/// on four; all the others count as read, and the progress reaches the total.
/// Catches a check that ends at its first damaged record, or counts it out.
#[test]
fn a_check_names_every_damaged_record() {
    let dir = TempDir::new("check");
    filled(&dir);
    damage(&dir, 7);
    damage(&dir, 83);
    let container = Container::open(dir.path()).expect("open");
    for threads in [1, 4] {
        let first = Mutex::new(None);
        let most = AtomicU64::new(0);
        let progress = |done: u64, total: u64| {
            assert_eq!(total, RECORDS);
            first.lock().expect("lock").get_or_insert(done);
            most.fetch_max(done, Ordering::Relaxed);
        };
        let report = container.check(threads, &progress, &|| false);
        assert_eq!(
            report.damaged,
            [7, 83].map(AssetId::from_raw),
            "{threads} threads"
        );
        assert_eq!((report.records, report.checked), (RECORDS, RECORDS));
        assert!(!report.stopped);
        assert_eq!(*first.lock().expect("lock"), Some(0), "from the start");
        assert_eq!(most.into_inner(), RECORDS);
    }
}

/// A stopped check says so, with what it read so far. Catches a Stop that is
/// not looked at, or a partial check reported as a whole one.
#[test]
fn a_stopped_check_says_how_far_it_came() {
    let dir = TempDir::new("check-stop");
    filled(&dir);
    let container = Container::open(dir.path()).expect("open");
    let read = AtomicU64::new(0);
    let report = container.check(1, &|done, _| read.store(done, Ordering::Relaxed), &|| {
        read.load(Ordering::Relaxed) >= 10
    });
    assert!(report.stopped);
    assert_eq!((report.records, report.checked), (RECORDS, 10));
}
