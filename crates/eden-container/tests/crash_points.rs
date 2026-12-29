//! A crash at every byte a commit and a checkpoint write.
//!
//! Both write their files one after the other, each synced before the next is
//! touched. So what a crash can leave is enumerable: the files before the one
//! being written are whole, that one is cut at some byte, and the rest are
//! untouched. Every such state must open with every committed asset readable,
//! and must take further commits.

use crate::common;

use std::collections::BTreeMap;
use std::path::Path;

use common::{TempDir, pseudorandom};
use eden_container::container::{Container, ContainerOptions};
use eden_core::AssetId;

/// Small payloads keep the byte-by-byte walk short.
const PAYLOAD_BYTES: usize = 48;
/// One state in this many also takes a further commit and checkpoint (each
/// costs several syncs).
const WRITE_ON_EVERY: usize = 16;

/// The asset committed before the write under test.
const OLD: u64 = 1;
/// The asset the write under test commits.
const NEW: u64 = 2;
/// The asset committed after recovery.
const LATER: u64 = 3;

/// A container's files by their path under the root.
type Files = BTreeMap<String, Vec<u8>>;

fn payload(id: u64) -> Vec<u8> {
    pseudorandom(id, PAYLOAD_BYTES)
}

/// Every file under `root`, at most one directory deep, as the container lays
/// them out.
#[allow(clippy::expect_used)]
fn read_files(root: &Path) -> Files {
    let mut files = Files::new();
    for entry in std::fs::read_dir(root).expect("read root") {
        let path = entry.expect("entry").path();
        let name = path.file_name().expect("name").to_string_lossy();
        if path.is_dir() {
            for inner in std::fs::read_dir(&path).expect("read dir") {
                let inner = inner.expect("entry").path();
                let leaf = inner.file_name().expect("name").to_string_lossy();
                files.insert(
                    format!("{name}/{leaf}"),
                    std::fs::read(&inner).expect("read"),
                );
            }
        } else {
            files.insert(name.into_owned(), std::fs::read(&path).expect("read"));
        }
    }
    files
}

/// Makes `root` hold exactly `files`, touching only the files that differ:
/// neighbouring states differ in one file, and creating files is the slow part.
#[allow(clippy::expect_used)]
fn lay_out(root: &Path, files: &Files) {
    let held = read_files(root);
    for name in held.keys().filter(|name| !files.contains_key(*name)) {
        std::fs::remove_file(root.join(name)).expect("remove");
    }
    for (name, bytes) in files {
        if held.get(name) == Some(bytes) {
            continue;
        }
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create dir");
        std::fs::write(path, bytes).expect("write");
    }
}

/// Every state a crash can leave between `before` and `after` when the files
/// named in `order` are written in that order; the last one is `after`'s.
#[allow(clippy::expect_used)]
fn crash_states(before: &Files, after: &Files, order: &[&str]) -> Vec<(String, Files)> {
    let mut state = before.clone();
    let mut states = vec![("nothing written".to_owned(), state.clone())];
    for &name in order {
        let old = state.get(name).cloned().unwrap_or_default();
        let new = after.get(name).expect("a written file");
        assert!(new.len() >= old.len(), "{name} shrank");
        // Only the bytes from the first to the last changed one matter.
        let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let end = if new.len() > old.len() {
            new.len()
        } else {
            let changed = old.iter().zip(new).rposition(|(a, b)| a != b);
            changed.map_or(same, |i| i.saturating_add(1))
        };
        for cut in same..=end {
            let mut bytes = new.get(..cut).expect("cut in range").to_vec();
            bytes.extend_from_slice(old.get(cut..).unwrap_or_default());
            state.insert(name.to_owned(), bytes);
            states.push((format!("{name} cut at {cut}"), state.clone()));
        }
    }
    states
}

/// Opens one crash state and checks what it holds; returns whether [`NEW`]
/// was there.
#[allow(clippy::expect_used, clippy::panic)]
fn check(root: &Path, at: &str, write_on: bool) -> bool {
    let mut c = Container::open(root).unwrap_or_else(|e| panic!("{at}: does not open: {e}"));
    let has_new = c.contains(AssetId::from_raw(NEW));
    let mut held = vec![OLD];
    if has_new {
        held.push(NEW);
    }
    if write_on {
        let mut w = c.open_writer().expect("writer");
        w.put_and_commit(AssetId::from_raw(LATER), &payload(LATER))
            .unwrap_or_else(|e| panic!("{at}: no commit after recovery: {e}"));
        w.checkpoint()
            .unwrap_or_else(|e| panic!("{at}: no checkpoint after recovery: {e}"));
        w.close().expect("close");
        held.push(LATER);
        drop(c);
        c = Container::open(root).unwrap_or_else(|e| panic!("{at}: does not reopen: {e}"));
    }

    let report = c
        .verify()
        .unwrap_or_else(|e| panic!("{at}: does not verify: {e}"));
    assert_eq!(
        usize::try_from(report.records).expect("count"),
        held.len(),
        "{at}"
    );
    for id in held {
        let read = c
            .read(AssetId::from_raw(id))
            .unwrap_or_else(|e| panic!("{at}: asset {id} is lost: {e}"));
        assert_eq!(read, payload(id), "{at}: asset {id}");
    }
    has_new
}

/// A container whose writer committed [`OLD`] and went away without closing.
#[allow(clippy::expect_used)]
fn with_old(root: &Path) {
    let options = ContainerOptions {
        segment_bytes_log2: 20, // 1 MiB
        session: 0xC4A5,
    };
    Container::create(root, options).expect("create");
    commit(root, OLD);
}

#[allow(clippy::expect_used)]
fn commit(root: &Path, id: u64) {
    let c = Container::open(root).expect("open");
    let mut w = c.open_writer().expect("writer");
    w.put_and_commit(AssetId::from_raw(id), &payload(id))
        .expect("commit");
}

/// The names whose bytes differ between two states.
fn changed(before: &Files, after: &Files) -> Vec<String> {
    after
        .iter()
        .filter(|(name, bytes)| before.get(*name) != Some(bytes) && *name != "LOCK")
        .map(|(name, _)| name.clone())
        .collect()
}

/// The one changed file whose name starts and ends as given.
#[allow(clippy::expect_used)]
fn the<'a>(changed: &'a [String], start: &str, end: &str) -> &'a str {
    let mut found = changed
        .iter()
        .filter(|name| name.starts_with(start) && name.ends_with(end));
    let name = found.next().expect("a changed file");
    assert_eq!(found.next(), None, "one changed file {start}*{end}");
    name
}

#[test]
fn a_crash_at_any_byte_of_a_commit_keeps_what_was_committed() {
    let dir = TempDir::new("crash-commit");
    with_old(dir.path());
    let before = read_files(dir.path());
    commit(dir.path(), NEW);
    let after = read_files(dir.path());

    let changed = changed(&before, &after);
    assert_eq!(changed.len(), 3, "{changed:?}");
    let order = [
        the(&changed, "heap/", ""),
        the(&changed, "index/", ".log"),
        "SUPERBLOCK",
    ];
    let states = crash_states(&before, &after, &order);
    let last = states.len().saturating_sub(1);
    let mut seen_new = false;
    for (i, (at, files)) in states.iter().enumerate() {
        lay_out(dir.path(), files);
        let has_new = check(dir.path(), at, i % WRITE_ON_EVERY == 0 || i == last);
        assert!(
            !has_new || at.starts_with("SUPERBLOCK"),
            "{at}: the new asset shows before its commit point"
        );
        assert!(has_new || !seen_new, "{at}: the new asset went away again");
        seen_new |= has_new;
    }
    assert!(seen_new, "the whole commit must show the new asset");
}

#[test]
fn a_crash_at_any_byte_of_a_checkpoint_loses_nothing() {
    let dir = TempDir::new("crash-checkpoint");
    with_old(dir.path());
    commit(dir.path(), NEW);
    let before = read_files(dir.path());
    {
        let c = Container::open(dir.path()).expect("open");
        let mut w = c.open_writer().expect("writer");
        w.checkpoint().expect("checkpoint");
    }
    let after = read_files(dir.path());

    let changed = changed(&before, &after);
    assert_eq!(changed.len(), 3, "{changed:?}");
    let order = [
        the(&changed, "index/", ".idx"),
        the(&changed, "index/", ".log"),
        "SUPERBLOCK",
    ];
    let states = crash_states(&before, &after, &order);
    let last = states.len().saturating_sub(1);
    for (i, (at, files)) in states.iter().enumerate() {
        lay_out(dir.path(), files);
        let has_new = check(dir.path(), at, i % WRITE_ON_EVERY == 0 || i == last);
        assert!(has_new, "{at}: a checkpoint dropped a committed asset");
    }
}
