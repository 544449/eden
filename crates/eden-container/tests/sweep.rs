//! Sweeping superseded index generations, end to end.
//!
//! The keep window: the sweep runs in the writer, at the **end** of a
//! checkpoint. The unit tests beside `crate::sweep` drive the sweep's own
//! decisions; these drive the whole container through it, which is the only way
//! to check that a swept container still opens, reads and verifies.
//!
//! Two framings this file does not use:
//!
//! - **There is no grace period and no mtime.** The rule is
//!   **generations-behind**, [`GENERATIONS_KEPT`] below the named one, so no
//!   test back-dates files: a back-dating step that does not influence the
//!   decision is a test doing work the code ignores.
//! - **The sweep does not run at writer open.** Sweeping at the next open is
//!   about **segments**, a different object with a different producer. Index
//!   generations are swept at the end of every `ContainerWriter::checkpoint`
//!   and only there — which is what bounds `index/` at `named.len() +
//!   GENERATIONS_KEPT` generations, i.e. **four** (not `GENERATIONS_KEPT + 1`;
//!   see [`full_window_files`]), since each checkpoint both creates a
//!   generation and retires one. A test that observes the sweep at the next
//!   writer open fails on correct behaviour: the sweep has already happened
//!   inside the writing session, so a re-open finds nothing left to do. The
//!   observation point is the checkpoint.

use crate::common;

use common::TempDir;
use eden_container::container::{Container, ContainerOptions};
use eden_container::error::ContainerError;
use eden_container::sweep::GENERATIONS_KEPT;
use eden_core::AssetId;
use std::path::{Path, PathBuf};

fn options() -> ContainerOptions {
    ContainerOptions {
        segment_bytes_log2: 20, // 1 MiB
        session: 0xC1EA,
    }
}

/// How many generation files survive a sweep once the window is full: **both**
/// named generations plus [`GENERATIONS_KEPT`] below the lower of them, two
/// files each.
///
/// **The leading `2` is the two superblock slots, not a spare.** The sweep
/// takes the keep-floor from the *lower* slot's `index_generation`, and after a
/// checkpoint the two slots name two different generations — so the window is
/// `2 + GENERATIONS_KEPT` generations wide, never `1 + GENERATIONS_KEPT`.
///
/// **Stated in terms of the constant, never as a literal.** Under the
/// generations rule the count is a function of `GENERATIONS_KEPT`, and writing
/// it out would be a second copy of a threshold the format leaves free to tune.
const fn full_window_files() -> usize {
    (2 + GENERATIONS_KEPT) * 2
}

/// The names in `index/`, sorted.
#[allow(clippy::expect_used)]
fn index_names(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root.join("index"))
        .expect("read index dir")
        .map(|e| {
            e.expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// Paths in `index/` matching `NNNNNNNNNN.idx` or `.log`, sorted.
#[allow(clippy::expect_used)]
fn generation_paths(root: &Path) -> Vec<PathBuf> {
    let dir = root.join("index");
    let mut names = index_names(root);
    // Exact ASCII, never `eq_ignore_ascii_case` -- which is what clippy's
    // `case_sensitive_file_extension_comparisons` suggests and what the design
    // forbids: Eden never distinguishes two files by a fold the filesystem
    // would do on its behalf.
    names.retain(|n| {
        Path::new(n)
            .extension()
            .is_some_and(|ext| ext == "idx" || ext == "log")
    });
    names.into_iter().map(|n| dir.join(n)).collect()
}

/// Writes one asset per id, checkpointing after each, and closes cleanly.
#[allow(clippy::expect_used)]
fn write_and_checkpoint(root: &Path, ids: std::ops::Range<u64>) {
    let c = Container::open(root).expect("open");
    let mut w = c.open_writer().expect("writer");
    for id in ids {
        w.put_and_commit(AssetId::from_raw(id), format!("asset {id}").as_bytes())
            .expect("put");
        w.checkpoint().expect("checkpoint");
    }
    w.close().expect("close");
}

/// Appends one asset and checkpoints, returning what that checkpoint's sweep
/// removed.
///
/// **This is the only place a test can observe a sweep**, and the assertion
/// inside it is half the point: opening a writer sweeps nothing, so a test that
/// looks there sees an empty [`eden_container::Swept`] whatever the sweep does.
#[allow(clippy::expect_used)]
fn checkpoint_one(root: &Path, id: u64) -> eden_container::Swept {
    let c = Container::open(root).expect("open");
    let mut w = c.open_writer().expect("writer");
    assert_eq!(
        w.swept(),
        eden_container::Swept::default(),
        "opening a writer sweeps nothing; the checkpoint does"
    );
    w.put_and_commit(AssetId::from_raw(id), format!("asset {id}").as_bytes())
        .expect("put");
    w.checkpoint().expect("checkpoint");
    let swept = w.swept();
    w.close().expect("close");
    swept
}

#[test]
fn a_checkpoint_sweeps_the_oldest_generation_and_keeps_the_window() {
    // The reader race is the reason, not tidiness: a reader that read the old
    // superblock a moment ago is still opening the files it named. So the
    // generation a checkpoint has just superseded must survive that very
    // checkpoint's sweep, and `GENERATIONS_KEPT` of them must survive below it.
    //
    // There is no "aged", and the sweep does not run at writer open. See the
    // module docs.
    let dir = TempDir::new("sweep-window");
    Container::create(dir.path(), options()).expect("create");
    write_and_checkpoint(dir.path(), 0..3);

    let before = index_names(dir.path());
    assert_eq!(before.len(), full_window_files(), "{before:?}");
    // Names are fixed-width and zero-padded, so sorted order is generation
    // order: the last pair is the one the superblock names right now.
    let just_named = before.last().expect("a named generation").clone();

    let swept = checkpoint_one(dir.path(), 3);
    assert_eq!(
        swept.generations, 1,
        "exactly one generation left the window"
    );
    assert_eq!(swept.files, 2, "and both of its files went, never one");
    assert_eq!(swept.failed, 0);
    assert!(swept.bytes > 0);

    let after = index_names(dir.path());
    assert_ne!(after, before, "before {before:?}, after {after:?}");
    assert!(
        after.contains(&just_named),
        "a generation superseded one checkpoint ago is still inside the window: \
         before {before:?}, after {after:?}"
    );
    assert_eq!(after.len(), full_window_files(), "{after:?}");

    let c = Container::open(dir.path()).expect("open after the sweep");
    for id in 0..4u64 {
        assert_eq!(
            c.read(AssetId::from_raw(id)).expect("read"),
            format!("asset {id}").into_bytes(),
            "asset {id} did not survive the sweep"
        );
    }
    assert_eq!(c.verify().expect("verify").records, 4);
}

#[test]
fn the_index_directory_stops_growing() {
    // The defect this test exists for: one `.idx`/`.log` pair per checkpoint,
    // forever. Four writer sessions, each checkpointing four times.
    let dir = TempDir::new("sweep-bounded");
    Container::create(dir.path(), options()).expect("create");

    let mut sizes = Vec::new();
    for session in 0..4u64 {
        let base = session.saturating_mul(4);
        write_and_checkpoint(dir.path(), base..base.saturating_add(4));
        sizes.push(index_names(dir.path()).len());
    }

    // The point is that it is CONSTANT across sessions, not what the constant
    // is: a per-checkpoint pair would give 10, 18, 26, 34.
    assert_eq!(
        sizes,
        vec![full_window_files(); 4],
        "index/ must not grow per session"
    );

    let c = Container::open(dir.path()).expect("final open");
    assert_eq!(c.verify().expect("verify").records, 16);
}

#[test]
fn every_point_a_crash_could_land_inside_a_sweep_leaves_an_openable_container() {
    // The sweep's ONLY effect is a sequence of `remove_file` calls: it writes
    // no file, touches no superblock, and orders nothing against an `fsync`.
    // So the states a `SIGKILL` mid-sweep can produce are exactly the SUBSETS
    // of the deletions it planned -- and a subset can be enumerated, where a
    // kill can only be sampled. This is stronger than a kill harness here, and
    // it is stronger *because* of the property that makes the operation
    // atomic enough not to need one.
    let dir = TempDir::new("sweep-crash");
    Container::create(dir.path(), options()).expect("create");
    write_and_checkpoint(dir.path(), 0..3);

    // Every generation file as it stands BEFORE the sweep under test, so a
    // partially-completed sweep can be reconstructed byte for byte.
    let snapshots: Vec<(PathBuf, Vec<u8>)> = generation_paths(dir.path())
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path).expect("read");
            (path, bytes)
        })
        .collect();
    assert_ne!(snapshots, []);

    // Keep the sweep's real decision honest: run one and see what it leaves.
    // The victims are the sweep's own choice, never this test's guess.
    let swept = checkpoint_one(dir.path(), 3);
    assert!(swept.files > 0, "the setup must have swept something");

    let survivors = generation_paths(dir.path());
    let victims: Vec<PathBuf> = snapshots
        .iter()
        .map(|(path, _)| path.clone())
        .filter(|path| !survivors.contains(path))
        .collect();
    assert!(
        !victims.is_empty() && victims.len() <= 8,
        "{} victims is outside what an exhaustive subset walk can afford",
        victims.len()
    );

    let restore = |snapshots: &[(PathBuf, Vec<u8>)]| {
        for (path, bytes) in snapshots {
            std::fs::write(path, bytes).expect("restore");
        }
    };

    // Every subset of the deletions, including none of them and all of them.
    let total = 1u32 << u32::try_from(victims.len()).expect("victim count fits");
    for mask in 0..total {
        restore(&snapshots);
        for (i, path) in victims.iter().enumerate() {
            if mask & (1 << u32::try_from(i).expect("index fits")) != 0 {
                std::fs::remove_file(path).expect("simulate a partial sweep");
            }
        }
        let c = Container::open(dir.path())
            .unwrap_or_else(|e| panic!("mask {mask:#b} left an unopenable container: {e}"));
        assert_eq!(c.verify().expect("verify").records, 4, "mask {mask:#b}");
        for id in 0..4u64 {
            assert_eq!(
                c.read(AssetId::from_raw(id)).expect("read"),
                format!("asset {id}").into_bytes(),
                "mask {mask:#b}"
            );
        }
    }
}

#[test]
fn a_file_the_container_did_not_write_is_never_removed() {
    let dir = TempDir::new("sweep-foreign");
    Container::create(dir.path(), options()).expect("create");
    write_and_checkpoint(dir.path(), 0..3);

    let index = dir.path().join("index");
    std::fs::write(index.join("notes.txt"), b"a human left this").expect("write");
    std::fs::write(index.join("0000000001.idx.bak"), b"a backup tool did this").expect("write");
    std::fs::write(index.join("0000000001.IDX"), b"a case-folding mistake").expect("write");

    // A sweep that removes something is the only one that can prove a foreign
    // file survived it.
    assert!(checkpoint_one(dir.path(), 3).files > 0);

    for name in ["notes.txt", "0000000001.idx.bak", "0000000001.IDX"] {
        assert!(
            index.join(name).exists(),
            "{name} is not this crate's file and must survive a sweep"
        );
    }
}

#[test]
fn a_reader_opened_before_a_sweep_still_refreshes_afterwards() {
    // The design's reader, in the state the sweep creates: it holds a view of a
    // generation whose files are gone. Re-reading the superblock is what
    // rescues it, and `refresh` is where that happens.
    //
    // The second session runs one checkpoint per generation of window width --
    // `2 + GENERATIONS_KEPT` -- which is what it takes to push the reader's own
    // generation out. Fewer would leave it inside.
    let dir = TempDir::new("sweep-reader");
    Container::create(dir.path(), options()).expect("create");
    write_and_checkpoint(dir.path(), 0..2);

    let reader = Container::open(dir.path()).expect("reader opens first");
    let before = reader.generation();
    // Everything the reader's superblock could have named, its own index
    // generation included.
    let learned = generation_paths(dir.path());
    assert_ne!(learned, <[std::path::PathBuf; 0]>::default());

    let more = u64::try_from(GENERATIONS_KEPT).expect("window fits") + 2;
    write_and_checkpoint(dir.path(), 2..2 + more);

    for path in &learned {
        assert!(
            !path.exists(),
            "the reader's generation must be gone: {path:?}"
        );
    }

    assert!(reader.refresh().expect("refresh across a sweep"));
    assert!(reader.generation() > before);
    for id in 0..2 + more {
        assert_eq!(
            reader.read(AssetId::from_raw(id)).expect("read"),
            format!("asset {id}").into_bytes()
        );
    }
}

#[test]
fn a_missing_committed_generation_is_reported_as_one() {
    // The control for the retry's PREDICATE against the real filesystem. The
    // retry only fires on an error tagged `read index generation`, and a unit
    // test constructs that tag by hand -- so this asserts the tag is what the
    // real read path actually produces. Without it the retry could be
    // perfectly tested and never fire in production.
    let dir = TempDir::new("sweep-missing");
    Container::create(dir.path(), options()).expect("create");
    // Enough checkpoints to fill the window, so the assertion below is the
    // steady state rather than a container that has not swept yet.
    write_and_checkpoint(dir.path(), 0..4);

    let live = generation_paths(dir.path());
    assert_eq!(live.len(), full_window_files(), "{live:?}");
    // The committed generation is the HIGHEST stem: a checkpoint publishes its
    // superblock last, so no generation above the named one is ever named.
    // Removing a lower one would remove a superseded snapshot, which the
    // container opens straight through -- passing this test for the wrong
    // reason. Nor does the keep window leave exactly one pair behind.
    let idx = live
        .iter()
        .rfind(|p| p.extension().is_some_and(|e| e == "idx"))
        .expect("the live snapshot")
        .clone();

    // The container is healthy until that file goes: without this control the
    // error below could be anything the setup left behind.
    Container::open(dir.path()).expect("healthy before the removal");
    std::fs::remove_file(&idx).expect("remove the committed snapshot");

    let err = Container::open(dir.path()).expect_err("a container missing its index must not open");
    match err {
        ContainerError::Io { op, .. } => assert_eq!(op, "read index generation"),
        other => panic!("expected a tagged index-generation read failure, got {other:?}"),
    }
}

#[test]
fn a_sweep_costs_nothing_when_there_is_nothing_to_sweep() {
    // And "nothing to sweep" includes the generation the OTHER superblock slot
    // names: a fresh container's first checkpoint leaves the two slots naming
    // two different index generations, and the older one is a live recovery
    // path, not debris.
    let dir = TempDir::new("sweep-nothing");
    Container::create(dir.path(), options()).expect("create");

    let swept = checkpoint_one(dir.path(), 0);

    assert_eq!(swept, eden_container::Swept::default());
    assert_eq!(
        index_names(dir.path()).len(),
        4,
        "the pair `create` wrote and the pair the checkpoint wrote"
    );
}
