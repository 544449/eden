//! The check job over a small container written here.

use std::path::Path;
use std::time::{Duration, Instant};

use eden_container::{Container, ContainerOptions};
use eden_core::AssetId;

use super::CheckJob;
use crate::setup::machine::{CheckedFiles, Event, code};
use crate::setup::test_dir::{TempDir, snapshot};

/// A container of `files` files under ids `1..=files`, each with its own bytes.
fn filled(root: &Path, files: u8) {
    let options = ContainerOptions {
        segment_bytes_log2: 20,
        session: 1,
    };
    Container::create(root, options).expect("create");
    let container = Container::open(root).expect("open");
    let mut writer = container.open_writer().expect("writer");
    for n in 1..=files {
        writer
            .put_and_commit(AssetId::from_raw(u64::from(n)), &[n; 64])
            .expect("put");
    }
    writer.close().expect("close");
}

fn finish(job: &mut CheckJob) -> Vec<Event> {
    let started = Instant::now();
    let mut events = Vec::new();
    while !job.is_finished() {
        assert!(started.elapsed() < Duration::from_secs(20), "{events:?}");
        events.extend(job.poll());
        std::thread::sleep(Duration::from_millis(1));
    }
    events
}

/// The job ends with the count of all files, after progress that reached it, and leaves the
/// container's files as they were; a folder with no container is a coded failure.
/// Catches a check that writes, one that ends before its last file, or a silent failure.
#[test]
fn the_check_job_counts_every_file_and_writes_nothing() {
    let dir = TempDir::new("check-job");
    filled(dir.path(), 9);
    let before = snapshot(dir.path());
    let events = finish(&mut CheckJob::start(dir.path().to_path_buf()));
    let [
        ..,
        Event::Progress { done: 9, total: 9 },
        Event::CheckDone(end),
    ] = events.as_slice()
    else {
        panic!("{events:?}");
    };
    let all = CheckedFiles {
        checked: 9,
        total: 9,
        damaged: 0,
        stopped: false,
    };
    assert_eq!(*end, all);
    assert!(snapshot(dir.path()) == before, "the container changed");

    let none = TempDir::new("check-none");
    let events = finish(&mut CheckJob::start(none.path().to_path_buf()));
    assert!(
        matches!(events.as_slice(), [Event::JobFailed(p)] if p.code == code::SESSION_ERROR),
        "{events:?}"
    );
}
